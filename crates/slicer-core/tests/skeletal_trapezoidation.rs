//! Packet 113c tests for the faithful per-cell + interleaved-rib graph
//! construction in [`SkeletalTrapezoidationGraph::from_polygons`].
//!
//! These supersede packet 113b's `quad_rib_topology_square_has_no_ribs` /
//! `quad_rib_topology_is_deterministic`, which encoded the (now-corrected)
//! reflex-corner-only rib assumption. Under the faithful construction a square
//! has *many* ribs, and its outer-wall domain closes into exactly one ring via
//! the `getNextUnconnected` (walk `.next` to a dead end, then take that edge's
//! `.twin`) traversal.
//!
//! Host-only: `skeletal_trapezoidation` is gated behind the `host-algos`
//! feature, so this whole file is a no-op under default features.

#![cfg(feature = "host-algos")]

use std::collections::BTreeSet;

use slicer_core::beading::Beading;
use slicer_core::skeletal_trapezoidation::{
    EdgeType, STHalfEdge, STVertex, SkeletalTrapezoidationGraph,
};
use slicer_core::voronoi::{Vertex, NO_INDEX};
use slicer_ir::{ExPolygon, Point2, Polygon};

fn p(x: i64, y: i64) -> Point2 {
    Point2 { x, y }
}

fn expoly(points: Vec<Point2>) -> ExPolygon {
    ExPolygon {
        contour: Polygon { points },
        holes: Vec::new(),
    }
}

/// A plain 10 mm square (1 unit = 100 nm, so 10 mm = 100_000 units).
fn square_10mm() -> ExPolygon {
    expoly(vec![
        p(0, 0),
        p(100_000, 0),
        p(100_000, 100_000),
        p(0, 100_000),
    ])
}

/// `getNextUnconnected`: walk `.next` until a dead end (an edge with no
/// `.next`), then return that dead-end edge's `.twin` (or `NO_INDEX` if the
/// dead end has no twin — a broken/open domain, exactly the failure the packet
/// fixes).
fn get_next_unconnected(graph: &SkeletalTrapezoidationGraph, start: usize) -> usize {
    let mut cur = start;
    let mut guard = 0usize;
    loop {
        let next = graph.edges[cur].next;
        if next == NO_INDEX {
            return graph.edges[cur].twin;
        }
        cur = next;
        guard += 1;
        if guard > graph.edges.len() + 1 {
            // A `.next` cycle with no dead end — should never happen for a
            // faithfully-built graph; treat as broken.
            return NO_INDEX;
        }
    }
}

/// Decomposes the graph's domain-start seeds (edges with no `.prev`) into
/// closed `getNextUnconnected` rings. Returns the number of rings, or `None`
/// if any walk fails to close (hits a `NO_INDEX` dead end — the pre-fix bug).
fn count_domain_rings(graph: &SkeletalTrapezoidationGraph) -> Option<usize> {
    let seeds: BTreeSet<usize> = (0..graph.edges.len())
        .filter(|&i| graph.edges[i].prev == NO_INDEX)
        .collect();
    if seeds.is_empty() {
        return Some(0);
    }

    let mut unvisited = seeds.clone();
    let mut rings = 0usize;
    let step_budget = graph.edges.len() * 4 + 8;

    while let Some(&start) = unvisited.iter().next() {
        let mut cur = start;
        let mut closed = false;
        for _ in 0..step_budget {
            unvisited.remove(&cur);
            let next = get_next_unconnected(graph, cur);
            if next == NO_INDEX {
                // Open/broken walk: the domain did not close.
                return None;
            }
            if next == start {
                closed = true;
                break;
            }
            cur = next;
        }
        if !closed {
            return None;
        }
        rings += 1;
    }
    Some(rings)
}

/// AC-3: a plain 10 mm square's central-edge domain closes into exactly one
/// ring (every `getNextUnconnected` walk closes, and one walk covers every
/// domain-start seed).
#[test]
fn square_domain_closes_into_one_ring() {
    let graph = SkeletalTrapezoidationGraph::from_polygons(std::slice::from_ref(&square_10mm()))
        .expect("square should build a skeletal graph");

    assert!(
        !graph.edges.is_empty(),
        "square graph must have edges to walk"
    );

    let seeds: Vec<usize> = (0..graph.edges.len())
        .filter(|&i| graph.edges[i].prev == NO_INDEX)
        .collect();
    assert!(
        !seeds.is_empty(),
        "square graph must have at least one domain-start seed (edge with no .prev)"
    );

    let rings = count_domain_rings(&graph)
        .expect("every getNextUnconnected walk must close (no NO_INDEX dead ends)");

    assert_eq!(
        rings, 1,
        "the square's outer-wall domain must close into exactly one ring, got {rings}"
    );
}

/// AC-N1 (corrects packet 113b's `quad_rib_topology_square_has_no_ribs`): the
/// faithful construction inserts a rib after every transferred edge except each
/// cell's closing edge, so a plain square produces *multiple* rib
/// (`EXTRA_VD`) edges — never zero.
#[test]
fn square_produces_multiple_ribs() {
    let graph = SkeletalTrapezoidationGraph::from_polygons(std::slice::from_ref(&square_10mm()))
        .expect("square should build a skeletal graph");

    let rib_count = graph
        .edges
        .iter()
        .filter(|e| e.edge_type == EdgeType::EXTRA_VD)
        .count();

    assert!(
        rib_count >= 2,
        "a square must produce multiple rib (EXTRA_VD) edges under the faithful \
         makeRib-after-every-edge construction, got {rib_count}"
    );

    // Ribs come in twinned forth/back pairs, so the count must be even and
    // every rib must have a twin.
    assert_eq!(rib_count % 2, 0, "rib edges must come in twinned pairs");
    for (i, e) in graph.edges.iter().enumerate() {
        if e.edge_type == EdgeType::EXTRA_VD {
            assert_ne!(e.twin, NO_INDEX, "rib edge {i} must have a twin");
            assert_eq!(
                graph.edges[e.twin].edge_type,
                EdgeType::EXTRA_VD,
                "rib edge {i}'s twin must also be a rib"
            );
        }
    }
}

/// AC-N3: two runs on the same input produce identical graphs — same rib edges,
/// chain structure (`next`/`prev`/`twin`/`start_vertex`), and per-edge
/// classification. Construction iterates cells/edges in stable index order with
/// no `HashMap` dependence.
#[test]
fn graph_construction_is_deterministic() {
    let square = square_10mm();

    let g1 = SkeletalTrapezoidationGraph::from_polygons(std::slice::from_ref(&square))
        .expect("square should build a skeletal graph (run 1)");
    let g2 = SkeletalTrapezoidationGraph::from_polygons(std::slice::from_ref(&square))
        .expect("square should build a skeletal graph (run 2)");

    assert_eq!(
        g1.vertices.len(),
        g2.vertices.len(),
        "vertex counts must match across runs"
    );
    assert_eq!(
        g1.edges.len(),
        g2.edges.len(),
        "edge counts must match across runs"
    );

    for (i, (e1, e2)) in g1.edges.iter().zip(g2.edges.iter()).enumerate() {
        assert_eq!(
            e1.start_vertex, e2.start_vertex,
            "start_vertex diverged at edge {i}"
        );
        assert_eq!(e1.twin, e2.twin, "twin diverged at edge {i}");
        assert_eq!(e1.next, e2.next, "next diverged at edge {i}");
        assert_eq!(e1.prev, e2.prev, "prev diverged at edge {i}");
        assert_eq!(e1.edge_type, e2.edge_type, "edge_type diverged at edge {i}");
        assert_eq!(e1.is_curved, e2.is_curved, "is_curved diverged at edge {i}");
    }

    // Whole-graph structural equality (positions, distances, cell assignments).
    assert!(
        g1 == g2,
        "two runs on the same input must produce structurally identical graphs"
    );
}

/// AC-4 (packet 06): `get_nearest_beding` must relax *through* a twin-less
/// edge at zero travelled cost. The populated beading sits one resolvable
/// edge (E_res, the v2<->v3 pair) beyond the twin-less edge E_tl (start_vertex
/// v1 valid, `twin == NO_INDEX`), which the breadth-first walk crosses via
/// `E_tl.next == E_res`. With `radius_units = 250` the budget is not consumed
/// by the unresolvable edge — it contributes 0.0 travelled distance, so the
/// cumulative distance stays within budget and the lookup must return v3's
/// beading.
///
/// Red against the named mutation: `unwrap_or(f64::INFINITY)` at the three
/// `edge_length` call sites in `get_nearest_beding` makes the expansion at v1
/// compute `new_dist = 100 + INFINITY > 250`, pruning E_tl's next-chain
/// neighbour — the walk never reaches v2/v3 and the lookup returns `None`.
#[test]
fn nearest_beding_skips_unresolvable_length() {
    fn vertex(x: f64, y: f64) -> STVertex {
        STVertex {
            position: Vertex { x, y },
            distance_to_boundary: 0.0,
            bead_count: None,
            transition_ratio: 0.0,
        }
    }

    fn edge(start_vertex: usize, twin: usize, next: usize) -> STHalfEdge {
        STHalfEdge {
            start_vertex,
            twin,
            next,
            ..STHalfEdge::default()
        }
    }

    // Invariant required by `get_beding`'s debug_assert: equal-length vecs.
    let expected = Beading {
        total_thickness: 40.0,
        bead_widths: vec![20.0, 20.0],
        toolpath_locations: vec![10.0, 30.0],
        left_over: 0.0,
    };

    let vertices = vec![
        vertex(0.0, 0.0),   // v0: lookup origin (unpopulated)
        vertex(100.0, 0.0), // v1: E_a's far end and E_tl's start
        vertex(200.0, 0.0), // v2: E_res's start (reached via E_tl.next)
        vertex(300.0, 0.0), // v3: E_res's far end, carries the beading
    ];
    let edges = vec![
        edge(0, 1, NO_INDEX), // 0: E_a v0->v1 (resolvable pair with edge 1, length 100)
        edge(1, 0, NO_INDEX), // 1: E_a twin v1->v0
        edge(1, NO_INDEX, 3), // 2: E_tl v1->? TWIN-LESS, next = E_res (edge 3)
        edge(2, 4, NO_INDEX), // 3: E_res v2->v3 (resolvable pair with edge 4, length 100)
        edge(3, 3, NO_INDEX), // 4: E_res twin v3->v2 (twin field = edge 3's index)
    ];

    let graph = SkeletalTrapezoidationGraph {
        vertices,
        edges,
        beading_propagation: vec![None, None, None, Some(expected.clone())],
        ..Default::default()
    };

    assert_eq!(
        graph.edges[2].twin, NO_INDEX,
        "fixture precondition: edge 2 must be the twin-less edge"
    );

    // Negative control: a radius smaller than the first hop's length must find
    // nothing, proving the budget is real and the main assertion is not vacuous.
    assert!(
        graph.get_nearest_beding(0, 50.0).is_none(),
        "with radius_units (50) below the first hop's length (100) the lookup must \
         return None, or the radius budget is not being respected"
    );

    let result = graph.get_nearest_beding(0, 250.0);
    assert_eq!(
        result,
        Some(&expected),
        "the populated beading one resolvable edge beyond the twin-less edge must be \
         found: the unresolvable edge contributes 0.0 travelled distance (100 + 0 + 100 \
         <= 250), not INFINITY"
    );
}
