//! Acceptance tests for the Wasm plugin host ABI, page-data bridge, and SHA-256 bundle audit
//! (UpstreamSyncMap ticket 11 / ticket 12 prerequisites P3.1–P3.7).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use slicer_scheduler::{
    load_modules_from_roots, sha256_file_hex, LoadErrorKind, PLUGIN_AUDIT_FILENAME,
};

fn fixtures_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn gcode_stamp_dir() -> PathBuf {
    fixtures_root().join("plugin/gcode_stamp")
}

fn broken_manifest_dir() -> PathBuf {
    fixtures_root().join("plugin/broken_manifest")
}

fn multi_tool_triangle_3mf() -> PathBuf {
    fixtures_root().join("perimeter_parity/multi_tool_triangle/multi_tool_triangle.3mf")
}

fn core_modules_dir() -> PathBuf {
    workspace_root().join("modules/core-modules")
}

fn pnp_cli_bin() -> PathBuf {
    pnp_cli_locator::pnp_cli_bin()
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create dst dir");
    for entry in fs::read_dir(src).expect("read src dir") {
        let entry = entry.expect("dir entry");
        let name = entry.file_name();
        if name == "target" || name == "src" || name == "Cargo.toml" || name == "Cargo.lock" {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dst.join(&name);
        if src_path.is_dir() {
            copy_dir_recursive(&src_path, &dst_path);
        } else {
            fs::copy(&src_path, &dst_path).expect("copy file");
        }
    }
}

fn write_valid_audit(bundle_dir: &Path) {
    let wasm_hash = sha256_file_hex(&bundle_dir.join("plugin.wasm")).expect("hash plugin.wasm");
    let html_hash =
        sha256_file_hex(&bundle_dir.join("pages/status.html")).expect("hash status.html");
    let js_hash = sha256_file_hex(&bundle_dir.join("pages/status.js")).expect("hash status.js");
    let css_hash =
        sha256_file_hex(&bundle_dir.join("pages/status.css")).expect("hash status.css");

    let audit = serde_json::json!({
        "schema_version": 1,
        "files": {
            "plugin.wasm": wasm_hash,
            "pages/status.html": html_hash,
            "pages/status.js": js_hash,
            "pages/status.css": css_hash
        }
    });
    fs::write(
        bundle_dir.join(PLUGIN_AUDIT_FILENAME),
        serde_json::to_string_pretty(&audit).unwrap(),
    )
    .expect("write .pnp-audit.json");
}

#[test]
fn plugin_gcode_stamp_chains_with_builtin_emitter_and_strips_to_byte_identical_baseline() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let baseline_out = tmp.path().join("baseline.gcode");
    let stamped_out = tmp.path().join("stamped.gcode");
    let cli = pnp_cli_bin();
    let model = multi_tool_triangle_3mf();
    let core = core_modules_dir();
    let plugin = gcode_stamp_dir();

    // Baseline slice without the plugin.
    let base_res = Command::new(&cli)
        .args([
            "slice",
            "--no-default-module-paths",
            "--no-progress-events",
            "--module-dir",
        ])
        .arg(&core)
        .arg("--model")
        .arg(&model)
        .arg("--output")
        .arg(&baseline_out)
        .output()
        .expect("spawn baseline pnp_cli slice");
    assert!(
        base_res.status.success(),
        "baseline slice failed: {}",
        String::from_utf8_lossy(&base_res.stderr)
    );

    // Slice with the gcode_stamp plugin on --module-dir alongside core modules.
    let stamp_res = Command::new(&cli)
        .args([
            "slice",
            "--no-default-module-paths",
            "--no-progress-events",
            "--module-dir",
        ])
        .arg(&core)
        .arg("--module-dir")
        .arg(&plugin)
        .arg("--model")
        .arg(&model)
        .arg("--output")
        .arg(&stamped_out)
        .output()
        .expect("spawn plugin pnp_cli slice");
    assert!(
        stamp_res.status.success(),
        "plugin slice failed: {}",
        String::from_utf8_lossy(&stamp_res.stderr)
    );

    let baseline_gcode = fs::read_to_string(&baseline_out).expect("read baseline gcode");
    let stamped_gcode = fs::read_to_string(&stamped_out).expect("read stamped gcode");

    // 1. `; PLUGIN-STAMP` appears exactly once.
    let stamp_lines: Vec<usize> = stamped_gcode
        .lines()
        .enumerate()
        .filter_map(|(i, line)| (line == "; PLUGIN-STAMP").then_some(i))
        .collect();
    assert_eq!(
        stamp_lines.len(),
        1,
        "expected exactly one '; PLUGIN-STAMP' line, found {}",
        stamp_lines.len()
    );

    // 2. It sits immediately after the first `;LAYER_CHANGE`.
    let first_layer_change = stamped_gcode
        .lines()
        .position(|line| line == ";LAYER_CHANGE")
        .expect("stamped gcode must contain ;LAYER_CHANGE");
    assert_eq!(
        stamp_lines[0],
        first_layer_change + 1,
        "'; PLUGIN-STAMP' must appear immediately after the first ';LAYER_CHANGE'"
    );

    // 3. Built-in emitter ran (start/end G-code and extrusion moves present).
    assert!(
        stamped_gcode.contains("PRINT_START") && stamped_gcode.contains("PRINT_END"),
        "built-in machine-gcode-emit output must not be displaced by plugin"
    );

    // 4. Stripping the single `; PLUGIN-STAMP` line yields the baseline G-code byte-for-byte.
    let stripped = stamped_gcode.replacen("; PLUGIN-STAMP\n", "", 1);
    assert_eq!(
        stripped, baseline_gcode,
        "stripping '; PLUGIN-STAMP' must yield the no-plugin G-code byte-for-byte"
    );
}

#[test]
fn plugin_page_data_returns_exact_fixture_json() {
    let cli = pnp_cli_bin();
    let plugin = gcode_stamp_dir();

    let out = Command::new(&cli)
        .args([
            "plugin",
            "page-data",
            "--no-default-module-paths",
            "--module-dir",
        ])
        .arg(&plugin)
        .args([
            "--module",
            "com.pnp.gcode-stamp",
            "--page",
            "status",
            "--request",
            "{}",
        ])
        .output()
        .expect("spawn pnp_cli plugin page-data");

    assert!(
        out.status.success(),
        "page-data failed (stderr: {})",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).expect("utf-8 stdout");
    assert_eq!(
        stdout, r#"{"stamp_count":1,"stage":"PostPass::GCodePostProcess"}"#,
        "stdout must be exact JSON with no wrapper or log lines"
    );
}

#[test]
fn plugin_page_data_refuses_missing_page() {
    let cli = pnp_cli_bin();
    let plugin = gcode_stamp_dir();

    let out = Command::new(&cli)
        .args([
            "plugin",
            "page-data",
            "--no-default-module-paths",
            "--module-dir",
        ])
        .arg(&plugin)
        .args([
            "--module",
            "com.pnp.gcode-stamp",
            "--page",
            "missing",
            "--request",
            "{}",
        ])
        .output()
        .expect("spawn pnp_cli plugin page-data");

    assert_eq!(out.status.code(), Some(1), "missing page must exit 1");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("missing"),
        "stderr diagnostic must name the missing page, got: {stderr}"
    );
}

#[test]
fn plugin_page_data_refuses_oversized_request() {
    use std::io::Write as _;
    use std::process::Stdio;

    let cli = pnp_cli_bin();
    let plugin = gcode_stamp_dir();
    let oversized = "x".repeat(64 * 1024 + 1);

    let mut child = Command::new(&cli)
        .args([
            "plugin",
            "page-data",
            "--no-default-module-paths",
            "--module-dir",
        ])
        .arg(&plugin)
        .args([
            "--module",
            "com.pnp.gcode-stamp",
            "--page",
            "status",
            "--request",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pnp_cli plugin page-data");

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(oversized.as_bytes());
    }
    let out = child.wait_with_output().expect("wait pnp_cli");

    assert_eq!(out.status.code(), Some(1), "oversized request must exit 1");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("exceeding") && stderr.contains("cap"),
        "stderr must report request cap violation, got: {stderr}"
    );
}

#[test]
fn plugin_manifest_refuses_duplicate_page_name() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let bundle = tmp.path().join("dup_pages");
    copy_dir_recursive(&gcode_stamp_dir(), &bundle);

    let manifest_path = bundle.join("plugin.toml");
    let mut text = fs::read_to_string(&manifest_path).expect("read manifest");
    text.push_str(
        "\n[[pages]]\nname = \"status\"\ntitle = \"Duplicate\"\nentry = \"pages/status.html\"\n",
    );
    fs::write(&manifest_path, text).expect("write duplicate manifest");

    let err = load_modules_from_roots(&[bundle.clone()]).expect_err("duplicate page must fail");
    assert_eq!(err.kind, LoadErrorKind::Validation);
    assert!(
        err.message.contains("duplicate") && err.message.contains("status"),
        "error must name duplicate page, got: {}",
        err.message
    );
}

#[test]
fn plugin_installed_bundle_audit_refuses_modified_wasm() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let bundle = tmp.path().join("installed_stamp");
    copy_dir_recursive(&gcode_stamp_dir(), &bundle);
    write_valid_audit(&bundle);

    let cli = pnp_cli_bin();

    // Unmodified installed bundle passes audit and returns page data.
    let ok_out = Command::new(&cli)
        .args([
            "plugin",
            "page-data",
            "--no-default-module-paths",
            "--module-dir",
        ])
        .arg(&bundle)
        .args(["--module", "com.pnp.gcode-stamp", "--page", "status"])
        .output()
        .expect("spawn verified page-data");
    assert!(
        ok_out.status.success(),
        "verified installed bundle should succeed: {}",
        String::from_utf8_lossy(&ok_out.stderr)
    );

    // Tamper with plugin.wasm.
    let wasm_path = bundle.join("plugin.wasm");
    let mut bytes = fs::read(&wasm_path).expect("read wasm");
    bytes.push(0x00);
    fs::write(&wasm_path, bytes).expect("tamper wasm");

    // Both loader and CLI must refuse with a 'modified' diagnostic.
    let err = load_modules_from_roots(&[bundle.clone()]).expect_err("tampered wasm must fail");
    assert_eq!(err.kind, LoadErrorKind::AuditModified);
    assert!(
        err.message.to_lowercase().contains("modified"),
        "loader error must contain 'modified', got: {}",
        err.message
    );

    let bad_out = Command::new(&cli)
        .args([
            "plugin",
            "page-data",
            "--no-default-module-paths",
            "--module-dir",
        ])
        .arg(&bundle)
        .args(["--module", "com.pnp.gcode-stamp", "--page", "status"])
        .output()
        .expect("spawn tampered page-data");
    assert_eq!(bad_out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&bad_out.stderr);
    assert!(
        stderr.to_lowercase().contains("modified"),
        "CLI error must contain 'modified', got: {stderr}"
    );
}

#[test]
fn plugin_broken_manifest_without_stage_is_refused() {
    let broken = broken_manifest_dir();
    let err = load_modules_from_roots(&[broken.clone()]).expect_err("missing [stage] must fail");
    assert_eq!(err.kind, LoadErrorKind::Schema);
    assert!(
        err.message.contains("[stage]"),
        "diagnostic must name missing '[stage]' section, got: {}",
        err.message
    );

    let cli = pnp_cli_bin();
    let out = Command::new(&cli)
        .args([
            "plugin",
            "page-data",
            "--no-default-module-paths",
            "--module-dir",
        ])
        .arg(&broken)
        .args(["--module", "com.pnp.broken-no-stage", "--page", "status"])
        .output()
        .expect("spawn broken_manifest page-data");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("[stage]"),
        "CLI diagnostic must name '[stage]', got: {stderr}"
    );
}
