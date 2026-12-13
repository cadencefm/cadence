//! Searchable reference. Bound actions use the same dispatch tables and tagged
//! petals as the palette. Pointer gestures and modal grammars have their own prose.
use super::bindings::{HELP_BINDINGS, PROPERTY_BINDINGS, SETTINGS_BINDINGS};
use super::browser::{FileVerb, PresetVerb};
use super::performance::{self, JamVerb as Jam, LiveVerb as Live};
use super::shortcuts::{chords, clear_text_hint, modal_hint, ShortcutIndex};
use super::{
    ChordContext, HelpVerb, NormalVerb as N, OverlaySubMode, PropertyVerb, SettingsVerb,
    StudioCommand as C, TransportCommand as Transport,
};
use crate::layout::{DeckKind, WorkspacePreset};
use crate::view::{HelpEntry, HelpTab};
use crate::{KeyModifiers, RadialCommand as R};

fn row(tab: HelpTab, category: &'static str, keys: String, summary: &'static str) -> HelpEntry {
    HelpEntry {
        tab,
        category,
        keys,
        summary,
    }
}

impl ShortcutIndex {
    pub(crate) fn help_entries(&self) -> Vec<HelpEntry> {
        use super::dialog::DialogAction;
        use HelpTab::*;
        let accept = DialogAction::Accept.label();
        let cancel = DialogAction::Cancel.label();
        let filter = DialogAction::Filter.label();
        let cycle = DialogAction::cycle();
        let picker_rows = DialogAction::rows();
        let finder = super::browser::system_dialog_hint();
        let key = |verb| self.key(verb).unwrap_or_default();
        let chord = |verb| self.chord(verb).unwrap_or_default();
        let path = |command| self.path(command).unwrap_or_default();
        let deck = |kind| path(C::GoDeck(kind).into());
        let transport = |command| path(C::Transport(command).into());
        let modal = |context, verb| chords(context, verb).next().unwrap_or_default();
        let settings =
            |verb| modal_hint(SETTINGS_BINDINGS, OverlaySubMode::Browse, verb).unwrap_or_default();
        let property =
            |verb| modal_hint(PROPERTY_BINDINGS, OverlaySubMode::Browse, verb).unwrap_or_default();
        let preset_cats = [PresetVerb::PreviousCategory, PresetVerb::NextCategory]
            .into_iter()
            .filter_map(PresetVerb::primary_label)
            .collect::<Vec<_>>()
            .join("/");
        let file_tabs = [FileVerb::PreviousTab, FileVerb::NextTab]
            .into_iter()
            .filter_map(FileVerb::primary_label)
            .collect::<Vec<_>>()
            .join("/");
        let aliases = |verb| {
            chords(ChordContext::Workspace, verb)
                .collect::<Vec<_>>()
                .join(" · ")
        };

        let bloom = self
            .bloom_hints()
            .into_iter()
            .map(|(key, action)| format!("{key} {action}"))
            .collect::<Vec<_>>()
            .join(" · ");
        let score = key(N::Studio(C::GoDeck(DeckKind::Arrange)));
        let material = key(N::Studio(C::GoDeck(DeckKind::Pattern)));
        let sound = key(N::Studio(C::GoDeck(DeckKind::Rack)));
        let mixer = key(N::Studio(C::GoDeck(DeckKind::Mixer)));
        let sample = key(N::Studio(C::GoDeck(DeckKind::Sample)));
        let target = key(N::OpenTargetPie);
        let go = key(N::OpenLeader(crate::RadialLeader::Go));
        let play = key(N::Studio(C::PlayOrStopPreview));
        let play_from = key(N::Target(super::TargetVerb::PlayFromTarget));
        let transport_pie = key(N::OpenLeader(crate::RadialLeader::Transport));
        let layout = key(N::OpenLeader(crate::RadialLeader::Window));
        let lens = key(N::OpenLeader(crate::RadialLeader::Lens));
        let mute = key(N::Target(super::TargetVerb::MuteOrBypass));
        let solo = key(N::Target(super::TargetVerb::SoloTarget));
        let exact = key(N::Target(super::TargetVerb::ExactValueEntry));
        let reset = key(N::Target(super::TargetVerb::ResetDefault));
        let rename = key(N::Target(super::TargetVerb::RenameOrProperties));
        let audition = key(N::Target(super::TargetVerb::AuditionTarget));
        let duplicate = key(N::Target(super::TargetVerb::DuplicateOrDerive));
        let fit = key(N::FitFrameZoom);
        let delete = key(N::Target(super::TargetVerb::DeleteOrClear));
        let clear = key(N::Target(super::TargetVerb::DeleteContainer));
        let create = key(N::Target(super::TargetVerb::ComposeOrCreate));
        let open = key(N::Target(super::TargetVerb::ActivateOrOpen));
        let palette = key(N::Studio(C::OpenPalette));
        let browse = chord(C::BrowseSamples);
        let save = chord(C::SaveActive);
        let save_as = chord(C::OpenSaveAs);
        let undo = chord(C::Undo);
        let jam = chord(C::ToggleJam);
        let file_hub = aliases(C::file_tab(crate::FileHubTab::Quick));
        let presets = WorkspacePreset::ALL
            .map(|preset| {
                format!(
                    "{} {}",
                    path(C::LayoutPreset(preset.index()).into()),
                    preset.label()
                )
            })
            .join(" · ");
        let standard = [
            C::Undo,
            C::Redo,
            C::Cut,
            C::Copy,
            C::Paste,
            C::PasteInPlace,
            C::SelectAllContext,
            C::SaveActive,
            C::OpenSaveAs,
            C::file_tab(crate::FileHubTab::Quick),
            C::file_tab(crate::FileHubTab::Export),
            C::CreateNode,
            C::NewProject,
            C::SONG_PROPERTIES,
            C::OpenSettings,
            C::ToggleJam,
            C::Quit,
        ]
        .into_iter()
        .map(aliases)
        .collect::<Vec<_>>()
        .join(" · ");

        vec![
            row(Navigate, "DECKS",
                format!("{score} Score · {material} Material Rack · {sound} Sound Rack · {mixer} Mixer · {sample} Sample · {}/{} · {go} pie",
                    key(N::CycleFocusNext), key(N::CycleFocusPrev)),
                "In Studio, jump straight to a lens or cycle tiles. The Go pie also opens Bank, Macros, Take, Graph, Devices and Output."),
            row(Navigate, "PALETTE",
                format!("{palette} · {} · {cycle} · {accept} · {cancel}", aliases(C::OpenPalette)),
                "Search the Action Palette for an action, lens, workflow, effect, section, node, lane, channel, macro or modulation."),
            row(Navigate, "CURSOR PIES",
                format!("{target} target/bind · {go} go · {transport_pie} transport · {layout} layout/zoom · {lens} lens · Right-Hold · {cancel}"),
                "Hold a pie key or the right mouse button, aim at a sector and release. Return to the center to cancel. Drag sculpt sliders with the left button."),
            row(Navigate, "MOUSE & GESTURES",
                "Left-Click/Drag/Double-Click · Shift+Drag 10× fine · Alt+Click reset · Alt+Drag dup · Middle-Drag pan · Middle-Click · Right-Hold ray · Wheel · Shift+Wheel · Cmd/Ctrl+Wheel · Alt+Wheel · Pinch".into(),
                "Left-Click selects or re-anchors an open radial. (dx - dy) Left-Drag turns knobs and faders. Middle-Click toggles Phrase Bloom or the Target Pie. Shift+Wheel scrolls horizontally. Pinch zooms in time. Alt+Pinch zooms vertically."),
            row(Navigate, "LEFT-HAND CLUSTER",
                format!("{mute} mute/byp · {solo} solo · {} exact · {reset} reset · {rename} rename/props · {audition} audition · {duplicate} dup/fork · {fit} fit · {delete} del · {clear} del container · {create} compose/add · {play} · {play_from}",
                    self.keys(N::Target(super::TargetVerb::ExactValueEntry)).collect::<Vec<_>>().join("/")),
                "Point at a control or object before pressing a key. Away from a target, these actions use the active lens selection."),
            row(Navigate, "CUA SHORTCUTS", standard,
                "Undo · Redo · Cut/Copy/Paste/Paste in place/Select all · Save/Save as · File Hub · Export · Create/New project · Song properties · Settings · Jam · Quit. Use Cmd on macOS or Ctrl."),
            row(Navigate, "LAYOUT & ZOOM",
                format!("{} max · {} pin · {} next · {} close · {} only · {fit} fit · {} zoom in · {} out · {} reset",
                    path(C::ToggleZoom.into()), path(R::WindowTogglePin), path(R::WindowCycleFocus),
                    path(R::WindowCloseDeck), path(R::WindowOnlyDeck), chord(C::ZoomViewIn),
                    chord(C::ZoomViewOut), chord(C::ZoomViewReset)),
                "Manage tiles independently. Fit frames the current song, waveform or pattern."),
            row(Navigate, "WORKSPACE PRESETS", presets,
                "Choose a complete workspace layout from the Layout pie. The direct number keys switch lenses."),
            row(Navigate, "SEARCH",
                format!("{} Bank · {} Help · {} filter · {accept} · {cancel} · {}", key(N::OpenSearch),
                    key(N::Studio(C::HELP)), modal_hint(HELP_BINDINGS, (), HelpVerb::StartSearch).unwrap_or_default(), clear_text_hint()),
                "Filter in Bank, browsers, File Hub, pickers and Help. Enter applies. Escape clears the filter, then closes."),
            row(Navigate, "GRAPH",
                format!("{} · Click/{open} open · {create} add link · {exact} edit · {rename} route · {delete}/{clear} unlink · {lens} lens · {fit} fit", deck(DeckKind::Graph)),
                "Use the Lens pie to switch between Signal and Composition. Open a destination, route a bus or add and unlink Send, Mod and Duck cables."),
            row(Compose, "ARRANGE",
                format!("{score} · Drag move/trim · Alt+Drag dup · Click section · {duplicate} dup · {mute}/{solo} mute/solo · {rename} edit · {delete}/{clear} del · {lens} lens · {fit} fit"),
                "Drag placements across bars and lanes. Select a section to inspect its loops in Orbit."),
            row(Compose, "PHRASE BLOOM",
                format!("{material} · {create} or Middle-Click · {bloom} · {cancel}"),
                "On editable Notes, continue by step, skip, fifth or octave. Phrase Bloom takes over these Studio keys until you close it."),
            row(Compose, "PIANO ROLL",
                format!("{material} · Click toggle/select · Shift+Drag select group · Drag move/trim · Double-Click/{delete} del · {target}/Right-Click Note Sculpt · {audition} audition"),
                "Select notes and drag a gate or velocity handle to adjust the group. Sculpt velocity, gate, probability and timing on a single note."),
            row(Compose, "CONDUCTOR ORBIT",
                format!("{palette} → Open Orbit · Drag phase handle · Click ring/callout"),
                "Compare repeating parts in a section. Follow the playhead ray, select a sibling and drag its offset handle to shift its phase."),
            row(Compose, "DERIVED & FREEZE",
                format!("Click source pill · {duplicate} fork · {} derive · {target} → Freeze/Vary/Inspect", key(N::Target(super::TargetVerb::DeriveTransform))),
                "Follow source pills, fork independent copies or freeze generated material into editable steps."),
            row(Compose, "VALUES",
                format!("{material} · Drag breakpoint · {exact} exact · {delete} delete point · {lens} interpolation"),
                "Draw breakpoint curves with Hold or Ramp interpolation. Follow links to macros and modulation targets."),
            row(Algebra, "VARIATION",
                format!("{target} → Vary · Detach Node (Palette) · Local scope"),
                "A Variation stores changes to its base. Local edits apply to a placement. Detach materializes a full copy."),
            row(Algebra, "CONTEXT",
                "Conductor (Song → Section → Instance) · Voice (Lane → Placement) · Source/Section/Visit/Local".into(),
                "Tempo and meter follow song time. The context selects key, harmony and feel. Lane and placement add voice settings."),
            row(Algebra, "EUCLIDEAN",
                format!("{} → Euclidean · {rename} edit · {target} → Freeze", chord(C::CreateNode)),
                "Generate a Euclidean rhythm from pulses, steps and rotation. Freeze to edit individual steps."),
            row(Algebra, "HARMONY",
                "+ Stage · follow · mask · transpose · velocity · control · from · fold".into(),
                "Follow a degree curve, mask by rhythm, transpose, scale velocity, attach per-note control or fold the octave range."),
            row(Algebra, "TIME & GROOVE",
                "+ Stage · arp · swing · ratchet · time scale · shift · reverse".into(),
                "Arpeggiate held chords, apply micro-swing, create ratchets, stretch time, rotate or reverse a phrase."),
            row(Algebra, "STRUCTURE",
                format!("+ Stage · every · concat · stack · shape · chance · {mute} bypass"),
                "Alternate, concatenate or stack phrases. Shape velocity and gate. Bypass transforms that preserve type and period."),
            row(SoundFx, "ROTARY KNOB GRID",
                format!("(dx - dy) Left-Drag · Shift+Drag 10× fine · Alt+Click/{reset} reset · Double-Click/{exact} exact · Right-Click/{target} Bind Pie"),
                "Read the modulation ring around a dial and use the center detent on bipolar controls."),
            row(SoundFx, "RACK PANEL",
                format!("{sound} · Module pills · Rotary knob grid · 2D plot + corner DRY SCOPE · {create}/{delete} add/del module · {lens} tab · {target} Bind Pie · {audition} audition"),
                "Edit a module, adjust outgoing cables and inspect its waveform or filter response alongside the dry signal."),
            row(SoundFx, "PATCHBAY & ZONES",
                format!("{sound} → {lens} (Patchbay/Zones) · Drag port to patch · {duplicate} patch · Drag cable knob · Drag zone box · {create}/{duplicate}/{delete} zone · {browse} sample"),
                "Patch audio and control signals, including delayed feedback, or map zones by key and velocity."),
            row(SoundFx, "PRESETS",
                format!("{palette} → Browse Rack Presets · {preset_cats} category · {picker_rows} preview · {filter} filter · {accept} load · {cancel} restore"),
                "Preview templates and saved synth, drum, sampler and modular rack presets before committing."),
            row(SoundFx, "MIXER & FX",
                format!("{mixer} · Drag fader/pan/send · {mute}/{solo} mute/solo · {create} add FX/send/duck · {reset} unity · {exact} exact · Right-Click/{target} Bind Pie"),
                "Console strips and 8 zero-alloc studio effects including EQ, Filter, Comp, Limiter, Drive, Delay, Chorus and Reverb."),
            row(SoundFx, "SAMPLE / SLICE",
                format!("{sample} · {browse} browse · Drag crop/loop/slice flags · {create} slice · {delete}/{clear} del/clear · {rename} rename · {audition} audition · {fit} fit · {target} Sample Pie"),
                "Zoom the waveform, slice transients or a grid, build a rack kit, edit a WAV and write RIFF metadata."),
            row(SoundFx, "BOUNCE & RECORD",
                format!("{} bounce · {} record audio · {} dialog · {} monitor",
                    transport(Transport::OpenBounceDialog), transport(Transport::ToggleAudioRecord), transport(Transport::OpenRecordDialog), transport(Transport::CycleInputMonitor)),
                "Resample a selection into a Sampler Rack or record quantized 24-bit WAV audio from an input."),
            row(LiveJam, "TRANSPORT PIE",
                format!("{play} · {play_from} play from target · {} loop · {transport_pie} pie", key(N::Studio(C::ToggleLoop))),
                "Control playback, loop bounds, take arming, audio capture, bounce and live timing."),
            row(LiveJam, "STAGING",
                format!("{} · {undo} pop · {}",Live::Stage.label(),cancel),
                "Stage synchronized launches, mutes, solos and section jumps. Choose Fire or Discard in the Stage pie."),
            row(LiveJam, "MACROS",
                format!("{} · Drag dials and range bars · {create} bind · {exact} exact · {reset} reset · {rename} rename · {target}/Right-Click Bind Pie", deck(DeckKind::Macros)),
                "8 project macro controls (M1–M8) with modulation arcs, multi-parameter ranges and MIDI Learn."),
            row(LiveJam, "DEVICES",
                format!("{} · {lens} Audio ↔ MIDI · {} learn · {create} add map · {mute} invert · {delete}/{clear} del/clear · {rename} rescan", deck(DeckKind::Midi), key(N::Target(super::TargetVerb::MidiLearn))),
                "Choose ports in DEVICE & PROFILE. For NOTE+CC REC, search the palette for Toggle MIDI Note + CC Recording."),
            row(LiveJam, "LAUNCHPAD",
                format!("{} (Bank) · Click/{open} launch · {create} add · {mute}/{solo} mute/solo · {delete} release · {audition} audition", deck(DeckKind::Bank)),
                "Launch parts by lane, inspect an orbit or trigger a section jump."),
            row(LiveJam, "JAM & ALT LAYER",
                format!("{jam} · {} · {} sections · {} lanes · {} piano · {} oct · {} · {} · {} · {}",
                    path(R::EnterJam),performance::sections(KeyModifiers::NONE),performance::lanes(KeyModifiers::NONE),performance::notes(),Jam::octave_keys(),
                    performance::sections(KeyModifiers::ALT),performance::lanes(KeyModifiers::ALT),
                    Live::group(&[Live::Mute,Live::Solo,Live::Release,Live::Keep]),Live::Stage.label()),
                "Play the keyboard in Jam. Use the Alt layer in Studio to jump sections, override lanes or keep changes."),
            row(LiveJam, "TAKE DECK",
                format!("{} · {} arm take · Click bar · {open}/{} keep range · {save}/{save_as} save · {delete}/{clear} clear/discard", deck(DeckKind::Take), transport(Transport::ToggleTakeArmed),Live::Keep.label()),
                "Record live launches, mutes, section jumps and edits for selective Keep into Score."),
            row(FilesCli, "FILE HUB",
                format!("{file_hub} · {save_as} · {} export · {save} save · {file_tabs} Tab 1–{} · {filter} filter · {finder} Finder", chord(C::file_tab(crate::FileHubTab::Export)),crate::FileHubTab::ALL.len()),
                "Quick Open · Browse · Save (Bundle/Preset/MIDI/Take) · Import · Export WAV/Stems"),
            row(FilesCli, "SONG PROPS",
                format!("{} · {} · Click cycle/edit · {}/{} adjust · Alt-Click/{} reset · {} undo",
                    chord(C::SONG_PROPERTIES), path(C::SONG_PROPERTIES.into()), property(PropertyVerb::Adjust(-1)),
                    property(PropertyVerb::Adjust(1)), property(PropertyVerb::ResetRow), modal(ChordContext::SongProperties, C::Undo)),
                "Edit title, tempo, time signature, key, scale, harmony, feel, length, end rule and live timing."),
            row(FilesCli, "SETTINGS",
                format!("{} · {} · Click cycle/edit · {}/{} dir · {} Finder · {} save",
                    chord(C::OpenSettings), path(C::OpenSettings.into()), settings(SettingsVerb::AddDir), settings(SettingsVerb::RemoveDir),
                    settings(SettingsVerb::PickFolderDialog), modal(ChordContext::Settings, C::SaveConfig)),
                "Theme · UI scale · layout · follow · sample and preset directories"),
            row(FilesCli, "CLI & IO",
                "--project · --import · --render · --take · --stdio".into(),
                "Launch or import a song, render WAV files, replay a take, recover work and control Cadence over JSONL or MCP."),
        ]
    }
}
