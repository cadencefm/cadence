//! Semantic theme token system for `cadence-gui`.
//!
//! No deck, chrome bar, widget, or overlay ever hardcodes raw hex or RGBA values:
//! every visual element queries named semantic tokens from `&Theme`, making
//! theme switching a single struct swap.

use crate::font::global_slug_atlas;
pub use crate::metrics::{FontTokens, SpaceTokens};

/// ITU-R BT.709 relative luminance channel weights `(R, G, B)`.
pub const REC709_LUMA_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// Perceptual canvas luma midpoint separating dark and light theme polarities.
const LIGHT_THEME_LUMA_THRESHOLD: f32 = 0.5;

/// Perceptual sRGB color with explicit conversion to linear GPU RGBA.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    r: u8,
    g: u8,
    b: u8,
    a: f32,
}

impl Color {
    pub const TRANSPARENT: Self = Self {
        r: 0,
        g: 0,
        b: 0,
        a: 0.0,
    };

    /// sRGB `[R, G, B]` channels for pixel-level diagnostics and tests.
    #[inline]
    pub const fn srgb(self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }

    const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    const fn hex(rgb: u32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xff) as u8,
            g: ((rgb >> 8) & 0xff) as u8,
            b: (rgb & 0xff) as u8,
            a: 1.0,
        }
    }

    const fn with_alpha(mut self, a: f32) -> Self {
        self.a = a;
        self
    }

    /// Relative perceptual luma in `0.0..=1.0` (used to distinguish dark vs light themes).
    #[inline]
    pub fn luma(self) -> f32 {
        (REC709_LUMA_WEIGHTS[0] * f32::from(self.r)
            + REC709_LUMA_WEIGHTS[1] * f32::from(self.g)
            + REC709_LUMA_WEIGHTS[2] * f32::from(self.b))
            / 255.0
    }

    /// Gently brighten an RGB color toward white by `amount` (`0.0..=1.0`), preserving alpha.
    #[inline]
    fn brighten(self, amount: f32) -> Self {
        let t = amount.clamp(0.0, 1.0);
        Self {
            r: (f32::from(self.r) + (255.0 - f32::from(self.r)) * t).round() as u8,
            g: (f32::from(self.g) + (255.0 - f32::from(self.g)) * t).round() as u8,
            b: (f32::from(self.b) + (255.0 - f32::from(self.b)) * t).round() as u8,
            a: self.a,
        }
    }

    fn scale_rgb(self, factor: f32) -> Self {
        let f = factor.clamp(0.0, 2.0);
        Self {
            r: ((f32::from(self.r) * f).round().clamp(0.0, 255.0)) as u8,
            g: ((f32::from(self.g) * f).round().clamp(0.0, 255.0)) as u8,
            b: ((f32::from(self.b) * f).round().clamp(0.0, 255.0)) as u8,
            a: self.a,
        }
    }

    fn mix(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let inv = 1.0 - t;
        Self {
            r: (f32::from(self.r) * inv + f32::from(other.r) * t).round() as u8,
            g: (f32::from(self.g) * inv + f32::from(other.g) * t).round() as u8,
            b: (f32::from(self.b) * inv + f32::from(other.b) * t).round() as u8,
            a: self.a * inv + other.a * t,
        }
    }

    /// Convert to linear-space RGBA floats for `wgpu` sRGB/HDR render targets.
    pub fn to_linear(self) -> [f32; 4] {
        [
            srgb_to_linear(self.r),
            srgb_to_linear(self.g),
            srgb_to_linear(self.b),
            self.a.clamp(0.0, 1.0),
        ]
    }

    /// Convert to linear-space RGBA floats with an explicit `[0.0, 1.0]` alpha override.
    #[inline]
    pub fn to_linear_with_alpha(self, alpha: f32) -> [f32; 4] {
        self.with_alpha(alpha.clamp(0.0, 1.0)).to_linear()
    }

    /// Convert to linear-space RGBA floats multiplying `self.a` by `scale`.
    #[inline]
    pub fn to_linear_scaled_alpha(self, scale: f32) -> [f32; 4] {
        self.with_alpha((self.a * scale).clamp(0.0, 1.0))
            .to_linear()
    }

    pub fn to_wgpu_clear(self) -> wgpu::Color {
        let [r, g, b, a] = self.to_linear();
        wgpu::Color {
            r: f64::from(r),
            g: f64::from(g),
            b: f64::from(b),
            a: f64::from(a),
        }
    }
}

fn srgb_to_linear(channel: u8) -> f32 {
    let c = f32::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[derive(Clone, Debug)]
pub struct SurfaceTokens {
    pub canvas: Color,
    pub elevated: Color,
    pub recessed: Color,
    pub header: Color,
    pub overlay: Color,
    pub overlay_scrim: Color,
    pub selection: Color,
    pub active_row: Color,
    pub key_white: Color,
    pub key_black: Color,
    pub key_root: Color,
    pub key_scale: Color,
}

#[derive(Clone, Debug)]
pub struct GlassTokens {
    /// Floating glass surface top gradient stop (floating cards, modals, HUD capsules).
    pub fill_top: Color,
    /// Floating glass surface bottom gradient stop.
    pub fill_bottom: Color,
    /// Crisp rim stroke around floating glass cards and stages.
    pub border: Color,
    /// Subtle 1 px top edge glass specular highlight.
    pub highlight: Color,
}

#[derive(Clone, Debug)]
pub struct BorderTokens {
    pub hairline: Color,
    pub subtle: Color,
    pub focused: Color,
    pub grid_bar: Color,
    pub grid_beat: Color,
    pub grid_step: Color,
}

#[derive(Clone, Debug)]
pub struct TextTokens {
    pub primary: Color,
    pub secondary: Color,
    pub muted: Color,
    pub inverted: Color,
}

#[derive(Clone, Debug)]
pub struct AccentTokens {
    pub focus: Color,
    pub edit: Color,
    pub jam: Color,
    pub routing: Color,
    pub playhead: Color,
    /// Full-height timeline edit/cue cursor bar (distinct from `playhead` across all themes).
    pub edit_cursor: Color,
    pub warning_key: Color,
    pub modulation: Color,
    pub alert: Color,
    pub override_bar: Color,
    pub audition: Color,
}

#[derive(Clone, Debug)]
pub struct BadgeTokens {
    /// Bypassed transform, node, or FX pill (`BYP`).
    pub bypass: Color,
    /// Shared incoming-pointer badge (`×2`, `×3`, …).
    pub pointer: Color,
    /// Folded unnamed single-consumer inline chain pill in Composition Graph.
    pub inline_chain: Color,
    /// Non-fatal control/validation warning banner and `⚠ CTRL` pill.
    pub warning: Color,
    /// Section conductor context pill (`key`/`scale`) and voice hint tint.
    pub conductor: Color,
    /// Sparse step event badge (`×N`, `?P%`, `rK`) and `Variation` override highlight.
    pub variation: Color,
    /// Macro target category accents for `Macro`, `Node`, `Lane`, `Song`, and `Section`.
    pub target_macro: Color,
    pub target_node: Color,
    pub target_lane: Color,
    pub target_song: Color,
    pub target_section: Color,
}

#[derive(Clone, Debug)]
pub struct MeterTokens {
    pub low: Color,
    pub mid: Color,
    pub high: Color,
    /// Informational 32-bit float headroom (`> 0 dBFS` on internal bus or pre-limiter Master).
    pub hot: Color,
    /// True digital clipping (`> 0 dBFS` on Master post-fader DAC/WAV output or non-finite).
    pub clip: Color,
    /// Pre-fader / pre-insert input level indicator.
    pub pre_fader: Color,
    /// Unity `0 dBFS` reference hairline across meters and faders.
    pub zero_db: Color,
    /// Active dynamics gain reduction bar fill.
    pub gr: Color,
    pub track_bg: Color,
    pub hold_tick: Color,
}

#[derive(Clone, Copy, Debug)]
pub struct RadiusTokens {
    pub panel: f32,
    pub pill: f32,
    pub badge: f32,
    pub note: f32,
}

/// Structural strokes remain crisp at every user scale.
#[derive(Clone, Copy, Debug)]
pub struct StrokeTokens {
    pub hairline: f32,
    pub focus: f32,
    pub accent: f32,
}

impl StrokeTokens {
    const STUDIO: Self = Self {
        hairline: 1.0,
        focus: 1.4,
        accent: 2.0,
    };
}

/// Opacity levels for layering marks over the canvas. The light palette needs
/// more ink to retain contrast against bright grid and panel backgrounds.
#[derive(Clone, Copy, Debug)]
pub struct OpacityTokens {
    pub trace: f32,
    pub faint: f32,
    pub ghost: f32,
    pub muted: f32,
    pub secondary: f32,
    pub subdued: f32,
    pub prominent: f32,
    pub strong: f32,
    pub solid: f32,
}

impl OpacityTokens {
    const DARK: Self = Self {
        trace: 0.14,
        faint: 0.25,
        ghost: 0.35,
        muted: 0.45,
        secondary: 0.55,
        subdued: 0.65,
        prominent: 0.75,
        strong: 0.85,
        solid: 0.94,
    };
    const LIGHT: Self = Self {
        trace: 0.16,
        faint: 0.28,
        ghost: 0.39,
        muted: 0.50,
        secondary: 0.60,
        subdued: 0.70,
        prominent: 0.80,
        strong: 0.90,
        solid: 0.96,
    };
}

#[derive(Clone, Copy, Debug)]
pub struct GlowTokens {
    pub none: f32,
    pub subtle: f32,
    pub active: f32,
    pub playhead: f32,
    pub scope: f32,
    pub active_note: f32,
    pub override_bar: f32,
    pub clip: f32,
    pub focus_border: f32,
    pub edit_border: f32,
    pub jam_border: f32,
    pub bloom_strength: f32,
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub name: &'static str,
    pub surface: SurfaceTokens,
    pub glass: GlassTokens,
    pub border: BorderTokens,
    pub text: TextTokens,
    pub accent: AccentTokens,
    pub badges: BadgeTokens,
    pub meter: MeterTokens,
    pub tracks: [Color; 8],
    pub radii: RadiusTokens,
    pub glow: GlowTokens,
    pub stroke: StrokeTokens,
    pub opacity: OpacityTokens,
    pub space: SpaceTokens,
    pub font: FontTokens,
}

impl Default for Theme {
    fn default() -> Self {
        Self::cadence_dark()
    }
}

impl Theme {
    /// Default Cadence slate + phosphor theme.
    pub fn cadence_dark() -> Self {
        let font = FontTokens::from_metrics(global_slug_atlas().metrics(false), 1.0);
        Self {
            name: "Cadence Dark",
            surface: SurfaceTokens {
                canvas: Color::hex(0x0C111B),
                elevated: Color::hex(0x121925),
                recessed: Color::hex(0x090D16),
                header: Color::hex(0x101723),
                overlay: Color::hex(0x131C2B),
                overlay_scrim: Color::hex(0x05080F).with_alpha(0.72),
                selection: Color::hex(0x1B2B3F),
                active_row: Color::hex(0x152030),
                key_white: Color::hex(0x121A28),
                key_black: Color::hex(0x0B101A),
                key_root: Color::hex(0x162839),
                key_scale: Color::hex(0x142031),
            },
            glass: GlassTokens {
                fill_top: Color::hex(0x0D1526).with_alpha(0.90),
                fill_bottom: Color::hex(0x090F1D).with_alpha(0.92),
                border: Color::hex(0x486898).with_alpha(0.42),
                highlight: Color::hex(0x7A96BD).with_alpha(0.18),
            },
            border: BorderTokens {
                hairline: Color::hex(0x263244),
                subtle: Color::hex(0x1A2434),
                focused: Color::hex(0x68DBCD),
                grid_bar: Color::hex(0x324259),
                grid_beat: Color::hex(0x1D283A),
                grid_step: Color::hex(0x141C2B),
            },
            text: TextTokens {
                primary: Color::hex(0xE2EAF2),
                secondary: Color::hex(0xA6B6C9),
                muted: Color::hex(0x6D7E94),
                inverted: Color::hex(0x0B101A),
            },
            accent: AccentTokens {
                focus: Color::hex(0x68DBCD),
                edit: Color::hex(0xFFB347),
                jam: Color::hex(0xD966FF),
                routing: Color::hex(0x56B6E2),
                playhead: Color::hex(0x8ADB94),
                edit_cursor: Color::hex(0xE8F1FC),
                warning_key: Color::hex(0xF3C068),
                modulation: Color::hex(0xBCA3F4),
                alert: Color::hex(0xF78D89),
                override_bar: Color::hex(0x68DBCD),
                audition: Color::hex(0xF3C068),
            },
            badges: BadgeTokens {
                bypass: Color::hex(0x8596AB),
                pointer: Color::hex(0x7FA8F7),
                inline_chain: Color::hex(0x5CC9C0),
                warning: Color::hex(0xF5A642),
                conductor: Color::hex(0xA7C7F9),
                variation: Color::hex(0xE6A3D7),
                target_macro: Color::hex(0xE6A3D7),
                target_node: Color::hex(0x7FA8F7),
                target_lane: Color::hex(0x58D6A4),
                target_song: Color::hex(0xF5A642),
                target_section: Color::hex(0xE8927C),
            },
            meter: MeterTokens {
                low: Color::hex(0x56B6E2),
                mid: Color::hex(0x8ADB94),
                high: Color::hex(0xF3C068),
                hot: Color::hex(0xF5A642),
                clip: Color::hex(0xF78D89),
                pre_fader: Color::hex(0x7FA8F7),
                zero_db: Color::hex(0xE2EAF2),
                gr: Color::hex(0xF3C068),
                track_bg: Color::hex(0x0B1019),
                hold_tick: Color::hex(0xE2EAF2),
            },
            tracks: [
                Color::hex(0x68DBCD),
                Color::hex(0x56B6E2),
                Color::hex(0xF3C068),
                Color::hex(0xBCA3F4),
                Color::hex(0x8ADB94),
                Color::hex(0xF78D89),
                Color::hex(0x7FA8F7),
                Color::hex(0xE6A3D7),
            ],
            radii: RadiusTokens {
                panel: 5.0,
                pill: 4.0,
                badge: 3.0,
                note: 3.0,
            },
            stroke: StrokeTokens::STUDIO,
            opacity: OpacityTokens::DARK,
            space: SpaceTokens::for_font(font),
            glow: GlowTokens {
                none: 0.0,
                subtle: 0.08,
                active: 0.18,
                playhead: 0.72,
                scope: 0.52,
                active_note: 0.45,
                override_bar: 0.38,
                clip: 0.85,
                focus_border: 0.25,
                edit_border: 0.55,
                jam_border: 0.45,
                bloom_strength: 0.42,
            },
            font,
        }
    }

    pub fn from_id(id: cadence_app::view::ThemeId) -> Self {
        use cadence_app::view::ThemeId;
        match id {
            ThemeId::CadenceDark => Self::cadence_dark(),
            ThemeId::MidnightNeon => Self::midnight_neon(),
            ThemeId::StudioLight => Self::studio_light(),
        }
    }

    /// Deep obsidian + electric neon phosphor theme for dark club/stage setups.
    pub fn midnight_neon() -> Self {
        let mut t = Self::cadence_dark();
        t.name = "Midnight Neon";
        t.surface = SurfaceTokens {
            canvas: Color::hex(0x070810),
            elevated: Color::hex(0x0E1020),
            recessed: Color::hex(0x05060C),
            header: Color::hex(0x0B0D1A),
            overlay: Color::hex(0x111428),
            overlay_scrim: Color::hex(0x020308).with_alpha(0.78),
            selection: Color::hex(0x1E1B3A),
            active_row: Color::hex(0x161730),
            key_white: Color::hex(0x0F1122),
            key_black: Color::hex(0x080914),
            key_root: Color::hex(0x1B1A38),
            key_scale: Color::hex(0x13152A),
        };
        t.glass = GlassTokens {
            fill_top: Color::hex(0x101228).with_alpha(0.92),
            fill_bottom: Color::hex(0x090A18).with_alpha(0.94),
            border: Color::hex(0x474185).with_alpha(0.55),
            highlight: Color::hex(0x7E78C9).with_alpha(0.22),
        };
        t.border = BorderTokens {
            hairline: Color::hex(0x2B2748),
            subtle: Color::hex(0x1B1A33),
            focused: Color::hex(0x3DF5E6),
            grid_bar: Color::hex(0x3B3363),
            grid_beat: Color::hex(0x222040),
            grid_step: Color::hex(0x141428),
        };
        t.text = TextTokens {
            primary: Color::hex(0xF0F4FF),
            secondary: Color::hex(0xB4B8DC),
            muted: Color::hex(0x7076A0),
            inverted: Color::hex(0x070810),
        };
        t.accent = AccentTokens {
            focus: Color::hex(0x3DF5E6),
            edit: Color::hex(0xFFAE2B),
            jam: Color::hex(0xE040FB),
            routing: Color::hex(0x47A8FF),
            playhead: Color::hex(0x5CFFA0),
            edit_cursor: Color::hex(0xF4F7FF),
            warning_key: Color::hex(0xFFD154),
            modulation: Color::hex(0xFF5CE1),
            alert: Color::hex(0xFF5577),
            override_bar: Color::hex(0x3DF5E6),
            audition: Color::hex(0xFFD154),
        };
        t.badges = BadgeTokens {
            bypass: Color::hex(0x8A90BC),
            pointer: Color::hex(0x79B8FF),
            inline_chain: Color::hex(0x3DE0D4),
            warning: Color::hex(0xFF9F43),
            conductor: Color::hex(0x9CC2FF),
            variation: Color::hex(0xFF7BE5),
            target_macro: Color::hex(0xFF7BE5),
            target_node: Color::hex(0x79B8FF),
            target_lane: Color::hex(0x4FFFB0),
            target_song: Color::hex(0xFF934F),
            target_section: Color::hex(0xFF7A90),
        };
        t.meter = MeterTokens {
            low: Color::hex(0x47A8FF),
            mid: Color::hex(0x5CFFA0),
            high: Color::hex(0xFFD154),
            hot: Color::hex(0xFF934F),
            clip: Color::hex(0xFF5577),
            pre_fader: Color::hex(0xA47CFF),
            zero_db: Color::hex(0xF0F4FF),
            gr: Color::hex(0xFFD154),
            track_bg: Color::hex(0x080914),
            hold_tick: Color::hex(0xF0F4FF),
        };
        t.tracks = [
            Color::hex(0x3DF5E6),
            Color::hex(0xFF5CE1),
            Color::hex(0xFFD154),
            Color::hex(0x47A8FF),
            Color::hex(0x5CFFA0),
            Color::hex(0xFF5577),
            Color::hex(0xA47CFF),
            Color::hex(0xFF934F),
        ];
        t.glow.bloom_strength = 0.56;
        t.glow.playhead = 0.85;
        t.glow.edit_border = 0.65;
        t.glow.jam_border = 0.55;
        t
    }

    /// Crisp daylight studio palette with high-contrast slate typography.
    pub fn studio_light() -> Self {
        let mut t = Self::cadence_dark();
        t.name = "Studio Light";
        t.surface = SurfaceTokens {
            canvas: Color::hex(0xECEEF2),
            elevated: Color::hex(0xF7F8FA),
            recessed: Color::hex(0xE1E5EC),
            header: Color::hex(0xE5E9F0),
            overlay: Color::hex(0xFAFBFD),
            overlay_scrim: Color::hex(0x161D29).with_alpha(0.38),
            selection: Color::hex(0xD2E6E9),
            active_row: Color::hex(0xE6EDF4),
            key_white: Color::hex(0xF4F6F9),
            key_black: Color::hex(0xE2E6EE),
            key_root: Color::hex(0xD4EAE7),
            key_scale: Color::hex(0xE8F0F6),
        };
        t.glass = GlassTokens {
            fill_top: Color::hex(0xFAFBFD).with_alpha(0.94),
            fill_bottom: Color::hex(0xEFF2F7).with_alpha(0.96),
            border: Color::hex(0xB6C0D0).with_alpha(0.88),
            highlight: Color::hex(0xFFFFFF).with_alpha(0.72),
        };
        t.border = BorderTokens {
            hairline: Color::hex(0xBFC8D6),
            subtle: Color::hex(0xD2D8E2),
            focused: Color::hex(0x0E8B7E),
            grid_bar: Color::hex(0xAAB5C7),
            grid_beat: Color::hex(0xC6CFD9),
            grid_step: Color::hex(0xD9DFE8),
        };
        t.text = TextTokens {
            primary: Color::hex(0x182230),
            secondary: Color::hex(0x415064),
            muted: Color::hex(0x6C7B90),
            inverted: Color::hex(0xFAFBFD),
        };
        t.accent = AccentTokens {
            focus: Color::hex(0x0E8B7E),
            edit: Color::hex(0xC96200),
            jam: Color::hex(0x8E24AA),
            routing: Color::hex(0x1D6FB8),
            playhead: Color::hex(0x1F8A4C),
            edit_cursor: Color::hex(0x1E3A5F),
            warning_key: Color::hex(0xB86A08),
            modulation: Color::hex(0x7B42BC),
            alert: Color::hex(0xC9363D),
            override_bar: Color::hex(0x0E8B7E),
            audition: Color::hex(0xB86A08),
        };
        t.badges = BadgeTokens {
            bypass: Color::hex(0x5A687A),
            pointer: Color::hex(0x2B54B8),
            inline_chain: Color::hex(0x0E7C73),
            warning: Color::hex(0xC2590A),
            conductor: Color::hex(0x265C9E),
            variation: Color::hex(0xA0327D),
            target_macro: Color::hex(0xA63D85),
            target_node: Color::hex(0x3B5EC4),
            target_lane: Color::hex(0x137A5B),
            target_song: Color::hex(0xC2590A),
            target_section: Color::hex(0xB5453C),
        };
        t.meter = MeterTokens {
            low: Color::hex(0x1D6FB8),
            mid: Color::hex(0x1F8A4C),
            high: Color::hex(0xC97A0C),
            hot: Color::hex(0xD4620A),
            clip: Color::hex(0xC9363D),
            pre_fader: Color::hex(0x3B5EC4),
            zero_db: Color::hex(0x182230),
            gr: Color::hex(0xB86A08),
            track_bg: Color::hex(0xD5DCE6),
            hold_tick: Color::hex(0x182230),
        };
        t.tracks = [
            Color::hex(0x0E8B7E),
            Color::hex(0x1D6FB8),
            Color::hex(0xB86A08),
            Color::hex(0x7B42BC),
            Color::hex(0x1F8A4C),
            Color::hex(0xC9363D),
            Color::hex(0x3B5EC4),
            Color::hex(0xA63D85),
        ];
        t.opacity = OpacityTokens::LIGHT;
        t.glow = GlowTokens {
            none: 0.0,
            subtle: 0.025,
            active: 0.07,
            playhead: 0.28,
            scope: 0.18,
            active_note: 0.16,
            override_bar: 0.14,
            clip: 0.35,
            focus_border: 0.10,
            edit_border: 0.24,
            jam_border: 0.20,
            bloom_strength: 0.12,
        };
        t
    }

    pub fn track_color(&self, index: usize) -> Color {
        self.tracks[index % self.tracks.len()]
    }

    /// Semantic accent color for any [`cadence_app::view::ParamTargetKind`] badge (SPOT).
    pub fn macro_target_color(&self, kind: cadence_app::view::ParamTargetKind) -> Color {
        use cadence_app::view::ParamTargetKind;
        match kind {
            ParamTargetKind::Rack | ParamTargetKind::Module => self.accent.routing,
            ParamTargetKind::Cable => self.accent.jam,
            ParamTargetKind::Zone => self.accent.focus,
            ParamTargetKind::Effect => self.accent.modulation,
            ParamTargetKind::Out => self.accent.playhead,
            ParamTargetKind::Send => self.accent.warning_key,
            ParamTargetKind::Macro => self.badges.target_macro,
            ParamTargetKind::Node => self.badges.target_node,
            ParamTargetKind::Lane | ParamTargetKind::Placement => self.badges.target_lane,
            ParamTargetKind::Song => self.badges.target_song,
            ParamTargetKind::Section => self.badges.target_section,
        }
    }

    /// Map a 7-bit hardware MIDI RGB LED triplet (`0..=127`) into a sRGB `Color`.
    pub fn hardware_led(&self, r: u8, g: u8, b: u8, alpha: f32) -> Color {
        let scale = |v: u8| ((u16::from(v.min(127)) * 255) / 127) as u8;
        let led = Color::rgb(scale(r), scale(g), scale(b));
        let ink = if self.is_light() && Self::contrast_ratio(led, self.surface.elevated) < 3.0 {
            led.mix(self.text.primary, 0.48)
        } else {
            led
        };
        ink.with_alpha(alpha)
    }

    /// Return a frame-calibrated theme copy carrying updated `skrifa`-derived [`FontTokens`]
    /// (reflecting the active [`cadence_app::view::FontFamily`] and `ui_scale`).
    pub fn with_font_tokens(&self, font: FontTokens) -> Self {
        let mut next = self.clone();
        next.font = font;
        next.space = SpaceTokens::for_font(font);
        next
    }

    /// Active `ui_scale` (`0.85..=1.50`) attached to this theme's typography ramp.
    #[inline]
    pub fn ui_scale(&self) -> f32 {
        self.font.ui_scale
    }

    /// Scale a `100%` baseline logical-pixel metric proportionally with `ui_scale`.
    #[inline]
    pub fn scale_px(&self, base_px: f32) -> f32 {
        (base_px * self.font.ui_scale).round()
    }

    /// Estimate character advance width in logical pixels for layout truncation.
    pub fn char_width(&self, font_size: f32) -> f32 {
        font_size * self.font.mono_advance_ratio
    }

    #[inline]
    pub fn line_height(&self, size: f32) -> f32 {
        self.font.line_height(size)
    }

    #[inline]
    pub fn fit_chars(&self, width: f32, font: f32) -> usize {
        (width.max(0.0) / self.char_width(font).max(1.0)).floor() as usize
    }

    /// Relative ITU-R BT.709 linear luminance (`0.0..=1.0`) for WCAG contrast checks.
    #[inline]
    pub fn relative_luminance(c: Color) -> f32 {
        let [r, g, b, _] = c.to_linear();
        REC709_LUMA_WEIGHTS[0] * r + REC709_LUMA_WEIGHTS[1] * g + REC709_LUMA_WEIGHTS[2] * b
    }

    /// WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque sRGB colors.
    #[inline]
    pub fn contrast_ratio(a: Color, b: Color) -> f32 {
        const WCAG_LUMINANCE_OFFSET: f32 = 0.05;
        let la = Self::relative_luminance(a);
        let lb = Self::relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + WCAG_LUMINANCE_OFFSET) / (lo + WCAG_LUMINANCE_OFFSET)
    }

    /// Polarity-aware inner RMS core color for [`crate::widgets::studio::StereoMeter`] bands:
    /// deepened toward `surface.recessed` on dark themes, and darkened (`scale_rgb`) on
    /// `StudioLight` so RMS cores read crisply instead of washing out toward light grey.
    #[inline]
    pub fn meter_rms_core(&self, band_color: Color) -> Color {
        if self.is_light() {
            band_color.scale_rgb(0.62)
        } else {
            self.surface.recessed.mix(band_color, 0.56)
        }
    }

    /// Sub-step accent blend combining modulation accent with a track/node accent.
    #[inline]
    pub fn substep_note_accent(&self, accent: Color) -> Color {
        self.accent.modulation.mix(accent, 0.55)
    }

    /// Straight-alpha translucent tint (`0.0..=1.0`) for GPU glow quads, hover outlines,
    /// patch cords, and scrollbar thumbs.
    #[inline]
    pub fn glow_tint(&self, color: Color, alpha: f32) -> Color {
        color.with_alpha(alpha.clamp(0.0, 1.0))
    }

    /// Blend two semantic theme colors by `t` (`0.0..=1.0`).
    #[inline]
    pub fn blend(&self, a: Color, b: Color, t: f32) -> Color {
        a.mix(b, t)
    }

    /// Floating sheets and HUDs isolate text from meters and waveforms underneath.
    pub fn sheet_surface(&self) -> (Color, Color, Color) {
        (
            self.glass.fill_top.with_alpha(1.0),
            self.glass.fill_bottom.with_alpha(1.0),
            self.border.hairline,
        )
    }

    /// Polarity-aware highlighted/sounding accent: lifts toward specular white on dark themes
    /// and deepens crisply on daylight surfaces so active elements never wash out.
    #[inline]
    pub fn lit_accent(&self, accent: Color, amount: f32) -> Color {
        let t = amount.clamp(0.0, 1.0);
        if self.is_light() {
            accent.scale_rgb((1.0 - t * 0.42).clamp(0.50, 1.0))
        } else {
            accent.brighten(t)
        }
    }

    /// Shade an accent color by `factor` (`0.0..=1.0`) for gradient bottoms and velocity shading.
    #[inline]
    pub fn shaded_accent(&self, accent: Color, factor: f32) -> Color {
        if self.is_light() {
            self.surface.elevated.mix(accent, factor.clamp(0.35, 1.0))
        } else {
            accent.scale_rgb(factor)
        }
    }

    /// Semantic RMS inner waveform envelope color.
    #[inline]
    pub fn waveform_rms_color(&self) -> Color {
        if self.is_light() {
            self.accent.focus.scale_rgb(0.72)
        } else {
            self.accent.focus.scale_rgb(0.58)
        }
    }

    /// Semantic accent color for any Rack [`cadence_app::view::ModuleKindTag`].
    #[inline]
    pub fn module_tag_accent(&self, tag: cadence_app::view::ModuleKindTag) -> Color {
        use cadence_app::view::ModuleKindTag;
        match tag {
            ModuleKindTag::Vco => self.accent.routing,
            ModuleKindTag::Sampler => self.accent.focus,
            ModuleKindTag::Noise => self.accent.routing.mix(self.text.secondary, 0.35),
            ModuleKindTag::Env => self.accent.playhead,
            ModuleKindTag::Lfo => self.accent.modulation,
            ModuleKindTag::Filter => self.accent.warning_key,
            ModuleKindTag::Vca => self.accent.playhead.mix(self.accent.focus, 0.50),
            ModuleKindTag::Drive => self.accent.alert,
            ModuleKindTag::LoFi => self.accent.warning_key.mix(self.accent.alert, 0.45),
            ModuleKindTag::Resonator => self.accent.routing.mix(self.accent.playhead, 0.48),
            ModuleKindTag::Out => self.accent.focus,
        }
    }

    /// Selected cable/jack highlight color.
    #[inline]
    pub fn cable_selected_accent(&self, base: Color) -> Color {
        base.mix(self.accent.warning_key, 0.35)
    }

    /// Depth-of-field background cable color when a foreground signal path is focused.
    #[inline]
    pub fn cable_dim_color(&self, base: Color, has_focus_path: bool) -> Color {
        if has_focus_path {
            base.mix(self.text.muted, 0.25)
        } else {
            base
        }
    }

    /// Active/selected cable core color lifted toward primary ink by `lift`.
    #[inline]
    pub fn cable_core_color(&self, base: Color, lift: f32) -> Color {
        base.mix(self.text.primary, lift.clamp(0.0, 1.0))
    }

    /// Polarity- and WCAG-contrast-verified (`>= 4.5:1`) `(fill_top, fill_bottom, border_active, label_text)`
    /// quartet for piano-roll and pattern note bars across all track colors, velocities, and hit states.
    pub fn note_bar_colors(
        &self,
        base: Color,
        velocity: f32,
        sounding: bool,
        secondary_voice: bool,
    ) -> (Color, Color, Color, Color) {
        let vel = if velocity.is_finite() {
            velocity.clamp(0.0, 1.0)
        } else {
            0.8
        };
        let vel_scale = if secondary_voice {
            0.36 + 0.34 * vel
        } else {
            0.48 + 0.52 * vel
        };
        let fill = if self.is_light() {
            // On daylight surfaces, lower velocity softens toward elevated card rather than near-black.
            self.surface.elevated.mix(base, vel_scale.clamp(0.42, 1.0))
        } else {
            base.scale_rgb(vel_scale)
        };
        let active_fill = if sounding {
            if self.is_light() {
                base.scale_rgb(0.88)
            } else {
                base.brighten(0.22)
            }
        } else {
            fill
        };
        let fill_top = if self.is_light() {
            active_fill.brighten(if sounding { 0.08 } else { 0.05 })
        } else {
            active_fill.brighten(if sounding { 0.15 } else { 0.11 })
        };
        let fill_bot = active_fill.scale_rgb(if self.is_light() { 0.88 } else { 0.85 });
        let border_active = if sounding {
            if self.is_light() {
                base.scale_rgb(0.76)
            } else {
                base.brighten(0.20)
            }
        } else {
            base
        };
        let mid_fill = fill_top.mix(fill_bot, 0.5);
        let dark_ink = Color::hex(0x04060C);
        let light_ink = Color::hex(0xFFFFFF);
        let label_text = if Self::contrast_ratio(mid_fill, dark_ink)
            >= Self::contrast_ratio(mid_fill, light_ink)
        {
            dark_ink
        } else {
            light_ink
        };
        (fill_top, fill_bot, border_active, label_text)
    }

    /// True when the active theme is a daylight/light polarity palette (`StudioLight`).
    #[inline]
    pub fn is_light(&self) -> bool {
        self.surface.canvas.luma() > LIGHT_THEME_LUMA_THRESHOLD
    }

    /// Floating glass surface `(fill_top, fill_bottom, border)` scaled cleanly by `alpha_scale`.
    pub fn glass_surface(&self, alpha_scale: f32) -> (Color, Color, Color) {
        let a = if alpha_scale.is_finite() {
            alpha_scale.clamp(0.0, 1.0)
        } else {
            1.0
        };
        (
            self.dimmed(self.glass.fill_top, a),
            self.dimmed(self.glass.fill_bottom, a),
            self.dimmed(self.glass.border, a),
        )
    }

    /// Blend `accent` into the elevated surface with polarity-aware weight scaled by `emphasis` (`0.0..=1.0`).
    pub fn tint_surface(&self, accent: Color, emphasis: f32) -> Color {
        let e = if emphasis.is_finite() {
            emphasis.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let max_mix = if self.is_light() { 0.24 } else { 0.30 };
        self.surface.elevated.mix(accent, e * max_mix)
    }

    /// Polarity-aware `(background, border, text)` triplet for accented pills, badges, and tabs.
    pub fn pill_colors(&self, accent: Color, active: bool) -> (Color, Color, Color) {
        let (tint, border, ink) = match (self.is_light(), active) {
            (true, true) => (0.18, self.focus_ring(accent), self.text.primary),
            (false, true) => (0.28, self.focus_ring(accent), self.text.primary),
            (true, false) => (0.11, self.border.hairline, accent.scale_rgb(0.84)),
            (false, false) => (0.15, self.border.hairline, accent),
        };
        let bg = self.surface.elevated.mix(accent, tint);
        let fg = if Self::contrast_ratio(ink, bg) >= 4.5 {
            ink
        } else {
            self.text.primary
        };
        (bg, border, fg)
    }

    /// Polarity-aware `(background, border, text)` triplet for list and form rows.
    pub fn row_colors(&self, selected: bool, focused: bool) -> (Color, Color, Color) {
        match (selected, focused) {
            (true, true) => (
                self.surface.selection,
                self.focus_ring(self.accent.edit),
                self.text.primary,
            ),
            (true, false) => (
                self.surface.selection.mix(
                    self.surface.elevated,
                    if self.is_light() { 0.32 } else { 0.26 },
                ),
                self.focus_ring(self.border.focused),
                self.text.primary,
            ),
            (false, true) => (
                self.surface.active_row,
                self.focus_ring(self.border.focused),
                self.text.primary,
            ),
            (false, false) => (
                self.surface.active_row.mix(
                    self.surface.elevated,
                    if self.is_light() { 0.35 } else { 0.42 },
                ),
                self.border.subtle,
                self.text.secondary,
            ),
        }
    }

    /// Polarity-aware `(fill_top, fill_bottom, border)` triplet for deck cards and studio modules.
    pub fn card_surface(
        &self,
        accent: Color,
        is_emphasized: bool,
        is_focused: bool,
    ) -> (Color, Color, Color) {
        let fill_top = if is_emphasized {
            self.tint_surface(accent, if is_focused { 0.48 } else { 0.32 })
        } else if is_focused {
            self.surface.selection.mix(
                self.surface.elevated,
                if self.is_light() { 0.35 } else { 0.48 },
            )
        } else {
            self.surface.elevated
        };
        let grad_depth = if self.is_light() { 0.22 } else { 0.42 };
        let fill_bottom = fill_top.mix(self.surface.recessed, grad_depth);
        let border = if is_focused {
            self.focus_ring(self.border.focused)
        } else if is_emphasized {
            self.subtle_border(accent)
        } else {
            self.border.hairline
        };
        (fill_top, fill_bottom, border)
    }

    /// High-contrast focus ring stroke color derived from `accent` for both dark and light themes.
    pub fn focus_ring(&self, accent: Color) -> Color {
        if self.is_light() {
            accent.scale_rgb(0.90)
        } else {
            accent
        }
    }

    /// Polarity-calibrated modal backdrop scrim scaled by `strength` (`0.0..=1.0`).
    pub fn scrim(&self, strength: f32) -> Color {
        let s = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.surface
            .overlay_scrim
            .with_alpha((self.surface.overlay_scrim.a * s).clamp(0.0, 0.96))
    }

    /// Studio plot/canvas grid line color (`major == true` for bar/zero-axis divisions,
    /// `false` for minor subdivisions).
    pub fn grid_line(&self, major: bool) -> Color {
        if major {
            self.border.grid_bar
        } else {
            self.border.grid_step
        }
    }

    /// Secondary accented border blended toward the active surface polarity.
    pub fn subtle_border(&self, accent: Color) -> Color {
        let t = if self.is_light() { 0.64 } else { 0.72 };
        self.surface.elevated.mix(accent, t)
    }

    /// Softened metadata/subtitle color combining an accent with `text.secondary`.
    pub fn muted_accent(&self, accent: Color) -> Color {
        let t = if self.is_light() { 0.38 } else { 0.46 };
        accent.mix(self.text.secondary, t)
    }

    /// Translucent tinted accent wash (for hatched cue/loop bands, ghost cursor fills, and soft highlights).
    pub fn translucent_tint(&self, accent: Color, emphasis: f32) -> Color {
        let e = if emphasis.is_finite() {
            emphasis.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let scale = if self.is_light() { 0.22 } else { 0.26 };
        accent.with_alpha((e * scale).clamp(0.0, 0.85))
    }

    /// Translucent overlay surface backdrop (`opacity` in `0.0..=1.0`) for floating HUDs and modals.
    pub fn translucent_overlay(&self, opacity: f32) -> Color {
        let a = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            0.92
        };
        self.surface.overlay.with_alpha(a)
    }

    /// Scale a color's opacity cleanly when dimming unfocused or muted elements.
    pub fn dimmed(&self, color: Color, factor: f32) -> Color {
        let f = if factor.is_finite() {
            factor.clamp(0.0, 1.0)
        } else {
            1.0
        };
        color.with_alpha((color.a * f).clamp(0.0, 1.0))
    }

    /// Polarity-aware `(fill_top, fill_bottom, border, bevel, text)` styling for mechanical keycaps.
    pub fn keycap_colors(
        &self,
        accent: Color,
        active: bool,
    ) -> (Color, Color, Color, Color, Color) {
        if active {
            let (bg, border, text) = self.pill_colors(accent, true);
            let fill_top = bg.mix(accent, if self.is_light() { 0.14 } else { 0.18 });
            let fill_bot = bg;
            let bevel = self.subtle_border(accent);
            (fill_top, fill_bot, border, bevel, text)
        } else {
            let (_, border, text) = self.pill_colors(accent, false);
            (
                self.surface.elevated,
                self.surface.recessed,
                border,
                self.border.hairline,
                text,
            )
        }
    }

    /// Translucent backdrop scrim rendered behind all open Capsule Radials (`Q`, `Right-Click`, `G`, `T`, `Z`, `V`).
    pub fn radial_scrim(&self) -> Color {
        self.scrim(if self.is_light() { 0.42 } else { 0.56 })
    }

    /// Polarity-aware `(orbit_guide_stroke, focal_reticle_stroke)` for Capsule Radial rings.
    pub fn radial_orbit_ring(&self, compact: bool) -> (Color, Color) {
        let guide_alpha = if self.is_light() {
            if compact {
                0.38
            } else {
                0.44
            }
        } else if compact {
            0.34
        } else {
            0.40
        };
        let reticle_alpha = if self.is_light() { 0.62 } else { 0.56 };
        (
            self.border.subtle.with_alpha(guide_alpha),
            self.accent.focus.with_alpha(reticle_alpha),
        )
    }

    /// Polarity-aware `(dashed_stroke, anchor_dot_fill, anchor_dot_glow)` for clamped radial tethers.
    pub fn radial_tether_colors(&self, accent: Color) -> (Color, Color, Color) {
        let stroke = self
            .focus_ring(accent)
            .with_alpha(if self.is_light() { 0.62 } else { 0.56 });
        let dot = self.focus_ring(accent);
        let glow = accent.with_alpha(if self.is_light() { 0.24 } else { 0.34 });
        (stroke, dot, glow)
    }

    /// Polarity-aware `(fill_top, fill_bottom, border, title_text)` for the radial crown capsule.
    pub fn radial_crown_colors(
        &self,
        accent: Color,
        active_input: bool,
    ) -> (Color, Color, Color, Color) {
        let lifted = if self.is_light() {
            self.surface.overlay.with_alpha(1.0)
        } else {
            self.surface
                .elevated
                .brighten(0.05)
                .mix(accent, 0.08)
                .with_alpha(1.0)
        };
        let base_bot = if self.is_light() {
            self.surface
                .recessed
                .mix(self.surface.overlay, 0.80)
                .with_alpha(1.0)
        } else {
            self.surface
                .elevated
                .mix(self.surface.recessed, 0.25)
                .with_alpha(1.0)
        };
        if active_input {
            let top = self
                .tint_surface(accent, if self.is_light() { 0.30 } else { 0.38 })
                .with_alpha(1.0);
            let bdr = self.focus_ring(accent);
            (top, base_bot, bdr, self.text.primary)
        } else {
            let bdr = self
                .surface
                .elevated
                .mix(accent, if self.is_light() { 0.42 } else { 0.48 });
            (lifted, base_bot, bdr, self.text.primary)
        }
    }

    /// Polarity-aware `(fill_top, fill_bottom, border, label_text)` for a Capsule Radial petal.
    ///
    /// Resting capsules match Material Tree cards: lifted opaque elevated fill + subtle
    /// semantic-tinted resting border (paired with an inset `3px` left semantic rail).
    /// Only the aimed/selected petal illuminates with a full bright accent rim and stronger tint.
    pub fn radial_petal_surface(
        &self,
        accent: Color,
        selected: bool,
        disabled: bool,
    ) -> (Color, Color, Color, Color) {
        if disabled {
            let fill = self.surface.recessed.with_alpha(1.0);
            return (fill, fill, self.border.subtle, self.text.muted);
        }
        let base_bot = if self.is_light() {
            self.surface
                .recessed
                .mix(self.surface.overlay, 0.80)
                .with_alpha(1.0)
        } else {
            self.surface
                .elevated
                .mix(self.surface.recessed, 0.24)
                .mix(accent, 0.06)
                .with_alpha(1.0)
        };
        if selected {
            let top = self
                .tint_surface(accent, if self.is_light() { 0.34 } else { 0.44 })
                .with_alpha(1.0);
            let bot = self
                .tint_surface(accent, if self.is_light() { 0.18 } else { 0.24 })
                .mix(base_bot, 0.46)
                .with_alpha(1.0);
            let border = self.focus_ring(accent);
            (top, bot, border, self.text.primary)
        } else {
            let top = if self.is_light() {
                self.surface.overlay.mix(accent, 0.04).with_alpha(1.0)
            } else {
                self.surface
                    .elevated
                    .brighten(0.06)
                    .mix(accent, 0.09)
                    .with_alpha(1.0)
            };
            let border = self
                .surface
                .elevated
                .mix(accent, if self.is_light() { 0.42 } else { 0.48 });
            (top, base_bot, border, self.text.primary)
        }
    }

    /// Inset `3px` left vertical semantic color strip for Capsule Radial petals.
    pub fn radial_petal_rail(&self, accent: Color, selected: bool, disabled: bool) -> Color {
        if disabled {
            self.border.subtle
        } else if selected {
            self.focus_ring(accent)
        } else if self.is_light() {
            accent.scale_rgb(0.92).with_alpha(0.88)
        } else {
            accent.with_alpha(0.86)
        }
    }

    /// Polarity-aware `(ray_stroke, tip_glow)` for the `0ms` Right-Hold Marking-Menu ray.
    pub fn radial_ray_colors(&self, accent: Color, locked: bool) -> (Color, Color) {
        let stroke = if locked {
            self.focus_ring(accent)
        } else {
            accent.with_alpha(if self.is_light() { 0.66 } else { 0.62 })
        };
        let glow = accent.with_alpha(if locked { 0.36 } else { 0.20 });
        (stroke, glow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast_ratio(a: Color, b: Color) -> f32 {
        Theme::contrast_ratio(a, b)
    }

    fn color_distance(a: Color, b: Color) -> f32 {
        let dr = (a.r as f32 - b.r as f32) / 255.0;
        let dg = (a.g as f32 - b.g as f32) / 255.0;
        let db = (a.b as f32 - b.b as f32) / 255.0;
        (dr * dr + dg * dg + db * db).sqrt()
    }

    #[test]
    fn theme_tokens_expose_distinct_focus_overlay_and_jam_accents() {
        for (name, theme) in [
            ("Cadence Dark", Theme::cadence_dark()),
            ("Midnight Neon", Theme::midnight_neon()),
            ("Studio Light", Theme::studio_light()),
        ] {
            let d_fe = color_distance(theme.accent.focus, theme.accent.edit);
            let d_fj = color_distance(theme.accent.focus, theme.accent.jam);
            let d_ej = color_distance(theme.accent.edit, theme.accent.jam);
            assert!(
                d_fe > 0.30,
                "{name}: focus vs overlay-edit accent too close ({d_fe:.3})"
            );
            assert!(
                d_fj > 0.30,
                "{name}: focus vs jam accent too close ({d_fj:.3})"
            );
            assert!(
                d_ej > 0.30,
                "{name}: overlay-edit vs jam accent too close ({d_ej:.3})"
            );
            assert!(
                theme.glow.jam_border > 0.0,
                "{name}: jam_border glow must be positive"
            );
            let d_cp = color_distance(theme.accent.edit_cursor, theme.accent.playhead);
            assert!(
                d_cp > 0.30,
                "{name}: edit_cursor vs playhead accent too close ({d_cp:.3})"
            );
            for kind in cadence_app::view::ParamTargetKind::ALL {
                let col = theme.macro_target_color(kind);
                let d_bg = color_distance(col, theme.surface.recessed);
                assert!(
                    d_bg > 0.25,
                    "{name}: ParamTargetKind::{kind:?} color too close to recessed surface ({d_bg:.3})"
                );
            }
            let d_warn_bg = color_distance(theme.badges.warning, theme.surface.recessed);
            assert!(
                d_warn_bg > 0.30,
                "{name}: warning badge too close to recessed surface ({d_warn_bg:.3})"
            );
            let d_byp_bg = color_distance(theme.badges.bypass, theme.surface.recessed);
            assert!(
                d_byp_bg > 0.25,
                "{name}: bypass badge too close to recessed surface ({d_byp_bg:.3})"
            );
        }
    }

    #[test]
    fn semantic_theme_helpers_preserve_polarity_and_legible_contrast() {
        let dark = Theme::cadence_dark();
        let neon = Theme::midnight_neon();
        let light = Theme::studio_light();

        assert!(!dark.is_light());
        assert!(!neon.is_light());
        assert!(light.is_light());

        for (name, theme) in [
            ("Cadence Dark", dark),
            ("Midnight Neon", neon),
            ("Studio Light", light),
        ] {
            let accents = [
                theme.accent.focus,
                theme.accent.edit,
                theme.accent.routing,
                theme.accent.modulation,
                theme.badges.target_section,
            ];
            for accent in accents {
                let (abg, _aborder, atext) = theme.pill_colors(accent, true);
                let c_active = contrast_ratio(atext, abg);
                assert!(
                    c_active >= 4.2,
                    "{name}: active pill contrast too low ({c_active:.2})"
                );

                let (pbg, _pborder, ptext) = theme.pill_colors(accent, false);
                let c_passive = contrast_ratio(ptext, pbg);
                assert!(
                    c_passive >= 3.0,
                    "{name}: passive pill contrast too low ({c_passive:.2})"
                );

                for (is_emph, is_focused) in
                    [(false, false), (false, true), (true, false), (true, true)]
                {
                    let (top, bot, _border) = theme.card_surface(accent, is_emph, is_focused);
                    assert!(
                        contrast_ratio(theme.text.primary, top) >= 4.5,
                        "{name}: card top contrast too low (emph={is_emph}, focused={is_focused})"
                    );
                    assert!(
                        contrast_ratio(theme.text.primary, bot) >= 4.5,
                        "{name}: card bottom contrast too low (emph={is_emph}, focused={is_focused})"
                    );
                }

                let tinted = theme.tint_surface(accent, 0.5);
                assert!(contrast_ratio(theme.text.primary, tinted) >= 4.5);
            }

            for (sel, foc) in [(false, false), (false, true), (true, false), (true, true)] {
                let (bg, _border, text) = theme.row_colors(sel, foc);
                assert!(
                    contrast_ratio(text, bg) >= 4.0,
                    "{name}: row_colors({sel}, {foc}) contrast too low"
                );
            }

            assert_eq!(theme.scrim(0.0).a, 0.0);
            assert!((theme.scrim(1.0).a - theme.surface.overlay_scrim.a).abs() < 1e-6);
            assert!(theme.scrim(0.45).a < theme.scrim(1.0).a);
            assert_ne!(theme.grid_line(true), theme.grid_line(false));

            let (glass_top, glass_bot, glass_border) = theme.glass_surface(1.0);
            assert!(contrast_ratio(theme.text.primary, glass_top) >= 4.5);
            assert!(contrast_ratio(theme.text.primary, glass_bot) >= 4.5);
            assert_ne!(glass_top, glass_border);

            for selected in [false, true] {
                let (ptop, pbot, _pbdr, ptxt) =
                    theme.radial_petal_surface(theme.accent.edit, selected, false);
                assert!(
                    contrast_ratio(ptxt, ptop) >= 4.5 && contrast_ratio(ptxt, pbot) >= 4.5,
                    "{name}: radial_petal_surface(selected={selected}) contrast < 4.5"
                );
                let (ctop, cbot, _cbdr, ctxt) =
                    theme.radial_crown_colors(theme.accent.focus, selected);
                assert!(
                    contrast_ratio(ctxt, ctop) >= 4.5 && contrast_ratio(ctxt, cbot) >= 4.5,
                    "{name}: radial_crown_colors(active={selected}) contrast < 4.5"
                );
            }

            // Meter RMS inner core must always be perceptually darker than its peak band
            // (including in StudioLight where surface.recessed is bright).
            for band in [
                theme.meter.low,
                theme.meter.mid,
                theme.meter.high,
                theme.meter.hot,
                theme.meter.clip,
            ] {
                let rms_core = theme.meter_rms_core(band);
                assert!(
                    Theme::relative_luminance(rms_core) < Theme::relative_luminance(band),
                    "{name}: meter_rms_core ({rms_core:?}) must be darker than peak band ({band:?})"
                );
            }

            // Note-bar labels must satisfy WCAG >= 4.5:1 across all tracks, velocities, and hit states.
            let mut note_accents: Vec<Color> = theme.tracks.to_vec();
            note_accents.extend([
                theme.accent.override_bar,
                theme.accent.modulation,
                theme.accent.routing,
            ]);
            for base in note_accents {
                for vel in [0.0_f32, 0.25, 0.5, 0.75, 1.0] {
                    for sounding in [false, true] {
                        for secondary in [false, true] {
                            let (top, bot, _bdr, lbl) =
                                theme.note_bar_colors(base, vel, sounding, secondary);
                            let mid = top.mix(bot, 0.5);
                            let cr = contrast_ratio(mid, lbl);
                            assert!(
                                cr >= 4.5,
                                "{name}: note label contrast {cr:.2} < 4.5 for base={base:?} vel={vel} sounding={sounding} sec={secondary}"
                            );
                        }
                    }
                }
            }
        }
    }
}
