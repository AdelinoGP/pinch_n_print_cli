//! Packet `orca-feature-gaps_49_elefant-foot-slice-postprocess` module tests:
//! AC-5 (default no-op), AC-7 (raft disables EFC while keeping XY), and AC-N1
//! (negative flow spacing is fatal).

use std::collections::{BTreeMap, HashMap};

use slice_compensation::{
    SliceCompensationModule, ELEFANT_FOOT_COMPENSATION, ELEFANT_FOOT_COMPENSATION_LAYERS,
    XY_CONTOUR_COMPENSATION, XY_HOLE_COMPENSATION,
};
use slicer_ir::{ConfigValue, ConfigView, ExPolygon, Point2, Polygon, RegionKey, UNITS_PER_MM};
use slicer_sdk::prepass_builders::SlicePostProcessOutput;
use slicer_sdk::prepass_types::{
    LayerPlanView, LayerPlanViewEntry, SlicePostProcessRegionInput, SlicePostProcessView,
};
use slicer_sdk::traits::PrepassModule;

fn rect_mm(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: Vec::new(),
    }
}

fn key(layer: u32) -> RegionKey {
    RegionKey {
        global_layer_index: layer,
        object_id: "obj".to_owned(),
        region_id: 0,
        variant_chain: Vec::new(),
    }
}

fn layer_plan(layers: &[(u32, f32)]) -> LayerPlanView {
    LayerPlanView {
        layers: layers
            .iter()
            .map(|&(global_layer_index, height)| LayerPlanViewEntry {
                global_layer_index,
                z: (global_layer_index as f32 + 1.0) * height,
                effective_layer_height: height,
            })
            .collect(),
    }
}

fn region_config(contour: f64, hole: f64, elefant_foot: f64, layers: i64) -> ConfigView {
    ConfigView::from_map(HashMap::from([
        (
            XY_CONTOUR_COMPENSATION.to_owned(),
            ConfigValue::Float(contour),
        ),
        (XY_HOLE_COMPENSATION.to_owned(), ConfigValue::Float(hole)),
        (
            ELEFANT_FOOT_COMPENSATION.to_owned(),
            ConfigValue::Float(elefant_foot),
        ),
        (
            ELEFANT_FOOT_COMPENSATION_LAYERS.to_owned(),
            ConfigValue::Int(layers),
        ),
    ]))
}

fn helper_config(
    raft_layers: i64,
    outer_wall_line_width: f64,
    initial_layer_line_width: f64,
) -> ConfigView {
    ConfigView::from_map(HashMap::from([
        (
            "support_raft_layers".to_owned(),
            ConfigValue::Int(raft_layers),
        ),
        ("slice_closing_radius".to_owned(), ConfigValue::Float(0.049)),
        ("layer_height".to_owned(), ConfigValue::Float(0.2)),
        ("line_width".to_owned(), ConfigValue::Float(0.4)),
        ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
        (
            "outer_wall_line_width".to_owned(),
            ConfigValue::Float(outer_wall_line_width),
        ),
        (
            "initial_layer_line_width".to_owned(),
            ConfigValue::Float(initial_layer_line_width),
        ),
    ]))
}

fn view(layers: &[(u32, Vec<ExPolygon>)], configs: &[(u32, ConfigView)]) -> SlicePostProcessView {
    let regions: Vec<SlicePostProcessRegionInput> = layers
        .iter()
        .map(|(layer, polys)| SlicePostProcessRegionInput {
            key: key(*layer),
            z: (*layer as f32 + 1.0) * 0.2,
            polygons: polys.clone(),
            infill_areas: polys.clone(),
            ..SlicePostProcessRegionInput::default()
        })
        .collect();
    let region_configs: BTreeMap<RegionKey, ConfigView> = configs
        .iter()
        .map(|(layer, config)| (key(*layer), config.clone()))
        .collect();
    SlicePostProcessView {
        regions,
        region_configs,
    }
}

fn contour_width_mm(polys: &[ExPolygon]) -> (f64, f64) {
    let xs: Vec<f64> = polys
        .iter()
        .flat_map(|poly| poly.contour.points.iter())
        .map(|point| point.x as f64 / UNITS_PER_MM)
        .collect();
    let min = xs.iter().copied().fold(f64::MAX, f64::min);
    let max = xs.iter().copied().fold(f64::MIN, f64::max);
    (min, max)
}

/// AC-5: with all four keys at default, the module emits zero
/// `set_polygons` and zero `set_uncompensated_polygons` calls.
#[test]
fn default_writes_no_updates() {
    let layers = [
        (0_u32, vec![rect_mm(0.0, 0.0, 10.0, 10.0)]),
        (1_u32, vec![rect_mm(0.0, 0.0, 10.0, 10.0)]),
    ];
    let configs = [
        (0_u32, region_config(0.0, 0.0, 0.0, 1)),
        (1_u32, region_config(0.0, 0.0, 0.0, 1)),
    ];
    let module = SliceCompensationModule::from_config(&ConfigView::from_map(HashMap::new()))
        .expect("module construction");
    let mut output = SlicePostProcessOutput::new();
    module
        .run_slice_transform(
            &[],
            &layer_plan(&[(0, 0.2), (1, 0.2)]),
            &mut output,
            &helper_config(0, 0.0, 0.0),
            &view(&layers, &configs),
        )
        .expect("default run");
    assert!(
        output.polygon_updates().is_empty(),
        "default config must record zero set_polygons calls: {:?}",
        output.polygon_updates()
    );
    assert!(
        output.uncompensated_updates().is_empty(),
        "default config must record zero set_uncompensated_polygons calls: {:?}",
        output.uncompensated_updates()
    );
}

/// AC-7: with `support_raft_layers = 3`, `elefant_foot_compensation = 0.2`,
/// `xy_contour_compensation = 0.1`, layer 0 applies XY +0.1 and zero EFC and
/// emits no `uncompensated_polygons`.
#[test]
fn raft_disables_efc_keeps_xy() {
    let layers = [
        (0_u32, vec![rect_mm(0.0, 0.0, 10.0, 10.0)]),
        (1_u32, vec![rect_mm(0.0, 0.0, 10.0, 10.0)]),
    ];
    let configs = [
        (0_u32, region_config(0.1, 0.0, 0.2, 1)),
        (1_u32, region_config(0.1, 0.0, 0.2, 1)),
    ];
    let module = SliceCompensationModule::from_config(&ConfigView::from_map(HashMap::new()))
        .expect("module construction");
    let mut output = SlicePostProcessOutput::new();
    module
        .run_slice_transform(
            &[],
            &layer_plan(&[(0, 0.2), (1, 0.2)]),
            &mut output,
            &helper_config(3, 0.0, 0.0),
            &view(&layers, &configs),
        )
        .expect("raft run");
    assert!(
        output.uncompensated_updates().is_empty(),
        "raft must disable EFC and emit no uncompensated footprint: {:?}",
        output.uncompensated_updates()
    );
    assert_eq!(
        output.polygon_updates().len(),
        2,
        "both layers must receive XY compensation"
    );
    for (update_key, polygons) in output.polygon_updates() {
        assert_eq!(update_key.object_id, "obj");
        let (min_x, max_x) = contour_width_mm(polygons);
        assert!(
            (min_x + 0.1).abs() <= 1.0e-3 && (max_x - 10.1).abs() <= 1.0e-3,
            "layer {} must apply XY +0.1 (x range [-0.1, 10.1]), got [{min_x:.4}, {max_x:.4}]",
            update_key.global_layer_index
        );
    }
}

/// AC-N1: negative flow spacing fails with a fatal `ModuleError`.
#[test]
fn negative_spacing_is_fatal() {
    let layers = [(0_u32, vec![rect_mm(0.0, 0.0, 10.0, 10.0)])];
    let configs = [(0_u32, region_config(0.0, 0.0, 0.2, 1))];
    let module = SliceCompensationModule::from_config(&ConfigView::from_map(HashMap::new()))
        .expect("module construction");
    let mut output = SlicePostProcessOutput::new();
    // First-layer width 0.01 mm with layer height 0.2 mm yields negative
    // Flow spacing: 0.01 - 0.2 * (1 - pi/4) < 0.
    let error = module
        .run_slice_transform(
            &[],
            &layer_plan(&[(0, 0.2)]),
            &mut output,
            &helper_config(0, 0.01, 0.01),
            &view(&layers, &configs),
        )
        .expect_err("negative flow spacing must be fatal");
    assert!(
        error.fatal,
        "negative spacing must be a fatal ModuleError: {error:?}"
    );
    assert!(
        error.message.contains("line width") || error.message.contains("spacing"),
        "fatal error must describe the negative spacing: {}",
        error.message
    );
    assert!(
        output.polygon_updates().is_empty() && output.uncompensated_updates().is_empty(),
        "fatal spacing must abort before emitting updates"
    );
}
