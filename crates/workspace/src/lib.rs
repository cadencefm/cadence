//! The editor without a screen: tiles and the lenses in them, overlays, the shared
//! selection, the command catalog and every word the user reads.
//!
//! A [`Workspace`] exists in every mode. Headless means only that nothing draws it.
//!
//! Input is offered to a chain of responders ([`responder`]). Each consumes an event or
//! passes it on, and one that accepts it acts on the session through the capabilities
//! it named. Nothing is sent back up.
//!
//! # Adding to the editor
//!
//! - **A lens.** A module under [`lenses`] with a type that implements
//!   [`responder::Responder`] and [`lens::Lens`], an [`authority!`] line naming what it
//!   may do to the session, and its arm in `lens::open`. Its state is private to its
//!   module, so no other lens and nothing that draws can reach it.
//! - **An overlay.** The same under [`overlays`], implementing [`overlay::Overlay`].
//! - **A widget.** A module under [`widgets`] holding what several lenses would
//!   otherwise each write: its state, how it answers input, and a view function.
//! - **A command.** One line of the table in [`command`]. Whichever responder
//!   understands it consumes it; the keys, the palette and the control protocol read
//!   the same table.
//! - **Wording.** Everything the user reads is said through [`status::Status`] or a
//!   view function here. A crate below this one returns a value saying what happened.

mod chrome;
pub mod command;
pub mod event;
pub mod lens;
pub mod lenses;
pub mod overlay;
pub mod overlays;
pub mod responder;
pub mod status;
pub mod widgets;
mod workspace;

pub use workspace::{Flow, Workspace};
