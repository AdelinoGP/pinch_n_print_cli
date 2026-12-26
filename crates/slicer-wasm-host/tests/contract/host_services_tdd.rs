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

// Host trait object: the WIT simplify services honour tolerance_mm
// (packet 12, AC-7/AC-8). Assertions read the WIT Polygon/Point2 values the
// guest actually receives (the generated point type has no PartialEq, so
// comparisons go through its x/y fields as plain tuples).

/// The AC-1 ring as WIT values: a 100000-unit square with a 200-unit
/// (0.02 mm) bump above the midpoint of its bottom edge.
fn bump_ring_wit() -> WitPolygon {
    WitPolygon {
        points: vec![
            WitPoint2 { x: 0, y: 0 },
            WitPoint2 { x: 50_000, y: 200 },
            WitPoint2 { x: 100_000, y: 0 },
            WitPoint2 {
                x: 100_000,
                y: 100_000,
            },
            WitPoint2 { x: 0, y: 100_000 },
        ],
    }
}

/// Read a WIT polygon back as plain coordinate tuples.
fn wit_points(polygon: &WitPolygon) -> Vec<(i64, i64)> {
    polygon.points.iter().map(|p| (p.x, p.y)).collect()
}

#[test]
fn host_simplify_polygon_honours_a_positive_tolerance() {
    use slicer_wasm_host::host::layer::slicer::common::host_services as hs;

    let mut ctx = HostExecutionContextBuilder::new("test-mod", 0.0, 0.0).build();
    let four_corners = vec![(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)];
    let all_five = vec![
        (0, 0),
        (50_000, 200),
        (100_000, 0),
        (100_000, 100_000),
        (0, 100_000),
    ];

    // 0.05 mm = 500 units: the 200-unit bump is inside the tolerance and is
    // retired; the four corners survive in input order.
    let at_positive = hs::Host::simplify_polygon(&mut ctx, bump_ring_wit(), 0.05)
        .expect("host simplify_polygon must succeed");
    assert_eq!(
        wit_points(&at_positive),
        four_corners,
        "a positive tolerance must run Douglas-Peucker through the host trait object"
    );
    // 0.0 takes the exact collinear drop, which keeps all five vertices of
    // this ring (none is collinear) — the pre-packet behaviour.
    let at_zero = hs::Host::simplify_polygon(&mut ctx, bump_ring_wit(), 0.0)
        .expect("host simplify_polygon must succeed");
    assert_eq!(
        wit_points(&at_zero),
        all_five,
        "a zero tolerance must keep the exact collinear drop"
    );
    // 0.001 mm = 10 units: still far outside the 200-unit bump.
    let at_small = hs::Host::simplify_polygon(&mut ctx, bump_ring_wit(), 0.001)
        .expect("host simplify_polygon must succeed");
    assert_eq!(
        wit_points(&at_small),
        all_five,
        "a 10-unit epsilon cannot retire a 200-unit bump"
    );
}

#[test]
fn host_simplify_polygon_batch_honours_each_items_tolerance() {
    use slicer_wasm_host::host::layer::slicer::common::host_services as hs;

    let mut ctx = HostExecutionContextBuilder::new("test-mod", 0.0, 0.0).build();
    let ring = bump_ring_wit();
    let requests = vec![
        hs::SimplifyRequest {
            polygon: ring.clone(),
            tolerance_mm: 0.05,
        },
        hs::SimplifyRequest {
            polygon: ring.clone(),
            tolerance_mm: 0.0,
        },
        hs::SimplifyRequest {
            polygon: ring.clone(),
            tolerance_mm: 0.001,
        },
    ];
    let results = hs::Host::simplify_polygon_batch(&mut ctx, requests)
        .expect("host simplify_polygon_batch must succeed");
    assert_eq!(results.len(), 3, "one result per request, in input order");
    // [4, 5, 5] vertices in request order: 0.05 retires the bump, while 0.0
    // and 0.001 keep all five vertices.
    let counts: Vec<usize> = results.iter().map(|p| p.points.len()).collect();
    assert_eq!(
        counts,
        vec![4, 5, 5],
        "each item must honour its own tolerance, positionally"
    );
    let all_five = vec![
        (0, 0),
        (50_000, 200),
        (100_000, 0),
        (100_000, 100_000),
        (0, 100_000),
    ];
    assert_eq!(
        wit_points(&results[0]),
        vec![(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)],
        "the 0.05 item must retire the bump"
    );
    assert_eq!(
        wit_points(&results[1]),
        all_five,
        "the 0.0 item must keep all five vertices"
    );
    assert_eq!(
        wit_points(&results[2]),
        all_five,
        "the 0.001 item must keep all five vertices"
    );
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

// ── ADR-0075: host-computed tool / extruder topology (AC-8) ─────────────

/// Build a context holding one pushed root config view that carries `topology`.
fn context_with_topology(
    topology: slicer_ir::ConfigTopology,
) -> (
    slicer_wasm_host::host::HostExecutionContext,
    wasmtime::component::Resource<slicer_wasm_host::host::ConfigViewData>,
) {
    use slicer_ir::{ConfigValue, ScopedConfigTiers};
    use slicer_wasm_host::host::{config_view_to_data, HostExecutionContextBuilder};
    use std::collections::HashMap;

    let mut root: HashMap<String, ConfigValue> = HashMap::new();
    root.insert("nozzle_diameter".into(), ConfigValue::Float(0.4));
    let mut tiers = ScopedConfigTiers {
        topology,
        ..Default::default()
    };
    tiers.tools.insert(
        0,
        HashMap::from([("nozzle_diameter".to_string(), ConfigValue::Float(0.4))]),
    );
    tiers.tools.insert(
        1,
        HashMap::from([("nozzle_diameter".to_string(), ConfigValue::Float(0.6))]),
    );
    let view = slicer_ir::ConfigView::from_map(root).with_scoped_tiers(&tiers);
    let mut ctx = HostExecutionContextBuilder::new("topology-witness", 0.0, 0.2).build();
    let handle = ctx
        .push_config_view(config_view_to_data(&view))
        .expect("config resource");
    (ctx, handle)
}

/// The host leg answers the three topology accessors from the host-computed
/// topology, for a module that declares no per-filament key at all.
#[test]
fn host_services_topology_accessors_read_host_computed_topology() {
    use slicer_ir::ConfigTopology;

    let ctx = HostExecutionContextBuilder::new("topology-witness", 0.0, 0.2).build();
    // Default: the single-tool, single-extruder machine, never zero.
    assert_eq!(ctx.topology_tool_count(), 1);
    assert_eq!(ctx.topology_extruder_count(), 1);
    assert_eq!(ctx.topology_extruder_for_tool(0), Some(0));
    // A single-extruder machine degenerates every tool to extruder 0.
    assert_eq!(ctx.topology_extruder_for_tool(7), Some(0));

    let (ctx, _) = context_with_topology(ConfigTopology {
        tool_count: 2,
        extruder_count: 2,
        filament_map: vec![0, 1],
    });
    assert_eq!(ctx.topology_tool_count(), 2);
    assert_eq!(ctx.topology_extruder_count(), 2);
    assert_eq!(ctx.topology_extruder_for_tool(0), Some(0));
    assert_eq!(ctx.topology_extruder_for_tool(1), Some(1));
    // Beyond the modelled tools on a multi-extruder machine there is no answer.
    assert_eq!(ctx.topology_extruder_for_tool(2), None);
}

/// `machine-gcode-emit` reads `extruder_count() > 1`; the count must not depend
/// on the module declaring a per-filament key.
#[test]
fn host_services_extruder_count_ignores_the_module_config_whitelist() {
    use slicer_ir::{ConfigTopology, ConfigValue};
    use slicer_wasm_host::host::config_view_to_data;
    use std::collections::HashMap;

    // A module that declares one unrelated key only.
    let declared: HashMap<String, ConfigValue> = HashMap::from([(
        "printer_structure".to_string(),
        ConfigValue::String("corexy".into()),
    )]);
    let tiers = slicer_ir::ScopedConfigTiers {
        topology: ConfigTopology {
            tool_count: 2,
            extruder_count: 2,
            filament_map: vec![0, 1],
        },
        ..Default::default()
    };
    let view = slicer_ir::ConfigView::from_map(declared).with_scoped_tiers(&tiers);
    assert!(!view.contains_key("filament_density"));

    let mut ctx = HostExecutionContextBuilder::new("gcode-emit-witness", 0.0, 0.2).build();
    let _handle = ctx
        .push_config_view(config_view_to_data(&view))
        .expect("config resource");
    assert_eq!(ctx.topology_extruder_count(), 2);
    assert_eq!(ctx.topology_tool_count(), 2);
}

// ── ADR-0075 (AC-8): native entries read the same host topology ───────────

/// AC-8, native PostPass leg: a natively-linked PostPass module observes the
/// host-computed topology through `slicer_sdk::host::*`, exactly like a WASM
/// guest.
///
/// `machine-gcode-emit` is a PostPass module, so `extruder_count()` has to be
/// truthful on this leg too. The bound view declares no per-filament key at all
/// and carries no `filament_density`, so a count derived from a config key (the
/// retired `derive_tool_count`) would answer `1` and this test would fail.
#[test]
fn native_postpass_entry_reads_the_host_computed_topology() {
    use std::collections::HashMap;
    use std::sync::Arc;

    use slicer_ir::{ConfigTopology, ConfigValue, ConfigView};
    use slicer_sdk::error::ModuleError;
    use slicer_sdk::native::{NativePostpassRequest, NativePostpassResponse, NativeStageEntry};
    use slicer_wasm_host::{
        CompiledModuleLive, PostpassStageInput, PostpassStageRunner, WasmInstancePool,
        WasmRuntimeDispatcher,
    };

    thread_local! {
        static SEEN: std::cell::RefCell<Option<(u32, u32, [Option<u32>; 4])>> =
            const { std::cell::RefCell::new(None) };
    }

    fn record(_request: &NativePostpassRequest) -> Result<NativePostpassResponse, ModuleError> {
        use slicer_sdk::host;
        let seen = (
            host::tool_count(),
            host::extruder_count(),
            [
                host::extruder_for_tool(0),
                host::extruder_for_tool(1),
                host::extruder_for_tool(2),
                host::extruder_for_tool(3),
            ],
        );
        SEEN.with(|slot| *slot.borrow_mut() = Some(seen));
        Ok(NativePostpassResponse::Text("G1 X0 Y0\n".to_string()))
    }

    let bound = ConfigView::from_map(HashMap::from([(
        "printer_structure".to_string(),
        ConfigValue::String("corexy".into()),
    )]))
    .with_topology(ConfigTopology {
        tool_count: 3,
        extruder_count: 2,
        filament_map: vec![1, 1, 0],
    });
    assert!(
        !bound.contains_key("filament_density"),
        "the topology must not need a per-filament key the module declares"
    );

    let module_id = "native-topology-postpass".to_string();
    let claims: &[String] = &[];
    let module = CompiledModuleLive::new(
        &module_id,
        WasmInstancePool::placeholder(),
        None,
        claims,
        Arc::new(bound),
    )
    .with_native_entry(NativeStageEntry::Postpass(record));

    let dispatcher = WasmRuntimeDispatcher::new(crate::common::wasm_cache::shared_engine());
    let stage: slicer_ir::StageId = "PostPass::TextPostProcess".to_string();
    let output = dispatcher
        .run_text_postprocess(
            &stage,
            &module,
            PostpassStageInput {
                mesh: Arc::new(slicer_ir::MeshIR::default()),
                _phantom: std::marker::PhantomData,
            },
            "G1 X0 Y0\n".to_string(),
        )
        .expect("native postpass dispatch must succeed");
    assert!(
        matches!(output, slicer_ir::PostpassOutput::TextSuccess { .. }),
        "the native text leg must commit the module's text"
    );

    let seen = SEEN
        .with(|slot| slot.borrow_mut().take())
        .expect("the native postpass entry must run");
    assert_eq!(seen.0, 3, "host-services tool-count");
    assert_eq!(seen.1, 2, "host-services extruder-count");
    assert_eq!(
        seen.2,
        [Some(1), Some(1), Some(0), None],
        "extruder-for-tool must read the non-identity filament_map, and an \
         unmodelled tool on a multi-extruder machine has no answer"
    );
}

/// AC-8, native Layer leg: the topology a native Layer module sees is the
/// selection's, matching what the WASM Layer leg installs on its
/// `HostExecutionContext`.
///
/// The module's bound view and the selection deliberately disagree — the view is
/// the default (no topology at all), the selection a 3-tool / 2-extruder print —
/// so reading the module view (the pre-fix behaviour) answers `1` and this test
/// fails.
#[test]
fn native_layer_entry_reads_the_selection_topology() {
    use std::collections::HashMap;
    use std::sync::Arc;

    use slicer_ir::{ConfigTopology, ConfigView, GlobalLayer};
    use slicer_sdk::builders::InfillOutputBuilder;
    use slicer_sdk::error::ModuleError;
    use slicer_sdk::native::{NativeLayerRequest, NativeLayerResponse, NativeStageEntry};
    use slicer_wasm_host::binding::LayerStageInput;
    use slicer_wasm_host::selection::{LayerSelection, OptionalProductPresence};
    use slicer_wasm_host::{
        CompiledModuleLive, LayerStageRunner, WasmInstancePool, WasmRuntimeDispatcher,
    };

    thread_local! {
        static SEEN: std::cell::RefCell<Option<(u32, u32, Vec<Option<u32>>)>> =
            const { std::cell::RefCell::new(None) };
    }

    fn record(_request: &NativeLayerRequest) -> Result<NativeLayerResponse, ModuleError> {
        use slicer_sdk::host;
        let tools = host::tool_count();
        SEEN.with(|slot| {
            *slot.borrow_mut() = Some((
                tools,
                host::extruder_count(),
                (0..tools).map(host::extruder_for_tool).collect(),
            ));
        });
        // exhaustive: NativeLayerResponse has no Default; only infill is emitted.
        Ok(NativeLayerResponse {
            infill: Some(InfillOutputBuilder::new()),
            perimeters: None,
            support: None,
            path_optimization: None,
            anchored_events: None,
        })
    }

    let module_id = "native-topology-layer".to_string();
    let claims: &[String] = &[];
    let module = CompiledModuleLive::new(
        &module_id,
        WasmInstancePool::placeholder(),
        None,
        claims,
        Arc::new(ConfigView::from_map(HashMap::new())),
    )
    .with_native_entry(NativeStageEntry::Layer(record));
    assert_eq!(
        module.config_view.topology().tool_count,
        0,
        "control: this module's bound view carries no topology of its own"
    );

    // exhaustive: LayerSelection has no Default; every authority field is pinned.
    let selection = LayerSelection {
        stage_id: "Layer::Infill".to_string(),
        invoke: true,
        invocation_config: Arc::new(ConfigView::from_map(HashMap::new())),
        support_plan_presence: OptionalProductPresence::Absent,
        targets: Vec::new(),
        slice_regions: Vec::new(),
        perimeter_configs: HashMap::new(),
        tool_topology: ConfigTopology {
            tool_count: 3,
            extruder_count: 2,
            filament_map: vec![1, 1, 0],
        },
    };
    let layer = GlobalLayer::default();
    let dispatcher = WasmRuntimeDispatcher::new(crate::common::wasm_cache::shared_engine());
    // exhaustive: LayerStageInput has no Default; all product slots pinned empty.
    let input = LayerStageInput {
        selection: Some(&selection),
        mesh: Arc::new(slicer_ir::MeshIR::default()),
        paint_regions: None,
        seam_plan: None,
        support_plan: None,
        region_map: None,
        slice: None,
        perimeter: None,
        layer_collection: None,
        surface_classification: None,
        prepared_regions: None,
        prepared_perimeter_source_regions: None,
        infill: None,

        support: None,
    };
    let stage: slicer_ir::StageId = "Layer::Infill".to_string();
    let commit = LayerStageRunner::run_stage(&dispatcher, &stage, &layer, &module, input)
        .expect("native layer dispatch must succeed");
    assert!(
        commit.is_none(),
        "an infill builder with no paths commits nothing"
    );

    let seen = SEEN
        .with(|slot| slot.borrow_mut().take())
        .expect("the native layer entry must run");
    assert_eq!(seen.0, 3, "host-services tool-count (the selection's)");
    assert_eq!(seen.1, 2, "host-services extruder-count (the selection's)");
    assert_eq!(
        seen.2,
        vec![Some(1), Some(1), Some(0)],
        "extruder-for-tool must read the selection's non-identity filament_map"
    );
}

/// AC-8, native preparation leg: a native `prepare` entry observes the
/// topology of its invocation config, exactly as the WASM prepare leg does by
/// pushing that same config view onto its host context.
///
/// The invocation config declares no `filament_density` at all, so a count
/// derived from a per-filament key (the retired `derive_tool_count`) answers
/// `1` and this test fails.
#[test]
fn native_prepare_entry_reads_the_invocation_topology() {
    use std::collections::HashMap;
    use std::sync::Arc;

    use slicer_ir::{ConfigTopology, ConfigValue, ConfigView, LayerPlanIR, MeshIR, RegionMapIR};
    use slicer_schema::preparation::PreparationDeclaration;
    use slicer_schema::{PreparationExportSchema, PREPARATION_QUALIFIED_EXPORT};
    use slicer_sdk::error::ModuleError;
    use slicer_sdk::native::{
        NativeLayerRequest, NativeLayerResponse, NativePreparedStageEntry, NativeStageEntry,
    };
    use slicer_sdk::preparation::{PreparedPlanOutput, PrintPreparationInput};
    use slicer_wasm_host::preparation::{
        freeze_native, CommittedPreparationInputs, NativePreparationArtifact, PreparationInputData,
        PreparationSelectionContext, PreparedOwnerStore,
    };

    const MODULE: &str = "native-topology-prepare";
    const VIEW: &str = "probe_xy";

    thread_local! {
        static SEEN: std::cell::RefCell<Option<(u32, u32, [Option<u32>; 4])>> =
            const { std::cell::RefCell::new(None) };
    }

    fn record(
        _input: &PrintPreparationInput,
        output: &mut PreparedPlanOutput,
    ) -> Result<(), ModuleError> {
        use slicer_sdk::host;
        let seen = (
            host::tool_count(),
            host::extruder_count(),
            [
                host::extruder_for_tool(0),
                host::extruder_for_tool(1),
                host::extruder_for_tool(2),
                host::extruder_for_tool(3),
            ],
        );
        SEEN.with(|slot| *slot.borrow_mut() = Some(seen));
        output.put(VIEW, &[0])?;
        Ok(())
    }

    fn ordinary(_: &NativeLayerRequest) -> Result<NativeLayerResponse, ModuleError> {
        Err(ModuleError::fatal(
            57403,
            "the paired ordinary entry must not run",
        ))
    }

    let binding = freeze_native(
        MODULE.into(),
        Some(PreparationDeclaration::new(
            "slicer:layer-preparation/prepare@1.0.0",
            Vec::new(),
            vec![VIEW.into()],
        )),
        NativePreparationArtifact::Prepared {
            entry: NativePreparedStageEntry {
                stage: NativeStageEntry::Layer(ordinary),
                prepare: record,
            },
            schema: PreparationExportSchema {
                wit_package: "slicer:layer-preparation@1.0.0",
                ordinary_world: "perimeters-module",
                wit_world: "prepared-perimeters-module",
                qualified_export: PREPARATION_QUALIFIED_EXPORT,
            },
        },
    )
    .expect("freeze the native preparation pair");

    let config = ConfigView::from_map(HashMap::from([(
        "printer_structure".to_string(),
        ConfigValue::String("corexy".into()),
    )]))
    .with_topology(ConfigTopology {
        tool_count: 3,
        extruder_count: 2,
        filament_map: vec![1, 1, 0],
    });
    assert!(
        !config.contains_key("filament_density"),
        "the topology must not need a per-filament key the invocation declares"
    );

    let store = PreparedOwnerStore::new();
    let owner = store
        .create_owner(&binding)
        .expect("create the prepare owner");
    let stage = binding.stage_id().to_string();
    let committed = CommittedPreparationInputs::new(
        Arc::new(MeshIR::default()),
        Arc::new(LayerPlanIR::default()),
        Arc::new(Vec::new()),
        Arc::new(RegionMapIR::default()),
        None,
        None,
        None,
        None,
        None,
    )
    .expect("commit an empty preparation schedule");
    let input = PreparationInputData::from_committed(
        &owner,
        Arc::new(committed),
        PreparationSelectionContext::new(
            stage,
            MODULE.into(),
            Vec::new(),
            Default::default(),
            Arc::new(config),
        ),
    )
    .expect("bind the invocation config to the frozen owner");
    binding
        .prepare(&owner, input)
        .expect("native prepare dispatch must succeed");

    let seen = SEEN
        .with(|slot| slot.borrow_mut().take())
        .expect("the native prepare entry must run");
    assert_eq!(seen.0, 3, "host-services tool-count (the invocation's)");
    assert_eq!(seen.1, 2, "host-services extruder-count (the invocation's)");
    assert_eq!(
        seen.2,
        [Some(1), Some(1), Some(0), None],
        "extruder-for-tool must read the invocation's non-identity filament_map, \
         and an unmodelled tool on a multi-extruder machine has no answer"
    );
}
