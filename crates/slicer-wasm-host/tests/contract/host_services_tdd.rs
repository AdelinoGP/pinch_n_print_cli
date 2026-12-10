//! TDD tests for real host-service implementations.
//!
//! These tests prove that the geometry ops (clip, offset, simplify) produce
//! non-placeholder results via real Clipper2 dispatch, that unsupported mesh
//! operations fail diagnostically, and that timing is monotonic.

use slicer_wasm_host::host::{
    ir_clip_polygons, ir_offset_polygons, ir_simplify_polygon, ExPolygon as WitExPolygon,
    HostExecutionContextBuilder, Point2 as WitPoint2, Polygon as WitPolygon,
};

fn make_square_ir(x: i64, y: i64, size: i64) -> slicer_ir::ExPolygon {
    slicer_ir::ExPolygon {
        contour: slicer_ir::Polygon {
            points: vec![
                slicer_ir::Point2 { x, y },
                slicer_ir::Point2 { x: x + size, y },
                slicer_ir::Point2 {
                    x: x + size,
                    y: y + size,
                },
                slicer_ir::Point2 { x, y: y + size },
            ],
        },
        holes: Vec::new(),
    }
}

// â”€â”€ A. Clip polygons â€” real Clipper2 results â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

fn make_square_wit(x: i64, y: i64, size: i64) -> WitExPolygon {
    WitExPolygon {
        contour: WitPolygon {
            points: vec![
                WitPoint2 { x, y },
                WitPoint2 { x: x + size, y },
                WitPoint2 {
                    x: x + size,
                    y: y + size,
                },
                WitPoint2 { x, y: y + size },
            ],
        },
        holes: Vec::new(),
    }
}

fn ring_area(points: &[slicer_ir::Point2]) -> i128 {
    if points.len() < 3 {
        return 0;
    }
    let mut twice_area: i128 = 0;
    for i in 0..points.len() {
        let a = &points[i];
        let b = &points[(i + 1) % points.len()];
        twice_area += a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128;
    }
    twice_area.abs() / 2
}

fn expolygon_area(ep: &slicer_ir::ExPolygon) -> i128 {
    let contour = ring_area(&ep.contour.points);
    let holes: i128 = ep.holes.iter().map(|h| ring_area(&h.points)).sum();
    contour - holes
}

fn expolygons_bounds(eps: &[slicer_ir::ExPolygon]) -> (i64, i64, i64, i64) {
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    for p in eps.iter().flat_map(|ep| ep.contour.points.iter()) {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    (min_x, min_y, max_x, max_y)
}

#[test]
fn clip_polygons_host_service_maps_each_operation_to_exact_area_and_bounds() {
    use slicer_wasm_host::host::layer::slicer::common::host_services as hs;

    let subject = make_square_wit(0, 0, 100_000);
    let clip = make_square_wit(50_000, 0, 100_000);
    let mut ctx = HostExecutionContextBuilder::new("test-mod", 0.0, 0.0).build();

    let cases = [
        (
            "Union",
            hs::ClipOperation::Union,
            15_000_000_000i128,
            1usize,
            (0, 0, 150_000, 100_000),
        ),
        (
            "Intersection",
            hs::ClipOperation::Intersection,
            5_000_000_000i128,
            1usize,
            (50_000, 0, 100_000, 100_000),
        ),
        (
            "Difference",
            hs::ClipOperation::Difference,
            5_000_000_000i128,
            1usize,
            (0, 0, 50_000, 100_000),
        ),
        (
            "Xor",
            hs::ClipOperation::Xor,
            10_000_000_000i128,
            2usize,
            (0, 0, 150_000, 100_000),
        ),
    ];

    for (name, op, expected_area, expected_components, expected_bounds) in cases {
        let result =
            hs::Host::clip_polygons(&mut ctx, vec![subject.clone()], vec![clip.clone()], op)
                .unwrap_or_else(|e| panic!("{name}: clip_polygons host service failed: {e}"));
        let ir_result = slicer_wasm_host::marshal::leaf::wit_to_ir_expolygons(&result);

        assert_eq!(
            ir_result.len(),
            expected_components,
            "{name}: component count"
        );
        let area: i128 = ir_result.iter().map(expolygon_area).sum();
        assert_eq!(area, expected_area, "{name}: net area in units^2");
        assert_eq!(
            expolygons_bounds(&ir_result),
            expected_bounds,
            "{name}: contour bounds"
        );
    }
}

#[test]
fn clip_with_empty_clip_set_returns_subject() {
    let a = make_square_ir(0, 0, 100_000);
    let result = ir_clip_polygons(&[a], &[], slicer_core::polygon_ops::ClipOperation::Union);

    assert_eq!(result.len(), 1, "union with empty clip returns the subject");
    assert_eq!(
        expolygon_area(&result[0]),
        10_000_000_000,
        "subject area is preserved"
    );
    assert_eq!(
        expolygons_bounds(&result),
        (0, 0, 100_000, 100_000),
        "subject bounds are preserved"
    );
}

// â”€â”€ B. Offset polygons â€” real Clipper2 results â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn offset_positive_expands_polygon() {
    let square = make_square_ir(0, 0, 100_000); // 10mm
    let result = ir_offset_polygons(
        &[square],
        1.0, // 1mm outward
        slicer_core::polygon_ops::OffsetJoinType::Miter,
    );

    assert!(!result.is_empty(), "offset should produce output");
    // Expanded polygon should have larger extents
    let max_x = result
        .iter()
        .flat_map(|p| p.contour.points.iter().map(|pt| pt.x))
        .max()
        .unwrap();
    assert!(
        max_x > 100_000,
        "offset +1mm should expand beyond 10mm, got max_x={max_x}"
    );
}

#[test]
fn offset_negative_shrinks_polygon() {
    let square = make_square_ir(0, 0, 100_000); // 10mm
    let result = ir_offset_polygons(
        &[square],
        -1.0, // 1mm inward
        slicer_core::polygon_ops::OffsetJoinType::Miter,
    );

    assert!(
        !result.is_empty(),
        "inward offset of large polygon should still produce output"
    );
    let max_x = result
        .iter()
        .flat_map(|p| p.contour.points.iter().map(|pt| pt.x))
        .max()
        .unwrap();
    assert!(
        max_x < 100_000,
        "offset -1mm should shrink below 10mm, got max_x={max_x}"
    );
}

// â”€â”€ C. Simplify polygon â€” collinearity removal â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn simplify_removes_collinear_points() {
    // A square with an extra collinear point on one edge
    let pts = vec![
        slicer_ir::Point2 { x: 0, y: 0 },
        slicer_ir::Point2 { x: 50, y: 0 }, // collinear with neighbors
        slicer_ir::Point2 { x: 100, y: 0 },
        slicer_ir::Point2 { x: 100, y: 100 },
        slicer_ir::Point2 { x: 0, y: 100 },
    ];

    let result = ir_simplify_polygon(pts);
    assert_eq!(
        result.len(),
        4,
        "collinear point should be removed, got {}",
        result.len()
    );
}

#[test]
fn simplify_preserves_non_collinear_polygon() {
    let pts = vec![
        slicer_ir::Point2 { x: 0, y: 0 },
        slicer_ir::Point2 { x: 100, y: 0 },
        slicer_ir::Point2 { x: 100, y: 100 },
        slicer_ir::Point2 { x: 0, y: 100 },
    ];

    let result = ir_simplify_polygon(pts);
    assert_eq!(result.len(), 4, "no collinear points to remove");
}

#[test]
fn simplify_handles_degenerate_input() {
    let pts = vec![
        slicer_ir::Point2 { x: 0, y: 0 },
        slicer_ir::Point2 { x: 100, y: 0 },
    ];
    let result = ir_simplify_polygon(pts);
    assert_eq!(result.len(), 2, "degenerate input should be returned as-is");
}

// â”€â”€ D. Mesh queries â€” explicit diagnostic failures â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn object_bounds_fails_with_diagnostic_when_mesh_not_wired() {
    use slicer_wasm_host::host::layer::slicer::common::host_services as hs;

    let mut ctx = HostExecutionContextBuilder::new("test-mod", 0.0, 0.0).build();

    let result = hs::Host::object_bounds(&mut ctx, "obj-1".to_string());
    assert!(
        result.is_err(),
        "object_bounds should fail when mesh is not wired"
    );
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("OBJECT_NOT_FOUND") || msg.contains("object-bounds"),
        "error should identify the missing object: {msg}"
    );
    assert!(msg.contains("obj-1"), "error should name the object: {msg}");
}

#[test]
fn raycast_returns_none_when_mesh_not_wired() {
    use slicer_wasm_host::host::layer::slicer::common::host_services as hs;

    let mut ctx = HostExecutionContextBuilder::new("test-mod", 0.0, 0.0).build();

    let result = hs::Host::raycast_z_down(&mut ctx, "obj-1".to_string(), 5.0, 5.0, 10.0);
    assert!(result.is_ok(), "raycast should succeed (returning None)");
    assert_eq!(
        result.unwrap(),
        None,
        "raycast should return None when mesh not wired"
    );
}

// â”€â”€ E. Timing semantics â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn now_us_is_monotonic_within_call() {
    use slicer_wasm_host::host::layer::slicer::common::host_services as hs;

    let mut ctx = HostExecutionContextBuilder::new("test-mod", 0.0, 0.0).build();

    let t1 = hs::Host::now_us(&mut ctx).unwrap();
    // Do a small amount of work to ensure time advances
    let _ = (0..1000).sum::<u64>();
    let t2 = hs::Host::now_us(&mut ctx).unwrap();
    assert!(t2 >= t1, "now_us should be monotonic: t1={t1}, t2={t2}");
}

// â”€â”€ F. Guest-visible behavior changes with different inputs â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn clip_result_changes_when_clip_polygon_moves() {
    let subject = make_square_ir(0, 0, 100_000);
    let clip_near = make_square_ir(50_000, 0, 100_000);
    let clip_far = make_square_ir(200_000, 0, 100_000); // no overlap

    let result_near = ir_clip_polygons(
        &[subject.clone()],
        &[clip_near],
        slicer_core::polygon_ops::ClipOperation::Intersection,
    );
    let result_far = ir_clip_polygons(
        &[subject],
        &[clip_far],
        slicer_core::polygon_ops::ClipOperation::Intersection,
    );

    assert!(
        !result_near.is_empty(),
        "near clip should produce intersection"
    );
    assert!(
        result_far.is_empty(),
        "far clip should produce empty intersection"
    );
}

// ── G. Module log forwarding ──────────────────────────────────────────────

#[test]
fn forward_module_logs_stashes_in_thread_local() {
    use slicer_wasm_host::dispatch::forward_module_logs;

    let messages = vec![
        ("info".to_string(), "hello from module".to_string()),
        ("warn".to_string(), "something suspicious".to_string()),
        ("error".to_string(), "something failed".to_string()),
    ];

    forward_module_logs("com.core.test-module", &messages);

    // Assert thread-local stash.
    let stashed = slicer_wasm_host::dispatch::last_log_messages_for_test();
    assert_eq!(stashed.len(), 3, "should have stashed 3 messages");
    assert_eq!(
        stashed[0],
        ("info".to_string(), "hello from module".to_string())
    );
    assert_eq!(
        stashed[1],
        ("warn".to_string(), "something suspicious".to_string())
    );
    assert_eq!(
        stashed[2],
        ("error".to_string(), "something failed".to_string())
    );
}

#[test]
fn forward_module_logs_clears_stash_on_read() {
    use slicer_wasm_host::dispatch::{forward_module_logs, last_log_messages_for_test};

    forward_module_logs("mod", &[("info".to_string(), "msg".to_string())]);

    let first = last_log_messages_for_test();
    assert_eq!(first.len(), 1);

    let second = last_log_messages_for_test();
    assert_eq!(second.len(), 0, "stash should be empty after drain");
}

/// The human `log`-facade channel collapses identical `(level, message)` pairs
/// to one emission and reports the occurrence count at slice end, while the
/// thread-local stash that feeds the structured `module_log` JSONL stream keeps
/// every record. A per-call module `warn` can otherwise fire tens of thousands
/// of times in a single slice.
#[test]
fn forward_module_logs_dedups_human_channel_but_not_the_stash() {
    use slicer_wasm_host::dispatch::{
        drain_module_log_repeats, forward_module_logs, last_log_messages_for_test,
    };

    // Unique to this test: the dedup table is process-global, so a shared
    // message text would collide with any other test in this binary.
    let repeated = "dedup-tdd: identical warn from a hot module".to_string();
    let once_only = "dedup-tdd: emitted exactly once".to_string();

    let messages = vec![
        ("warn".to_string(), repeated.clone()),
        ("warn".to_string(), repeated.clone()),
        ("warn".to_string(), repeated.clone()),
        ("info".to_string(), once_only.clone()),
    ];
    forward_module_logs("com.core.dedup-test", &messages);

    // The stash (→ JSONL `module_log`) keeps every occurrence.
    let stashed = last_log_messages_for_test();
    assert_eq!(
        stashed.len(),
        4,
        "the structured stream must not be de-duplicated"
    );
    assert_eq!(stashed.iter().filter(|(_, m)| *m == repeated).count(), 3);

    // The human channel reports the repeat with its total occurrence count;
    // a pair seen exactly once has nothing to summarize and is omitted.
    let repeats = drain_module_log_repeats();
    let mine: Vec<_> = repeats
        .iter()
        .filter(|r| r.message == repeated || r.message == once_only)
        .collect();
    assert_eq!(mine.len(), 1, "only the repeated pair is summarized");
    assert_eq!(mine[0].level, "warn");
    assert_eq!(mine[0].count, 3);
    assert_eq!(mine[0].target, "slicer_module::com.core.dedup-test");

    // Draining clears the table, so a second slice starts from zero.
    assert!(drain_module_log_repeats()
        .iter()
        .all(|r| r.message != repeated));
}
