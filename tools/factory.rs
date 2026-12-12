//! Reproduce the factory kits in isolation and inspect or publish their derived files.
use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use std::path::{Path, PathBuf};

#[path = "factory/catalog.rs"]
mod catalog;
#[path = "factory/render.rs"]
mod render;

#[path = "factory/recipes.rs"]
mod recipes;
use recipes::{Recipe, SAMPLE_RATE};

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    /// Report missing, changed and unexpected generated files without writing them.
    Check,
    /// Replace generated files only after staging and verifying all selected kits.
    Rebuild,
}

#[derive(Parser)]
#[command(about)]
struct Args {
    mode: Mode,
    /// A tree containing factory-sources/<kit>/project.json.
    #[arg(long, default_value = env!("CARGO_MANIFEST_DIR"))]
    root: PathBuf,
    /// Restrict both source discovery and generated files to one recipe.
    #[arg(long)]
    kit: Option<String>,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let selected = recipes::select(args.kit.as_deref())?;
    let root = args
        .root
        .canonicalize()
        .with_context(|| format!("Opening {}", args.root.display()))?;
    run(&root, selected, args.mode)
}

fn run(root: &Path, selected: &[Recipe], mode: Mode) -> Result<()> {
    let stage = tempfile::tempdir()?;
    let mut outputs = Vec::new();
    for recipe in selected {
        let kit = recipe
            .render_twice(root, stage.path())
            .with_context(|| format!("Rendering {}", recipe.source().display()))?;
        outputs.push((*recipe, kit));
    }
    catalog::Catalog::finish(root, &outputs, mode)
}
