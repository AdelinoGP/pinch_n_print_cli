//! AC-9 (manifest schema ownership) and AC-N5 (disabled generator identity)
//! for packet `orca-feature-gaps_10_fuzzy-skin-noise-modules`, plus the AC-11
//! shared-core structure proof.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
use slicer_ir::{
    ConfigView, ExtrusionPath3D, LoopType, Point3WithWidth, WallBoundaryType, WallFeatureFlags,
    WallLoop, WidthProfile,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::ConfigViewBuilder;
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, wall_loop_base};
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

const SIX_MANIFESTS: [&str; 6] = [
    "fuzzy-skin",
    "perlin-fuzzy-skin",
    "billow-fuzzy-skin",
    "ridged-multi-fuzzy-skin",
    "voronoi-fuzzy-skin",
    "ripple-fuzzy-skin",
];

fn core_modules_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules")
        .canonicalize()
        .expect("core-modules directory must exist")
}

fn manifest_path(stem: &str) -> PathBuf {
    core_modules_root().join(stem).join(format!("{stem}.toml"))
}

fn parse_manifest(stem: &str) -> toml::Value {
    let path = manifest_path(stem);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    toml::from_str(&text).unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()))
}

fn schema_table(manifest: &toml::Value) -> &toml::map::Map<String, toml::Value> {
    manifest
        .get("config")
        .and_then(|config| config.get("schema"))
        .and_then(toml::Value::as_table)
        .expect("manifest must carry [config.schema]")
}

fn holds(manifest: &toml::Value) -> Vec<String> {
    manifest
        .get("claims")
        .and_then(|claims| claims.get("holds"))
        .and_then(toml::Value::as_array)
        .expect("[claims].holds array")
        .iter()
        .map(|value| value.as_str().expect("claim string").to_owned())
        .collect()
}

#[test]
fn noise_type_is_a_host_selector_declared_in_no_manifest() {
    // Host row: enum wire type, six canonical values, default classic, selector.
    let row = HOST_RUNTIME_KEYS
        .iter()
        .find(|row| row.key == "fuzzy_skin_noise_type")
        .expect("HOST_RUNTIME_KEYS must declare fuzzy_skin_noise_type");
    assert_eq!(row.meta.wire_type, Some("enum"));
    assert_eq!(
        row.meta.values,
        [
            "classic",
            "perlin",
            "billow",
            "ridgedmulti",
            "voronoi",
            "ripple"
        ]
        .as_slice()
    );
    assert_eq!(row.default, Some("classic"));
    assert!(
        row.selector,
        "fuzzy_skin_noise_type must be a host selector"
    );

    // No module manifest (the six holders or any other core module) declares it.
    let modules_dir = core_modules_root();
    let mut checked = 0_usize;
    for entry in fs::read_dir(&modules_dir).expect("read core-modules") {
        let dir = entry.expect("dir entry").path();
        if !dir.is_dir() {
            continue;
        }
        let Some(stem) = dir.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let path = dir.join(format!("{stem}.toml"));
        if !path.is_file() {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read manifest");
        let manifest: toml::Value = toml::from_str(&text).expect("parse manifest");
        let schema = schema_table(&manifest);
        assert!(
            !schema.contains_key("fuzzy_skin_noise_type"),
            "{stem}.toml must not declare host-side selection key fuzzy_skin_noise_type"
        );
        checked += 1;
    }
    assert!(checked >= SIX_MANIFESTS.len());
}

#[test]
fn coherent_noise_parameters_and_ripple_keys_have_identical_declarations() {
    let coherent = [
        "perlin-fuzzy-skin",
        "billow-fuzzy-skin",
        "ridged-multi-fuzzy-skin",
        "voronoi-fuzzy-skin",
    ];
    let expected = [
        ("fuzzy_skin_scale", "float", "1.0"),
        ("fuzzy_skin_octaves", "int", "4"),
        ("fuzzy_skin_persistence", "float", "0.5"),
    ];
    let mut reference: Option<BTreeMap<String, toml::Value>> = None;
    for stem in coherent {
        let manifest = parse_manifest(stem);
        let schema = schema_table(&manifest);
        for (key, expected_type, expected_default) in expected {
            let spec = schema
                .get(key)
                .unwrap_or_else(|| panic!("{stem}.toml must declare {key}"));
            assert_eq!(
                spec.get("type").and_then(toml::Value::as_str),
                Some(expected_type),
                "{stem}.{key}.type"
            );
            assert_eq!(
                spec.get("default")
                    .and_then(toml::Value::as_float)
                    .or_else(|| {
                        spec.get("default")
                            .and_then(toml::Value::as_integer)
                            .map(|value| value as f64)
                    }),
                Some(expected_default.parse::<f64>().expect("numeric default")),
                "{stem}.{key}.default"
            );
        }
        let projection: BTreeMap<String, toml::Value> = expected
            .iter()
            .map(|(key, _, _)| {
                (
                    (*key).to_string(),
                    schema.get(*key).expect("checked above").clone(),
                )
            })
            .collect();
        match &reference {
            None => reference = Some(projection),
            Some(reference) => assert_eq!(
                &projection, reference,
                "{stem} must declare the three noise parameters identically to the other coherent generators"
            ),
        }
        // Bounds match canonical PrintConfigDef.
        let scale = schema.get("fuzzy_skin_scale").expect("scale");
        assert_eq!(scale.get("min").and_then(toml::Value::as_float), Some(0.1));
        assert_eq!(
            scale.get("max").and_then(toml::Value::as_float),
            Some(500.0)
        );
        let octaves = schema.get("fuzzy_skin_octaves").expect("octaves");
        assert_eq!(
            octaves.get("min").and_then(toml::Value::as_integer),
            Some(1)
        );
        assert_eq!(
            octaves.get("max").and_then(toml::Value::as_integer),
            Some(10)
        );
        let persistence = schema.get("fuzzy_skin_persistence").expect("persistence");
        assert_eq!(
            persistence.get("min").and_then(toml::Value::as_float),
            Some(0.01)
        );
        assert_eq!(
            persistence.get("max").and_then(toml::Value::as_float),
            Some(1.0)
        );
    }

    // Ripple keys are declared only on ripple-fuzzy-skin.
    let ripple_keys = [
        "fuzzy_skin_ripples_per_layer",
        "fuzzy_skin_ripple_offset",
        "fuzzy_skin_layers_between_ripple_offset",
    ];
    for stem in SIX_MANIFESTS {
        let manifest = parse_manifest(stem);
        let schema = schema_table(&manifest);
        for key in ripple_keys {
            assert_eq!(
                schema.contains_key(key),
                stem == "ripple-fuzzy-skin",
                "{stem}.toml: ripple key {key} must be declared only on ripple-fuzzy-skin"
            );
        }
        if stem == "fuzzy-skin" {
            for (key, _, _) in expected {
                assert!(
                    !schema.contains_key(key),
                    "classic fuzzy-skin.toml must not declare {key} (UniformNoise ignores all three)"
                );
            }
        }
    }

    // Every generator holder declares the shared claim and stage.
    for stem in SIX_MANIFESTS {
        let manifest = parse_manifest(stem);
        assert!(
            holds(&manifest)
                .iter()
                .any(|claim| claim == "claim:fuzzy-skin-generator"),
            "{stem} must hold claim:fuzzy-skin-generator"
        );
        assert_eq!(
            manifest
                .get("stage")
                .and_then(|stage| stage.get("id"))
                .and_then(toml::Value::as_str),
            Some("Layer::PerimetersPostProcess")
        );
    }
}

fn pt(x: f32, y: f32, z: f32, width: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width,
        flow_factor: 1.0,
        ..Default::default()
    }
}

fn square_points(z: f32, width: f32) -> Vec<Point3WithWidth> {
    vec![
        pt(0.0, 0.0, z, width),
        pt(10.0, 0.0, z, width),
        pt(10.0, 10.0, z, width),
        pt(0.0, 10.0, z, width),
        pt(0.0, 0.0, z, width),
    ]
}

fn make_wall(loop_type: LoopType, perimeter_index: u32, points: Vec<Point3WithWidth>) -> WallLoop {
    let widths: Vec<f32> = points.iter().map(|point| point.width).collect();
    let flags = vec![WallFeatureFlags::default(); points.len()];
    let mut wall = wall_loop_base(loop_type, WallBoundaryType::ExteriorSurface);
    wall.perimeter_index = perimeter_index;
    let role = wall.path.role.clone();
    wall.path = ExtrusionPath3D {
        points,
        ..extrusion_path3d_base(role)
    };
    wall.width_profile = WidthProfile { widths };
    wall.feature_flags = flags;
    wall
}

fn gate_walls() -> Vec<WallLoop> {
    vec![
        make_wall(LoopType::Outer, 0, square_points(0.4, 0.4)),
        make_wall(LoopType::Inner, 1, square_points(0.4, 0.4)),
        make_wall(LoopType::Hole, 0, square_points(0.4, 0.4)),
        make_wall(LoopType::Hole, 1, square_points(0.4, 0.4)),
    ]
}

fn region_with_walls(walls: Vec<WallLoop>) -> PerimeterRegionView {
    let mut view = PerimeterRegionView::default();
    view.set_object_id("obj-0".to_string());
    view.set_region_id(0);
    view.set_wall_loops(walls);
    view.set_infill_areas(vec![]);
    view.set_seam_candidates(vec![]);
    view.set_resolved_seam(None);
    view
}

fn common_config() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", 0.3)
        .float("fuzzy_skin_point_distance", 0.4)
        .string("fuzzy_skin", "disabled_fuzzy")
        .bool("fuzzy_skin_first_layer", false)
        .string("fuzzy_skin_mode", "displacement")
}

fn coerced_config() -> ConfigView {
    common_config()
        .float("fuzzy_skin_scale", 1.0)
        .int("fuzzy_skin_octaves", 4)
        .float("fuzzy_skin_persistence", 0.5)
        .build()
}

fn ripple_config() -> ConfigView {
    common_config()
        .int("fuzzy_skin_ripples_per_layer", 15)
        .float("fuzzy_skin_ripple_offset", 50.0)
        .int("fuzzy_skin_layers_between_ripple_offset", 1)
        .build()
}

fn assert_disabled_emits_identity<M: LayerModule>(name: &str, config: &ConfigView) {
    let module = M::from_config(config)
        .unwrap_or_else(|error| panic!("{name} must bind its manifest-default config: {error:?}"));
    let walls = gate_walls();
    for layer_index in [0_u32, 1] {
        let regions = vec![region_with_walls(walls.clone())];
        let mut output = PerimeterOutputBuilder::new();
        module
            .run_wall_postprocess(layer_index, &regions, &mut output, config)
            .unwrap_or_else(|error| panic!("{name} layer {layer_index} run failed: {error:?}"));
        assert_eq!(
            output.wall_loops(),
            walls.as_slice(),
            "{name} with fuzzy_skin=disabled_fuzzy must emit every wall loop byte-identical at layer {layer_index}"
        );
    }
}

#[test]
fn disabled_fuzzy_generator_choice_never_enables_fuzzing_for_any_module() {
    assert_disabled_emits_identity::<fuzzy_skin::FuzzySkinModule>(
        "fuzzy-skin",
        &common_config().build(),
    );
    let coherent = coerced_config();
    assert_disabled_emits_identity::<perlin_fuzzy_skin::PerlinFuzzySkin>(
        "perlin-fuzzy-skin",
        &coherent,
    );
    assert_disabled_emits_identity::<billow_fuzzy_skin::BillowFuzzySkin>(
        "billow-fuzzy-skin",
        &coherent,
    );
    assert_disabled_emits_identity::<ridged_multi_fuzzy_skin::RidgedMultiFuzzySkin>(
        "ridged-multi-fuzzy-skin",
        &coherent,
    );
    assert_disabled_emits_identity::<voronoi_fuzzy_skin::VoronoiFuzzySkin>(
        "voronoi-fuzzy-skin",
        &coherent,
    );
    assert_disabled_emits_identity::<ripple_fuzzy_skin::RippleFuzzySkin>(
        "ripple-fuzzy-skin",
        &ripple_config(),
    );
}

// test-quality: AC-11 shared-core proof is a source-structure assertion over the six module lib.rs files (single shared entry point, no private copy of the resampling walk).
#[test]
fn all_six_generator_modules_call_the_shared_core_without_copying_the_walk() {
    let root = core_modules_root();
    for stem in SIX_MANIFESTS {
        let path = root.join(stem).join("src/lib.rs");
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let core_lines = source
            .lines()
            .filter(|line| line.contains("fuzzy_skin_core::"))
            .count();
        assert!(
            core_lines >= 1,
            "{stem}/src/lib.rs must reference the shared fuzzy-skin-core entry point (AC-11)"
        );
        assert_eq!(
            source.matches("run_wall_postprocess_with(").count(),
            1,
            "{stem}/src/lib.rs must have exactly one call to the shared entry point"
        );
        for private_walk_marker in [
            "while dist < seg_len",
            "fn apply_fuzzy_skin",
            "let mut out_points",
        ] {
            assert!(
                !source.contains(private_walk_marker),
                "{stem}/src/lib.rs must not keep a private copy of the resampling walk ({private_walk_marker})"
            );
        }
    }
}
