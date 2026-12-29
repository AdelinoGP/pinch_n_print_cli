//! TDD test for packet 152, Step 3 (G3 part 1, AC-N2): `only_one_wall_top`
//! disabled keeps the full wall count on a topmost region.
//!
//! `only_one_wall_top` only collapses the wall stack to a single wall when it
//! is *enabled* AND the region is the topmost shell (`top_shell_index ==
//! Some(0)`). When the key is OFF, a topmost region must still emit the full
//! `max_bead_count`-derived wall count — the gate must not fire. This is the
//! AC-N2 negative case (key off -> full count). The AC-2 second-pass case
//! (`only_one_wall_top=true` collapses to one wall) is added in packet 152
//! Step 4, appended to this same file.
//!
//! Harness mirrors `alternate_extra_wall_tdd.rs`: drives
//! `ArachnePerimeters::run_perimeters` directly and pins the wall count via
//! `max_bead_count` on a square large enough that the cap always binds. Per
//! `alternate_extra_wall_tdd.rs`'s measured mapping, an even `max_bead_count`
//! emits exactly `max_bead_count / 2` walls.

use arachne_perimeters::ArachnePerimeters;
use slicer_ir::{ConfigView, ExPolygon, WallLoop};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

const BEAD_WIDTH_MM: f32 = 1.0;
/// Large enough that the bead cap, not the polygon's geometry, is the
/// binding constraint on the emitted wall count.
const SQUARE_SIDE_MM: f32 = 20.0;
/// Even so the emitted wall count is exactly `max_bead_count / 2` == 2 walls
/// at baseline (see `alternate_extra_wall_tdd.rs` for the measured mapping).
const BASE_MAX_BEAD_COUNT: i64 = 4;
const BASE_WALL_COUNT: usize = 2;

/// Required-read baseline (packet 06 5c', item 11): the classified reads in
/// `run_perimeters`/`arachne_params_from_config` are now `require_*`; the view
/// holds every key those paths read, at manifest-default values. `line_width`
/// holds its post-expansion default (1.125 x nozzle_diameter): the raw 0 is
/// the auto sentinel expanded at Phase B and cannot survive the D-162 spacing
/// gate. Tests layer their own keys on top so the explicit value wins.
fn base_config() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .float("layer_height", 0.2)
        .float("nozzle_diameter", 0.4)
        .float("line_width", 0.45)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .int("extra_perimeters", 0)
        .bool("precise_outer_wall", false)
        .string("wall_sequence", "InnerOuter")
        .int("support_raft_layers", 0)
        .string("wall_direction", "counter_clockwise")
        .bool("alternate_extra_wall", false)
        .bool("spiral_mode", false)
        .float("sparse_infill_density", 20.0)
        .bool("only_one_wall_first_layer", false)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        .float("bridge_flow", 1.0)
        .bool("thick_bridges", false)
        .float("seam_candidate_angle_threshold_deg", 30.0)
}

fn make_config(only_one_wall_top: bool) -> ConfigView {
    base_config()
        .float("inner_wall_line_width", BEAD_WIDTH_MM as f64)
        .float("outer_wall_line_width", BEAD_WIDTH_MM as f64)
        .int("wall_loops", BASE_WALL_COUNT as i64)
        .int("max_bead_count", BASE_MAX_BEAD_COUNT)
        .bool("only_one_wall_top", only_one_wall_top)
        .build()
}

fn make_region(z: f32, top_shell_index: Option<u8>) -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(z)
        .add_polygon(square_polygon(0.0, 0.0, SQUARE_SIDE_MM))
        .top_shell_index(top_shell_index)
        .build()
}

fn wall_loop_count(config: &ConfigView, top_shell_index: Option<u8>) -> usize {
    let module = ArachnePerimeters::from_config(config).unwrap();
    // A non-zero layer so is_initial_layer is false and the only_one_wall_top
    // topmost gate (region metadata) is the only thing that could collapse.
    let regions = vec![make_region(1.0, top_shell_index)];
    let paint = PaintRegionLayerView::new(5);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(5, &regions, &paint, &mut output, config)
        .unwrap();

    output.wall_loops().len()
}

/// AC-N2 (key off -> full count): with `only_one_wall_top=false`, a topmost
/// region (top_shell_index == Some(0)) must still emit the FULL baseline wall
/// count (BASE_WALL_COUNT == 2), not a single collapsed wall. The gate only
/// collapses when the key is ON.
#[test]
fn only_one_wall_top_disabled() {
    let config = make_config(false);

    let count = wall_loop_count(&config, Some(0));

    assert_eq!(
        count, BASE_WALL_COUNT,
        "only_one_wall_top=false must NOT collapse the wall stack; a topmost \
         region (top_shell_index == Some(0)) must emit the full baseline wall \
         count ({BASE_WALL_COUNT}); got {count}"
    );
}

/// AC-2 (packet 152 Step 4, G3 part 2): for a NON-topmost region whose top
/// surface is a SUB-AREA (`top_solid_fill` set), `only_one_wall_top=true` must
/// (a) emit a single wall (`inset_idx == 0`) whose centroid lies inside the top
/// sub-area, and (b) the non-top remainder's inner walls must have `inset_idx`
/// incremented by 1 relative to a naive single-pass run (`only_one_wall_top=
/// false`) on the same region.
///
/// PnP resolves the top-area source from `top_solid_fill` (not Orca's
/// `diff_ex(infill_contour, upper_slices_clipped)` — PnP has no `upper_slices`
/// access), recorded in `D-152-TOP-AREA-SOURCE`. The renumbering assertion (b)
/// is the primary lock; the single-top-wall assertion (a) is checked via
/// centroid containment in the top sub-area bounding box.
#[test]
fn only_one_wall_top_second_pass() {
    const MAX_BEAD: i64 = 6; // -> 3 walls in the naive single pass ({0,1,2})

    let naive_config = ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .float("inner_wall_line_width", BEAD_WIDTH_MM as f64)
        .float("outer_wall_line_width", BEAD_WIDTH_MM as f64)
        .int("wall_loops", BASE_WALL_COUNT as i64)
        .int("max_bead_count", MAX_BEAD)
        .bool("only_one_wall_top", false)
        // Required-read baseline (packet 06 5c', item 11): see make_config;
        // this path additionally reaches `min_width_top_surface` in the
        // second-pass function, so it is held here at its default 0.0.
        .float("layer_height", 0.2)
        .float("nozzle_diameter", 0.4)
        .float("line_width", 0.45)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .int("extra_perimeters", 0)
        .bool("precise_outer_wall", false)
        .string("wall_sequence", "InnerOuter")
        .int("support_raft_layers", 0)
        .string("wall_direction", "counter_clockwise")
        .bool("alternate_extra_wall", false)
        .bool("spiral_mode", false)
        .float("sparse_infill_density", 20.0)
        .bool("only_one_wall_first_layer", false)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        .float("bridge_flow", 1.0)
        .bool("thick_bridges", false)
        .float("seam_candidate_angle_threshold_deg", 30.0)
        .float("min_width_top_surface", 0.0)
        .build();
    let second_config = ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .float("inner_wall_line_width", BEAD_WIDTH_MM as f64)
        .float("outer_wall_line_width", BEAD_WIDTH_MM as f64)
        .int("wall_loops", BASE_WALL_COUNT as i64)
        .int("max_bead_count", MAX_BEAD)
        .bool("only_one_wall_top", true)
        // Required-read baseline (packet 06 5c', item 11): see make_config.
        .float("layer_height", 0.2)
        .float("nozzle_diameter", 0.4)
        .float("line_width", 0.45)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .int("extra_perimeters", 0)
        .bool("precise_outer_wall", false)
        .string("wall_sequence", "InnerOuter")
        .int("support_raft_layers", 0)
        .string("wall_direction", "counter_clockwise")
        .bool("alternate_extra_wall", false)
        .bool("spiral_mode", false)
        .float("sparse_infill_density", 20.0)
        .bool("only_one_wall_first_layer", false)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        .float("bridge_flow", 1.0)
        .bool("thick_bridges", false)
        .float("seam_candidate_angle_threshold_deg", 30.0)
        .float("min_width_top_surface", 0.0)
        .build();

    // Top sub-area: a 4 mm square in the corner of the 20 mm region square.
    let top_fill: Vec<ExPolygon> = vec![square_polygon(2.0, 2.0, 4.0)];

    let naive_regions = vec![SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(1.0)
        .add_polygon(square_polygon(0.0, 0.0, SQUARE_SIDE_MM))
        .top_shell_index(Some(1)) // non-topmost
        .top_solid_fill(top_fill.clone())
        .build()];
    let second_regions = vec![SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(1.0)
        .add_polygon(square_polygon(0.0, 0.0, SQUARE_SIDE_MM))
        .top_shell_index(Some(1)) // non-topmost
        .top_solid_fill(top_fill.clone())
        .build()];

    let naive_walls = run_and_collect(&naive_config, &naive_regions);
    let second_walls = run_and_collect(&second_config, &second_regions);

    // (a) exactly one inset-0 wall lies entirely inside the top sub-area (the
    // single top wall). The not-top remainder's outer wall also has inset_idx
    // == 0 but spans the whole region, so it is excluded by the
    // all-points-inside check.
    let (minx, miny, maxx, maxy) = top_fill_bbox(&top_fill);
    let top_walls = second_walls
        .iter()
        .filter(|w| w.perimeter_index == 0 && wall_inside_top_fill(&w.path, minx, miny, maxx, maxy))
        .count();
    assert_eq!(
        top_walls, 1,
        "second pass must emit exactly one inset-0 wall inside the top sub-area; got {top_walls}"
    );

    // (b) renumbering lock: every inner wall (inset_idx > 0) of the second
    // pass must be a naive inner wall + 1. This is the G3 part-2 `inset_idx`
    // renumbering (`++el.inset_idx` on each inner perimeter, BEFORE merge).
    // Without the renumbering, the second pass would re-emit inner walls at
    // the naive pidx values (e.g. 1-1 == 0, which is never a naive inner
    // wall), so this assertion fails closed if the renumber is dropped.
    let mut naive_inner: Vec<i64> = naive_walls
        .iter()
        .filter(|w| w.perimeter_index > 0)
        .map(|w| w.perimeter_index as i64)
        .collect();
    naive_inner.sort_unstable();
    let mut second_inner: Vec<i64> = second_walls
        .iter()
        .filter(|w| w.perimeter_index > 0)
        .map(|w| w.perimeter_index as i64)
        .collect();
    second_inner.sort_unstable();
    assert!(
        !second_inner.is_empty(),
        "second pass must emit inner (non-top) walls to exercise the renumber"
    );
    for &x in &second_inner {
        assert!(
            naive_inner.contains(&(x - 1)),
            "second-pass inner wall inset_idx {x} is not a naive inner wall + 1; \
             second_inner={second_inner:?}, naive_inner={naive_inner:?}"
        );
    }
}

fn run_and_collect(config: &ConfigView, regions: &[SliceRegionView]) -> Vec<WallLoop> {
    let module = ArachnePerimeters::from_config(config).unwrap();
    let paint = PaintRegionLayerView::new(5);
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(5, regions, &paint, &mut output, config)
        .unwrap();
    output.wall_loops().to_vec()
}

/// Bounding box (mm) of the top sub-area, expanded by a 1 mm margin so the
/// single top wall (offset outward by ~half a bead width) is still contained.
fn top_fill_bbox(top_fill: &[ExPolygon]) -> (f64, f64, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for ep in top_fill {
        for p in &ep.contour.points {
            let x = p.x as f64;
            let y = p.y as f64;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    (min_x - 1.0, min_y - 1.0, max_x + 1.0, max_y + 1.0)
}

/// True if every point of the wall path (mm-space x/y) lies inside the given
/// top sub-area bounding box — i.e. the wall is the single top-area wall, not
/// the not-top remainder's outer wall (which spans the whole region).
fn wall_inside_top_fill(
    path: &slicer_ir::ExtrusionPath3D,
    minx: f64,
    miny: f64,
    maxx: f64,
    maxy: f64,
) -> bool {
    if path.points.is_empty() {
        return false;
    }
    for p in &path.points {
        let x = p.x as f64;
        let y = p.y as f64;
        if x < minx || x > maxx || y < miny || y > maxy {
            return false;
        }
    }
    true
}

/// Regression: the second pass must publish the region's fill area. Canonical
/// `PerimeterGenerator.cpp::process_arachne` sets
/// `infill_contour = union_ex(top_expolygons, inner_wall_tool_paths.getInnerContour())`
/// (or the fallback pass's inner contour when no top area survives). The
/// second pass used to discard both inner contours and never set
/// `infill_areas`, so the host partition received an empty wall inset: the
/// top sub-area and the whole non-top interior got no fill (previously masked
/// by an unclipped top-fill pass-through that printed over the walls).
#[test]
fn only_one_wall_top_second_pass_publishes_infill_areas() {
    let config = base_config()
        .float("inner_wall_line_width", BEAD_WIDTH_MM as f64)
        .float("outer_wall_line_width", BEAD_WIDTH_MM as f64)
        .int("wall_loops", BASE_WALL_COUNT as i64)
        .int("max_bead_count", 6)
        .bool("only_one_wall_top", true)
        // The second-pass function reads this via `require_abs_value`, so the
        // view must hold it at its manifest default 0.0 (no filter).
        .float("min_width_top_surface", 0.0)
        .build();
    let regions = vec![SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(1.0)
        .add_polygon(square_polygon(0.0, 0.0, SQUARE_SIDE_MM))
        .top_shell_index(Some(1)) // non-topmost, with an exposed top sub-area
        .top_solid_fill(vec![square_polygon(0.0, 0.0, 4.0)])
        .build()];
    let module = ArachnePerimeters::from_config(&config).unwrap();
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(
            5,
            &regions,
            &PaintRegionLayerView::new(5),
            &mut output,
            &config,
        )
        .unwrap();
    assert!(
        !output.wall_loops().is_empty(),
        "the second pass must emit walls"
    );
    let infill: Vec<ExPolygon> = output.infill_areas().iter().flatten().cloned().collect();
    // Region: 20 mm square centred on the origin; top sub-area: 4 mm square
    // at the centre. Canonical infill contour = top sub-area ∪ inner contour
    // of the non-top walls (3 x 1 mm walls around the outer edge and around
    // the top sub-area), so the remainder's fill is a ring with a hole. The top
    // sub-area's centre and the ring get fill; a point inside the remainder's
    // walls around the top sub-area does not. `separateOutInnerContour` unions
    // the contour loops with the even-odd rule, so the ring's hole loop must
    // cut its hole whatever its winding.
    for (x, y) in [(0.0f32, 0.0f32), (6.5, 0.0), (-6.5, -6.5)] {
        assert!(
            infill.iter().any(|ep| ex_polygon_contains(ep, x, y)),
            "the second pass must publish a fill area covering ({x}, {y}); got {} polygon(s)",
            infill.len()
        );
    }
    assert!(
        !infill.iter().any(|ep| ex_polygon_contains(ep, -4.0, 0.0)),
        "(-4, 0) lies inside the walls around the top sub-area and must not be fill"
    );
}

/// Canonical `process_arachne` unions the top sub-area's FULL polygon set into
/// `infill_contour`:
///
/// ```text
/// infill_contour = union_ex(top_expolygons, inner_wall_tool_paths.getInnerContour());
/// ```
///
/// `top_expolygons` — not the single-wall pass's inner contour. Those differ by
/// the wall's own width: the inner contour is the top area shrunk by one bead,
/// so a formula that unioned it would leave the wall band of the top surface
/// unfilled even though canonical's later `offset2_ex` shrink-expand is
/// measured from the full area.
///
/// The band is measured here as: inside the top sub-area's expanded footprint
/// (4 mm square + the 0.85 mm `offset2_ex` expansion = 2.85 mm half-side) but
/// outside the 1 mm bead that the single top wall occupies (so >= 1.85 mm from
/// the centre). `(2.35, 0)` sits in the middle of it. This point is fill under
/// the canonical union and NOT fill under an inner-contour-only union, which is
/// exactly the regression this pins.
#[test]
fn only_one_wall_top_infill_contour_includes_the_top_wall_band() {
    let config = base_config()
        .float("inner_wall_line_width", BEAD_WIDTH_MM as f64)
        .float("outer_wall_line_width", BEAD_WIDTH_MM as f64)
        .int("wall_loops", BASE_WALL_COUNT as i64)
        .int("max_bead_count", 6)
        .bool("only_one_wall_top", true)
        // The second-pass function reads this via `require_abs_value`, so the
        // view must hold it at its manifest default 0.0 (no filter).
        .float("min_width_top_surface", 0.0)
        .build();
    let regions = vec![SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(1.0)
        .add_polygon(square_polygon(0.0, 0.0, SQUARE_SIDE_MM))
        .top_shell_index(Some(1)) // non-topmost, with an exposed top sub-area
        .top_solid_fill(vec![square_polygon(0.0, 0.0, 4.0)])
        .build()];
    let module = ArachnePerimeters::from_config(&config).unwrap();
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(
            5,
            &regions,
            &PaintRegionLayerView::new(5),
            &mut output,
            &config,
        )
        .unwrap();
    let infill: Vec<ExPolygon> = output.infill_areas().iter().flatten().cloned().collect();

    // The top wall band: inside `top_expolygons`, outside the top bead.
    assert!(
        infill.iter().any(|ep| ex_polygon_contains(ep, 2.35, 0.0)),
        "canonical `union_ex(top_expolygons, inner_contour)` covers the top \
         sub-area's wall band; (2.35, 0) must be fill, got {} polygon(s)",
        infill.len()
    );
    // The remainder's inner contour still bounds the far side.
    assert!(
        !infill.iter().any(|ep| ex_polygon_contains(ep, -4.0, 0.0)),
        "the not-top walls must still cut their own band out of the fill"
    );
}

/// Even-odd point-in-ExPolygon test (contour minus holes).
fn ex_polygon_contains(ep: &ExPolygon, x_mm: f32, y_mm: f32) -> bool {
    let p = slicer_ir::Point2::from_mm(x_mm, y_mm);
    let inside = |pts: &[slicer_ir::Point2]| {
        let mut c = false;
        let n = pts.len();
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            if (a.y > p.y) != (b.y > p.y) {
                let t = (p.y - a.y) as f64 / (b.y - a.y) as f64;
                if (p.x as f64) < a.x as f64 + t * (b.x - a.x) as f64 {
                    c = !c;
                }
            }
        }
        c
    };
    inside(&ep.contour.points) && !ep.holes.iter().any(|h| inside(&h.points))
}
