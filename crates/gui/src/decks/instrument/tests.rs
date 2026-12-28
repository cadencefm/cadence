use super::draw_rack;
use crate::display::{DisplayList, Rect};
use crate::theme::Theme;
use cadence_app::view::{
    BusRackView, DriveMode, FreqAxisView, ModuleVisualView, PatchbayCableKind, PatchbayCableView,
    PatchbayColumnView, PatchbayDeckView, PatchbayNodeView, RackInsertCardView, RackLensView,
    RackLensVisualView, RackModulePillView, RackRef, RackRole, RackTab, RackZoneSourceKind,
    RackZoneView, UiModeKind, VoiceRackView,
};
use cadence_core::rack::{InPort, ModuleKindTag};
use cadence_core::sampler::SampleLoopMode;

fn sample_wave() -> Vec<f32> {
    (0..64)
        .map(|i| ((i as f32 / 64.0) * std::f32::consts::TAU * 2.0).sin() * 0.65)
        .collect()
}

fn base_rack_view(tab: RackTab, visual: ModuleVisualView) -> RackLensView {
    let pb = PatchbayDeckView {
        viewport: Default::default(),
        columns: vec![
            PatchbayColumnView {
                title: "SOURCES",
                nodes: vec![PatchbayNodeView {
                    module_id: 1,
                    col: 0,
                    row: 0,
                    name: "VCO 1".into(),
                    badge: "VCO",
                    detail: "Saw · +0st".into(),
                    kind: ModuleKindTag::Vco,
                    activity: 0.78,
                    activity_norm: cadence_core::dsp::lin_to_meter_norm(0.78),
                    hot: false,
                    selected: true,
                    bypassed: false,
                    in_path: true,
                    incoming_ports: vec![InPort::PitchCv, InPort::FmIn],
                    has_output: true,
                    output_cable_kind: Some(PatchbayCableKind::Audio),
                }],
            },
            PatchbayColumnView {
                title: "MODULATORS",
                nodes: vec![],
            },
            PatchbayColumnView {
                title: "PROCESSORS",
                nodes: vec![PatchbayNodeView {
                    module_id: 2,
                    col: 2,
                    row: 0,
                    name: "Filter".into(),
                    badge: "FLT",
                    detail: "LP12 · 1.2kHz".into(),
                    kind: ModuleKindTag::Filter,
                    activity: 0.62,
                    activity_norm: cadence_core::dsp::lin_to_meter_norm(0.62),
                    hot: false,
                    selected: false,
                    bypassed: false,
                    in_path: true,
                    incoming_ports: vec![InPort::In, InPort::Cv],
                    has_output: true,
                    output_cable_kind: Some(PatchbayCableKind::Audio),
                }],
            },
            PatchbayColumnView {
                title: "VCA / OUT",
                nodes: vec![PatchbayNodeView {
                    module_id: 3,
                    col: 3,
                    row: 0,
                    name: "Out".into(),
                    badge: "OUT",
                    detail: "+0.0 dB · C".into(),
                    kind: ModuleKindTag::Out,
                    activity: 0.55,
                    activity_norm: cadence_core::dsp::lin_to_meter_norm(0.55),
                    hot: false,
                    selected: false,
                    bypassed: false,
                    in_path: true,
                    incoming_ports: vec![InPort::In],
                    has_output: false,
                    output_cable_kind: None,
                }],
            },
        ],
        nodes: vec![],
        cables: vec![
            PatchbayCableView {
                cable_id: 1,
                from_module: 1,
                to_module: 2,
                to_port: InPort::In,
                from_col: 0,
                from_row: 0,
                to_col: 2,
                to_row: 0,
                to_port_y: 0.24,
                kind: PatchbayCableKind::Audio,
                amount: 1.0,
                activity: 0.74,
                activity_norm: cadence_core::dsp::lin_to_meter_norm(0.74),
                label: "1.00".into(),
                feedback: false,
                selected: true,
                highlighted: true,
            },
            PatchbayCableView {
                cable_id: 2,
                from_module: 2,
                to_module: 1,
                to_port: InPort::FmIn,
                from_col: 2,
                from_row: 0,
                to_col: 0,
                to_row: 0,
                to_port_y: 0.76,
                kind: PatchbayCableKind::Fm,
                amount: 0.35,
                activity: 0.48,
                activity_norm: 0.48,
                label: "35% z-1".into(),
                feedback: true,
                selected: false,
                highlighted: true,
            },
        ],
        selected_col: 0,
        selected_row: 0,
        selected_module: Some(1),
        selected_cable: Some(1),
        selected_summary: "CABLE #1 · VCO 1 → Filter.in · 1.00".into(),
        has_feedback: true,
        feedback_badge: "z-1",
        live_waveform: sample_wave(),
    };
    let zones = vec![
        RackZoneView {
            id: 1,
            name: "BD".into(),
            low_midi: 36,
            high_midi: 36,
            root_midi: 36,
            root_note: "C1",
            low_vel: 0.0,
            high_vel: 1.0,
            note_range: "C1".into(),
            vel_range: "FULL".into(),
            voice_summary: "Poly · Fixed".into(),
            sample_label: None,
            module_count: 6,
            cable_count: 7,
            has_sampler: false,
            source_tag: "SYNTH",
            source_kind: RackZoneSourceKind::Synth,
            choke_group: None,
            muted: false,
            solo: false,
            audible: true,
            selected: true,
        },
        RackZoneView {
            id: 2,
            name: "CH".into(),
            low_midi: 42,
            high_midi: 42,
            root_midi: 42,
            root_note: "F#1",
            low_vel: 0.2,
            high_vel: 1.0,
            note_range: "F#1".into(),
            vel_range: "20–100%".into(),
            voice_summary: "Poly · Fixed".into(),
            sample_label: Some("ch.wav".into()),
            module_count: 5,
            cable_count: 6,
            has_sampler: true,
            source_tag: "SAMPLER",
            source_kind: RackZoneSourceKind::Sampler,
            choke_group: Some(1),
            muted: false,
            solo: false,
            audible: true,
            selected: false,
        },
    ];
    RackLensView {
        rack_ref: RackRef::Rack(1),
        name: "Acid Rack".into(),
        role: RackRole::Voice,
        output_label: "Master".into(),
        muted: false,
        solo: false,
        chain_focus: cadence_app::RackChainFocus::Overview,
        menu: cadence_app::RadialTarget::DeckGeneric {
            deck: cadence_app::DeckKind::Rack,
        },
        controls: vec![],
        control_cursor: 0,
        chain_effects: Vec::new(),
        chain_modulators: Vec::new(),
        focused_effect: None,
        focused_modulator: None,
        visual: RackLensVisualView::Voice(Box::new(VoiceRackView {
            strip_scroll: 0,
            kit_name: "Acid Rack".into(),
            active_tab: tab,
            tabs: vec![
                (RackTab::Panel, "Panel", tab == RackTab::Panel),
                (RackTab::Patchbay, "Patchbay", tab == RackTab::Patchbay),
                (RackTab::Zones, "Zones", tab == RackTab::Zones),
            ],
            active_zone_id: 1,
            active_zone_name: "BD".into(),
            zone_count: 2,
            modules: vec![
                RackModulePillView {
                    module_id: None,
                    kind: None,
                    label: "Quick".into(),
                    tag: "PINS",
                    column: 0,
                    active: true,
                    bypassed: false,
                },
                RackModulePillView {
                    module_id: Some(1),
                    kind: Some(ModuleKindTag::Vco),
                    label: "VCO 1".into(),
                    tag: "VCO",
                    column: 0,
                    active: false,
                    bypassed: false,
                },
                RackModulePillView {
                    module_id: Some(2),
                    kind: Some(ModuleKindTag::Filter),
                    label: "Filter".into(),
                    tag: "FLT",
                    column: 2,
                    active: false,
                    bypassed: false,
                },
            ],
            visual,
            quick_cards: Vec::new(),
            quick_cables: Vec::new(),
            quick_out_controls: Vec::new(),
            kit_grid: false,
            core_pods: Vec::new(),
            routing_pod: None,
            bus_out_control: None,
            zone_pods: Vec::new(),
            patchbay: pb,
            zones,
            selected_zone_summary: "ZONE 1/2 · BD · C1..C1 · 6m/7c".into(),
            live_waveform: sample_wave(),
        })),
    }
}

#[test]
fn all_twelve_module_visuals_and_three_tabs_emit_balanced_display_lists() {
    let theme = Theme::cadence_dark();
    let wave = sample_wave();
    let visuals = vec![
        ModuleVisualView::PinnedOverview {
            pin_count: 6,
            freq_high_hz: 20_000.0,
            freq_axis: FreqAxisView::for_high_hz(20_000.0),
            osc_label: Some("VCO 1 · Saw".into()),
            osc_curve: wave.clone(),
            filter_label: Some("Filter · LP12 · 1.2 kHz".into()),
            filter_curve: vec![0.0; 32],
            filter_base_curve: vec![0.0; 32],
            filter_cutoff_norm: 0.55,
            filter_mod_cutoff_norm: Some(0.75),
            env_label: Some("Amp Env · 4/180/60%/220".into()),
            env_curve: vec![(0.0, 0.0), (0.1, 1.0), (0.5, 0.6), (1.0, 0.0)],
            live_waveform: wave.clone(),
        },
        ModuleVisualView::Vco {
            module_id: 1,
            name: "VCO 1".into(),
            label: "VCO 1 · Saw · FM".into(),
            waveform_label: "Saw",
            curve: wave.clone(),
            fm_active: true,
            unison_voices: 3,
            active: true,
            live_waveform: wave.clone(),
        },
        ModuleVisualView::Sampler {
            module_id: 2,
            name: "Sampler".into(),
            sample_name: Some("kick.wav".into()),
            duration_sec: 0.42,
            peaks: vec![(-0.6, 0.6); 32],
            frames: 20160,
            sample_start: 0.1,
            sample_end: 0.9,
            loop_mode: SampleLoopMode::Forward,
            loop_start: 0.25,
            loop_end: 0.75,
            live_waveform: wave.clone(),
        },
        ModuleVisualView::Noise {
            module_id: 3,
            name: "Noise".into(),
            color_label: "Pink",
            freq_high_hz: 20_000.0,
            freq_axis: FreqAxisView::for_high_hz(20_000.0),
            highpass_hz: 200.0,
            lowpass_hz: 6000.0,
            band_summary: "HP 200 Hz · LP 6.00 kHz".into(),
            band_curve: vec![-6.0; 32],
            highpass_norm: 0.3,
            lowpass_norm: 0.8,
            live_waveform: wave.clone(),
        },
        ModuleVisualView::Env {
            module_id: 4,
            name: "Clap Env".into(),
            label: "Clap Env · HoldDecay · 4x".into(),
            mode_label: "HoldDecay",
            curve: vec![(0.0, 0.0), (0.1, 1.0), (0.3, 0.2), (0.5, 1.0), (1.0, 0.0)],
            stage_callouts: vec![String::new(), "A 4ms".into(), "D 80ms".into()],
            bursts: 4,
            live_waveform: wave.clone(),
        },
        ModuleVisualView::Lfo {
            module_id: 5,
            name: "LFO 1".into(),
            shape_label: "Sine",
            bipolar: true,
            sync: true,
            rate_label: "4.0 steps (2.00 Hz)".into(),
            curve: wave.clone(),
            live_waveform: wave.clone(),
        },
        ModuleVisualView::Filter {
            module_id: 6,
            name: "Filter".into(),
            label: "Filter · Acid · 840 Hz → 2.4 kHz".into(),
            mode_label: "Acid",
            freq_high_hz: 20_000.0,
            freq_axis: FreqAxisView::for_high_hz(20_000.0),
            base_curve: vec![0.0; 32],
            curve: vec![0.0; 32],
            cutoff_norm: 0.45,
            mod_cutoff_norm: Some(0.72),
            handle_callout: "840 Hz → 2.4 kHz · 35%".into(),
            mix: 1.0,
            live_waveform: wave.clone(),
        },
        ModuleVisualView::Vca {
            module_id: 7,
            name: "Ring VCA".into(),
            gain: 1.0,
            bias: 0.0,
            cv_patched: true,
            ring_mod: true,
            transfer_curve: wave.clone(),
            live_waveform: wave.clone(),
        },
        ModuleVisualView::Drive {
            module_id: 8,
            name: "Drive".into(),
            label: "Drive · Fold · drive 65% · mix 100%".into(),
            mode: DriveMode::Fold,
            mode_label: "Fold",
            transfer_curve: wave.clone(),
            live_waveform: wave.clone(),
        },
        ModuleVisualView::LoFi {
            module_id: 9,
            name: "LoFi".into(),
            bits: 6.0,
            rate_hz: 8000.0,
            rate_label: "8.00 kHz".into(),
            mix: 0.8,
            transfer_curve: wave.clone(),
            live_waveform: wave.clone(),
        },
        ModuleVisualView::Resonator {
            module_id: 11,
            name: "Plate Res".into(),
            mode_label: "Plate",
            freq_high_hz: 20_000.0,
            freq_axis: FreqAxisView::for_high_hz(20_000.0),
            base_hz: 535.0,
            base_freq_label: "535 Hz".into(),
            decay_ms: 1350.0,
            brightness: 0.9,
            position: 0.65,
            mix: 1.0,
            modes: (0..16)
                .map(|i| (0.2 + i as f32 * 0.045, 0.35 + (i % 5) as f32 * 0.14, 0.8))
                .collect(),
            live_waveform: wave.clone(),
        },
        ModuleVisualView::Out {
            module_id: 10,
            name: "Out".into(),
            gain_db: 0.0,
            pan: -0.25,
            pan_label: "L25".into(),
            spread: 0.2,
            voice_summary: "Poly · Track · glide 15ms".into(),
            live_waveform: wave,
        },
    ];

    for vis in visuals {
        let mut dl = DisplayList::new(1200.0, 640.0, 1.0);
        let view = base_rack_view(RackTab::Panel, vis);
        draw_rack(
            &mut dl,
            Rect::new(0.0, 0.0, 1200.0, 640.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert!(!dl.base.quads.is_empty());
        assert!(!dl.base.curve_vertices.is_empty());
        assert_eq!(dl.current_clip(), dl.viewport, "clip stack must balance");
    }

    // Patchbay tab: verify ASCII "z-1" (never superscript minus U+207B) and cable geometry.
    let mut dl_pb = DisplayList::new(1200.0, 640.0, 1.0);
    let pb_view = base_rack_view(
        RackTab::Patchbay,
        ModuleVisualView::Out {
            module_id: 3,
            name: "Out".into(),
            gain_db: 0.0,
            pan: 0.0,
            pan_label: "C".into(),
            spread: 0.0,
            voice_summary: String::new(),
            live_waveform: sample_wave(),
        },
    );
    draw_rack(
        &mut dl_pb,
        Rect::new(0.0, 0.0, 1200.0, 640.0),
        &pb_view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert!(!dl_pb.base.curve_vertices.is_empty());
    assert_eq!(dl_pb.current_clip(), dl_pb.viewport);
    assert!(
        dl_pb.base.texts.iter().any(|t| t.text.contains("z-1")),
        "Patchbay must emit ASCII z-1 feedback badge"
    );
    assert!(
        !dl_pb.base.texts.iter().any(|t| t.text.contains('\u{207B}')),
        "Patchbay must never emit U+207B superscript minus"
    );

    // Zones tab: verify horizontal zone pills, overview card & balanced clip stack.
    let mut dl_z = DisplayList::new(1200.0, 640.0, 1.0);
    let mut z_view = base_rack_view(
        RackTab::Zones,
        ModuleVisualView::Out {
            module_id: 3,
            name: "Out".into(),
            gain_db: 0.0,
            pan: 0.0,
            pan_label: "C".into(),
            spread: 0.0,
            voice_summary: String::new(),
            live_waveform: sample_wave(),
        },
    );
    z_view.controls = vec![
        cadence_app::view::ControlView {
            control_index: 0,
            module: "ZONE",
            label: "Root Note".into(),
            display: "C2 (36)".into(),
            compact_dial: "C2".into(),
            normalized: Some(36.0 / 127.0),
            base_normalized: Some(36.0 / 127.0),
            default_normalized: Some(60.0 / 127.0),
            bipolar: false,
            discrete: true,
            steppable: true,
            is_chain_item: false,
            disabled: false,
            address: None,
            controlled: false,
            driver_pills: Vec::new(),
            driver_pill_kinds: Vec::new(),
            driver_bypassed: false,
            pinned: true,
            selected: true,
            active_edit: false,
            midi_badge: None,
            midi_learning: false,
        },
        cadence_app::view::ControlView {
            control_index: 1,
            module: "VOICE",
            label: "Glide".into(),
            display: "0.0 ms".into(),
            compact_dial: "0.0ms".into(),
            normalized: Some(0.0),
            base_normalized: Some(0.0),
            default_normalized: Some(0.0),
            bipolar: false,
            discrete: false,
            steppable: true,
            is_chain_item: false,
            disabled: false,
            address: None,
            controlled: false,
            driver_pills: Vec::new(),
            driver_pill_kinds: Vec::new(),
            driver_bypassed: false,
            pinned: false,
            selected: false,
            active_edit: false,
            midi_badge: None,
            midi_learning: false,
        },
    ];
    draw_rack(
        &mut dl_z,
        Rect::new(0.0, 0.0, 1200.0, 640.0),
        &z_view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert!(dl_z.base.texts.iter().any(|t| t.text == "C1"));
    assert!(dl_z.base.texts.iter().any(|t| t.text == "F#1"));
    assert!(dl_z.base.texts.iter().any(|t| t.text == "BD"));
    assert!(dl_z.base.texts.iter().any(|t| t.text == "CH"));
    assert!(dl_z.base.texts.iter().any(|t| t.text.contains("6m/7c")));
    // Pinned controls signal with a 4px amber corner indicator dot instead of label-colliding text.
    let warn_lin = theme.accent.warning_key.to_linear();
    assert!(
        dl_z.base.quads.iter().any(|q| {
            q.rect[2] <= 7.0
                && q.rect[3] <= 7.0
                && (q.color_top[0] - warn_lin[0]).abs() < 1e-3
                && (q.color_top[1] - warn_lin[1]).abs() < 1e-3
                && (q.color_top[2] - warn_lin[2]).abs() < 1e-3
        }),
        "pinned controls must render crisp 4px amber corner dot"
    );
    assert_eq!(dl_z.current_clip(), dl_z.viewport);

    // Narrow horizontal zone pill strip scrolls cleanly with ◀ / ▶ chevrons and balanced clips.
    let mut dl_scroll = DisplayList::new(420.0, 480.0, 1.0);
    let mut many_view = base_rack_view(
        RackTab::Zones,
        ModuleVisualView::Out {
            module_id: 3,
            name: "Out".into(),
            gain_db: 0.0,
            pan: 0.0,
            pan_label: "C".into(),
            spread: 0.0,
            voice_summary: String::new(),
            live_waveform: sample_wave(),
        },
    );
    if let RackLensVisualView::Voice(ref mut rack) = many_view.visual {
        rack.zones = (0..12)
            .map(|i| RackZoneView {
                id: (i + 1) as u16,
                name: format!("Pad {}", i + 1),
                low_midi: 36 + i as u8,
                high_midi: 36 + i as u8,
                root_midi: 36 + i as u8,
                root_note: cadence_core::music::midi_note_str(36 + i as u8),
                low_vel: 0.0,
                high_vel: 1.0,
                note_range: format!("N{i}"),
                vel_range: "FULL".into(),
                voice_summary: "Poly · Fixed".into(),
                sample_label: None,
                module_count: 2,
                cable_count: 1,
                has_sampler: true,
                source_tag: "SAMPLER",
                source_kind: RackZoneSourceKind::Sampler,
                choke_group: None,
                muted: false,
                solo: false,
                audible: true,
                selected: i == 6,
            })
            .collect();
        rack.zone_count = 12;
    }
    draw_rack(
        &mut dl_scroll,
        Rect::new(0.0, 0.0, 420.0, 480.0),
        &many_view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert!(dl_scroll.base.texts.iter().any(|t| t.text == "◀"));
    assert!(dl_scroll.base.texts.iter().any(|t| t.text == "▶"));
    assert_eq!(dl_scroll.current_clip(), dl_scroll.viewport);
}

#[test]
fn zone_map_midi_window_frames_kits_splits_and_full_range() {
    use super::zones::zone_map_midi_window;

    let make_zone = |low: u8, high: u8, root: u8| RackZoneView {
        id: 1,
        name: "Z".into(),
        low_midi: low,
        high_midi: high,
        root_midi: root,
        root_note: cadence_core::music::midi_note_str(root),
        low_vel: 0.0,
        high_vel: 1.0,
        note_range: "C2".into(),
        vel_range: "FULL".into(),
        voice_summary: "Poly · Chromatic".into(),
        sample_label: None,
        module_count: 2,
        cable_count: 1,
        has_sampler: true,
        source_tag: "SAMPLER",
        source_kind: RackZoneSourceKind::Sampler,
        choke_group: None,
        muted: false,
        solo: false,
        audible: true,
        selected: true,
    };

    assert_eq!(zone_map_midi_window(&[]), (0, 127));
    assert_eq!(zone_map_midi_window(&[make_zone(0, 127, 60)]), (0, 127));
    // Drum kit spanning C2 (36) .. Bb2 (46) frames cleanly onto 3 full octaves C1..B3 (24..59).
    let kit: Vec<RackZoneView> = (36..=46).map(|n| make_zone(n, n, n)).collect();
    assert_eq!(zone_map_midi_window(&kit), (24, 59));
    // Single mid-octave pad still gets at least 2 full octaves (24 semitones).
    let (lo, hi) = zone_map_midi_window(&[make_zone(41, 41, 41)]);
    assert_eq!(lo % 12, 0);
    assert!(hi - lo + 1 >= 24);
    assert!(lo <= 41 && 41 <= hi);
}

fn make_zone_view(
    id: u16,
    name: &str,
    midi: (u8, u8, u8),
    vel: (f32, f32),
    selected: bool,
) -> RackZoneView {
    let (low_midi, high_midi, root_midi) = midi;
    let (low_vel, high_vel) = vel;
    let note_range = if low_midi == high_midi {
        cadence_core::music::note_name(low_midi)
    } else {
        format!(
            "{}–{}",
            cadence_core::music::note_name(low_midi),
            cadence_core::music::note_name(high_midi)
        )
    };
    let vel_range = if low_vel <= 0.001 && high_vel >= 0.999 {
        "FULL".into()
    } else {
        format!("{:.0}–{:.0}%", low_vel * 100.0, high_vel * 100.0)
    };
    RackZoneView {
        id,
        name: name.into(),
        low_midi,
        high_midi,
        root_midi,
        root_note: cadence_core::music::midi_note_str(root_midi),
        low_vel,
        high_vel,
        note_range,
        vel_range,
        voice_summary: "Poly · Chromatic".into(),
        sample_label: None,
        module_count: 4,
        cable_count: 5,
        has_sampler: false,
        source_tag: "SYNTH",
        source_kind: RackZoneSourceKind::Synth,
        choke_group: None,
        muted: false,
        solo: false,
        audible: true,
        selected,
    }
}

fn zones_view_with(zones: Vec<RackZoneView>) -> RackLensView {
    let mut view = base_rack_view(
        RackTab::Zones,
        ModuleVisualView::Out {
            module_id: 3,
            name: "Out".into(),
            gain_db: 0.0,
            pan: 0.0,
            pan_label: "C".into(),
            spread: 0.0,
            voice_summary: String::new(),
            live_waveform: sample_wave(),
        },
    );
    if let RackLensVisualView::Voice(ref mut rack) = view.visual {
        rack.zone_count = zones.len();
        rack.zones = zones;
    }
    view
}

#[test]
fn zone_velocity_layer_geometry_maps_vertical_bands_and_degenerate_clamps() {
    use super::zones::zone_block_rect;

    let grid = Rect::new(40.0, 20.0, 480.0, 100.0);
    let soft = make_zone_view(1, "Soft", (48, 72, 60), (0.0, 0.45), false);
    let hard = make_zone_view(2, "Hard", (48, 72, 60), (0.55, 1.0), true);
    let thin = make_zone_view(3, "Thin", (60, 60, 60), (0.50, 0.50), false);
    let out_of_view = make_zone_view(4, "High", (96, 108, 96), (0.0, 1.0), false);

    let r_soft = zone_block_rect(grid, &soft, 36, 83, 10.0).expect("soft in view");
    let r_hard = zone_block_rect(grid, &hard, 36, 83, 10.0).expect("hard in view");
    let r_thin = zone_block_rect(grid, &thin, 36, 83, 10.0).expect("thin in view");
    assert!(zone_block_rect(grid, &out_of_view, 36, 83, 10.0).is_none());

    // Higher velocity sits visually above lower velocity (smaller y), with exact proportional heights.
    assert!(
        r_hard.bottom() < r_soft.y,
        "high velocity band ({r_hard:?}) must sit above low velocity band ({r_soft:?})"
    );
    assert!((r_hard.y - grid.y).abs() < 0.01);
    assert!((r_soft.bottom() - grid.bottom()).abs() < 0.01);
    assert!((r_hard.h - 45.0).abs() < 0.5);
    assert!((r_soft.h - 45.0).abs() < 0.5);

    // Degenerate zero-height velocity layer clamps cleanly to minimum 4 px inside grid bounds.
    assert!(r_thin.h >= 4.0);
    assert!(r_thin.y >= grid.y && r_thin.bottom() <= grid.bottom());
}

#[test]
fn overlapping_zones_render_corner_pill_for_spans_and_centered_label_for_single_key_pad() {
    let theme = Theme::cadence_dark();
    let zones = vec![
        make_zone_view(1, "WarmPad", (36, 45, 40), (0.0, 0.60), false),
        make_zone_view(2, "SD", (42, 42, 42), (0.0, 1.0), false),
        make_zone_view(3, "LeadSplit", (38, 45, 42), (0.45, 1.0), true),
    ];
    let view = zones_view_with(zones);
    let mut dl = DisplayList::new(1200.0, 640.0, 1.0);
    draw_rack(
        &mut dl,
        Rect::new(0.0, 0.0, 1200.0, 640.0),
        &view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl.current_clip(), dl.viewport);

    // Multi-key active velocity-cropped zone emits a top-left corner pill with name + vel_range.
    let active_pill = dl
        .base
        .texts
        .iter()
        .find(|t| t.text.contains("LeadSplit") && t.text.contains("45–100%"))
        .expect("multi-key velocity-cropped active zone must emit corner pill with vel range");
    assert_eq!(active_pill.align, crate::display::TextAlign::Center);

    // Sibling wide multi-key span emits its corner pill inside the map, while single-key drum pad
    // renders centered vertically across the full pad height and AFTER wider siblings in painter order.
    let pad_pos = dl
        .base
        .texts
        .iter()
        .rposition(|t| t.text == "SD" && t.align == crate::display::TextAlign::Center)
        .expect("single-key pad must emit centered block label");
    let wide_pos = dl
        .base
        .texts
        .iter()
        .rposition(|t| t.text == "WarmPad" && t.align == crate::display::TextAlign::Center)
        .expect("wide multi-key sibling must emit corner pill label");
    assert!(
        pad_pos > wide_pos,
        "narrow single-key pad ({pad_pos}) must paint after wide multi-key sibling ({wide_pos})"
    );
    let pad_text = &dl.base.texts[pad_pos];
    let wide_text = &dl.base.texts[wide_pos];
    assert!(
        pad_text.rect.h > wide_text.rect.h + 10.0,
        "single-key pad label spans pad height ({}) while multi-key corner pill is compact ({})",
        pad_text.rect.h,
        wide_text.rect.h
    );
}

#[test]
fn empty_zones_fallback_and_compact_card_height_balance_clips() {
    let theme = Theme::cadence_dark();

    // 1. Empty zones list emits clean fallback copy and balances clips.
    let empty_view = zones_view_with(Vec::new());
    let mut dl_empty = DisplayList::new(900.0, 480.0, 1.0);
    draw_rack(
        &mut dl_empty,
        Rect::new(0.0, 0.0, 900.0, 480.0),
        &empty_view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_empty.current_clip(), dl_empty.viewport);
    assert!(dl_empty.base.texts.iter().any(|t| t.text == "0 ZONES"));
    assert!(dl_empty
        .base
        .texts
        .iter()
        .any(|t| t.text.contains("No zones")));

    // 2. Compact viewport where overview card height < 120 px and body height < 120 px omits pill strip
    //    cleanly while rendering the zone map and balancing clips.
    let compact_view = zones_view_with(vec![make_zone_view(
        1,
        "Keys",
        (36, 72, 60),
        (0.0, 1.0),
        true,
    )]);
    let mut dl_compact = DisplayList::new(640.0, 175.0, 1.0);
    draw_rack(
        &mut dl_compact,
        Rect::new(0.0, 0.0, 640.0, 175.0),
        &compact_view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_compact.current_clip(), dl_compact.viewport);
    assert!(dl_compact
        .base
        .texts
        .iter()
        .any(|t| t.text.contains("Keys")));
    assert!(!dl_compact.base.quads.is_empty());
}

#[test]
fn zones_map_renders_warm_amber_root_column_and_adapts_piano_octave_stride() {
    let theme = Theme::cadence_dark();

    // Multi-key 2-octave zone at wide width -> warm amber root column wash + stride-1 octave labels (`C1`, `C2`, `C3`).
    let wide_view = zones_view_with(vec![make_zone_view(
        1,
        "Bass",
        (36, 59, 48),
        (0.0, 1.0),
        true,
    )]);
    let mut dl_wide = DisplayList::new(1200.0, 640.0, 1.0);
    draw_rack(
        &mut dl_wide,
        Rect::new(0.0, 0.0, 1200.0, 640.0),
        &wide_view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_wide.current_clip(), dl_wide.viewport);

    // Warm amber (`warning_key`) root wash quad appears inside the velocity grid (height > 10 px).
    let amber = theme.accent.warning_key.to_linear();
    assert!(
        dl_wide.base.quads.iter().any(|q| {
            (q.color_top[0] - amber[0]).abs() < 1e-4
                && (q.color_top[1] - amber[1]).abs() < 1e-4
                && (q.color_top[2] - amber[2]).abs() < 1e-4
                && q.rect[3] > 10.0
        }),
        "multi-key active zone must paint a warm amber root-column wash"
    );

    // Stride 1: adjacent octaves C1, C2, C3 all appear on the piano strip.
    let wide_labels: Vec<&str> = dl_wide.base.texts.iter().map(|t| t.text.as_str()).collect();
    assert!(
        wide_labels.contains(&"C1") && wide_labels.contains(&"C2") && wide_labels.contains(&"C3"),
        "wide zoomed zone map must label every octave (stride 1), got: {wide_labels:?}"
    );

    // Full-range 0..127 zone on narrow width (oct_px < 28 px) -> octave stride switches to 2 (even midi/12 only).
    let narrow_full = zones_view_with(vec![make_zone_view(
        1,
        "Full",
        (0, 127, 60),
        (0.0, 1.0),
        true,
    )]);
    let mut dl_narrow = DisplayList::new(340.0, 480.0, 1.0);
    draw_rack(
        &mut dl_narrow,
        Rect::new(0.0, 0.0, 340.0, 480.0),
        &narrow_full,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_narrow.current_clip(), dl_narrow.viewport);
    let narrow_labels: Vec<&str> = dl_narrow
        .base
        .texts
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    assert!(
        narrow_labels.contains(&"C1") && narrow_labels.contains(&"C3"),
        "narrow full-range piano strip must emit stride-2 octaves (C1, C3, ...), got: {narrow_labels:?}"
    );
    assert!(
        !narrow_labels.contains(&"C2") && !narrow_labels.contains(&"C4"),
        "narrow full-range piano strip must skip odd octaves when oct_px < 28, got: {narrow_labels:?}"
    );
}

#[test]
fn patchbay_live_activity_emits_node_shimmer_and_cable_glow() {
    let theme = Theme::cadence_dark();
    let area = Rect::new(0.0, 0.0, 960.0, 520.0);

    let active_view = base_rack_view(
        RackTab::Patchbay,
        ModuleVisualView::Out {
            module_id: 3,
            name: "Out".into(),
            gain_db: 0.0,
            pan: 0.0,
            pan_label: "C".into(),
            spread: 0.25,
            voice_summary: "POLY".into(),
            live_waveform: sample_wave(),
        },
    );
    let mut silent_view = active_view.clone();
    if let RackLensVisualView::Voice(ref mut rack) = silent_view.visual {
        for col in &mut rack.patchbay.columns {
            for node in &mut col.nodes {
                node.activity = 0.0;
                node.activity_norm = 0.0;
                node.hot = false;
            }
        }
        for cable in &mut rack.patchbay.cables {
            cable.activity = 0.0;
            cable.activity_norm = 0.0;
        }
    }

    let mut dl_silent = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_silent,
        area,
        &silent_view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_silent.current_clip(), dl_silent.viewport);

    let mut dl_active = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_active,
        area,
        &active_view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_active.current_clip(), dl_active.viewport);

    // Active modules emit bottom shimmer quads (`theme.accent.playhead`) and active cables
    // emit extra outer energy halo curve vertices compared to the silent baseline.
    let active_quads = dl_active.base.quads.len();
    let silent_quads = dl_silent.base.quads.len();
    assert!(
        active_quads >= silent_quads + 3,
        "3 active Patchbay nodes must emit 3 shimmer quads (active={active_quads}, silent={silent_quads})"
    );
    let active_curves = dl_active.base.curve_vertices.len();
    let silent_curves = dl_silent.base.curve_vertices.len();
    assert!(
        active_curves > silent_curves,
        "live active highlighted cable must emit outer energy halo stroke (active={active_curves}, silent={silent_curves})"
    );
}

#[test]
fn pinned_quick_overview_dry_scope_renders_vertical_deflection_for_live_waveform() {
    let theme = Theme::cadence_dark();
    let area = Rect::new(0.0, 0.0, 960.0, 520.0);

    // 1. Blank modular rack (no Osc/Filter/Env cards) owns the full stage cleanly with DRY SCOPE.
    let make_blank_view = |wave: Vec<f32>| {
        base_rack_view(
            RackTab::Panel,
            ModuleVisualView::PinnedOverview {
                pin_count: 2,
                freq_high_hz: 20_000.0,
                freq_axis: FreqAxisView::for_high_hz(20_000.0),
                osc_label: None,
                osc_curve: Vec::new(),
                filter_label: None,
                filter_curve: Vec::new(),
                filter_base_curve: Vec::new(),
                filter_cutoff_norm: 0.45,
                filter_mod_cutoff_norm: None,
                env_label: None,
                env_curve: Vec::new(),
                live_waveform: wave,
            },
        )
    };

    let active_view = make_blank_view(sample_wave());
    let flat_view = make_blank_view(vec![0.0; 64]);

    let mut dl_active = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_active,
        area,
        &active_view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_active.current_clip(), dl_active.viewport);
    assert!(dl_active.base.texts.iter().any(|t| t.text == "DRY SCOPE"));

    let mut dl_flat = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_flat,
        area,
        &flat_view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_flat.current_clip(), dl_flat.viewport);

    let active_col = theme.accent.focus.to_linear();
    let color_matches = |c: [f32; 4], target: [f32; 4]| -> bool {
        (c[0] - target[0]).abs() < 1e-3
            && (c[1] - target[1]).abs() < 1e-3
            && (c[2] - target[2]).abs() < 1e-3
    };
    let scope_y_span = |dl: &DisplayList| -> f32 {
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for v in &dl.base.curve_vertices {
            if color_matches(v.color, active_col) {
                min_y = min_y.min(v.pos[1]);
                max_y = max_y.max(v.pos[1]);
            }
        }
        if min_y.is_finite() {
            max_y - min_y
        } else {
            0.0
        }
    };
    let active_span = scope_y_span(&dl_active);
    let flat_span = scope_y_span(&dl_flat);
    assert!(
        active_span > flat_span + 15.0,
        "non-zero live_waveform in full-stage DRY SCOPE must deflect vertically (active={active_span:.1}px vs flat={flat_span:.1}px)"
    );

    // 2. Populated PinnedOverview renders unobstructed full-width module curves with zero floating DRY SCOPE occlusion.
    let populated = base_rack_view(
        RackTab::Panel,
        ModuleVisualView::PinnedOverview {
            pin_count: 2,
            freq_high_hz: 20_000.0,
            freq_axis: FreqAxisView::for_high_hz(20_000.0),
            osc_label: Some("303 Saw".into()),
            osc_curve: sample_wave(),
            filter_label: Some("Diode 303".into()),
            filter_curve: vec![0.0, -3.0, -12.0, -24.0],
            filter_base_curve: vec![0.0, -6.0, -18.0, -30.0],
            filter_cutoff_norm: 0.45,
            filter_mod_cutoff_norm: Some(0.62),
            env_label: Some("Amp Env".into()),
            env_curve: vec![(0.0, 0.0), (0.05, 1.0), (0.5, 0.8), (1.0, 0.0)],
            live_waveform: sample_wave(),
        },
    );
    let mut dl_pop = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_pop,
        area,
        &populated,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert!(
        !dl_pop.base.texts.iter().any(|t| t.text == "DRY SCOPE"),
        "populated module plots must never be occluded by a floating DRY SCOPE inset"
    );
}

#[test]
fn filter_and_noise_consume_freq_high_hz_and_env_renders_dense_curve_breakpoints() {
    let theme = Theme::cadence_dark();
    let area = Rect::new(0.0, 0.0, 1100.0, 560.0);
    let wave = sample_wave();

    // 1. Low sample-rate Filter (`freq_high_hz = 9_900.0 Hz` for 22.05 kHz SR) labels `"9.9k"`
    //    and omits `"10k"`, while 48 kHz (`20_000.0 Hz`) labels both `"10k"` and `"20k"`.
    let make_filter = |freq_high_hz: f32, mod_cutoff_norm: Option<f32>| {
        let make_curve = |cut: f32| -> Vec<f32> {
            (0..64)
                .map(|i| {
                    let x = i as f32 / 63.0;
                    if x < cut {
                        0.0
                    } else {
                        -((x - cut) * 72.0).clamp(0.0, 48.0)
                    }
                })
                .collect()
        };
        let base_curve = make_curve(0.45);
        let curve = make_curve(mod_cutoff_norm.unwrap_or(0.45));
        base_rack_view(
            RackTab::Panel,
            ModuleVisualView::Filter {
                module_id: 6,
                name: "Filter".into(),
                label: "Filter · LP24 · 840 Hz".into(),
                mode_label: "LP24",
                freq_high_hz,
                freq_axis: FreqAxisView::for_high_hz(freq_high_hz),
                base_curve,
                curve,
                cutoff_norm: 0.45,
                mod_cutoff_norm,
                handle_callout: "840 Hz · 25%".into(),
                mix: 1.0,
                live_waveform: wave.clone(),
            },
        )
    };

    let mut dl_22k = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_22k,
        area,
        &make_filter(9_900.0, None),
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_22k.clip_depth(), 1);
    let texts_22k: Vec<&str> = dl_22k.base.texts.iter().map(|t| t.text.as_str()).collect();
    assert!(
        texts_22k.contains(&"9.9k"),
        "22.05 kHz Filter must render 9.9k upper axis tick, got: {texts_22k:?}"
    );
    assert!(
        !texts_22k.contains(&"10k"),
        "22.05 kHz Filter must omit 10k tick above Nyquist, got: {texts_22k:?}"
    );

    let mut dl_48k_mod = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_48k_mod,
        area,
        &make_filter(20_000.0, Some(0.75)),
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_48k_mod.clip_depth(), 1);
    let texts_48k: Vec<&str> = dl_48k_mod
        .base
        .texts
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    assert!(texts_48k.contains(&"20k") && texts_48k.contains(&"10k"));
    // Modulated filter must emit extra corridor quads + modulated curve vertices compared to static.
    assert!(
        dl_48k_mod.base.quads.len() > dl_22k.base.quads.len() + 10,
        "modulated Rack Filter must emit shaded sweep corridor quads"
    );
    assert!(
        dl_48k_mod.base.curve_vertices.len() > dl_22k.base.curve_vertices.len(),
        "modulated Rack Filter must emit live modulated Bode curve"
    );

    // 2. Low sample-rate Noise (`freq_high_hz = 9_900.0 Hz`) honors `freq_high_hz` on x-axis.
    let noise_22k = base_rack_view(
        RackTab::Panel,
        ModuleVisualView::Noise {
            module_id: 3,
            name: "Noise".into(),
            color_label: "Pink",
            freq_high_hz: 9_900.0,
            freq_axis: FreqAxisView::for_high_hz(9_900.0),
            highpass_hz: 200.0,
            lowpass_hz: 4_000.0,
            band_summary: "HP 200 Hz · LP 4.00 kHz".into(),
            band_curve: vec![-6.0; 64],
            highpass_norm: 0.35,
            lowpass_norm: 0.85,
            live_waveform: wave.clone(),
        },
    );
    let mut dl_noise = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_noise,
        area,
        &noise_22k,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_noise.clip_depth(), 1);
    let noise_texts: Vec<&str> = dl_noise
        .base
        .texts
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    assert!(
        noise_texts.contains(&"9.9k") && !noise_texts.contains(&"10k"),
        "22.05 kHz Noise plot must use freq_high_hz (9.9k), got: {noise_texts:?}"
    );

    // 3. Dense 64-point ADSR envelope emits crisp glowing breakpoint nodes (radial glow quads).
    let adsr_curve = cadence_core::dsp::eval_adsr_curve(18.0, 160.0, 0.55, 240.0, false, 64);
    let env_view = base_rack_view(
        RackTab::Panel,
        ModuleVisualView::Env {
            module_id: 4,
            name: "Amp Env".into(),
            label: "Amp Env · ADSR".into(),
            mode_label: "ADSR",
            curve: adsr_curve,
            stage_callouts: vec![
                String::new(),
                "A 18ms".into(),
                "D 160ms · S 55%".into(),
                "R 240ms".into(),
            ],
            bursts: 1,
            live_waveform: wave,
        },
    );
    let mut dl_env = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_env,
        area,
        &env_view,
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_env.clip_depth(), 1);
    let radial_halos = dl_env
        .base
        .quads
        .iter()
        .filter(|q| q.params[3] < -0.5)
        .count();
    assert!(
        radial_halos >= 3,
        "dense 64-point ADSR envelope must emit glowing breakpoint handle halos, got {radial_halos}"
    );

    // 4. Resonator honors `freq_high_hz` on its log-frequency grid (22.05 kHz drops 10 kHz line).
    let make_res = |freq_high_hz: f32| {
        base_rack_view(
            RackTab::Panel,
            ModuleVisualView::Resonator {
                module_id: 11,
                name: "Plate Res".into(),
                mode_label: "Plate",
                freq_high_hz,
                freq_axis: FreqAxisView::for_high_hz(freq_high_hz),
                base_hz: 440.0,
                base_freq_label: "440 Hz".into(),
                decay_ms: 800.0,
                brightness: 0.7,
                position: 0.5,
                mix: 1.0,
                modes: vec![(0.3, 1.0, 1.0), (0.6, 0.6, 0.7)],
                live_waveform: sample_wave(),
            },
        )
    };
    let mut dl_res_22k = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_res_22k,
        area,
        &make_res(9_900.0),
        true,
        UiModeKind::Normal,
        &theme,
    );
    let mut dl_res_48k = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_res_48k,
        area,
        &make_res(20_000.0),
        true,
        UiModeKind::Normal,
        &theme,
    );
    assert_eq!(dl_res_22k.clip_depth(), 1);
    assert_eq!(dl_res_48k.clip_depth(), 1);
    assert!(
        dl_res_48k.base.quads.len() > dl_res_22k.base.quads.len(),
        "48 kHz Resonator log grid must emit 10 kHz reference line omitted at 9.9 kHz Nyquist"
    );

    // 5. Rack Panel Filter visualizer spans the full unobstructed stage width
    // and omits redundant module-kind / mode text next to `[FLT] [High-pass]` badges.
    let hp_filter = base_rack_view(
        RackTab::Panel,
        ModuleVisualView::Filter {
            module_id: 6,
            name: "Filter".into(),
            label: "Filter · High-pass · 7.00 kHz → 1.43 kHz".into(),
            mode_label: "High-pass",
            freq_high_hz: 20_000.0,
            freq_axis: FreqAxisView::for_high_hz(20_000.0),
            base_curve: vec![0.0; 64],
            curve: vec![0.0; 64],
            cutoff_norm: 0.72,
            mod_cutoff_norm: Some(0.48),
            handle_callout: "7.00 kHz → 1.43 kHz · 20%".into(),
            mix: 1.0,
            live_waveform: vec![0.0; 64],
        },
    );
    let mut dl_hp = DisplayList::new(area.w, area.h, 1.0);
    draw_rack(
        &mut dl_hp,
        area,
        &hp_filter,
        true,
        UiModeKind::Normal,
        &theme,
    );
    let hp_texts: Vec<&str> = dl_hp.base.texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(
        hp_texts.iter().filter(|&&t| t == "High-pass").count(),
        1,
        "High-pass mode badge must appear once without repeating in header title: {hp_texts:?}"
    );
    assert!(
        !hp_texts.iter().any(|t| t.contains("Filter · High-pass")),
        "redundant 'Filter · High-pass' title must be stripped: {hp_texts:?}"
    );
    assert!(
        hp_texts.contains(&"7.00 kHz → 1.43 kHz"),
        "live cutoff readout must remain in header: {hp_texts:?}"
    );
    let max_curve_x = dl_hp
        .base
        .curve_vertices
        .iter()
        .fold(0.0_f32, |m, v| m.max(v.pos[0]));
    assert!(
        max_curve_x > area.w * 0.92,
        "Filter Bode plot must span full stage width (>92% of deck width), got max_x={max_curve_x:.1} on w={:.1}",
        area.w
    );
    assert!(
        !hp_texts.contains(&"DRY SCOPE"),
        "Filter Bode plot must not be occluded by a floating DRY SCOPE inset"
    );
}

#[test]
fn bus_return_and_master_sound_racks_render_fx_chain_meter_and_controls_across_themes_and_scales() {
    use crate::hit::{HitTarget, RackHit};
    use cadence_app::view::{ControlView, StereoMeterNorms};
    use cadence_core::mixer::OutParam;
    use cadence_core::params::ParamRef;
    use cadence_core::runtime::RackMeter;

    let make_out_ctrl =
        |index: usize, label: &str, display: &str, rack: RackRef, param: OutParam| ControlView {
            control_index: index,
            module: "OUT",
            label: label.into(),
            display: display.into(),
            compact_dial: display.into(),
            normalized: Some(0.75),
            base_normalized: Some(0.75),
            default_normalized: Some(0.75),
            bipolar: matches!(param, OutParam::Pan),
            discrete: false,
            steppable: true,
            is_chain_item: false,
            disabled: false,
            address: Some(ParamRef::Out { rack, param }),
            controlled: false,
            driver_pills: Vec::new(),
            driver_pill_kinds: Vec::new(),
            driver_bypassed: false,
            pinned: false,
            selected: index == 0,
            active_edit: false,
            midi_badge: None,
            midi_learning: false,
        };

    for (role, rack_ref, name, has_fx) in [
        (RackRole::Bus, RackRef::Rack(10), "Drums Bus", true),
        (RackRole::Return, RackRef::Rack(11), "Hall Verb", false),
        (RackRole::Master, RackRef::Master, "Master", true),
    ] {
        let out_ctrls = vec![
            make_out_ctrl(0, "Gain", "+0.0 dB", rack_ref, OutParam::Gain),
            make_out_ctrl(1, "Pan", "C", rack_ref, OutParam::Pan),
        ];
        let chain_effects = if has_fx {
            vec![
                RackInsertCardView {
                    device_id: 501,
                    name: "Glue Comp".into(),
                    kind_badge: "CMP",
                    bypassed: false,
                    active: false,
                    gr_db: 3.4,
                    visual: cadence_app::view::EffectVisualView::Missing,
                    hero_controls: Vec::new(),
                },
                RackInsertCardView {
                    device_id: 502,
                    name: "Air EQ".into(),
                    kind_badge: "EQ",
                    bypassed: true,
                    active: false,
                    gr_db: 0.0,
                    visual: cadence_app::view::EffectVisualView::Missing,
                    hero_controls: Vec::new(),
                },
            ]
        } else {
            Vec::new()
        };
        let meter = RackMeter {
            modulators: Default::default(),
            rack: rack_ref,
            input_peak: [0.72, 0.68],
            input_peak_hold: [0.72, 0.68],
            output_peak: [0.72, 0.68],
            output_peak_hold: [0.72, 0.68],
            output_rms: [0.5, 0.48],
            stereo_correlation: 0.92,
            hot: false,
            clipped: false,
        };
        let view = RackLensView {
            rack_ref,
            name: name.into(),
            role,
            output_label: if role == RackRole::Master {
                "DAC Out".into()
            } else {
                "Master".into()
            },
            muted: false,
            solo: role == RackRole::Bus,
            chain_focus: cadence_app::RackChainFocus::Overview,
            menu: cadence_app::RadialTarget::DeckGeneric {
                deck: cadence_app::DeckKind::Rack,
            },
            controls: out_ctrls.clone(),
            control_cursor: 0,
            chain_effects,
            chain_modulators: Vec::new(),
            focused_effect: None,
            focused_modulator: None,
            visual: RackLensVisualView::Bus(Box::new(BusRackView {
                incoming_sources: vec![
                    ("Kick".into(), RackRole::Voice),
                    ("Snare".into(), RackRole::Voice),
                ],
                out_controls: out_ctrls,
                send_controls: Vec::new(),
                duck_controls: Vec::new(),
                link_controls: Vec::new(),
                meter: Some(meter),
                meter_norms: Some(StereoMeterNorms::from_rack_meter(&meter)),
                gr_db: if has_fx { 3.4 } else { 0.0 },
                gr_hold_db: if has_fx { 4.2 } else { 0.0 },
                gr_tag: has_fx.then_some("CMP"),
                live_waveform: Vec::new(),
                peak_db_label: "-2.9 dB".into(),
                observed: true,
            })),
        };

        let area = Rect::new(0.0, 0.0, 1180.0, 560.0);
        for scale in [0.85_f32, 1.0, 1.5] {
            let ui = crate::metrics::UiMetrics::for_family(
                area,
                scale,
                cadence_app::view::FontFamily::default(),
            );
            for base_theme in [Theme::cadence_dark(), Theme::studio_light()] {
                let theme = base_theme.with_font_tokens(ui.font);
                let mut dl = DisplayList::new(area.w, area.h, 1.0);
                draw_rack(&mut dl, area, &view, true, UiModeKind::Normal, &theme);
                assert_eq!(dl.current_clip(), dl.viewport);

                let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
                assert!(
                    texts.contains(&"CHAIN")
                        && texts.contains(&"Overview")
                        && texts.contains(&"+ Mod")
                        && texts.contains(&"+ FX"),
                    "expected unified chip strip for {name} (scale {scale}), got {texts:?}"
                );
                assert!(
                    texts.iter().any(|t| t.contains("-2.9 dB")),
                    "expected preformatted peak_db_label for {name} (scale {scale})"
                );
                assert!(
                    dl.hits()
                        .find_target(HitTarget::Rack(RackHit::AddChainEffect))
                        .is_some()
                        && dl
                            .hits()
                            .find_target(HitTarget::Rack(RackHit::AddModulator))
                            .is_some(),
                    "Bus/Return/Master Sound Rack must emit AddChainEffect and AddModulator hit targets"
                );
                if has_fx {
                    assert!(
                        dl.hits()
                            .find_target(HitTarget::Rack(RackHit::ChainEffect(501)))
                            .is_some(),
                        "populated chain must emit clickable ChainEffect hit target"
                    );
                    assert!(
                        texts.iter().any(|t| t.contains("Glue Comp")),
                        "populated chain must render effect name"
                    );
                } else {
                    assert!(
                        texts.iter().any(|t| t.contains("+ Add Stereo Effect")),
                        "empty chain must render empty prompt"
                    );
                }
            }
        }
    }
}
