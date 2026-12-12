//! Both renderer suites use the same adapter and capture policy.
use cadence_gui::headless::{save_rgba8_png, HeadlessGpu};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const DUMP_ENV: &str = "CADENCE_DUMP_GPU_DIR";

pub fn new_gpu(width: u32, height: u32) -> Option<HeadlessGpu> {
    static UNAVAILABLE: OnceLock<String> = OnceLock::new();
    let error = if let Some(error) = UNAVAILABLE.get() {
        error
    } else {
        match HeadlessGpu::new(width, height) {
            Ok(gpu) => return Some(gpu),
            Err(error) => UNAVAILABLE.get_or_init(|| format!("{error:#}")),
        }
    };
    assert!(
        std::env::var_os(DUMP_ENV).is_none(),
        "{DUMP_ENV} requires a working GPU adapter. {error}"
    );
    eprintln!("Skipping GPU render. {error}");
    None
}

pub fn maybe_save_png(name: &str, width: u32, height: u32, rgba: &[u8]) {
    if let Some(dir) = std::env::var_os(DUMP_ENV) {
        let base = PathBuf::from(dir);
        let root = if base.is_relative() {
            repo_root().join(base)
        } else {
            base
        };
        let path = root.join(name);
        save_rgba8_png(&path, width, height, rgba)
            .unwrap_or_else(|e| panic!("saving {name}: {e:#}"));
    }
}

/// Resolve the repository root from `crates/gui`.
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}
