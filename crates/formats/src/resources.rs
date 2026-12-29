//! Resolve the installed data tree once per discovery operation. A package owns
//! its whole tree, so missing content never leaks in from the build checkout.
use std::path::{Path, PathBuf};

/// Parent of `presets`, `controllers`, `factory-samples` and `examples` for this executable.
pub fn bundled_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    resolve(
        exe.as_deref(),
        option_env!("CADENCE_WORKSPACE_DIR").map(Path::new),
    )
}

fn resolve(exe: Option<&Path>, workspace: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = exe.and_then(Path::parent) {
        if let Some(parent) = dir.parent() {
            if dir.ends_with("Contents/MacOS") {
                return Some(parent.join("Resources"));
            }
            if dir.ends_with("bin") {
                let data = parent.join("share/cadence");
                if data.is_dir() {
                    return Some(data);
                }
            }
        }
        // Cargo also creates an examples directory containing compiled binaries.
        if dir.join("presets").is_dir()
            || dir.join("factory-samples").is_dir()
            || dir.join("examples/afterglow/project.json").is_file()
        {
            return Some(dir.to_path_buf());
        }
    }
    workspace.filter(|dir| dir.is_dir()).map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn installed_trees_take_precedence_over_the_build_workspace() {
        let temp = tempfile::tempdir().unwrap();
        let build = temp.path().join("source");
        fs::create_dir_all(build.join("presets")).unwrap();
        for (executable, data) in [
            (
                "Cadence.app/Contents/MacOS/cadence",
                "Cadence.app/Contents/Resources",
            ),
            ("prefix/bin/cadence", "prefix/share/cadence"),
            ("portable/cadence", "portable"),
        ] {
            let data = temp.path().join(data);
            fs::create_dir_all(data.join("presets")).unwrap();
            let exe = temp.path().join(executable);
            assert_eq!(resolve(Some(&exe), Some(&build)), Some(data));
        }
    }

    #[test]
    fn compiled_examples_are_not_a_data_tree() {
        let temp = tempfile::tempdir().unwrap();
        let bin = temp.path().join("target/release");
        fs::create_dir_all(bin.join("examples")).unwrap();
        let exe = bin.join("cadence");
        assert_eq!(resolve(Some(&exe), None), None);
        assert_eq!(
            resolve(Some(&exe), Some(temp.path())),
            Some(temp.path().to_path_buf())
        );
    }
}
