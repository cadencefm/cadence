//! Widgets: the parts every lens is built from. A widget has the same name
//! in three layers. `cadence-view` holds what it shows and where it was
//! drawn, `cadence-scene` draws it, and this module answers input aimed at
//! it. A lens composes widgets and offers each event to them first.

pub mod control;
