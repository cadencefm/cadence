//! The faces text is set in.
//!
//! Both families are monospaced, so figures line up in columns whatever they say.

/// A family of faces the editor is set in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Family {
    #[default]
    IntelOne,
    JetBrains,
}

/// A weight of a family.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Face {
    #[default]
    Regular,
    Bold,
}

/// The font file of a face, as OpenType.
pub const fn font(family: Family, face: Face) -> &'static [u8] {
    match (family, face) {
        (Family::IntelOne, Face::Regular) => {
            include_bytes!("../assets/fonts/IntelOneMono-Regular.ttf")
        }
        (Family::IntelOne, Face::Bold) => include_bytes!("../assets/fonts/IntelOneMono-Bold.ttf"),
        (Family::JetBrains, Face::Regular) => {
            include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")
        }
        (Family::JetBrains, Face::Bold) => include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
    }
}
