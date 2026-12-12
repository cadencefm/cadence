//! On-disk JSON persistence for persisted user preferences (`config.json`).

use crate::dto::config::UserConfigDto;
use anyhow::{Context, Result};
use cadence_core::config::{UserConfig, UserConfigLoad};
use cadence_core::store::{read_bounded, write_atomic};
use std::path::{Path, PathBuf};

/// Maximum persisted `config.json` byte size (256 KiB).
pub const MAX_CONFIG_BYTES: u64 = 256 * 1024;

/// Resolve the standard config path, honoring `CADENCE_CONFIG_PATH` for tests and custom setups.
pub fn default_path() -> PathBuf {
    if let Ok(override_path) = std::env::var("CADENCE_CONFIG_PATH") {
        if !override_path.trim().is_empty() {
            return PathBuf::from(override_path);
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("cadence/config.json");
        }
    }
    if let Some(home) = cadence_core::store::home_dir() {
        #[cfg(target_os = "macos")]
        {
            return home.join("Library/Application Support/cadence/config.json");
        }
        #[cfg(not(target_os = "macos"))]
        {
            return home.join(".config/cadence/config.json");
        }
    }
    PathBuf::from("cadence.config.json")
}

/// Parent directory of [`default_path()`] (e.g. `~/.config/cadence` or
/// `~/Library/Application Support/cadence`), used for user `presets/` discovery.
pub fn default_config_dir() -> Option<PathBuf> {
    let path = default_path();
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

/// Parse and validate a [`UserConfig`] from JSON bytes.
pub fn parse_user_config_json(bytes: &[u8]) -> Result<UserConfig> {
    let dto: UserConfigDto = serde_json::from_slice(bytes).context("Parsing UserConfig JSON")?;
    let cfg = UserConfig::from(dto);
    cfg.validate()?;
    Ok(cfg)
}

/// Validate and serialize a [`UserConfig`] to pretty JSON bytes with trailing newline.
pub fn write_user_config_json(config: &UserConfig) -> Result<Vec<u8>> {
    config.validate()?;
    let dto = UserConfigDto::from(config);
    let mut bytes = serde_json::to_vec_pretty(&dto).context("Serializing UserConfig")?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Read, parse, and validate a [`UserConfig`] from `path`.
pub fn load_user_config_from(path: &Path) -> Result<UserConfig> {
    let bytes = read_bounded(path, MAX_CONFIG_BYTES)
        .with_context(|| format!("Reading config {}", path.display()))?;
    parse_user_config_json(&bytes).with_context(|| format!("Parsing config {}", path.display()))
}

/// Load user config from `path`, falling back to `UserConfig::default()` with a diagnostic
/// warning when an existing file cannot be read, parsed, or validated (leaving disk untouched).
pub fn load_user_config_from_diagnostic(path: &Path) -> UserConfigLoad {
    match std::fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => UserConfigLoad {
            config: UserConfig::default(),
            warning: None,
            corrupt_on_disk: false,
        },
        _ => match load_user_config_from(path) {
            Ok(config) => UserConfigLoad {
                config,
                warning: None,
                corrupt_on_disk: false,
            },
            Err(err) => UserConfigLoad {
                config: UserConfig::default(),
                warning: Some(format!(
                    "Config {} could not be loaded ({err:#}); using defaults without overwriting file",
                    path.display()
                )),
                corrupt_on_disk: true,
            },
        },
    }
}

/// Load user config from `default_path()`, returning defaults plus diagnostics
/// whenever an existing `config.json` fails to load so hosts never silently overwrite it.
pub fn load_user_config_default_diagnostic() -> UserConfigLoad {
    load_user_config_from_diagnostic(&default_path())
}

/// Load user config from `default_path()`, falling back cleanly to defaults if absent.
pub fn load_user_config_default() -> UserConfig {
    load_user_config_default_diagnostic().config
}

/// Validate and atomically save `config` to `path`.
pub fn save_user_config_to(path: &Path, config: &UserConfig) -> Result<()> {
    let bytes = write_user_config_json(config)?;
    write_atomic(path, MAX_CONFIG_BYTES, |buf| {
        buf.extend_from_slice(&bytes);
        Ok(())
    })?;
    Ok(())
}

/// Validate and atomically save `config` to `default_path()`.
pub fn save_user_config_default(config: &UserConfig) -> Result<PathBuf> {
    let path = default_path();
    save_user_config_to(&path, config)?;
    Ok(path)
}
