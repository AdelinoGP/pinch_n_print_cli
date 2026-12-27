#![allow(missing_docs)]
//! Packet `orca-feature-gaps_17_support-support-keys` AC-4, AC-6, AC-N2 and
//! AC-N3 for the traditional support planner.
//!
//! Canonical ground:
//! * `Support/SupportCommon.cpp` / `SupportMaterial.cpp` — the object's
//!   first-layer trim uses `support_object_first_layer_gap`; every other
//!   layer uses `support_object_xy_distance`.
//! * `Slicing.cpp` `SlicingParameters::create_from_config` — `gap_object_support
//!   = support_bottom_z_distance`, snapped to a whole number of object layers
//!   when `independent_support_layer_height` is false; model-terminated columns
//!   stop that gap above the model surface, plate-terminated columns have no
//!   gap.
//! * `Support/SupportMaterial.cpp` `PrintObjectSupportMaterial::
//!   top_contact_layers` — the small-overhang cluster filter (`line_width`
//!   dilation/erosion, cantilever exemption) runs in the host contact set, not
//!   in the planner.

use std::collections::{BTreeSet, HashMap};

use slicer_core::algos::overhang_annotation::{
    detect_support_contacts_with_annotations, SupportContactParams,
};
use slicer_core::polygon_ops::intersection_ex;
use slicer_ir::{ConfigKey, ConfigValue, ConfigView, ExPolygon, Point2, Polygon};
use slicer_sdk::prepass_builders::SupportGeometryOutput;
use slicer_sdk::prepass_types::{
    LayerPlanView, LayerPlanViewEntry, MeshObjectView, RegionSegmentationView,
    RegionSegmentationViewEntry, RegionSourceOrigin, SupportAnalysisCandidate,
    SupportAnalysisGeometryEntry, SupportAnalysisView, SupportFamilyAssignment,
    SupportGeometryView,
};
use slicer_sdk::traits::PrepassModule;
use toml::Value;
use traditional_support_planner::SupportPlanner;

const OBJECT_ID: &str = "gap-keys";

fn rect(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> ExPolygon {
    let p = |x: f32, y: f32| Point2::from_mm(x, y);
    ExPolygon {
        contour: Polygon {
            points: vec![
                p(min_x, min_y),
                p(max_x, min_y),
                p(max_x, max_y),
                p(min_x, max_y),
            ],
        },
        holes: Vec::new(),
    }
}

fn contact_region() -> ExPolygon {
    rect(0.0, 0.0, 4.0, 4.0)
}

fn area_mm2(polys: &[ExPolygon]) -> f32 {
    polys
        .iter()
        .map(|poly| {
            let pts = &poly.contour.points;
            let mut acc = 0.0_f64;
            for i in 0..pts.len() {
                let a = pts[i];
                let b = pts[(i + 1) % pts.len()];
                let (ax, ay) = (
                    slicer_ir::units_to_mm(a.x) as f64,
                    slicer_ir::units_to_mm(a.y) as f64,
                );
                let (bx, by) = (
                    slicer_ir::units_to_mm(b.x) as f64,
                    slicer_ir::units_to_mm(b.y) as f64,
                );
                acc += ax * by - bx * ay;
            }
            (acc / 2.0).abs() as f32
        })
        .sum()
}

fn config_value_map(overrides: &[(&str, ConfigValue)]) -> ConfigView {
    let mut values = HashMap::<ConfigKey, ConfigValue>::new();
    for (key, value) in [
        ("enable_support", ConfigValue::Bool(true)),
        ("support_family", ConfigValue::String("traditional".into())),
        ("support_interface_top_layers", ConfigValue::Int(2)),
        ("support_interface_bottom_layers", ConfigValue::Int(1)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        ("support_top_z_distance", ConfigValue::Float(0.2)),
        ("support_layer_height_mm", ConfigValue::Float(0.0)),
        ("independent_support_layer_height", ConfigValue::Bool(true)),
        ("support_object_xy_distance", ConfigValue::Float(0.35)),
        ("support_object_first_layer_gap", ConfigValue::Float(0.2)),
        ("support_bottom_z_distance", ConfigValue::Float(0.2)),
        ("line_width", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("support_line_width", ConfigValue::Float(0.0)),
    ] {
        values.insert(key.into(), value);
    }
    for (key, value) in overrides {
        values.insert((*key).into(), value.clone());
    }
    ConfigView::from_map(values)
}

fn planner_config(overrides: &[(&str, ConfigValue)]) -> ConfigView {
    config_value_map(overrides)
}

fn layer_plan() -> LayerPlanView {
    LayerPlanView {
        layers: (0..10)
            .map(|i| LayerPlanViewEntry {
                global_layer_index: i,
                z: (i as f32 + 1.0) * 0.2,
                effective_layer_height: 0.2,
            })
            .collect(),
    }
}

fn regions() -> RegionSegmentationView {
    RegionSegmentationView {
        entries: (0..10)
            .map(|layer_index| RegionSegmentationViewEntry {
                object_id: OBJECT_ID.into(),
                layer_index,
                region_origins: vec![RegionSourceOrigin {
                    region_id: "0".into(),
                    ..Default::default()
                }],
            })
            .collect(),
        region_support_configs: vec![],
    }
}

fn object() -> MeshObjectView {
    MeshObjectView {
        object_id: OBJECT_ID.into(),
        ..Default::default()
    }
}

fn assignment() -> SupportFamilyAssignment {
    SupportFamilyAssignment {
        object_id: OBJECT_ID.into(),
        region_id: "0".into(),
        family_id: "traditional".into(),
        variant_chain: vec![],
    }
}

fn run_with(
    config: ConfigView,
    candidate_layer: u32,
    geometry: Vec<ExPolygon>,
    occupancy: Vec<(u32, ExPolygon)>,
    termination_surfaces: Vec<(u32, ExPolygon)>,
) -> SupportGeometryOutput {
    let analysis = SupportAnalysisView {
        candidates: vec![SupportAnalysisCandidate {
            id: 1,
            object_id: OBJECT_ID.into(),
            region_id: "0".into(),
            global_layer_index: candidate_layer,
            z_units: slicer_ir::mm_to_units((candidate_layer as f32 + 1.0) * 0.2),
            geometry,
            ..Default::default()
        }],
        model_occupancy: occupancy
            .into_iter()
            .map(|(layer, polygon)| SupportAnalysisGeometryEntry {
                global_support_layer_index: layer,
                object_id: OBJECT_ID.into(),
                region_id: "0".into(),
                polygons: vec![polygon],
                ..Default::default()
            })
            .collect(),
        termination_surfaces: termination_surfaces
            .into_iter()
            .map(|(layer, polygon)| SupportAnalysisGeometryEntry {
                global_support_layer_index: layer,
                object_id: OBJECT_ID.into(),
                region_id: "0".into(),
                polygons: vec![polygon],
                ..Default::default()
            })
            .collect(),
        family_assignments: vec![assignment()],
        ..Default::default()
    };
    let planner = SupportPlanner::from_config(&config).expect("from_config");
    let mut output = SupportGeometryOutput::new();
    planner
        .run_support_geometry_with_analysis(
            &[object()],
            &layer_plan(),
            &regions(),
            &analysis,
            &SupportGeometryView::default(),
            &mut output,
            &config,
        )
        .expect("run_support_geometry_with_analysis");
    output
}

fn layer_area(output: &SupportGeometryOutput, layer: i32) -> f32 {
    let mut polygons = Vec::new();
    for entry in output.entries() {
        if entry.global_layer_index != layer || entry.decline_reason.is_some() {
            continue;
        }
        for role in &entry.roles {
            polygons.extend(role.regions.iter().cloned());
        }
    }
    area_mm2(&polygons)
}

fn emitted_layers(output: &SupportGeometryOutput) -> BTreeSet<i32> {
    output
        .entries()
        .iter()
        .filter(|entry| entry.decline_reason.is_none())
        .map(|entry| entry.global_layer_index)
        .collect()
}

fn entries_above_layer(
    output: &SupportGeometryOutput,
    layer: i32,
) -> Vec<&slicer_sdk::prepass_types::SupportPlanEntry> {
    output
        .entries()
        .iter()
        .filter(|entry| entry.global_layer_index > layer)
        .collect()
}

/// AC-4: with `support_object_first_layer_gap = 1.0` and
/// `support_object_xy_distance = 0.35`, layer 0 is trimmed against occupancy
/// inflated by 1.0 instead of 0.35, so its support area is strictly smaller
/// than the same run at gap 0.35. Layer 1 uses the XY distance in both runs
/// and every layer above 0 is byte-identical. A column that never reaches the
/// object is identical at both values.
#[test]
fn first_layer_gap_overrides_xy_distance_on_layer_zero_only() {
    // Occupancy [0,2]x[0,4] overlaps the 4x4 column on the left half.
    // Layer 0 clearance 0.35 leaves x in [2.35, 4] (area 1.65*4 = 6.6 mm^2);
    // clearance 1.0 leaves x in [3.0, 4] (area 1.0*4 = 4.0 mm^2).
    // Layer 1 always uses xy = 0.35 -> 6.6 mm^2 in both runs.
    let occupancy = vec![(0, rect(0.0, 0.0, 2.0, 4.0)), (1, rect(0.0, 0.0, 2.0, 4.0))];
    let run = |gap: f64| {
        run_with(
            planner_config(&[("support_object_first_layer_gap", ConfigValue::Float(gap))]),
            8,
            vec![contact_region()],
            occupancy.clone(),
            vec![],
        )
    };
    let gap_035 = run(0.35);
    let gap_10 = run(1.0);

    let layer0_035 = layer_area(&gap_035, 0);
    let layer0_10 = layer_area(&gap_10, 0);
    assert!(
        (layer0_035 - 6.6).abs() < 0.05,
        "gap 0.35 leaves 1.65 x 4 = 6.6 mm^2 on layer 0, got {layer0_035}"
    );
    assert!(
        (layer0_10 - 4.0).abs() < 0.05,
        "gap 1.0 leaves 1.0 x 4 = 4.0 mm^2 on layer 0, got {layer0_10}"
    );
    assert!(
        layer0_10 < layer0_035 - 0.5,
        "layer 0 support area must shrink when the first-layer gap grows: {layer0_10} vs {layer0_035}"
    );

    let layer1_035 = layer_area(&gap_035, 1);
    let layer1_10 = layer_area(&gap_10, 1);
    assert!(
        (layer1_035 - 6.6).abs() < 0.05 && (layer1_10 - 6.6).abs() < 0.05,
        "layer 1 must keep support_object_xy_distance = 0.35 (6.6 mm^2) in both runs: {layer1_035} vs {layer1_10}"
    );
    assert_eq!(
        entries_above_layer(&gap_035, 0),
        entries_above_layer(&gap_10, 0),
        "every layer above 0 must be byte-identical between the two gap values"
    );

    // A column with no object occupancy never reaches the object: the two gap
    // values must produce identical plans at every layer.
    let plate = |gap: f64| {
        run_with(
            planner_config(&[("support_object_first_layer_gap", ConfigValue::Float(gap))]),
            8,
            vec![contact_region()],
            vec![],
            vec![],
        )
    };
    let plate_035 = plate(0.35);
    let plate_10 = plate(1.0);
    assert!(
        !plate_035.entries().is_empty(),
        "plate-terminated control column must emit support"
    );
    assert_eq!(
        plate_035.entries(),
        plate_10.entries(),
        "a column that never reaches the object must be identical at both first-layer gap values"
    );
}

/// AC-6: a model-terminated column (termination surface at layer 2, whose own
/// z is (2+1)*0.2 = 0.6 mm) with `support_bottom_z_distance = 0.2` starts at
/// the first layer with z >= 0.8 (layer 3, z = 0.8); with gap 0.6 it starts at
/// the first layer with z >= 1.2 (layer 5, z = 1.2). The removed layers are
/// exactly those whose Z falls inside the extra 0.4 mm interval
/// `[0.8, 1.2)`: layers 3 (z = 0.8) and 4 (z = 1.0). A plate-terminated
/// column emits identically at both values.
#[test]
fn bottom_z_distance_raises_only_model_terminated_columns() {
    let run = |gap: f64, independent: bool, terminated: bool| {
        run_with(
            planner_config(&[
                ("support_bottom_z_distance", ConfigValue::Float(gap)),
                (
                    "independent_support_layer_height",
                    ConfigValue::Bool(independent),
                ),
            ]),
            8,
            vec![contact_region()],
            vec![],
            if terminated {
                vec![(2, contact_region())]
            } else {
                vec![]
            },
        )
    };

    let gap_02 = run(0.2, true, true);
    let gap_06 = run(0.6, true, true);
    let layers_02 = emitted_layers(&gap_02);
    let layers_06 = emitted_layers(&gap_06);
    let lowest_02 = *layers_02.iter().next().expect("0.2 run emits layers");
    let lowest_06 = *layers_06.iter().next().expect("0.6 run emits layers");
    assert_eq!(
        lowest_02, 3,
        "surface z = 0.6 + gap 0.2 = 0.8 lands on layer 3 (z = 0.8)"
    );
    assert_eq!(
        lowest_06, 5,
        "surface z = 0.6 + gap 0.6 = 1.2 lands on layer 5 (z = 1.2)"
    );
    assert!(
        lowest_06 > lowest_02,
        "gap 0.6 must raise the lowest emitted support layer strictly above gap 0.2"
    );

    let surface_z = 0.6_f32;
    let extra_low = surface_z + 0.2;
    let extra_high = surface_z + 0.6;
    let expected_removed: BTreeSet<i32> = layer_plan()
        .layers
        .iter()
        .filter(|layer| layer.z >= extra_low && layer.z < extra_high)
        .map(|layer| layer.global_layer_index as i32)
        .collect();
    let removed: BTreeSet<i32> = layers_02.difference(&layers_06).copied().collect();
    assert_eq!(
        removed, expected_removed,
        "the layers removed by raising the gap must be exactly those whose Z falls in [{extra_low}, {extra_high})"
    );
    assert!(
        layers_06.is_subset(&layers_02),
        "raising the gap may only remove the bottom layers, never add or move layers"
    );

    // Plate-terminated column (no termination surface): identical at both gaps.
    let plate_02 = run(0.2, true, false);
    let plate_06 = run(0.6, true, false);
    assert!(
        !plate_02.entries().is_empty(),
        "plate-terminated control column must emit support"
    );
    assert_eq!(
        plate_02.entries(),
        plate_06.entries(),
        "a plate-terminating column must emit identically at bottom gaps 0.2 and 0.6"
    );

    // `independent_support_layer_height = false`: a gap of 0.5 mm at
    // layer_height = 0.2 snaps with round(0.5 / 0.2) * 0.2 = 3 * 0.2 = 0.6 mm,
    // producing the same layer set as a 0.6 mm gap. 0.4 mm snaps to 0.4 and
    // must differ, proving the snapping actually ran.
    let snapped_05 = run(0.5, false, true);
    let snapped_06 = run(0.6, false, true);
    let snapped_04 = run(0.4, false, true);
    assert_eq!(
        emitted_layers(&snapped_05),
        emitted_layers(&snapped_06),
        "gap 0.5 at layer_height 0.2 must snap to 0.6 and emit the same layer set"
    );
    assert_ne!(
        emitted_layers(&snapped_05),
        emitted_layers(&snapped_04),
        "gap 0.4 snaps to 0.4, so it must differ from the 0.5 -> 0.6 snapped set"
    );
}

/// AC-N2: the parsed manifests carry no `default` on host-key reader tables
/// (`support_object_first_layer_gap`, `support_bottom_z_distance`), so
/// `assemble_registry` raises no `RegistryWarning::ModuleDefaultForHostKey`.
/// The helper panics when a table is missing so absence cannot pass silently.
#[test]
fn host_keys_carry_no_manifest_default() {
    let manifest: Value = include_str!("../traditional-support-planner.toml")
        .parse()
        .expect("traditional-support-planner.toml must parse as TOML");
    let schema_entry = |key: &str| -> &Value {
        manifest
            .get("config")
            .and_then(|c| c.get("schema"))
            .and_then(|s| s.get(key))
            .unwrap_or_else(|| {
                panic!("traditional-support-planner.toml is missing [config.schema.{key}]")
            })
    };
    for key in [
        "support_object_first_layer_gap",
        "support_bottom_z_distance",
    ] {
        let entry = schema_entry(key);
        assert!(
            entry.get("default").is_none(),
            "{key} is host-declared and must carry no module `default`, got {:?}",
            entry.get("default")
        );
        assert_eq!(
            entry.get("type").and_then(Value::as_str),
            Some("float"),
            "{key} must remain a float reader table"
        );
    }
}

/// AC-N3: on a layer carrying one narrow cantilever cluster and one narrow
/// ordinary cluster, the host contact filter with `remove_small_overhang = true`
/// keeps the cantilever in `SupportContactAnnotations::contacts` and drops the
/// ordinary cluster; the planner commits exactly that contact set into
/// `SupportPlanIR` without re-filtering (which would also drop the cantilever).
#[test]
fn small_overhang_filter_propagates_into_the_plan() {
    let lower = vec![rect(0.0, 0.0, 4.0, 4.0)];
    // Narrow ordinary fin 0.7 x 4 mm on the pillar plus a narrow cantilever
    // island 0.7 x 4 mm beyond `offset(pillar, 3 mm)` (x > 7).
    let upper = vec![rect(-0.7, 0.0, 4.0, 4.0), rect(8.0, 0.0, 8.7, 4.0)];
    let fin = [rect(-0.7, 0.0, 0.0, 4.0)];
    let island = [rect(8.0, 0.0, 8.7, 4.0)];

    let annotations = detect_support_contacts_with_annotations(
        &upper,
        &lower,
        &[],
        &SupportContactParams {
            threshold_angle_deg: 30.0,
            lower_layer_height_mm: 0.2,
            external_perimeter_width_mm: 0.45,
            remove_small_overhang: true,
            line_width_mm: 0.4,
            layer_id: 1,
            ..SupportContactParams::default()
        },
    );
    assert!(
        (area_mm2(&intersection_ex(&annotations.contacts, &island)) - 2.8).abs() < 0.05,
        "the narrow cantilever cluster must survive in SupportContactAnnotations::contacts"
    );
    assert!(
        intersection_ex(&annotations.contacts, &fin).is_empty(),
        "the narrow ordinary cluster must be absent from SupportContactAnnotations::contacts"
    );

    let output = run_with(
        planner_config(&[("support_remove_small_overhang", ConfigValue::Bool(true))]),
        4,
        annotations.contacts.clone(),
        vec![],
        vec![],
    );
    let plan_regions: Vec<ExPolygon> = output
        .entries()
        .iter()
        .filter(|entry| entry.decline_reason.is_none())
        .flat_map(|entry| entry.roles.iter())
        .flat_map(|role| role.regions.iter().cloned())
        .collect();
    assert!(
        !plan_regions.is_empty(),
        "the filtered contact must produce a committed support plan"
    );
    assert!(
        (area_mm2(&intersection_ex(&plan_regions, &island)) - 2.8).abs() < 0.05,
        "the cantilever cluster must survive into SupportPlanIR unchanged (no planner re-filter)"
    );
    assert!(
        intersection_ex(&plan_regions, &fin).is_empty(),
        "the ordinary narrow cluster must stay absent from SupportPlanIR"
    );
}
