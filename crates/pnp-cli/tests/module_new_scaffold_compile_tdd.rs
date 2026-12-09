//! Compiled-scaffold coverage for `pnp_cli module new`.
//!
//! `module_new_tdd` and the inline `mod tests` only inspect the generated
//! *text*. That cannot catch a template whose trait impl has the wrong
//! parameter list, a missing `fn {method}(` arm, or a manifest that omits a
//! crate the `#[slicer_module]` expansion names. This target closes that gap by
//! generating one scaffold per `STAGES` row into a temporary workspace and
//! running a real `cargo check` over it, for the host and for
//! `wasm32-unknown-unknown` (the target the scaffold is built for).
//!
//! Why a nested cargo invocation: the failure modes live in proc-macro
//! expansion and trait-method resolution, so only rustc can decide them. The
//! generated members are compiled together in one workspace so the dependency
//! graph is built once; `CARGO_TARGET_DIR` is a dedicated cache under the
//! repository `target/`, so the outer `cargo test` build lock is never taken
//! and repeat runs stay incremental. `--offline` keeps the check deterministic
//! against the workspace's already-resolved dependency cache (`cargo xtask
//! build-guests` is the preflight that fetches the wasm-only `wit-bindgen`
//! package).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Instant;

use slicer_schema::STAGES;
use tempfile::TempDir;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/pnp-cli has a parent")
        .parent()
        .expect("workspace root above crates/")
        .to_path_buf()
}

/// TOML accepts forward slashes on every platform; backslashes need escaping.
fn toml_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Point every generated manifest at this checkout's crates, so the temporary
/// workspace can live anywhere. Only the dependency paths change; `src/lib.rs`
/// and every other generated file is compiled exactly as written.
fn absolutize_crate_paths(manifest: &Path, root: &Path) {
    let text = std::fs::read_to_string(manifest).expect("read generated Cargo.toml");
    let mut rewritten = text.clone();
    for crate_name in ["slicer-sdk", "slicer-schema", "slicer-ir"] {
        let crates_dir = root.join("crates").join(crate_name);
        rewritten = rewritten.replace(
            &format!(r#""../../crates/{crate_name}""#),
            &format!(r#""{}""#, toml_path(&crates_dir)),
        );
    }
    assert!(
        rewritten.contains(&toml_path(&root.join("crates").join("slicer-sdk"))),
        "generated manifest did not carry the expected slicer-sdk path dependency:\n{text}"
    );
    std::fs::write(manifest, rewritten).expect("write rewritten Cargo.toml");
}

/// Generate one scaffold per `STAGES` row into a fresh workspace.
fn generate_scaffold_workspace(root: &Path) -> TempDir {
    let tmp = TempDir::new().expect("tempdir for the scaffold workspace");

    let mut members = Vec::with_capacity(STAGES.len());
    for (index, spec) in STAGES.iter().enumerate() {
        // Every generated crate must satisfy kebab-case; the index keeps names
        // unique without depending on stage spelling.
        let name = format!("scaffold-{index:02}");
        pnp_cli::module_new::execute_in(tmp.path(), &name, spec.stage_id)
            .unwrap_or_else(|error| panic!("generate {}: {error}", spec.stage_id));
        let member_dir = tmp.path().join(&name);
        assert!(
            member_dir.join("src/lib.rs").is_file(),
            "scaffold for {} must write src/lib.rs",
            spec.stage_id
        );
        absolutize_crate_paths(&member_dir.join("Cargo.toml"), root);
        members.push(name);
    }
    assert_eq!(
        members.len(),
        STAGES.len(),
        "every STAGES row must produce a scaffold"
    );

    let member_list = members
        .iter()
        .map(|name| format!(r#""{name}""#))
        .collect::<Vec<_>>()
        .join(", ");
    std::fs::write(
        tmp.path().join("Cargo.toml"),
        format!("[workspace]\nresolver = \"2\"\nmembers = [{member_list}]\n"),
    )
    .expect("write scaffold workspace manifest");
    tmp
}

fn cargo_check(workspace: &Path, cache: &Path, target: Option<&str>) -> Output {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command
        .current_dir(workspace)
        .env("CARGO_TARGET_DIR", cache)
        .args([
            "check",
            "--workspace",
            "--all-targets",
            "--keep-going",
            "--offline",
            "--quiet",
        ]);
    if let Some(target) = target {
        command.args(["--target", target]);
    }
    command
        .output()
        .expect("spawn cargo check for the generated scaffold workspace")
}

fn assert_check_succeeded(output: &Output, label: &str, elapsed: std::time::Duration) {
    if output.status.success() {
        return;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let tail: Vec<&str> = stderr.lines().rev().take(120).collect();
    let tail = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
    panic!(
        "generated scaffolds failed the {label} check (cargo check exit {:?}, {elapsed:?}); \
         stderr tail:\n{tail}",
        output.status.code()
    );
}

// test-quality: compile witness — the assertion is cargo check's exit status over the generated crates (host + wasm32); there is no runtime value to assert
#[test]
fn every_generated_scaffold_compiles_against_the_sdk_traits() {
    let root = workspace_root();
    let workspace = generate_scaffold_workspace(&root);

    let host_cache = root.join("target").join("scaffold-compile-cache");
    let started = Instant::now();
    let host = cargo_check(workspace.path(), &host_cache, None);
    assert_check_succeeded(&host, "host", started.elapsed());

    // The scaffold's product is a wasm component; a host-only check would miss
    // the `wit_bindgen`-backed export glue. Fail loudly (not skip) when the
    // toolchain cannot compile the target, matching the guest-build contract.
    let target = "wasm32-unknown-unknown";
    let probe = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--print", "target-libdir", "--target", target])
        .output()
        .expect("spawn rustc target probe");
    assert!(
        probe.status.success(),
        "the {target} standard library is not installed; run `rustup target add {target}` \
         (the guest build requires it too). rustc said:\n{}",
        String::from_utf8_lossy(&probe.stderr)
    );

    let wasm_cache = root.join("target").join("scaffold-compile-wasm-cache");
    let started = Instant::now();
    let wasm = cargo_check(workspace.path(), &wasm_cache, Some(target));
    assert_check_succeeded(&wasm, target, started.elapsed());

    eprintln!(
        "compiled {} generated scaffolds for the host and {target} (caches {} and {})",
        STAGES.len(),
        host_cache.display(),
        wasm_cache.display()
    );
}
