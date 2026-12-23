use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use crate::build_guests::{discover_guests, fatal_skip_error, GuestTree};

// packet 205 consumes this staged export surface
#[allow(dead_code)]
pub const EDITIONS_CONFIG_PATH: &str = "dist/editions.toml";

#[derive(Debug, Clone, PartialEq)]
// packet 205 consumes this staged export surface
#[allow(dead_code)]
pub struct EditionSpec {
    pub integrate_all: bool,
    pub integrated_modules: Vec<String>,
}

// packet 205 consumes this staged export surface
#[allow(dead_code)]
pub fn load_editions(ws_root: &Path) -> Result<BTreeMap<String, EditionSpec>, String> {
    load_editions_from(ws_root, &ws_root.join(EDITIONS_CONFIG_PATH))
}

fn load_editions_from(
    ws_root: &Path,
    config_path: &Path,
) -> Result<BTreeMap<String, EditionSpec>, String> {
    let content = fs::read_to_string(config_path)
        .map_err(|e| format!("{EDITIONS_CONFIG_PATH}: unable to read config: {e}"))?;
    let table: toml::Table = toml::from_str(&content)
        .map_err(|e| format!("{EDITIONS_CONFIG_PATH}: invalid TOML: {e}"))?;
    let edition_table = table
        .get("edition")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| format!("{EDITIONS_CONFIG_PATH}: missing [edition] table"))?;

    let mut editions = BTreeMap::new();
    for (name, value) in edition_table {
        let spec = value
            .as_table()
            .ok_or_else(|| format!("{EDITIONS_CONFIG_PATH}: edition '{name}' is not a table"))?;
        let integrate_all = spec
            .get("integrate_all")
            .and_then(toml::Value::as_bool)
            .ok_or_else(|| {
                format!("{EDITIONS_CONFIG_PATH}: edition '{name}' has invalid integrate_all")
            })?;
        let integrated_modules = spec
            .get("integrated_modules")
            .and_then(toml::Value::as_array)
            .ok_or_else(|| {
                format!("{EDITIONS_CONFIG_PATH}: edition '{name}' has invalid integrated_modules")
            })?
            .iter()
            .map(|module| {
                module.as_str().map(str::to_owned).ok_or_else(|| {
                    format!("{EDITIONS_CONFIG_PATH}: edition '{name}' has a non-string module name")
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        editions.insert(
            name.clone(),
            EditionSpec {
                integrate_all,
                integrated_modules,
            },
        );
    }

    let (guests, skips) = discover_guests(ws_root);
    // A broken guest is not "an unknown module": validating edition names
    // against an incomplete guest set would report the wrong defect (or pass)
    // for a crate whose manifest merely stopped satisfying the walker.
    if let Some(message) = fatal_skip_error(&skips) {
        return Err(message);
    }
    let known_stems = guests
        .into_iter()
        .filter(|guest| guest.tree == GuestTree::Core)
        .filter_map(|guest| {
            guest
                .artifact_path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .map(str::to_owned)
        })
        .collect::<HashSet<_>>();
    validate_edition_names(&editions, &known_stems)?;
    Ok(editions)
}

// packet 205 consumes this staged export surface; invoked only from load_editions
#[allow(dead_code)]
fn validate_edition_names(
    editions: &BTreeMap<String, EditionSpec>,
    known_stems: &HashSet<String>,
) -> Result<(), String> {
    for edition in editions.values() {
        for name in &edition.integrated_modules {
            if !known_stems.contains(name) {
                return Err(format!("{EDITIONS_CONFIG_PATH}: unknown module '{name}'"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Fixture root with cleanup. Never gated on existence: a missing fixture
    /// must fail the test, not skip it.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock before unix epoch")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "pnp-xtask-editions-{tag}-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temporary test directory");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn workspace_root() -> PathBuf {
        // Runtime-first so a cached test binary built in another checkout
        // still resolves the tree it runs in (ticket 71); the compile-time
        // parent stays as the fallback for runners that do not set this
        // package's directory as the current directory.
        std::env::current_dir()
            .ok()
            .and_then(|cwd| crate::build_guests::locate_root_from(&cwd))
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .expect("xtask has a workspace parent")
                    .to_path_buf()
            })
    }

    #[test]
    fn editions_config_declares_three_editions() {
        let editions = load_editions(&workspace_root()).expect("editions config loads");
        assert_eq!(
            editions.keys().collect::<Vec<_>>(),
            vec!["developer", "hybrid", "integrated"]
        );
        assert_eq!(
            editions["developer"],
            EditionSpec {
                integrate_all: false,
                integrated_modules: vec![]
            }
        );
        assert_eq!(
            editions["hybrid"].integrated_modules,
            vec![
                "classic-perimeters",
                "arachne-perimeters",
                "tree-support-planner"
            ]
        );
        assert!(!editions["hybrid"].integrate_all);
        assert!(editions["integrated"].integrate_all);
    }

    #[test]
    fn editions_config_rejects_unknown_module_name() {
        let root = workspace_root();
        let temp_dir = std::env::temp_dir().join(format!("pnp-editions-{}", std::process::id()));
        fs::create_dir_all(&temp_dir).expect("create temporary editions directory");
        let config_path = temp_dir.join("editions.toml");
        fs::write(
            &config_path,
            r#"[edition.developer]
integrate_all = false
integrated_modules = []

[edition.hybrid]
integrate_all = false
integrated_modules = ["not-a-module"]

[edition.integrated]
integrate_all = true
integrated_modules = []
"#,
        )
        .expect("write temporary editions config");
        let error = load_editions_from(&root, &config_path)
            .expect_err("unknown module must fail through production loader");
        fs::remove_dir_all(&temp_dir).expect("remove temporary editions directory");
        assert!(error.contains("not-a-module"));
        assert!(error.contains(EDITIONS_CONFIG_PATH));
    }

    /// AC-4 (editions half): a broken guest manifest makes the discovered guest
    /// set incomplete, so the loader must refuse even when the editions config
    /// is well-formed and names no module that could be reported unknown.
    #[test]
    fn load_editions_refuses_a_fatal_discovery_skip() {
        let temp = TempDir::new("broken-guest");
        let broken_dir = temp.0.join("crates/slicer-wasm-host/test-guests/broken");
        fs::create_dir_all(&broken_dir).expect("create broken guest dir");
        fs::write(
            broken_dir.join("Cargo.toml"),
            "[package]\nname = \"broken\"\nversion = \"0.1.0\"\n",
        )
        .expect("write broken manifest");
        // Well-formed config naming no modules: without the guard this loads.
        let config_dir = temp.0.join("dist");
        fs::create_dir_all(&config_dir).expect("create dist dir");
        fs::write(
            config_dir.join("editions.toml"),
            "[edition.developer]\nintegrate_all = false\nintegrated_modules = []\n",
        )
        .expect("write well-formed editions config");

        let expected = crate::build_guests::fatal_skip_error(&discover_guests(&temp.0).1)
            .expect("fixture must carry a fatal discovery skip");
        let error = load_editions(&temp.0)
            .expect_err("a fatal discovery skip must refuse the editions loader");
        assert_eq!(
            error, expected,
            "the refusal must be discovery's own message, not a config error"
        );
    }
}
