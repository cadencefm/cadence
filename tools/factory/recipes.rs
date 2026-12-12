//! Shared inputs for kit generation and audition. The trim affects assembled kits only.
#[derive(Clone, Copy)]
pub(crate) struct Recipe {
    pub(crate) slug: &'static str,
    pub(crate) name: &'static str,
    pub(crate) trim_db: f32,
}

impl Recipe {
    pub(crate) fn preset_ids(self) -> [String; 2] {
        [self.slug.to_owned(), format!("{}-synth", self.slug)]
    }
}

pub(crate) const SAMPLE_RATE: u32 = 48_000;
pub(crate) const KITS: &[Recipe] = &[
    Recipe {
        slug: "tr-808",
        name: "TR-808",
        trim_db: -6.0,
    },
    Recipe {
        slug: "tr-909",
        name: "TR-909",
        trim_db: -6.0,
    },
    Recipe {
        slug: "edm-kit",
        name: "EDM Kit",
        trim_db: -6.5,
    },
];

/// Restrict generation or comparison to one kit in a musician's own project tree.
pub(crate) fn select(kit: Option<&str>) -> anyhow::Result<&'static [Recipe]> {
    let Some(slug) = kit else { return Ok(KITS) };
    KITS.iter()
        .find(|r| r.slug == slug)
        .map(std::slice::from_ref)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Unknown kit '{slug}'. Choose one of {}",
                KITS.iter().map(|r| r.slug).collect::<Vec<_>>().join(", ")
            )
        })
}
