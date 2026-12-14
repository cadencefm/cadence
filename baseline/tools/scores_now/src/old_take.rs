//! Reads a take file in the format of the reference commit and makes what is heard from
//! each step one of its recorded changes landed on.
//!
//! This is comparison tooling, as [`crate::old_project`] is. Turning recorded changes
//! into what is heard is the session's to own once it is rebuilt; this reads the kinds
//! of change the committed takes hold and refuses a take that holds any other.

use crate::old_project::{self, choice};
use cadence_eval::window::Launched;
use cadence_id::{LaneId, NodeId, RackId};
use cadence_model::address::Target;
use cadence_model::arrangement::lane::Launch;
use cadence_model::material::node;
use cadence_model::material::nodes;
use cadence_model::project::{Edit, Project};
use cadence_music::time::EndRule;
use cadence_playback::timeline::{Region, Segment};
use cadence_sound::mixer::LiveFlags;
use std::path::Path;
use std::rc::Rc;

type Json = serde_json::Value;

/// What is heard from one transport step on.
#[derive(Clone)]
pub struct State {
    pub at: u64,
    pub project: Rc<Project>,
    pub flags: LiveFlags,
    pub launched: Vec<Launched>,
    pub timeline: Option<Segment>,
    pub held: Vec<(Target, f32)>,
}

pub struct Take {
    pub start: u64,
    pub end: u64,
    /// What is heard as the take begins, then from each step a change landed on.
    pub states: Vec<State>,
    /// What the take's project file holds that the project made of it does not.
    pub left_out: Vec<String>,
}

/// The fields of an object, none of them outside `known`.
fn fields<'a>(json: &'a Json, known: &[&str]) -> Result<&'a serde_json::Map<String, Json>, String> {
    let fields = json.as_object().ok_or("not an object")?;
    match fields.keys().find(|key| !known.contains(&key.as_str())) {
        Some(key) => Err(format!("{key:?}: the reader reads no such field")),
        None => Ok(fields),
    }
}

fn count(json: &Json, key: &str) -> Result<u64, String> {
    let number = json.get(key).and_then(Json::as_u64);
    number.ok_or_else(|| format!("{key:?}: not a count"))
}

fn id<T>(json: &Json, key: &str, new: impl Fn(u64) -> Option<T>) -> Result<T, String> {
    let id = new(count(json, key)?);
    id.ok_or_else(|| format!("{key:?}: no identity"))
}

fn ids<T: Ord>(
    json: &Json,
    key: &str,
    new: impl Fn(u64) -> Option<T>,
) -> Result<std::collections::BTreeSet<T>, String> {
    let Some(list) = json.get(key) else {
        return Ok(Default::default());
    };
    let list = list
        .as_array()
        .ok_or_else(|| format!("{key:?}: not a list"))?;
    let ids = list.iter().map(|id| id.as_u64().and_then(&new));
    let ids: Option<_> = ids.collect();
    ids.ok_or_else(|| format!("{key:?}: not a list of identities"))
}

fn flags(json: Option<&Json>) -> Result<LiveFlags, String> {
    let Some(json) = json else {
        return Ok(LiveFlags::default());
    };
    let known = [
        "muted_lanes",
        "solo_lanes",
        "muted_racks",
        "solo_racks",
        "master_muted",
    ];
    fields(json, &known)?;
    let master = json.get("master_muted").map(|muted| muted.as_bool());
    Ok(LiveFlags {
        muted_lanes: ids(json, "muted_lanes", LaneId::new)?,
        solo_lanes: ids(json, "solo_lanes", LaneId::new)?,
        muted_racks: ids(json, "muted_racks", RackId::new)?,
        solo_racks: ids(json, "solo_racks", RackId::new)?,
        master_muted: master
            .unwrap_or(Some(false))
            .ok_or("master_muted: not a flag")?,
    })
}

fn segment(json: &Json) -> Result<Segment, String> {
    fields(json, &["from", "song", "region", "end"])?;
    let region = match json.get("region") {
        None => None,
        Some(region) => {
            let pair = region.as_array().filter(|pair| pair.len() == 2);
            let pair = pair.and_then(|pair| pair[0].as_u64().zip(pair[1].as_u64()));
            let region = pair.and_then(|(start, length)| Region::new(start, length));
            Some(region.ok_or("region: not a start and a length")?)
        }
    };
    let end = json.get("end").and_then(Json::as_str);
    let end: EndRule = end.and_then(choice).ok_or("end: no end rule")?;
    Ok(Segment::new(
        count(json, "from")?,
        count(json, "song")?,
        region,
        end,
    ))
}

fn launch(json: &Json) -> Result<Launch, String> {
    fields(json, &["node", "phase", "offset_steps"])?;
    let phase = match json.get("phase") {
        None => Default::default(),
        Some(phase) => phase.as_str().and_then(choice).ok_or("phase: no clock")?,
    };
    let offset = match json.get("offset_steps") {
        None => 0,
        Some(offset) => {
            let offset = offset
                .as_i64()
                .and_then(|offset| i32::try_from(offset).ok());
            offset.ok_or("offset_steps: not a number of steps")?
        }
    };
    Ok(Launch {
        node: id(json, "node", NodeId::new)?,
        phase,
        offset,
    })
}

/// The edit of the rebuilt model a recorded edit is, for the kinds the takes hold.
fn edit(project: &Project, json: &Json, left_out: &mut Vec<String>) -> Result<Edit, String> {
    let op = json
        .get("op")
        .and_then(Json::as_str)
        .ok_or("an edit with no op")?;
    let on = |node, edit| Edit::from(nodes::Edit::Node { node, edit });
    match op {
        "set_value" => {
            fields(json, &["op", "node", "step", "value"])?;
            let step = u32::try_from(count(json, "step")?).map_err(|_| "step: too far")?;
            let value = json.get("value").and_then(Json::as_f64);
            let value = value.ok_or("value: not a number")? as f32;
            let value = Some(value);
            Ok(on(
                id(json, "node", NodeId::new)?,
                node::Edit::Point { step, value },
            ))
        }
        "put_node" => {
            fields(json, &["op", "node"])?;
            let put = json.get("node").ok_or("put_node: no node")?;
            fields(put, &["id", "name", "body"])?;
            let node = id(put, "id", NodeId::new)?;
            let held = project.nodes().get(node);
            let held = held.ok_or("put_node: only a node the song has is read")?;
            let name = put.get("name").and_then(Json::as_str);
            if name != held.name().map(|name| name.as_str()) {
                return Err("put_node: only a node keeping its name is read".into());
            }
            let (body, left) = old_project::body(put.get("body").ok_or("put_node: no body")?)?;
            left_out.extend(left);
            let body = body.ok_or("put_node: a body the model does not take")?;
            Ok(on(node, node::Edit::Redefine(body)))
        }
        other => Err(format!("{other:?}: the reader reads no such edit")),
    }
}

impl State {
    /// Takes one recorded change, landed at `at`.
    fn take(&mut self, at: u64, change: &Json, left_out: &mut Vec<String>) -> Result<(), String> {
        self.at = at;
        let has_lane = |project: &Project, lane| {
            let mut lanes = project.arrangement().lanes().iter();
            lanes.any(|held| held.id == lane)
        };
        match change.get("op").and_then(Json::as_str) {
            Some("segment") => {
                fields(change, &["op", "segment"])?;
                let json = change.get("segment").ok_or("segment: missing")?;
                self.timeline = Some(segment(json)?);
            }
            Some("launch") => {
                fields(change, &["op", "lane", "entry"])?;
                let lane = id(change, "lane", LaneId::new)?;
                let launch = launch(change.get("entry").ok_or("entry: missing")?)?;
                let there = self.project.nodes().get(launch.node).is_some();
                if has_lane(&self.project, lane) && there {
                    self.launched.retain(|launched| launched.lane != lane);
                    let since = at;
                    self.launched.push(Launched {
                        lane,
                        launch,
                        since,
                    });
                    self.launched.sort_by_key(|launched| launched.lane);
                }
            }
            Some("release") => {
                fields(change, &["op", "lane"])?;
                let lane = id(change, "lane", LaneId::new)?;
                self.launched.retain(|launched| launched.lane != lane);
            }
            Some("release_all") => self.launched.clear(),
            Some("flags") => {
                fields(change, &["op", "flags"])?;
                self.flags = flags(change.get("flags"))?;
            }
            Some("edits") => {
                fields(change, &["op", "edits"])?;
                let edits = change.get("edits").and_then(Json::as_array);
                let mut project = (*self.project).clone();
                for json in edits.ok_or("edits: not a list")? {
                    let edit = edit(&project, json, left_out)?;
                    let edited = project.edited([edit]);
                    project = edited.map_err(|why| format!("an edit at {at} refused, {why:?}"))?;
                }
                // What was launched goes on playing where its lane and node still are,
                // and the song ends as it now says.
                let nodes = project.nodes();
                self.launched.retain(|launched| {
                    has_lane(&project, launched.lane) && nodes.get(launched.launch.node).is_some()
                });
                if let Some(timeline) = &mut self.timeline {
                    timeline.end = project.song().end;
                }
                self.project = Rc::new(project);
            }
            other => return Err(format!("{other:?}: the reader reads no such change")),
        }
        Ok(())
    }
}

pub fn read(path: &Path) -> Result<Take, String> {
    let text = std::fs::read_to_string(path);
    let text = text.map_err(|why| format!("{}: {why}", path.display()))?;
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let parsed = |line: &str| serde_json::from_str::<Json>(line).map_err(|why| why.to_string());
    let header = parsed(lines.next().ok_or("an empty take")?)?;
    let known = [
        "take",
        "title",
        "start_step",
        "active",
        "project",
        "flags",
        "segment",
    ];
    fields(&header, &known)?;
    let read = old_project::read_value(header.get("project").ok_or("project: missing")?)?;
    let mut left_out = read.left_out;
    let active = header.get("active").and_then(Json::as_array);
    let launched = active.ok_or("active: not a list")?.iter().map(|active| {
        fields(active, &["lane", "entry", "anchor"])?;
        Ok(Launched {
            lane: id(active, "lane", LaneId::new)?,
            launch: launch(active.get("entry").ok_or("entry: missing")?)?,
            since: count(active, "anchor")?,
        })
    });
    let mut state = State {
        at: 0,
        project: Rc::new(read.project),
        flags: flags(header.get("flags"))?,
        launched: launched.collect::<Result<_, String>>()?,
        timeline: header.get("segment").map(segment).transpose()?,
        held: Vec::new(),
    };
    let start = count(&header, "start_step")?;
    let mut states = vec![state.clone()];
    let mut end = None;
    for line in lines {
        let line = parsed(line)?;
        if line.get("end").is_some() {
            fields(&line, &["end"])?;
            end = Some(count(&line, "end")?);
            continue;
        }
        fields(&line, &["at", "label", "change"])?;
        let at = count(&line, "at")?;
        let change = line.get("change").ok_or("change: missing")?;
        state.take(at, change, &mut left_out)?;
        match states.last_mut() {
            Some(last) if last.at == at => *last = state.clone(),
            _ => states.push(state.clone()),
        }
    }
    Ok(Take {
        start,
        end: end.ok_or("a take that was never sealed")?,
        states,
        left_out,
    })
}
