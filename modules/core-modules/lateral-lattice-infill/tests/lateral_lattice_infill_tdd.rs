//! AC-2: `lateral-lattice-infill` at `print_z = 2.0` mm,
//! `infill_direction = 0`, `sparse_infill_density = 20`.

use slicer_core::flow::line_width_to_spacing;
use slicer_ir::{
    BoundingBox3, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3, Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};

use lateral_lattice_infill::LateralLatticeInfill;

const LINE_WIDTH: f32 = 0.45;
const LAYER_HEIGHT: f32 = 0.2;
const PRINT_Z: f32 = 2.0;
const DENSITY_PERCENT: f64 = 20.0;
const CX_MM: i64 = 40;

fn s_flow_units() -> i64 {
    let mm = line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap();
    slicer_ir::mm_to_units(mm)
}

/// Per-family pitch: `fill_surface_by_multilines` divides density by 2
/// sweeps, so `ls = trunc(spacing / (0.2 / 2))`.
fn expected_ls() -> i64 {
    let spacing = s_flow_units() as f64;
    (spacing / (DENSITY_PERCENT / 100.0 / 2.0)) as i64
}

fn fixture_expolygon() -> ExPolygon {
    let pts = [(30.0, 45.0), (50.0, 45.0), (50.0, 65.0), (30.0, 65.0)];
    ExPolygon {
        contour: Polygon {
            points: pts.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect(),
        },
        holes: Vec::new(),
    }
}

fn install_object_bounds(expoly: &ExPolygon) {
    let (mut min_x, mut max_x) = (i64::MAX, i64::MIN);
    let (mut min_y, mut max_y) = (i64::MAX, i64::MIN);
    for p in &expoly.contour.points {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    MockHost::new()
        .with_object_bounds(BoundingBox3 {
            min: Point3 {
                x: slicer_ir::units_to_mm(min_x),
                y: slicer_ir::units_to_mm(min_y),
                z: 0.0,
            },
            max: Point3 {
                x: slicer_ir::units_to_mm(max_x),
                y: slicer_ir::units_to_mm(max_y),
                z: 4.0,
            },
        })
        .install();
}

fn config(angle_1: f64, angle_2: f64) -> ConfigView {
    ConfigViewBuilder::new()
        .float("sparse_infill_density", DENSITY_PERCENT)
        .float("infill_direction", 0.0)
        .float("line_width", f64::from(LINE_WIDTH))
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("sparse_infill_line_width", 0.0)
        .float("lateral_lattice_angle_1", angle_1)
        .float("lateral_lattice_angle_2", angle_2)
        .build()
}

fn run_with(angle_1: f64, angle_2: f64, layer_index: u32) -> Vec<Vec<Point2>> {
    let expoly = fixture_expolygon();
    install_object_bounds(&expoly);
    let cfg = config(angle_1, angle_2);
    let module = LateralLatticeInfill::from_config(&cfg).unwrap();
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(LAYER_HEIGHT)
        .z(PRINT_Z)
        .sparse_infill_area(vec![expoly])
        .build();
    region.set_held_claims(vec!["claim:sparse-fill".to_string()]);
    region.set_config(cfg.clone());
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(
            layer_index,
            std::slice::from_ref(&region),
            &paint,
            &mut output,
            &cfg,
        )
        .unwrap();
    MockHost::uninstall();
    let paths: &[ExtrusionPath3D] = output.sparse_paths();
    assert!(
        !paths.is_empty(),
        "population guard: lateral lattice must emit sparse paths"
    );
    assert!(paths
        .iter()
        .all(|path| path.role == ExtrusionRole::SparseInfill));
    paths
        .iter()
        .map(|path| {
            path.points
                .iter()
                .map(|p| Point2::from_mm(p.x, p.y))
                .collect()
        })
        .collect()
}

fn congruent(coord: i64, target: i64, spacing: i64) -> bool {
    let rem = (coord - target).rem_euclid(spacing);
    rem <= 1 || spacing - rem <= 1
}

fn line_x_units(line: &[Point2]) -> i64 {
    let x = line[0].x;
    assert!(
        line.iter().all(|p| p.x == x),
        "vertical world line must have constant x"
    );
    x
}

#[test]
fn ac2_direction_and_world_x_family_phases() {
    let ls = expected_ls();
    // s_flow = line_width_to_spacing(0.45, 0.2) = 0.40708 mm = 4071 units;
    // density 0.2 over 2 sweeps -> ls = trunc(4071 / 0.1) = 40710 units.
    assert_eq!(s_flow_units(), 4071);
    assert_eq!(ls, 40_710);
    let cx = CX_MM * 10_000;
    let dx_45 = slicer_ir::mm_to_units((45.0_f64.to_radians().tan() * f64::from(PRINT_Z)) as f32);
    assert_eq!(dx_45, 20_000);

    let base = run_with(0.0, 45.0, 0);
    for line in &base {
        let first = line[0];
        let last = line[line.len() - 1];
        let dx = (last.x - first.x) as f64;
        let dy = (last.y - first.y) as f64;
        let angle = dy.atan2(dx).to_degrees().rem_euclid(180.0);
        assert!(
            (angle - 90.0).abs() <= 0.1,
            "lattice lines must run vertical (90 deg), got {angle}"
        );
        let x = line_x_units(line);
        assert!(
            congruent(x, cx, ls) || congruent(x, cx + dx_45, ls),
            "base (0, 45) line x={x} must be congruent to cx={cx} or cx+2mm={} (mod {ls})",
            cx + dx_45
        );
    }
    let base_fam1 = base
        .iter()
        .filter(|line| congruent(line_x_units(line), cx, ls))
        .count();
    let base_fam2 = base
        .iter()
        .filter(|line| congruent(line_x_units(line), cx + dx_45, ls))
        .count();
    assert!(base_fam1 > 0, "family 1 must emit lines");
    assert!(base_fam2 > 0, "family 2 must emit lines");

    // Vary angle 1: 0 -> -45. Family 1 moves by mm_to_units(tan(-45) * 2) =
    // -20000 units; family 2 stays at cx + 20000.
    let moved1 = run_with(-45.0, 45.0, 0);
    let expected_fam1 = cx - dx_45;
    for line in &moved1 {
        let x = line_x_units(line);
        assert!(
            congruent(x, expected_fam1, ls) || congruent(x, cx + dx_45, ls),
            "(-45, 45) line x={x} must be congruent to cx-2mm={expected_fam1} or cx+2mm (mod {ls})"
        );
    }
    let moved1_fam1: Vec<i64> = moved1
        .iter()
        .filter(|line| congruent(line_x_units(line), expected_fam1, ls))
        .map(|line| line_x_units(line))
        .collect();
    let moved1_fam2: Vec<i64> = moved1
        .iter()
        .filter(|line| congruent(line_x_units(line), cx + dx_45, ls))
        .map(|line| line_x_units(line))
        .collect();
    let base_fam2_xs: Vec<i64> = base
        .iter()
        .filter(|line| congruent(line_x_units(line), cx + dx_45, ls))
        .map(|line| line_x_units(line))
        .collect();
    let base_fam1_xs: Vec<i64> = base
        .iter()
        .filter(|line| congruent(line_x_units(line), cx, ls))
        .map(|line| line_x_units(line))
        .collect();
    assert!(
        !moved1_fam1.is_empty(),
        "population guard: family 1 emits at the shifted phase"
    );
    assert_eq!(moved1_fam2, base_fam2_xs, "family 2 must be unchanged");
    assert!(
        moved1_fam1 != base_fam1_xs,
        "family 1 must move to the shifted phase"
    );

    // Vary angle 2 the same way: (0, 45) -> (0, -45). Family 2 moves from
    // cx + 20000 to cx - 20000; family 1 stays at cx.
    let moved2 = run_with(0.0, -45.0, 0);
    let moved2_fam1: Vec<i64> = moved2
        .iter()
        .filter(|line| congruent(line_x_units(line), cx, ls))
        .map(|line| line_x_units(line))
        .collect();
    let moved2_fam2: Vec<i64> = moved2
        .iter()
        .filter(|line| congruent(line_x_units(line), cx - dx_45, ls))
        .map(|line| line_x_units(line))
        .collect();
    assert_eq!(moved2_fam1, base_fam1_xs, "family 1 must be unchanged");
    assert!(
        !moved2_fam2.is_empty(),
        "family 2 must move to the shifted phase"
    );
    for line in &moved2 {
        let x = line_x_units(line);
        assert!(
            congruent(x, cx, ls) || congruent(x, cx - dx_45, ls),
            "(0, -45) line x={x} must be congruent to cx or cx-2mm (mod {ls})"
        );
    }
}

#[test]
fn ac2_odd_layer_reverses_each_polyline() {
    let even = run_with(0.0, 45.0, 0);
    let odd = run_with(0.0, 45.0, 1);
    assert_eq!(even.len(), odd.len(), "layer parity keeps the line set");
    for (even_line, odd_line) in even.iter().zip(&odd) {
        let mut reversed = even_line.clone();
        reversed.reverse();
        assert_eq!(
            *odd_line, reversed,
            "layer 1 must be the point-reversal of layer 0 at the same print_z"
        );
    }
}
