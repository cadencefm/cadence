//! Widgets: the parts lenses are built from.
//!
//! A widget is one name in three places. `cadence-view` holds what it shows and where
//! it was drawn, `cadence-scene` draws it, and its module here holds its state, answers
//! input aimed at it and says what it shows. A lens composes widgets and offers each
//! event to them first.

pub mod control;
