//! Semantic theme token system for `cadence-gui`.
//!
//! No deck, chrome bar, or overlay ever hardcodes raw hex or RGBA values:
//! every visual element queries named semantic tokens from `&Theme`, making
//! future theme switching or user-defined themes a single struct swap.

use crate::font::global_slug_atlas;
pub use crate::metrics::FontTokens;

/// ITU-R BT.709 relative luminance channel weights `(R, G, B)`.
pub const REC709_LUMA_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// Perceptual canvas luma midpoint separating dark and light theme polarities.
const LIGHT_THEME_LUMA_THRESHOLD: f32 = 0.5;

/// Perceptual sRGB color with explicit conversion to linear GPU RGBA.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Self = Self {
        r: 0,
        g: 0,
        b: 0,
        a: 0.0,
    };

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 1.0 }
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
    pub fn brighten(self, amount: f32) -> Self {
        let t = amount.clamp(0.0, 1.0);
        Self {
            r: (f32::from(self.r) + (255.0 - f32::from(self.r)) * t).round() as u8,
            g: (f32::from(self.g) + (255.0 - f32::from(self.g)) * t).round() as u8,
            b: (f32::from(self.b) + (255.0 - f32::from(self.b)) * t).round() as u8,
            a: self.a,
        }
    }

    pub const fn hex(rgb: u32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xff) as u8,
            g: ((rgb >> 8) & 0xff) as u8,
            b: (rgb & 0xff) as u8,
            a: 1.0,
        }
    }

    pub const fn with_alpha(mut self, a: f32) -> Self {
        self.a = a;
        self
    }

    pub fn scale_rgb(self, factor: f32) -> Self {
        let f = factor.clamp(0.0, 2.0);
        Self {
            r: ((f32::from(self.r) * f).round().clamp(0.0, 255.0)) as u8,
            g: ((f32::from(self.g) * f).round().clamp(0.0, 255.0)) as u8,
            b: ((f32::from(self.b) * f).round().clamp(0.0, 255.0)) as u8,
            a: self.a,
        }
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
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

#[derive(Clone, Copy, Debug)]
pub struct GlowTokens {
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
pub struct StarfieldTokens {
    /// Subtle world-locked Starfield spatial dot matrix.
    pub backdrop_dot: Color,
    /// Quiet vertical rank guide wash behind `MATERIAL / VOICES / PROCESSING / OUTPUT`.
    pub rank_guide_bg: Color,
    /// Subtle uppercase rank column header typography.
    pub rank_header_text: Color,
    /// Dedicated South `SCORE` horizon backdrop wash.
    pub score_horizon_bg: Color,
    /// Subtle outer ambient halo accent behind the active Living Hero faceplate.
    pub hero_halo: Color,
    /// Resting/collapsed broadcast wire stroke color.
    pub wire_dim: Color,
    /// Input/output port socket interior fill.
    pub port_fill: Color,
    /// Input/output port socket border ring.
    pub port_ring: Color,
    /// Amber warning badge accent for unhydrated `Sampler` nodes (`[NO SAMPLE]`).
    pub no_sample_pill: Color,
    /// Floating glass surface top gradient (Arrangement Ribbon, Corner Moons, Full-Stage Lenses).
    pub glass_fill_top: Color,
    /// Floating glass surface bottom gradient.
    pub glass_fill_bottom: Color,
    /// Crisp rim stroke around floating glass cards and stages.
    pub glass_border: Color,
    /// Subtle 1 px top edge glass specular highlight.
    pub glass_highlight: Color,
    /// Full-stage Lens scrim dimming the background Starfield cleanly.
    pub lens_scrim: Color,
    /// Tonnetz lattice edges inside the TR Harmony & Groove Corner Moon.
    pub tonnetz_edge: Color,
    /// Active consonant triad highlight inside the TR Harmony & Groove Corner Moon.
    pub tonnetz_active: Color,
    /// Deep obsidian night sky backdrop behind the Starfield constellation.
    pub sky_void: Color,
    /// Lower-horizon stop of the 2-stop Starfield sky backdrop gradient.
    pub sky_horizon: Color,
    /// Soft radial nebula vignette glow illuminating the center of the Starfield sky.
    pub sky_vignette: Color,
    /// Obsidian-glass fill for resting Starfield sibling cards.
    pub card_fill: Color,
    /// Upper stop of 2-stop glass gradient for resting Starfield sibling cards.
    pub card_fill_top: Color,
    /// Lower stop of 2-stop glass gradient for resting Starfield sibling cards.
    pub card_fill_bottom: Color,
    /// Commanding obsidian-glass fill for the active Living Hero faceplate.
    pub hero_fill: Color,
    /// Upper stop of 2-stop glass gradient for the active Living Hero faceplate.
    pub hero_fill_top: Color,
    /// Lower stop of 2-stop glass gradient for the active Living Hero faceplate.
    pub hero_fill_bottom: Color,
    /// Recessed plot background inside the Living Hero's embedded graphic viewport.
    pub hero_plot_bg: Color,
    /// Floating action tag capsule fill (`↵ Lens · e Sculpt`) above the focused card.
    pub action_tag_fill: Color,
    /// Circular orbital Corner Moon medallion fill.
    pub moon_fill: Color,
    /// Upper stop of 2-stop circular glass gradient for Corner Moon medallions.
    pub moon_fill_top: Color,
    /// Lower stop of 2-stop circular glass gradient for Corner Moon medallions.
    pub moon_fill_bottom: Color,
    /// Subtle inner top specular sheen along Starfield glass cards and Corner Moon medallions.
    pub card_sheen: Color,
    /// Delicate dashed crescent tether linking circular Corner Moons along a corner arc.
    pub moon_tether: Color,
    /// Refined full-stage Lens obsidian-glass top/bottom fills.
    pub lens_stage_top: Color,
    pub lens_stage_bottom: Color,
    /// Delicate translucent loop region wash (`~0.08` alpha) in Waveform & Slice Lens.
    pub lens_loop_wash: Color,
    /// Soft vertical modulation sweep band inside 2D Bode & Spectrum Lens.
    pub lens_mod_band: Color,
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub name: &'static str,
    pub surface: SurfaceTokens,
    pub border: BorderTokens,
    pub text: TextTokens,
    pub accent: AccentTokens,
    pub badges: BadgeTokens,
    pub meter: MeterTokens,
    pub starfield: StarfieldTokens,
    pub tracks: [Color; 8],
    pub radii: RadiusTokens,
    pub glow: GlowTokens,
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
            starfield: StarfieldTokens {
                backdrop_dot: Color::hex(0x283A54).with_alpha(0.36),
                rank_guide_bg: Color::hex(0x111824).with_alpha(0.36),
                rank_header_text: Color::hex(0x6D7E94).with_alpha(0.72),
                score_horizon_bg: Color::hex(0x16141F).with_alpha(0.30),
                hero_halo: Color::hex(0x68DBCD).with_alpha(0.18),
                wire_dim: Color::hex(0x47628A).with_alpha(0.55),
                port_fill: Color::hex(0x060910),
                port_ring: Color::hex(0x4F6380),
                no_sample_pill: Color::hex(0xF5A642),
                glass_fill_top: Color::hex(0x0D1526).with_alpha(0.90),
                glass_fill_bottom: Color::hex(0x090F1D).with_alpha(0.92),
                glass_border: Color::hex(0x486898).with_alpha(0.42),
                glass_highlight: Color::hex(0x7A96BD).with_alpha(0.18),
                lens_scrim: Color::hex(0x04070E).with_alpha(0.72),
                tonnetz_edge: Color::hex(0xA78BFA).with_alpha(0.78),
                tonnetz_active: Color::hex(0xA78BFA),
                sky_void: Color::hex(0x060910),
                sky_horizon: Color::hex(0x0A1120),
                sky_vignette: Color::hex(0x162A4C).with_alpha(0.36),
                card_fill: Color::hex(0x0B1221).with_alpha(0.92),
                card_fill_top: Color::hex(0x131F36).with_alpha(0.93),
                card_fill_bottom: Color::hex(0x090F1C).with_alpha(0.95),
                hero_fill: Color::hex(0x0D1526).with_alpha(0.97),
                hero_fill_top: Color::hex(0x162540).with_alpha(0.97),
                hero_fill_bottom: Color::hex(0x0A1120).with_alpha(0.98),
                hero_plot_bg: Color::hex(0x070C17),
                action_tag_fill: Color::hex(0x18130A).with_alpha(0.94),
                moon_fill: Color::hex(0x0A101E).with_alpha(0.92),
                moon_fill_top: Color::hex(0x14213A).with_alpha(0.94),
                moon_fill_bottom: Color::hex(0x080D19).with_alpha(0.96),
                card_sheen: Color::hex(0x9EC2F0).with_alpha(0.22),
                moon_tether: Color::hex(0x6086C0).with_alpha(0.24),
                lens_stage_top: Color::hex(0x090E1B).with_alpha(0.90),
                lens_stage_bottom: Color::hex(0x070B14).with_alpha(0.92),
                lens_loop_wash: Color::hex(0x38BDF8).with_alpha(0.08),
                lens_mod_band: Color::hex(0xA78BFA).with_alpha(0.16),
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
            glow: GlowTokens {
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
            font: FontTokens::from_metrics(global_slug_atlas().metrics(false), 1.0),
        }
    }

    pub fn from_id(id: cadence_app::view::prelude::ThemeId) -> Self {
        use cadence_app::view::prelude::ThemeId;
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
        t.starfield = StarfieldTokens {
            backdrop_dot: Color::hex(0x2D2A52).with_alpha(0.42),
            rank_guide_bg: Color::hex(0x0D0F20).with_alpha(0.42),
            rank_header_text: Color::hex(0x7C84B5).with_alpha(0.75),
            score_horizon_bg: Color::hex(0x160E24).with_alpha(0.32),
            hero_halo: Color::hex(0x3DF5E6).with_alpha(0.22),
            wire_dim: Color::hex(0x403B6B).with_alpha(0.60),
            port_fill: Color::hex(0x05060C),
            port_ring: Color::hex(0x5A5690),
            no_sample_pill: Color::hex(0xFF9F43),
            glass_fill_top: Color::hex(0x101228).with_alpha(0.92),
            glass_fill_bottom: Color::hex(0x090A18).with_alpha(0.94),
            glass_border: Color::hex(0x474185).with_alpha(0.55),
            glass_highlight: Color::hex(0x7E78C9).with_alpha(0.22),
            lens_scrim: Color::hex(0x03030A).with_alpha(0.76),
            tonnetz_edge: Color::hex(0xFF5CE1).with_alpha(0.78),
            tonnetz_active: Color::hex(0x3DF5E6),
            sky_void: Color::hex(0x05060E),
            sky_horizon: Color::hex(0x090B1C),
            sky_vignette: Color::hex(0x1E1846).with_alpha(0.38),
            card_fill: Color::hex(0x0B0D1E).with_alpha(0.92),
            card_fill_top: Color::hex(0x151836).with_alpha(0.93),
            card_fill_bottom: Color::hex(0x080A18).with_alpha(0.95),
            hero_fill: Color::hex(0x0E1024).with_alpha(0.97),
            hero_fill_top: Color::hex(0x191C40).with_alpha(0.97),
            hero_fill_bottom: Color::hex(0x0A0C1E).with_alpha(0.98),
            hero_plot_bg: Color::hex(0x060712),
            action_tag_fill: Color::hex(0x1B140A).with_alpha(0.94),
            moon_fill: Color::hex(0x0A0B1B).with_alpha(0.92),
            moon_fill_top: Color::hex(0x161938).with_alpha(0.94),
            moon_fill_bottom: Color::hex(0x080917).with_alpha(0.96),
            card_sheen: Color::hex(0xA49EF0).with_alpha(0.24),
            moon_tether: Color::hex(0x635BA8).with_alpha(0.28),
            lens_stage_top: Color::hex(0x0A0B1A).with_alpha(0.92),
            lens_stage_bottom: Color::hex(0x060712).with_alpha(0.94),
            lens_loop_wash: Color::hex(0x3DF5E6).with_alpha(0.08),
            lens_mod_band: Color::hex(0xFF5CE1).with_alpha(0.16),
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
        t.starfield = StarfieldTokens {
            backdrop_dot: Color::hex(0xB4BFCE).with_alpha(0.48),
            rank_guide_bg: Color::hex(0xE2E7EF).with_alpha(0.55),
            rank_header_text: Color::hex(0x5A6A80).with_alpha(0.82),
            score_horizon_bg: Color::hex(0xE9E3E5).with_alpha(0.36),
            hero_halo: Color::hex(0x0E8B7E).with_alpha(0.16),
            wire_dim: Color::hex(0x8D9BB0).with_alpha(0.65),
            port_fill: Color::hex(0xF7F8FA),
            port_ring: Color::hex(0x8D9BB0),
            no_sample_pill: Color::hex(0xC2590A),
            glass_fill_top: Color::hex(0xFAFBFD).with_alpha(0.94),
            glass_fill_bottom: Color::hex(0xEFF2F7).with_alpha(0.96),
            glass_border: Color::hex(0xB6C0D0).with_alpha(0.88),
            glass_highlight: Color::hex(0xFFFFFF).with_alpha(0.72),
            lens_scrim: Color::hex(0x161D29).with_alpha(0.30),
            tonnetz_edge: Color::hex(0x7B42BC).with_alpha(0.78),
            tonnetz_active: Color::hex(0x7B42BC),
            sky_void: Color::hex(0xEAEFF5),
            sky_horizon: Color::hex(0xDFE6F0),
            sky_vignette: Color::hex(0xFFFFFF).with_alpha(0.58),
            card_fill: Color::hex(0xFFFFFF).with_alpha(0.94),
            card_fill_top: Color::hex(0xFFFFFF).with_alpha(0.96),
            card_fill_bottom: Color::hex(0xEDF2F9).with_alpha(0.97),
            hero_fill: Color::hex(0xFFFFFF).with_alpha(0.98),
            hero_fill_top: Color::hex(0xFFFFFF).with_alpha(0.99),
            hero_fill_bottom: Color::hex(0xEEF4FB).with_alpha(0.99),
            hero_plot_bg: Color::hex(0xF1F4F9),
            action_tag_fill: Color::hex(0xFFF6E6).with_alpha(0.96),
            moon_fill: Color::hex(0xFFFFFF).with_alpha(0.94),
            moon_fill_top: Color::hex(0xFFFFFF).with_alpha(0.96),
            moon_fill_bottom: Color::hex(0xECF1F9).with_alpha(0.97),
            card_sheen: Color::hex(0xFFFFFF).with_alpha(0.86),
            moon_tether: Color::hex(0x8D9BB0).with_alpha(0.38),
            lens_stage_top: Color::hex(0xFAFBFD).with_alpha(0.94),
            lens_stage_bottom: Color::hex(0xF2F5FA).with_alpha(0.96),
            lens_loop_wash: Color::hex(0x1D6FB8).with_alpha(0.08),
            lens_mod_band: Color::hex(0x7B42BC).with_alpha(0.14),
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
        t.glow = GlowTokens {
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

    /// Semantic accent color for each [`cadence_app::view::prelude::SignalKind`] domain (SPOT).
    pub fn domain_color(&self, domain: cadence_app::view::prelude::SignalKind) -> Color {
        use cadence_app::view::prelude::SignalKind;
        match domain {
            SignalKind::Score => self.badges.target_section,
            SignalKind::Events => self.accent.focus,
            SignalKind::Control => self.accent.modulation,
            SignalKind::Audio => self.accent.routing,
        }
    }

    /// Map a 7-bit hardware MIDI RGB LED triplet (`0..=127`) into a sRGB `Color`.
    pub fn hardware_led(&self, r: u8, g: u8, b: u8, alpha: f32) -> Color {
        let scale = |v: u8| ((u16::from(v.min(127)) * 255) / 127) as u8;
        Color::rgb(scale(r), scale(g), scale(b)).with_alpha(alpha)
    }

    /// Return a frame-calibrated theme copy carrying updated `skrifa`-derived [`FontTokens`]
    /// (reflecting the active [`cadence_app::view::prelude::FontFamily`] and `ui_scale`).
    pub fn with_font_tokens(&self, font: FontTokens) -> Self {
        let mut next = self.clone();
        next.font = font;
        next
    }

    /// Floating glass surface `(fill_top, fill_bottom, border)` scaled cleanly by `alpha_scale`.
    pub fn glass_surface(&self, alpha_scale: f32) -> (Color, Color, Color) {
        let a = if alpha_scale.is_finite() {
            alpha_scale.clamp(0.0, 1.0)
        } else {
            1.0
        };
        (
            self.dimmed(self.starfield.glass_fill_top, a),
            self.dimmed(self.starfield.glass_fill_bottom, a),
            self.dimmed(self.starfield.glass_border, a),
        )
    }

    /// Estimate character advance width in logical pixels for layout truncation.
    pub fn char_width(&self, font_size: f32) -> f32 {
        font_size * self.font.mono_advance_ratio
    }

    /// True when the active theme is a daylight/light polarity palette (`StudioLight`).
    #[inline]
    pub fn is_light(&self) -> bool {
        self.surface.canvas.luma() > LIGHT_THEME_LUMA_THRESHOLD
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
        if active {
            let bg = if self.is_light() {
                self.surface.elevated.mix(accent, 0.18)
            } else {
                self.surface.elevated.mix(accent, 0.28)
            };
            (bg, self.focus_ring(accent), self.text.primary)
        } else if self.is_light() {
            let bg = self.surface.elevated.mix(accent, 0.11);
            let border = self.surface.elevated.mix(accent, 0.56);
            let text = accent.scale_rgb(0.84);
            (bg, border, text)
        } else {
            let bg = self.surface.elevated.mix(accent, 0.15);
            let border = self.surface.elevated.mix(accent, 0.62);
            (bg, border, accent)
        }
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

    /// Polarity-aware `(fill_top, fill_bottom, border)` triplet for workspace node and hub cards.
    pub fn card_surface(
        &self,
        domain_accent: Color,
        is_hub: bool,
        is_focused: bool,
    ) -> (Color, Color, Color) {
        let fill_top = if is_hub {
            self.tint_surface(domain_accent, if is_focused { 0.48 } else { 0.32 })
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
        } else if is_hub {
            self.subtle_border(domain_accent)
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

    /// Polarity-calibrated modal/halo backdrop scrim scaled by `strength` (`0.0..=1.0`).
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

    /// Translucent overlay surface backdrop (`opacity` in `0.0..=1.0`) for floating HUDs and halos.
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

    /// Polarity-aware `(fill_top, fill_bottom, border, bevel, text)` styling for `SafeTag` keycaps.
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::prelude::SignalKind;

    fn relative_luminance(c: Color) -> f32 {
        let [r, g, b, _] = c.to_linear();
        REC709_LUMA_WEIGHTS[0] * r + REC709_LUMA_WEIGHTS[1] * g + REC709_LUMA_WEIGHTS[2] * b
    }

    fn contrast_ratio(a: Color, b: Color) -> f32 {
        const WCAG_LUMINANCE_OFFSET: f32 = 0.05;
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + WCAG_LUMINANCE_OFFSET) / (lo + WCAG_LUMINANCE_OFFSET)
    }

    fn color_distance(a: Color, b: Color) -> f32 {
        let dr = (a.r as f32 - b.r as f32) / 255.0;
        let dg = (a.g as f32 - b.g as f32) / 255.0;
        let db = (a.b as f32 - b.b as f32) / 255.0;
        (dr * dr + dg * dg + db * db).sqrt()
    }

    #[test]
    fn theme_tokens_expose_distinct_focus_overlay_jam_and_domain_accents() {
        let domains = [
            SignalKind::Score,
            SignalKind::Events,
            SignalKind::Control,
            SignalKind::Audio,
        ];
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
            for (i, &dom) in domains.iter().enumerate() {
                let col = theme.domain_color(dom);
                let d_bg = color_distance(col, theme.surface.recessed);
                assert!(
                    d_bg > 0.25,
                    "{name}: SignalKind::{dom:?} color too close to recessed surface ({d_bg:.3})"
                );
                for &other in &domains[i + 1..] {
                    let d_pair = color_distance(col, theme.domain_color(other));
                    assert!(
                        d_pair > 0.14,
                        "{name}: SignalKind::{dom:?} vs {other:?} too close ({d_pair:.3})"
                    );
                }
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
                // Active and passive pills maintain clean text-on-background contrast.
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

                // Card surfaces keep primary text clearly readable on hub and focused cards.
                for (is_hub, is_focused) in
                    [(false, false), (false, true), (true, false), (true, true)]
                {
                    let (top, bot, _border) = theme.card_surface(accent, is_hub, is_focused);
                    assert!(
                        contrast_ratio(theme.text.primary, top) >= 4.5,
                        "{name}: card top contrast too low (hub={is_hub}, focused={is_focused})"
                    );
                    assert!(
                        contrast_ratio(theme.text.primary, bot) >= 4.5,
                        "{name}: card bottom contrast too low (hub={is_hub}, focused={is_focused})"
                    );
                }

                // Tinted surfaces stay finite and distinct from raw accent.
                let tinted = theme.tint_surface(accent, 0.5);
                assert!(contrast_ratio(theme.text.primary, tinted) >= 4.5);
            }

            // Row colors across all 4 (selected, focused) states.
            for (sel, foc) in [(false, false), (false, true), (true, false), (true, true)] {
                let (bg, _border, text) = theme.row_colors(sel, foc);
                assert!(
                    contrast_ratio(text, bg) >= 4.0,
                    "{name}: row_colors({sel}, {foc}) contrast too low"
                );
            }

            // Scrim scaling & grid line distinction.
            assert_eq!(theme.scrim(0.0).a, 0.0);
            assert!((theme.scrim(1.0).a - theme.surface.overlay_scrim.a).abs() < 1e-6);
            assert!(theme.scrim(0.45).a < theme.scrim(1.0).a);
            assert_ne!(theme.grid_line(true), theme.grid_line(false));

            // Starfield & Glass tokens maintain legible text contrast on floating glass surfaces.
            let (glass_top, glass_bot, glass_border) = theme.glass_surface(1.0);
            assert!(contrast_ratio(theme.text.primary, glass_top) >= 4.5);
            assert!(contrast_ratio(theme.text.primary, glass_bot) >= 4.5);
            assert_ne!(glass_top, glass_border);
            assert_ne!(
                theme.starfield.card_fill_top,
                theme.starfield.card_fill_bottom
            );
            assert_ne!(
                theme.starfield.hero_fill_top,
                theme.starfield.hero_fill_bottom
            );
            assert_ne!(
                theme.starfield.moon_fill_top,
                theme.starfield.moon_fill_bottom
            );
            assert!(contrast_ratio(theme.text.primary, theme.starfield.card_fill_top) >= 4.5);
            assert!(contrast_ratio(theme.text.primary, theme.starfield.card_fill_bottom) >= 4.5);
            assert!(contrast_ratio(theme.text.primary, theme.starfield.hero_fill_top) >= 4.5);
            assert!(contrast_ratio(theme.text.primary, theme.starfield.hero_fill_bottom) >= 4.5);
            assert!(contrast_ratio(theme.text.primary, theme.starfield.moon_fill_top) >= 4.5);
            assert!(contrast_ratio(theme.text.primary, theme.starfield.moon_fill_bottom) >= 4.5);
            assert!(theme.starfield.lens_scrim.a > 0.2);
            assert!(color_distance(theme.starfield.no_sample_pill, theme.surface.recessed) > 0.25);
        }
    }
}
