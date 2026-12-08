//! Semantic modal overlays (Capsule Radial, Browser, Authoring/Workflow drafts,
//! ValueInput, Picker, Event Provenance, Confirm, Tabbed & Searchable Help, Settings,
//! File Hub, Inspect/Assets, and Tutorial).
use crate::authoring::DraftView;
use crate::radial::{RadialOrigin, RadialPetalKind};
use crate::state::ActiveOverlay;
use crate::{
    App, BrowserView, EventInspectionView, GrooveBrowserView, PaletteView, PickerView,
    PresetBrowserView, SongPropertiesView, ValueInputView, TUTORIAL,
};
use cadence_core::music::note_name;
use cadence_core::params::{ParamAddress, VoiceSlotParam};
use cadence_core::runtime::AudioSnapshot;

/// Viewport anchoring mode for an open [`RadialHaloView`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RadialAnchor {
    /// Keyboard-summoned radial centered over the active workspace / focused deck stage.
    FocusedDeck,
    /// Pointer-summoned radial anchored at logical viewport coordinates `[x, y]`.
    Screen([f32; 2]),
}

/// Live semantic view of one capsule petal on an open [`RadialHaloView`] ring.
#[derive(Clone, Debug, PartialEq)]
pub enum RadialPetalKindView {
    Action {
        badge: Option<String>,
        destructive: bool,
    },
    SubRing {
        count: usize,
    },
    Sculpt {
        base_norm: f32,
        effective_norm: f32,
        default_norm: Option<f32>,
        bipolar: bool,
        discrete: bool,
        disabled: bool,
        value_label: String,
        driver_badge: Option<String>,
        automated: bool,
    },
}

/// One projected capsule petal on [`RadialHaloView`] (`<= 8` petals per ring).
#[derive(Clone, Debug, PartialEq)]
pub struct RadialPetalView {
    pub tag: Option<char>,
    pub label: String,
    pub kind: RadialPetalKindView,
    pub is_selected: bool,
}

/// Live projected snapshot of the unified Capsule Radial menu (`OverlayView::Radial`).
#[derive(Clone, Debug, PartialEq)]
pub struct RadialHaloView {
    pub title: String,
    pub subtitle: Option<String>,
    pub breadcrumb: Vec<String>,
    pub anchor: RadialAnchor,
    pub compact: bool,
    pub selected: usize,
    pub petals: Vec<RadialPetalView>,
    pub can_go_back: bool,
    /// Inline exact value buffer when `=` `ValueInput` is stacked on top of the radial.
    pub value_input_text: Option<String>,
    /// Inline units/error/preview hint when `=` `ValueInput` is stacked on top of the radial.
    pub value_input_hint: Option<String>,
}

#[derive(Clone, Debug)]
pub enum OverlayView {
    Radial(RadialHaloView),
    Browser(BrowserView),
    PresetBrowser(PresetBrowserView),
    GrooveBrowser(GrooveBrowserView),
    SongProperties(SongPropertiesView),
    Palette(PaletteView),
    Authoring(DraftView),
    ValueInput(ValueInputView),
    Picker(PickerView),
    EventInspection(EventInspectionView),
    Confirm {
        title: &'static str,
        message: String,
    },
    Help(HelpView),
    Settings(SettingsView),
    FileHub(FileHubView),
    Inspect {
        title: &'static str,
        lines: Vec<String>,
        scroll: usize,
    },
    Tutorial {
        step: usize,
        total: usize,
        title: &'static str,
        body: &'static str,
        command: &'static str,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpTab {
    All,
    Navigate,
    Compose,
    Algebra,
    SoundFx,
    LiveJam,
    FilesCli,
}

impl HelpTab {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Navigate,
        Self::Compose,
        Self::Algebra,
        Self::SoundFx,
        Self::LiveJam,
        Self::FilesCli,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Navigate => "Navigate",
            Self::Compose => "Compose",
            Self::Algebra => "Node Algebra",
            Self::SoundFx => "Sound & FX",
            Self::LiveJam => "Live & Jam",
            Self::FilesCli => "Files & CLI",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HelpEntry {
    pub tab: HelpTab,
    pub category: &'static str,
    pub keys: &'static str,
    pub summary: &'static str,
}

#[derive(Clone, Debug)]
pub struct HelpView {
    pub tabs: Vec<(&'static str, bool)>,
    pub active_tab: usize,
    pub query: String,
    pub searching: bool,
    pub scroll: usize,
    pub entries: Vec<HelpEntry>,
    pub total_entries: usize,
}

#[derive(Clone, Debug)]
pub struct SettingsRowView {
    pub group: &'static str,
    pub label: String,
    pub value: String,
    pub detail: String,
    pub selected: bool,
    pub adjustable: bool,
}

#[derive(Clone, Debug)]
pub struct SettingsView {
    pub rows: Vec<SettingsRowView>,
    pub cursor: usize,
    pub dirty: bool,
    pub config_path: String,
    pub editing_prompt: Option<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct FileHubRowView {
    pub section: &'static str,
    pub badge: &'static str,
    pub label: String,
    pub value: String,
    pub detail: String,
    pub selected: bool,
    pub is_action: bool,
    pub is_dir: bool,
}

#[derive(Clone, Debug)]
pub struct FileHubView {
    pub tabs: Vec<(&'static str, bool)>,
    pub active_tab: crate::FileHubTab,
    pub current_dir: String,
    pub query: String,
    pub searching: bool,
    pub editing_field: Option<String>,
    pub rows: Vec<FileHubRowView>,
    pub cursor: usize,
    pub preview: String,
    pub export_summary: Option<crate::ExportSummary>,
}

pub const HELP_ENTRIES: &[HelpEntry] = &[
    // Navigate & Layout
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "DECKS",
        keys: "ga/Ctrl+a · gb/Ctrl+b · gp/Ctrl+p · gw · gm/Ctrl+m · gi/Ctrl+i · gk/Ctrl+k · gt/Ctrl+t · gG/Ctrl+g · gd/Ctrl+d · go/Ctrl+o",
        summary: "Jump directly to Arrange · Bank · Pattern · Sample/Wave · Mixer · Instrument · Macros · Take · Signal Graph · Devices · Output",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "PALETTE",
        keys: ": · Ctrl+Shift+p · ↑/↓ · Tab · Enter · Esc",
        summary: "Fuzzy Action Palette: search any action, deck, workflow, FX, section, node, lane, channel, macro or modulation",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "CONTEXT MENU",
        keys: "; · Right-Click · j/k · h/l H/L · Alt+h/l · Enter · Bksp · Esc",
        summary: "Anchored contextual & sculpt menu on any deck: 1-char mnemonics, nested sub-menus, live inline parameter scrub bars & drag-to-scrub",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "MODALS",
        keys: "Ctrl+Shift+f/o/s/e/i/,/b/n/? · Ctrl+Shift+j · gj",
        summary: "File Hub · Open · Save As · Export · Song Properties · Settings (Ctrl+,) · Sample Browser · Create Menu · Help · Jam",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "LAYOUT",
        keys: "z1–z4 · zz · zp · zx · zo · Ctrl+w · Tab/Shift+Tab",
        summary: "Layout presets (Compose/Perform/Sound/Mix) · zoom full-screen · pin · close · only · window prefix · cycle focus",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "NAV",
        keys: "0/$ · G/End · PgUp/PgDn · gg/ge · Enter · Esc · Bksp · z=/z-/z0 · Ctrl+=/−/0",
        summary: "Start/end of focused list or timeline · page scroll · song start/end · follow/exact · unwind trail · zoom time",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "SEARCH",
        keys: "/ · Enter · Esc · Ctrl+u",
        summary: "Universal filter in Bank, Sample/Preset/Groove Browsers, File Hub, Picker & Help · Enter applies · Esc clears then closes",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "GRAPH",
        keys: "gG/Ctrl+g · hjkl · Enter · o/r · a · s/m/d · e · x/X · v",
        summary: "Interactive 5/6-column Signal Graph incl. FX nodes: open deck · route bus · add/edit/unlink Send, Mod & Duck cables · v shows the Composition Graph",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "COMPOSITION",
        keys: "gG then v · hjkl · Enter · e edit (h/l param) · d · x · r · v",
        summary: "Sources, each stage of transforms, lanes and instruments · solid cable main input, dashed side input · unnamed 1-pointer transforms fold inline · e sculpts parameters in place",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "MODAL EDIT",
        keys: "NORMAL: hjkl/H/L/{/}/w/b nav · &/gl links · e EDIT (h/l H/L adjust · j/k row · J/K reorder · Bksp reset · Enter exact · Esc NORMAL) · i INSERT",
        summary: "Consistent modal grammar: NORMAL strictly navigates and runs explicit structural verbs · e enters zero-modifier home-row EDIT · Esc returns cleanly to NORMAL",
    },
    // Compose & Edit
    HelpEntry {
        tab: HelpTab::Compose,
        category: "ARRANGE",
        keys: "hjkl · H/L · e EDIT (h/l move · j/k lane · ,/. </> resize · o scope) · d dup · vp/vo/vr · Enter · n→t · r/x/X",
        summary: "Navigate lanes/bars/sections · press e to move/resize/re-lane placements directly · Overview/Roll · open/place · edit/del Section",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "NOTES",
        keys: "h/l step · {/} bar · j/k voice · w/b note · e EDIT (j/k pitch · J/K oct · h/l gate · ,/. vel · (/)/n offset · o/O/s chord/sub/div · v/V voice · c/p/t cond/prob/ret · x/X del) · i insert · A audition",
        summary: "2D polyphonic & sub-step sculpting inside EDIT (e) · exact offset via : Palette · piano/degree step entry in INSERT (i) · A audition",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "STEP INSERT",
        keys: "i · 1–8 · zsxdcvgbhnjm, · Shift · </> oct · . rest · Esc",
        summary: "Piano-keyboard step entry (preserves chord stack when editing a chord voice) · Shift accents · . rest · Esc normal",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "FORK & FREEZE",
        keys: "' (apostrophe) · f fork · F freeze · o local (Placement)",
        summary: "Arm From-Here fork (next edit forks from current bar) · fork pattern · freeze to literal · open local occurrence",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "DERIVED",
        keys: "H/L source · {/} bar · w/b event · Enter/gs open · e EDIT (h/l parameter) · r edit · F freeze",
        summary: "Cycle horizontal source chips · jump bars or active events · press e to sculpt parameters in place (swing, chance, time scale, ratchet, transpose) · freeze",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "CHAIN",
        keys: "Placement/Lane deck · d wrap · b bypass · J/K reorder · x unwrap · e EDIT (h/l param) · Enter open",
        summary: "The CHAIN rows list what a placement plays, source first · wrap transforms inline without naming · bypass, reorder, unwrap, or sculpt parameters with live preview",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "VALUES",
        keys: "h/l · {/} bar · w/b · e EDIT (j/k value · h/l slide · m Hold/Ramp · x del) · Enter exact · & consumers",
        summary: "Browse steps/breakpoints · press e to sculpt values/slide/Hold-Ramp directly · exact ValueInput · inspect Mod/Control consumers (&)",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "CREATE & EDIT",
        keys: "n · d · r · [N]y/p/P · @ repeat · ; menu · u/Ctrl+z · U/Ctrl+r/Ctrl+Shift+z",
        summary: "Create sources, transforms, variations, lanes & sections · wrap any transform · edit in-place · repeat last edit (@) · context menu (;) · undo/redo",
    },
    // Node Algebra, Context & Variations
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "VARIATION",
        keys: "Vary Node (Palette) · Detach Node · o local (Placement)",
        summary: "A Variation follows its base node and stores only changed/rested steps; Placement exceptions apply to one occurrence; Detach materializes a full copy",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "CONTEXT",
        keys: "Conductor (Song → Section → Instance) · Voice (Lane → Placement) · Follow/Own/Instance",
        summary: "Key, harmony, tempo and feel inherit from the conductor by time; transpose, dynamics and local feel come from the lane and placement",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "EUCLIDEAN",
        keys: "n→e (New Euclidean) · r edit · F freeze",
        summary: "Generate Bjorklund Euclidean rhythm (pulses, steps, rotation) via Create workflow · r edits parameters · F freezes to literal",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "HARMONY",
        keys: "d (Wrap) · follow · mask · transpose · velocity · control · from · fold",
        summary: "Follow degree curve · mask by rhythm · transpose · scale velocity · attach per-note Control curve · notes from values · octave range-fold",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "TIME & GROOVE",
        keys: "d (Wrap) · arp · swing · ratchet · time scale · shift · reverse",
        summary: "Arpeggiate held chords (up/down/up-down/random) · micro-swing · sub-step ratchets · rational time scale · rotate · mirror",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "STRUCTURE",
        keys: "d (Wrap) · every · concat · stack · shape · chance · b bypass",
        summary: "Cycle alternation · sequence nodes · poly-stack · velocity/gate envelope · seeded chance · bypass any type/period-preserving transform",
    },
    // Sound & Studio FX
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "RACK PANEL",
        keys: "H/L tab · h/l module · j/k param · w/b group · e EDIT (h/l adjust · J/K pin order · Bksp reset) · a/x mod · p/&/r/o/X",
        summary: "Unified Eurorack Panel: Quick curated pins or per-module faceplate · Enter exact · a/x mod · p pin · & links · r rename · o route",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "PATCHBAY",
        keys: "hjkl node · w/b cable · e EDIT (h/l amt · j/k cable · Bksp reset) · c patch · C/Enter exact · x cut/del · a mod · p pin · & links",
        summary: "4-column Eurorack patchbay (SOURCES | MODULATORS | PROCESSORS | VCA / OUT) · attenuverter cables with z-1 feedback · Enter→Panel",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "RACK ZONES",
        keys: "h/l zone · j/k ctrl · w/b group · e EDIT (h/l adjust · J/K reorder · Bksp reset) · a/d/x zone · r ren · B sample · & links",
        summary: "Horizontal Zone strip + 2D Key×Velocity map + vertical Zone/Voice/Rack controls · each zone owns its modular graph · Enter exact/browse",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "PRESETS",
        keys: "P (Rack) · h/l H/L category · j/k preview · / filter · A audition · s save · R reload · Enter load · Esc restore",
        summary: "Unified Rack Preset Browser (All/Synth/Sampler/Drums/Kit/Modular + bare templates) with live non-destructive preview",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "MIXER",
        keys: "gm/Ctrl+m · h/l strip · j/k row · e EDIT (h/l adjust · J/K reorder · Bksp reset) · a add · o ch · & links · b/r/v fx · C clip",
        summary: "Strips + vertical FX/SND/OUT/DUCK stack · e enters EDIT · Enter open/exact · f/w/d fx/send/duck · m/s mute/solo · C/tC clears clip",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "STUDIO FX",
        keys: "f (Mixer/Ch) · j/k param · w/b group · e EDIT (h/l adjust · J/K reorder · Bksp reset) · r rename · v move · m bypass · & links · X del",
        summary: "8 zero-alloc native FX (EQ, Filter, Comp, Limiter, Drive, Delay, Chorus, Reverb) · live modulated values · press e to sculpt",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "FILTER GROOVES",
        keys: "P/Enter (Filter) · / filter · j/k live preview · f fork pattern · s save · o load bank",
        summary: "Browse or load any filter_grooves.json / *.grooves.json bank (up to 128 slots) with live non-destructive preview · f forks · s saves · o picks bank",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "BOUNCE",
        keys: "tb · Bounce Selection (Palette)",
        summary: "Resample lane, node, or bars into a new Sampler Rack or directly into any Rack zone's Sampler module",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "RECORD AUDIO",
        keys: "ta · tA · ti · Record Audio (Palette)",
        summary: "Arm/stop quantized 24-bit WAV audio input recording (ta), open Record dialog (tA), cycle input monitor (ti) — lands in Sampler + Arrange or Rack zone",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "SAMPLES",
        keys: "B/gS/Ctrl+Shift+b · Sample row Enter · / filter · A audition · r/R reload/rescan · Esc",
        summary: "Open Sample Browser to load WAV into active zone's Sampler module (auto-adds Sampler if needed) with RIFF smpl/inst/cue metadata",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "SAMPLE / SLICE",
        keys: "gw · W (Rack) · h/l scrub · w/b slice · =/- zoom · e EDIT ([/] crop · {/} loop · m/s/d/D · Bksp reset) · E/T/N WAV · ta rec · A play · K kit · W RIFF",
        summary: "Zoomable Waveform, Slicer & Live Input Recording Monitor deck: zero-crossing crop/loop, transient/grid slicing, offline WAV Trim/Normalize/Reverse/Fade (undoable), Slice→Rack Kit & lossless RIFF cue/labl write",
    },
    // Live Performance, Launchpad & Jam
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "TRANSPORT",
        keys: "Space · Home · \\ · [/] · tc/tp · tC · te · tr/tR · ta/tA/ti · ts · tl/tx · tf · tb · tq/tQ/tE",
        summary: "Play · stop · loop · cue · clear clips (tC) · end rule · arm take (tr) · audio rec/dialog/monitor (ta/tA/ti) · follow · bounce · LiveTiming",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "STAGING",
        keys: "S · Alt+Enter · Enter/f/S · x · u · Esc",
        summary: "Stage synchronized multi-lane launches/mutes/solos/releases (S never shadowed) · Enter/f/S fire on boundary · x discard · u pop · Esc keep/discard",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "MACROS",
        keys: "gk/Ctrl+k · h/l 1–8 slot · j/k dial/binding · e EDIT (h/l H/L dial/min/max · J/K reorder · Bksp reset) · a/r/&/v/x/X",
        summary: "1D horizontal M1–M8 strip + scrollable Bindings · e enters EDIT · Enter exact ValueInput or jump target · M MIDI learn",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "AUDIO DEV",
        keys: "gd/Ctrl+d · H/L tab · j/k row · w/b group · e EDIT (h/l cycle · Bksp reset) · Enter pick/run · r rescan · Ctrl+s",
        summary: "Audio Output/Input/Cue, Input Mode/Monitor & Latency Trim, Sample Rate & Buffer Size with ms latency, live CPU/xruns/input meters, Audio Panic & Restart",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "MIDI CTRL",
        keys: "gd/Ctrl+d · H/L tab · j/k row · w/b group · e EDIT (h/l cycle · Bksp reset) · Enter pick/learn · a add · v inv · r rescan · x/X del/clear · M/R · Ctrl+s",
        summary: "Navigable DEVICE & PROFILE (IN/OUT/Profile/Pads/Pickup) + MAPPINGS · MIDI Learn/Unlearn (M) · NOTE+CC REC (R) · save custom profiles",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "LAUNCHPAD",
        keys: "gb/Ctrl+b · v · zz · j/k lane · h/l slot · e reorder · Enter/Shift+Enter · a/r/X · A audition · x release · m/s",
        summary: "Row-oriented Launchpad (lanes=rows, launchable nodes=horizontal cards) · launch (Shift+Enter now) · add/edit phase/drop · audition · release",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "JAM MODE",
        keys: "gj · Ctrl+Shift+j · 1–0 · q–p + 1–9 · z–, · </> · Ctrl+Shift+p · Ctrl+Shift+/",
        summary: "Live keyboard HUD · jump sections · trigger lane layers · 13-key piano · shift octave · Palette & Help reachable from Jam",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "ALT LAYER",
        keys: "Alt+1–0 · Alt+q–p · Alt+m/M · Alt+s/S · Alt+x/X · Alt+c/C · Alt+Enter",
        summary: "Dedicated live performance layer in any mode: sections · lanes · mute/unmute all · solo/clear · release/all · Keep Override / Atomic Keep All · Stage",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "TAKE DECK",
        keys: "gt/Ctrl+t · tr · h/l · 0/$/G · v · Enter/Alt+c keep · Ctrl+s/Ctrl+Shift+s save · o load · x/X",
        summary: "Arm/disarm take (tr) · browse bars · visual mark range (v) · keep into arrangement · save/save as · load · clear marks · discard",
    },
    // Files, Settings & CLI
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "FILE HUB",
        keys: "gf · Ctrl+Shift+f/o/s/e · Ctrl+s save · H/L Tab 1–5 · e edit/path · / · F · Import: R",
        summary: "5-tab Hub: Quick Open · Browse · Save (+ Bundle/Preset/MIDI/Take) · Import (External Songs/Presets/Grooves/MIDI) · Export WAV/Stems",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "SONG PROPS",
        keys: "gP/Ctrl+Shift+i · j/k · w/b · e EDIT (h/l adjust · Bksp reset) · Enter exact/rename · u/U undo",
        summary: "Edit song Title, Tempo, Time Signature, Key Root, Scale (13 scales), Harmony, Feel, Length (Bars), End Rule & Live Timing cleanly on the undo stack",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "SETTINGS",
        keys: "g,/Ctrl+,/Ctrl+Shift+, · j/k · w/b · e EDIT (h/l adjust · Bksp reset) · Enter exact/toggle · a/x · F · r defaults · Ctrl+s save",
        summary: "Theme · layout · key hints · follow · auto-arm takes · default BPM/key/scale · LiveTiming · sample_dirs/preset_dirs",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "PROJECT & AUDIO",
        keys: "Ctrl+s · Ctrl+Shift+s · Ctrl+Shift+e · gf → Save/Export",
        summary: "Save project · package portable bundle + samples · render 16-bit Master WAV or per-channel Stems · inspect Sample Assets in Palette",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "REBIRTH .RBS",
        keys: "gf → Import (.rbs) · --import-rbs FILE.rbs",
        summary: "Clean-room import of ReBirth RB-338 v1.x & v2.0 songs (2x 303, 808, 909, PCF, Dist, Delay, Comp)",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "RENAME",
        keys: "r (on any deck) · Palette → Rename",
        summary: "Rename instrument, channel, fx, node, lane, section, module, pin, zone, or macro (all variants also available in : Palette)",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "CLI & IO",
        keys: "--project · --import-rbs · --render · --take · --stdio",
        summary: "Launch/import song · offline WAV render · replay live take · crash recovery · JSONL API",
    },
];

impl App {
    fn filtered_help_entries(&self) -> Vec<HelpEntry> {
        let active_tab = self.help_ui.tab.min(HelpTab::ALL.len() - 1);
        let tab_filter = HelpTab::ALL[active_tab];
        let query = self.help_ui.query.trim();
        let q_lower = query.to_ascii_lowercase();
        HELP_ENTRIES
            .iter()
            .copied()
            .filter(|e| {
                let tab_ok =
                    !q_lower.is_empty() || tab_filter == HelpTab::All || e.tab == tab_filter;
                if !tab_ok {
                    return false;
                }
                if q_lower.is_empty() {
                    return true;
                }
                q_lower.split_whitespace().all(|tok| {
                    e.category.to_ascii_lowercase().contains(tok)
                        || e.keys.to_ascii_lowercase().contains(tok)
                        || e.summary.to_ascii_lowercase().contains(tok)
                        || e.tab.label().to_ascii_lowercase().contains(tok)
                })
            })
            .collect()
    }

    pub(crate) fn help_entry_count(&self) -> usize {
        self.filtered_help_entries().len()
    }

    pub(crate) fn build_help_view(&self) -> HelpView {
        let active_tab = self.help_ui.tab.min(HelpTab::ALL.len() - 1);
        let entries = self.filtered_help_entries();
        let tabs = HelpTab::ALL
            .iter()
            .enumerate()
            .map(|(i, t)| (t.label(), i == active_tab))
            .collect();
        HelpView {
            tabs,
            active_tab,
            query: self.help_ui.query.clone(),
            searching: self.help_ui.searching,
            scroll: self
                .help_ui
                .overlay_scroll
                .min(entries.len().saturating_sub(1)),
            total_entries: HELP_ENTRIES.len(),
            entries,
        }
    }

    pub(crate) fn build_settings_view(&self) -> SettingsView {
        let preset_name = match self.config.default_preset {
            1 => "1 · Compose (Arrange + Pattern)",
            2 => "2 · Perform (Arrange + Launchpad)",
            3 => "3 · Sound (Instrument + Pattern)",
            4 => "4 · Mix (Arrange + Mixer)",
            _ => "1 · Compose",
        };
        let default_scale_label = cadence_core::music::named_scale(&self.config.default_scale)
            .map(|s| cadence_core::music::scale_label(&s))
            .unwrap_or("Natural Minor")
            .to_string();
        let mut rows: Vec<SettingsRowView> = crate::SettingsCoreRow::ALL
            .into_iter()
            .map(|row| {
                let (label, value, detail) = match row {
                    crate::SettingsCoreRow::Theme => (
                        "GPU Theme",
                        self.config.theme.label().to_string(),
                        "Switches all GPU decks, cables, meters & HUDs immediately",
                    ),
                    crate::SettingsCoreRow::FontFamily => (
                        "GPU Font",
                        self.config.font_family.label().to_string(),
                        "Switches embedded monospace vector typeface (Intel One / JetBrains)",
                    ),
                    crate::SettingsCoreRow::UiScale => (
                        "UI Scale",
                        format!("{:.0}%", self.config.ui_scale * 100.0),
                        "Scales typography, chrome, and spacing across 85%–150%",
                    ),
                    crate::SettingsCoreRow::Preset => (
                        "Startup Layout",
                        preset_name.to_string(),
                        "Default deck layout preset applied on launch (z1–z4)",
                    ),
                    crate::SettingsCoreRow::Monitor => (
                        "Output Monitor",
                        if self.config.show_output_monitor {
                            "Visible".into()
                        } else {
                            "Hidden".into()
                        },
                        "Show the Final Output oscilloscope & peak meter strip (go / Ctrl+o)",
                    ),
                    crate::SettingsCoreRow::TopBarCpu => (
                        "Top-Bar DSP CPU",
                        if self.config.show_top_bar_cpu {
                            "Visible".into()
                        } else {
                            "Hidden".into()
                        },
                        "Show the fixed-width DSP CPU load pill beside FINAL in the top chrome",
                    ),
                    crate::SettingsCoreRow::TopBarMeter => (
                        "Top-Bar Stereo Meter",
                        self.config.top_bar_meter.label().to_string(),
                        "Compact L/R bar beside FINAL (Auto hides when Output is shown)",
                    ),
                    crate::SettingsCoreRow::ArrangeLaneMeters => (
                        "Arrange Lane Meters",
                        if self.config.show_arrange_lane_meters {
                            "Visible".into()
                        } else {
                            "Hidden".into()
                        },
                        "Show compact vertical L/R peak meter pills in Arrange lane gutters",
                    ),
                    crate::SettingsCoreRow::KeyHints => (
                        "Contextual Key Hints",
                        if self.config.show_key_hints {
                            "Visible".into()
                        } else {
                            "Hidden".into()
                        },
                        "Show live mode & deck shortcut hints in the footer bar",
                    ),
                    crate::SettingsCoreRow::Follow => (
                        "Viewport Follow",
                        self.config.default_follow.label().to_string(),
                        "Auto-scroll Arrange & Pattern pages while playing (tf)",
                    ),
                    crate::SettingsCoreRow::AutoRecord => (
                        "Auto-Record Takes",
                        if self.config.auto_record_takes {
                            "On".into()
                        } else {
                            "Off".into()
                        },
                        "Auto-arm take recording on Space · tr toggles live",
                    ),
                    crate::SettingsCoreRow::DefaultBpm => (
                        "Default Tempo",
                        format!("{:.0} BPM", self.config.default_bpm),
                        "Starting BPM (20–300) for new blank projects · Enter exact",
                    ),
                    crate::SettingsCoreRow::DefaultRoot => (
                        "Default Key",
                        format!(
                            "{} (MIDI {})",
                            note_name(self.config.default_root_midi),
                            self.config.default_root_midi
                        ),
                        "Starting root note (C1–C6 / MIDI 24–84) for new projects · Enter exact",
                    ),
                    crate::SettingsCoreRow::DefaultScale => (
                        "Default Scale",
                        default_scale_label.clone(),
                        "Starting scale (13 named scales) for new blank projects",
                    ),
                    crate::SettingsCoreRow::LaunchQuantize => (
                        "Launch Quantize",
                        self.project().timing.launch.label(self.project()),
                        "now/beat/bar/bars/cycle · c picks Cycle node · tq/tQ",
                    ),
                    crate::SettingsCoreRow::EditTiming => (
                        "Live Edit Timing",
                        match self.project().timing.edits {
                            cadence_core::material::EditTiming::Now => "Now (next step)".into(),
                            cadence_core::material::EditTiming::Launch => {
                                "Follow Launch Quantize".into()
                            }
                        },
                        "When live edits land while playing (tE toggles live)",
                    ),
                    crate::SettingsCoreRow::LateTolerance => (
                        "Late Tolerance",
                        format!(
                            "{} step{}",
                            self.project().timing.late_tolerance_steps,
                            if self.project().timing.late_tolerance_steps == 1 {
                                ""
                            } else {
                                "s"
                            }
                        ),
                        "Steps after a boundary still caught as on-time (0–4 · Enter exact)",
                    ),
                };
                SettingsRowView {
                    group: row.group(),
                    label: label.into(),
                    value,
                    detail: detail.into(),
                    selected: false,
                    adjustable: true,
                }
            })
            .collect();

        rows.push(SettingsRowView {
            group: "ASSET DIRECTORIES",
            label: "Sample Directories (sample_dirs)".into(),
            value: if self.config.sample_dirs.is_empty() {
                "Defaults only · [a] Add".into()
            } else {
                format!("{} custom · [a] Add", self.config.sample_dirs.len())
            },
            detail: "a / Enter add folder path · F Finder folder · auto-rescans Sample Browser"
                .into(),
            selected: false,
            adjustable: false,
        });
        for dir in &self.config.sample_dirs {
            rows.push(SettingsRowView {
                group: "ASSET DIRECTORIES",
                label: "↪ Sample Dir".into(),
                value: dir.clone(),
                detail: "x remove · a add another · Ctrl+s saves config.json".into(),
                selected: false,
                adjustable: false,
            });
        }
        rows.push(SettingsRowView {
            group: "ASSET DIRECTORIES",
            label: "Preset Directories (preset_dirs)".into(),
            value: if self.config.preset_dirs.is_empty() {
                "Defaults only · [a] Add".into()
            } else {
                format!("{} custom · [a] Add", self.config.preset_dirs.len())
            },
            detail: "a / Enter add folder path · F Finder folder · auto-reloads Preset Catalog"
                .into(),
            selected: false,
            adjustable: false,
        });
        for dir in &self.config.preset_dirs {
            rows.push(SettingsRowView {
                group: "ASSET DIRECTORIES",
                label: "↪ Preset Dir".into(),
                value: dir.clone(),
                detail: "x remove · a add another · Ctrl+s saves config.json".into(),
                selected: false,
                adjustable: false,
            });
        }

        let cursor = self.settings_ui.cursor.min(rows.len().saturating_sub(1));
        if let Some(row) = rows.get_mut(cursor) {
            row.selected = true;
        }
        let editing_prompt = self.settings_ui.editing.as_ref().map(|(kind, buf)| {
            let label = match kind {
                crate::SettingsDirKind::SampleDirs => "ADD SAMPLE DIR",
                crate::SettingsDirKind::PresetDirs => "ADD PRESET DIR",
            };
            (label.to_string(), buf.clone())
        });
        SettingsView {
            rows,
            cursor,
            dirty: self.settings_ui.config_dirty,
            config_path: self.io.config_path().display().to_string(),
            editing_prompt,
        }
    }

    pub(crate) fn build_file_hub_view(&self) -> Option<FileHubView> {
        let hub = self.overlays.file_hub()?;
        let tabs = crate::FileHubTab::ALL
            .iter()
            .map(|&t| (t.label(), t == hub.tab))
            .collect();

        let (rows, preview) = match hub.tab {
            crate::FileHubTab::Quick | crate::FileHubTab::Browse | crate::FileHubTab::Import => {
                let cursor = if hub.entries.is_empty() {
                    0
                } else {
                    hub.cursor.min(hub.entries.len() - 1)
                };
                let rows = hub
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(i, e)| FileHubRowView {
                        section: e.section,
                        badge: e.kind.badge(),
                        label: e.label.clone(),
                        value: String::new(),
                        detail: e.detail.clone(),
                        selected: i == cursor,
                        is_action: e.kind == crate::FileEntryKind::NewProject,
                        is_dir: matches!(
                            e.kind,
                            crate::FileEntryKind::Dir | crate::FileEntryKind::ParentDir
                        ),
                    })
                    .collect();
                let preview = hub
                    .entries
                    .get(cursor)
                    .and_then(|e| hub.preview_cache.get(&e.path).cloned())
                    .unwrap_or_else(|| match hub.tab {
                        crate::FileHubTab::Import => {
                            let formats: Vec<&str> = cadence_formats::supported_import_formats()
                                .iter()
                                .map(|spec| spec.label)
                                .collect();
                            if formats.is_empty() {
                                "Select an Instrument preset, Groove bank, or MIDI profile · press F for native Finder"
                                    .into()
                            } else {
                                format!(
                                    "Select a {} song, Instrument preset, Groove bank, or MIDI profile · press F for native Finder",
                                    formats.join("/")
                                )
                            }
                        }
                        crate::FileHubTab::Browse => {
                            "Browse folders & projects · Backspace parent · ~ home · . project · F Finder"
                                .into()
                        }
                        _ => {
                            "Start a new project or open a recent song, demo, or take · 2 Browse · F Finder"
                                .into()
                        }
                    });
                (rows, preview)
            }
            crate::FileHubTab::Save => {
                let save_label = if self.doc.is_untitled() {
                    format!("Save ({})", hub.save_as_path)
                } else {
                    format!(
                        "Quick Save ({}{})",
                        self.doc.save_path().display(),
                        if self.dirty() {
                            " · modified"
                        } else {
                            " · clean"
                        }
                    )
                };
                let rows = vec![
                    FileHubRowView {
                        section: "PROJECT FILE",
                        badge: "SAVE",
                        label: "Save Current Project".into(),
                        value: save_label,
                        detail: "Atomic write of nodes, lanes, sections, placements & mixer".into(),
                        selected: hub.cursor == 0,
                        is_action: true,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "PROJECT FILE",
                        badge: "PATH",
                        label: "Save Project As".into(),
                        value: hub.save_as_path.clone(),
                        detail: "e edit path · F Finder Save As · Enter write JSON".into(),
                        selected: hub.cursor == 1,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "PORTABLE PACKAGE",
                        badge: "BUNDLE",
                        label: "Export Portable Bundle".into(),
                        value: hub.bundle_dir.clone(),
                        detail: "Copies all Rack Sampler audio into ./samples/ + project.json (F pick folder)".into(),
                        selected: hub.cursor == 2,
                        is_action: true,
                        is_dir: true,
                    },
                    FileHubRowView {
                        section: "REUSABLE ASSETS",
                        badge: "PRESET",
                        label: "Save Active Instrument Preset".into(),
                        value: hub.preset_path.clone(),
                        detail: "Export selected Rack instrument as .preset.json"
                            .into(),
                        selected: hub.cursor == 3,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "REUSABLE ASSETS",
                        badge: "MIDI",
                        label: "Save Active MIDI Profile".into(),
                        value: hub.midi_profile_path.clone(),
                        detail: "Export active device profile + user MIDI Learn mappings".into(),
                        selected: hub.cursor == 4,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "LIVE TAKE",
                        badge: "TAKE",
                        label: "Save Active Live Take".into(),
                        value: hub.take_path.clone(),
                        detail: "Export active or most recent take (.take.jsonl) · e edit · F Finder"
                            .into(),
                        selected: hub.cursor == 5,
                        is_action: false,
                        is_dir: false,
                    },
                ];
                let preview = match hub.cursor {
                    2 => "Portable Bundle gathers every referenced audio sample into <dir>/samples/ with relative links for easy sharing.".into(),
                    3 => "Saves the active Rack instrument to a standalone reusable JSON preset.".into(),
                    4 => "Saves your active controller profile and custom MIDI Learn mappings as a portable JSON file.".into(),
                    5 => match self.current_take() {
                        Some(t) => format!("Saves live take ({} bars · {} changes) as portable .take.jsonl", t.bars(), t.events.len()),
                        None => "No live take recorded yet · press tr to arm take recording, or load a .take.jsonl in Open/Import.".into(),
                    },
                    _ => format!("Active project: \"{}\" · {} bars @ {:.1} BPM · {} instruments", self.doc.project().title, self.doc.project().bars, self.doc.project().bpm, self.doc.project().instruments.len()),
                };
                (rows, preview)
            }
            crate::FileHubTab::Export => {
                let bar_map = self.doc.project().bar_map();
                let scope_text = match hub.export_scope {
                    crate::ExportScopeKind::FullSong => {
                        format!("Full Song ({} bars)", self.doc.project().bars)
                    }
                    crate::ExportScopeKind::LoopRegion => match self.playing_loop() {
                        Some((s, e)) => {
                            let b0 = bar_map.bar_at_step(u64::from(s)).bar + 1;
                            let b1 = bar_map.bars_covering(u64::from(e)).max(b0);
                            format!("Loop Region (B{b0:02}–{b1:02})")
                        }
                        None => {
                            format!("Loop Region (none → full {} bars)", self.doc.project().bars)
                        }
                    },
                    crate::ExportScopeKind::CustomBars => {
                        format!("Custom ({} bars · +/- adjusts)", hub.export_custom_bars)
                    }
                    crate::ExportScopeKind::ActiveTake => match self.current_take() {
                        Some(t) => format!("Active Take ({} bars)", t.bars()),
                        None => "Active Take (no take recorded yet)".into(),
                    },
                };
                let audio_ch_count = self
                    .doc
                    .project()
                    .mixer
                    .channels
                    .iter()
                    .filter(|c| c.kind == cadence_core::mixer::ChannelKind::Audio)
                    .count();
                let dest_detail = match hub.export_mode {
                    crate::ExportMode::MasterWav => {
                        "16-bit PCM stereo WAV · e edit path · F Finder Save".into()
                    }
                    crate::ExportMode::MasterAndStems => format!(
                        "Writes 00-Master.wav + {audio_ch_count} isolated Audio stems · F pick folder"
                    ),
                };
                let rows = vec![
                    FileHubRowView {
                        section: "RENDER FORMAT",
                        badge: "MODE",
                        label: "Export Mode".into(),
                        value: hub.export_mode.label().into(),
                        detail: "e edit (h/l) or Enter toggles Master Stereo WAV vs Master + Per-Channel Stems".into(),
                        selected: hub.cursor == 0,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "RENDER FORMAT",
                        badge: "SCOPE",
                        label: "Time Range".into(),
                        value: scope_text,
                        detail: "e edit (h/l) or Enter cycles Full Song / Loop Region / Custom Bars / Active Take · +/- custom bars".into(),
                        selected: hub.cursor == 1,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "RENDER FORMAT",
                        badge: "RATE",
                        label: "Sample Rate".into(),
                        value: format!("{} Hz", hub.export_sample_rate),
                        detail: "e edit (h/l) or Enter cycles 44,100 Hz / 48,000 Hz / 96,000 Hz".into(),
                        selected: hub.cursor == 2,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "DESTINATION",
                        badge: if hub.export_mode == crate::ExportMode::MasterWav {
                            "WAV"
                        } else {
                            "DIR"
                        },
                        label: "Output Path".into(),
                        value: hub.export_dest.clone(),
                        detail: dest_detail,
                        selected: hub.cursor == 3,
                        is_action: false,
                        is_dir: hub.export_mode == crate::ExportMode::MasterAndStems,
                    },
                    FileHubRowView {
                        section: "EXECUTE",
                        badge: "RUN",
                        label: match hub.export_mode {
                            crate::ExportMode::MasterWav => "▶ Render Stereo WAV Now".into(),
                            crate::ExportMode::MasterAndStems => {
                                format!("▶ Render Master + {audio_ch_count} Stems Now")
                            }
                        },
                        value: "Enter".into(),
                        detail: "Offline deterministic render through the production mixer & FX graph".into(),
                        selected: hub.cursor == 4,
                        is_action: true,
                        is_dir: false,
                    },
                ];
                let preview = if self.ready() {
                    format!(
                        "Ready to render \"{}\" @ {:.1} BPM · 32-bit float mix, 16-bit PCM WAV output",
                        self.doc.project().title,
                        self.doc.project().bpm
                    )
                } else {
                    "Missing sample assets · inspect Sample Assets from Action Palette (:) before exporting".into()
                };
                (rows, preview)
            }
        };

        Some(FileHubView {
            tabs,
            active_tab: hub.tab,
            current_dir: hub.dir.display().to_string(),
            query: hub.query.clone(),
            searching: hub.searching,
            editing_field: hub.editing_field.clone(),
            rows,
            cursor: hub.cursor,
            preview,
            export_summary: self.last_export_summary.clone(),
        })
    }

    pub(crate) fn inspect_overlay_lines(&self) -> Vec<String> {
        let value = if self.show_assets() {
            self.inspect_assets()
        } else {
            self.inspect(None)
        };
        let text = serde_json::to_string_pretty(&value).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    pub(crate) fn build_radial_halo_view(
        &self,
        snapshot: &AudioSnapshot,
    ) -> Option<RadialHaloView> {
        let (state, inline_val) = self.overlays.radial_with_inline_value_input()?;
        let ring = state.active_ring()?;
        let query_time = self.live_query_time(snapshot);
        let mut cache = crate::view::live_params::LiveParamCache::default();
        let selected = ring.clamped_cursor();

        let petals = ring
            .petals
            .iter()
            .enumerate()
            .map(|(idx, petal)| {
                let (label, kind) = match &petal.kind {
                    RadialPetalKind::Action {
                        badge, destructive, ..
                    } => (
                        petal.label.clone(),
                        RadialPetalKindView::Action {
                            badge: badge.clone(),
                            destructive: *destructive,
                        },
                    ),
                    RadialPetalKind::SubRing { petals: sub, .. } => (
                        petal.label.clone(),
                        RadialPetalKindView::SubRing { count: sub.len() },
                    ),
                    RadialPetalKind::Sculpt {
                        address,
                        label_override,
                        disabled,
                    } => {
                        let default_norm = self
                            .default_param_native(*address)
                            .and_then(|v| self.normalized_for_native(*address, v));
                        let (base_norm, effective_norm, value_label, is_dynamic) = if *disabled {
                            (0.0, 0.0, "Empty".into(), false)
                        } else if let ParamAddress::Channel {
                            channel,
                            param: cadence_core::mixer::ChannelParam::Gain,
                        } = *address
                        {
                            let base_gain = self.read_param_native(*address).unwrap_or(1.0);
                            let base_n = cadence_core::mixer::ChannelParam::Gain
                                .normalize(base_gain)
                                .clamp(0.0, 1.0);
                            let (eff_gain, _scale, dynamic) = self
                                .evaluate_effective_channel_gain_at(channel, base_gain, query_time);
                            (
                                base_n,
                                cadence_core::mixer::ChannelParam::Gain
                                    .normalize(eff_gain)
                                    .clamp(0.0, 1.0),
                                cadence_core::dsp::format_gain_db(eff_gain),
                                dynamic,
                            )
                        } else {
                            let live_norm =
                                self.evaluate_live_param_cached(*address, query_time, &mut cache);
                            let raw_native = self.read_param_native(*address);
                            let base_n = self
                                .read_param_normalized(*address)
                                .or(default_norm)
                                .unwrap_or(0.0)
                                .clamp(0.0, 1.0);
                            let eff_n = live_norm.unwrap_or(base_n).clamp(0.0, 1.0);
                            let is_inherited_unset = live_norm.is_none()
                                && raw_native.is_none()
                                && matches!(
                                    address,
                                    ParamAddress::Section { .. }
                                        | ParamAddress::Lane {
                                            slot: VoiceSlotParam::Feel,
                                            ..
                                        }
                                );
                            let value_label = if let Some(ln) = live_norm {
                                self.format_param_normalized_value(*address, ln)
                            } else if is_inherited_unset {
                                "Inherited".into()
                            } else if let Some(native) = raw_native {
                                self.format_param(*address, native)
                            } else {
                                self.format_param_normalized_value(*address, eff_n)
                            };
                            (base_n, eff_n, value_label, live_norm.is_some())
                        };
                        let pills = self.param_driver_pills_cached(*address, &mut cache);
                        let automated = is_dynamic || !pills.is_empty();
                        let driver_badge = pills.into_iter().next();
                        let display_label = label_override
                            .clone()
                            .unwrap_or_else(|| petal.label.clone());
                        (
                            display_label,
                            RadialPetalKindView::Sculpt {
                                base_norm,
                                effective_norm,
                                default_norm,
                                bipolar: address.is_bipolar(),
                                discrete: address.is_discrete(),
                                disabled: *disabled,
                                value_label,
                                driver_badge,
                                automated,
                            },
                        )
                    }
                };
                RadialPetalView {
                    tag: petal.tag,
                    label,
                    kind,
                    is_selected: idx == selected,
                }
            })
            .collect();

        let (anchor, compact) = match state.origin {
            RadialOrigin::Keyboard => (RadialAnchor::FocusedDeck, state.leader().is_some()),
            RadialOrigin::Pointer { x, y } => (RadialAnchor::Screen([x, y]), true),
        };

        let (value_input_text, value_input_hint) = if inline_val.is_some() {
            if let Some(viv) = self.value_input_view() {
                let hint = viv.error.or(viv.live_preview).unwrap_or(viv.units_hint);
                (Some(viv.input), Some(hint))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        Some(RadialHaloView {
            title: state.crown_title(),
            subtitle: ring.subtitle.clone(),
            breadcrumb: state.breadcrumb(),
            anchor,
            compact,
            selected,
            petals,
            can_go_back: state.can_go_back(),
            value_input_text,
            value_input_hint,
        })
    }

    pub(super) fn build_overlay_view(&self, snapshot: &AudioSnapshot) -> Option<OverlayView> {
        match self.overlays.top()? {
            ActiveOverlay::Confirm(_) => {
                let (title, fallback) = self.confirm_prompt()?;
                let message = self
                    .confirm_detail()
                    .unwrap_or_else(|| fallback.to_string());
                Some(OverlayView::Confirm { title, message })
            }
            ActiveOverlay::Radial(_) => self
                .build_radial_halo_view(snapshot)
                .map(OverlayView::Radial),
            ActiveOverlay::ValueInput(_) => {
                if self.overlays.radial_with_inline_value_input().is_some() {
                    self.build_radial_halo_view(snapshot)
                        .map(OverlayView::Radial)
                } else {
                    self.value_input_view().map(OverlayView::ValueInput)
                }
            }
            ActiveOverlay::FileHub(_) => self.build_file_hub_view().map(OverlayView::FileHub),
            ActiveOverlay::PresetBrowser(_) => {
                self.preset_browser_view().map(OverlayView::PresetBrowser)
            }
            ActiveOverlay::GrooveBrowser(_) => {
                self.groove_browser_view().map(OverlayView::GrooveBrowser)
            }
            ActiveOverlay::SongProperties(_) => {
                self.song_properties_view().map(OverlayView::SongProperties)
            }
            ActiveOverlay::Palette(_) => self.palette_view().map(OverlayView::Palette),
            ActiveOverlay::Browser(_) => self.browser_view().map(OverlayView::Browser),
            ActiveOverlay::Create { .. }
            | ActiveOverlay::Workflow { .. }
            | ActiveOverlay::Authoring { .. } => self.authoring_view().map(OverlayView::Authoring),
            ActiveOverlay::Picker(_) => self.picker_view().map(OverlayView::Picker),
            ActiveOverlay::ArrangementInspect => self
                .arrangement_inspection()
                .map(OverlayView::EventInspection),
            ActiveOverlay::Settings => Some(OverlayView::Settings(self.build_settings_view())),
            ActiveOverlay::Help => Some(OverlayView::Help(self.build_help_view())),
            ActiveOverlay::Inspect | ActiveOverlay::Assets => {
                let lines = self.inspect_overlay_lines();
                let max_scroll = lines.len().saturating_sub(1);
                Some(OverlayView::Inspect {
                    title: if self.show_assets() {
                        "ASSETS · paths / readiness"
                    } else {
                        "INSPECT · definitions / references / scope"
                    },
                    lines,
                    scroll: self.help_ui.overlay_scroll.min(max_scroll),
                })
            }
            ActiveOverlay::Tutorial => {
                let idx = self
                    .help_ui
                    .tutorial_step
                    .min(TUTORIAL.len().saturating_sub(1));
                let (title, body, command) = TUTORIAL[idx];
                Some(OverlayView::Tutorial {
                    step: idx + 1,
                    total: TUTORIAL.len(),
                    title,
                    body,
                    command,
                })
            }
            ActiveOverlay::Search { .. } => None,
        }
    }
}
