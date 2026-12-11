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

impl App {
    /// Short inline badge text (`CC 74`, `M1·CC86`, etc.) for a parameter control row.
    pub fn midi_badge_for_param(&self, address: ParamRef) -> Option<String> {
        let effective = self.effective_midi_mappings();
        // Direct explicit mapping wins.
        if let Some((m, _)) = effective
            .iter()
            .find(|(m, _)| m.target == MidiTarget::Param { address })
        {
            return Some(m.source.short_badge());
        }
        // Otherwise check if this parameter is currently bound to a Focused Smart Macro slot.
        let macros = self.focused_macro_targets();
        if let Some(slot) = macros.iter().position(|(_, addr)| *addr == address) {
            if let Some((m, _)) = effective
                .iter()
                .find(|(m, _)| m.target == MidiTarget::FocusedMacro { slot })
            {
                return Some(format!("M{}·{}", slot + 1, m.source.short_badge()));
            }
        }
        None
    }

    /// Whether a Smart Macro slot (`FocusedMacro { slot }`, e.g. MiniLab 3 encoders 1–8)
    /// currently routes to Project Macro `slot` (0..8) rather than a focused-object param.
    pub fn focused_macro_resolves_project_macro(&self, slot: usize) -> Option<u8> {
        if slot >= cadence_core::macros::MAX_PROJECT_MACROS {
            return None;
        }
        if self.macros_focused() {
            return Some(slot as u8);
        }
        let in_object_deck =
            self.deck_focused() && matches!(self.detail, Detail::Rack(_) | Detail::Effect(_));
        if !in_object_deck && self.doc.project().macro_control(slot as u8).is_some() {
            return Some(slot as u8);
        }
        None
    }

    /// Resolve a `MidiTarget` to a Project Macro slot (`0..8`), if applicable.
    pub(crate) fn resolve_target_project_macro(&self, target: MidiTarget) -> Option<u8> {
        match target {
            MidiTarget::ProjectMacro { slot }
                if slot < cadence_core::macros::MAX_PROJECT_MACROS =>
            {
                Some(slot as u8)
            }
            MidiTarget::FocusedMacro { slot } => self.focused_macro_resolves_project_macro(slot),
            _ => None,
        }
    }

    /// Short inline MIDI CC badge text (`CC 86`, `M1·CC 86`, etc.) for Project Macro `slot` (`0..8`).
    pub fn midi_badge_for_macro(&self, slot: usize) -> Option<String> {
        let effective = self.effective_midi_mappings();
        if let Some((m, _)) = effective
            .iter()
            .find(|(m, _)| m.target == MidiTarget::ProjectMacro { slot })
        {
            return Some(m.source.short_badge());
        }
        if let Some((m, _)) = effective
            .iter()
            .find(|(m, _)| m.target == MidiTarget::FocusedMacro { slot })
        {
            return Some(m.source.short_badge());
        }
        None
    }

    /// Resolve up to 8 smart macro parameter targets for the user's current musical focus.
    pub fn focused_macro_targets(&self) -> Vec<(String, ParamRef)> {
        // 0. If Song Properties is open, expose Song Conductor Tempo & Feel.
        if self.overlays.song_props().is_some() {
            return ConductorSlotParam::ALL
                .iter()
                .map(|&slot| {
                    let addr = ParamRef::Song { slot };
                    (self.param_label(addr), addr)
                })
                .collect();
        }

        // 1. If a Rack or Effect deck is focused, map its visible Param controls!
        if self.deck_focused() && matches!(self.detail, Detail::Rack(_) | Detail::Effect(_)) {
            if let Detail::Rack(RackRef::Rack(rack_id)) = self.detail {
                if self.rack_ui_for(rack_id).tab == RackTab::Patchbay {
                    if let Some(zone) = self.active_rack_zone(rack_id) {
                        let out: Vec<(String, ParamRef)> = zone
                            .cables
                            .iter()
                            .take(8)
                            .map(|c| {
                                let addr = ParamRef::Cable {
                                    rack: rack_id,
                                    zone: zone.id,
                                    cable: c.id,
                                };
                                (self.param_label(addr), addr)
                            })
                            .collect();
                        if !out.is_empty() {
                            return out;
                        }
                    }
                }
            }
            let mut out = Vec::new();
            for c in self.control_descriptors() {
                let maybe_addr = match c.target {
                    ControlTarget::Param(addr)
                    | ControlTarget::SectionValue { address: addr, .. }
                    | ControlTarget::InstanceValue { address: addr, .. } => Some((c.label, addr)),
                    ControlTarget::Chain { node, .. } => self
                        .node(node)
                        .and_then(|n| n.body.primary_node_param())
                        .map(|param| {
                            let addr = ParamRef::Node { node, param };
                            (self.param_label(addr), addr)
                        }),
                    _ => None,
                };
                if let Some((label, addr)) = maybe_addr {
                    if addr.is_automatable() && !out.iter().any(|(_, existing)| *existing == addr) {
                        out.push((label, addr));
                        if out.len() >= 8 {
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
        let active_section_inst = if self.deck_focused() {
            if let Detail::Orbit(inst_opt) = self.detail {
                inst_opt.or_else(|| self.active_orbit_instance_id())
            } else {
                None
            }
        } else if self.arrange_canvas_focused() {
            if let crate::layout::ScoreInlineFocus::Section(sec_id) =
                self.workspace.score_state().inline_focus
            {
                self.resolve_placed_section_for_id(sec_id)
                    .map(|p| p.instance)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(inst_id) = active_section_inst {
            if let Some(placed) = self.resolve_placed_section_for_id(inst_id) {
                let mut out = Vec::new();
                for &slot in ConductorSlotParam::ALL {
                    let addr = ParamRef::Section {
                        section: placed.section,
                        slot,
                    };
                    if addr.is_automatable() {
                        out.push((self.param_label(addr), addr));
                        if out.len() >= 8 {
                            return out;
                        }
                    }
                }
                if let Some(sec) = self.doc.project().section(placed.section) {
                    for &(addr, _) in &sec.values {
                        if addr.is_automatable() && !out.iter().any(|(_, a)| *a == addr) {
                            out.push((self.param_label(addr), addr));
                            if out.len() >= 8 {
                                return out;
                            }
                        }
                    }
                }
                if let Some(inst) = self.doc.project().instance(placed.instance) {
                    for &(addr, _) in &inst.values {
                        if addr.is_automatable() && !out.iter().any(|(_, a)| *a == addr) {
                            out.push((self.param_label(addr), addr));
                            if out.len() >= 8 {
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
        let focused_node_id = if self.pattern_canvas_focused() {
            self.selected_node
        } else if self.graph_focused() && self.view_state.graph_mode == GraphMode::Composition {
            match self.selected_composition_target() {
                Some(crate::view::CompositionTarget::Node(id)) => Some(id),
                _ => None,
            }
        } else {
            None
        };
        if let Some(node_id) = focused_node_id {
            if let Some(node) = self.node(node_id) {
                let out: Vec<(String, ParamRef)> = node
                    .body
                    .supported_params()
                    .iter()
                    .take(8)
                    .map(|&param| {
                        let addr = ParamRef::Node {
                            node: node_id,
                            param,
                        };
                        (self.param_label(addr), addr)
                    })
                    .collect();
                if !out.is_empty() {
                    return out;
                }
            }
        }

        // 2. If Mixer is focused, map the selected rack's out strip + send + chain effect params.
        if self.mixer_canvas_focused() {
            let mut out = Vec::new();
            let rack = self.selected_rack();
            let rack_name = self.rack_name(rack).to_string();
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
                for (target, _) in self.rack_send_targets(id) {
                    let addr = ParamRef::Send { rack, target };
                    if addr.is_automatable() {
                        out.push((
                            format!(
                                "{rack_name} Send → {}",
                                self.rack_name(RackRef::Rack(target))
                            ),
                            addr,
                        ));
                        if out.len() >= 8 {
                            return out;
                        }
                    }
                }
            }
            for dev in self.rack_chain(rack) {
                for &param in dev.params() {
                    let addr = ParamRef::Effect {
                        device: dev.id,
                        param,
                    };
                    if addr.is_automatable() {
                        out.push((format!("{} {}", dev.name, param.label()), addr));
                        if out.len() >= 8 {
                            return out;
                        }
                    }
                }
            }
            return out;
        }

        // 3. Otherwise map the active / selected Voice Rack's flagship musical performance controls!
        let rack_id = self
            .jam_rack()
            .or_else(|| self.selected_voice_rack_id())
            .or_else(|| {
                self.doc
                    .project()
                    .racks
                    .iter()
                    .find(|r| r.voice.is_some())
                    .map(|r| r.id)
            });
        let Some(id) = rack_id else {
            return Vec::new();
        };
        let Some(rack_obj) = self.rack(id) else {
            return Vec::new();
        };
        let Some(voice) = rack_obj.voice.as_ref() else {
            return Vec::new();
        };
        let is_continuous = |target: InstrumentParam| match target {
            InstrumentParam::Module { param, .. } => !param.is_discrete(),
            InstrumentParam::Zone { param, .. } => !param.is_discrete(),
            InstrumentParam::Rack { .. } | InstrumentParam::Cable { .. } => true,
        };
        let mut out: Vec<(String, ParamRef)> = Vec::new();
        // Prefer continuous performance pins first so hardware rotary knobs sweep smoothly
        // (e.g. Cutoff, Resonance, Env Mod, Drive, ADSR) instead of snapping enum selectors.
        for pin in &voice.panel_pins {
            if voice.supports_automatable_param(pin.target) && is_continuous(pin.target) {
                let addr = ParamRef::from_voice(id, pin.target);
                out.push((format!("{} · {}", rack_obj.name, pin.display_label()), addr));
                if out.len() >= 8 {
                    return out;
                }
            }
        }
        if let Some(zone) = voice.zones.get(self.active_zone_index(voice)) {
            for m in &zone.modules {
                for &param in m.kind.tag().params() {
                    let ip = InstrumentParam::Module {
                        zone: zone.id,
                        module: m.id,
                        param,
                    };
                    if voice.supports_automatable_param(ip) && !param.is_discrete() {
                        let addr = ParamRef::from_voice(id, ip);
                        if !out.iter().any(|(_, a)| *a == addr) {
                            out.push((
                                format!("{} · {} {}", rack_obj.name, m.name, param.label()),
                                addr,
                            ));
                            if out.len() >= 8 {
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
                if out.len() >= 8 {
                    return out;
                }
            }
        }
        for pin in &voice.panel_pins {
            if voice.supports_automatable_param(pin.target) {
                let addr = ParamRef::from_voice(id, pin.target);
                if !out.iter().any(|(_, a)| *a == addr) {
                    out.push((format!("{} · {}", rack_obj.name, pin.display_label()), addr));
                    if out.len() >= 8 {
                        break;
                    }
                }
            }
        }
        out
    }

    /// Resolve the `ParamRef` for a `MidiTarget` (direct Param, FocusedMacro, or LaneGain).
    pub(crate) fn resolve_target_param(&self, target: MidiTarget) -> Option<ParamRef> {
        match target {
            MidiTarget::Param { address } => Some(address),
            MidiTarget::FocusedMacro { slot } => {
                self.focused_macro_targets().get(slot).map(|(_, a)| *a)
            }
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
        let lane = self.doc.project().lanes.get(lane_index)?;
        self.rack(lane.rack).map(|_| RackRef::Rack(lane.rack))
    }

    pub(crate) fn current_section_index(&self) -> Option<usize> {
        let step = if self.session.perf.playing {
            self.song_step_heard() as u32
        } else {
            self.arrange_ui.step
        };
        let heard = self.section_heard_at(u64::from(step))?;
        self.doc
            .project()
            .sections
            .iter()
            .position(|section| section.id == heard)
    }

    /// Compute the 8 RGB pad colors (`0..=127` per channel) for both hardware LEDs and the GPU MIDI Deck.
    pub fn compute_pad_states(&self) -> [(String, (u8, u8, u8), bool); 8] {
        let profile = self.active_midi_profile();
        let active_sec = self.current_section_index();
        let pending_section = self
            .session
            .perf
            .pending_timeline()
            .and_then(|(_, seg)| self.section_starting_at(seg.song));
        std::array::from_fn(|i| match self.config.midi_pad_mode {
            MidiPadMode::Sections => {
                if let Some(sec) = self.doc.project().sections.get(i) {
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
                if let Some(lane) = self.doc.project().lanes.get(i) {
                    let muted = self.effective_lane_muted(lane.id);
                    let solo = self.effective_lane_solo(lane.id);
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
                let held = self.input.midi_held.iter().any(|&(n, _)| n == note);
                let rgb = if held {
                    (127, 127, 127)
                } else {
                    NOTE_PAD_COLORS[i]
                };
                // If active Voice Rack has multiple zones (e.g. Drum Kit), show the matching zone name!
                let zone_name = self
                    .jam_rack()
                    .or_else(|| self.selected_voice_rack_id())
                    .and_then(|id| self.voice_patch(id))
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

    /// Push only changed Pad RGB & Transport LED feedback packets onto `outcome.midi_feedback`.
    pub fn sync_midi_feedback(&mut self, outcome: &mut Outcome) {
        if self.active_midi_feedback_protocol() == FeedbackProtocol::None {
            return;
        }
        let pads = self.compute_pad_states();
        for (i, (_, rgb, _)) in pads.iter().enumerate() {
            if self.capture.midi.feedback_cache.pads[i] != Some(*rgb) {
                self.capture.midi.feedback_cache.pads[i] = Some(*rgb);
                outcome.midi_feedback.push(MidiFeedback::PadRgb {
                    index: i as u8,
                    r: rgb.0,
                    g: rgb.1,
                    b: rgb.2,
                });
            }
        }
        let transport_states = [
            (TransportLedKind::Loop, self.playing_loop().is_some()),
            (TransportLedKind::Stop, !self.session.perf.playing),
            (TransportLedKind::Play, self.session.perf.playing),
            (TransportLedKind::Record, self.capture.midi.record),
            (
                TransportLedKind::Tap,
                !self.capture.midi.tap_instants.is_empty(),
            ),
        ];
        for (idx, (kind, active)) in transport_states.into_iter().enumerate() {
            if self.capture.midi.feedback_cache.transport[idx] != Some(active) {
                self.capture.midi.feedback_cache.transport[idx] = Some(active);
                outcome
                    .midi_feedback
                    .push(MidiFeedback::TransportLed { kind, active });
            }
        }
    }

    /// Reset LED diff cache and emit full DAW handshake + welcome OLED + every pad & transport LED.
    pub fn force_midi_feedback_sync(&mut self) -> Vec<MidiFeedback> {
        self.capture.midi.feedback_cache.reset();
        let mut out = Outcome::default();
        if self.active_midi_feedback_protocol() != FeedbackProtocol::None {
            out.midi_feedback.push(MidiFeedback::InitDawMode(true));
            out.midi_feedback.push(MidiFeedback::Display {
                line1: "Cadence".into(),
                line2: self.doc.project().title.clone(),
                value_bar: None,
            });
            self.sync_midi_feedback(&mut out);
        }
        out.midi_feedback
    }
}
