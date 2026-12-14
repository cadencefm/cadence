//! What the mixer's parts are called on screen: a parameter where it sits, what a link
//! moves, a kind's badge, and what a new modulator is named.

impl MixerParam {
    pub fn label(self) -> String {
        match self {
            Self::Strip { strip, param } => format!("{strip} {}", param.label()),
            Self::Send { rack, target } => format!("rack:{rack} send → rack:{target}"),
            Self::Effect { device, param } => format!("device:{device} {}", param.label()),
            Self::Modulator {
                strip,
                modulator,
                param,
            } => format!("{strip} mod:{modulator} {}", param.label()),
            Self::ModLink { strip, link } => format!("{strip} mod-link:{link} depth"),
        }
    }
}

impl CompiledMixerTarget {
    pub fn label(self) -> String {
        match self {
            Self::Param(target) => target.label(),
            Self::GainScale { strip } => format!("{strip} Level Shape"),
        }
    }
}

impl ModTarget {
    pub fn label(self) -> String {
        match self {
            Self::Strip { param } => format!("Out · {}", param.label()),
            Self::Send { target } => format!("Send → rack:{target}"),
            Self::Effect { device, param } => format!("FX #{device} · {}", param.label()),
        }
    }
}

impl ModKindTag {
    #[inline]
    pub const fn default_name(self) -> &'static str {
        match self {
            Self::Lfo => "LFO",
            Self::Env => "Env",
        }
    }
}

impl EffectKindTag {
    /// Short 2–3 character badge for compact UI nodes (e.g. Signal Graph).
    pub fn short_tag(self) -> &'static str {
        match self {
            Self::Delay => "DLY",
            Self::Reverb => "RVB",
            Self::Eq => "EQ",
            Self::Chorus => "CHR",
            Self::Drive => "DRV",
            Self::Filter => "FLT",
            Self::Compressor => "CMP",
            Self::Limiter => "LIM",
        }
    }
}
