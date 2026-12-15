//! The material of a song: nodes that yield notes, rhythms and curves, written out or
//! made from one another. A node belongs to no lane; lanes and sections place it.

pub mod groove;
pub mod kind;
pub mod node;
pub mod nodes;
pub(crate) mod replacements;
pub mod transform;
