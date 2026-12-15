//! What the screen shows and what was done to it, as plain data.
//!
//! A frame says what is shown and how it is arranged, without a coordinate or a
//! colour. Input says what a window, a client or a test did. The hit map says what is
//! where once a frame has been laid out. Whatever draws depends on this crate and on
//! nothing above it, so nothing that draws can name a session.
//!
//! # Adding a kind of leaf
//!
//! Add what it shows to [`leaf`], its variant to [`layout::Leaf`] with a builder beside
//! the others, and what pointing at it means to [`hit::Target`] if it can be pointed
//! at. The compiler then asks the scene for its size and its painter.

pub mod frame;
pub mod hit;
pub mod input;
pub mod layout;
pub mod leaf;
pub mod score;
