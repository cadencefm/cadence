//! Momentary live performance controls, routed after text and modal capture.
use super::*;
use crate::live_session::{MixFlag, SwitchIntent};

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
            Live::Mute if every => self.clear_every_lane_flag(MixFlag::Mute),
            Live::Solo if every => self.clear_every_lane_flag(MixFlag::Solo),
            Live::Release if every => self.release_all(None),
            Live::Keep if every => self.keep_all_overrides(),
            Live::Keep if self.take_focused() => self.keep_take_selection(),
            Live::Keep => self
                .focused_lane()
                .context("Name a lane to keep")
                .and_then(|lane| self.keep_override(lane)),
            Live::Mute => self.toggle_focused_flag(MixFlag::Mute),
            Live::Solo => self.toggle_focused_flag(MixFlag::Solo),
            Live::Release => self
                .focused_lane()
                .context("Name a lane to release")
                .and_then(|lane| self.release_lane(lane, None)),
            Live::Stage => self.toggle_stage_key(),
        };
        Some(result)
    }

    /// In the Mixer, switches act on the selected Rack until a lane is named.
    fn toggle_focused_flag(&mut self, flag: MixFlag) -> Result<Outcome> {
        if self.mixer_canvas_focused() && self.input().focused_lane().is_none() {
            let rack = self.selected_rack();
            ensure!(self.out_strip(rack).is_some(), "Select a Rack");
            return self.switch_rack(rack, flag, SwitchIntent::Toggle);
        }
        let lane = self.focused_lane().context(match flag {
            MixFlag::Mute => "Name a lane to mute",
            MixFlag::Solo => "Name a lane to solo",
        })?;
        self.switch_lane(lane, flag, SwitchIntent::Toggle)
    }
}
