#![allow(missing_docs)]

use std::collections::HashMap;

use skirt_brim::SkirtBrim;
use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, Point3WithWidth,
    RegionKey,
};
use slicer_sdk::test_prelude::{print_entity, LayerCollectionFixtureBuilder};
use slicer_sdk::traits::{FinalizationModule, FinalizationOutputBuilder, LayerCollectionView};

const LINE_WIDTH: f32 = 0.4;
const WALL_WIDTH: f32 = 0.4;
const Z: f32 = 0.2;
const OBJECT_HALF: f32 = 5.0;
const CENTER: f32 = 20.0;

fn gap_config(gap: f32) -> ConfigView {
    ConfigView::from_map(HashMap::from([
        ("skirt_brim_enabled".to_string(), ConfigValue::Bool(true)),
        ("skirt_loops".to_string(), ConfigValue::Int(0)),
        ("skirt_distance".to_string(), ConfigValue::Float(3.0)),
        ("skirt_height".to_string(), ConfigValue::Int(1)),
        ("brim_width".to_string(), ConfigValue::Float(5.0)),
        (
            "brim_object_gap".to_string(),
            ConfigValue::Float(f64::from(gap)),
        ),
        (
            "brim_type".to_string(),
            ConfigValue::String("outer_only".to_string()),
        ),
        ("brim_ears_max_angle".to_string(), ConfigValue::Float(125.0)),
        (
            "brim_ears_detection_length".to_string(),
            ConfigValue::Float(1.0),
        ),
        ("min_skirt_length".to_string(), ConfigValue::Float(0.0)),
        (
            "line_width".to_string(),
            ConfigValue::Float(f64::from(LINE_WIDTH)),
        ),
    ]))
}

fn square_object() -> LayerCollectionIR {
    let half = OBJECT_HALF;
    let pt = |x: f32, y: f32| Point3WithWidth {
        x,
        y,
        z: Z,
        width: WALL_WIDTH,
        flow_factor: 1.0,
        ..Default::default()
    };
    let points = vec![
        pt(CENTER - half, CENTER - half),
        pt(CENTER + half, CENTER - half),
        pt(CENTER + half, CENTER + half),
        pt(CENTER - half, CENTER + half),
        pt(CENTER - half, CENTER - half),
    ];
    let entity = print_entity(
        1,
        ExtrusionRole::OuterWall,
        points,
        RegionKey {
            global_layer_index: 0,
            object_id: "obj1".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
        },
        0,
    );
    LayerCollectionFixtureBuilder::new()
        .global_layer_index(0)
        .z(Z)
        .add_entity(entity)
        .build()
}

fn run_gap(gap: f32) -> Vec<(u32, ExtrusionPath3D, RegionKey)> {
    let cfg = gap_config(gap);
    let sb = SkirtBrim::from_config(&cfg).expect("config valid");
    let layers = vec![square_object()];
    let views: Vec<_> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let mut output = FinalizationOutputBuilder::new();
    sb.run_finalization(&views, &mut output, &cfg)
        .expect("run_finalization must succeed");
    output.entity_pushes().to_vec()
}

fn brim_pushes(
    pushes: &[(u32, ExtrusionPath3D, RegionKey)],
) -> Vec<&(u32, ExtrusionPath3D, RegionKey)> {
    pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Brim)
        .collect()
}

/// Half extent of a loop's bounding box from the object centre.
fn loop_half_extent(path: &ExtrusionPath3D) -> f32 {
    let min_x = path.points.iter().map(|p| p.x).fold(f32::MAX, f32::min);
    let max_x = path.points.iter().map(|p| p.x).fold(f32::MIN, f32::max);
    let min_y = path.points.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let max_y = path.points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    ((max_x - min_x).abs().max((max_y - min_y).abs())) * 0.5
}

#[test]
fn gap_pushes_the_innermost_loop_off_the_contour() {
    let base = run_gap(0.0);
    let gapped = run_gap(1.0);
    let base_brims = brim_pushes(&base);
    let gapped_brims = brim_pushes(&gapped);
    assert!(!base_brims.is_empty(), "gap 0.0 must emit brim loops");
    assert!(!gapped_brims.is_empty(), "gap 1.0 must emit brim loops");

    let innermost_half = |brims: &[&(u32, ExtrusionPath3D, RegionKey)]| -> f32 {
        brims
            .iter()
            .map(|(_, path, _)| loop_half_extent(path))
            .fold(f32::MAX, f32::min)
    };
    let contour_half = OBJECT_HALF + 0.5 * WALL_WIDTH;
    let base_inner = innermost_half(&base_brims);
    let gapped_inner = innermost_half(&gapped_brims);

    assert!(
        (base_inner - (contour_half + LINE_WIDTH * 0.5)).abs() < 0.05,
        "at gap 0.0 the innermost loop sits {} from the centre, expected {}",
        base_inner,
        contour_half + LINE_WIDTH * 0.5
    );
    assert!(
        ((gapped_inner - base_inner) - 1.0).abs() < 0.05,
        "gap 1.0 must move the innermost loop out by 1.0 mm, moved {}",
        gapped_inner - base_inner
    );
    // Canonical `outer_inner_brim_area` offsets the inner boundary by
    // `brim_offset` and the outer boundary by `brim_offset + brim_width_mod`,
    // so the band width and therefore the loop count are unchanged; the gap
    // shifts the band instead of folding into the spacing.
    assert!(
        gapped_brims.len() <= base_brims.len(),
        "gap must not increase the loop count (base {}, gapped {})",
        base_brims.len(),
        gapped_brims.len()
    );
    assert_eq!(
        gapped_brims.len(),
        base_brims.len(),
        "canonical band width is unchanged by `brim_object_gap`"
    );

    // Loop spacing stays one flow spacing (line width here, no first-layer
    // height in the fixture): consecutive sorted half extents differ by exactly
    // one spacing, both at gap 0 and gap 1.
    for (label, brims) in [("gap 0.0", &base_brims), ("gap 1.0", &gapped_brims)] {
        let mut extents: Vec<f32> = brims
            .iter()
            .map(|(_, path, _)| loop_half_extent(path))
            .collect();
        extents.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut pitches_checked = 0usize;
        for pair in extents.windows(2) {
            let step = pair[1] - pair[0];
            if step < 0.05 {
                continue; // same pitch side of the annulus (outer vs hole ring)
            }
            assert!(
                (step - LINE_WIDTH).abs() < 0.05,
                "{label}: loop pitch {step} must stay one line width {LINE_WIDTH}"
            );
            pitches_checked += 1;
        }
        assert!(
            pitches_checked > 0,
            "{label}: expected at least one distinct spacing step to check"
        );
    }
}
