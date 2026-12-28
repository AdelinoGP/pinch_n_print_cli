//! AC-3: `lateral-honeycomb-infill` at `sparse_infill_density = 20`.

use slicer_core::flow::line_width_to_spacing;
use slicer_ir::{
    BoundingBox3, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3, Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};

use lateral_honeycomb_infill::LateralHoneycombInfill;

const LINE_WIDTH: f32 = 0.45;
const LAYER_HEIGHT: f32 = 0.2;
const DENSITY_PERCENT: f64 = 20.0;
const CX_MM: i64 = 10;

fn s_flow_mm() -> f32 {
    line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap()
}

fn s_flow_units() -> i64 {
    slicer_ir::mm_to_units(s_flow_mm())
}

/// Canonical `FillLateralHoneycomb::fill_surface`:
/// `half_horizontal_period = .5f * (1*(2/3.f) + 2*(1/3.f)) * spacing * 1 / density`.
fn half_horizontal_period_mm() -> f32 {
    let density = DENSITY_PERCENT as f32 / 100.0;
    0.5_f32
        * (1.0_f32 * (2.0_f32 / 3.0_f32) + 2.0_f32 * (1.0_f32 / 3.0_f32))
        * s_flow_mm()
        * 1.0_f32
        / density
}

/// `vertical_period = 3 * hhp / tanf(deg2rad(angle))`.
fn vertical_period_mm(angle_deg: f32) -> f32 {
    3.0_f32 * half_horizontal_period_mm() / angle_deg.to_radians().tan()
}

/// Pitch in both single and double layers:
/// `trunc(spacing / (0.2 * 0.75))` (density is rescaled by 0.75 / 1.5 and the
/// double layer is split across 2 sweeps).
fn expected_pitch() -> i64 {
    (s_flow_units() as f64 / (DENSITY_PERCENT / 100.0 * 0.75)) as i64
}

fn fixture_expolygon() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(20.0, 0.0),
                Point2::from_mm(20.0, 20.0),
                Point2::from_mm(0.0, 20.0),
            ],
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

fn config(angle: f64) -> ConfigView {
    ConfigViewBuilder::new()
        .float("sparse_infill_density", DENSITY_PERCENT)
        .float("infill_direction", 0.0)
        .float("line_width", f64::from(LINE_WIDTH))
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("sparse_infill_line_width", 0.0)
        .float("infill_overhang_angle", angle)
        .build()
}

fn run_at(print_z: f32, overhang_angle: f64, layer_index: u32) -> Vec<Vec<Point2>> {
    let expoly = fixture_expolygon();
    install_object_bounds(&expoly);
    let cfg = config(overhang_angle);
    let module = LateralHoneycombInfill::from_config(&cfg).unwrap();
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(LAYER_HEIGHT)
        .z(print_z)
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

/// Unique world x line positions (lines are vertical in world space: the sweep
/// angle is `infill_direction + pi`, so rotated x' = -world x).
fn line_x_positions(lines: &[Vec<Point2>]) -> Vec<i64> {
    let mut xs: Vec<i64> = lines
        .iter()
        .map(|line| {
            let x = line[0].x;
            assert!(
                line.iter().all(|p| p.x == x),
                "honeycomb lines must be vertical in world space"
            );
            x
        })
        .collect();
    xs.sort_unstable();
    xs.dedup();
    xs
}

fn assert_families(
    label: &str,
    lines: &[Vec<Point2>],
    expected_phases_units: &[i64],
    ls: i64,
) -> Vec<i64> {
    assert!(
        !lines.is_empty(),
        "{label}: population guard — must emit lines"
    );
    let cx = CX_MM * 10_000;
    let xs = line_x_positions(lines);
    for phase in expected_phases_units {
        let family: Vec<i64> = xs
            .iter()
            .copied()
            .filter(|&x| congruent(x, cx + phase, ls))
            .collect();
        assert!(
            !family.is_empty(),
            "{label}: expected a family at world offset {phase} from cx (mod {ls}); xs={xs:?}"
        );
    }
    for x in &xs {
        assert!(
            expected_phases_units
                .iter()
                .any(|&phase| congruent(*x, cx + phase, ls)),
            "{label}: x={x} is not in any expected phase {expected_phases_units:?} (mod {ls})"
        );
    }
    // Within each family, consecutive positions differ by the pitch.
    for phase in expected_phases_units {
        let family: Vec<i64> = xs
            .iter()
            .copied()
            .filter(|&x| congruent(x, cx + phase, ls))
            .collect();
        for pair in family.windows(2) {
            assert!(
                (pair[1] - pair[0] - ls).abs() <= 1,
                "{label}: family at {phase} pitch must be {ls}, got {}",
                pair[1] - pair[0]
            );
        }
    }
    // Number of distinct world offset phases matches the family count.
    xs
}

#[test]
fn ac3_single_double_transition_and_pitch_at_60() {
    let ls = expected_pitch();
    // s_flow = 0.40708 mm = 4071 units; the f64 product 0.2 * 0.75 is
    // 0.15000000000000002; pitch = trunc(4071 / 0.15000000000000002) =
    // 27139 units (mathematically 4071 / 0.15 = 27140).
    assert_eq!(s_flow_units(), 4071);
    assert_eq!(ls, 27_139);
    let vp60 = vertical_period_mm(60.0);
    // hhp = 0.5 * (4/3) * 0.40708 / 0.2 = 1.35693 mm;
    // vp(60) = 3 * 1.35693 / tan(60 deg) = 2.3502755 mm (f32).
    assert!(
        (vp60 - 2.350_275_5).abs() < 0.0001,
        "hand-derived vp(60) = 3*hhp/tan(60) = {vp60}"
    );
    let hhp = half_horizontal_period_mm();
    let transition = 2.0 * vp60 / 3.0;

    // Single layer below the first single->double transition:
    // z = vp/2 -> vertical_thirds_int = 1, (1+1)%3 = 2 != 0 -> single,
    // odd = (2/3)%2 = 0 -> off = 0.
    let z_single = vp60 * 0.5;
    assert!(z_single < transition);
    let single = run_at(z_single, 60.0, 0);
    assert_families("single z=vp/2", &single, &[0], ls);

    // Double layer above the transition:
    // z = 0.9*vp -> 3z/vp = 2.7, ti = 2, (2+1)%3 = 0 -> double;
    // odd = ((2+1)/3)%2 = 1 -> off = hhp;
    // hp = (1 - (2.7 - 2))*hhp = 0.3*hhp;
    // families at off ∓ hp = {0.7*hhp, 1.3*hhp}.
    let z_double = vp60 * 0.9;
    assert!(z_double >= transition);
    let t = 3.0_f32 * z_double / vp60;
    let ti = t as i32;
    assert_eq!(ti, 2);
    let hp = (1.0_f32 - (t - ti as f32)) * hhp;
    let off = hhp;
    assert!((hp - 0.3 * hhp).abs() < 0.01);
    let phase_a = slicer_ir::mm_to_units(off - hp);
    let phase_b = slicer_ir::mm_to_units(off + hp);
    let double = run_at(z_double, 60.0, 0);
    let xs = assert_families("double z=0.9*vp", &double, &[phase_a, phase_b], ls);
    // The two families must actually be distinct phases, and both appear.
    assert!(
        !congruent(phase_a, phase_b, ls),
        "single/double phases must differ"
    );
    let fam_a = xs
        .iter()
        .filter(|&&x| congruent(x, CX_MM * 10_000 + phase_a, ls))
        .count();
    let fam_b = xs
        .iter()
        .filter(|&&x| congruent(x, CX_MM * 10_000 + phase_b, ls))
        .count();
    assert!(fam_a > 0 && fam_b > 0, "both double families emit lines");
}

#[test]
fn ac3_angle_30_reclassifies_same_print_z() {
    let ls = expected_pitch();
    // z = 5.0 mm: at 60 deg, vp(60) = 2.3502755 mm, 3z/vp = 6.382 -> ti = 6,
    // ti+1 = 7, 7 % 3 = 1 -> single (odd = (7/3)%2 = 0, off = 0).
    // At 30 deg, vp(30) = 3*hhp/tan(30) = 7.0508265 mm, 3z/vp = 2.127 -> ti = 2,
    // ti+1 = 3, 3 % 3 = 0 -> double (odd = (3/3)%2 = 1, off = hhp;
    // hp = (1 - (3z/vp - 2))*hhp; families at off ∓ hp).
    let z = 5.0_f32;
    let vp60 = vertical_period_mm(60.0);
    let vp30 = vertical_period_mm(30.0);
    assert_eq!((3.0_f32 * z / vp60) as i32, 6);
    assert_eq!((3.0_f32 * z / vp30) as i32, 2);
    assert!(
        (vp30 - 7.050_826_5).abs() < 0.001,
        "hand-derived vp(30) = 3*hhp/tan(30) = {vp30}"
    );

    let single = run_at(z, 60.0, 0);
    assert_families("60 deg z=5mm single", &single, &[0], ls);

    let hhp = half_horizontal_period_mm();
    let t30 = 3.0_f32 * z / vp30;
    let ti30 = t30 as i32;
    let hp = (1.0_f32 - (t30 - ti30 as f32)) * hhp;
    let off = hhp;
    let phase_a = slicer_ir::mm_to_units(off - hp);
    let phase_b = slicer_ir::mm_to_units(off + hp);
    let double = run_at(z, 30.0, 0);
    assert_families("30 deg z=5mm double", &double, &[phase_a, phase_b], ls);
}

#[test]
fn ac3_bound_endpoints_pin_transition_height() {
    let ls = expected_pitch();
    let mut transition_per_angle = Vec::new();
    for angle in [15.0_f32, 75.0_f32] {
        let vp = vertical_period_mm(angle);
        // First double-line layer: ti = 2 is the first (ti+1)%3 == 0, so the
        // transition z is 2*vp/3.
        let transition = 2.0 * vp / 3.0;
        transition_per_angle.push((angle, transition));

        // Sample on each side of the transition (staying inside the same
        // single band below and the double band above).
        let z_below = transition - 0.05;
        let z_above = transition + 0.05;
        let hhp = half_horizontal_period_mm();
        let t_below = 3.0 * z_below / vp;
        let t_above = 3.0 * z_above / vp;
        assert_eq!(t_below as i32, 1, "angle {angle} below sample is single");
        assert_eq!(t_above as i32, 2, "angle {angle} above sample is double");
        assert!((t_below) < 2.0 && t_above >= 2.0);

        let below = run_at(z_below, f64::from(angle), 0);
        assert_families(&format!("angle {angle} below transition"), &below, &[0], ls);

        let hp = (1.0_f32 - (t_above - 2.0)) * hhp;
        let off = hhp; // odd = ((2+1)/3)%2 = 1
        let phase_a = slicer_ir::mm_to_units(off - hp);
        let phase_b = slicer_ir::mm_to_units(off + hp);
        let above = run_at(z_above, f64::from(angle), 0);
        assert_families(
            &format!("angle {angle} above transition"),
            &above,
            &[phase_a, phase_b],
            ls,
        );
    }
    let t15 = transition_per_angle[0].1;
    let t75 = transition_per_angle[1].1;
    assert!(
        (t15 - t75).abs() > 1.0,
        "endpoint angles must pin different transition heights: 15 deg -> {t15} mm, 75 deg -> {t75} mm"
    );
    // vp(15) = 3 * 1.356932 / tan(15) = 15.192419 mm -> transition
    // 2*vp/3 = 10.128280 mm.
    // vp(75) = 3 * 1.356932 / tan(75) = 1.090767 mm -> transition
    // 2*vp/3 = 0.727178 mm.
    assert!((t15 - 10.12828).abs() < 0.002, "t15 = {t15}");
    assert!((t75 - 0.727178).abs() < 0.002, "t75 = {t75}");
}
