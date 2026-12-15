//! How values are written and read: what a parameter's value may be, its
//! units, named choices and note names.
//!
//! Nothing here knows what a rack or a project is. The signal crate's modes
//! are given their names here, because a name is not signal math.
//!
//! The audio thread reads specifications and names, so nothing here stops the
//! program as it runs. A constructor that refuses its arguments by stopping is a
//! `const fn` for a constant, where it stops the build instead; what is known only
//! as the program runs has a constructor that cannot be refused or one that hands
//! back an error.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unimplemented,
        clippy::unreachable
    )
)]

pub mod choice;
mod modes;
pub mod name;
pub mod note;
pub mod spec;
pub mod unit;
