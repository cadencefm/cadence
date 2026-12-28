//! Momentary live performance controls, routed after text and modal capture.
use super::*;
use crate::verbs::ObjectVerb;

impl App {
    /// Handle an Alt live-performance chord, or return `None` for keys outside the live layer.
    pub(crate) fn handle_alt(&mut self, key: KeyEvent) -> Option<Result<Outcome>> {
        use crate::commands::performance::LiveVerb as Live;
        let repeat = key.kind == KeyEventKind::Repeat;
        let code = match key.code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            other => other,
        };
        let Some(verb) = Live::resolve(code) else {
            let KeyCode::Char(c) = code else {
                return None;
            };
            if !SECTION_KEYS.contains(&c) && !LANE_KEYS.contains(&c) {
                return None;
            }
            if repeat {
                return Some(Ok(Outcome::default()));
            }

            return Some(if SECTION_KEYS.contains(&c) {
                self.number_key(c)
            } else {
                self.open_lane_layer(c)
            });
        };
        if repeat {
            return Some(Ok(Outcome::default()));
        }
        let every = matches!(key.code,KeyCode::Char(letter) if letter.is_ascii_uppercase())
            || key.modifiers.contains(KeyModifiers::SHIFT);
        let result = match verb {
            Live::Mute if every => self.clear_every_lane_flag(false, "Unmuted every lane"),
            Live::Solo if every => self.clear_every_lane_flag(true, "Cleared every solo"),
            Live::Release if every => self.release_all(None),
            Live::Keep if every => self.keep_all_overrides(),
            Live::Keep if self.take_focused() => self.keep_take_selection(),
            Live::Keep => self
                .focused_lane()
                .context("Name a lane to keep")
                .and_then(|lane| self.keep_override(lane)),
            Live::Mute => self
                .live_target("mute")
                .and_then(|target| self.run_object_command(ObjectVerb::Switch.on(target))),
            Live::Solo => self
                .live_target("solo")
                .and_then(|target| self.run_object_command(ObjectVerb::Solo.on(target))),
            Live::Release => self
                .focused_lane()
                .context("Name a lane to release")
                .and_then(|lane| self.release_lane(lane, None)),
            Live::Stage => self.toggle_staging(),
        };
        Some(result)
    }

    /// The lane named last. In the Mixer it is the selected Rack until a lane is named.
    fn live_target(&self, action: &str) -> Result<EntityRef> {
        if self.mixer_canvas_focused() && self.input().focused_lane().is_none() {
            let rack = self.selected_rack();
            ensure!(self.out_strip(rack).is_some(), "Select a Rack");
            return Ok(EntityRef::Rack(rack));
        }
        let lane = self
            .focused_lane()
            .with_context(|| format!("Name a lane to {action}"))?;
        ensure!(self.lane(lane).is_some(), "Lane missing");
        Ok(EntityRef::Lane(lane))
    }

    /// Alt+Enter starts staging; when staging is empty it exits cleanly (matching `S`);
    /// when changes are staged it opens the Stage finish prompt (and a repeat Alt+Enter fires).
    fn toggle_staging(&mut self) -> Result<Outcome> {
        let in_stage_radial = self
            .radial()
            .is_some_and(|r| r.leader() == Some(crate::RadialLeader::Stage));
        match self.session().staging() {
            None => self.start_staging(),
            Some([]) => {
                if in_stage_radial {
                    self.close_radial();
                }
                let out = self.finish_staging(StageChoice::Discard)?;
                self.set_status("Exited staging");
                Ok(out)
            }
            Some(_) if in_stage_radial => {
                self.close_radial();
                self.finish_staging(StageChoice::Fire)
            }
            Some(_) => {
                self.open_leader_radial(crate::RadialLeader::Stage);
                Ok(Outcome::default())
            }
        }
    }
}
