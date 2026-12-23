//! AC-6: the real visual-debug model-source pipeline over the committed
//! single-range fixture.
//!
//! Drives `run_visual_debug` (not the CLI binary) on
//! `resources/layer_range_one_range.3mf`, selecting a `Layer::Slice` silhouette
//! that spans layers below, inside, and above the fixture's `[0.4, 0.8)`
//! `layer_height = 0.1` range. The bundle must succeed, write a manifest with
//! non-empty rendered layers, and report the range-derived mixed schedule
//! `[0.2, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0]` — never the uniform
//! `[0.2, 0.4, 0.6, 0.8, 1.0]` grid the same model produces without its range.
//!
//! The manifest Z sequence is compared element-by-element against literal
//! expectations; no assertion derives its schedule from the produced bundle.

use std::fs;
use std::path::{Path, PathBuf};

use pnp_cli::visual_debug::{
    run_visual_debug, validate_request, FrameMode, LayerSelector, TapSelector, ValidationError,
    VisualDebugRequest, VisualDebugSource, VisualizationSpec,
};
use serde_json::Value;
use tempfile::TempDir;

/// The fixture's range-derived schedule, as literal millimetre layer tops.
const EXPECTED_SCHEDULE: [f64; 7] = [0.2, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0];
/// The uniform grid the same model produces when the range is ignored.
const UNIFORM_SCHEDULE: [f64; 5] = [0.2, 0.4, 0.6, 0.8, 1.0];

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/pnp-cli has a parent")
        .parent()
        .expect("workspace root above crates/")
        .to_path_buf()
}

fn fixture_model() -> PathBuf {
    workspace_root()
        .join("resources")
        .join("layer_range_one_range.3mf")
}

fn module_dir() -> PathBuf {
    workspace_root().join("modules").join("core-modules")
}

/// The fixture 3MF carries no `Metadata/project_settings.config`, so the model
/// request needs one sidecar the base scalars can be stated in. Only the base
/// heights are written here: the range's own `layer_height = 0.1` comes from
/// the fixture's `Metadata/layer_config_ranges.xml`, which is the input under
/// test.
fn write_base_config(dir: &Path) -> PathBuf {
    let path = dir.join("config.json");
    fs::write(
        &path,
        r#"{"layer_height": 0.2, "initial_layer_print_height": 0.2}"#,
    )
    .expect("write base config");
    path
}

fn request(config: PathBuf, schema_version: &str) -> VisualDebugRequest {
    // exhaustive: layer-range fixture request-boundary fixture
    VisualDebugRequest {
        schema_version: schema_version.to_string(),
        source: VisualDebugSource::Model {
            model: Some(fixture_model()),
            config: Some(config),
            module_dirs: vec![module_dir()],
            path: None,
        },
        // A range spanning below, inside, and above `[0.4, 0.8)`: the fixture
        // model is 1.0 mm tall, so 0..=11 covers every scheduled layer.
        layers: vec![LayerSelector::Range { start: 0, end: 11 }],
        taps: vec![TapSelector::Name("Layer::Slice".to_string())],
        visualizations: vec![VisualizationSpec::Detail {
            kind: "silhouette".to_string(),
            options: serde_json::json!({"view": "front"}),
        }],
        resolution_scale: 1,
        gcode_line_width_mm: None,
        frame: FrameMode::Model,
    }
}

fn manifest_at(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("manifest.json should exist"))
        .expect("manifest.json should be valid JSON")
}

/// Read a manifest's `scheduled_layer_zs` array as millimetre layer tops.
/// Panics with the named expectation when the key is absent, which is itself
/// the assertion AC-12 makes against the pre-fix 1.4.0 gate.
fn scheduled_layer_zs_of(manifest: &Value) -> Vec<f64> {
    manifest["scheduled_layer_zs"]
        .as_array()
        .expect("the model bundle must carry scheduled_layer_zs")
        .iter()
        .map(|value| {
            value
                .as_f64()
                .expect("scheduled_layer_zs entries must be numbers")
        })
        .collect()
}

#[test]
fn layer_range_fixture_changes_real_visual_debug_z_schedule() {
    let tmp = TempDir::new().expect("temporary output directory");
    let config = write_base_config(tmp.path());
    let output = tmp.path().join("bundle");

    let manifest_path = run_visual_debug(request(config, "1.3.0"), &output, false)
        .expect("the single-range fixture must render a real visual-debug bundle");
    let manifest = manifest_at(&manifest_path);

    assert_eq!(
        manifest["schema_version"], "1.3.0",
        "the bundle must record the declared schema version"
    );

    // The bundle must be a real bundle: non-empty rendered layers and their
    // PNGs on disk.
    let images = manifest["images"]
        .as_array()
        .expect("manifest images must be an array");
    assert!(
        !images.is_empty(),
        "the silhouette request must render at least one image"
    );
    let layers_rendered = images[0]["layers_rendered"]
        .as_array()
        .expect("a silhouette entry must carry layers_rendered ranges");
    assert!(
        !layers_rendered.is_empty(),
        "the silhouette must record the layers it rendered"
    );
    let png_path = images[0]["png_path"]
        .as_str()
        .expect("the silhouette entry must carry a string png_path");
    let png_file = output.join(png_path);
    assert!(
        png_file.is_file() && fs::metadata(&png_file).expect("png metadata").len() > 0,
        "the manifest's silhouette PNG must exist and be non-empty: {}",
        png_file.display()
    );

    // The schedule is the range-derived mixed sequence, compared literally.
    let scheduled = scheduled_layer_zs_of(&manifest);

    assert_eq!(
        scheduled.len(),
        EXPECTED_SCHEDULE.len(),
        "the fixture's [0.4, 0.8) layer_height = 0.1 range must yield the mixed \
         schedule; got {scheduled:?}"
    );
    for (index, (actual, expected)) in scheduled.iter().zip(EXPECTED_SCHEDULE).enumerate() {
        assert!(
            (actual - expected).abs() < 1.0e-5,
            "scheduled_layer_zs[{index}] must be {expected}, got {actual} \
             (full schedule {scheduled:?})"
        );
    }
    assert_ne!(
        scheduled, UNIFORM_SCHEDULE,
        "the range-derived schedule must differ from the uniform grid \
         {UNIFORM_SCHEDULE:?}; got {scheduled:?}"
    );
    assert!(
        scheduled.iter().any(|value| (value - 0.5).abs() < 1.0e-5),
        "the schedule must contain the range's 0.1 mm step top 0.5, which the \
         uniform grid never reaches; got {scheduled:?}"
    );
}

/// AC-12 (packet 09, step 12): `scheduled_layer_zs` is emitted for a 1.4.0
/// model bundle. The pre-fix gate in `run_model_source` was an exact
/// `schema_version == "1.3.0"` comparison, so a 1.4.0 request silently lost
/// the field the same request carries at 1.3.0 — the defect this criterion
/// pins. The 1.4.0 schedule must equal the literal fixture schedule (one
/// entry per scheduled layer) and the same request's 1.3.0 schedule.
///
/// RED (pre-fix, recorded in target/test-output.step12-red.log): the 1.4.0
/// manifest carries no `scheduled_layer_zs` key at all, so
/// `scheduled_layer_zs_of`'s expectation fails with
/// "the model bundle must carry scheduled_layer_zs".
#[test]
fn scheduled_layer_zs_is_emitted_for_schema_1_4() {
    let tmp = TempDir::new().expect("temporary output directory");
    let config = write_base_config(tmp.path());

    let manifest_1_4_path = run_visual_debug(
        request(config.clone(), "1.4.0"),
        &tmp.path().join("bundle-1_4"),
        false,
    )
    .expect("the 1.4.0 silhouette request must render a real bundle");
    let scheduled_1_4 = scheduled_layer_zs_of(&manifest_at(&manifest_1_4_path));

    // Literal expectation, one entry per scheduled layer of the fixture.
    assert_eq!(
        scheduled_1_4.len(),
        EXPECTED_SCHEDULE.len(),
        "the 1.4.0 bundle must carry one scheduled_layer_zs entry per scheduled \
         layer; got {scheduled_1_4:?}"
    );
    for (index, (actual, expected)) in scheduled_1_4.iter().zip(EXPECTED_SCHEDULE).enumerate() {
        assert!(
            (actual - expected).abs() < 1.0e-5,
            "1.4.0 scheduled_layer_zs[{index}] must be {expected}, got {actual} \
             (full schedule {scheduled_1_4:?})"
        );
    }

    // And it must match what the same request produces at 1.3.0.
    let manifest_1_3_path = run_visual_debug(
        request(config, "1.3.0"),
        &tmp.path().join("bundle-1_3"),
        false,
    )
    .expect("the 1.3.0 silhouette request must render a real bundle");
    let scheduled_1_3 = scheduled_layer_zs_of(&manifest_at(&manifest_1_3_path));
    assert_eq!(
        scheduled_1_4, scheduled_1_3,
        "the 1.4.0 bundle must carry the same schedule the same request produces at 1.3.0"
    );
}

/// AC-N7 (packet 09, step 12): the version boundary is unchanged at its
/// edges — a 1.2.0 request's manifest has no `scheduled_layer_zs` key at all
/// (not `null`), a 1.3.0 request's does, and `schema_supported` still
/// rejects "1.5.0" with the same validation error it rejects "0.9.0" with.
#[test]
fn scheduled_layer_zs_is_absent_below_1_3() {
    let tmp = TempDir::new().expect("temporary output directory");
    let config = write_base_config(tmp.path());

    // 1.2.0: no key at all — not null, not an empty array.
    let manifest_1_2_path = run_visual_debug(
        request(config.clone(), "1.2.0"),
        &tmp.path().join("bundle-1_2"),
        false,
    )
    .expect("the 1.2.0 silhouette request must render a real bundle");
    let manifest_1_2 = manifest_at(&manifest_1_2_path);
    assert!(
        manifest_1_2.get("scheduled_layer_zs").is_none(),
        "a 1.2.0 manifest must carry no scheduled_layer_zs key at all, got {:?}",
        manifest_1_2.get("scheduled_layer_zs")
    );

    // 1.3.0: the key is present and carries the fixture schedule.
    let manifest_1_3_path = run_visual_debug(
        request(config.clone(), "1.3.0"),
        &tmp.path().join("bundle-1_3"),
        false,
    )
    .expect("the 1.3.0 silhouette request must render a real bundle");
    let scheduled_1_3 = scheduled_layer_zs_of(&manifest_at(&manifest_1_3_path));
    assert_eq!(
        scheduled_1_3.len(),
        EXPECTED_SCHEDULE.len(),
        "a 1.3.0 manifest must carry the fixture schedule; got {scheduled_1_3:?}"
    );

    // Unsupported versions are rejected with the same named error on both
    // sides of the supported line. `validate_request` rejects the schema
    // version before any filesystem access, so the config path is never read.
    for rejected in ["0.9.0", "1.5.0"] {
        assert!(
            matches!(
                validate_request(request(config.clone(), rejected))
                    .expect_err("an unsupported schema_version must fail validation"),
                ValidationError::SchemaVersion
            ),
            "schema_version {rejected} must be rejected with ValidationError::SchemaVersion"
        );
    }
}
