//! Closed sets of named choices: their slugs, labels and the spellings accepted for them.

/// Text as a choice, a parameter or a name is compared with another: trimmed, in small
/// letters, and with each space, hyphen and slash in it an underscore, one for one, so
/// `Low Tom` and `low-tom` are both `low_tom` while `low  tom` is `low__tom`. Text that
/// is nothing but spaces, hyphens, slashes and underscores is blank.
///
/// Letters are lowered as the standard library lowers them (`str::to_lowercase`), with
/// no language's rules, and a final sigma reads as any other sigma, so `ΟΔΟΣ` is `οδοσ`.
/// Nothing else is folded: `ß` is not `ss`, a letter composed is not the same letter
/// decomposed, a full-width letter is not its narrow form, a ligature is not its
/// letters, and the Turkish dotted and dotless i are lowered as in any other language.
pub fn normalize_choice_token(input: &str) -> String {
    let folded: String = input
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            ' ' | '-' | '/' => '_',
            'ς' => 'σ',
            c => c,
        })
        .collect();
    if folded.chars().all(|c| c == '_') {
        String::new()
    } else {
        folded
    }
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

    /// The choice kept under exactly this name: its own, not its label and not
    /// another spelling someone may type for it.
    fn kept_as(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|choice| choice.slug() == name)
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    crate::define_choice_enum! {
        enum Pad {
            Kick => ("kick", "Kick"),
            LowTom => ("low_tom", "Low Tom", ["lt"]),
            Clap => ("clap", "Clap"),
        }
    }

    #[test]
    fn a_choice_has_its_slug_its_label_and_its_number_and_cycles_round() {
        assert_eq!(
            (Pad::LowTom.slug(), Pad::LowTom.label()),
            ("low_tom", "Low Tom")
        );
        assert_eq!(Pad::Clap.to_index(), 2);
        assert_eq!(Pad::from_index(1), Pad::LowTom);
        // A number past the last is the last.
        assert_eq!(Pad::from_index(7), Pad::Clap);
        // Cycling wraps round either way.
        assert_eq!(Pad::Clap.cycle(1), Pad::Kick);
        assert_eq!(Pad::Kick.cycle(-1), Pad::Clap);
        assert_eq!(Pad::Kick.cycle(5), Pad::Clap);
        // A choice is kept under its slug alone.
        assert_eq!(Pad::kept_as("low_tom"), Some(Pad::LowTom));
        assert_eq!(Pad::kept_as("Low Tom"), None);
    }

    #[test]
    fn a_choice_is_read_from_its_slug_its_label_or_another_spelling_in_capitals_or_small_letters() {
        assert_eq!(Pad::parse("kick"), Some(Pad::Kick));
        assert_eq!(Pad::parse("  KICK "), Some(Pad::Kick));
        assert_eq!(Pad::parse("Low Tom"), Some(Pad::LowTom));
        assert_eq!(Pad::parse("low-tom"), Some(Pad::LowTom));
        assert_eq!(Pad::parse("LOW/TOM"), Some(Pad::LowTom));
        assert_eq!(Pad::parse("LT"), Some(Pad::LowTom));
        // A capital outside the plain Latin letters is lowered too, so the Kelvin sign
        // reads as the k it lowers to.
        assert_eq!(Pad::parse("\u{212a}ick"), Some(Pad::Kick));
        // Text of nothing but marks between words reads as no choice.
        assert_eq!(Pad::parse("-"), None);
        assert_eq!(Pad::parse(""), None);
        assert_eq!(Pad::parse("snare"), None);
    }

    #[test]
    fn text_is_folded_to_small_letters_with_each_mark_between_words_an_underscore() {
        assert_eq!(normalize_choice_token(" Low Tom "), "low_tom");
        assert_eq!(normalize_choice_token("Low-Tom/2"), "low_tom_2");
        // Each mark is an underscore of its own: a run of them is not one.
        assert_eq!(normalize_choice_token("low  tom"), "low__tom");
        assert_eq!(normalize_choice_token("low - tom"), "low___tom");
        assert_eq!(normalize_choice_token("ÖLBERG"), "ölberg");
        assert_eq!(normalize_choice_token("ΟΔΟΣ"), "οδοσ");
        assert_eq!(normalize_choice_token("- / _"), "");
    }
}
