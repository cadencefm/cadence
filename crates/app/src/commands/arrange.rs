//! Arrangement, transport, timeline, section, lane, and placement Ex commands.
use super::{parse_block_phase, parse_phase, require_args, ArrangeVerb};
use crate::*;

const SECTION_USAGE: &str = "Usage: :section | :section NAME [BAR BARS | place BAR | unplace BAR | start BAR | move FROM_BAR TO_BAR | capture [BAR] | detach [BAR] | own | rename NEW | length BARS | key ROOT [SCALE]|off | harmony PATTERN|off]";

impl App {
    /// The section with this name or ID.
    pub(crate) fn section_named(&self, name: &str) -> Result<&Section> {
        self.doc
            .project()
            .sections
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name) || s.id.to_string() == name)
            .with_context(|| format!("No section named '{name}'"))
    }

    /// The edit that makes the song long enough to hold `end_step`, if it is not already.
    pub(crate) fn grow_song_to(&self, end_step: u32) -> Vec<Edit> {
        let bars = end_step.div_ceil(16) as usize;
        if bars > self.doc.project().bars {
            vec![Edit::SetBars { bars }]
        } else {
            Vec::new()
        }
    }

    pub(super) fn execute_arrange_verb(
        &mut self,
        verb: ArrangeVerb,
        args: &[String],
    ) -> Result<Outcome> {
        match verb {
            ArrangeVerb::Stop => {
                require_args(args, 0, ":stop")?;
                self.apply(Action::Stop)
            }
            ArrangeVerb::Restart => {
                require_args(args, 0, ":restart")?;
                self.apply(Action::RestartLoop)
            }
            ArrangeVerb::Cue { play } => {
                ensure!(args.len() <= 1, "Usage: :cue [BAR] or :play [BAR]");
                if let Some(bar) = args.first() {
                    let step = bar_start_step(bar)? as usize;
                    self.apply(Action::CueSong { step, play })
                } else {
                    self.apply(Action::CueSelection { play })
                }
            }
            ArrangeVerb::Monitor => {
                ensure!(args.len() <= 1, "Usage: :monitor [on|off|toggle]");
                let visible = match args.first().map(String::as_str) {
                    None | Some("toggle") => !self.view_state.monitor_visible,
                    Some("on") => true,
                    Some("off") => false,
                    _ => bail!("Usage: :monitor [on|off|toggle]"),
                };
                self.apply(Action::SetMonitor { visible })
            }
            ArrangeVerb::Follow => {
                ensure!(args.len() <= 1, "Usage: :follow [on|off|resume|toggle]");
                match args.first().map(String::as_str) {
                    None | Some("toggle") => self.apply(Action::ToggleFollow),
                    Some("on" | "resume") => self.apply(Action::SetFollow { enabled: true }),
                    Some("off") => self.apply(Action::SetFollow { enabled: false }),
                    _ => bail!("Usage: :follow [on|off|resume|toggle]"),
                }
            }
            ArrangeVerb::Bpm => {
                require_args(args, 1, ":bpm NUMBER")?;
                self.apply(Action::Edit {
                    edit: Edit::SetTempo {
                        bpm: args[0].parse()?,
                    },
                })
            }
            ArrangeVerb::Bars => {
                require_args(args, 1, ":bars COUNT")?;
                self.apply(Action::Edit {
                    edit: Edit::SetBars {
                        bars: args[0].parse()?,
                    },
                })
            }
            ArrangeVerb::Title => {
                ensure!(!args.is_empty(), "Usage: :title NAME");
                self.apply(Action::Edit {
                    edit: Edit::RenameProject {
                        title: args.join(" "),
                    },
                })
            }
            ArrangeVerb::Key => {
                ensure!(
                    (1..=3).contains(&args.len()),
                    "Usage: :key D4 [minor|major|dorian|phrygian|lydian|mixolydian|harmonic_minor|melodic_minor|pentatonic|major_pentatonic|blues|whole_tone|chromatic]"
                );
                let cadence_core::material::Key { root_midi, scale } = parse_key(args)?;
                self.apply(Action::Edit {
                    edit: Edit::SetKey { root_midi, scale },
                })
            }
            ArrangeVerb::Harmony => {
                require_args(args, 1, ":harmony PATTERN|off")?;
                let pattern = match args[0].to_ascii_lowercase().as_str() {
                    "off" | "none" => None,
                    _ => Some(self.pattern_id(&args[0])?),
                };
                self.set_song_harmony(pattern)
            }
            ArrangeVerb::Feel => {
                require_args(args, 1, ":feel AMOUNT|off")?;
                let amount = match args[0].to_ascii_lowercase().as_str() {
                    "off" | "none" | "straight" => None,
                    _ => Some(parse_amount(&args[0])?),
                };
                self.set_song_feel(amount, false)
            }
            ArrangeVerb::Lane => self.lane_command(args),
            ArrangeVerb::Place => {
                if args.is_empty() {
                    return self.begin_workflow(WorkflowKind::Place);
                }
                ensure!(
                    (4..=6).contains(&args.len()),
                    "Usage: :place PART LANE BAR BARS [song|restart] [OFFSET_STEPS]"
                );
                let start_step = bar_start_step(&args[2])?;
                let length_steps = bars_length_steps(&args[3])?;
                let phase = parse_phase(args.get(4).map_or("song", String::as_str))?;
                self.apply(Action::Place {
                    part: self.part_id(&args[0])?,
                    lane: self.lane_id(&args[1])?,
                    start_step,
                    length_steps,
                    phase,
                    offset_steps: args.get(5).map(|s| s.parse()).transpose()?.unwrap_or(0),
                })
            }
            ArrangeVerb::Placement => self.placement_command(args),
            ArrangeVerb::Section => {
                if args.is_empty() {
                    return self.begin_workflow(WorkflowKind::Section);
                }
                if args.len() == 1 {
                    let section = self.section_named(&args[0])?.id;
                    let placed = self.next_instance_of(section).with_context(|| {
                        format!(
                            "Section '{}' is not placed · :section NAME place BAR",
                            args[0]
                        )
                    })?;
                    self.arrange_ui.step = placed.start_step;
                    self.suspend_follow();
                    self.show_workspace(Workspace::Arrange);
                    self.select_at_cursor();
                    return Ok(Outcome::default());
                }
                let verb = args[1].to_ascii_lowercase();
                if verb == "own" {
                    ensure!(args.len() == 2, "Usage: :section NAME own");
                    let section = self.section_named(&args[0])?.id;
                    ensure!(
                        self.section_block_at_cursor()
                            .is_some_and(|(_, at)| at.section == section),
                        "Put the cursor on one of {}'s blocks first",
                        args[0]
                    );
                    return self.own_block_at_cursor();
                }
                if matches!(verb.as_str(), "capture" | "detach") {
                    ensure!(
                        args.len() <= 3,
                        "Usage: :section NAME capture [BAR] | :section NAME detach [BAR]"
                    );
                    let section = self.section_named(&args[0])?.id;
                    let at = args.get(2).map(|bar| bar_start_step(bar)).transpose()?;
                    return if verb == "capture" {
                        self.capture_section(section, at)
                    } else {
                        self.detach_section(section, at)
                    };
                }
                if matches!(verb.as_str(), "rename" | "length" | "key" | "harmony") {
                    ensure!(args.len() >= 3, "{SECTION_USAGE}");
                    let mut section = self.section_named(&args[0])?.clone();
                    match verb.as_str() {
                        "rename" => {
                            let next_name = args[2..].join(" ").trim().to_string();
                            ensure!(!next_name.is_empty(), "Section name cannot be empty");
                            section.name = next_name;
                        }
                        "length" => {
                            ensure!(args.len() == 3, "Usage: :section NAME length BARS");
                            let len = bars_length_steps(&args[2])?;
                            ensure!(len > 0, "Section length must be at least 1 bar");
                            section.length_steps = len;
                        }
                        "key" => {
                            ensure!(
                                (3..=5).contains(&args.len()),
                                "Usage: :section NAME key ROOT [SCALE] | :section NAME key off"
                            );
                            section.key = match args[2].to_ascii_lowercase().as_str() {
                                "off" | "none" | "song" => None,
                                _ => Some(parse_key(&args[2..])?),
                            };
                        }
                        "harmony" => {
                            ensure!(args.len() == 3, "Usage: :section NAME harmony PATTERN|off");
                            section.harmony = match args[2].to_ascii_lowercase().as_str() {
                                "off" | "none" | "song" => None,
                                _ => Some(self.pattern_id(&args[2])?),
                            };
                        }
                        _ => unreachable!(),
                    }
                    // A longer section may carry its last instance past the end of the song.
                    let last_end = self
                        .doc
                        .project()
                        .instances_of(section.id)
                        .last()
                        .map_or(0, |instance| instance.start_step + section.length_steps);
                    let mut edits = self.grow_song_to(last_end);
                    edits.push(Edit::PutSection { section });
                    return self.apply(Action::Transaction { edits });
                }
                if matches!(verb.as_str(), "place" | "unplace" | "start" | "move") {
                    let section = self.section_named(&args[0])?.clone();
                    let instances: Vec<SectionInstance> = self
                        .doc
                        .project()
                        .instances_of(section.id)
                        .into_iter()
                        .cloned()
                        .collect();
                    // The instance of this section that covers a bar.
                    let instance_at_bar = |bar: &str| -> Result<SectionInstance> {
                        let step = bar_start_step(bar)?;
                        instances
                            .iter()
                            .find(|instance| {
                                (instance.start_step..instance.start_step + section.length_steps)
                                    .contains(&step)
                            })
                            .cloned()
                            .with_context(|| {
                                format!("'{}' is not placed at bar {bar}", section.name)
                            })
                    };
                    let (instance, label) = match verb.as_str() {
                        "place" => {
                            ensure!(args.len() == 3, "Usage: :section NAME place BAR");
                            let start_step = bar_start_step(&args[2])?;
                            let id = self.doc.fresh_ids(1)?[0];
                            (
                                SectionInstance::new(id, section.id, start_step),
                                format!("Placed {} at bar {}", section.name, start_step / 16 + 1),
                            )
                        }
                        "unplace" => {
                            ensure!(args.len() == 3, "Usage: :section NAME unplace BAR");
                            let instance = instance_at_bar(&args[2])?;
                            let out = self.apply(Action::Edit {
                                edit: Edit::RemoveInstance { id: instance.id },
                            })?;
                            self.status = format!(
                                "Took {} off bar {} · {} left{}",
                                section.name,
                                instance.start_step / 16 + 1,
                                instances.len() - 1,
                                if instance.overrides.is_empty() {
                                    ""
                                } else {
                                    " · what it played of its own went with it · u restores it"
                                }
                            );
                            return Ok(out);
                        }
                        "start" => {
                            ensure!(args.len() == 3, "Usage: :section NAME start BAR");
                            ensure!(
                                instances.len() == 1,
                                "'{}' is placed {} times · :section NAME move FROM_BAR TO_BAR",
                                section.name,
                                instances.len()
                            );
                            let start_step = bar_start_step(&args[2])?;
                            (
                                // Moved whole: what the instance plays of its own goes with it.
                                SectionInstance {
                                    start_step,
                                    ..instances[0].clone()
                                },
                                format!("Moved {} to bar {}", section.name, start_step / 16 + 1),
                            )
                        }
                        "move" => {
                            ensure!(args.len() == 4, "Usage: :section NAME move FROM_BAR TO_BAR");
                            let start_step = bar_start_step(&args[3])?;
                            (
                                SectionInstance {
                                    start_step,
                                    ..instance_at_bar(&args[2])?
                                },
                                format!("Moved {} to bar {}", section.name, start_step / 16 + 1),
                            )
                        }
                        _ => unreachable!(),
                    };
                    let mut edits = self.grow_song_to(instance.start_step + section.length_steps);
                    edits.push(Edit::PutInstance { instance });
                    let out = self.apply(Action::Transaction { edits })?;
                    self.status = label;
                    return Ok(out);
                }
                ensure!(args.len() == 3, "{SECTION_USAGE}");
                ensure!(
                    self.section_named(&args[0]).is_err(),
                    "Section '{}' exists · :section {} place BAR places it again",
                    args[0],
                    args[0]
                );
                let start_step = bar_start_step(&args[1])?;
                let length_steps = bars_length_steps(&args[2])?;
                let grow = self.grow_song_to(start_step + length_steps);
                if grow.is_empty() {
                    self.apply(Action::CreateSection {
                        name: args[0].clone(),
                        start_step,
                        length_steps,
                    })
                } else {
                    let ids = self.doc.fresh_ids(2)?;
                    let mut edits = grow;
                    edits.push(Edit::PutSection {
                        section: Section::new(ids[0], args[0].clone(), length_steps),
                    });
                    edits.push(Edit::PutInstance {
                        instance: SectionInstance {
                            id: ids[1],
                            section: ids[0],
                            start_step,
                            overrides: Vec::new(),
                        },
                    });
                    self.apply(Action::Transaction { edits })
                }
            }
            ArrangeVerb::End => {
                require_args(args, 1, ":end loop|stop|continue")?;
                let end = cadence_core::music::EndRule::parse(&args[0])
                    .context("Usage: :end loop|stop|continue")?;
                self.set_end_rule(end)
            }
            ArrangeVerb::Loop => match args.first().map(|s| s.to_ascii_lowercase()).as_deref() {
                None => self.toggle_song_loop(),
                Some("song" | "off") => self.disable_loop(),
                Some("clear" | "none" | "reset") => self.clear_loop_region(),
                Some(_) if args.len() == 2 => {
                    let start = bar_start_step(&args[0])?;
                    let length = bars_length_steps(&args[1])?;
                    ensure!(length > 0, "A loop is at least 1 bar long");
                    self.activate_loop((start, start.saturating_add(length)))
                }
                Some(_) => {
                    ensure!(
                        args.len() == 1,
                        "Usage: :loop [song|off|clear|SECTION|BAR BARS]"
                    );
                    let section = self.section_named(&args[0])?.id;
                    let placed = self.next_instance_of(section).with_context(|| {
                        format!("Section '{}' is not placed on the song", args[0])
                    })?;
                    self.activate_loop(placed.region())
                }
            },
            ArrangeVerb::Arrange => {
                ensure!(
                    args.len() <= 1,
                    "Usage: :arrange [placements|overview|roll]"
                );
                let view = match args.first().map(String::as_str) {
                    None => self.arrange_ui.view,
                    Some("placements") => ArrangeView::Placements,
                    Some("overview") => ArrangeView::Overview,
                    Some("roll") => ArrangeView::Roll,
                    _ => bail!("Use placements, overview or roll"),
                };
                self.apply(Action::SetArrangeView { view })
            }
            ArrangeVerb::InspectEvent => {
                require_args(args, 0, ":inspect-event")?;
                self.open_arrangement_inspection()
            }
        }
    }

    pub(crate) fn lane_command(&mut self, args: &[String]) -> Result<Outcome> {
        if args.is_empty() {
            return self.begin_workflow(WorkflowKind::Lane);
        }
        if args.len() == 1 {
            return self.apply(Action::CreateLane {
                name: args[0].clone(),
            });
        }
        let lane = self.lane_id(&args[0])?;
        match args[1].to_ascii_lowercase().as_str() {
            "add" => {
                ensure!(
                    (3..=5).contains(&args.len()),
                    "Usage: :lane LANE add PART [song|restart] [OFFSET]"
                );
                let part = self.part_id(&args[2])?;
                let mut phase = PhaseMode::Song;
                let mut offset_steps = 0;
                for word in &args[3..] {
                    match word.to_ascii_lowercase().as_str() {
                        "song" => phase = PhaseMode::Song,
                        "restart" => phase = PhaseMode::Restart,
                        other => {
                            offset_steps = other.parse().with_context(|| {
                                format!("{other} is not song, restart or an offset")
                            })?
                        }
                    }
                }
                self.apply(Action::AddLanePart {
                    lane,
                    entry: LanePart {
                        part,
                        phase,
                        offset_steps,
                    },
                })
            }
            "drop" => {
                ensure!(args.len() == 3, "Usage: :lane LANE drop PART");
                let part = self.part_id(&args[2])?;
                self.apply(Action::DropLanePart { lane, part })
            }
            _ => bail!("Usage: :lane NAME | :lane LANE add PART [song|restart] [OFFSET] | :lane LANE drop PART"),
        }
    }

    pub(crate) fn placement_command(&mut self, args: &[String]) -> Result<Outcome> {
        ensure!(
            !args.is_empty(),
            "Usage: :placement ID [start|length|phase|offset|part VALUE]"
        );
        let id = args[0].parse()?;
        if args.len() == 1 {
            return self.apply(Action::SelectPlacement { placement: id });
        }
        ensure!(args.len() == 3, "Usage: :placement ID FIELD VALUE");
        let block = self.block(id).context("Placement missing")?;
        let mut p = block.placement.clone();
        let edit = match args[1].as_str() {
            "start" => {
                p.start_step = bar_start_step(&args[2])?;
                self.put_placement(block.lane, p)?
            }
            "length" => {
                p.length_steps = bars_length_steps(&args[2])?;
                self.put_placement(block.lane, p)?
            }
            "part" => {
                p.part = self.part_id(&args[2])?;
                self.put_placement(block.lane, p)?
            }
            "phase" => {
                self.put_placement_clock(id, parse_block_phase(&args[2])?, block.offset_steps)?
            }
            "offset" => self.put_placement_clock(id, block.phase, args[2].parse()?)?,
            _ => bail!("Placement fields: start, length, phase, offset, part"),
        };
        self.apply(Action::Edit { edit })
    }
}

/// A key written as `ROOT [SCALE]`, such as `D4 minor`. The scale is minor when left out.
fn parse_key(words: &[String]) -> Result<cadence_core::material::Key> {
    let root_midi = cadence_core::music::parse_root_midi(&words[0]).context("Invalid key note")?;
    let scale_name = if words.len() > 1 {
        words[1..].join(" ")
    } else {
        "minor".into()
    };
    let scale = cadence_core::music::named_scale(&scale_name).context("Unknown scale")?;
    Ok(cadence_core::material::Key { root_midi, scale })
}

/// The first step of a one-based bar number, as commands write positions.
fn bar_start_step(bar: &str) -> Result<u32> {
    bar.parse::<u32>()?
        .checked_sub(1)
        .context("Bars start at 1")?
        .checked_mul(16)
        .context("Bar overflow")
}

/// A length written in bars, in steps.
fn bars_length_steps(bars: &str) -> Result<u32> {
    bars.parse::<u32>()?
        .checked_mul(16)
        .context("Length overflow")
}
