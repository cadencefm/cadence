//! Hardware controller LED/OLED feedback, inline MIDI badges, and Focused Smart Macro target resolution.
use crate::*;
use cadence_core::midi_map::{
    FeedbackProtocol, MidiFeedback, MidiPadMode, MidiTarget, TransportLedKind,
};
use cadence_core::music::note_name;

/// Pad note palette (`0..=127` per RGB channel) for `MidiPadMode::Notes`.
const NOTE_PAD_COLORS: [(u8, u8, u8); 8] = [
    (127, 28, 12),  // 1: Kick (warm red-orange)
    (127, 74, 8),   // 2: Rim (amber)
    (127, 114, 8),  // 3: Snare (gold)
    (96, 24, 127),  // 4: Clap (violet)
    (10, 118, 127), // 5: Closed Hat (cyan)
    (18, 74, 127),  // 6: Open Hat (sky blue)
    (48, 36, 127),  // 7: Tom (indigo)
    (14, 120, 62),  // 8: Cymbal (emerald)
];

use super::Surface;

pub(in crate::controller) struct Feedback {
    welcome: Option<String>,
    pads: [(String, (u8, u8, u8), bool); 8],
    transport: [(TransportLedKind, bool); 5],
}

impl Surface<'_> {
    /// Short inline badge text (`CC 74`, `M1·CC86`, etc.) for a parameter control row.
    pub fn midi_badge_for_param(&self, address: ParamRef) -> Option<String> {
        let effective = self.mappings();
        effective
            .iter()
            .filter(|(mapping, _)| self.resolve_target_param(mapping.target) == Some(address))
            .min_by_key(|(mapping, _)| matches!(mapping.target, MidiTarget::FocusedMacro { .. }))
            .map(|(mapping, _)| match mapping.target {
                MidiTarget::FocusedMacro { slot } => {
                    format!("M{}·{}", slot + 1, mapping.source.short_badge())
                }
                _ => mapping.source.short_badge(),
            })
    }

    /// Whether a Smart Macro slot (`FocusedMacro { slot }`, e.g. MiniLab 3 encoders 1–8)
    /// currently routes to Project Macro `slot` (0..8) rather than a focused-object param.
    pub fn focused_macro_resolves_project_macro(&self, slot: usize) -> Option<u8> {
        if slot >= cadence_core::macros::MAX_PROJECT_MACROS {
            return None;
        }
        if self.editor.macros_focused() {
            return Some(slot as u8);
        }
        let in_object_deck = self.editor.deck_focused()
            && matches!(self.workspace.detail(), Detail::Rack(_) | Detail::Effect(_));
        if !in_object_deck && self.project.macro_control(slot as u8).is_some() {
            return Some(slot as u8);
        }
        None
    }

    pub(crate) fn resolve_target_project_macro(&self, target: MidiTarget) -> Option<u8> {
        match self.resolve_target_param(target)? {
            ParamRef::Macro { index } => Some(index),
            _ => None,
        }
    }

    /// Short inline MIDI CC badge text (`CC 86`, `M1·CC 86`, etc.) for Project Macro `slot` (`0..8`).
    pub fn midi_badge_for_macro(&self, slot: usize) -> Option<String> {
        let index = u8::try_from(slot).ok()?;
        self.midi_badge_for_param(ParamRef::Macro { index })
    }

    /// Resolve up to 8 smart macro parameter targets for the user's current musical focus.
    pub fn focused_macro_targets(&self) -> &[(String, ParamRef)] {
        self.focused.get_or_init(|| self.build_focused_controls())
    }

    fn build_focused_controls(&self) -> Vec<(String, ParamRef)> {
        // 0. If Song Properties is open, expose Song Conductor Tempo & Feel.
        if self.editor.overlays().song_props().is_some() {
            return ConductorSlotParam::ALL
                .iter()
                .map(|&slot| {
                    let addr = ParamRef::Song { slot };
                    (self.parameters.param_label(addr), addr)
                })
                .collect();
        }

        // 1. If a Rack or Effect deck is focused, map its visible Param controls!
        if self.editor.deck_focused()
            && matches!(self.workspace.detail(), Detail::Rack(_) | Detail::Effect(_))
        {
            if let Detail::Rack(RackRef::Rack(rack_id)) = self.workspace.detail() {
                if self.workspace.rack_ui_for_rack(rack_id).tab == RackTab::Patchbay {
                    if let Some(zone) = self.workspace.active_rack_zone(self.project, rack_id) {
                        let out: Vec<(String, ParamRef)> = zone
                            .cables
                            .iter()
                            .take(cadence_core::macros::MAX_PROJECT_MACROS)
                            .map(|c| {
                                let addr = ParamRef::Cable {
                                    rack: rack_id,
                                    zone: zone.id,
                                    cable: c.id,
                                };
                                (self.parameters.param_label(addr), addr)
                            })
                            .collect();
                        if !out.is_empty() {
                            return out;
                        }
                    }
                }
            }
            let mut out = Vec::new();
            for c in self.controls().rows() {
                let maybe_addr = c.target.parameter().map(|address| (c.label, address));
                if let Some((label, addr)) = maybe_addr {
                    if addr.is_automatable()
                        && !addr.is_discrete()
                        && !out.iter().any(|(_, existing)| *existing == addr)
                    {
                        out.push((label, addr));
                        if out.len() >= cadence_core::macros::MAX_PROJECT_MACROS {
                            break;
                        }
                    }
                }
            }
            if !out.is_empty() {
                return out;
            }
        }

        // 1a. If Orbit Lens or Score's inline Section focus is active, map that section's
        // conductor slots + pinned section/instance values.
        let active_section_inst = if self.editor.deck_focused() {
            if let Detail::Orbit(inst_opt) = self.workspace.detail() {
                inst_opt.or_else(|| self.workspace.active_orbit_instance_id(self.project))
            } else {
                None
            }
        } else if self.workspace.arrange_canvas_focused() {
            if let crate::layout::ScoreInlineFocus::Section(sec_id) =
                self.workspace.score_state().inline_focus
            {
                self.playback
                    .document()
                    .resolve_placed_section_for_id(sec_id)
                    .map(|p| p.instance)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(inst_id) = active_section_inst {
            if let Some(placed) = self
                .playback
                .document()
                .resolve_placed_section_for_id(inst_id)
            {
                let mut out = Vec::new();
                for &slot in ConductorSlotParam::ALL {
                    let addr = ParamRef::Section {
                        section: placed.section,
                        slot,
                    };
                    if addr.is_automatable() {
                        out.push((self.parameters.param_label(addr), addr));
                        if out.len() >= cadence_core::macros::MAX_PROJECT_MACROS {
                            return out;
                        }
                    }
                }
                if let Some(sec) = self.project.section(placed.section) {
                    for &(addr, _) in &sec.values {
                        if addr.is_automatable() && !out.iter().any(|(_, a)| *a == addr) {
                            out.push((self.parameters.param_label(addr), addr));
                            if out.len() >= cadence_core::macros::MAX_PROJECT_MACROS {
                                return out;
                            }
                        }
                    }
                }
                if let Some(inst) = self.project.instance(placed.instance) {
                    for &(addr, _) in &inst.values {
                        if addr.is_automatable() && !out.iter().any(|(_, a)| *a == addr) {
                            out.push((self.parameters.param_label(addr), addr));
                            if out.len() >= cadence_core::macros::MAX_PROJECT_MACROS {
                                return out;
                            }
                        }
                    }
                }
                if !out.is_empty() {
                    return out;
                }
            }
        }

        // 1b. If Pattern deck or Composition Graph focuses a parameterized Node, map its NodeParams.
        let focused_node_id = if self.workspace.pattern_canvas_focused() {
            self.workspace.selection().node()
        } else if self.editor.graph_focused()
            && self.workspace.graph().mode() == GraphMode::Composition
        {
            match self.workspace.selected_composition_target(self.project) {
                Some(crate::view::CompositionTarget::Node(id)) => Some(id),
                _ => None,
            }
        } else {
            None
        };
        if let Some(node_id) = focused_node_id {
            if let Some(node) = self.project.node(node_id) {
                let out: Vec<(String, ParamRef)> = node
                    .body
                    .supported_params()
                    .iter()
                    .take(cadence_core::macros::MAX_PROJECT_MACROS)
                    .map(|&param| {
                        let addr = ParamRef::Node {
                            node: node_id,
                            param,
                        };
                        (self.parameters.param_label(addr), addr)
                    })
                    .collect();
                if !out.is_empty() {
                    return out;
                }
            }
        }

        // 2. If Mixer is focused, map the selected rack's out strip + send + chain effect params.
        if self.workspace.mixer_canvas_focused() {
            let mut out = Vec::new();
            let rack = self.workspace.selection().rack();
            let rack_name = crate::workspace::mixer::label(self.project, rack).to_string();
            out.push((
                format!("{rack_name} Gain"),
                ParamRef::Out {
                    rack,
                    param: OutParam::Gain,
                },
            ));
            out.push((
                format!("{rack_name} Pan"),
                ParamRef::Out {
                    rack,
                    param: OutParam::Pan,
                },
            ));
            if let RackRef::Rack(id) = rack {
                for (target, _) in crate::workspace::mixer::send_targets(self.project, id) {
                    let addr = ParamRef::Send { rack, target };
                    if addr.is_automatable() {
                        out.push((
                            format!(
                                "{rack_name} Send → {}",
                                crate::workspace::mixer::label(self.project, RackRef::Rack(target))
                            ),
                            addr,
                        ));
                        if out.len() >= cadence_core::macros::MAX_PROJECT_MACROS {
                            return out;
                        }
                    }
                }
            }
            for dev in self.project.rack_chain(rack).into_iter().flatten() {
                for &param in dev.params() {
                    let addr = ParamRef::Effect {
                        device: dev.id,
                        param,
                    };
                    if addr.is_automatable() {
                        out.push((format!("{} {}", dev.name, param.label()), addr));
                        if out.len() >= cadence_core::macros::MAX_PROJECT_MACROS {
                            return out;
                        }
                    }
                }
            }
            return out;
        }

        // 3. Otherwise map the active / selected Voice Rack's flagship musical performance controls!
        let rack_id = self
            .editor
            .jam_rack(self.project)
            .or_else(|| self.workspace.active_voice_rack(self.project))
            .or_else(|| {
                self.project
                    .racks
                    .iter()
                    .find(|r| r.is_voice())
                    .map(|r| r.id)
            });
        let Some(id) = rack_id else {
            return Vec::new();
        };
        let Some(rack_obj) = self.project.rack(id) else {
            return Vec::new();
        };
        let Some(voice) = rack_obj.voice_patch() else {
            return Vec::new();
        };
        let continuous = |target| {
            let address = ParamRef::from_voice(id, target);
            (voice.supports_automatable_param(target) && !address.is_discrete()).then_some(address)
        };
        let mut out: Vec<(String, ParamRef)> = Vec::new();
        // Prefer continuous performance pins first so hardware rotary knobs sweep smoothly
        // (e.g. Cutoff, Resonance, Env Mod, Drive, ADSR) instead of snapping enum selectors.
        for pin in &voice.panel_pins {
            if let Some(addr) = continuous(pin.target) {
                out.push((format!("{} · {}", rack_obj.name, pin.display_label()), addr));
                if out.len() >= cadence_core::macros::MAX_PROJECT_MACROS {
                    return out;
                }
            }
        }
        if let Some(zone) = voice.zones.get(self.workspace.active_zone_index(id, voice)) {
            for m in &zone.modules {
                for &param in m.kind.tag().params() {
                    let ip = InstrumentParam::Module {
                        zone: zone.id,
                        module: m.id,
                        param,
                    };
                    if let Some(addr) = continuous(ip) {
                        if !out.iter().any(|(_, a)| *a == addr) {
                            out.push((
                                format!("{} · {} {}", rack_obj.name, m.name, param.label()),
                                addr,
                            ));
                            if out.len() >= cadence_core::macros::MAX_PROJECT_MACROS {
                                return out;
                            }
                        }
                    }
                }
            }
        }
        for param in RackParam::ALL {
            let addr = ParamRef::Rack { rack: id, param };
            if !out.iter().any(|(_, a)| *a == addr) {
                out.push((format!("{} · {}", rack_obj.name, param.label()), addr));
                if out.len() >= cadence_core::macros::MAX_PROJECT_MACROS {
                    return out;
                }
            }
        }
        out
    }

    /// Resolve the `ParamRef` for a `MidiTarget` (direct Param, FocusedMacro, or LaneGain).
    pub(crate) fn resolve_target_param(&self, target: MidiTarget) -> Option<ParamRef> {
        match target {
            MidiTarget::Param { address } => Some(address),
            MidiTarget::ProjectMacro { slot }
                if slot < cadence_core::macros::MAX_PROJECT_MACROS =>
            {
                Some(ParamRef::Macro { index: slot as u8 })
            }
            MidiTarget::FocusedMacro { slot } => self
                .focused_macro_resolves_project_macro(slot)
                .map(|index| ParamRef::Macro { index })
                .or_else(|| self.focused_macro_targets().get(slot).map(|(_, a)| *a)),
            MidiTarget::LaneGain { lane_index } => {
                self.lane_rack_ref(lane_index).map(|rack| ParamRef::Out {
                    rack,
                    param: OutParam::Gain,
                })
            }
            _ => None,
        }
    }

    fn lane_rack_ref(&self, lane_index: usize) -> Option<RackRef> {
        let lane = self.project.lanes.get(lane_index)?;
        self.project
            .rack(lane.rack)
            .map(|_| RackRef::Rack(lane.rack))
    }

    pub(crate) fn current_section_index(&self) -> Option<usize> {
        let step = if self.playback.performance().playing {
            self.playback.song_step_heard() as u32
        } else {
            self.workspace.arrange().step
        };
        let heard = self.playback.document().section_heard_at(u64::from(step))?;
        self.project
            .sections
            .iter()
            .position(|section| section.id == heard)
    }

    /// Compute the 8 RGB pad colors (`0..=127` per channel) for both hardware LEDs and the GPU MIDI Deck.
    pub fn compute_pad_states(&self) -> [(String, (u8, u8, u8), bool); 8] {
        let profile = self.hardware.active_midi_profile();
        let active_sec = self.current_section_index();
        let pending_section = self
            .playback
            .performance()
            .pending_timeline()
            .and_then(|(_, seg)| self.playback.document().section_starting_at(seg.song));
        std::array::from_fn(|i| match self.hardware.config().midi_pad_mode {
            MidiPadMode::Sections => {
                if let Some(sec) = self.project.sections.get(i) {
                    let is_active = active_sec == Some(i);
                    let is_pending = pending_section == Some(sec.id);
                    let rgb = if is_pending {
                        (127, 92, 0)
                    } else if is_active {
                        (0, 127, 48)
                    } else {
                        (14, 62, 92)
                    };
                    (sec.name.clone(), rgb, is_active || is_pending)
                } else {
                    (format!("Sec {}", i + 1), (6, 6, 10), false)
                }
            }
            MidiPadMode::Mutes => {
                if let Some(lane) = self.project.lanes.get(i) {
                    let muted = self.playback.stage().effective_lane_flag(
                        self.playback.document(),
                        lane.id,
                        crate::live_session::MixFlag::Mute,
                    );
                    let solo = self.playback.stage().effective_lane_flag(
                        self.playback.document(),
                        lane.id,
                        crate::live_session::MixFlag::Solo,
                    );
                    let rgb = if muted {
                        (127, 16, 16)
                    } else if solo {
                        (127, 108, 0)
                    } else {
                        (10, 112, 96)
                    };
                    (lane.name.clone(), rgb, !muted)
                } else {
                    (format!("Lane {}", i + 1), (4, 4, 8), false)
                }
            }
            MidiPadMode::Notes => {
                let note = profile.pad_notes[i];
                let held = self.hardware.capture().midi_holds(note);
                let rgb = if held {
                    (127, 127, 127)
                } else {
                    NOTE_PAD_COLORS[i]
                };
                // If active Voice Rack has multiple zones (e.g. Drum Kit), show the matching zone name!
                let zone_name = self
                    .editor
                    .jam_rack(self.project)
                    .or_else(|| self.workspace.active_voice_rack(self.project))
                    .and_then(|id| self.project.voice_patch(id))
                    .filter(|v| v.zones.len() > 1)
                    .and_then(|v| {
                        v.zones
                            .iter()
                            .find(|z| (z.low_midi..=z.high_midi).contains(&note))
                            .map(|z| z.name.clone())
                    })
                    .unwrap_or_else(|| note_name(note));
                (zone_name, rgb, held)
            }
        })
    }

    pub(in crate::controller) fn lights(&self, force: bool) -> Option<Feedback> {
        if self.hardware.active_midi_feedback_protocol() == FeedbackProtocol::None {
            return None;
        }
        Some(Feedback {
            welcome: force.then(|| self.project.title.to_string()),
            pads: self.compute_pad_states(),
            transport: [
                (
                    TransportLedKind::Loop,
                    self.playback.playing_loop().is_some(),
                ),
                (TransportLedKind::Stop, !self.playback.playing()),
                (TransportLedKind::Play, self.playback.playing()),
                (
                    TransportLedKind::Record,
                    self.hardware.capture().midi().recording(),
                ),
                (
                    TransportLedKind::Tap,
                    self.hardware.capture().midi().tapping(),
                ),
            ],
        })
    }
}

impl Feedback {
    pub(in crate::controller::hardware) fn emit(
        self,
        capture: &mut CaptureSession,
        out: &mut Vec<MidiFeedback>,
    ) {
        if let Some(title) = self.welcome {
            capture.reset_midi_feedback();
            out.push(MidiFeedback::InitDawMode(true));
            out.push(MidiFeedback::Display {
                line1: "Cadence".into(),
                line2: title,
                value_bar: None,
            });
        }
        for (i, (_, rgb, _)) in self.pads.into_iter().enumerate() {
            if capture.midi_pad_changed(i, rgb) {
                out.push(MidiFeedback::PadRgb {
                    index: i as u8,
                    r: rgb.0,
                    g: rgb.1,
                    b: rgb.2,
                })
            }
        }
        for (i, (kind, active)) in self.transport.into_iter().enumerate() {
            if capture.midi_transport_changed(i, active) {
                out.push(MidiFeedback::TransportLed { kind, active })
            }
        }
    }
}
