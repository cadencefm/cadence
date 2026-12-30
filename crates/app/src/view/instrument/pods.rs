//! Semantic control-pod grouping and Ableton/Polymer-style Quick Strip module cards
//! for the Sound Rack (`RackLensView`) and Insert Effect (`EffectDeckView`) lenses.
use super::super::live_params::LiveParamCache;
use super::{ControlView, ModuleVisualView, RackModulePillView};
use crate::App;
use cadence_core::material::Id;
use cadence_core::mixer::{EffectKind, EffectParam};
use cadence_core::params::{format_pan, InstrumentParam, ParamRef, RackParam};
use cadence_core::rack::{
    ModuleKind, ModuleKindTag, ModuleParam, PitchTracking, RackModule, RackPatch, RackZone,
    ZoneParam,
};
use cadence_core::runtime::AudioSnapshot;

/// Labeled semantic cluster of rotary dials / discrete selector switches rendered as a recessed pod.
#[derive(Clone, Debug)]
pub struct ControlPodView {
    pub title: &'static str,
    pub controls: Vec<ControlView>,
}

/// Self-contained per-module card on the Rack Macro Circuit (`Quick`) overview:
/// header pill (click to drill into module), interactive 2D module plot on top, and that module's
/// own pinned/hero rotary dials & discrete switches clustered along the bottom of the same card.
#[derive(Clone, Debug)]
pub struct RackQuickCardView {
    pub module_id: u16,
    pub pill_slot: usize,
    pub kind: ModuleKindTag,
    pub tag: &'static str,
    pub title: String,
    pub subtitle: String,
    pub bypassed: bool,
    pub visual: ModuleVisualView,
    pub controls: Vec<ControlView>,
}

/// One live audio or CV patch wire connecting cards on the Rack Macro Circuit overview.
#[derive(Clone, Debug, PartialEq)]
pub struct RackQuickCableView {
    pub cable_id: u16,
    pub from_module: u16,
    /// Destination visible card module ID, or `None` when feeding the right-end `OUT` strip.
    pub to_module: Option<u16>,
    pub is_cv: bool,
    pub amount: f32,
}

/// Stereo FX chain card surfaced inline on every Sound Rack (compact chip + tall live DSP card
/// with pre-sampled visual plot and curated primary rotary dials).
#[derive(Clone, Debug)]
pub struct RackInsertCardView {
    pub device_id: Id,
    pub name: String,
    pub kind_badge: &'static str,
    pub bypassed: bool,
    pub active: bool,
    pub gr_db: f32,
    pub visual: super::super::EffectVisualView,
    pub hero_controls: Vec<ControlView>,
}

/// One outgoing bipolar modulation link from a rack-level modulator (`Lfo`/`Env`) to a parameter
/// on the same Sound Rack (`Out`, `Send`, or stereo `Effect`).
#[derive(Clone, Debug)]
pub struct RackModLinkView {
    pub link_id: u16,
    pub target_label: String,
    pub amount_control: ControlView,
}

/// Rack-level control-rate modulator (`Lfo` or `Env`) card surfaced inline on any Sound Rack
/// (`Voice`, `Bus`, `Return`, or `Master`) for both tall overview cards and full in-place editing.
#[derive(Clone, Debug)]
pub struct RackModCardView {
    pub mod_id: u16,
    pub name: String,
    pub is_lfo: bool,
    pub tag: &'static str,
    pub bypassed: bool,
    pub active: bool,
    pub trigger_lane_label: String,
    pub visual: ModuleVisualView,
    pub hero_controls: Vec<ControlView>,
    pub pods: Vec<ControlPodView>,
    pub links: Vec<RackModLinkView>,
}

/// Group a rack-level modulator's controls into labeled bottom pods matching Voice module panels.
pub(in crate::view) fn build_rack_mod_pods(
    is_lfo: bool,
    controls: &[ControlView],
) -> Vec<ControlPodView> {
    let mod_controls: Vec<ControlView> = controls
        .iter()
        .filter(|c| matches!(c.module, "LFO" | "ENV"))
        .cloned()
        .collect();
    if mod_controls.is_empty() {
        return Vec::new();
    }
    if is_lfo {
        vec![ControlPodView {
            title: "LFO OSCILLATOR",
            controls: mod_controls,
        }]
    } else {
        vec![ControlPodView {
            title: "ENVELOPE CONTOUR",
            controls: mod_controls,
        }]
    }
}

/// Determine which module in `zone` owns a `PanelPin` target (`Module` directly, or `Cable`
/// attached to its destination synthesis stage — e.g. `Env Mod` cable on a `Filter` card).
pub(crate) fn pin_owner_module_id(zone: &RackZone, target: InstrumentParam) -> Option<u16> {
    match target {
        InstrumentParam::Module {
            zone: z_id, module, ..
        } if z_id == zone.id && zone.module(module).is_some() => Some(module),
        InstrumentParam::Cable { zone: z_id, cable } if z_id == zone.id => {
            let c = zone.cable(cable)?;
            if zone
                .module(c.to_module)
                .is_some_and(|m| m.kind.tag() != ModuleKindTag::Out)
            {
                Some(c.to_module)
            } else {
                zone.module(c.from_module).map(|m| m.id)
            }
        }
        _ => None,
    }
}

/// Curated default hero parameters surfaced on a Quick Strip module card when fewer than 2
/// parameters on that module were explicitly pinned in `rack.panel_pins`.
pub(crate) fn curated_hero_params(kind: ModuleKindTag) -> &'static [ModuleParam] {
    match kind {
        ModuleKindTag::Vco => &[ModuleParam::Waveform, ModuleParam::Tune, ModuleParam::Level],
        ModuleKindTag::Sampler => &[
            ModuleParam::RootMidi,
            ModuleParam::CoarseTune,
            ModuleParam::Level,
        ],
        ModuleKindTag::Noise => &[
            ModuleParam::NoiseColor,
            ModuleParam::HighpassHz,
            ModuleParam::LowpassHz,
        ],
        ModuleKindTag::Env => &[
            ModuleParam::Attack,
            ModuleParam::Decay,
            ModuleParam::Release,
        ],
        ModuleKindTag::Lfo => &[
            ModuleParam::LfoShape,
            ModuleParam::LfoRate,
            ModuleParam::LfoSync,
        ],
        ModuleKindTag::Filter => &[
            ModuleParam::Cutoff,
            ModuleParam::Resonance,
            ModuleParam::Drive,
        ],
        ModuleKindTag::Vca => &[ModuleParam::VcaGain, ModuleParam::VcaBias],
        ModuleKindTag::Drive => &[ModuleParam::Drive, ModuleParam::ToneHz, ModuleParam::Mix],
        ModuleKindTag::LoFi => &[
            ModuleParam::Bits,
            ModuleParam::SampleRateHz,
            ModuleParam::Mix,
        ],
        ModuleKindTag::Resonator => &[
            ModuleParam::Structure,
            ModuleParam::ResonatorDecay,
            ModuleParam::Brightness,
        ],
        ModuleKindTag::Out => &[ModuleParam::GainDb, ModuleParam::Pan],
    }
}

/// Ordered list of non-`Out` module IDs in `zone` that appear as side-by-side cards on the
/// Rack `Quick` (`Rack Strip`) overview, sorted left-to-right in signal-flow column order.
pub(crate) fn quick_strip_module_ids(rack: &RackPatch, zone: &RackZone) -> Vec<u16> {
    let mut selected: Vec<(usize, &RackModule)> = Vec::new();
    for (idx, m) in zone.modules.iter().enumerate() {
        if m.kind.tag() == ModuleKindTag::Out {
            continue;
        }
        let has_pin = rack
            .panel_pins
            .iter()
            .any(|p| pin_owner_module_id(zone, p.target) == Some(m.id));
        if has_pin {
            selected.push((idx, m));
        }
    }

    if selected.is_empty() {
        for (idx, m) in zone.modules.iter().enumerate() {
            if m.kind.tag() != ModuleKindTag::Out {
                selected.push((idx, m));
            }
        }
    } else if selected.len() < 3 {
        // Ensure core synthesis stages (primary sound source, filter, envelope) appear as cards
        // even when a preset only pinned controls on a subset of stages.
        for pred in [
            |t: ModuleKindTag| {
                matches!(
                    t,
                    ModuleKindTag::Vco
                        | ModuleKindTag::Sampler
                        | ModuleKindTag::Noise
                        | ModuleKindTag::Resonator
                )
            },
            |t: ModuleKindTag| t == ModuleKindTag::Filter,
            |t: ModuleKindTag| t == ModuleKindTag::Env,
        ] {
            if selected.len() >= 3 {
                break;
            }
            if !selected.iter().any(|(_, m)| pred(m.kind.tag())) {
                if let Some((idx, m)) = zone
                    .modules
                    .iter()
                    .enumerate()
                    .find(|(_, m)| pred(m.kind.tag()))
                {
                    selected.push((idx, m));
                }
            }
        }
    }

    selected.sort_by_key(|(idx, m)| (m.kind.column(), *idx));
    selected.into_iter().map(|(_, m)| m.id).collect()
}

/// Extra fallback `InstrumentParam` descriptors appended after `panel_pins` and `RackParam::ALL`
/// on `RackTab::Panel` slot 0 so every Quick Strip card and `OUT` strip control has an
/// authoritative `control_index` in `InstrumentDeckView::controls` without altering `panel_pins`.
pub(crate) fn rack_quick_fallback_params(
    rack: &RackPatch,
    zone: &RackZone,
) -> Vec<InstrumentParam> {
    let mut extra = Vec::new();
    let already_has = |target: InstrumentParam, extra: &[InstrumentParam]| -> bool {
        rack.panel_pins.iter().any(|p| p.target == target) || extra.contains(&target)
    };

    for mid in quick_strip_module_ids(rack, zone) {
        let Some(m) = zone.module(mid) else {
            continue;
        };
        let pinned_count = rack
            .panel_pins
            .iter()
            .filter(|p| pin_owner_module_id(zone, p.target) == Some(mid))
            .count();
        if pinned_count < 2 {
            let mut added = 0usize;
            for &param in curated_hero_params(m.kind.tag()) {
                if pinned_count + added >= 3 {
                    break;
                }
                let target = InstrumentParam::Module {
                    zone: zone.id,
                    module: mid,
                    param,
                };
                if !already_has(target, &extra) {
                    extra.push(target);
                    added += 1;
                }
            }
        }
    }

    if let Some(out_mod) = zone
        .modules
        .iter()
        .find(|m| m.kind.tag() == ModuleKindTag::Out)
    {
        for &param in curated_hero_params(ModuleKindTag::Out) {
            let target = InstrumentParam::Module {
                zone: zone.id,
                module: out_mod.id,
                param,
            };
            if !already_has(target, &extra) {
                extra.push(target);
            }
        }
    }

    extra
}

fn filter_mode_short(mode: cadence_core::rack::FilterMode) -> &'static str {
    use cadence_core::rack::FilterMode;
    match mode {
        FilterMode::LowPass => "LP",
        FilterMode::BandPass => "BP",
        FilterMode::HighPass => "HP",
        FilterMode::AcidLowPass => "Acid",
        FilterMode::LowPass6 => "LP6",
    }
}

fn compact_card_hz(hz: f32) -> String {
    let abs = hz.abs();
    if abs >= 999.5 {
        let khz = hz / 1_000.0;
        if khz.abs() >= 10.0 {
            format!("{khz:.0}k")
        } else {
            format!("{khz:.1}k")
        }
    } else if abs < 9.995 {
        format!("{hz:.1}Hz")
    } else {
        format!("{hz:.0}Hz")
    }
}

fn module_card_subtitle(module: &RackModule) -> String {
    match &module.kind {
        ModuleKind::Vco(v) => {
            if v.unison_voices > 1 {
                format!("{} · {}×", v.waveform.label(), v.unison_voices)
            } else {
                v.waveform.label().into()
            }
        }
        ModuleKind::Sampler(s) => s
            .path
            .as_deref()
            .and_then(|p| p.rsplit(['/', '\\']).next())
            .filter(|s| !s.is_empty())
            .unwrap_or("Empty")
            .to_string(),
        ModuleKind::Noise(n) => n.color.label().into(),
        ModuleKind::Env(e) => e.mode.label().into(),
        ModuleKind::Lfo(l) => {
            if l.sync {
                format!("{} · {:.0}st", l.shape.label(), l.division_steps)
            } else {
                format!("{} · {}", l.shape.label(), compact_card_hz(l.rate_hz))
            }
        }
        ModuleKind::Filter(f) => format!(
            "{} · {}",
            filter_mode_short(f.mode),
            compact_card_hz(f.cutoff_hz)
        ),
        ModuleKind::Vca(v) => format!("{:.0}%", v.gain * 100.0),
        ModuleKind::Drive(d) => d.mode.label().into(),
        ModuleKind::LoFi(l) => format!("{:.0}-bit", l.bits),
        ModuleKind::Resonator(r) => {
            if r.pitch_tracking == PitchTracking::Fixed {
                compact_card_hz(r.fixed_hz)
            } else {
                r.mode.label().into()
            }
        }
        ModuleKind::Out(o) => format!("{:+.1} dB · {}", o.gain_db, format_pan(o.pan)),
    }
}

fn strip_redundant_module_prefix(
    label: &str,
    zone_name: &str,
    module_name: &str,
    badge: &str,
) -> String {
    let mut cur = label.trim();
    loop {
        let mut stripped = false;
        for prefix in [zone_name, module_name, badge] {
            if !prefix.is_empty() && cur.len() > prefix.len() + 1 {
                let head = &cur[..prefix.len()];
                let rest = &cur[prefix.len()..];
                if head.eq_ignore_ascii_case(prefix)
                    && (rest.starts_with(' ') || rest.starts_with(" · "))
                {
                    let cleaned = rest.trim_start_matches([' ', '·']).trim();
                    if !cleaned.is_empty() {
                        cur = cleaned;
                        stripped = true;
                        break;
                    }
                }
            }
        }
        if !stripped {
            break;
        }
    }
    cur.to_string()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_quick_cards_and_out(
    app: &App,
    rack_id: Id,
    rack: &RackPatch,
    zone: &RackZone,
    modules: &[RackModulePillView],
    controls: &[ControlView],
    snapshot: &AudioSnapshot,
    query_time: f64,
    live_waveform: &[f32],
    live_cache: &mut LiveParamCache,
) -> (Vec<RackQuickCardView>, Vec<ControlView>) {
    let find_ctrl = |target: InstrumentParam| -> Option<ControlView> {
        let addr = ParamRef::from_voice(rack_id, target);
        controls.iter().find(|c| c.address == Some(addr)).cloned()
    };

    let card_ids = quick_strip_module_ids(rack, zone);
    let total_cards = card_ids.len();
    let mut cards = Vec::with_capacity(total_cards);

    for (card_idx, mid) in card_ids.into_iter().enumerate() {
        let Some(m) = zone.module(mid) else {
            continue;
        };
        let kind = m.kind.tag();
        let tag = kind.short_badge();
        let pill_slot = modules
            .iter()
            .position(|p| p.module_id == Some(mid))
            .unwrap_or(0);

        let mut card_controls: Vec<ControlView> = Vec::new();
        for pin in &rack.panel_pins {
            if pin_owner_module_id(zone, pin.target) == Some(mid) {
                if let Some(mut cv) = find_ctrl(pin.target) {
                    cv.label = strip_redundant_module_prefix(&cv.label, &zone.name, &m.name, tag);
                    if !card_controls
                        .iter()
                        .any(|x| x.control_index == cv.control_index)
                    {
                        card_controls.push(cv);
                    }
                }
            }
        }
        if card_controls.len() < 2 {
            for &param in curated_hero_params(kind) {
                if card_controls.len() >= 3 {
                    break;
                }
                let target = InstrumentParam::Module {
                    zone: zone.id,
                    module: mid,
                    param,
                };
                if let Some(mut cv) = find_ctrl(target) {
                    cv.label = param.label().into();
                    if !card_controls
                        .iter()
                        .any(|x| x.control_index == cv.control_index)
                    {
                        card_controls.push(cv);
                    }
                }
            }
        }

        let scope_wave = if card_idx + 1 == total_cards {
            live_waveform.to_vec()
        } else {
            Vec::new()
        };
        let (eff_mod, _) = app.live_effective_module(rack_id, zone.id, m, query_time, live_cache);
        let visual = app.build_module_visual(
            rack_id,
            rack,
            zone,
            Some(mid),
            snapshot,
            query_time,
            scope_wave,
            live_cache,
        );
        cards.push(RackQuickCardView {
            module_id: mid,
            pill_slot,
            kind,
            tag,
            title: m.name.clone(),
            subtitle: module_card_subtitle(&eff_mod),
            bypassed: m.bypassed,
            visual,
            controls: card_controls,
        });
    }

    let mut out_controls: Vec<ControlView> = Vec::new();
    let push_unique = |out: &mut Vec<ControlView>, cv: ControlView| {
        if !out.iter().any(|x| x.control_index == cv.control_index) {
            out.push(cv);
        }
    };

    // 1. Pinned Out module, Zone-level (e.g. Glide), or Rack-level pins.
    for pin in &rack.panel_pins {
        let is_out_pin = match pin.target {
            InstrumentParam::Module {
                zone: z_id, module, ..
            } if z_id == zone.id => zone
                .module(module)
                .is_some_and(|m| m.kind.tag() == ModuleKindTag::Out),
            InstrumentParam::Zone { zone: z_id, .. } => z_id == zone.id,
            InstrumentParam::Rack { .. } => true,
            _ => false,
        };
        if is_out_pin {
            if let Some(cv) = find_ctrl(pin.target) {
                push_unique(&mut out_controls, cv);
            }
        }
    }

    // 2. Ensure Gain & Pan from the zone's Out module are present in the right-end OUT strip.
    if let Some(out_mod) = zone
        .modules
        .iter()
        .find(|m| m.kind.tag() == ModuleKindTag::Out)
    {
        for &param in curated_hero_params(ModuleKindTag::Out) {
            if let Some(mut cv) = find_ctrl(InstrumentParam::Module {
                zone: zone.id,
                module: out_mod.id,
                param,
            }) {
                cv.label = param.label().into();
                push_unique(&mut out_controls, cv);
            }
        }
    }

    // 3. When no module cards exist (e.g. blank Modular patch), surface Rack bus controls.
    if cards.is_empty() && out_controls.is_empty() {
        for param in RackParam::ALL {
            if let Some(cv) = find_ctrl(InstrumentParam::Rack { param }) {
                push_unique(&mut out_controls, cv);
            }
        }
    }

    (cards, out_controls)
}

/// Project direct and transitive audio/CV signal wires between visible Macro Circuit cards
/// (and into the right-end `OUT` strip) so the connected Rack Circuit faithfully reflects
/// the real patchbay graph even when intermediate glue stages like `VCA` are collapsed.
pub(super) fn build_quick_cables(
    zone: &RackZone,
    cards: &[RackQuickCardView],
) -> Vec<RackQuickCableView> {
    use cadence_core::rack::InPort;
    use std::collections::{HashSet, VecDeque};

    if cards.is_empty() {
        return Vec::new();
    }
    let card_ids: HashSet<u16> = cards.iter().map(|c| c.module_id).collect();
    let out_ids: HashSet<u16> = zone
        .modules
        .iter()
        .filter(|m| m.kind.tag() == ModuleKindTag::Out)
        .map(|m| m.id)
        .collect();
    let is_mod_source = |mid: u16| -> bool {
        zone.module(mid)
            .is_some_and(|m| matches!(m.kind.tag(), ModuleKindTag::Env | ModuleKindTag::Lfo))
    };

    let mut result: Vec<RackQuickCableView> = Vec::new();
    let mut seen_edges: HashSet<(u16, Option<u16>, bool)> = HashSet::new();

    // 1. Direct cables between visible cards or from a visible card to Out.
    for c in &zone.cables {
        if !card_ids.contains(&c.from_module) {
            continue;
        }
        let target = if card_ids.contains(&c.to_module) && c.to_module != c.from_module {
            Some(c.to_module)
        } else if out_ids.contains(&c.to_module) {
            None
        } else {
            continue;
        };
        let is_cv = !matches!(c.to_port, InPort::In) || is_mod_source(c.from_module);
        if seen_edges.insert((c.from_module, target, is_cv)) {
            result.push(RackQuickCableView {
                cable_id: c.id,
                from_module: c.from_module,
                to_module: target,
                is_cv,
                amount: c.amount,
            });
        }
    }

    // 2. Transitive reachability across non-card intermediate modules (e.g., Filter -> VCA -> Out).
    for card in cards {
        let src = card.module_id;
        let src_is_mod = is_mod_source(src);
        let mut queue: VecDeque<(u16, bool, u16, f32, u8)> = VecDeque::new();
        let mut visited: HashSet<u16> = HashSet::new();
        visited.insert(src);
        for c in &zone.cables {
            if c.from_module == src
                && !card_ids.contains(&c.to_module)
                && !out_ids.contains(&c.to_module)
            {
                let cv = src_is_mod || !matches!(c.to_port, InPort::In);
                if visited.insert(c.to_module) {
                    queue.push_back((c.to_module, cv, c.id, c.amount, 1));
                }
            }
        }
        while let Some((mid, cv_so_far, first_cid, first_amt, depth)) = queue.pop_front() {
            if depth > 4 {
                continue;
            }
            for c in &zone.cables {
                if c.from_module != mid {
                    continue;
                }
                let cv = cv_so_far || !matches!(c.to_port, InPort::In);
                if card_ids.contains(&c.to_module) && c.to_module != src {
                    if seen_edges.insert((src, Some(c.to_module), cv)) {
                        result.push(RackQuickCableView {
                            cable_id: first_cid,
                            from_module: src,
                            to_module: Some(c.to_module),
                            is_cv: cv,
                            amount: first_amt,
                        });
                    }
                } else if out_ids.contains(&c.to_module) {
                    if seen_edges.insert((src, None, cv)) {
                        result.push(RackQuickCableView {
                            cable_id: first_cid,
                            from_module: src,
                            to_module: None,
                            is_cv: cv,
                            amount: first_amt,
                        });
                    }
                } else if visited.insert(c.to_module) {
                    queue.push_back((c.to_module, cv, first_cid, first_amt, depth + 1));
                }
            }
        }
    }

    result
}

fn module_param_pod_slot(kind: ModuleKindTag, param: ModuleParam) -> (&'static str, usize) {
    match kind {
        ModuleKindTag::Vco => match param {
            ModuleParam::UnisonVoices
            | ModuleParam::UnisonDetune
            | ModuleParam::UnisonWidth
            | ModuleParam::Phase => ("UNISON & PHASE", 1),
            _ => ("WAVE & PITCH", 0),
        },
        ModuleKindTag::Sampler => match param {
            ModuleParam::SampleStart
            | ModuleParam::SampleEnd
            | ModuleParam::LoopMode
            | ModuleParam::LoopStart
            | ModuleParam::LoopEnd
            | ModuleParam::LoopXfade => ("TRIM & LOOP", 1),
            _ => ("SAMPLE & PITCH", 0),
        },
        ModuleKindTag::Noise => match param {
            ModuleParam::HighpassHz | ModuleParam::LowpassHz => ("BAND SHAPING", 1),
            _ => ("COLOR & LEVEL", 0),
        },
        ModuleKindTag::Env => match param {
            ModuleParam::TriggerMode
            | ModuleParam::DelayMs
            | ModuleParam::Bursts
            | ModuleParam::BurstSpacingMs => ("TRIGGER & BURST", 1),
            _ => ("ENVELOPE", 0),
        },
        ModuleKindTag::Lfo => match param {
            ModuleParam::LfoRetrigger | ModuleParam::LfoBipolar => ("PHASE & POLARITY", 1),
            _ => ("RATE & SHAPE", 0),
        },
        ModuleKindTag::Filter => match param {
            ModuleParam::Drive
            | ModuleParam::KeyTrack
            | ModuleParam::VelAmount
            | ModuleParam::Mix => ("DRIVE & KEYTRACK", 1),
            _ => ("FILTER", 0),
        },
        ModuleKindTag::Vca => ("AMPLIFIER", 0),
        ModuleKindTag::Drive => match param {
            ModuleParam::ToneHz | ModuleParam::OutputDb | ModuleParam::Mix => ("TONE & OUTPUT", 1),
            _ => ("SATURATION", 0),
        },
        ModuleKindTag::LoFi => match param {
            ModuleParam::Mix => ("OUTPUT", 1),
            _ => ("DECIMATOR", 0),
        },
        ModuleKindTag::Resonator => match param {
            ModuleParam::Brightness | ModuleParam::Position | ModuleParam::Mix => {
                ("TIMBRE & MIX", 1)
            }
            _ => ("RESONATOR", 0),
        },
        ModuleKindTag::Out => ("OUTPUT STAGE", 0),
    }
}

fn compact_cable_pod_label(zone: &RackZone, active_mod_id: u16, cable_id: u16) -> Option<String> {
    let c = zone.cable(cable_id)?;
    let pair_count = zone
        .cables
        .iter()
        .filter(|x| x.from_module == c.from_module && x.to_module == c.to_module)
        .count();
    if c.from_module == active_mod_id {
        let to_name = zone
            .module(c.to_module)
            .map_or_else(|| format!("m{}", c.to_module), |m| m.name.clone());
        if pair_count > 1 || c.from_module == c.to_module {
            Some(format!("→ {to_name}.{}", c.to_port.slug()))
        } else {
            Some(format!("→ {to_name}"))
        }
    } else {
        let from_name = zone
            .module(c.from_module)
            .map_or_else(|| format!("m{}", c.from_module), |m| m.name.clone());
        if pair_count > 1 {
            Some(format!("{from_name} → {}", c.to_port.slug()))
        } else {
            Some(format!("{from_name} →"))
        }
    }
}

/// Partition a focused single Rack module's controls into:
/// 1. Bottom semantic core synthesis pods (`WAVE & PITCH` | `UNISON & PHASE`, etc.),
/// 2. Optional right-side `PATCH SENDS & ROUTING` pod for patchbay cable attenuverters, and
/// 3. Optional `Bus Out` channel selector pill rendered in the routing pod footer.
pub(super) fn build_focused_module_pods(
    zone: &RackZone,
    active_module: &RackModule,
    controls: &[ControlView],
) -> (
    Vec<ControlPodView>,
    Option<ControlPodView>,
    Option<ControlView>,
) {
    let kind = active_module.kind.tag();
    let mut pod0_title: &'static str = match kind {
        ModuleKindTag::Vco => "WAVE & PITCH",
        ModuleKindTag::Sampler => "SAMPLE & PITCH",
        ModuleKindTag::Noise => "COLOR & LEVEL",
        ModuleKindTag::Env => "ENVELOPE",
        ModuleKindTag::Lfo => "RATE & SHAPE",
        ModuleKindTag::Filter => "FILTER",
        ModuleKindTag::Vca => "AMPLIFIER",
        ModuleKindTag::Drive => "SATURATION",
        ModuleKindTag::LoFi => "DECIMATOR",
        ModuleKindTag::Resonator => "RESONATOR",
        ModuleKindTag::Out => "OUTPUT STAGE",
    };
    let mut pod1_title: &'static str = "CONTROLS";
    let mut pod0: Vec<ControlView> = Vec::new();
    let mut pod1: Vec<ControlView> = Vec::new();
    let mut cables: Vec<ControlView> = Vec::new();
    let mut bus_out: Option<ControlView> = None;

    for ctrl in controls {
        if ctrl.is_chain_item
            || matches!(
                ctrl.address,
                Some(ParamRef::Out { .. } | ParamRef::Send { .. })
            )
            || matches!(ctrl.module, "SENDS" | "DUCK")
            || (ctrl.module == "OUT" && ctrl.address.is_none())
        {
            continue;
        }
        if ctrl.module == "ROUTING" && ctrl.label == "Output" {
            let mut out_cv = ctrl.clone();
            out_cv.label = "Bus Out".into();
            bus_out = Some(out_cv);
            continue;
        }
        match ctrl.address {
            Some(ParamRef::Cable { cable, .. }) => {
                let mut cable_cv = ctrl.clone();
                if let Some(short) = compact_cable_pod_label(zone, active_module.id, cable) {
                    cable_cv.label = short;
                }
                cables.push(cable_cv);
            }
            Some(ParamRef::Module { param, .. }) => {
                let (title, slot) = module_param_pod_slot(kind, param);
                if slot == 0 {
                    pod0_title = title;
                    pod0.push(ctrl.clone());
                } else {
                    pod1_title = title;
                    pod1.push(ctrl.clone());
                }
            }
            Some(ParamRef::Zone { .. }) => {
                pod1_title = "VOICE & GLIDE";
                pod1.push(ctrl.clone());
            }
            _ => {
                // `SamplerSource` ("Sample") belongs at the start of `SAMPLE & PITCH`.
                pod0.push(ctrl.clone());
            }
        }
    }

    let mut core_pods = Vec::with_capacity(2);
    if !pod0.is_empty() {
        core_pods.push(ControlPodView {
            title: pod0_title,
            controls: pod0,
        });
    }
    if !pod1.is_empty() {
        core_pods.push(ControlPodView {
            title: pod1_title,
            controls: pod1,
        });
    }

    let routing_pod = if !cables.is_empty() || (kind == ModuleKindTag::Out && bus_out.is_some()) {
        Some(ControlPodView {
            title: "PATCH SENDS & ROUTING",
            controls: cables,
        })
    } else {
        None
    };

    (core_pods, routing_pod, bus_out)
}

/// Partition the `Rack · Zones` tab controls into labeled bottom semantic pods
/// (`ZONE RANGE & SAMPLE` | `VOICE & FILTER` | `OUTPUT`) below the 2D Zone Map.
pub(super) fn build_zone_pods(controls: &[ControlView]) -> Vec<ControlPodView> {
    let mut zone_range: Vec<ControlView> = Vec::new();
    let mut voice_filter: Vec<ControlView> = Vec::new();
    let mut output_pod: Vec<ControlView> = Vec::new();

    for ctrl in controls {
        if ctrl.is_chain_item
            || matches!(
                ctrl.address,
                Some(ParamRef::Out { .. } | ParamRef::Send { .. })
            )
            || matches!(ctrl.module, "SENDS" | "DUCK")
            || (ctrl.module == "OUT" && ctrl.address.is_none())
        {
            continue;
        }
        if ctrl.module == "ROUTING" && ctrl.label == "Output" {
            let mut bus_cv = ctrl.clone();
            bus_cv.label = "Bus Out".into();
            output_pod.push(bus_cv);
            continue;
        }
        match ctrl.address {
            Some(ParamRef::Zone {
                param: ZoneParam::Gain | ZoneParam::Pan,
                ..
            }) => {
                output_pod.push(ctrl.clone());
            }
            Some(ParamRef::Rack {
                param: RackParam::Gain,
                ..
            }) => {
                let mut cv = ctrl.clone();
                cv.label = "Rack Gain".into();
                output_pod.push(cv);
            }
            Some(ParamRef::Rack {
                param: RackParam::Pan,
                ..
            }) => {
                let mut cv = ctrl.clone();
                cv.label = "Rack Pan".into();
                output_pod.push(cv);
            }
            Some(ParamRef::Rack {
                param: RackParam::Tune | RackParam::Cutoff | RackParam::Resonance,
                ..
            }) => {
                voice_filter.push(ctrl.clone());
            }
            _ if ctrl.module == "VOICE" => {
                voice_filter.push(ctrl.clone());
            }
            _ => {
                zone_range.push(ctrl.clone());
            }
        }
    }

    let mut pods = Vec::with_capacity(3);
    if !zone_range.is_empty() {
        pods.push(ControlPodView {
            title: "ZONE RANGE & SAMPLE",
            controls: zone_range,
        });
    }
    if !voice_filter.is_empty() {
        pods.push(ControlPodView {
            title: "VOICE & FILTER",
            controls: voice_filter,
        });
    }
    if !output_pod.is_empty() {
        pods.push(ControlPodView {
            title: "OUTPUT",
            controls: output_pod,
        });
    }
    pods
}

fn effect_param_pod_slot(kind: &EffectKind, param: EffectParam) -> (&'static str, usize) {
    match kind {
        EffectKind::Eq(_) => match param {
            EffectParam::Hpf | EffectParam::Low => ("LOW & HPF", 0),
            EffectParam::Mid | EffectParam::MidFreq | EffectParam::MidQ => ("SWEPT MID", 1),
            _ => ("HIGH SHELF", 2),
        },
        EffectKind::Filter(_) => match param {
            EffectParam::EnvPattern | EffectParam::EnvAmount | EffectParam::EnvDecay => {
                ("RHYTHMIC GROOVE", 1)
            }
            _ => ("FILTER", 0),
        },
        EffectKind::Compressor(_) => match param {
            EffectParam::Makeup | EffectParam::Mix => ("OUTPUT & MIX", 1),
            _ => ("DYNAMICS", 0),
        },
        EffectKind::Limiter(_) => match param {
            EffectParam::Release | EffectParam::Mix => ("RELEASE & MIX", 1),
            _ => ("CEILING & DRIVE", 0),
        },
        EffectKind::Drive(_) => match param {
            EffectParam::Tone | EffectParam::Output | EffectParam::DcBlock | EffectParam::Mix => {
                ("TONE & OUTPUT", 1)
            }
            _ => ("SATURATION", 0),
        },
        EffectKind::Delay(_) => match param {
            EffectParam::DelayMode | EffectParam::Mix => ("MODE & MIX", 1),
            _ => ("TIMING & FEEDBACK", 0),
        },
        EffectKind::Chorus(_) => match param {
            EffectParam::Width | EffectParam::Tone | EffectParam::Mix => ("TONE & MIX", 1),
            _ => ("MODULATION", 0),
        },
        EffectKind::Reverb(_) => match param {
            EffectParam::Damping | EffectParam::Width | EffectParam::Mix => ("DAMPING & MIX", 1),
            _ => ("SPACE & DECAY", 0),
        },
    }
}

/// Partition an Insert Effect's controls into labeled bottom semantic control pods
/// across all 8 `EffectKind` variants plus a compact `ROUTING` pod for Channel / Slot.
pub(in crate::view) fn build_effect_pods(
    kind: &EffectKind,
    controls: &[ControlView],
) -> Vec<ControlPodView> {
    let mut titles = ["PARAMETERS", "OUTPUT", "HIGH SHELF"];
    let mut buckets: [Vec<ControlView>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let mut routing: Vec<ControlView> = Vec::new();

    for ctrl in controls {
        if ctrl.is_chain_item || (ctrl.module == "STATE" && ctrl.label == "Bypass") {
            continue;
        }
        if ctrl.module == "ROUTING" {
            routing.push(ctrl.clone());
            continue;
        }
        if let Some(ParamRef::Effect { param, .. }) = ctrl.address {
            let (title, slot) = effect_param_pod_slot(kind, param);
            let s = slot.min(2);
            titles[s] = title;
            buckets[s].push(ctrl.clone());
        } else if matches!(kind, EffectKind::Filter(_)) && ctrl.module == "ENVELOPE" {
            titles[1] = "RHYTHMIC GROOVE";
            buckets[1].push(ctrl.clone());
        } else {
            buckets[0].push(ctrl.clone());
        }
    }

    let mut pods = Vec::with_capacity(4);
    for (title, controls) in titles.into_iter().zip(buckets) {
        if !controls.is_empty() {
            pods.push(ControlPodView { title, controls });
        }
    }
    if !routing.is_empty() {
        pods.push(ControlPodView {
            title: "ROUTING",
            controls: routing,
        });
    }
    pods
}
