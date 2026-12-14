//! Stand-ins for the authored project. The real definitions exist today in
//! `cadence-core`; this sketch needs only their names.

use std::path::Path;

pub mod material;

pub struct Project;

impl Project {
    pub fn has_placement(&self, _placement: PlacementId) -> bool {
        true
    }
    pub fn has_rack(&self, _rack: RackId) -> bool {
        true
    }
    pub fn racks(&self) -> Vec<RackId> {
        Vec::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlacementId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RackId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParamRef {
    Tempo,
    RackGain(RackId),
}

/// One primitive change to a project.
#[derive(Clone, Debug)]
pub enum Edit {
    MovePlacement {
        placement: PlacementId,
        start_step: u32,
    },
    SetParam {
        param: ParamRef,
        normalized: f32,
    },
    LoadPreset {
        rack: RackId,
        preset: u32,
    },
}

/// Which occurrence of shared material a change addresses: the source
/// definition, or the copy heard at one visit.
#[derive(Clone, Copy, Debug)]
pub enum Scope {
    Source,
    Visit(PlacementId),
}

/// Why a project refused an edit.
#[derive(Debug)]
pub struct Invalid;

#[derive(Debug)]
pub struct StoreError;

/// Where projects are kept. The interface sits beside the value it stores;
/// `cadence-store` implements it over the filesystem and tests implement it
/// in memory.
pub trait ProjectStore {
    fn load(&self, path: &Path) -> Result<Project, StoreError>;
    fn save(&self, path: &Path, project: &Project) -> Result<(), StoreError>;
}
