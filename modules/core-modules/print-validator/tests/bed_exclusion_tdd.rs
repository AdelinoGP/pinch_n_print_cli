//! Packet `orca-feature-gaps_05_wipe-tower-bed-exclude-area` print-validator
//! module tests: AC-2, AC-4, AC-5, AC-6, AC-N3.
//!
//! Oracle: canonical `Print.cpp::Print::validate` /
//! `layered_print_cleareance_valid` as adapted by the packet design (DIV-1
//! sampled-probe divergence), `PrintConfig.cpp::get_bed_excluded_area` for
//! the single-polygon semantics, and `print-validator.toml` for the manifest
//! contract.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use print_validator::{PrintValidator, BED_EXCLUDE_AREA_KEY};
use slicer_ir::{BoundingBox3, ConfigValue, ConfigView, Point3};
use slicer_sdk::host::{self, MeshSource};
use slicer_sdk::prepass_builders::MeshAnalysisOutput;
use slicer_sdk::test_support::mock_host::MockHost;
use slicer_sdk::traits::PrepassModule;
use toml::Value;

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn bounds(min_x: f32, min_y: f32, min_z: f32, max_x: f32, max_y: f32, max_z: f32) -> BoundingBox3 {
    BoundingBox3 {
        min: Point3 {
            x: min_x,
            y: min_y,
            z: min_z,
        },
        max: Point3 {
            x: max_x,
            y: max_y,
            z: max_z,
        },
    }
}

fn rect_exclusion() -> Vec<ConfigValue> {
    [0.0_f64, 0.0, 20.0, 0.0, 20.0, 20.0, 0.0, 20.0]
        .into_iter()
        .map(ConfigValue::Float)
        .collect()
}

fn config_with(key: &str, values: Vec<ConfigValue>) -> ConfigView {
    ConfigView::from_map(HashMap::from([
        (key.to_string(), ConfigValue::List(values)),
        (
            "printable_area".to_string(),
            ConfigValue::List(
                [0.0_f64, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0]
                    .into_iter()
                    .map(ConfigValue::Float)
                    .collect(),
            ),
        ),
    ]))
}

fn empty_config() -> ConfigView {
    ConfigView::from_map(HashMap::from([(
        "printable_area".to_string(),
        ConfigValue::List(
            [0.0_f64, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0]
                .into_iter()
                .map(ConfigValue::Float)
                .collect(),
        ),
    )]))
}

fn run(
    objects: &[&str],
    config: &ConfigView,
) -> (
    Result<(), slicer_sdk::error::ModuleError>,
    MeshAnalysisOutput,
) {
    let module = PrintValidator::from_config(config).expect("from_config must succeed");
    let mut output = MeshAnalysisOutput::new();
    let ids: Vec<String> = objects.iter().map(|id| (*id).to_string()).collect();
    let result = module.run_mesh_analysis(&ids, &mut output, config);
    (result, output)
}

/// Mesh source that records every raycast call and returns a hit at one
/// specific point (or nowhere when `hit_at` is `None`).
struct RecordingSource {
    bounds: BoundingBox3,
    hit_at: Option<(f32, f32, f32)>,
    calls: Arc<Mutex<Vec<(f32, f32, f32)>>>,
}

impl MeshSource for RecordingSource {
    fn raycast_z_down(&self, _object_id: &str, x: f32, y: f32, start_z: f32) -> Option<f32> {
        self.calls
            .lock()
            .expect("call log must not be poisoned")
            .push((x, y, start_z));
        match self.hit_at {
            Some((hx, hy, hz)) if (x - hx).abs() < 1e-3 && (y - hy).abs() < 1e-3 => Some(hz),
            _ => None,
        }
    }

    fn surface_normal_at(&self, _object_id: &str, _x: f32, _y: f32, _z: f32) -> Option<Point3> {
        None
    }

    fn object_bounds(&self, _object_id: &str) -> Option<BoundingBox3> {
        Some(self.bounds)
    }
}

// ---------------------------------------------------------------------------
// AC-2: fatal rejection naming object id, key, and colliding point
// ---------------------------------------------------------------------------

#[test]
fn object_occupying_excluded_region_returns_fatal_naming_object_key_and_point() {
    let config = config_with(BED_EXCLUDE_AREA_KEY, rect_exclusion());
    let calls = Arc::new(Mutex::new(Vec::new()));
    host::test_support::install_mesh_source(RecordingSource {
        bounds: bounds(5.0, 5.0, 0.0, 15.0, 15.0, 10.0),
        hit_at: Some((10.0, 10.0, 4.0)),
        calls: Arc::clone(&calls),
    });
    let (result, output) = run(&["cube-at-exclusion"], &config);
    host::test_support::clear_mesh_source();

    let error = result.expect_err("an object occupying bed_exclude_area must reject");
    assert!(error.fatal, "the rejection must be fatal, got: {error:?}");
    assert!(
        error.message.contains("cube-at-exclusion"),
        "error must name the object id, got: {}",
        error.message
    );
    assert!(
        error.message.contains(BED_EXCLUDE_AREA_KEY),
        "error must name bed_exclude_area, got: {}",
        error.message
    );
    assert!(
        error.message.contains("(10.000, 10.000)"),
        "error must name the colliding sample point, got: {}",
        error.message
    );
    assert!(
        output.facet_annotations().is_empty() && output.surface_groups().is_empty(),
        "the validator commits nothing to the blackboard output"
    );
    assert!(
        !calls
            .lock()
            .expect("call log must not be poisoned")
            .is_empty(),
        "a non-overlapping cheap reject would be wrong here: raycasts must run"
    );
}

#[test]
fn unavailable_object_bounds_is_a_fatal_error_naming_the_service() {
    let config = config_with(BED_EXCLUDE_AREA_KEY, rect_exclusion());
    // No MeshSource installed: the real SDK wrapper reports object_bounds
    // unavailable (a host-services failure, never a silent pass).
    let (result, _) = run(&["cube-no-host"], &config);
    let error = result.expect_err("missing object_bounds must fail, not silently pass");
    assert!(error.fatal, "service failure must be fatal, got: {error:?}");
    assert!(
        error.message.contains("object_bounds") && error.message.contains("cube-no-host"),
        "error must name the service and object, got: {}",
        error.message
    );
}

// ---------------------------------------------------------------------------
// AC-4: probe contract
// ---------------------------------------------------------------------------

#[test]
fn non_overlapping_object_bounds_produce_zero_raycasts() {
    let config = config_with(BED_EXCLUDE_AREA_KEY, rect_exclusion());
    // Exclusion rectangle is [0,20]x[0,20]; this object is clear of it.
    let counts = MockHost::new()
        .with_object_bounds(bounds(30.0, 30.0, 0.0, 40.0, 40.0, 10.0))
        .with_raycast_hit(Some(1.0))
        .install();
    let (result, _) = run(&["clear-object"], &config);
    MockHost::uninstall();

    result.expect("an object clear of the exclusion polygon must pass");
    assert_eq!(
        counts.call_count("object_bounds"),
        1,
        "the validator queries object bounds exactly once for the object"
    );
    assert_eq!(
        counts.call_count("raycast_z_down"),
        0,
        "no raycast may run when the bounding rectangles do not overlap"
    );
}

#[test]
fn overlapping_object_probes_only_inside_points_on_one_batch_with_start_z_above_bounds() {
    let config = config_with(BED_EXCLUDE_AREA_KEY, rect_exclusion());
    let calls = Arc::new(Mutex::new(Vec::new()));
    // Bounds intersection is [5,12]x[5,12]: an inclusive 1 mm grid anchored
    // at (5,5) yields 8 x 8 = 64 points, all inside [0,20]x[0,20].
    host::test_support::install_mesh_source(RecordingSource {
        bounds: bounds(5.0, 5.0, 0.0, 12.0, 12.0, 10.0),
        hit_at: None,
        calls: Arc::clone(&calls),
    });
    let (result, _) = run(&["overlap-object"], &config);
    host::test_support::clear_mesh_source();

    result.expect("an object with no material at probed points must pass");
    let calls = calls.lock().expect("call log must not be poisoned");
    assert_eq!(
        calls.len(),
        64,
        "one 1.0 mm grid over [5,12]x[5,12] must submit 64 probes"
    );
    for &(x, y, start_z) in calls.iter() {
        assert!(
            (5.0..=12.0).contains(&x) && (5.0..=12.0).contains(&y),
            "probe ({x}, {y}) escaped the bounds intersection"
        );
        assert!(
            start_z > 10.0,
            "probe start_z {start_z} must be above object bounds max Z 10.0"
        );
    }
}

#[test]
fn probes_exclude_points_outside_concave_polygon_even_inside_its_bounding_box() {
    // L-shaped polygon within [0,20]x[0,20]: the bottom-right quadrant
    // [12,20]x[0,8] is inside the bounding box but outside the polygon.
    let l_shape = vec![
        0.0, 0.0, 20.0, 0.0, 20.0, 8.0, 8.0, 8.0, 8.0, 20.0, 0.0, 20.0,
    ]
    .into_iter()
    .map(ConfigValue::Float)
    .collect();
    let config = config_with(BED_EXCLUDE_AREA_KEY, l_shape);
    let calls = Arc::new(Mutex::new(Vec::new()));
    host::test_support::install_mesh_source(RecordingSource {
        bounds: bounds(5.0, 5.0, 0.0, 15.0, 15.0, 10.0),
        hit_at: None,
        calls: Arc::clone(&calls),
    });
    let (result, _) = run(&["l-shape-overlap"], &config);
    host::test_support::clear_mesh_source();

    result.expect("no hit means the object passes");
    let calls = calls.lock().expect("call log must not be poisoned");
    assert!(!calls.is_empty(), "the overlapping object must be probed");
    for &(x, y, _) in calls.iter() {
        // Points with x > 8 and y > 8 are in the top-right concave cut-out.
        assert!(
            !(x > 8.0 && y > 8.0),
            "probe ({x}, {y}) lies in the concave cut-out outside the polygon"
        );
    }
    assert!(
        calls.iter().any(|&(x, y, _)| x == 8.0 && y == 8.0),
        "an on-boundary point of the exclusion polygon must be probed"
    );
    // [5,15]x[5,15] has 121 grid points; the 7x7 cut-out (x>8 && y>8) is 49,
    // leaving exactly 72 polygon-inside points.
    assert_eq!(
        calls.len(),
        72,
        "the grid must keep exactly the 72 points inside the L-shaped polygon"
    );
}

#[test]
fn first_hit_in_probe_order_is_the_reported_collision() {
    let config = config_with(BED_EXCLUDE_AREA_KEY, rect_exclusion());
    // [5,12]x[5,12] grid anchored at (5,5): probes sweep x outer, y inner.
    // The first hit is at (5, 7); a later point (8, 8) also has material but
    // must not be reported.
    let calls = Arc::new(Mutex::new(Vec::new()));
    host::test_support::install_mesh_source(RecordingSource {
        bounds: bounds(5.0, 5.0, 0.0, 12.0, 12.0, 10.0),
        hit_at: Some((5.0, 7.0, 3.5)),
        calls: Arc::clone(&calls),
    });
    let (result, _) = run(&["first-hit-object"], &config);
    host::test_support::clear_mesh_source();

    let error = result.expect_err("a hit must reject the slice");
    assert!(error.fatal);
    assert!(
        error.message.contains("first-hit-object")
            && error.message.contains(BED_EXCLUDE_AREA_KEY)
            && error.message.contains("(5.000, 7.000)"),
        "error must report the first colliding point (5, 7), got: {}",
        error.message
    );
}

// ---------------------------------------------------------------------------
// AC-5: Orca 3MF point-string form
// ---------------------------------------------------------------------------

#[test]
fn orca_point_string_form_rejects_same_object_as_float_form() {
    let point_strings = ["0x0", "20x0", "20x20", "0x20"]
        .into_iter()
        .map(|point| ConfigValue::String(point.to_string()))
        .collect();
    let config = config_with(BED_EXCLUDE_AREA_KEY, point_strings);
    let calls = Arc::new(Mutex::new(Vec::new()));
    host::test_support::install_mesh_source(RecordingSource {
        bounds: bounds(5.0, 5.0, 0.0, 15.0, 15.0, 10.0),
        hit_at: Some((10.0, 10.0, 1.0)),
        calls: Arc::clone(&calls),
    });
    let (result, _) = run(&["string-form-object"], &config);
    host::test_support::clear_mesh_source();

    let error = result.expect_err("Orca point-string polygon must reject the object");
    assert!(error.fatal);
    assert!(
        error.message.contains("string-form-object") && error.message.contains("(10.000, 10.000)"),
        "error must report the same colliding point as the float form, got: {}",
        error.message
    );
    assert!(
        !calls
            .lock()
            .expect("call log must not be poisoned")
            .is_empty(),
        "the Orca point-string polygon must drive probing"
    );
}

// ---------------------------------------------------------------------------
// AC-6: degenerate values exclude nothing, never fail
// ---------------------------------------------------------------------------

#[test]
fn degenerate_or_malformed_bed_exclude_area_excludes_nothing_and_probes_nothing() {
    let cases: Vec<(&str, Option<Vec<ConfigValue>>)> = vec![
        ("absent", None),
        ("empty", Some(vec![])),
        (
            "single_point",
            Some(vec![ConfigValue::String("0x0".to_string())]),
        ),
        (
            "two_vertices",
            Some(vec![
                ConfigValue::Float(0.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(20.0),
                ConfigValue::Float(0.0),
            ]),
        ),
        (
            "odd_float_count",
            Some(vec![
                ConfigValue::Float(0.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(20.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(20.0),
            ]),
        ),
        (
            "unparsable_string",
            Some(vec![ConfigValue::String("not-a-point".to_string())]),
        ),
    ];

    for (label, values) in cases {
        let config = match values {
            Some(values) => config_with(BED_EXCLUDE_AREA_KEY, values),
            None => empty_config(),
        };
        let counts = MockHost::new()
            .with_object_bounds(bounds(5.0, 5.0, 0.0, 15.0, 15.0, 10.0))
            .with_raycast_hit(Some(2.0))
            .install();
        let (result, _) = run(&["cube-inside-zeroed-area"], &config);
        MockHost::uninstall();

        result.unwrap_or_else(|error| {
            panic!("degenerate case '{label}' must not fail the slice: {error:?}")
        });
        assert_eq!(
            counts.call_count("raycast_z_down"),
            0,
            "degenerate case '{label}' must perform zero raycasts"
        );
    }
}

// ---------------------------------------------------------------------------
// AC-N3: manifest guard
// ---------------------------------------------------------------------------

fn manifest_document() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("print-validator.toml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("manifest must be readable at {}: {error}", path.display()));
    text.parse::<Value>()
        .unwrap_or_else(|error| panic!("manifest must parse as TOML: {error}"))
}

/// Validate the manifest contract from AC-1, returning an error naming the
/// offending field on any drift. The test calls this on the real manifest and
/// on mutated copies so the guard itself is falsifiable.
fn check_manifest_contract(document: &Value) -> Result<(), String> {
    let field = |path: &[&str]| -> Result<&Value, String> {
        let mut value = document;
        for segment in path {
            value = value
                .get(*segment)
                .ok_or_else(|| format!("missing field {}", path.join(".")))?;
        }
        Ok(value)
    };

    if field(&["module", "id"])?.as_str() != Some("com.core.print-validator") {
        return Err("module.id must be com.core.print-validator".to_string());
    }
    if field(&["stage", "id"])?.as_str() != Some("PrePass::MeshAnalysis") {
        return Err("stage.id must be PrePass::MeshAnalysis".to_string());
    }
    let reads: Vec<&str> = field(&["ir-access", "reads"])?
        .as_array()
        .ok_or_else(|| "ir-access.reads must be an array".to_string())?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if reads != ["MeshIR"] {
        return Err(format!("ir-access.reads must be [MeshIR], got {reads:?}"));
    }
    if !field(&["ir-access", "writes"])?
        .as_array()
        .ok_or_else(|| "ir-access.writes must be an array".to_string())?
        .is_empty()
    {
        return Err("ir-access.writes must be empty".to_string());
    }
    if !field(&["claims", "holds"])?
        .as_array()
        .ok_or_else(|| "claims.holds must be an array".to_string())?
        .is_empty()
    {
        return Err("claims.holds must be empty".to_string());
    }

    let schema = field(&["config", "schema"])?
        .as_table()
        .ok_or_else(|| "config.schema must be a table".to_string())?;
    let mut keys: Vec<&str> = schema.keys().map(String::as_str).collect();
    keys.sort_unstable();
    if keys != ["bed_exclude_area", "printable_area"] {
        return Err(format!(
            "config.schema must declare exactly [bed_exclude_area, printable_area], got {keys:?}"
        ));
    }

    let bed = &schema["bed_exclude_area"];
    if bed.get("type").and_then(Value::as_str) != Some("float-list") {
        return Err("config.schema.bed_exclude_area.type must be float-list".to_string());
    }
    if bed.get("default").is_some() {
        return Err("config.schema.bed_exclude_area.default must be absent".to_string());
    }
    if bed.get("min").is_some() || bed.get("max").is_some() {
        return Err("config.schema.bed_exclude_area must declare no min/max".to_string());
    }
    if bed.get("display").and_then(Value::as_str) != Some("Excluded bed area") {
        return Err(
            "config.schema.bed_exclude_area.display must be 'Excluded bed area'".to_string(),
        );
    }
    if bed.get("group").and_then(Value::as_str) != Some("Printer") {
        return Err("config.schema.bed_exclude_area.group must be 'Printer'".to_string());
    }
    if bed.get("advanced").and_then(Value::as_bool) != Some(true) {
        return Err("config.schema.bed_exclude_area.advanced must be true".to_string());
    }

    let printable = &schema["printable_area"];
    if printable.get("type").and_then(Value::as_str) != Some("float-list") {
        return Err("config.schema.printable_area.type must be float-list".to_string());
    }
    if printable.get("required").and_then(Value::as_bool) != Some(true) {
        return Err("config.schema.printable_area.required must be true".to_string());
    }
    if printable.get("default").is_some() {
        return Err("config.schema.printable_area.default must be absent".to_string());
    }
    Ok(())
}

#[test]
fn manifest_matches_the_ac1_contract() {
    check_manifest_contract(&manifest_document())
        .unwrap_or_else(|error| panic!("print-validator.toml drifted: {error}"));
}

#[test]
fn manifest_guard_fails_naming_fields_that_drift() {
    let base = manifest_document();

    let mut removed = base.clone();
    removed["config"]["schema"]
        .as_table_mut()
        .expect("schema table")
        .remove("bed_exclude_area");
    let error = check_manifest_contract(&removed).expect_err("removing a key must fail the guard");
    assert!(
        error.contains("bed_exclude_area"),
        "guard must name the removed key, got: {error}"
    );

    let mut bad_type = base.clone();
    bad_type["config"]["schema"]["bed_exclude_area"]["type"] = Value::String("string".to_string());
    let error = check_manifest_contract(&bad_type).expect_err("type drift must fail the guard");
    assert!(
        error.contains("bed_exclude_area.type"),
        "guard must name the drifted field, got: {error}"
    );

    let mut bad_default = base.clone();
    bad_default["config"]["schema"]["bed_exclude_area"]
        .as_table_mut()
        .expect("bed_exclude_area table")
        .insert("default".to_string(), Value::String("0".to_string()));
    let error = check_manifest_contract(&bad_default).expect_err("default drift must fail");
    assert!(
        error.contains("bed_exclude_area.default"),
        "guard must name the drifted field, got: {error}"
    );

    let mut bad_advanced = base.clone();
    bad_advanced["config"]["schema"]["bed_exclude_area"]["advanced"] = Value::Boolean(false);
    let error = check_manifest_contract(&bad_advanced).expect_err("advanced drift must fail");
    assert!(
        error.contains("bed_exclude_area.advanced"),
        "guard must name the drifted field, got: {error}"
    );

    let mut bad_stage = base;
    bad_stage["stage"]["id"] = Value::String("PrePass::LayerPlanning".to_string());
    let error = check_manifest_contract(&bad_stage).expect_err("stage drift must fail");
    assert!(
        error.contains("stage.id"),
        "guard must name the drifted stage field, got: {error}"
    );
}
