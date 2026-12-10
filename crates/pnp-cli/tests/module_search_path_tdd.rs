//! TDD tests for multi-root module search-path assembly.
//!
//! Packet 82 removed `slicer-runtime::cli::HostCli`, so the parser-shape tests
//! that exercised the legacy library-level clap entry point are gone. The
//! `assemble_search_roots_with` logic tests remain here, calling the `pub`
//! env-injecting variant of `assemble_search_roots`
//! (`crates/slicer-scheduler/src/module_search_path.rs`, re-exported through
//! `slicer_runtime::module_search_path`) directly so the process environment is
//! never mutated.

use slicer_runtime::module_search_path::assemble_search_roots_with;

// -----------------------------------------------------------------------------
// assemble_search_roots_with logic
// -----------------------------------------------------------------------------

#[test]
fn cli_dirs_appear_first_in_output() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let cli_dirs = vec![a.path().to_path_buf(), b.path().to_path_buf()];

    let roots = assemble_search_roots_with(&cli_dirs, None, true);

    assert_eq!(roots, cli_dirs);
}

#[test]
fn env_dirs_appear_after_cli_dirs() {
    let cli_dir = tempfile::tempdir().unwrap();
    let env_dir = tempfile::tempdir().unwrap();
    let env_value = std::env::join_paths([env_dir.path()]).unwrap();
    let env_value = env_value.into_string().unwrap();

    let cli_dirs = vec![cli_dir.path().to_path_buf()];
    let roots = assemble_search_roots_with(&cli_dirs, Some(&env_value), true);

    assert_eq!(
        roots,
        vec![cli_dir.path().to_path_buf(), env_dir.path().to_path_buf()]
    );
}

#[test]
fn cli_and_env_same_path_deduped() {
    let dir = tempfile::tempdir().unwrap();
    let env_value = std::env::join_paths([dir.path()]).unwrap();
    let env_value = env_value.into_string().unwrap();

    let cli_dirs = vec![dir.path().to_path_buf()];
    let roots = assemble_search_roots_with(&cli_dirs, Some(&env_value), true);

    assert_eq!(roots.len(), 1, "canonical dedup should collapse to one");
    assert_eq!(roots[0], dir.path());
}

#[test]
fn duplicate_cli_dirs_are_deduped() {
    let dir = tempfile::tempdir().unwrap();
    let cli_dirs = vec![dir.path().to_path_buf(), dir.path().to_path_buf()];

    let roots = assemble_search_roots_with(&cli_dirs, None, true);

    assert_eq!(roots.len(), 1);
}

#[test]
fn no_default_paths_with_empty_input_returns_empty() {
    let roots = assemble_search_roots_with(&[], None, true);
    assert!(roots.is_empty());
}

#[test]
fn missing_platform_defaults_silently_skipped() {
    // Anchor the default tiers to a controlled CLI dir so the test says
    // exactly which entries came from the CLI and which came from the
    // platform/executable tiers, instead of assuming the ambient host has
    // no default roots.
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().to_path_buf();

    assert_eq!(
        assemble_search_roots_with(std::slice::from_ref(&a), None, true),
        vec![a.clone()],
        "with default paths disabled the CLI dir is the only root"
    );

    let with_defaults = assemble_search_roots_with(std::slice::from_ref(&a), None, false);
    assert_eq!(with_defaults[0], a, "the CLI dir keeps priority");
    assert!(
        with_defaults.len() <= 3,
        "at most one CLI dir plus the platform and executable tiers: {with_defaults:?}"
    );

    let exe_modules = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join("modules");
    for path in &with_defaults[1..] {
        assert!(
            path.is_dir(),
            "default-path entry must exist: {}",
            path.display()
        );
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("modules"),
            "default-path entry must end in `modules`: {}",
            path.display()
        );
        let is_executable_modules = *path == exe_modules;
        let is_platform_config_modules = path
            .components()
            .any(|component| component.as_os_str() == "modular-slicer");
        assert!(
            is_executable_modules || is_platform_config_modules,
            "default-path entry must be the executable's `modules` dir or the platform \
             `modular-slicer` config one: {}",
            path.display()
        );
    }
}

#[test]
fn env_path_list_with_multiple_entries_splits_correctly() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let env_value = std::env::join_paths([a.path(), b.path()]).unwrap();
    let env_value = env_value.into_string().unwrap();

    let roots = assemble_search_roots_with(&[], Some(&env_value), true);

    assert_eq!(roots, vec![a.path().to_path_buf(), b.path().to_path_buf()]);
}

#[test]
fn empty_env_string_is_ignored() {
    let roots = assemble_search_roots_with(&[], Some(""), true);
    assert!(roots.is_empty());
}
