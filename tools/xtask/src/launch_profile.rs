//! The optimization policy for the everyday `cargo xtask` launch build.
//!
//! A fully unoptimized dependency set makes the terminal engine, the
//! renderer and the font stack run many times slower than a release build, so
//! a developer launching from source would judge the product by a
//! build that nobody ships. The policy below keeps a launch build quick to
//! compile and fast enough to use. It is passed to Cargo as `--config`
//! overrides for the one invocation, so `cargo check`, `cargo test` and the CI
//! gates keep their build times and cache keys.

use super::{metadata, run, TaskResult};
use serde_json::Value;
use std::env;

/// Environment override for the optimization level of the everyday launch
/// build. `0` restores the fastest-to-compile fully unoptimized build.
pub(crate) const LAUNCH_OPT_LEVEL_ENV: &str = "AUTOMEXIA_LAUNCH_OPT_LEVEL";
const DEFAULT_LAUNCH_OPT_LEVEL: u8 = 2;
/// The application crate holds the per-frame glue that runs between the
/// engine crates, so it needs some optimization, but it is also the crate a
/// contributor rebuilds on every edit. Cap it where incremental builds stay
/// quick.
const LAUNCH_APPLICATION_OPT_LEVEL_CAP: u8 = 1;
/// Tooling and test support never run inside an interactive session.
const LAUNCH_UNOPTIMIZED_ROOTS: &[&str] = &["tools/", "tests/"];

#[derive(Debug, PartialEq, Eq)]
struct LaunchPackage {
    name: String,
    application: bool,
}

fn launch_opt_level(value: Option<&str>) -> TaskResult<u8> {
    match value {
        None => Ok(DEFAULT_LAUNCH_OPT_LEVEL),
        Some(text) => match text {
            "0" => Ok(0),
            "1" => Ok(1),
            "2" => Ok(2),
            "3" => Ok(3),
            _ => Err(format!(
                "{LAUNCH_OPT_LEVEL_ENV} must be 0, 1, 2 or 3 (0 skips optimization); got {text:?}"
            )),
        },
    }
}

/// Workspace crates a launch build may optimize, discovered from Cargo so a
/// new engine crate is covered without editing a list.
fn launch_packages(metadata: &Value) -> TaskResult<Vec<LaunchPackage>> {
    let root = metadata
        .get("workspace_root")
        .and_then(Value::as_str)
        .ok_or("cargo metadata is missing workspace_root")?
        .replace('\\', "/");
    let root = root.trim_end_matches('/');
    let packages = metadata
        .get("packages")
        .and_then(Value::as_array)
        .ok_or("cargo metadata is missing packages")?;
    let mut selected = Vec::new();
    for package in packages {
        let name = package
            .get("name")
            .and_then(Value::as_str)
            .ok_or("cargo metadata package is missing its name")?;
        let manifest = package
            .get("manifest_path")
            .and_then(Value::as_str)
            .ok_or("cargo metadata package is missing its manifest path")?
            .replace('\\', "/");
        let relative = manifest
            .strip_prefix(root)
            .map(|path| path.trim_start_matches('/'))
            .unwrap_or(manifest.as_str());
        if LAUNCH_UNOPTIMIZED_ROOTS
            .iter()
            .any(|prefix| relative.starts_with(prefix))
        {
            continue;
        }
        selected.push(LaunchPackage {
            name: name.to_owned(),
            application: relative.starts_with("apps/"),
        });
    }
    selected.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(selected)
}

/// `--config` entries for the dev profile. They apply to this one Cargo
/// invocation, so `cargo check`, `cargo test` and the CI gates keep their
/// build times and cache keys.
fn launch_cargo_config(level: u8, packages: &[LaunchPackage]) -> Vec<String> {
    if level == 0 {
        return Vec::new();
    }
    let mut config = vec![format!("profile.dev.package.\"*\".opt-level={level}")];
    for package in packages {
        let package_level = if package.application {
            level.min(LAUNCH_APPLICATION_OPT_LEVEL_CAP)
        } else {
            level
        };
        config.push(format!(
            "profile.dev.package.\"{}\".opt-level={package_level}",
            package.name
        ));
    }
    config
}

/// The argument vector for the launch build of one application binary, and the
/// one-line notice that tells the developer which policy applies.
pub(crate) struct LaunchBuild {
    pub(crate) args: Vec<String>,
    pub(crate) notice: String,
}

pub(crate) fn launch_build_args(
    package: &str,
    executable: &str,
    metadata: &Value,
    level_override: Option<&str>,
) -> TaskResult<LaunchBuild> {
    let level = launch_opt_level(level_override)?;
    let mut args = vec![
        "build".to_owned(),
        "--locked".to_owned(),
        "-p".to_owned(),
        package.to_owned(),
        "--bin".to_owned(),
        executable.to_owned(),
    ];
    for entry in launch_cargo_config(level, &launch_packages(metadata)?) {
        args.push("--config".to_owned());
        args.push(entry);
    }
    let notice = if level == 0 {
        format!(
            "Launch build: dependencies stay unoptimized ({LAUNCH_OPT_LEVEL_ENV}=0); expect a slow terminal"
        )
    } else {
        format!(
            "Launch build: optimizing dependencies and engine crates at opt-level {level}; the first build is slower, later builds reuse the cache (set {LAUNCH_OPT_LEVEL_ENV}=0 to skip)"
        )
    };
    Ok(LaunchBuild { args, notice })
}

/// Builds the launch binary with the policy applied.
pub(crate) fn build(package: &str, executable: &str) -> TaskResult {
    let launch = launch_build_args(
        package,
        executable,
        &metadata()?,
        env::var(LAUNCH_OPT_LEVEL_ENV).ok().as_deref(),
    )?;
    println!("{}", launch.notice);
    run(
        "cargo",
        &launch.args.iter().map(String::as_str).collect::<Vec<_>>(),
    )
}

#[cfg(test)]
mod tests {
    use super::super::metadata as workspace_metadata;
    use super::*;

    #[test]
    fn launch_opt_level_accepts_only_the_documented_values() {
        assert_eq!(launch_opt_level(None).unwrap(), DEFAULT_LAUNCH_OPT_LEVEL);
        for (text, level) in [("0", 0), ("1", 1), ("2", 2), ("3", 3)] {
            assert_eq!(launch_opt_level(Some(text)).unwrap(), level);
        }
        for invalid in ["", "4", "-1", " 2", "2 ", "s", "z", "two", "02", "2\n"] {
            let error = launch_opt_level(Some(invalid)).unwrap_err();
            assert!(error.contains(LAUNCH_OPT_LEVEL_ENV), "{error}");
        }
    }

    fn launch_fixture() -> Value {
        serde_json::json!({
            "workspace_root": "/work/space",
            "packages": [
                {"name": "sugarloaf", "manifest_path": "/work/space/sugarloaf/Cargo.toml"},
                {"name": "rio-vt", "manifest_path": "/work/space/rio-vt/Cargo.toml"},
                {"name": "automexia-terminal", "manifest_path": "/work/space/apps/automexia-terminal/Cargo.toml"},
                {"name": "xtask", "manifest_path": "/work/space/tools/xtask/Cargo.toml"},
                {"name": "process-fixture", "manifest_path": "/work/space/tests/support/process-fixture/Cargo.toml"},
                {"name": "devops-ssh", "manifest_path": "/work/space/extensions/devops-ssh/Cargo.toml"}
            ]
        })
    }

    #[test]
    fn launch_packages_cover_engine_crates_and_skip_tooling() {
        let packages = launch_packages(&launch_fixture()).unwrap();
        let names: Vec<_> = packages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["automexia-terminal", "devops-ssh", "rio-vt", "sugarloaf"]
        );
        let application: Vec<_> = packages
            .iter()
            .filter(|package| package.application)
            .map(|package| package.name.as_str())
            .collect();
        assert_eq!(application, ["automexia-terminal"]);
        // Windows manifests use backslashes and a drive prefix.
        let windows = serde_json::json!({
            "workspace_root": "C:\\work\\space",
            "packages": [
                {"name": "xtask", "manifest_path": "C:\\work\\space\\tools\\xtask\\Cargo.toml"},
                {"name": "sugarloaf", "manifest_path": "C:\\work\\space\\sugarloaf\\Cargo.toml"}
            ]
        });
        let packages = launch_packages(&windows).unwrap();
        assert_eq!(packages.len(), 1);
        assert_eq!(packages[0].name, "sugarloaf");
        assert!(launch_packages(&serde_json::json!({})).is_err());
    }

    #[test]
    fn launch_config_optimizes_dependencies_and_caps_the_application_crate() {
        let packages = launch_packages(&launch_fixture()).unwrap();
        assert!(launch_cargo_config(0, &packages).is_empty());
        let config = launch_cargo_config(2, &packages);
        assert_eq!(config[0], "profile.dev.package.\"*\".opt-level=2");
        assert!(
            config.contains(&"profile.dev.package.\"sugarloaf\".opt-level=2".to_owned())
        );
        assert!(config.contains(&"profile.dev.package.\"rio-vt\".opt-level=2".to_owned()));
        assert!(config.contains(
            &"profile.dev.package.\"automexia-terminal\".opt-level=1".to_owned()
        ));
        assert!(!config.iter().any(|entry| entry.contains("xtask")));
        let level_three = launch_cargo_config(3, &packages);
        assert!(level_three
            .contains(&"profile.dev.package.\"sugarloaf\".opt-level=3".to_owned()));
        assert!(level_three.contains(
            &"profile.dev.package.\"automexia-terminal\".opt-level=1".to_owned()
        ));
        let level_one = launch_cargo_config(1, &packages);
        assert!(level_one.contains(&"profile.dev.package.\"*\".opt-level=1".to_owned()));
    }

    #[test]
    fn real_workspace_launch_config_names_the_hot_engine_crates() {
        let packages = launch_packages(&workspace_metadata().unwrap()).unwrap();
        for hot in [
            "rio-vt",
            "rio-backend",
            "sugarloaf",
            "teletypewriter",
            "corcovado",
            "rio-fonts",
            "rio-graphics",
        ] {
            assert!(
                packages
                    .iter()
                    .any(|package| package.name == hot && !package.application),
                "{hot} must be optimized in the launch build"
            );
        }
        assert!(packages.iter().all(|package| package.name != "xtask"));
        assert_eq!(
            packages
                .iter()
                .filter(|package| package.application)
                .count(),
            1,
            "exactly the application crate is capped"
        );
    }

    #[test]
    fn launch_build_args_scope_the_policy_to_one_invocation() {
        let launch = launch_build_args("app", "bin", &launch_fixture(), None)
            .expect("default policy");
        assert_eq!(
            &launch.args[..6],
            ["build", "--locked", "-p", "app", "--bin", "bin"]
        );
        let configs: Vec<_> = launch
            .args
            .windows(2)
            .filter(|pair| pair[0] == "--config")
            .map(|pair| pair[1].as_str())
            .collect();
        assert!(configs.len() >= 5, "{configs:?}");
        assert!(launch.notice.contains("opt-level 2"));
        let skipped = launch_build_args("app", "bin", &launch_fixture(), Some("0"))
            .expect("opt out");
        assert_eq!(skipped.args.len(), 6, "opt-out adds no configuration");
        assert!(skipped.notice.contains(LAUNCH_OPT_LEVEL_ENV));
        assert!(
            launch_build_args("app", "bin", &launch_fixture(), Some("fast")).is_err()
        );
    }
}
