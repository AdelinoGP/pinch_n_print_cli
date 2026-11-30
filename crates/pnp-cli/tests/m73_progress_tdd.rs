//! M73 progress injection + filament comment block end-to-end coverage
//! (docs/19 visual debug ↔ M73 progress contract).
//!
//! Verifies that a default `pnp_cli slice` writes at least one `M73 P0 R`
//! line, the final-region `M73 P100 R0`, an adjacent `M73 Q`/`S` stealth
//! pair for each progress marker, and the filament / estimated-time comment
//! block. The `disable_m73` config must suppress every `M73` line while
//! keeping the comment block intact.

use std::path::PathBuf;
use std::process::Output;

use assert_cmd::Command;
use tempfile::TempDir;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/pnp-cli has a parent")
        .parent()
        .expect("workspace root above crates/")
        .to_path_buf()
}

fn model_path() -> PathBuf {
    workspace_root().join("resources").join("20mm_cube.obj")
}

fn module_dir() -> PathBuf {
    workspace_root().join("modules").join("core-modules")
}

fn tail(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    let start = lines.len().saturating_sub(n);
    lines[start..].join("\n")
}

fn run_slice(config: Option<&str>) -> (Output, TempDir) {
    run_slice_model(&model_path(), config)
}

fn model_path_4color() -> PathBuf {
    workspace_root().join("resources").join("cube_4color.3mf")
}

fn run_slice_model(model: &std::path::Path, config: Option<&str>) -> (Output, TempDir) {
    let tmp = TempDir::new().expect("tempdir");
    let gcode = tmp.path().join("out.gcode");
    let mut cmd = Command::cargo_bin("pnp_cli").expect("pnp_cli binary");
    cmd.arg("slice")
        .arg("--model")
        .arg(model)
        .arg("--module-dir")
        .arg(module_dir())
        .arg("--no-default-module-paths")
        .arg("--output")
        .arg(&gcode);
    if let Some(config) = config {
        let config_path = tmp.path().join("config.json");
        std::fs::write(&config_path, config).expect("write config");
        cmd.arg("--config").arg(config_path);
    }
    let output = cmd.output().expect("spawn pnp_cli");
    assert!(
        output.status.success(),
        "pnp_cli slice must succeed; stderr tail:\n{}",
        tail(&String::from_utf8_lossy(&output.stderr), 20)
    );
    (output, tmp)
}

#[test]
fn slice_emits_m73_and_filament_comments() {
    let (_output, tmp) = run_slice(None);
    let gcode = std::fs::read_to_string(tmp.path().join("out.gcode")).expect("gcode written");
    let lines: Vec<&str> = gcode.lines().collect();

    assert!(lines.iter().any(|line| line.starts_with("M73 P0 R")));
    assert!(lines.contains(&"M73 P100 R0"));
    let progress_count = lines
        .iter()
        .filter(|line| line.starts_with("M73 P"))
        .count();
    let stealth_pair_count = lines
        .windows(2)
        .filter(|pair| {
            pair[0].starts_with("M73 P") && pair[1].starts_with("M73 Q") && pair[1].contains(" S")
        })
        .count();
    assert_eq!(
        stealth_pair_count, progress_count,
        "each M73 marker needs an adjacent Q/S pair"
    );
    assert!(gcode.contains("; filament used [mm]"));
    assert!(gcode.contains("; estimated printing time (normal mode)"));
}

#[test]
fn disable_m73_suppresses_m73_keeps_comments() {
    let (_output, tmp) = run_slice(Some(r#"{"disable_m73":true}"#));
    let gcode = std::fs::read_to_string(tmp.path().join("out.gcode")).expect("gcode written");

    assert!(
        gcode.lines().all(|line| !line.starts_with("M73")),
        "disable_m73 must suppress every M73 line"
    );
    assert!(gcode.contains("; filament used [mm]"));
    assert!(gcode.contains("; estimated printing time (normal mode)"));
}

// ── `filament_cost` footer (ticket 179) ──────────────────────────────────────

fn footer_value<'a>(lines: &'a [&'a str], prefix: &str) -> Option<f64> {
    lines
        .iter()
        .find(|line| line.starts_with(prefix))
        .and_then(|line| line.strip_prefix(prefix))
        .and_then(|value| value.trim().parse::<f64>().ok())
}

/// At a configured price the export carries canonical's
/// `; filament cost = ` / `; total filament cost = ` lines, and the per-tool
/// cost is the grams line priced at `money/kg × 0.001` (canonical
/// `DoExport::update_print_stats_and_format_filament_stats`, `GCode.cpp`) —
/// checked as a ratio so the assertion holds regardless of the exact extrusion
/// estimate (both operands carry 2-decimal rounding). The cost list uses the
/// Orca `coFloats` string wire (`["25"]`, the `project_settings.config`
/// spelling — the `float-list` host declaration parses each numeric string).
#[test]
fn filament_cost_lines_emitted_at_non_default() {
    let (_output, tmp) = run_slice(Some(
        r#"{"filament_density":[1.24],"filament_cost":["25"]}"#,
    ));
    let gcode = std::fs::read_to_string(tmp.path().join("out.gcode")).expect("gcode written");
    let lines: Vec<&str> = gcode.lines().collect();

    let grams = footer_value(&lines, "; filament used [g] = ").expect("grams line present");
    let cost = footer_value(&lines, "; filament cost = ").expect("per-tool cost line present");
    let total = footer_value(&lines, "; total filament cost = ").expect("total cost line present");

    assert!(
        cost > 0.0 && (cost - grams * 25.0 * 0.001).abs() < 0.01,
        "cost must be grams × money/kg × 0.001 (canonical filament_weight × \
         filament_cost × 0.001): grams={grams}, cost={cost}"
    );
    assert!(
        (total - cost).abs() < 0.005,
        "single-tool total must equal the per-tool cost: cost={cost}, total={total}"
    );
}

/// The unconfigured default and an explicit zero price both keep the export
/// byte-shape unchanged: canonical's nested `filament_weight > 0. &&
/// filament_cost > 0.` guard omits both cost lines (default `coFloats { 0. }`).
#[test]
fn filament_cost_lines_absent_unconfigured_and_at_zero() {
    for config in [
        None,
        Some(r#"{"filament_density":[1.24],"filament_cost":["0"]}"#),
    ] {
        let (_output, tmp) = run_slice(config);
        let gcode = std::fs::read_to_string(tmp.path().join("out.gcode")).expect("gcode written");
        assert!(
            !gcode.lines().any(|line| line.contains("filament cost")),
            "cost lines must be omitted for config {config:?}"
        );
    }
}

/// Orca serialises `coFloats` lists as strings in `project_settings.config`
/// (`["25"]`, the 3MF metadata shape) and `filament_density` accepts the same
/// spelling; the read takes both keys in that wire form.
#[test]
fn filament_cost_accepts_orca_string_list_spelling() {
    let (_output, tmp) = run_slice(Some(
        r#"{"filament_density":["1.24"],"filament_cost":["25"]}"#,
    ));
    let gcode = std::fs::read_to_string(tmp.path().join("out.gcode")).expect("gcode written");
    let lines: Vec<&str> = gcode.lines().collect();

    assert!(
        footer_value(&lines, "; filament cost = ").is_some(),
        "Orca's string wire for the coFloats list must price the print too"
    );
}

/// Canonical declares `filament_cost` as `coFloats`
/// (`PrintConfigDef::init_fff_params`, `PrintConfig.cpp`), so a numeric list is
/// canonical spelling. Before wayfinder ticket 184 the `string-list` host row
/// rejected it with `expected String value, got Int` and aborted the slice.
#[test]
fn filament_cost_accepts_numeric_list_spelling() {
    let (_output, tmp) = run_slice(Some(r#"{"filament_density":[1.24],"filament_cost":[25]}"#));
    let gcode = std::fs::read_to_string(tmp.path().join("out.gcode")).expect("gcode written");
    let lines: Vec<&str> = gcode.lines().collect();

    let grams = footer_value(&lines, "; filament used [g] = ").expect("grams line present");
    let cost = footer_value(&lines, "; filament cost = ").expect("cost line present");
    assert!(
        cost > 0.0 && (cost - grams * 25.0 * 0.001).abs() < 0.01,
        "numeric spelling must price the print by the same formula: grams={grams}, cost={cost}"
    );
}

/// Item 1 of wayfinder ticket 184: a real Orca-exported 3MF carries its whole
/// print profile in `Metadata/project_settings.config`, where scalar keys are
/// one-element or per-filament string vectors (`fan_max_speed: ["100", ...]`,
/// nullable `filament_ironing_speed: ["nil", ...]`). With no `--config` at all,
/// the metadata path must ingest that canonical wire and slice; before the
/// ticket it aborted at `fan_max_speed` (`expected Percent value, got String`).
#[test]
fn real_orca_3mf_metadata_slices_with_zero_config() {
    let (output, tmp) = run_slice_model(&model_path_4color(), None);
    let gcode = std::fs::read_to_string(tmp.path().join("out.gcode")).expect("gcode written");
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        gcode.lines().any(|line| line.contains(";LAYER_CHANGE"))
            && gcode.lines().any(|line| line.starts_with("M73 P")),
        "the real 3MF must produce a layered print with M73 progress"
    );
    for bad in [
        "config resolution failed",
        "expected Percent value, got String",
        "is missing or not of type",
    ] {
        assert!(
            !stderr.contains(bad),
            "metadata ingestion must not abort on canonical wire ({bad:?}); stderr tail:\n{}",
            tail(&stderr, 20)
        );
    }
}

/// The multi-tool `filament_cost` e2e ticket 179 wrote and withdrew because
/// item 1 blocked it (wayfinder ticket 184 names it for restoration): four
/// price slots on the painted four-tool `cube_4color.3mf`, two priced and two
/// zero. Each extruding tool keeps its slot; a zero price keeps `0.00`
/// (canonical's nested `filament_cost > 0.` guard applies per slot), and the
/// total is the unrounded sum.
#[test]
fn multi_tool_print_prices_each_tool_slot_and_zero_fills() {
    let (_output, tmp) = run_slice_model(
        &model_path_4color(),
        Some(r#"{"filament_cost":["25","15.99","0","0"]}"#),
    );
    let gcode = std::fs::read_to_string(tmp.path().join("out.gcode")).expect("gcode written");
    let lines: Vec<&str> = gcode.lines().collect();

    let cost_line = lines
        .iter()
        .find(|line| line.starts_with("; filament cost = "))
        .expect("per-tool cost line present");
    let slots: Vec<&str> = cost_line
        .trim_start_matches("; filament cost = ")
        .split(", ")
        .collect();
    assert_eq!(
        slots.len(),
        4,
        "one cost slot per extruding tool; got {cost_line:?}"
    );

    // Canonical prices each tool at `filament_weight * filament_cost * 0.001`
    // and writes the *unrounded* sum as the total, so compare against the
    // formula (via the emitted grams) rather than against the rounded slots.
    let grams_line = lines
        .iter()
        .find(|line| line.starts_with("; filament used [g] = "))
        .expect("per-tool grams line present");
    let grams: Vec<f64> = grams_line
        .trim_start_matches("; filament used [g] = ")
        .split(", ")
        .map(|value| value.trim().parse::<f64>().expect("grams slot"))
        .collect();
    let prices = [25.0, 15.99, 0.0, 0.0];
    assert_eq!(grams.len(), prices.len(), "one grams slot per price");

    let mut expected_total = 0.0;
    for (index, (grams, price)) in grams.iter().zip(prices).enumerate() {
        let expected = grams * price * 0.001;
        expected_total += expected;
        let emitted = slots[index].parse::<f64>().expect("cost slot");
        assert!(
            (emitted - expected).abs() < 0.01,
            "tool {index}: cost must be grams × money/kg × 0.001; grams={grams}, \
             price={price}, expected={expected}, emitted={emitted}"
        );
    }
    assert_eq!(
        &slots[2..],
        ["0.00", "0.00"],
        "zero-priced tools keep their zero slot (no omission)"
    );

    let total = footer_value(&lines, "; total filament cost = ").expect("total cost line present");
    assert!(
        (total - expected_total).abs() < 0.01,
        "the total is the unrounded sum of per-tool costs: total={total}, \
         expected={expected_total}"
    );
}
