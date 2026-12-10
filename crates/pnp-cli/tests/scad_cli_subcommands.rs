//! Contract tests for `module config-schema` capabilities.scad and the
//! structured `pnp_cli scad {inspect, eval}` subcommands (UpstreamSyncMap
//! ticket 27, S2–S5).
//!
//! Ungated on purpose: runs real assertions in both `--features scad` and
//! SCAD-off (`--no-default-features` / default) builds.

use std::path::PathBuf;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::tempdir;

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("scad")
        .join(name)
}

fn parse_stdout_json(output: &std::process::Output, context: &str) -> Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "{context}: stdout must be a single valid JSON document ({e})\nstdout:\n{stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

#[test]
fn scad_config_schema_advertises_capability() {
    let output = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args([
            "module",
            "config-schema",
            "--no-default-module-paths",
            "--no-integrated-modules",
        ])
        .output()
        .expect("run module config-schema");
    assert_eq!(output.status.code(), Some(0));
    let doc = parse_stdout_json(&output, "module config-schema");
    assert_eq!(doc["schema_version"].as_str(), Some("1.4.0"));
    #[cfg(feature = "scad")]
    assert_eq!(doc["capabilities"]["scad"].as_bool(), Some(true));
    #[cfg(not(feature = "scad"))]
    assert_eq!(doc["capabilities"]["scad"].as_bool(), Some(false));
}

#[cfg(not(feature = "scad"))]
#[test]
fn scad_subcommands_return_backend_disabled_json_when_feature_off() {
    let dir = tempdir().expect("tempdir");
    let box_scad = fixture_path("parametric_box.scad");

    let inspect_out = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["scad", "inspect", "--input"])
        .arg(&box_scad)
        .output()
        .expect("run scad inspect");
    assert_eq!(inspect_out.status.code(), Some(4));
    let inspect_doc = parse_stdout_json(&inspect_out, "feature-off scad inspect");
    assert_eq!(inspect_doc["schema_version"].as_str(), Some("1.0.0"));
    assert_eq!(inspect_doc["ok"].as_bool(), Some(false));
    assert_eq!(
        inspect_doc["error"]["code"].as_str(),
        Some("SCAD_SUPPORT_DISABLED")
    );
    assert_eq!(
        inspect_doc["error"]["kind"].as_str(),
        Some("backend_disabled")
    );

    let mesh_out = dir.path().join("off.stl");
    let eval_out = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["scad", "eval", "--input"])
        .arg(&box_scad)
        .arg("--output")
        .arg(&mesh_out)
        .output()
        .expect("run scad eval");
    assert_eq!(eval_out.status.code(), Some(4));
    let eval_doc = parse_stdout_json(&eval_out, "feature-off scad eval");
    assert_eq!(eval_doc["schema_version"].as_str(), Some("1.0.0"));
    assert_eq!(eval_doc["ok"].as_bool(), Some(false));
    assert_eq!(
        eval_doc["error"]["code"].as_str(),
        Some("SCAD_SUPPORT_DISABLED")
    );
    assert_eq!(eval_doc["error"]["kind"].as_str(), Some("backend_disabled"));
    assert!(
        !mesh_out.exists(),
        "feature-off scad eval must not create output file"
    );
}

#[cfg(feature = "scad")]
#[test]
fn scad_inspect_fixture_and_stdin() {
    let box_scad = fixture_path("parametric_box.scad");
    let output = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["scad", "inspect", "--input"])
        .arg(&box_scad)
        .output()
        .expect("run scad inspect");
    assert_eq!(output.status.code(), Some(0));
    let doc = parse_stdout_json(&output, "scad inspect parametric_box");
    assert_eq!(doc["schema_version"].as_str(), Some("1.0.0"));
    assert_eq!(doc["ok"].as_bool(), Some(true));
    assert_eq!(doc["engine"]["name"].as_str(), Some("openrscad"));
    assert!(doc["error"].is_null());

    let params = doc["params"].as_array().expect("params array");
    let names: Vec<&str> = params
        .iter()
        .map(|p| p["name"].as_str().expect("param name"))
        .collect();
    assert_eq!(
        names,
        vec![
            "wall_thickness",
            "box_size",
            "corner_style",
            "hollow",
            "badge_label",
            "height_scale",
        ],
        "must omit [Hidden] and nested module/if assignments"
    );
    assert_eq!(params[0]["group"].as_str(), Some("Dimensions"));
    assert_eq!(params[0]["control"]["kind"].as_str(), Some("slider"));
    assert_eq!(params[1]["control"]["kind"].as_str(), Some("vector"));
    assert_eq!(params[2]["control"]["kind"].as_str(), Some("dropdown"));
    assert_eq!(params[3]["control"]["kind"].as_str(), Some("checkbox"));
    assert_eq!(params[4]["control"]["kind"].as_str(), Some("text"));
    assert_eq!(params[4]["control"]["max_length"].as_u64(), Some(16));
    assert!(params[5]["group"].is_null());

    // Inline stdin inspection (`--input -`).
    let src = std::fs::read_to_string(&box_scad).expect("read parametric_box.scad");
    let stdin_out = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["scad", "inspect", "--input", "-", "--label", "inline.scad"])
        .write_stdin(src)
        .output()
        .expect("run scad inspect stdin");
    assert_eq!(stdin_out.status.code(), Some(0));
    let stdin_doc = parse_stdout_json(&stdin_out, "scad inspect stdin");
    assert_eq!(stdin_doc["ok"].as_bool(), Some(true));
    assert_eq!(
        stdin_doc["params"].as_array().map(Vec::len),
        Some(params.len())
    );
}

#[cfg(feature = "scad")]
#[test]
fn scad_eval_parametric_overrides_and_formats() {
    let dir = tempdir().expect("tempdir");
    let box_scad = fixture_path("parametric_box.scad");

    let default_stl = dir.path().join("default.stl");
    let out_default = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["scad", "eval", "--input"])
        .arg(&box_scad)
        .arg("--output")
        .arg(&default_stl)
        .output()
        .expect("eval default parametric_box");
    assert_eq!(out_default.status.code(), Some(0));
    let doc_default = parse_stdout_json(&out_default, "scad eval default");
    assert_eq!(doc_default["schema_version"].as_str(), Some("1.0.0"));
    assert_eq!(doc_default["ok"].as_bool(), Some(true));
    assert_eq!(doc_default["format"].as_str(), Some("stl"));
    assert_eq!(doc_default["mesh_count"].as_u64(), Some(1));
    assert!(doc_default["total_triangles"].as_u64().unwrap_or(0) > 0);
    assert!(default_stl.exists());

    // Override box_size and height_scale via stdin (`--input -`) and emit 3MF.
    let src = std::fs::read_to_string(&box_scad).expect("read parametric_box.scad");
    let scaled_stl = dir.path().join("scaled.stl");
    let out_scaled = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args([
            "scad",
            "eval",
            "--input",
            "-",
            "--label",
            "scaled_inline.scad",
            "--output",
        ])
        .arg(&scaled_stl)
        .args([
            "--output-format",
            "stl",
            "--scad-param",
            "box_size=[80, 50, 30]",
            "--scad-param",
            "height_scale=2.0",
        ])
        .write_stdin(src)
        .output()
        .expect("eval scaled parametric_box");
    assert_eq!(out_scaled.status.code(), Some(0));
    let doc_scaled = parse_stdout_json(&out_scaled, "scad eval scaled");
    assert_eq!(doc_scaled["ok"].as_bool(), Some(true));
    assert_eq!(
        doc_scaled["provenance"]["applied_params"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );

    // Measure Z bounds of default (20 mm) vs scaled (60 mm).
    let max_z = |path: &PathBuf| -> f32 {
        let mut f = std::fs::File::open(path).expect("open stl");
        let mesh = stl_io::read_stl(&mut f).expect("read stl");
        mesh.vertices
            .iter()
            .map(|v| v[2])
            .fold(f32::NEG_INFINITY, f32::max)
    };
    let z_default = max_z(&default_stl);
    let z_scaled = max_z(&scaled_stl);
    assert!(
        (z_default - 20.0).abs() < 0.05,
        "expected default max Z ~20 mm, got {z_default}"
    );
    assert!(
        (z_scaled - 60.0).abs() < 0.05,
        "expected scaled max Z ~60 mm, got {z_scaled}"
    );

    // Also test OBJ and 3MF output formats + echo diagnostic propagation.
    let obj_out = dir.path().join("echo_cube.obj");
    let echo_run = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["scad", "eval", "--input", "-", "--output"])
        .arg(&obj_out)
        .args(["--output-format", "obj"])
        .write_stdin("echo(\"ok\");\ncube([5, 5, 5]);\n")
        .output()
        .expect("eval echo obj");
    assert_eq!(echo_run.status.code(), Some(0));
    let echo_doc = parse_stdout_json(&echo_run, "scad eval echo obj");
    assert_eq!(echo_doc["ok"].as_bool(), Some(true));
    assert_eq!(echo_doc["format"].as_str(), Some("obj"));
    assert!(obj_out.exists());
    let diags = echo_doc["diagnostics"].as_array().expect("diagnostics");
    assert!(
        diags
            .iter()
            .any(|d| d["code"].as_str() == Some("scad_echo")),
        "expected scad_echo diagnostic in {diags:?}"
    );
}

#[cfg(feature = "scad")]
#[test]
fn scad_eval_2d_extrusion_syntax_error_and_deny_all() {
    let dir = tempdir().expect("tempdir");

    // 1. 2D script fails without --scad-extrude-height and leaves no output file.
    let badge_scad = fixture_path("flat_badge_2d.scad");
    let badge_fail_stl = dir.path().join("badge_fail.stl");
    let out_2d_fail = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["scad", "eval", "--input"])
        .arg(&badge_scad)
        .arg("--output")
        .arg(&badge_fail_stl)
        .output()
        .expect("eval 2D without extrude height");
    assert_eq!(out_2d_fail.status.code(), Some(4));
    let doc_2d_fail = parse_stdout_json(&out_2d_fail, "2D eval failure");
    assert_eq!(doc_2d_fail["ok"].as_bool(), Some(false));
    assert_eq!(
        doc_2d_fail["error"]["code"].as_str(),
        Some("SCAD_NEEDS_EXTRUSION")
    );
    assert!(!badge_fail_stl.exists());

    // 2. 2D script succeeds with --scad-extrude-height 4.0.
    let badge_ok_stl = dir.path().join("badge_ok.stl");
    let out_2d_ok = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["scad", "eval", "--input"])
        .arg(&badge_scad)
        .arg("--output")
        .arg(&badge_ok_stl)
        .args(["--scad-extrude-height", "4.0"])
        .output()
        .expect("eval 2D with extrude height");
    assert_eq!(out_2d_ok.status.code(), Some(0));
    let doc_2d_ok = parse_stdout_json(&out_2d_ok, "2D eval success");
    assert_eq!(doc_2d_ok["ok"].as_bool(), Some(true));
    assert_eq!(
        doc_2d_ok["provenance"]["extrude_height_mm"].as_f64(),
        Some(4.0)
    );
    assert!(badge_ok_stl.exists());
    assert!(doc_2d_ok["total_triangles"].as_u64().unwrap_or(0) > 0);

    // 3. Syntax error returns structured JSON with byte span in both inspect and eval.
    let syntax_scad = fixture_path("syntax_error.scad");
    let inspect_err = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["scad", "inspect", "--input"])
        .arg(&syntax_scad)
        .output()
        .expect("inspect syntax_error.scad");
    assert_eq!(inspect_err.status.code(), Some(4));
    let doc_inspect_err = parse_stdout_json(&inspect_err, "inspect syntax error");
    assert_eq!(doc_inspect_err["ok"].as_bool(), Some(false));
    assert_eq!(doc_inspect_err["error"]["kind"].as_str(), Some("parse"));
    let inspect_span = &doc_inspect_err["diagnostics"][0]["span"];
    assert!(
        inspect_span["start"].is_u64() && inspect_span["end"].is_u64(),
        "inspect parse diagnostic must carry byte span, got {inspect_span}"
    );

    let syntax_out = dir.path().join("syntax.stl");
    let eval_err = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["scad", "eval", "--input"])
        .arg(&syntax_scad)
        .arg("--output")
        .arg(&syntax_out)
        .output()
        .expect("eval syntax_error.scad");
    assert_eq!(eval_err.status.code(), Some(4));
    let doc_eval_err = parse_stdout_json(&eval_err, "eval syntax error");
    assert_eq!(doc_eval_err["ok"].as_bool(), Some(false));
    assert_eq!(doc_eval_err["error"]["kind"].as_str(), Some("parse"));
    let eval_span = &doc_eval_err["diagnostics"][0]["span"];
    assert!(
        eval_span["start"].is_u64() && eval_span["end"].is_u64(),
        "eval parse diagnostic must carry byte span, got {eval_span}"
    );
    assert!(!syntax_out.exists());

    // 4. External include is denied by DenyAllResolver.
    let inc_scad = fixture_path("external_include.scad");
    let inc_out = dir.path().join("inc.stl");
    let out_inc = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["scad", "eval", "--input"])
        .arg(&inc_scad)
        .arg("--output")
        .arg(&inc_out)
        .output()
        .expect("eval external_include.scad");
    assert_eq!(out_inc.status.code(), Some(4));
    let doc_inc = parse_stdout_json(&out_inc, "external_include denial");
    assert_eq!(doc_inc["ok"].as_bool(), Some(false));
    assert_eq!(
        doc_inc["error"]["kind"].as_str(),
        Some("external_resource_denied")
    );
    assert!(!inc_out.exists());
}
