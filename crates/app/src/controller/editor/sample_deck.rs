//! Sample waveform editing and playback.
//! non-destructive crop/loop editing, zero-crossing snapping, transient & equal-grid slicing,
//! active-slice auditioning, one-step Slice-to-Rack-Kit conversion, and lossless RIFF WAV metadata
//! write-back.
use super::*;
use crate::controller::dispatch::{RegionChange, SliceGesture};
use crate::layout::{DeckKind, Target};
use cadence_core::dsp::{default_zero_snap_radius, snap_to_zero_crossing};
use cadence_core::rack::ModuleSampleKey;
use cadence_core::rack::{module_sample_key, ModuleParam, SampleLoopMode, SamplerModule};

/// The same sampler operation can originate from a focused lens or a named module.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SampleCommand {
    Audition,
    DetectHits,
    Grid,
    RenameSlice(usize),
    ClearSlices,
    Process(SampleEditOp),
    BuildKit,
    WriteMetadata,
}

pub(crate) const MIN_REGION_FRAMES: usize = 16;

#[derive(Clone, Copy)]
pub(crate) enum SampleRegion {
    Crop,
    Loop,
}

/// Pointer edits use exclusive ends. A loop is constrained by its crop, which
/// can be shorter than the normal handle spacing on imported or trimmed audio.
struct Handles {
    start: Option<usize>,
    end: Option<usize>,
}

impl SampleRegion {
    fn handles(
        self,
        module: &SamplerModule,
        frames: usize,
        start: Option<usize>,
        end: Option<usize>,
        snap: impl Fn(usize, usize, usize) -> usize,
    ) -> Handles {
        if frames == 0 {
            return Handles { start, end };
        }
        let (crop_start, crop_end) = module.crop_bounds(frames);
        let (lo, hi, current_start, current_end) = match self {
            Self::Crop => (0, frames, crop_start, crop_end),
            Self::Loop => (
                crop_start,
                crop_end,
                module.loop_start,
                if module.loop_end == 0 {
                    crop_end
                } else {
                    module.loop_end
                },
            ),
        };
        let spacing = if frames > MIN_REGION_FRAMES {
            MIN_REGION_FRAMES.min(hi - lo)
        } else {
            1
        };
        let current_start = current_start.clamp(lo, hi - spacing);
        let current_end = current_end.clamp(current_start + spacing, hi);
        let start = start.map(|s| snap(s, lo, current_end - spacing));
        let end = end.map(|e| {
            let min_end = start.unwrap_or(current_start) + spacing;
            // There is no sample at the exclusive end of the file to snap to.
            if e >= frames && hi == frames {
                frames
            } else {
                snap(e, min_end, hi)
            }
        });
        match self {
            Self::Crop => Handles {
                start,
                end: end.map(|e| if e == frames { 0 } else { e }),
            },
            Self::Loop => Handles {
                start,
                end: end.or_else(|| start.map(|_| current_end)),
            },
        }
    }
}

/// Format a frame offset as concise seconds or milliseconds.
pub(crate) fn format_sample_time(frame: usize, sample_rate: u32) -> String {
    if sample_rate == 0 {
        return format!("{frame}f");
    }
    let secs = frame as f64 / f64::from(sample_rate);
    if secs < 1.0 {
        format!("{:.1}ms", secs * 1000.0)
    } else {
        format!("{secs:.3}s")
    }
}

/// The first visible marker also owns the lead-in before its start.
pub(crate) fn active_slice_at_cursor<'a>(
    markers: impl Iterator<Item = cadence_core::dsp::SliceMarker<'a>>,
    cursor: usize,
) -> Option<(usize, cadence_core::dsp::SliceMarker<'a>)> {
    let mut numbered = markers.enumerate();
    let first = numbered.next()?;
    Some(
        numbered
            .take_while(|(_, marker)| marker.start_frame <= cursor)
            .last()
            .unwrap_or(first),
    )
}

/// Shared SPOT computing the exact frame length applied by `SampleEditOp::FadeIn` /
/// `SampleEditOp::FadeOut` (used identically by both the Offline Edit picker preview and
/// `apply_process_sample` execution).
pub(crate) fn compute_fade_frames_for_cursor(
    crop_start: usize,
    crop_end: usize,
    cursor_frame: usize,
    sample_rate: u32,
    duration_ms: Option<f32>,
    fade_in: bool,
) -> usize {
    let span = crop_end.saturating_sub(crop_start);
    if span == 0 {
        return 0;
    }
    let sr = f64::from(sample_rate.max(8_000));
    if let Some(ms) = duration_ms {
        let raw = ((f64::from(ms.max(0.0)) / 1000.0) * sr).round() as usize;
        return raw.clamp(1, span);
    }
    if cursor_frame > crop_start.saturating_add(MIN_REGION_FRAMES)
        && cursor_frame.saturating_add(MIN_REGION_FRAMES) < crop_end
    {
        return if fade_in {
            cursor_frame.saturating_sub(crop_start).clamp(1, span)
        } else {
            crop_end.saturating_sub(cursor_frame).clamp(1, span)
        };
    }
    let default_100ms = (sr * 0.1).round() as usize;
    let quarter = (span / 4).max(1);
    let min_fade = 32usize.min(span);
    default_100ms.min(quarter).max(min_fade).clamp(1, span)
}

/// Whether a path refers to a `.wav` file (case-insensitive).
pub(crate) fn is_wav_locator(path: Option<&str>) -> bool {
    path.and_then(|p| Path::new(p).extension())
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
}

impl crate::workspace::Workspace {
    /// Currently focused (or visible) `DeckKind::Sample` target, if valid.
    pub(crate) fn sample_target_at(
        &self,
        project: &Project,
        tile: Option<crate::layout::TileId>,
    ) -> Option<(Id, u16, u16)> {
        let Target::Sample { rack, zone, module } = self.lens_at(DeckKind::Sample, tile)?.target
        else {
            return None;
        };
        crate::param_ops::sampler_module(project, module_sample_key(rack, zone, module))?;
        Some((rack, zone, module))
    }

    pub(crate) fn resolve_sample_deck_target(&self, project: &Project) -> Option<(Id, u16, u16)> {
        self.sample_target_at(project, None)
            .or_else(|| {
                self.active_voice_rack(project)
                    .and_then(|rack| self.sampler_target_for_rack(project, rack))
            })
            .or_else(|| {
                project
                    .voice_racks()
                    .find_map(|rack| self.sampler_target_for_rack(project, rack.id))
            })
    }

    pub(crate) fn maybe_snap_frame(
        &self,
        sample: &SampleData,
        frame: usize,
        min_frame: usize,
        max_frame: usize,
    ) -> usize {
        let clamped = frame.clamp(min_frame, max_frame);
        if !self.sample().snap_zero() || sample.frames == 0 {
            return clamped;
        }
        let radius = default_zero_snap_radius(sample.sample_rate);
        snap_to_zero_crossing(
            &sample.left,
            sample.right.as_deref(),
            clamped,
            min_frame,
            max_frame,
            radius,
        )
    }

    pub(super) fn seek_media(
        &mut self,
        document: &Document,
        assets: &AssetCatalogs,
        key: ModuleSampleKey,
        frame: usize,
    ) -> Option<String> {
        let smp = crate::param_ops::sampler_module(document.project(), key)?;
        let Some(sample) = assets.resolved().sample(key) else {
            return Some(SAMPLE_REQUIRED.into());
        };
        self.seek_sample(frame, sample.frames);
        let frames = sample.frames;
        let cursor = self.sample().cursor_frame().min(frames.saturating_sub(1));
        let markers = smp.visible_markers(frames);
        let time_str = format_sample_time(cursor, sample.sample_rate);
        let slice_hint = active_slice_at_cursor(markers.clone(), cursor)
            .map(|(idx, marker)| {
                let label = marker.label.map(|s| format!(" '{s}'")).unwrap_or_default();
                format!(" · Slice {}/{}{}", idx + 1, markers.count(), label)
            })
            .unwrap_or_default();
        let snap = if self.sample().snap_zero() {
            "ZC"
        } else {
            "FREE"
        };
        Some(format!(
            "Sample · {time_str} (f{cursor}){slice_hint} · {snap}"
        ))
    }

    pub(crate) fn active_sample_marker(
        &self,
        parameters: Parameters<'_>,
        key: ModuleSampleKey,
    ) -> Option<usize> {
        let smp = crate::param_ops::sampler_module(parameters.project(), key)?;
        let frames = parameters.module_sample_frames(key.rack_id, key.zone_id, key.module_id);
        if frames == 0 {
            return None;
        }
        let (_, marker) =
            active_slice_at_cursor(smp.visible_markers(frames), self.sample().cursor_frame())?;
        Some(marker.index)
    }
}

const SAMPLE_REQUIRED: &str = "Load a sample in the Sample Browser first";

pub(in crate::controller) enum SampleEdit {
    Region {
        target: ModuleSampleKey,
        change: RegionChange,
    },
    Marker {
        target: ModuleSampleKey,
        index: usize,
        frame: usize,
        gesture: SliceGesture,
    },
    Slices(ModuleSampleKey, SliceEdit),
}

pub(in crate::controller) enum SliceEdit {
    Split,
    Remove,
    Detect,
    Grid,
    Clear,
}

/// Sample deck interactions can only audition slices, browse/assign media,
/// edit sample regions/slices/processing, update sample toolbar settings, or write RIFF metadata.
pub(in crate::controller) enum SampleOutcome {
    Done,
    Message(String),
    Audition(AuditionRequest),
    Browse(browser::BrowserTarget),
    SampleEdit(SampleEdit),
    SampleSetting(workspace::SampleSetting),
    Author(Box<SongOp>),
    WriteMetadata(ModuleSampleKey),
    Prompt(Box<value_editor::ValueInput>, String),
    OpenRadial {
        target: RadialTarget,
        origin: RadialOrigin,
    },
    Command(ModuleSampleKey, SampleCommand),
}

pub(in crate::controller) fn assign_sample(key: ModuleSampleKey) -> browser::BrowserTarget {
    browser::BrowserTarget::AssignModule {
        rack: key.rack_id,
        zone_id: key.zone_id,
        module_id: Some(key.module_id),
    }
}

/// A sample gesture reads one validated module and its decoded buffer.
pub(in crate::controller) struct SampleLens<'a> {
    workspace: &'a workspace::Workspace,
    key: ModuleSampleKey,
    sampler: &'a SamplerModule,
    sample: Option<&'a SampleData>,
}
impl<'a> SampleLens<'a> {
    pub(in crate::controller) fn new(
        document: &'a Document,
        workspace: &'a workspace::Workspace,
        assets: &'a AssetCatalogs,
        key: ModuleSampleKey,
    ) -> Result<Self> {
        let sampler = crate::param_ops::sampler_module(document.project(), key)
            .context("Sampler module missing")?;
        Ok(Self {
            workspace,
            key,
            sampler,
            sample: assets.resolved().sample(key).map(AsRef::as_ref),
        })
    }

    pub(super) fn adjust_sample_region(
        &self,
        region: SampleRegion,
        start: Option<usize>,
        end: Option<usize>,
        drag: PointerDragSession,
    ) -> SampleEdit {
        let sampler = self.sampler;
        let sample = self.sample;
        let handles = region.handles(
            sampler,
            sample.as_ref().map_or(0, |s| s.frames),
            start,
            end,
            |frame, lo, hi| {
                let frame = frame.clamp(lo, hi);
                if !drag.is_active() && lo < hi {
                    if let Some(buffer) = sample {
                        return self.workspace.maybe_snap_frame(buffer, frame, lo, hi);
                    }
                }
                frame
            },
        );
        let change = match region {
            SampleRegion::Crop => RegionChange {
                sample_start: handles.start,
                sample_end: handles.end,
                ..Default::default()
            },
            SampleRegion::Loop => RegionChange {
                loop_mode: (sampler.loop_mode == SampleLoopMode::Off)
                    .then_some(SampleLoopMode::Forward),
                loop_start: handles.start,
                loop_end: handles.end,
                ..Default::default()
            },
        };
        SampleEdit::Region {
            target: self.key,
            change,
        }
    }

    pub(super) fn nudge(&self, dir: i8, coarse: bool, repeat: bool) -> Result<SampleOutcome> {
        let ui = self.workspace.sample();
        let target = self.key;
        Ok(match ui.toolbar_field() {
            SampleToolbarField::SnapZero if repeat => SampleOutcome::Done,
            SampleToolbarField::LoopXfade => SampleOutcome::Author(Box::new(
                HandGesture::Nudge {
                    address: ParamRef::Module {
                        rack: target.rack_id,
                        zone: target.zone_id,
                        module: target.module_id,
                        param: ModuleParam::LoopXfade,
                    },
                    direction: dir,
                    coarse,
                    repeat,
                }
                .into(),
            )),
            SampleToolbarField::Cursor => {
                let sample = self.sample.context(SAMPLE_REQUIRED)?;
                let frames = sample.frames;
                let (_, marker) =
                    active_slice_at_cursor(self.sampler.visible_markers(frames), ui.cursor_frame())
                        .context("Add a slice marker to the crop before moving it")?;
                let (start, end) = ui.window(frames);
                let visible = end.saturating_sub(start).max(1);
                const FINE_STEPS: usize = 200;
                const COARSE_STEPS: usize = 25;
                let distance = if coarse {
                    (visible / COARSE_STEPS).max(MIN_REGION_FRAMES)
                } else {
                    (visible / FINE_STEPS).max(1)
                };
                let current = self.sampler.slices[marker.index].frame;
                let frame = if dir < 0 {
                    current.saturating_sub(distance)
                } else {
                    current.saturating_add(distance)
                };
                SampleOutcome::SampleEdit(SampleEdit::Marker {
                    target,
                    index: marker.index,
                    frame,
                    gesture: SliceGesture::Nudge { repeat },
                })
            }
            _ => ui
                .nudged_setting(dir, coarse)
                .map_or(SampleOutcome::Done, SampleOutcome::SampleSetting),
        })
    }

    pub(super) fn reset(&self) -> SampleOutcome {
        let ui = self.workspace.sample();
        let ModuleSampleKey {
            rack_id: rack,
            zone_id: zone,
            module_id: module,
        } = self.key;
        match ui.toolbar_field() {
            SampleToolbarField::LoopXfade => SampleOutcome::Author(Box::new(
                HandGesture::Reset(ParamRef::Module {
                    rack,
                    zone,
                    module,
                    param: ModuleParam::LoopXfade,
                })
                .into(),
            )),
            SampleToolbarField::Cursor => SampleOutcome::Author(Box::new(
                SampleSongOp::SetSamplerRegion {
                    rack,
                    zone,
                    module,
                    sample_start: Some(0),
                    sample_end: Some(0),
                    loop_mode: Some(SampleLoopMode::Off),
                    loop_start: Some(0),
                    loop_end: Some(0),
                    loop_xfade_ms: None,
                }
                .into(),
            )),
            _ => ui
                .default_setting()
                .map_or(SampleOutcome::Done, SampleOutcome::SampleSetting),
        }
    }

    pub(super) fn cycle_loop(&self) -> SampleSongOp {
        let ModuleSampleKey {
            rack_id: rack,
            zone_id: zone,
            module_id: module,
        } = self.key;
        SampleSongOp::SetSamplerRegion {
            rack,
            zone,
            module,
            sample_start: None,
            sample_end: None,
            loop_mode: Some(self.sampler.loop_mode.cycle(1)),
            loop_start: None,
            loop_end: None,
            loop_xfade_ms: None,
        }
    }
}

impl SampleCommand {
    pub(in crate::controller) fn needs_lens(self) -> bool {
        matches!(
            self,
            Self::DetectHits | Self::Grid | Self::Process(_) | Self::RenameSlice(_)
        )
    }
    pub(in crate::controller) fn resolve(
        self,
        editor: &mut Editor,
        playback: &Playback,
        assets: &AssetCatalogs,
        key: ModuleSampleKey,
    ) -> Result<SampleOutcome> {
        let ModuleSampleKey {
            rack_id: rack,
            zone_id: zone,
            module_id: module,
        } = key;
        Ok(match self {
            Self::Audition => SampleOutcome::Audition(AuditionRequest::Slice(key)),
            Self::DetectHits => {
                SampleOutcome::SampleEdit(SampleEdit::Slices(key, SliceEdit::Detect))
            }
            Self::Grid => SampleOutcome::SampleEdit(SampleEdit::Slices(key, SliceEdit::Grid)),
            Self::ClearSlices => {
                SampleOutcome::SampleEdit(SampleEdit::Slices(key, SliceEdit::Clear))
            }
            Self::RenameSlice(index) => {
                let prompt = value_editor::Fields::new(playback, editor.workspace(), assets)
                    .begin_rename_sample_slice(rack, zone, module, index)?;
                SampleOutcome::Prompt(prompt.input, prompt.status)
            }
            Self::Process(edit) => SampleOutcome::Author(Box::new(
                SampleSongOp::ProcessSample {
                    rack,
                    zone,
                    module,
                    edit,
                }
                .into(),
            )),
            Self::WriteMetadata => SampleOutcome::WriteMetadata(key),
            Self::BuildKit => SampleOutcome::Message(editor.open_slice_to_kit_picker(
                playback.document(),
                assets,
                rack,
                zone,
                module,
            )?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::rack::{ModuleKindTag, RackPatch};

    #[test]
    fn loop_handles_fit_inside_a_crop_shorter_than_the_handle_spacing() {
        let sampler = SamplerModule {
            sample_start: 100,
            sample_end: 104,
            ..SamplerModule::default()
        };
        let bounds = SampleRegion::Loop.handles(&sampler, 1024, Some(102), Some(103), usize::clamp);
        assert_eq!((bounds.start, bounds.end), (Some(100), Some(104)));
    }

    fn sampler_session() -> (App, (Id, u16, u16)) {
        let mut project = Project::demo();
        let rack = project.voice_racks().next().unwrap().id;
        let voice = RackPatch::default_sampler();
        let zone = voice.first_zone().id();
        let module = voice
            .first_zone()
            .modules()
            .iter()
            .find(|m| m.kind.tag() == ModuleKindTag::Sampler)
            .unwrap()
            .id;
        project
            .apply(Edit::UpdateRackVoice { id: rack, voice })
            .unwrap();
        let mut app = App::new_in_memory(project, "sampler.json".into()).unwrap();
        crate::pointer::open_waveform(&mut app, crate::module_sample_key(rack, zone, module));
        (app, (rack, zone, module))
    }

    #[test]
    fn sampler_crossfade_uses_the_same_domain_for_region_edits_and_nudges() {
        let (mut app, (rack, zone, module)) = sampler_session();
        let set = |app: &mut App, ms| {
            app.author(crate::SampleSongOp::SetSamplerRegion {
                rack,
                zone,
                module,
                sample_start: None,
                sample_end: None,
                loop_mode: None,
                loop_start: None,
                loop_end: None,
                loop_xfade_ms: Some(ms),
            })
        };
        let (_, max) = ModuleParam::LoopXfade.range();
        set(&mut app, max - 1.).unwrap();
        let address = ParamRef::Module {
            rack,
            zone,
            module,
            param: ModuleParam::LoopXfade,
        };
        let nudge = |coarse| HandGesture::Nudge {
            address,
            direction: 1,
            coarse,
            repeat: false,
        };
        app.author(nudge(true)).unwrap();
        assert_eq!(
            crate::param_ops::sampler_module(
                app.document().project(),
                crate::module_sample_key(rack, zone, module)
            )
            .unwrap()
            .loop_xfade_ms,
            max
        );
        for rejected in [-1., max + 1., f32::NAN, f32::INFINITY] {
            assert!(set(&mut app, rejected).is_err());
            assert_eq!(
                crate::param_ops::sampler_module(
                    app.document().project(),
                    crate::module_sample_key(rack, zone, module)
                )
                .unwrap()
                .loop_xfade_ms,
                max
            );
        }
        app.author(HandGesture::Reset(address)).unwrap();
        let initial = cadence_core::rack::SamplerParams::default().loop_xfade_ms;
        for (coarse, expected) in [(false, initial + 1.0), (true, initial + 6.0)] {
            app.author(nudge(coarse)).unwrap();
            assert_eq!(
                crate::param_ops::sampler_module(
                    app.document().project(),
                    crate::module_sample_key(rack, zone, module)
                )
                .unwrap()
                .loop_xfade_ms,
                expected
            );
        }
    }

    #[test]
    fn enabling_a_loop_sustains_the_voice_and_preserves_explicit_handles() {
        let (mut app, (rack, zone, module)) = sampler_session();
        app.author(crate::SampleSongOp::SetSamplerRegion {
            rack,
            zone,
            module,
            sample_start: None,
            sample_end: None,
            loop_mode: Some(SampleLoopMode::Forward),
            loop_start: Some(24),
            loop_end: Some(85),
            loop_xfade_ms: None,
        })
        .unwrap();
        let looped = crate::param_ops::sampler_module(
            app.document().project(),
            crate::module_sample_key(rack, zone, module),
        )
        .unwrap();
        assert!(!looped.one_shot);
        assert_eq!((looped.loop_start, looped.loop_end), (24, 85));
    }
}

// ─── Sample Slice-to-Kit Picker ──────────────────────────────────────────────
mod sample_pickers {
    use crate::controller::editor::picker::{Pick, Picker};
    use crate::*;

    impl crate::Editor {
        pub(in crate::controller) fn open_slice_to_kit_picker(
            &mut self,
            document: &Document,
            assets: &AssetCatalogs,
            rack: Id,
            zone: u16,
            module: u16,
        ) -> Result<String> {
            let key = cadence_core::rack::module_sample_key(rack, zone, module);
            let smp = crate::param_ops::sampler_module(document.project(), key)
                .context("Sampler module missing")?;
            let sample = assets
                .resolved()
                .sample(key)
                .context("Load a sample before slicing to a Rack kit")?;
            let pad_count = smp.kit_markers(sample.frames)?.count();
            let items = vec![
            (
                Pick::action(SampleSongOp::SliceToRackKit{rack,zone,module,replace_existing:false,create_node:true,choke_group:Some(1),kit_name:None}),
                format!("New Rack Kit + Slice Notes Node ({pad_count} pads)"),
                "Creates a new chromatic Voice Rack Kit (C2+), sequential Notes node & Arrange Placement".into(),
            ),
            (
                Pick::action(SampleSongOp::SliceToRackKit{rack,zone,module,replace_existing:false,create_node:false,choke_group:Some(1),kit_name:None}),
                format!("New Rack Kit Only ({pad_count} pads)"),
                "Creates a new chromatic Voice Rack Kit (C2+) with choke group 1".into(),
            ),
            (
                Pick::action(SampleSongOp::SliceToRackKit{rack,zone,module,replace_existing:true,create_node:false,choke_group:Some(1),kit_name:None}),
                format!("Replace Current Rack with Sliced Kit ({pad_count} pads)"),
                "Replaces this Rack's voice zones with the sliced kit (single undoable step)".into(),
            ),
        ];
            Ok(self.open_picker(Picker::actions(
                format!("SLICE TO RACK KIT · {} ({pad_count} pads)", sample.name),
                "Slice to Rack Kit cancelled",
                items,
            )))
        }
    }
}
