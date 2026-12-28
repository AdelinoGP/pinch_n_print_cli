//! AC-4..AC-8: `locked-zag-infill` zone geometry, densities, widths, layer
//! shift and symmetric mirror.

use slicer_core::flow::line_width_to_spacing;
use slicer_core::polygon_ops::{difference, intersection};
use slicer_ir::{
    BoundingBox3, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3, Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};

use locked_zag_infill::LockedZagInfill;

const LINE_WIDTH: f32 = 0.45;
const LAYER_HEIGHT: f32 = 0.2;

fn s_flow_units() -> i64 {
    let mm = line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap();
    slicer_ir::mm_to_units(mm)
}

/// `fill_surface_by_lines` line spacing for density 0.25 over the sparse flow
/// spacing: `ls = trunc(4071 / 0.25) = 16284` units.
fn ls_25() -> i64 {
    (s_flow_units() as f64 / 0.25) as i64
}

fn base_config() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .float("sparse_infill_density", 20.0)
        .float("infill_direction", 0.0)
        .float("line_width", f64::from(LINE_WIDTH))
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("sparse_infill_line_width", 0.0)
        .float("skin_infill_depth", 2.0)
        .float("infill_lock_depth", 0.0)
        .float("skin_infill_density", 25.0)
        .float("skeleton_infill_density", 25.0)
        .float_or_percent("skin_infill_line_width", 100.0, true)
        .float_or_percent("skeleton_infill_line_width", 100.0, true)
        .bool("symmetric_infill_y_axis", false)
        .float("infill_shift_step", 0.4)
}

fn square_fixture() -> ExPolygon {
    // 20 x 20 mm square at x in [30, 50], y in [45, 65]; centre (40, 55).
    square_polygon(40.0, 55.0, 20.0)
}

fn square_bbox() -> (Point2, Point2) {
    (Point2::from_mm(30.0, 45.0), Point2::from_mm(50.0, 65.0))
}

fn l_fixture() -> ExPolygon {
    // L-shaped block asymmetric about the object-bbox centre x = 40 mm:
    // bottom arm [30, 50] x [40, 46], left arm [30, 38] x [40, 58].
    let pts = [
        (30.0, 40.0),
        (50.0, 40.0),
        (50.0, 46.0),
        (38.0, 46.0),
        (38.0, 58.0),
        (30.0, 58.0),
    ];
    ExPolygon {
        contour: Polygon {
            points: pts.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect(),
        },
        holes: Vec::new(),
    }
}

fn l_bbox() -> (Point2, Point2) {
    (Point2::from_mm(30.0, 40.0), Point2::from_mm(50.0, 58.0))
}

fn install_bounds(bbox: (Point2, Point2), z_max_mm: f32) {
    MockHost::new()
        .with_object_bounds(BoundingBox3 {
            min: Point3 {
                x: slicer_ir::units_to_mm(bbox.0.x),
                y: slicer_ir::units_to_mm(bbox.0.y),
                z: 0.0,
            },
            max: Point3 {
                x: slicer_ir::units_to_mm(bbox.1.x),
                y: slicer_ir::units_to_mm(bbox.1.y),
                z: z_max_mm,
            },
        })
        .install();
}

fn run(
    expoly: &ExPolygon,
    bbox: (Point2, Point2),
    layer_index: u32,
    cfg: &ConfigView,
) -> Vec<ExtrusionPath3D> {
    install_bounds(bbox, 4.0);
    let module = LockedZagInfill::from_config(cfg).unwrap();
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(LAYER_HEIGHT)
        .z(0.2 * f32::from(layer_index as u16 + 1))
        .sparse_infill_area(vec![expoly.clone()])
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
    let paths = output.sparse_paths().to_vec();
    assert!(
        paths
            .iter()
            .all(|path| path.role == ExtrusionRole::SparseInfill),
        "locked-zag emits only SparseInfill"
    );
    paths
}

fn segment_angle_deg(a: Point2, b: Point2) -> f64 {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    dy.atan2(dx).to_degrees().rem_euclid(180.0)
}

fn angle_close(actual: f64, expected: f64) -> bool {
    let diff = (actual - expected).abs();
    diff <= 0.1 || (diff - 180.0).abs() <= 0.1
}

/// Base fixture (`infill_direction = 0`) fill-line angles:
/// layer even: skin horizontal (0 deg), skeleton vertical (90 deg);
/// layer odd: rotated 90 deg. Connectors are perpendicular to their zone's
/// fill lines on the axis-aligned square fixtures, so angle filtering selects
/// fill-line segments only.
fn zone_angles(layer_index: u32) -> (f64, f64) {
    if layer_index.is_multiple_of(2) {
        (0.0, 90.0)
    } else {
        (90.0, 0.0)
    }
}

/// Split one region's ordered sparse paths into `(skeleton, skin)` by their
/// contiguous `order_lock` blocks. `locked-zag-infill` emits the skeleton zone
/// block first and the skin zone block second, matching canonical
/// `FillLockedZag::fill_surface_locked_zag` flow order (skeleton, then skin).
fn split_zones<'a>(
    paths: &'a [ExtrusionPath3D],
    layer_index: u32,
) -> (Vec<&'a ExtrusionPath3D>, Vec<&'a ExtrusionPath3D>) {
    let mut tags: Vec<u64> = Vec::new();
    for path in paths {
        let tag = path
            .order_lock
            .expect("locked-zag paths must carry an order lock");
        assert_ne!(tag, 0, "order-lock tag 0 is invalid");
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    assert_eq!(
        tags.len(),
        2,
        "layer {layer_index}: expected skeleton and skin order-lock blocks, got tags {tags:?}"
    );
    let skeleton: Vec<&ExtrusionPath3D> = paths
        .iter()
        .filter(|path| path.order_lock == Some(tags[0]))
        .collect();
    let skin: Vec<&ExtrusionPath3D> = paths
        .iter()
        .filter(|path| path.order_lock == Some(tags[1]))
        .collect();
    assert!(
        !skeleton.is_empty() && !skin.is_empty(),
        "layer {layer_index}: population guard — both zone blocks emit"
    );
    let mut seen_skin = false;
    for path in paths {
        match path.order_lock {
            Some(tag) if tag == tags[1] => seen_skin = true,
            Some(tag) if tag == tags[0] => assert!(
                !seen_skin,
                "layer {layer_index}: skeleton order-lock block must precede the skin block"
            ),
            other => panic!("layer {layer_index}: unexpected order-lock tag {other:?}"),
        }
    }
    (skeleton, skin)
}

fn path_segments(path: &ExtrusionPath3D) -> Vec<(Point2, Point2)> {
    path.points
        .windows(2)
        .filter_map(|pair| {
            let a = point_units(&pair[0]);
            let b = point_units(&pair[1]);
            (a != b).then_some((a, b))
        })
        .collect()
}

fn segments_at_angle(paths: &[&ExtrusionPath3D], angle_deg: f64) -> Vec<(Point2, Point2)> {
    let mut out = Vec::new();
    for path in paths {
        for (a, b) in path_segments(path) {
            if angle_close(segment_angle_deg(a, b), angle_deg) {
                out.push((a, b));
            }
        }
    }
    out
}

/// Fill-line segments (not perimeter connectors) of one zone for the
/// base_config axis-aligned fixtures.
fn zone_fill_segments(
    paths: &[&ExtrusionPath3D],
    layer_index: u32,
    skeleton: bool,
    center: Point2,
    spacing: i64,
) -> Vec<(Point2, Point2)> {
    let (skin_deg, skel_deg) = zone_angles(layer_index);
    let angle = if skeleton { skel_deg } else { skin_deg };
    let vertical = angle_close(angle, 90.0);
    let base = if vertical { center.x } else { center.y };
    segments_at_angle(paths, angle)
        .into_iter()
        .filter(|(a, _b)| {
            let coord = if vertical { a.x } else { a.y };
            let rem = (coord - base).rem_euclid(spacing);
            rem <= 2 || spacing - rem <= 2
        })
        .collect()
}

fn point_units(p: &slicer_ir::Point3WithWidth) -> Point2 {
    Point2::from_mm(p.x, p.y)
}

fn point_in_ring(p: Point2, ring: &[Point2]) -> bool {
    let mut inside = false;
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
            if (p.x as f64) < x {
                inside = !inside;
            }
        }
    }
    inside
}

fn near_ring(p: Point2, ring: &[Point2], tol: i64) -> bool {
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        let dx = (b.x - a.x) as f64;
        let dy = (b.y - a.y) as f64;
        let len2 = dx * dx + dy * dy;
        if len2 == 0.0 {
            continue;
        }
        let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0);
        let qx = a.x as f64 + t * dx;
        let qy = a.y as f64 + t * dy;
        let dist = ((p.x as f64 - qx).powi(2) + (p.y as f64 - qy).powi(2)).sqrt();
        if dist <= tol as f64 {
            return true;
        }
    }
    false
}

fn point_in_expolygon(p: Point2, expoly: &ExPolygon) -> bool {
    if !point_in_ring(p, &expoly.contour.points) {
        return false;
    }
    for hole in &expoly.holes {
        if point_in_ring(p, &hole.points) {
            return false;
        }
    }
    true
}

fn near_expolygon_boundary(p: Point2, expoly: &ExPolygon, tol: i64) -> bool {
    near_ring(p, &expoly.contour.points, tol)
        || expoly
            .holes
            .iter()
            .any(|hole| near_ring(p, &hole.points, tol))
}

fn in_expolygon_inclusive(p: Point2, expoly: &ExPolygon, tol: i64) -> bool {
    point_in_expolygon(p, expoly) || near_expolygon_boundary(p, expoly, tol)
}

fn in_expolygons_inclusive(p: Point2, exps: &[ExPolygon], tol: i64) -> bool {
    exps.iter().any(|exp| in_expolygon_inclusive(p, exp, tol))
}

fn expoly_area_mm2(expoly: &ExPolygon) -> f64 {
    let twice: f64 = expoly
        .contour
        .points
        .iter()
        .zip(expoly.contour.points.iter().cycle().skip(1))
        .map(|(a, b)| (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64))
        .sum();
    let hole_area: f64 = expoly
        .holes
        .iter()
        .map(|hole| {
            let twice: f64 = hole
                .points
                .iter()
                .zip(hole.points.iter().cycle().skip(1))
                .map(|(a, b)| (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64))
                .sum();
            twice / 2.0
        })
        .sum();
    (twice / 2.0).abs() / 1e8 - hole_area.abs() / 1e8
}

/// Constant line coordinate along the line-normal axis: vertical fill lines
/// have a constant world x, horizontal fill lines a constant world y.
fn line_positions(fill_segments: &[(Point2, Point2)], vertical: bool) -> Vec<i64> {
    let mut coords: Vec<i64> = fill_segments
        .iter()
        .map(|(a, b)| {
            if vertical {
                assert_eq!(a.x, b.x, "vertical fill segment must keep constant x");
                a.x
            } else {
                assert_eq!(a.y, b.y, "horizontal fill segment must keep constant y");
                a.y
            }
        })
        .collect();
    coords.sort_unstable();
    coords.dedup();
    coords
}

fn assert_pitch(coords: &[i64], expected: i64, label: &str) {
    assert!(
        coords.len() >= 2,
        "{label}: population guard — at least two lines needed to measure pitch"
    );
    for pair in coords.windows(2) {
        assert!(
            (pair[1] - pair[0] - expected).abs() <= 1,
            "{label}: pitch must be {expected}, got {}",
            pair[1] - pair[0]
        );
    }
}

fn congruent(coord: i64, target: i64, spacing: i64) -> bool {
    let rem = (coord - target).rem_euclid(spacing);
    rem <= 1 || spacing - rem <= 1
}

fn polyline_units(path: &ExtrusionPath3D) -> Vec<Point2> {
    path.points.iter().map(point_units).collect()
}

#[test]
fn ac4_zone_geometry_counts_and_directions() {
    let center = Point2::from_mm(40.0, 55.0);
    let expoly = square_fixture();
    let bbox = square_bbox();
    let cfg = base_config().build();
    let ls = ls_25();
    assert_eq!(s_flow_units(), 4071);
    assert_eq!(ls, 16_284);

    let core_16 = square_polygon(40.0, 55.0, 16.0);
    let ring_outer = square_fixture();
    let ring_inner = core_16.clone();
    let ring = ExPolygon {
        contour: ring_outer.contour,
        holes: vec![ring_inner.contour],
    };

    for layer_index in [0_u32, 1] {
        let paths = run(&expoly, bbox, layer_index, &cfg);
        let (skeleton, skin) = split_zones(&paths, layer_index);

        // Containment: skeleton in the 16x16 mm core [32,48]x[47,63]; skin in
        // the 2 mm ring (+1 unit). Connectors follow the same zone contours.
        for path in &skeleton {
            for point in &path.points {
                let p = point_units(point);
                assert!(
                    in_expolygon_inclusive(p, &core_16, 1),
                    "layer {layer_index}: skeleton point {p:?} outside 16x16 core"
                );
            }
        }
        for path in &skin {
            for point in &path.points {
                let p = point_units(point);
                assert!(
                    in_expolygon_inclusive(p, &ring, 1),
                    "layer {layer_index}: skin point {p:?} outside 2 mm ring"
                );
            }
        }

        // Counts hand-derived from the extended-object-bbox grid:
        // ls = 16284; grid offsets k*ls (k = -9..8) around the object centre.
        // Skeleton zone 16x16: outer offset -203 units -> half width 79797;
        // |k|<=4 (|k|*ls <= 65136; k=5 -> 81420 > 79797) -> 9 fill lines,
        // one fill segment each -> 9 segments.
        // Skin ring: outer half width 100000-203 = 99797 -> |k|<=6 (13 lines);
        // enlarged hole half width 80000+203 = 79797 -> |k|<=4 (9 lines cross
        // the hole and split into 2 segments): 9*2 + 4*1 = 22 segments.
        // Canonical contour traversal keeps one fill segment per grid span.
        let skeleton_fills = zone_fill_segments(&skeleton, layer_index, true, center, ls);
        let skin_fills = zone_fill_segments(&skin, layer_index, false, center, ls);
        assert_eq!(
            skeleton_fills.len(),
            9,
            "layer {layer_index}: skeleton fill segments"
        );
        assert_eq!(
            skin_fills.len(),
            22,
            "layer {layer_index}: skin fill segments"
        );
    }

    // Directions: skeleton = skin + 90 deg; both rotate 90 deg between layers
    // 0 and 1.
    for layer_index in [0_u32, 1] {
        let paths = run(&expoly, bbox, layer_index, &cfg);
        let (skeleton, skin) = split_zones(&paths, layer_index);
        let (skin_expected, skeleton_expected) = zone_angles(layer_index);
        let skin_fills = zone_fill_segments(&skin, layer_index, false, center, ls);
        let skeleton_fills = zone_fill_segments(&skeleton, layer_index, true, center, ls);
        for (a, b) in &skin_fills {
            assert!(
                angle_close(segment_angle_deg(*a, *b), skin_expected),
                "layer {layer_index}: skin segment angle must be {skin_expected}"
            );
        }
        for (a, b) in &skeleton_fills {
            assert!(
                angle_close(segment_angle_deg(*a, *b), skeleton_expected),
                "layer {layer_index}: skeleton segment angle must be {skeleton_expected}"
            );
        }
        assert!(
            angle_close((skin_expected + 90.0).rem_euclid(180.0), skeleton_expected),
            "skeleton must be skin + 90 deg"
        );
    }
    let paths0 = run(&expoly, bbox, 0, &cfg);
    let paths1 = run(&expoly, bbox, 1, &cfg);
    let (_, skin0) = split_zones(&paths0, 0);
    let (_, skin1) = split_zones(&paths1, 1);
    let skin0_fills = zone_fill_segments(&skin0, 0, false, center, ls);
    let skin1_fills = zone_fill_segments(&skin1, 1, false, center, ls);
    let angle0 = segment_angle_deg(skin0_fills[0].0, skin0_fills[0].1);
    let angle1 = segment_angle_deg(skin1_fills[0].0, skin1_fills[0].1);
    assert!(
        angle_close(angle0, (angle1 + 90.0).rem_euclid(180.0)),
        "skin fill angle {angle0} must rotate 90 deg from layer 1 angle {angle1}"
    );
}

#[test]
fn ac4_lock_depth_and_skin_depth_extents() {
    let center = Point2::from_mm(40.0, 55.0);
    let expoly = square_fixture();
    let bbox = square_bbox();
    let ls = ls_25();

    // lock_depth = 1.0: skeleton zone = offset(16x16, +1) & 20x20 = 18x18 mm
    // square [31,49]x[46,64].
    // W = 18 mm - 2 * 203 units = 180000 - 406 = 179594 units
    // (= 18 - 0.1*s_flow with the kernel's offset1 truncation): the path's
    // first/last line ends reach the outer polygon boundary, while middle line
    // ends stop at the inner polygon boundary (offset -2035).
    // Grid |k|*ls <= 90000-203 = 89797 -> |k|<=5 (k=5: 81420; k=6: 97704):
    // 11 lines -> perpendicular extent 10*ls = 162840 in (W - 2ls, W].
    let cfg_lock = base_config().float("infill_lock_depth", 1.0).build();
    let square_18 = square_polygon(40.0, 55.0, 18.0);
    let w_18 = 180_000 - 2 * 203;
    for layer_index in [0_u32, 1] {
        let paths = run(&expoly, bbox, layer_index, &cfg_lock);
        let (skeleton, _skin) = split_zones(&paths, layer_index);
        assert!(!skeleton.is_empty(), "lock depth 1: skeleton emits");
        for path in &skeleton {
            for point in &path.points {
                let p = point_units(point);
                assert!(
                    in_expolygon_inclusive(p, &square_18, 1),
                    "lock depth 1: skeleton point {p:?} outside 18x18 square"
                );
            }
        }
        assert_eq!(
            zone_fill_segments(&skeleton, layer_index, true, center, ls).len(),
            11,
            "lock depth 1: 11 skeleton fill lines"
        );
        let vertical = layer_index.is_multiple_of(2);
        let (mut along_min, mut along_max) = (i64::MAX, i64::MIN);
        let (mut perp_min, mut perp_max) = (i64::MAX, i64::MIN);
        for path in &skeleton {
            for point in &path.points {
                let p = point_units(point);
                let (along, perp) = if vertical { (p.y, p.x) } else { (p.x, p.y) };
                along_min = along_min.min(along);
                along_max = along_max.max(along);
                perp_min = perp_min.min(perp);
                perp_max = perp_max.max(perp);
            }
        }
        let along_extent = along_max - along_min;
        let perp_extent = perp_max - perp_min;
        assert!(
            (along_extent - w_18).abs() <= 1,
            "along-line extent {along_extent} must equal W={w_18} (+-1)"
        );
        let expected_perp = 10 * ls;
        assert!(
            (perp_extent - expected_perp).abs() <= 1,
            "perpendicular extent {perp_extent} must equal 10*ls={expected_perp} (in (W-2ls, W])"
        );
        assert!(perp_extent > w_18 - 2 * ls && perp_extent <= w_18);
    }

    // skin_depth = 4.0: core is 12x12 mm [34,46]x[48,62];
    // W = 120000 - 406 = 119594 units; |k|*ls <= 60000-203 = 59797 ->
    // |k|<=3 (k=3: 48852; k=4: 65136): 7 lines -> perpendicular extent
    // 6*ls = 97704 in (W - 2ls, W]; skin ring (4 mm) segments:
    // |k|<=6 (13 lines), hole |k|<=3 (7 lines): 7*2 + 6*1 = 20.
    let cfg_skin = base_config().float("skin_infill_depth", 4.0).build();
    let core_12 = square_polygon(40.0, 55.0, 12.0);
    let ring_4 = ExPolygon {
        contour: square_fixture().contour,
        holes: vec![core_12.contour.clone()],
    };
    let w_12 = 120_000 - 2 * 203;
    for layer_index in [0_u32, 1] {
        let paths = run(&expoly, bbox, layer_index, &cfg_skin);
        let (skeleton, skin) = split_zones(&paths, layer_index);
        assert!(!skeleton.is_empty(), "skin depth 4: skeleton emits");
        for path in &skeleton {
            for point in &path.points {
                let p = point_units(point);
                assert!(
                    in_expolygon_inclusive(p, &core_12, 1),
                    "skin depth 4: skeleton point {p:?} outside 12x12 core"
                );
            }
        }
        for path in &skin {
            for point in &path.points {
                let p = point_units(point);
                assert!(
                    in_expolygon_inclusive(p, &ring_4, 1),
                    "skin depth 4: skin point {p:?} outside 4 mm ring"
                );
            }
        }
        assert_eq!(
            zone_fill_segments(&skeleton, layer_index, true, center, ls).len(),
            7,
            "skin depth 4: 7 skeleton fill lines"
        );
        assert_eq!(
            zone_fill_segments(&skin, layer_index, false, center, ls).len(),
            20,
            "skin depth 4: 20 skin fill segments"
        );
        let vertical = layer_index.is_multiple_of(2);
        let (mut along_min, mut along_max) = (i64::MAX, i64::MIN);
        let (mut perp_min, mut perp_max) = (i64::MAX, i64::MIN);
        for path in &skeleton {
            for point in &path.points {
                let p = point_units(point);
                let (along, perp) = if vertical { (p.y, p.x) } else { (p.x, p.y) };
                along_min = along_min.min(along);
                along_max = along_max.max(along);
                perp_min = perp_min.min(perp);
                perp_max = perp_max.max(perp);
            }
        }
        let along_extent = along_max - along_min;
        let perp_extent = perp_max - perp_min;
        assert!(
            (along_extent - w_12).abs() <= 1,
            "along-line extent {along_extent} must equal W={w_12} (+-1)"
        );
        let expected_perp = 6 * ls;
        assert!(
            (perp_extent - expected_perp).abs() <= 1,
            "perpendicular extent {perp_extent} must equal 6*ls={expected_perp}"
        );
        assert!(perp_extent > w_12 - 2 * ls && perp_extent <= w_12);
    }
}

#[test]
fn ac5_zone_densities_and_zero_sparse_density() {
    let center = Point2::from_mm(40.0, 55.0);
    let expoly = square_fixture();
    let bbox = square_bbox();
    let ls_25 = ls_25();
    let ls_50 = (s_flow_units() as f64 / 0.5) as i64;
    assert_eq!(ls_25, 16_284);
    assert_eq!(ls_50, 8_142);

    let base = base_config().build();
    let paths = run(&expoly, bbox, 0, &base);
    let (skeleton, skin) = split_zones(&paths, 0);
    assert!(!skeleton.is_empty() && !skin.is_empty());
    let base_skel = line_positions(&zone_fill_segments(&skeleton, 0, true, center, ls_25), true);
    let base_skin = line_positions(&zone_fill_segments(&skin, 0, false, center, ls_25), false);
    assert_pitch(&base_skel, ls_25, "baseline skeleton");
    assert_pitch(&base_skin, ls_25, "baseline skin");

    // skin 25 -> 50 halves the skin pitch; skeleton pitch unchanged.
    let cfg_skin50 = base_config().float("skin_infill_density", 50.0).build();
    let paths = run(&expoly, bbox, 0, &cfg_skin50);
    let (skeleton, skin) = split_zones(&paths, 0);
    assert!(!skeleton.is_empty() && !skin.is_empty());
    assert_pitch(
        &line_positions(&zone_fill_segments(&skeleton, 0, true, center, ls_25), true),
        ls_25,
        "skin50 skeleton",
    );
    assert_pitch(
        &line_positions(&zone_fill_segments(&skin, 0, false, center, ls_50), false),
        ls_50,
        "skin50 skin",
    );

    // skeleton 25 -> 50 halves the skeleton pitch; skin pitch unchanged.
    let cfg_skel50 = base_config().float("skeleton_infill_density", 50.0).build();
    let paths = run(&expoly, bbox, 0, &cfg_skel50);
    let (skeleton, skin) = split_zones(&paths, 0);
    assert!(!skeleton.is_empty() && !skin.is_empty());
    assert_pitch(
        &line_positions(&zone_fill_segments(&skeleton, 0, true, center, ls_50), true),
        ls_50,
        "skel50 skeleton",
    );
    assert_pitch(
        &line_positions(&zone_fill_segments(&skin, 0, false, center, ls_25), false),
        ls_25,
        "skel50 skin",
    );

    // sparse_infill_density = 0 emits zero paths (group_fills continue).
    let cfg_zero = base_config().float("sparse_infill_density", 0.0).build();
    let paths = run(&expoly, bbox, 0, &cfg_zero);
    assert!(
        paths.is_empty(),
        "sparse_infill_density = 0 must emit zero paths, got {}",
        paths.len()
    );
}

fn zone_widths(paths: &[&ExtrusionPath3D]) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for path in paths {
        for point in &path.points {
            min = min.min(point.width);
            max = max.max(point.width);
        }
    }
    (min, max)
}

#[test]
fn ac6_zone_width_keys_and_unchanged_pitch() {
    let ls = ls_25();
    let center = Point2::from_mm(40.0, 55.0);
    let expoly = square_fixture();
    let bbox = square_bbox();

    let baseline_cfg = base_config().build();
    let baseline = run(&expoly, bbox, 0, &baseline_cfg);
    let (base_skel, base_skin) = split_zones(&baseline, 0);
    let base_skel_pos = line_positions(&zone_fill_segments(&base_skel, 0, true, center, ls), true);
    let base_skin_pos =
        line_positions(&zone_fill_segments(&base_skin, 0, false, center, ls), false);
    let (_, base_skin_w) = zone_widths(&base_skin);
    assert!(
        (base_skin_w - 0.4).abs() < 0.001,
        "100% at nozzle 0.4 = 0.4 mm"
    );

    // Skin width runs at nozzle 0.4; skeleton stays at 0.4 mm.
    let skin_cases: [(&str, ConfigView, f32); 4] = [
        (
            "150%",
            base_config()
                .float_or_percent("skin_infill_line_width", 150.0, true)
                .build(),
            0.6,
        ),
        (
            "0 (auto)",
            base_config().float("skin_infill_line_width", 0.0).build(),
            0.45,
        ),
        (
            "0.55 abs",
            base_config().float("skin_infill_line_width", 0.55).build(),
            0.55,
        ),
        ("100%", base_config().build(), 0.4),
    ];
    for (label, cfg, expected_skin) in &skin_cases {
        let paths = run(&expoly, bbox, 0, cfg);
        let (skeleton, skin) = split_zones(&paths, 0);
        assert!(!skeleton.is_empty() && !skin.is_empty(), "{label}");
        let (skin_min, skin_max) = zone_widths(&skin);
        assert!(
            (skin_min - expected_skin).abs() < 0.001 && (skin_max - expected_skin).abs() < 0.001,
            "{label}: skin width {skin_min}..{skin_max} must equal {expected_skin}"
        );
        let (skel_min, skel_max) = zone_widths(&skeleton);
        assert!(
            (skel_min - 0.4).abs() < 0.001 && (skel_max - 0.4).abs() < 0.001,
            "{label}: skeleton width must stay 0.4, got {skel_min}..{skel_max}"
        );
        assert_eq!(
            line_positions(&zone_fill_segments(&skeleton, 0, true, center, ls), true),
            base_skel_pos,
            "{label}: skeleton pitch must be unchanged"
        );
        assert_eq!(
            line_positions(&zone_fill_segments(&skin, 0, false, center, ls), false),
            base_skin_pos,
            "{label}: skin pitch must be unchanged"
        );
    }

    // 100% at nozzle 0.6 = 0.6 mm for both zones.
    let cfg_n06 = base_config().float("nozzle_diameter", 0.6).build();
    let paths = run(&expoly, bbox, 0, &cfg_n06);
    let (skeleton, skin) = split_zones(&paths, 0);
    assert!(!skeleton.is_empty() && !skin.is_empty());
    let (skin_min, skin_max) = zone_widths(&skin);
    assert!(
        (skin_min - 0.6).abs() < 0.001 && (skin_max - 0.6).abs() < 0.001,
        "100% at nozzle 0.6 = 0.6 mm, got {skin_min}..{skin_max}"
    );
    let (skel_min, skel_max) = zone_widths(&skeleton);
    assert!(
        (skel_min - 0.6).abs() < 0.001 && (skel_max - 0.6).abs() < 0.001,
        "skeleton 100% at nozzle 0.6 = 0.6 mm, got {skel_min}..{skel_max}"
    );
    assert_eq!(
        line_positions(&zone_fill_segments(&skeleton, 0, true, center, ls), true),
        base_skel_pos
    );
    assert_eq!(
        line_positions(&zone_fill_segments(&skin, 0, false, center, ls), false),
        base_skin_pos
    );

    // Converse: skeleton width varies at nozzle 0.4; skin stays 0.4 mm.
    let skeleton_cases: [(&str, ConfigView, f32); 4] = [
        (
            "150%",
            base_config()
                .float_or_percent("skeleton_infill_line_width", 150.0, true)
                .build(),
            0.6,
        ),
        (
            "0 (auto)",
            base_config()
                .float("skeleton_infill_line_width", 0.0)
                .build(),
            0.45,
        ),
        (
            "0.55 abs",
            base_config()
                .float("skeleton_infill_line_width", 0.55)
                .build(),
            0.55,
        ),
        ("100%", base_config().build(), 0.4),
    ];
    for (label, cfg, expected_skeleton) in &skeleton_cases {
        let paths = run(&expoly, bbox, 0, cfg);
        let (skeleton, skin) = split_zones(&paths, 0);
        assert!(!skeleton.is_empty() && !skin.is_empty(), "{label}");
        let (skel_min, skel_max) = zone_widths(&skeleton);
        assert!(
            (skel_min - expected_skeleton).abs() < 0.001
                && (skel_max - expected_skeleton).abs() < 0.001,
            "{label}: skeleton width {skel_min}..{skel_max} must equal {expected_skeleton}"
        );
        let (skin_min, skin_max) = zone_widths(&skin);
        assert!(
            (skin_min - 0.4).abs() < 0.001 && (skin_max - 0.4).abs() < 0.001,
            "{label}: skin width must stay 0.4, got {skin_min}..{skin_max}"
        );
        assert_eq!(
            line_positions(&zone_fill_segments(&skeleton, 0, true, center, ls), true),
            base_skel_pos
        );
        assert_eq!(
            line_positions(&zone_fill_segments(&skin, 0, false, center, ls), false),
            base_skin_pos
        );
    }
}

#[test]
fn ac7_shift_phase_counts_and_skeleton_invariance() {
    let expoly = square_fixture();
    let bbox = square_bbox();
    let ls = ls_25();
    let cfg_shift = base_config().float("infill_shift_step", 0.4).build();
    let cfg_zero = base_config().float("infill_shift_step", 0.0).build();
    let c = Point2 {
        x: 400_000_i64,
        y: 550_000_i64,
    };
    // Hand-derived layer horiz_move in mm: layer_id 0,1 -> 0; 2 even ->
    // -0.4*(2/2) = -0.4; 3 odd -> +0.4*(3/2=1) = +0.4; 4 even ->
    // -0.4*(4/2=2) = -0.8.
    let expected_hm_mm = [0.0_f64, 0.0, -0.4, 0.4, -0.8];
    // Skin refpt.x' = c.rotated(-rotate_angle).x: even layer
    // rotate_angle = pi/2 -> c.rotated(-pi/2) = (cy, -cx) -> 550000; odd
    // rotate_angle = pi -> c.rotated(-pi) = (-cx, -cy) -> -400000.
    let mut zero_runs: Vec<(Vec<Vec<Point2>>, Vec<Vec<Point2>>)> = Vec::new();
    for layer_index in 0_u32..5 {
        let paths_shift = run(&expoly, bbox, layer_index, &cfg_shift);
        let (skel_shift, skin_shift) = split_zones(&paths_shift, layer_index);
        let (skin_deg, skel_deg) = zone_angles(layer_index);
        let skel_fills = segments_at_angle(&skel_shift, skel_deg);
        let skin_fills = segments_at_angle(&skin_shift, skin_deg);

        // Counts hand-derived from the extended-bbox grid: 9 skeleton fill
        // lines and 22 skin fill segments on every layer — for layers 2..4 the
        // shift moves which grid lines cross the enlarged hole (10 two-segment
        // + 2 one-segment lines) but the total stays 22.
        assert_eq!(
            skel_fills.len(),
            9,
            "layer {layer_index}: skeleton fill segments"
        );
        assert_eq!(
            skin_fills.len(),
            22,
            "layer {layer_index}: skin fill segments"
        );

        let even = layer_index.is_multiple_of(2);
        let refpt_x = if even { c.y } else { -c.x };
        let hm_units = (expected_hm_mm[layer_index as usize] * 10_000.0).round() as i64;
        let target = refpt_x + hm_units;
        for (a, _b) in &skin_fills {
            // Even layers rotate by pi/2: x' = world y; odd layers rotate
            // by pi: x' = -world x.
            let x_prime = if even { a.y } else { -a.x };
            assert!(
                congruent(x_prime, target, ls),
                "layer {layer_index}: skin x'={x_prime} must be congruent to refpt.x'={refpt_x} + horiz_move={hm_units} = {target} (mod {ls})"
            );
        }

        // Skeleton positions identical to the shift=0 run.
        let paths_zero = run(&expoly, bbox, layer_index, &cfg_zero);
        let (skel_zero, skin_zero) = split_zones(&paths_zero, layer_index);
        assert!(!skel_zero.is_empty() && !skin_zero.is_empty());
        let skel_shift_pts: Vec<Vec<Point2>> =
            skel_shift.iter().map(|p| polyline_units(p)).collect();
        let skel_zero_pts: Vec<Vec<Point2>> = skel_zero.iter().map(|p| polyline_units(p)).collect();
        assert_eq!(
            skel_shift_pts, skel_zero_pts,
            "layer {layer_index}: skeleton must ignore infill_shift_step"
        );
        zero_runs.push((
            skel_zero_pts,
            skin_zero.iter().map(|p| polyline_units(p)).collect(),
        ));
    }

    // At infill_shift_step = 0, skin positions are identical across all five
    // layers modulo the 90-degree layer alternation: layers 0,2,4 share the
    // even orientation and layers 1,3 the odd orientation.
    assert_eq!(zero_runs[0].1, zero_runs[2].1, "even layer 0 == 2");
    assert_eq!(zero_runs[2].1, zero_runs[4].1, "even layer 2 == 4");
    assert_eq!(zero_runs[1].1, zero_runs[3].1, "odd layer 1 == 3");
    assert_ne!(
        zero_runs[0].1, zero_runs[1].1,
        "negative control: odd layers differ by the 90-degree alternation"
    );
}

fn mirror_expoly_x(expoly: &ExPolygon, axis_x: i64) -> ExPolygon {
    let mirror = |ring: &Polygon| Polygon {
        points: ring
            .points
            .iter()
            .map(|p| Point2 {
                x: 2 * axis_x - p.x,
                y: p.y,
            })
            .collect(),
    };
    ExPolygon {
        contour: mirror(&expoly.contour),
        holes: expoly.holes.iter().map(mirror).collect(),
    }
}

#[test]
fn ac8_symmetric_mirror_and_lock_region_clip() {
    let expoly = l_fixture();
    let bbox = l_bbox();
    let axis_x = 400_000_i64; // object bbox [30,50] x [40,58] centre x = 40 mm.
    let mirrored = mirror_expoly_x(&expoly, axis_x);
    let intersection_e = intersection(
        std::slice::from_ref(&expoly),
        std::slice::from_ref(&mirrored),
    );
    let diff_e = difference(
        std::slice::from_ref(&expoly),
        std::slice::from_ref(&mirrored),
    );
    assert!(!intersection_e.is_empty(), "fixture E & M(E) non-empty");
    let diff_area: f64 = diff_e.iter().map(expoly_area_mm2).sum();
    // E - M(E) is the left-arm upper part [30,38] x [46,58]: 8 * 12 = 96 mm^2.
    assert!(
        (diff_area - 96.0).abs() < 0.01,
        "hand-computed E - M(E) area = 96 mm^2, got {diff_area}"
    );

    // The fixture holds infill_lock_depth = 0 so the mirror/lock-region clip
    // is isolated from the lock-depth dilation overlap.
    let cfg_false = base_config()
        .float("skin_infill_depth", 2.0)
        .float("infill_lock_depth", 0.0)
        .bool("symmetric_infill_y_axis", false)
        .build();
    let paths_false = run(&expoly, bbox, 0, &cfg_false);
    assert!(!paths_false.is_empty(), "negative control emits paths");
    let diff_has_vertex = paths_false.iter().any(|path| {
        path.points.iter().any(|point| {
            let p = point_units(point);
            diff_e.iter().any(|d| point_in_expolygon(p, d))
        })
    });
    assert!(
        diff_has_vertex,
        "negative control: symmetric=false must fill E - M(E)"
    );

    let cfg_true = base_config()
        .float("skin_infill_depth", 2.0)
        .float("infill_lock_depth", 0.0)
        .bool("symmetric_infill_y_axis", true)
        .build();
    let paths_true = run(&expoly, bbox, 0, &cfg_true);
    assert!(!paths_true.is_empty(), "symmetric=true emits paths");
    for path in &paths_true {
        for point in &path.points {
            let p = point_units(point);
            assert!(
                in_expolygons_inclusive(p, &intersection_e, 1),
                "symmetric=true vertex {p:?} must lie inside E & M(E) (+1 unit)"
            );
        }
        // Also guard segment interiors against E - M(E).
        for pair in path.points.windows(2) {
            let a = point_units(&pair[0]);
            let b = point_units(&pair[1]);
            let mid = Point2 {
                x: (a.x + b.x) / 2,
                y: (a.y + b.y) / 2,
            };
            assert!(
                !diff_e.iter().any(|d| point_in_expolygon(mid, d)),
                "symmetric=true segment midpoint {mid:?} must not fall in E - M(E)"
            );
        }
    }

    // Skin family phase: hand-derived from the extended object bbox and refpt.
    // Object bbox 20 x 18 mm centred at c=(400000,490000); centre-relative
    // half extents (100000,90000), transpose-merged to 100000, scaled by
    // sqrt(2) -> 141421. Skin rotate_angle = pi/2, refpt = c.rotated(-pi/2)
    // = (cy, -cx) = (490000,-400000). Grid lines at x' = refpt.x + k*ls,
    // k = -9..8 (aligned min 490000 - 9*16284). Rotating by pi/2 maps
    // x' to world y; mirror-back about x leaves y unchanged.
    let ls = ls_25();
    let (_, skin_true) = split_zones(&paths_true, 0);
    let skin_fills = segments_at_angle(&skin_true, 0.0);
    assert!(
        !skin_fills.is_empty(),
        "symmetric=true emits horizontal skin fill lines"
    );
    for (a, b) in &skin_fills {
        assert_eq!(a.y, b.y, "layer-0 skin fill lines are horizontal");
        assert!(
            congruent(a.y, 490_000, ls),
            "skin line y={} must be congruent to refpt.x'=490000 (mod {ls})",
            a.y
        );
    }
}

#[test]
fn ac9_canonical_contour_locked_zigzag_parity() {
    use std::collections::BTreeMap;

    let expoly = square_fixture();
    let bbox = square_bbox();
    // Same 45-degree orientation as OrcaSlicer 2.5.1's locked_zag default on
    // the 20x20 cube; lock_depth = 1 enlarges the 16x16 core to 18x18.
    let cfg = base_config()
        .float("infill_direction", 45.0)
        .float("infill_lock_depth", 1.0)
        .build();
    let ls = ls_25();
    let step = (ls as f64 * std::f64::consts::SQRT_2).round() as i64;
    assert_eq!(step, 23_029, "45-degree line-pitch projection of ls");

    // Canonical 45-degree skin-leg lengths from the kernel's two offsets:
    // middle lines span the inner polygon (skin_depth - s_flow = 20000 - 4071
    // units) at 45 deg -> 22528 units; path-start/end lines span outer-polygon
    // outer boundary (offset -203) to inner-polygon hole boundary (offset
    // -2035) -> 25119 units. These match OrcaSlicer 2.5.1's measured 2.253 mm
    // middle legs and 2.512 mm end legs.
    let expected_mid_leg = (((20_000 - 4_071) as f64) * std::f64::consts::SQRT_2).round() as i64;
    let expected_end_leg =
        (((20_000 - 203 - 2_035) as f64) * std::f64::consts::SQRT_2).round() as i64;
    // Skeleton 18x18 square's inner-polygon diagonal (half 90000 - 2035 units).
    let expected_diag = ((2 * (90_000 - 2_035)) as f64 * std::f64::consts::SQRT_2).round() as i64;
    let seg_len = |(a, b): &(Point2, Point2)| -> i64 {
        ((b.x - a.x) as f64).hypot((b.y - a.y) as f64).round() as i64
    };
    let line_coord = |(a, _b): &(Point2, Point2), angle_deg: f64| -> i64 {
        if angle_close(angle_deg, 45.0) {
            a.y - a.x
        } else {
            a.x + a.y
        }
    };
    let center_c = |angle_deg: f64| -> i64 {
        if angle_close(angle_deg, 45.0) {
            550_000 - 400_000
        } else {
            400_000 + 550_000
        }
    };

    for layer_index in [0_u32, 1] {
        let paths = run(&expoly, bbox, layer_index, &cfg);
        let (skeleton, skin) = split_zones(&paths, layer_index);
        assert_eq!(skeleton.len(), 1, "layer {layer_index}: one skeleton path");
        assert_eq!(skin.len(), 2, "layer {layer_index}: two skin paths");

        // Canonical traversal connects lines only along the contour: for this
        // square every emitted segment is at 0/90 deg (connector) or at the
        // zone's 45/135 deg fill family. The old linker pass emitted ~13/77/
        // 165 deg anchor stubs and missed the 0/90 perimeter lock links.
        let rotation: f64 = if layer_index.is_multiple_of(2) {
            0.0
        } else {
            90.0
        };
        let skin_angle: f64 = (45.0 + rotation).rem_euclid(180.0);
        let skel_angle: f64 = (135.0 + rotation).rem_euclid(180.0);
        for zone in [&skeleton, &skin] {
            for path in zone {
                for (a, b) in path_segments(path) {
                    let angle = segment_angle_deg(a, b);
                    assert!(
                        [0.0, 45.0, 90.0, 135.0]
                            .iter()
                            .any(|&expected| angle_close(angle, expected)),
                        "layer {layer_index}: non-canonical segment angle {angle}"
                    );
                }
            }
        }

        let skin_fills = segments_at_angle(&skin, skin_angle);
        let skel_fills = segments_at_angle(&skeleton, skel_angle);
        // Hand-derived from the 45-degree grid (step 23029 units in c):
        // skin ring c-grid k=-8..8 (17 lines); |k|<=6 cross the hole twice
        // (26 segments), |k|=7,8 cross one corner once (4) -> 30 segments.
        // skeleton 18x18 square k=-7..7 (15 lines), one segment each.
        assert_eq!(
            skin_fills.len(),
            30,
            "layer {layer_index}: skin fill segments"
        );
        assert_eq!(
            skel_fills.len(),
            15,
            "layer {layer_index}: skeleton fill segments"
        );

        // Grid phase/pitch and line counts per k on the 45-degree grid.
        let check_grid = |fills: &[(Point2, Point2)],
                          angle: f64,
                          expected_ks: &BTreeMap<i64, usize>,
                          label: &str| {
            let c0 = center_c(angle);
            let mut counts: BTreeMap<i64, usize> = BTreeMap::new();
            for fill in fills {
                let c = line_coord(fill, angle);
                let k = ((c - c0) as f64 / step as f64).round() as i64;
                let error = c - (c0 + k * step);
                assert!(
                    error.abs() <= 3,
                    "layer {layer_index} {label}: line c={c} off grid k={k} by {error}"
                );
                *counts.entry(k).or_default() += 1;
            }
            assert_eq!(
                &counts, expected_ks,
                "layer {layer_index} {label}: line grid"
            );
        };
        let mut expected_skin_ks: BTreeMap<i64, usize> = BTreeMap::new();
        for k in -8_i64..=8 {
            expected_skin_ks.insert(k, if k.abs() <= 6 { 2 } else { 1 });
        }
        let expected_skel_ks: BTreeMap<i64, usize> = (-7_i64..=7).map(|k| (k, 1)).collect();
        check_grid(&skin_fills, skin_angle, &expected_skin_ks, "skin");
        check_grid(&skel_fills, skel_angle, &expected_skel_ks, "skeleton");

        // Skin leg-length spectrum: 24 middle legs span the canonical inner
        // polygon thickness, 2 start/end legs span outer-to-inner boundaries,
        // 2 short single-band corner legs (< 2 mm), 2 long corner chords.
        let skin_lengths: Vec<i64> = skin_fills.iter().map(seg_len).collect();
        assert_eq!(
            skin_lengths
                .iter()
                .filter(|&&len| (len - expected_mid_leg).abs() <= 3)
                .count(),
            24,
            "layer {layer_index}: middle skin legs must be {expected_mid_leg} units"
        );
        assert_eq!(
            skin_lengths
                .iter()
                .filter(|&&len| (len - expected_end_leg).abs() <= 3)
                .count(),
            2,
            "layer {layer_index}: start/end skin legs must be {expected_end_leg} units"
        );
        assert_eq!(
            skin_lengths.iter().filter(|&&len| len < 20_000).count(),
            2,
            "layer {layer_index}: two short corner skin legs"
        );
        assert_eq!(
            skin_lengths.iter().filter(|&&len| len > 40_000).count(),
            2,
            "layer {layer_index}: two long corner skin chords"
        );
        // Negative guard against the pre-fix geometry: the 2.64 mm clipped
        // linker legs and 2.77 mm raw outer-polygon legs would land here.
        assert!(
            skin_lengths
                .iter()
                .all(|&len| !(26_000..=30_000).contains(&len)),
            "layer {layer_index}: no 2.6-3.0 mm skin legs (old raw/linker span)"
        );

        // Skeleton 18x18: central diagonal reaches the inner-polygon boundary;
        // no skeleton fill may exceed it.
        let skel_lengths: Vec<i64> = skel_fills.iter().map(seg_len).collect();
        let max_skel = *skel_lengths.iter().max().expect("skeleton fills non-empty");
        assert!(
            (max_skel - expected_diag).abs() <= 3,
            "layer {layer_index}: central skeleton diagonal {max_skel} must equal {expected_diag}"
        );
        assert!(skel_lengths.iter().all(|&len| len <= expected_diag + 3));

        // Perimeter locking: every remaining segment is a 0/90 deg contour
        // link of one grid-pitch length. A connected chain with N fill lines
        // and P paths has N-P connectors (skin 30-2=28, skeleton 15-1=14).
        let connect = |zone: &[&ExtrusionPath3D], fill_angle: f64, label: &str| {
            let mut horizontal = 0usize;
            let mut vertical = 0usize;
            for path in zone {
                for seg @ (a, b) in path_segments(path) {
                    let angle = segment_angle_deg(a, b);
                    if angle_close(angle, fill_angle) {
                        continue;
                    }
                    let is_h = angle_close(angle, 0.0);
                    let is_v = angle_close(angle, 90.0);
                    assert!(
                        is_h || is_v,
                        "layer {layer_index} {label}: connector angle {angle} is not 0/90 deg"
                    );
                    let len = seg_len(&seg);
                    assert!(
                        (step - 15..=step + 15).contains(&len),
                        "layer {layer_index} {label}: connector length {len} must be one grid step {step} (+-15)"
                    );
                    if is_h {
                        horizontal += 1;
                    } else {
                        vertical += 1;
                    }
                }
            }
            (horizontal, vertical)
        };
        let (skin_h, skin_v) = connect(&skin, skin_angle, "skin");
        assert_eq!(
            skin_h + skin_v,
            skin_fills.len() - skin.len(),
            "layer {layer_index}: skin connector count"
        );
        assert!(
            skin_h >= 4 && skin_v >= 4,
            "layer {layer_index}: skin lock links must span both axes, got {skin_h}/{skin_v}"
        );
        let (skel_h, skel_v) = connect(&skeleton, skel_angle, "skeleton");
        assert_eq!(
            skel_h + skel_v,
            skel_fills.len() - skeleton.len(),
            "layer {layer_index}: skeleton connector count"
        );
        assert!(
            skel_h >= 4 && skel_v >= 4,
            "layer {layer_index}: skeleton lock links must span both axes, got {skel_h}/{skel_v}"
        );
    }

    // Per-layer shift parity on the 45-degree grid: layer 2 (even, same
    // orientation as layer 0) has skin horiz_move = -0.4 mm * (2/2) = -4000
    // rotated-frame units, projecting to -4000*sqrt(2) = -5657 units along c;
    // skeleton stays unshifted.
    let paths2 = run(&expoly, bbox, 2, &cfg);
    let (skeleton2, skin2) = split_zones(&paths2, 2);
    let shift_c = (-4_000.0_f64 * std::f64::consts::SQRT_2).round() as i64;
    assert_eq!(shift_c, -5_657);
    let skin_fills2 = segments_at_angle(&skin2, 45.0);
    assert!(!skin_fills2.is_empty(), "layer 2 skin fills non-empty");
    let skin_c0 = center_c(45.0) + shift_c;
    for fill in &skin_fills2 {
        let c = line_coord(fill, 45.0);
        let k = ((c - skin_c0) as f64 / step as f64).round() as i64;
        assert!(
            (c - (skin_c0 + k * step)).abs() <= 3,
            "layer 2 skin line c={c} must sit on the -0.4 mm shifted grid"
        );
    }
    let skel_fills2 = segments_at_angle(&skeleton2, 135.0);
    assert_eq!(skel_fills2.len(), 15, "layer 2 skeleton fills");
    let skel_c0 = center_c(135.0);
    for fill in &skel_fills2 {
        let c = line_coord(fill, 135.0);
        let k = ((c - skel_c0) as f64 / step as f64).round() as i64;
        assert!(
            (c - (skel_c0 + k * step)).abs() <= 3,
            "layer 2 skeleton line c={c} must stay on the unshifted grid"
        );
    }
}
