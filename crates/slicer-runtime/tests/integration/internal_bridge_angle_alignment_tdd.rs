//! AC-13: host internal-bridge override alignment (canonical
//! `PrintObject::bridge_over_infill` absolute `internal_bridge_angle` arm).

use std::sync::Arc;

use slicer_ir::{
    ConfigValue, ExPolygon, Point2, Polygon, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig,
    SliceIR, SlicedRegion,
};
use slicer_runtime::{commit_shell_classification_builtin, Blackboard};

fn square() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(-5.0, -5.0),
                Point2::from_mm(5.0, -5.0),
                Point2::from_mm(5.0, 5.0),
                Point2::from_mm(-5.0, 5.0),
            ],
        },
        holes: Vec::new(),
    }
}

fn run_internal_bridge(
    internal_bridge_angle: f32,
    align: bool,
    model_rotation_deg: f64,
) -> Vec<SliceIR> {
    let object_id = "bridge-align-cube".to_string();
    let footprint = square();
    let slices = (0..4)
        .map(|index| SliceIR {
            global_layer_index: index,
            z: 0.2 * (index + 1) as f32,
            regions: vec![SlicedRegion {
                object_id: object_id.clone(),
                region_id: 0,
                polygons: vec![footprint.clone()],
                infill_areas: vec![footprint.clone()],
                ..Default::default()
            }],
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let mut region_map = RegionMapIR::default();
    let mut resolved = ResolvedConfig {
        sparse_infill_density: 20.0,
        top_shell_layers: 3,
        bottom_shell_layers: 0,
        line_width: 0.45,
        ..Default::default()
    };
    resolved.extensions.insert(
        "internal_bridge_angle".into(),
        ConfigValue::Float(internal_bridge_angle as f64),
    );
    resolved.extensions.insert(
        "align_infill_direction_to_model".into(),
        ConfigValue::Bool(align),
    );
    resolved.extensions.insert(
        "model_rotation_deg".into(),
        ConfigValue::Float(model_rotation_deg),
    );
    let config = region_map.intern_config(resolved);
    for index in 0..4 {
        region_map.entries.insert(
            RegionKey {
                global_layer_index: index,
                object_id: object_id.clone(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            RegionPlan {
                config,
                ..Default::default()
            },
        );
    }
    let mut blackboard = Blackboard::new(Arc::new(Default::default()), 4);
    blackboard
        .commit_region_map(Arc::new(region_map))
        .expect("region map");
    blackboard
        .commit_slice_ir(Arc::new(slices))
        .expect("slice IR");
    commit_shell_classification_builtin(&mut blackboard).expect("shell classification");
    blackboard.slice_ir().expect("classified slices").to_vec()
}

fn qualified_angles(result: &[SliceIR]) -> Vec<f32> {
    let mut angles = Vec::new();
    for slice in result {
        for region in &slice.regions {
            assert_eq!(
                region.internal_bridge_angles_deg.len(),
                region.internal_bridge_areas.len(),
                "one angle per qualified internal-bridge polygon"
            );
            angles.extend(region.internal_bridge_angles_deg.iter().copied());
        }
    }
    angles
}

#[test]
fn ac13_absolute_override_adds_model_rotation_when_aligned() {
    let aligned = qualified_angles(&run_internal_bridge(10.0, true, -30.0));
    assert!(
        !aligned.is_empty(),
        "fixture must qualify at least one internal bridge polygon"
    );
    for angle in aligned {
        assert!(
            (angle - (-20.0)).abs() <= 1e-4,
            "aligned override must be 10 + (-30) = -20, got {angle}"
        );
    }
}

#[test]
fn ac13_absolute_override_unaligned_stays_the_override() {
    let unaligned = qualified_angles(&run_internal_bridge(10.0, false, -30.0));
    assert!(
        !unaligned.is_empty(),
        "fixture must qualify an internal bridge"
    );
    for angle in unaligned {
        assert!(
            (angle - 10.0).abs() <= 1e-4,
            "with alignment off the override stays 10, got {angle}"
        );
    }
}

#[test]
fn ac13_automatic_angles_are_never_aligned() {
    let aligned = qualified_angles(&run_internal_bridge(0.0, true, 30.0));
    let unaligned = qualified_angles(&run_internal_bridge(0.0, false, 0.0));
    assert!(
        !aligned.is_empty(),
        "automatic detection must qualify a bridge"
    );
    assert_eq!(
        aligned, unaligned,
        "canonical never aligns detected internal bridge angles"
    );
}
