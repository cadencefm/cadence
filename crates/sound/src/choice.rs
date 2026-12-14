//! Closed sets of named choices: their slugs, labels and the spellings accepted for them.
use anyhow::Context;
use anyhow::Result;

/// Normalize a user-entered choice or parameter token for case- and separator-insensitive matching.
pub fn normalize_choice_token(input: &str) -> String {
    input
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '-', '/'], "_")
}

/// Shared contract for closed discrete choice enums (filter modes, drive circuits,
/// oscillator waveforms, routing topologies, UI tabs, etc.) with canonical slugs,
/// human-readable labels, clamping index conversion, case-insensitive parsing,
/// and wrapping cycle navigation.
pub trait ChoiceEnum: Copy + Eq + Sized + 'static {
    const ALL: &'static [Self];

    fn slug(self) -> &'static str;
    fn label(self) -> &'static str;

    #[inline]
    fn to_index(self) -> usize {
        Self::ALL.iter().position(|&v| v == self).unwrap_or(0)
    }

    #[inline]
    fn from_index(index: usize) -> Self {
        Self::ALL[index.min(Self::ALL.len() - 1)]
    }

    fn parse(s: &str) -> Option<Self>;

    #[inline]
    fn cycle(self, delta: i32) -> Self {
        let len = Self::ALL.len() as isize;
        let idx = self.to_index() as isize;
        Self::ALL[(idx + delta as isize).rem_euclid(len) as usize]
    }
}

/// Define a closed `#[repr(u8)]` choice enum with
/// a [`crate::choice::ChoiceEnum`] implementation and idiomatic inherent methods
/// (`ALL`, `slug`, `label`, `to_index`, `from_index`, `parse`, `cycle`).
///
/// Use `enum Name { ... }` for `pub const ALL: &'static [Self]`, or
/// `enum Name [array] { ... }` for a fixed-size `pub const ALL: [Self; N]` array.
#[macro_export]
macro_rules! define_choice_enum {
    // Internal helper: emit the enum declaration itself.
    (@enum
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$var_meta:meta])*
                $variant:ident
            ),+
        }
    ) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        $(#[$enum_meta])*
        $vis enum $name {
            $(
                $(#[$var_meta])*
                $variant,
            )+
        }
    };

    // Internal helper: emit inherent convenience wrappers delegating to `ChoiceEnum`.
    (@inherent) => {
        #[inline]
        pub fn slug(self) -> &'static str {
            <Self as $crate::choice::ChoiceEnum>::slug(self)
        }

        #[inline]
        pub fn label(self) -> &'static str {
            <Self as $crate::choice::ChoiceEnum>::label(self)
        }

        #[inline]
        pub fn to_index(self) -> usize {
            <Self as $crate::choice::ChoiceEnum>::to_index(self)
        }

        #[inline]
        pub fn from_index(index: usize) -> Self {
            <Self as $crate::choice::ChoiceEnum>::from_index(index)
        }

        pub fn parse(input: &str) -> Option<Self> {
            <Self as $crate::choice::ChoiceEnum>::parse(input)
        }

        #[inline]
        pub fn cycle(self, delta: i32) -> Self {
            <Self as $crate::choice::ChoiceEnum>::cycle(self, delta)
        }
    };

    // Internal helper: emit `ChoiceEnum` trait method bodies.
    (@trait_body {
        $(
            $variant:ident => ($slug:literal, $label:literal, [ $($alias:literal),* ])
        ),+
    }) => {
        #[inline]
        fn slug(self) -> &'static str {
            match self {
                $( Self::$variant => $slug, )+
            }
        }

        #[inline]
        fn label(self) -> &'static str {
            match self {
                $( Self::$variant => $label, )+
            }
        }

        #[inline]
        fn to_index(self) -> usize {
            self as usize
        }

        fn parse(input: &str) -> Option<Self> {
            let key = $crate::choice::normalize_choice_token(input);
            match key.as_str() {
                $(
                    $slug $( | $alias )* => Some(Self::$variant),
                )+
                _ => <Self as $crate::choice::ChoiceEnum>::ALL
                    .iter()
                    .copied()
                    .find(|v| $crate::choice::normalize_choice_token(v.label()) == key),
            }
        }
    };

    // Fixed-size array form: `pub const ALL: [Self; N]`.
    (
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident [array] {
            $(
                $(#[$var_meta:meta])*
                $variant:ident => ($slug:literal, $label:literal $(, [ $($alias:literal),* $(,)? ])? )
            ),+ $(,)?
        }
    ) => {
        $crate::define_choice_enum! {
            @enum
            $(#[$enum_meta])*
            $vis enum $name {
                $(
                    $(#[$var_meta])*
                    $variant
                ),+
            }
        }

        impl $name {
            pub const ALL: [Self; [ $( Self::$variant ),+ ].len()] = [ $( Self::$variant ),+ ];
            $crate::define_choice_enum!(@inherent);
        }

        impl $crate::choice::ChoiceEnum for $name {
            const ALL: &'static [Self] = &Self::ALL;
            $crate::define_choice_enum! {
                @trait_body {
                    $(
                        $variant => ($slug, $label, [ $( $($alias),* )? ])
                    ),+
                }
            }
        }
    };

    // Default slice form: `pub const ALL: &'static [Self]`.
    (
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$var_meta:meta])*
                $variant:ident => ($slug:literal, $label:literal $(, [ $($alias:literal),* $(,)? ])? )
            ),+ $(,)?
        }
    ) => {
        $crate::define_choice_enum! {
            @enum
            $(#[$enum_meta])*
            $vis enum $name {
                $(
                    $(#[$var_meta])*
                    $variant
                ),+
            }
        }

        impl $name {
            pub const ALL: &'static [Self] = &[ $( Self::$variant ),+ ];
            $crate::define_choice_enum!(@inherent);
        }

        impl $crate::choice::ChoiceEnum for $name {
            const ALL: &'static [Self] = Self::ALL;
            $crate::define_choice_enum! {
                @trait_body {
                    $(
                        $variant => ($slug, $label, [ $( $($alias),* )? ])
                    ),+
                }
            }
        }
    };
}

/// Format a numeric choice index as the matching [`ChoiceEnum`] variant label.
#[inline]
pub(crate) fn format_choice_index<T: ChoiceEnum>(value: f32) -> &'static str {
    T::from_index(value.round().max(0.0) as usize).label()
}

/// Parse a [`ChoiceEnum`] token into its `f32` discriminant index.
#[inline]
pub(crate) fn parse_choice_index<T: ChoiceEnum>(raw: &str, err: &'static str) -> Result<f32> {
    T::parse(raw).map(|m| m.to_index() as f32).context(err)
}

/// Names a closed set of modes that another crate defines. Every member must
/// be named, so a mode added there does not compile here until it has a name.
#[macro_export]
macro_rules! describe_choice {
    (
        $name:path {
            $(
                $variant:ident => ($slug:literal, $label:literal $(, [ $($alias:literal),* $(,)? ])? )
            ),+ $(,)?
        }
    ) => {
        impl $crate::choice::ChoiceEnum for $name {
            const ALL: &'static [Self] = &<$name>::ALL;
            $crate::define_choice_enum! {
                @trait_body {
                    $(
                        $variant => ($slug, $label, [ $( $($alias),* )? ])
                    ),+
                }
            }
        }
    };
}
