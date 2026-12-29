//! TDD coverage for Lightning data structures.

use std::{collections::BTreeSet, rc::Rc};

use super::distance_field::DistanceField;
use super::generator::generate_initial_internal_overhangs;
use super::generator::Generator;
use super::layer::Layer;
use super::tree_node::Node;
use slicer_ir::{
    mm_to_units, slice_ir::BoundingBox2, ConfigValue, ExPolygon, PaintValue, Point2, Polygon,
    ResolvedConfig, SliceIR, SlicedRegion,
};

use super::Polygons;

fn ring_set(ring: Vec<Point2>) -> Polygons {
    vec![ring]
}

#[test]
fn adapter_constants_match_orca_lightning_scalars() {
    let generator = Generator::new(
        Vec::new(),
        0.15,
        mm_to_units(0.45),
        1,
        mm_to_units(0.2),
        super::ORCA_LIGHTNING_OVERHANG_ANGLE_DEG,
        super::ORCA_LIGHTNING_PRUNE_ANGLE_DEG,
        super::ORCA_LIGHTNING_STRAIGHTENING_ANGLE_DEG,
        2_250,
    );

    assert_eq!(generator.supporting_radius, 30_000);
    assert_eq!(generator.wall_supporting_radius, 2_000);
    assert_eq!(generator.prune_length, 175);
    assert_eq!(generator.straightening_max_distance, 175);
}

fn square(size_mm: f32) -> Vec<Point2> {
    vec![
        Point2::from_mm(0.0, 0.0),
        Point2::from_mm(size_mm, 0.0),
        Point2::from_mm(size_mm, size_mm),
        Point2::from_mm(0.0, size_mm),
        Point2::from_mm(0.0, 0.0),
    ]
}

fn translated_square(size_mm: f32, x_offset_mm: f32) -> Vec<Point2> {
    square(size_mm)
        .into_iter()
        .map(|point| Point2 {
            x: point.x + mm_to_units(x_offset_mm),
            y: point.y,
        })
        .collect()
}

fn expolygon(points: Vec<Point2>) -> ExPolygon {
    ExPolygon {
        contour: Polygon { points },
        holes: Vec::new(),
    }
}

fn square_bbox(size_mm: f32) -> BoundingBox2 {
    BoundingBox2 {
        min: Point2::from_mm(0.0, 0.0),
        max: Point2::from_mm(size_mm, size_mm),
    }
}

// Orca ref: DistanceField::update (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/DistanceField.cpp)
#[test]
fn lightning_distance_field() {
    let outline = ring_set(square(4.0));
    let overhang = outline.clone();
    let mut field = DistanceField::new(mm_to_units(6.0), &outline, square_bbox(4.0), &overhang);

    assert_eq!(field.unsupported_count(), 16);
    let next = field.try_get_next_point().expect("the overhang has cells");
    assert!(square_bbox(4.0).contains_point(next));

    field.update(outline[0][0], Point2::from_mm(2.0, 2.0));
    assert_eq!(field.unsupported_count(), 0);
    assert_eq!(field.try_get_next_point(), None);
}

// Orca ref: DistanceField::update (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/DistanceField.cpp)
#[test]
fn lightning_distance_field_branch_does_not_consume_past_leaf_circle() {
    let outline = ring_set(square(1.0));
    let supporting_radius = mm_to_units(1.0);
    let overhang = outline.clone();
    let to_node = Point2::from_mm(0.0, 0.0);
    let added_leaf = Point2::from_mm(0.0, 1.0);

    let mut circle_only =
        DistanceField::new(supporting_radius, &outline, square_bbox(1.0), &overhang);
    let mut segment_support =
        DistanceField::new(supporting_radius, &outline, square_bbox(1.0), &overhang);
    let cell_size = supporting_radius / 6;
    let rectangle_only_cell = Point2 {
        x: cell_size / 2 + cell_size * 4,
        y: cell_size / 2,
    };
    let dx = rectangle_only_cell.x - added_leaf.x;
    let dy = rectangle_only_cell.y - added_leaf.y;
    assert!(dx * dx + dy * dy > supporting_radius * supporting_radius);

    circle_only.update(added_leaf, added_leaf);
    segment_support.update(to_node, added_leaf);

    assert_eq!(
        circle_only.unsupported_count(),
        segment_support.unsupported_count()
    );
}

#[test]
fn lightning_distance_field_keeps_branch_midpoint_outside_leaf_circle() {
    // Cell size is one: this one-cell overhang samples exactly (10, 0).
    let outline = ring_set(vec![
        Point2 { x: 0, y: -10 },
        Point2 { x: 30, y: -10 },
        Point2 { x: 30, y: 10 },
        Point2 { x: 0, y: 10 },
    ]);
    let overhang = ring_set(vec![
        Point2 { x: 10, y: 0 },
        Point2 { x: 11, y: 0 },
        Point2 { x: 11, y: 1 },
        Point2 { x: 10, y: 1 },
    ]);
    let bbox = BoundingBox2 {
        min: outline[0][0],
        max: outline[0][2],
    };
    let mut field = DistanceField::new(6, &outline, bbox, &overhang);
    assert_eq!(field.try_get_next_point(), Some(Point2 { x: 10, y: 0 }));
    field.update(Point2 { x: 0, y: 0 }, Point2 { x: 20, y: 0 });
    // (10 - 20)^2 = 100 > 6^2 = 36, even though the cell is on the branch.
    assert_eq!(field.unsupported_count(), 1);
    assert_eq!(field.try_get_next_point(), Some(Point2 { x: 10, y: 0 }));
    field.update(Point2 { x: 0, y: 0 }, Point2 { x: 16, y: 0 });
    assert_eq!(
        field.unsupported_count(),
        0,
        "the leaf circle includes its boundary"
    );
}

// Orca ref: DistanceField::update and Node::propagateToNextLayer (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/DistanceField.cpp; TreeNode.cpp)
#[test]
fn lightning_empty_inputs_no_panic() {
    let mut field =
        DistanceField::new(mm_to_units(6.0), &Vec::new(), square_bbox(4.0), &Vec::new());

    assert_eq!(field.unsupported_count(), 0);
    assert_eq!(field.try_get_next_point(), None);
    field.update(Point2::default(), Point2::default());
    assert_eq!(field.try_get_next_point(), None);

    let tree = Node::new(Point2::default());
    assert!(tree.borrow().is_root());
    assert!(tree.borrow().children().is_empty());
    assert_eq!(tree.borrow().prune(5), 0);
    tree.borrow().straighten(3, 0);
    // Canonical `Node::realign` returns false immediately when the next layer's
    // outlines are empty, and `propagateToNextLayer` only emits the copy when
    // realign accepted it. So an empty outline set propagates nothing; the
    // intent under test is that this is a clean no-op rather than a panic.
    let propagated = tree
        .borrow()
        .propagate_to_next_layer(&Vec::new(), 4, 0, 3, 0);
    assert!(propagated.is_empty());
}

/// Canonical seeds the eroded top layer and subtracts the un-eroded layer above below it.
#[test]
fn lightning_generator_overhangs() {
    let layer_zero = ring_set(square(10.0));
    let layer_one = ring_set(square(20.0));
    let wall_supporting_radius = mm_to_units(0.5);

    let overhangs = generate_initial_internal_overhangs(
        &[layer_zero.clone(), layer_one.clone()],
        wall_supporting_radius,
    );

    assert_eq!(overhangs.len(), 2);
    assert!(overhangs[0].is_empty());
    assert_eq!(
        overhangs[1][0],
        vec![
            Point2 {
                x: 195_000,
                y: 195_000
            },
            Point2 {
                x: 5_000,
                y: 195_000
            },
            Point2 { x: 5_000, y: 5_000 },
            Point2 {
                x: 195_000,
                y: 5_000
            },
            Point2 {
                x: 195_000,
                y: 195_000
            },
        ]
    );
    let bounds = overhangs[1][0]
        .iter()
        .fold((i64::MAX, i64::MIN), |(min, max), p| {
            (min.min(p.x), max.max(p.x))
        });
    assert_eq!(bounds, (5_000, 195_000));
}

#[test]
fn lightning_overhangs_preserve_hole_rings() {
    let outer = square(20.0);
    let mut hole: Vec<Point2> = square(6.0)
        .into_iter()
        .map(|point| Point2 {
            x: point.x + mm_to_units(7.0),
            y: point.y + mm_to_units(7.0),
        })
        .collect();
    hole.reverse();
    let layer = vec![outer, hole];
    let overhangs = generate_initial_internal_overhangs(&[layer], mm_to_units(0.5));

    assert_eq!(
        overhangs[0].len(),
        2,
        "the eroded expolygon keeps its contour and hole as sibling rings"
    );
    let areas: Vec<i128> = overhangs[0]
        .iter()
        .map(|ring| {
            ring.windows(2)
                .map(|pair| {
                    i128::from(pair[0].x) * i128::from(pair[1].y)
                        - i128::from(pair[1].x) * i128::from(pair[0].y)
                })
                .sum()
        })
        .collect();
    assert!(areas.iter().any(|area| *area > 0));
    assert!(areas.iter().any(|area| *area < 0));
    assert!(
        !super::distance_field::point_in_polygons(Point2::from_mm(10.0, 10.0), &overhangs[0]),
        "the hole interior is outside the even-odd ring set"
    );
    assert!(super::distance_field::point_in_polygons(
        Point2::from_mm(2.0, 2.0),
        &overhangs[0]
    ));
}

#[test]
fn lightning_overhangs_include_bottom_and_reset_above_after_empty_layer() {
    let overhangs = generate_initial_internal_overhangs(
        &[ring_set(square(20.0)), ring_set(square(10.0))],
        5_000,
    );
    // Bottom's 19x19 eroded square minus the 10x10 square above has area
    // 19^2 - 9.5^2 = 270.75 mm² (their intersection is 9.5x9.5).
    let twice_area = |ring: &[Point2]| -> i128 {
        ring.windows(2)
            .map(|p| {
                i128::from(p[0].x) * i128::from(p[1].y) - i128::from(p[1].x) * i128::from(p[0].y)
            })
            .sum::<i128>()
            .abs()
    };
    assert_eq!(twice_area(&overhangs[0][0]), 54_150_000_000);
    let separated = generate_initial_internal_overhangs(
        &[ring_set(square(10.0)), Vec::new(), ring_set(square(10.0))],
        5_000,
    );
    assert_eq!(separated[0], separated[2]);
    assert!(!separated[0].is_empty());
    assert!(separated[1].is_empty());
}

// Orca ref: DistanceField::update and Node::straighten (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/DistanceField.cpp; TreeNode.cpp)
#[test]
fn lightning_primitives_are_deterministic() {
    let outline = ring_set(square(2.0));
    let overhang = outline.clone();
    let mut field_one = DistanceField::new(mm_to_units(6.0), &outline, square_bbox(2.0), &overhang);
    let mut field_two = DistanceField::new(mm_to_units(6.0), &outline, square_bbox(2.0), &overhang);

    assert_eq!(field_one.unsupported_count(), 4);
    assert_eq!(field_one.unsupported_count(), field_two.unsupported_count());
    assert_eq!(
        field_one.try_get_next_point(),
        field_two.try_get_next_point()
    );

    let tree_one = Node::new(Point2 { x: 0, y: 0 });
    let middle_one = tree_one.borrow().add_child(Point2 { x: 5, y: 5 });
    middle_one.borrow().add_child(Point2 { x: 10, y: 0 });
    let tree_two = Node::new(Point2 { x: 0, y: 0 });
    let middle_two = tree_two.borrow().add_child(Point2 { x: 5, y: 5 });
    middle_two.borrow().add_child(Point2 { x: 10, y: 0 });

    let max_pruned_one = tree_one.borrow().prune(5);
    let max_pruned_two = tree_two.borrow().prune(5);
    assert_eq!(max_pruned_one, 5);
    assert_eq!(max_pruned_one, max_pruned_two);

    tree_one.borrow().straighten(3, 0);
    tree_two.borrow().straighten(3, 0);
    assert_eq!(
        middle_one.borrow().location(),
        middle_two.borrow().location()
    );

    field_one.update(Point2::default(), Point2::default());
    field_two.update(Point2::default(), Point2::default());
    assert_eq!(field_one.unsupported_count(), field_two.unsupported_count());
}

// Orca ref: Node::prune (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/TreeNode.cpp)
#[test]
fn lightning_tree_node_prune() {
    let root = Node::new(Point2 { x: 0, y: 0 });
    root.borrow().add_child(Point2 { x: 3, y: 0 });
    root.borrow().add_child(Point2 { x: 10, y: 0 });

    assert_eq!(root.borrow().prune(5), 5);
    let children = root.borrow().children();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].borrow().location(), Point2 { x: 5, y: 0 });
}

// Orca ref: Node::straighten (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/TreeNode.cpp)
#[test]
fn lightning_tree_node_straighten() {
    let root = Node::new(Point2 { x: 0, y: 0 });
    let middle = root.borrow().add_child(Point2 { x: 5, y: 5 });
    let leaf = middle.borrow().add_child(Point2 { x: 10, y: 0 });
    let original_middle = middle.borrow().location();

    root.borrow().straighten(3, 0);

    let new_middle = middle.borrow().location();
    let moved_x = i128::from(new_middle.x - original_middle.x);
    let moved_y = i128::from(new_middle.y - original_middle.y);
    assert!(moved_x * moved_x + moved_y * moved_y <= 9);
    assert_eq!(root.borrow().location(), Point2 { x: 0, y: 0 });
    assert_eq!(leaf.borrow().location(), Point2 { x: 10, y: 0 });

    let old_path = (50.0_f64).sqrt() * 2.0;
    let new_path = {
        let root_location = root.borrow().location();
        let leaf_location = leaf.borrow().location();
        let middle_location = middle.borrow().location();
        distance(root_location, middle_location) + distance(middle_location, leaf_location)
    };
    assert!(new_path < old_path);
}

// Orca ref: Node::straightenRecursive (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/TreeNode.cpp)
#[test]
fn lightning_tree_node_straighten_does_not_remove_off_axis_node() {
    let root = Node::new(Point2 { x: 0, y: 0 });
    let middle = root.borrow().add_child(Point2 { x: 5, y: 5 });
    let leaf = middle.borrow().add_child(Point2 { x: 10, y: 0 });
    let original_middle = middle.borrow().location();

    root.borrow().straighten(3, 100);

    let root_children = root.borrow().children();
    assert_eq!(root_children.len(), 1);
    assert_eq!(
        root_children[0].borrow().location(),
        middle.borrow().location()
    );
    assert_eq!(middle.borrow().children().len(), 1);
    assert_eq!(
        middle.borrow().children()[0].borrow().location(),
        leaf.borrow().location()
    );

    let new_middle = middle.borrow().location();
    let moved_x = i128::from(new_middle.x - original_middle.x);
    let moved_y = i128::from(new_middle.y - original_middle.y);
    assert!(moved_x * moved_x + moved_y * moved_y <= 9);
}

// Orca ref: Node::propagateToNextLayer (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/TreeNode.cpp)
#[test]
fn lightning_tree_node_propagate() {
    let root = Node::new(Point2 { x: 0, y: 0 });
    let middle = root.borrow().add_child(Point2 { x: 5, y: 5 });
    middle.borrow().add_child(Point2 { x: 10, y: 0 });
    let original_middle = middle.borrow().location();

    // The next layer's outline must actually contain the tree: canonical
    // `Node::realign` drops any node that falls outside it. This box clears
    // every node by a wide margin, so realign keeps the tree intact and the
    // prune/straighten/structure behaviour is what the assertions below see.
    let next_outline = ring_set(vec![
        Point2 { x: -1000, y: -1000 },
        Point2 { x: 1000, y: -1000 },
        Point2 { x: 1000, y: 1000 },
        Point2 { x: -1000, y: 1000 },
        Point2 { x: -1000, y: -1000 },
    ]);
    let mut propagated_roots = root
        .borrow()
        .propagate_to_next_layer(&next_outline, 4, 0, 4, 0);
    assert_eq!(propagated_roots.len(), 1);
    let propagated = propagated_roots
        .pop()
        .expect("the unpruned tree propagates");
    let propagated_children = propagated.borrow().children();
    let propagated_middle = propagated_children[0].clone();
    let propagated_leaf = propagated_middle.borrow().children()[0].clone();
    let new_middle = propagated_middle.borrow().location();
    let moved_x = i128::from(new_middle.x - original_middle.x);
    let moved_y = i128::from(new_middle.y - original_middle.y);

    assert!(propagated.borrow().is_root());
    assert_eq!(propagated_children.len(), 1);
    assert_eq!(propagated_middle.borrow().children().len(), 1);
    assert!(moved_x * moved_x + moved_y * moved_y <= 16);
    assert_eq!(propagated.borrow().location(), Point2 { x: 0, y: 0 });
    assert_eq!(propagated_leaf.borrow().location(), Point2 { x: 10, y: 0 });
}

// Orca ref: Node::realign (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/TreeNode.cpp)
//
// The "outside" branch: a node that falls outside the next layer's outline dies,
// but each surviving descendant is lifted out as an independent root and takes
// the *dead parent's* position as its grounding location.
#[test]
fn lightning_tree_node_propagate_reroots_descendants_of_an_outside_node() {
    let outline = ring_set(vec![
        Point2 { x: 0, y: 0 },
        Point2 { x: 1000, y: 0 },
        Point2 { x: 1000, y: 1000 },
        Point2 { x: 0, y: 1000 },
        Point2 { x: 0, y: 0 },
    ]);
    let dead_root_location = Point2 { x: 2000, y: 2000 };
    let root = Node::new(dead_root_location);
    root.borrow().add_child(Point2 { x: 500, y: 500 });

    // Locator resolution 0 disables the boundary-crossing test, isolating the
    // inside/outside decision.
    let propagated = root.borrow().propagate_to_next_layer(&outline, 0, 0, 0, 0);

    assert_eq!(
        propagated.len(),
        1,
        "the outside root itself must not survive"
    );
    let rerooted = &propagated[0];
    assert_eq!(rerooted.borrow().location(), Point2 { x: 500, y: 500 });
    assert!(rerooted.borrow().is_root());
    assert_eq!(
        rerooted.borrow().get_last_grounding_location(),
        Some(dead_root_location)
    );
}

// Orca ref: Node::realign and lineSegmentPolygonsIntersection
// (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/TreeNode.cpp)
//
// The "inside" branch: both nodes survive, but the edge between them leaves the
// outline, so the child is detached into its own root and both ends have their
// grounding location cleared.
#[test]
fn lightning_tree_node_propagate_detaches_a_child_across_a_notch() {
    // A "U": the notch spans x in [400, 600] above y = 200.
    let outline = ring_set(vec![
        Point2 { x: 0, y: 0 },
        Point2 { x: 1000, y: 0 },
        Point2 { x: 1000, y: 1000 },
        Point2 { x: 600, y: 1000 },
        Point2 { x: 600, y: 200 },
        Point2 { x: 400, y: 200 },
        Point2 { x: 400, y: 1000 },
        Point2 { x: 0, y: 1000 },
        Point2 { x: 0, y: 0 },
    ]);
    let root_location = Point2 { x: 200, y: 600 };
    let child_location = Point2 { x: 800, y: 600 };
    let root = Node::new_with_grounding_location(root_location, Some(Point2 { x: 0, y: 600 }));
    root.borrow().add_child(child_location);

    // Resolution 250 => crossing tolerance 500, which covers the nearest
    // notch wall at x = 400 (200 units from the parent).
    let propagated = root
        .borrow()
        .propagate_to_next_layer(&outline, 250, 0, 0, 0);

    assert_eq!(propagated.len(), 2);
    // Canonical appends rerooted parts before the main copy.
    let detached = &propagated[0];
    let kept = &propagated[1];
    assert_eq!(detached.borrow().location(), child_location);
    assert!(detached.borrow().is_root());
    assert_eq!(detached.borrow().get_last_grounding_location(), None);
    assert_eq!(kept.borrow().location(), root_location);
    assert!(kept.borrow().children().is_empty());
    assert_eq!(
        kept.borrow().get_last_grounding_location(),
        None,
        "canonical clears the grounding location of a node that had to reground"
    );
}

// Orca ref: Node::reroot (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/TreeNode.cpp)
#[test]
fn lightning_tree_node_reroot_with_new_parent() {
    let root_a = Node::new(Point2 { x: 0, y: 0 });
    let node_b = root_a.borrow().add_child(Point2 { x: 5, y: 0 });
    let root_x = Node::new(Point2 { x: 10, y: 0 });

    node_b.borrow().reroot(Some(Rc::clone(&root_x)));
    // Canonical reroot sets the parent link; its caller appends the child once.
    root_x.borrow().add_child_node(Rc::clone(&node_b));

    let a_children = root_a.borrow().children();
    assert!(a_children.iter().all(|child| !Rc::ptr_eq(child, &node_b)));
    let x_children = root_x.borrow().children();
    assert_eq!(x_children.len(), 1);
    assert!(Rc::ptr_eq(&x_children[0], &node_b));
    let b_children = node_b.borrow().children();
    assert_eq!(b_children.len(), 1);
    assert!(Rc::ptr_eq(&b_children[0], &root_a));
    assert!(!node_b.borrow().is_root());
}

#[test]
fn lightning_reroot_reverses_each_edge_once() {
    let root = Node::new(Point2::default());
    let middle = root.borrow().add_child(Point2 { x: 5, y: 0 });
    let leaf = middle.borrow().add_child(Point2 { x: 10, y: 0 });
    leaf.borrow().reroot(None);
    assert!(leaf.borrow().is_root());
    assert!(!middle.borrow().is_root());
    assert!(!root.borrow().is_root());
    assert_eq!(leaf.borrow().children().len(), 1);
    assert!(Rc::ptr_eq(&leaf.borrow().children()[0], &middle));
    assert_eq!(middle.borrow().children().len(), 1);
    assert!(Rc::ptr_eq(&middle.borrow().children()[0], &root));
    assert!(root.borrow().children().is_empty());
}

#[test]
fn lightning_deep_copy_normalizes_grounding_by_root_status() {
    let root = Node::new(Point2 { x: 10, y: 20 });
    let child = root.borrow().add_child(Point2 { x: 30, y: 40 });
    child
        .borrow()
        .set_last_grounding_location(Some(Point2 { x: 99, y: 99 }));
    let copy = root.borrow().deep_copy();
    assert_eq!(
        copy.borrow().get_last_grounding_location(),
        Some(Point2 { x: 10, y: 20 })
    );
    assert_eq!(
        copy.borrow().children()[0]
            .borrow()
            .get_last_grounding_location(),
        None
    );
    assert_eq!(root.borrow().get_last_grounding_location(), None);
    root.borrow()
        .set_last_grounding_location(Some(Point2 { x: 1, y: 2 }));
    assert_eq!(
        root.borrow()
            .deep_copy()
            .borrow()
            .get_last_grounding_location(),
        Some(Point2 { x: 1, y: 2 })
    );
}

#[test]
fn lightning_grid_point_truncates_negative_relative_coordinates() {
    let bbox = BoundingBox2 {
        min: Point2 { x: 10, y: 10 },
        max: Point2 { x: 100, y: 100 },
    };
    assert_eq!(
        super::tree_node::to_grid_point(Point2 { x: 9, y: 5 }, bbox, 4),
        (0, -1)
    );
}

#[test]
fn lightning_straighten_keeps_collinear_backtracking_node() {
    let root = Node::new(Point2 { x: 0, y: 0 });
    let middle = root.borrow().add_child(Point2 { x: 20, y: 0 });
    middle.borrow().add_child(Point2 { x: 10, y: 0 });
    root.borrow().straighten(0, 100);
    assert_eq!(root.borrow().children().len(), 1);
    assert!(Rc::ptr_eq(&root.borrow().children()[0], &middle));
    assert_eq!(middle.borrow().children().len(), 1);
}

// Orca ref: Node constructor and getLastGroundingLocation (TreeNode.cpp)
#[test]
fn lightning_tree_node_grounding_location() {
    let grounding = Point2 { x: 10, y: 20 };
    let node = Node::new_with_grounding_location(Point2 { x: 30, y: 40 }, Some(grounding));

    assert_eq!(node.borrow().get_last_grounding_location(), Some(grounding));
    node.borrow_mut().set_last_grounding_location(None);
    assert_eq!(node.borrow().get_last_grounding_location(), None);
}

// Orca ref: Node::hasOffspring (TreeNode.cpp)
#[test]
fn lightning_tree_node_has_offspring() {
    let root = Node::new(Point2 { x: 0, y: 0 });
    let child = root.borrow().add_child(Point2 { x: 10, y: 0 });
    let grandchild = child.borrow().add_child(Point2 { x: 20, y: 0 });
    let unrelated = Node::new(Point2 { x: 30, y: 0 });

    assert!(root.borrow().has_offspring(Rc::clone(&root)));
    assert!(root.borrow().has_offspring(Rc::clone(&grandchild)));
    assert!(child.borrow().has_offspring(Rc::clone(&grandchild)));
    assert!(!child.borrow().has_offspring(unrelated));
}

// Orca ref: Node::closestNode (TreeNode.cpp)
#[test]
fn lightning_tree_node_closest_node() {
    let root = Node::new(Point2 { x: 0, y: 0 });
    let child = root.borrow().add_child(Point2 { x: 100, y: 0 });
    let grandchild = child.borrow().add_child(Point2 { x: 200, y: 0 });
    root.borrow().add_child(Point2 { x: 500, y: 0 });

    let closest = root.borrow().closest_node(Point2 { x: 190, y: 0 });
    assert!(Rc::ptr_eq(&closest, &grandchild));
}

// Orca ref: Node::getWeightedDistance (TreeNode.cpp)
#[test]
fn lightning_tree_node_weighted_distance() {
    let root = Node::new(Point2 { x: 0, y: 0 });
    let branch = root.borrow().add_child(Point2 { x: 0, y: 10 });
    for x in [1, 2, 3, 4] {
        branch.borrow().add_child(Point2 { x, y: 10 });
    }
    let supporting_radius = 10;

    assert_eq!(
        root.borrow()
            .get_weighted_distance(Point2 { x: 100, y: 0 }, supporting_radius),
        60
    );
    assert_eq!(
        branch
            .borrow()
            .get_weighted_distance(Point2 { x: 100, y: 10 }, supporting_radius),
        100
    );
}

// Orca ref: Node::convertToPolylines and removeJunctionOverlap (TreeNode.cpp)
#[test]
fn lightning_tree_node_convert_to_polylines() {
    let root = Node::new(Point2 { x: 0, y: 0 });
    root.borrow().add_child(Point2 { x: 100, y: 0 });
    let mut lines = Vec::new();

    root.borrow().convert_to_polylines(&mut lines, 10);

    assert_eq!(
        lines,
        vec![vec![Point2 { x: 100, y: 0 }, Point2 { x: 10, y: 0 }]]
    );
}

// Orca ref: Node::visitNodes (TreeNode.cpp)
#[test]
fn lightning_tree_node_visit_nodes() {
    let root = Node::new(Point2 { x: 0, y: 0 });
    let child = root.borrow().add_child(Point2 { x: 10, y: 0 });
    child.borrow().add_child(Point2 { x: 20, y: 0 });
    root.borrow().add_child(Point2 { x: 30, y: 0 });
    let mut visited = Vec::new();

    root.borrow()
        .visit_nodes(|node| visited.push(node.borrow().location()));

    assert_eq!(
        visited,
        vec![
            Point2 { x: 0, y: 0 },
            Point2 { x: 10, y: 0 },
            Point2 { x: 20, y: 0 },
            Point2 { x: 30, y: 0 },
        ]
    );
}

#[test]
fn lightning_layer_seed_inside_overhang() {
    let outline = ring_set(square(20.0));
    let overhang = ring_set(square(10.0));
    let mut layer = Layer::new(Vec::new());

    layer.generate_new_trees(
        &overhang,
        &outline,
        mm_to_units(6.0),
        mm_to_units(0.2),
        &|| {},
    );

    assert!(!layer.tree_roots.is_empty());
    assert!(layer.tree_roots[0]
        .borrow()
        .get_last_grounding_location()
        .is_some());
    let mut node_count = 0;
    for root in &layer.tree_roots {
        root.borrow().visit_nodes(|_| node_count += 1);
    }
    assert!(node_count > layer.tree_roots.len());
}

#[test]
fn lightning_layer_wall_supporting_radius() {
    let outline = ring_set(vec![
        Point2 { x: 0, y: 0 },
        Point2 { x: 100, y: 0 },
        Point2 { x: 100, y: 100 },
        Point2 { x: 0, y: 100 },
        Point2 { x: 0, y: 0 },
    ]);
    let tree = Node::new(Point2 { x: 5, y: 50 });
    let mut layer = Layer::new(vec![Rc::clone(&tree)]);
    let overhang = ring_set(vec![
        Point2 { x: 5, y: 49 },
        Point2 { x: 6, y: 49 },
        Point2 { x: 6, y: 50 },
        Point2 { x: 5, y: 50 },
        Point2 { x: 5, y: 49 },
    ]);

    layer.generate_new_trees(&overhang, &outline, 6, 1000, &|| {});

    // Canonical skips the tree search entirely when the nearest boundary is
    // inside the wall-supporting radius and grounds the new seed on that
    // boundary. The pre-existing tree is left untouched, so there are two
    // roots; the old port instead rejected the boundary and reused the tree.
    assert_eq!(layer.tree_roots.len(), 2);
    assert!(tree.borrow().children().is_empty());
}

#[test]
fn lightning_layer_reconnect_to_outline() {
    let outline = ring_set(square(20.0));
    let root = Node::new(Point2::from_mm(10.0, 10.0));
    let mut layer = Layer::new(vec![Rc::clone(&root)]);

    layer.reconnect_roots(
        vec![Rc::clone(&root)],
        &outline,
        mm_to_units(6.0),
        mm_to_units(0.2),
    );

    assert_eq!(layer.tree_roots.len(), 1);
    assert_ne!(
        layer.tree_roots[0].borrow().location(),
        root.borrow().location()
    );
    assert!(layer.tree_roots[0]
        .borrow()
        .children()
        .iter()
        .any(|child| Rc::ptr_eq(child, &root)));
}

#[test]
fn lightning_reconnect_uses_the_bounded_last_grounding_intersection() {
    let outline = ring_set(square(20.0));
    let root = Node::new_with_grounding_location(
        Point2::from_mm(5.0, 10.0),
        Some(Point2::from_mm(25.0, 10.0)),
    );
    let mut layer = Layer::new(vec![Rc::clone(&root)]);

    layer.reconnect_roots(
        vec![Rc::clone(&root)],
        &outline,
        mm_to_units(6.0),
        mm_to_units(0.2),
    );

    assert_eq!(layer.tree_roots.len(), 1);
    let new_root = &layer.tree_roots[0];
    assert_eq!(new_root.borrow().location(), Point2::from_mm(20.0, 10.0));
    assert!(new_root
        .borrow()
        .children()
        .iter()
        .any(|child| Rc::ptr_eq(child, &root)));
}

#[test]
fn lightning_convert_to_polylines_is_root_seeded_and_covers_every_branch() {
    let root = Node::new(Point2 { x: 0, y: 0 });
    let left = root.borrow().add_child(Point2 { x: -10, y: 0 });
    left.borrow().add_child(Point2 { x: -20, y: 0 });
    let middle = root.borrow().add_child(Point2 { x: 0, y: 10 });
    middle.borrow().add_child(Point2 { x: 0, y: 20 });
    let right = root.borrow().add_child(Point2 { x: 10, y: 0 });
    right.borrow().add_child(Point2 { x: 20, y: 0 });

    let mut first = Vec::new();
    root.borrow().convert_to_polylines(&mut first, 0);
    let mut second = Vec::new();
    root.borrow().convert_to_polylines(&mut second, 0);
    assert_eq!(first, second, "the root-seeded RNG is deterministic");

    let leaf_ends: BTreeSet<(i64, i64)> = first
        .iter()
        .filter_map(|line| line.first().map(|point| (point.x, point.y)))
        .collect();
    assert_eq!(
        leaf_ends,
        BTreeSet::from([(-20, 0), (0, 20), (20, 0)]),
        "each child branch contributes exactly one line"
    );
    assert!(first
        .iter()
        .all(|line| line.last() == Some(&Point2 { x: 0, y: 0 })));
}

#[test]
fn lightning_layer_convert_to_lines() {
    let outline = ring_set(square(20.0));
    let root = Node::new(Point2::from_mm(10.0, 10.0));
    root.borrow().add_child(Point2::from_mm(12.0, 10.0));
    let layer = Layer::new(vec![root]);

    let lines = layer.convert_to_lines(&outline, 0);

    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].len(), 2);
}

fn lightning_prism_outlines() -> Vec<Polygons> {
    vec![
        ring_set(square(10.0)),
        ring_set(square(10.0)),
        ring_set(square(10.0)),
        ring_set(square(12.0)),
    ]
}

fn lightning_generator(outlines: Vec<Polygons>) -> Generator {
    Generator::new(
        outlines,
        0.2,
        mm_to_units(0.4),
        1,
        mm_to_units(0.2),
        45.0,
        5.0,
        0.0,
        2_250,
    )
}

fn tree_endpoints(root: &Rc<std::cell::RefCell<super::tree_node::Node>>) -> Vec<Point2> {
    let (location, is_root, children) = {
        let node = root.borrow();
        (node.location(), node.is_root(), node.children())
    };
    let mut endpoints = Vec::new();
    if is_root || children.is_empty() {
        endpoints.push(location);
    }
    for child in children {
        endpoints.extend(tree_endpoints(&child));
    }
    endpoints
}

fn tree_nodes(root: &Rc<std::cell::RefCell<super::tree_node::Node>>) -> Vec<Point2> {
    let mut nodes = Vec::new();
    root.borrow()
        .visit_nodes(|node| nodes.push(node.borrow().location()));
    nodes
}

fn distance_to_outline(point: Point2, outline: &Polygons) -> f64 {
    outline
        .iter()
        .flat_map(|ring| {
            ring.iter()
                .copied()
                .zip(ring.iter().copied().cycle().skip(1))
                .take(ring.len())
        })
        .map(|(start, end)| {
            let dx = (end.x - start.x) as f64;
            let dy = (end.y - start.y) as f64;
            let length_squared = dx * dx + dy * dy;
            let t = if length_squared == 0.0 {
                0.0
            } else {
                (((point.x - start.x) as f64 * dx + (point.y - start.y) as f64 * dy)
                    / length_squared)
                    .clamp(0.0, 1.0)
            };
            let closest_x = start.x as f64 + t * dx;
            let closest_y = start.y as f64 + t * dy;
            ((point.x as f64 - closest_x).powi(2) + (point.y as f64 - closest_y).powi(2)).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

fn canonical_width_config(width: f64) -> ResolvedConfig {
    let mut config = ResolvedConfig {
        sparse_fill_holder: String::from("lightning-infill"),
        ..ResolvedConfig::default()
    };
    config.extensions.insert(
        crate::planning_input::canonical_width_transport_key("cube"),
        ConfigValue::Float(width),
    );
    config
}

// Orca ref: Generator::generateTrees and Node::realign
// (OrcaSlicerDocumented/src/libslic3r/Fill/Lightning/Generator.cpp; TreeNode.cpp)
//
// The eroded 12 mm top seeds interior trees, which propagate into the three
// 10 mm layers below. Those lower layers have no new internal overhangs.
#[test]
fn lightning_generator_tree_continuity() {
    let outlines = lightning_prism_outlines();
    let top_layer = outlines.len() - 1;
    let mut generator = lightning_generator(outlines.clone());
    generator.generate_trees(&|| {});

    let layers_with_trees: Vec<usize> = (0..outlines.len())
        .filter(|layer_id| {
            !generator
                .get_trees_for_layer(*layer_id)
                .tree_roots
                .is_empty()
        })
        .collect();
    assert_eq!(
        layers_with_trees,
        vec![0, 1, 2, 3],
        "top-layer interior trees must propagate through every lower layer"
    );

    for (layer_id, outline) in outlines.iter().enumerate() {
        let own_outline_max = if layer_id == top_layer {
            mm_to_units(12.0)
        } else {
            mm_to_units(10.0)
        };
        for root in &generator.get_trees_for_layer(layer_id).tree_roots {
            assert!(root.borrow().is_root());
            // Every tree is grounded on its own layer's wall: `attach` creates the
            // root at the closest point of the current outline.
            assert!(
                distance_to_outline(root.borrow().location(), outline) < 1.0,
                "root {:?} is not grounded on its own outline",
                root.borrow().location()
            );

            for node in tree_nodes(root) {
                // Containment: realign guarantees no node survives outside the
                // outline of the layer that owns it.
                assert!(
                    node.x >= 0 && node.x <= own_outline_max,
                    "node {node:?} escapes its own layer outline"
                );
                assert!(
                    node.y >= 0 && node.y <= own_outline_max,
                    "node {node:?} escapes its own layer outline"
                );
            }

            // A grounded root always carries at least one overhang node.
            assert!(!tree_endpoints(root).is_empty());
        }
    }
}

#[test]
fn lightning_generator_deterministic() {
    let first_region_outlines = lightning_prism_outlines();
    let second_region_outlines = vec![
        ring_set(translated_square(10.0, 30.0)),
        ring_set(translated_square(10.0, 30.0)),
        ring_set(translated_square(10.0, 30.0)),
        ring_set(translated_square(12.0, 30.0)),
    ];
    let slices: Vec<SliceIR> = first_region_outlines
        .into_iter()
        .zip(second_region_outlines)
        .enumerate()
        .map(
            |(global_layer_index, (first_outline, second_outline))| SliceIR {
                global_layer_index: global_layer_index as u32,
                regions: vec![
                    SlicedRegion {
                        object_id: String::from("cube"),
                        region_id: 1,
                        sparse_infill_area: vec![expolygon(first_outline[0].clone())],
                        ..SlicedRegion::default()
                    },
                    SlicedRegion {
                        object_id: String::from("cube"),
                        region_id: 2,
                        sparse_infill_area: vec![expolygon(second_outline[0].clone())],
                        ..SlicedRegion::default()
                    },
                ],
                ..SliceIR::default()
            },
        )
        .collect();
    let config = canonical_width_config(0.45);
    let first_ir = super::generate_lightning_trees(&slices, &config)
        .expect("the seeded canonical width plans the first run");
    let second_ir = super::generate_lightning_trees(&slices, &config)
        .expect("the seeded canonical width plans the second run");
    // The private plan has no `serde` implementation by design (D3); compare
    // its structured entries instead of serialized bytes. This is the same
    // two-run determinism contract over the same data.
    assert_eq!(
        first_ir.entries, second_ir.entries,
        "two runs over identical inputs must produce identical plans"
    );

    let region_ids = first_ir
        .entries
        .iter()
        .map(|entry| entry.region_id)
        .collect::<BTreeSet<_>>();
    assert_eq!(region_ids, BTreeSet::from([1, 2]));

    let segments_for_region = |ir: &super::KernelPlan, region_id| {
        ir.entries
            .iter()
            .filter(|entry| entry.region_id == region_id)
            .flat_map(|entry| entry.tree_edge_segments.iter().copied())
            .collect::<Vec<_>>()
    };
    let first_region_one = segments_for_region(first_ir.as_ref(), 1);
    let first_region_two = segments_for_region(first_ir.as_ref(), 2);
    let second_region_one = segments_for_region(second_ir.as_ref(), 1);
    let second_region_two = segments_for_region(second_ir.as_ref(), 2);
    assert!(!first_region_one.is_empty());
    assert!(!first_region_two.is_empty());
    assert_eq!(first_region_one, second_region_one);
    assert_eq!(first_region_two, second_region_two);
    assert_ne!(first_region_one, first_region_two);
    assert!(first_region_one
        .iter()
        .flatten()
        .all(|point| point.x < mm_to_units(20.0)));
    assert!(first_region_two
        .iter()
        .flatten()
        .all(|point| point.x > mm_to_units(20.0)));
}

#[test]
fn lightning_generator_uniform_prism_propagates_top_seeded_trees() {
    const LAYER_COUNT: usize = 5;
    let outlines = (0..LAYER_COUNT).map(|_| square(10.0)).collect::<Vec<_>>();
    let slices: Vec<SliceIR> = outlines
        .into_iter()
        .enumerate()
        .map(|(global_layer_index, outline)| SliceIR {
            global_layer_index: global_layer_index as u32,
            regions: vec![SlicedRegion {
                object_id: String::from("cube"),
                region_id: 1,
                sparse_infill_area: vec![expolygon(outline)],
                ..SlicedRegion::default()
            }],
            ..SliceIR::default()
        })
        .collect();
    let config = canonical_width_config(0.45);
    let ir = super::generate_lightning_trees(&slices, &config)
        .expect("the seeded canonical width plans the uniform prism");
    // The old fixture left `line_width` at zero, collapsing spacing and making
    // an empty plan vacuous. Canonical `generate_initial_internal_overhangs`
    // subtracts an empty above-set from the eroded top layer, so a valid width
    // seeds the top and `generate_trees` propagates it through every uniform
    // layer below.
    let layers: BTreeSet<i32> = ir
        .entries
        .iter()
        .map(|entry| entry.global_layer_index)
        .collect();
    assert_eq!(layers, BTreeSet::from([0, 1, 2, 3, 4]));
    assert!(
        ir.entries
            .iter()
            .all(|entry| !entry.tree_edge_segments.is_empty()),
        "every uniform layer carries the top-seeded tree segments"
    );
}

/// The lightning generator groups sources by their exact ordered
/// `(object_id, region_id, variant_chain)` identity. Two same-number sibling
/// sources whose chains hold the same members in reversed order must stay
/// distinct: each source keeps its own nonempty tree payload, and each
/// source's payload is identical to the payload it produces alone.
#[test]
fn source_ordered_chains_remain_distinct_in_generated_lightning() {
    let chain_forward = vec![
        ("alpha".to_string(), PaintValue::ToolIndex(0)),
        ("beta".to_string(), PaintValue::ToolIndex(1)),
    ];
    let chain_reversed = vec![
        ("beta".to_string(), PaintValue::ToolIndex(1)),
        ("alpha".to_string(), PaintValue::ToolIndex(0)),
    ];
    assert_ne!(
        chain_forward, chain_reversed,
        "reversed ordered chains are distinct source identities"
    );

    let left_outlines = lightning_prism_outlines();
    let right_outlines = vec![
        ring_set(translated_square(10.0, 30.0)),
        ring_set(translated_square(10.0, 30.0)),
        ring_set(translated_square(10.0, 30.0)),
        ring_set(translated_square(12.0, 30.0)),
    ];

    let make_slices = |include_forward: bool, include_reversed: bool| -> Vec<SliceIR> {
        (0..left_outlines.len())
            .map(|global_layer_index| {
                let mut regions = Vec::new();
                if include_forward {
                    regions.push(SlicedRegion {
                        object_id: String::from("cube"),
                        region_id: 1,
                        sparse_infill_area: vec![expolygon(
                            left_outlines[global_layer_index][0].clone(),
                        )],
                        variant_chain: chain_forward.clone(),
                        ..SlicedRegion::default()
                    });
                }
                if include_reversed {
                    regions.push(SlicedRegion {
                        object_id: String::from("cube"),
                        region_id: 1,
                        sparse_infill_area: vec![expolygon(
                            right_outlines[global_layer_index][0].clone(),
                        )],
                        variant_chain: chain_reversed.clone(),
                        ..SlicedRegion::default()
                    });
                }
                SliceIR {
                    global_layer_index: global_layer_index as u32,
                    regions,
                    ..SliceIR::default()
                }
            })
            .collect()
    };

    let config = canonical_width_config(0.45);

    let combined = super::generate_lightning_trees(&make_slices(true, true), &config)
        .expect("both ordered sources plan");
    let forward_only = super::generate_lightning_trees(&make_slices(true, false), &config)
        .expect("the forward source plans alone");
    let reversed_only = super::generate_lightning_trees(&make_slices(false, true), &config)
        .expect("the reversed source plans alone");

    fn entries_for<'a>(
        ir: &'a super::KernelPlan,
        chain: &[(String, PaintValue)],
    ) -> Vec<&'a super::PlanEntry> {
        ir.entries
            .iter()
            .filter(|entry| entry.variant_chain == chain)
            .collect()
    }

    // SOURCE origins: every combined entry carries exactly one of the two
    // ordered chains. A chain-less, sorted, or digested group is a collapse.
    for entry in &combined.entries {
        assert!(
            entry.variant_chain == chain_forward || entry.variant_chain == chain_reversed,
            "combined IR entry carries an unexpected source chain: {:?}",
            entry.variant_chain
        );
    }

    let forward_combined = entries_for(&combined, &chain_forward);
    let reversed_combined = entries_for(&combined, &chain_reversed);
    assert!(
        !forward_combined.is_empty() && !reversed_combined.is_empty(),
        "both same-number sibling sources must produce nonempty grouped entries"
    );

    // Membership/cardinality: the sibling sources cover the same layers, each
    // (layer, source) pair yields exactly one entry, and adding the sibling
    // changes neither source's layer membership.
    let layers = |entries: &[&super::PlanEntry]| -> BTreeSet<i32> {
        entries
            .iter()
            .map(|entry| entry.global_layer_index)
            .collect()
    };
    assert_eq!(
        layers(&forward_combined),
        layers(&reversed_combined),
        "same-number sibling sources must produce trees on the same layers"
    );
    assert_eq!(
        combined.entries.len(),
        forward_combined.len() + reversed_combined.len(),
        "no folded or duplicated (layer, source) entry is permitted"
    );
    assert_eq!(
        layers(&entries_for(&forward_only, &chain_forward)),
        layers(&forward_combined),
        "forward source layer membership must not change when a sibling is present"
    );
    assert_eq!(
        layers(&entries_for(&reversed_only, &chain_reversed)),
        layers(&reversed_combined),
        "reversed source layer membership must not change when a sibling is present"
    );

    // Distinguishable payloads: the forward source's trees live at x < 20mm
    // and the reversed source's at x > 20mm, and each combined payload equals
    // the payload the source produces alone.
    let segments = |entries: &[&super::PlanEntry]| -> Vec<[Point2; 2]> {
        entries
            .iter()
            .flat_map(|entry| entry.tree_edge_segments.iter().copied())
            .collect()
    };
    let forward_segments = segments(&forward_combined);
    let reversed_segments = segments(&reversed_combined);
    assert!(!forward_segments.is_empty() && !reversed_segments.is_empty());
    assert_ne!(forward_segments, reversed_segments);
    assert!(forward_segments
        .iter()
        .flatten()
        .all(|point| point.x < mm_to_units(20.0)));
    assert!(reversed_segments
        .iter()
        .flatten()
        .all(|point| point.x > mm_to_units(20.0)));
    assert_eq!(
        forward_segments,
        segments(&entries_for(&forward_only, &chain_forward)),
        "forward source payload must not absorb or lose segments when a sibling shares its numbers"
    );
    assert_eq!(
        reversed_segments,
        segments(&entries_for(&reversed_only, &chain_reversed)),
        "reversed source payload must not absorb or lose segments when a sibling shares its numbers"
    );
}

#[test]
fn canonical_width_is_required_validated_and_holder_gated() {
    let slices = vec![SliceIR {
        global_layer_index: 0,
        regions: vec![SlicedRegion {
            object_id: String::from("cube"),
            region_id: 1,
            sparse_infill_area: vec![expolygon(square(10.0))],
            ..SlicedRegion::default()
        }],
        ..SliceIR::default()
    }];
    let key = crate::planning_input::canonical_width_transport_key("cube");
    let mut config = ResolvedConfig {
        sparse_fill_holder: String::from("lightning-infill"),
        layer_height: 0.2,
        ..ResolvedConfig::default()
    };

    for transport in [
        None,
        Some(ConfigValue::String("0.45".to_string())),
        Some(ConfigValue::Float(0.0)),
        Some(ConfigValue::Float(f64::NAN)),
        Some(ConfigValue::Float(f64::INFINITY)),
    ] {
        config.extensions.clear();
        if let Some(transport) = transport {
            config.extensions.insert(key.clone(), transport);
        }
        let error = super::generate_lightning_trees(&slices, &config)
            .expect_err("an absent or invalid canonical width must be fatal");
        assert_eq!(error.code, 57412);
        assert!(error.fatal);
        assert!(error.message.contains("cube"));
    }

    config.extensions.clear();
    config.extensions.insert(key, ConfigValue::Float(0.01));
    let error = super::generate_lightning_trees(&slices, &config)
        .expect_err("non-positive flow spacing must be fatal");
    assert!(error.fatal);
    assert!(error.message.contains("spacing"));

    config.sparse_fill_holder = String::from("rectilinear-infill");
    config.extensions.clear();
    let gated = super::generate_lightning_trees(&slices, &config)
        .expect("the holder gate returns before requiring a width");
    assert!(gated.entries.is_empty());
}

#[test]
fn canonical_width_changes_generator_geometry_and_spacing() {
    let slices: Vec<SliceIR> = lightning_prism_outlines()
        .into_iter()
        .enumerate()
        .map(|(global_layer_index, outline)| SliceIR {
            global_layer_index: global_layer_index as u32,
            regions: vec![SlicedRegion {
                object_id: String::from("cube"),
                region_id: 1,
                sparse_infill_area: vec![expolygon(outline[0].clone())],
                ..SlicedRegion::default()
            }],
            ..SliceIR::default()
        })
        .collect();

    let narrow = super::generate_lightning_trees(&slices, &canonical_width_config(0.45))
        .expect("the 0.45 mm control plans");
    let wide = super::generate_lightning_trees(&slices, &canonical_width_config(0.9))
        .expect("the 0.9 mm canonical width plans");

    assert!(!narrow.entries.is_empty());
    assert!(!wide.entries.is_empty());
    assert_ne!(
        narrow.entries, wide.entries,
        "geometry and flow spacing must both consume the supplied canonical width"
    );
}

fn distance(first: Point2, second: Point2) -> f64 {
    let dx = (first.x - second.x) as f64;
    let dy = (first.y - second.y) as f64;
    dx.hypot(dy)
}

// ---------------------------------------------------------------------------
// Packet 11 AC-6 / AC-N2: lightning multiline
// ---------------------------------------------------------------------------

fn pkt11_region_fixture(
    layer_index: u32,
    fill_multiline: i64,
) -> (
    slicer_sdk::preparation::PreparationRegion,
    slicer_sdk::preparation::PreparationRegionConfig,
) {
    use slicer_sdk::preparation::{
        PreparationInputPhase, PreparationRegion, PreparationRegionConfig, PreparationRegionKey,
    };
    use std::collections::HashMap;
    let side = 20.0_f32;
    let sq = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(side, 0.0),
                Point2::from_mm(side, side),
                Point2::from_mm(0.0, side),
            ],
        },
        holes: Vec::new(),
    };
    let region = PreparationRegion {
        global_layer_index: layer_index,
        z: 0.2 * (layer_index + 1) as f32,
        object_id: "obj1".to_string(),
        region_id: 0,
        variant_chain: Vec::new(),
        polygons: vec![sq.clone()],
        infill_areas: vec![sq.clone()],
        nonplanar_surface: None,
        effective_layer_height: 0.2,
        segment_annotations: HashMap::new(),
        top_shell_index: None,
        bottom_shell_index: None,
        top_solid_fill: Vec::new(),
        bottom_solid_fill: Vec::new(),
        is_bridge: false,
        bridge_areas: Vec::new(),
        bridge_orientation_deg: 0.0,
        sparse_infill_area: vec![sq],
        sparse_infill_height_mm: None,
        combined_sparse_infill_areas: Vec::new(),
        sparse_infill_void_areas: Vec::new(),
        internal_solid_fill: Vec::new(),
        internal_bridge_areas: Vec::new(),
        internal_bridge_angles_deg: Vec::new(),
        raft_fill: Vec::new(),
        phase: PreparationInputPhase::CommittedPrepass,
    };
    let mut values = std::collections::HashMap::new();
    values.insert("line_width".to_string(), ConfigValue::Float(0.45));
    values.insert(
        crate::planning_input::canonical_width_transport_key("obj1"),
        ConfigValue::Float(0.45),
    );
    values.insert(
        "sparse_infill_density".to_string(),
        ConfigValue::Float(20.0),
    );
    values.insert("layer_height".to_string(), ConfigValue::Float(0.2));
    values.insert("infill_direction".to_string(), ConfigValue::Float(45.0));
    values.insert(
        "fill_multiline".to_string(),
        ConfigValue::Int(fill_multiline),
    );
    let config = PreparationRegionConfig {
        key: PreparationRegionKey {
            global_layer_index: layer_index,
            object_id: "obj1".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        config: slicer_ir::ConfigView::from_map(values),
    };
    (region, config)
}

fn pkt11_plan_for(
    fill_multiline: Option<i64>,
) -> (
    ResolvedConfig,
    std::collections::BTreeMap<i32, Vec<[Point2; 2]>>,
) {
    use crate::planning_input::build_planner_inputs;
    let mut regions = Vec::new();
    let mut configs = Vec::new();
    for layer in 0..3 {
        let (region, config) = pkt11_region_fixture(layer, fill_multiline.unwrap_or(1));
        regions.push(region);
        configs.push(config);
    }
    let (layers, mut config) = build_planner_inputs(&regions, &configs).unwrap();
    if fill_multiline.is_none() {
        config.extensions.remove("fill_multiline");
    }
    let plan = super::generate_lightning_trees(&layers, &config).unwrap();
    let mut by_layer: std::collections::BTreeMap<i32, Vec<[Point2; 2]>> =
        std::collections::BTreeMap::new();
    for entry in &plan.entries {
        by_layer
            .entry(entry.global_layer_index)
            .or_default()
            .extend(entry.tree_edge_segments.iter().copied());
    }
    (config, by_layer)
}

fn pkt11_segments_distance(p: Point2, segments: &[[Point2; 2]]) -> f64 {
    segments
        .iter()
        .map(|&[a, b]| {
            let dx = (b.x - a.x) as f64;
            let dy = (b.y - a.y) as f64;
            let len2 = dx * dx + dy * dy;
            let t = if len2 == 0.0 {
                0.0
            } else {
                (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0)
            };
            let cx = a.x as f64 + t * dx;
            let cy = a.y as f64 + t * dy;
            ((p.x as f64 - cx).powi(2) + (p.y as f64 - cy).powi(2)).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn ac6_generator_supporting_radius_scales_with_multiline() {
    let outlines = vec![ring_set(square(20.0)); 3];
    let generator = |n_multiline| {
        Generator::new(
            outlines.clone(),
            0.2,
            4500,
            n_multiline,
            mm_to_units(0.2),
            45.0,
            5.0,
            0.0,
            2250,
        )
    };
    assert_eq!(generator(2).supporting_radius, 45_000);
    assert_eq!(generator(1).supporting_radius, 22_500);
}

#[test]
fn ac6_lightning_multiline_wiring_and_disagreement() {
    use crate::planning_input::CONFIG_DISAGREEMENT_CODE;

    let (config_two, segments_two) = pkt11_plan_for(Some(2));
    assert_eq!(
        config_two.extensions.get("fill_multiline"),
        Some(&ConfigValue::Int(2))
    );
    assert!(!segments_two.is_empty(), "plan must emit tree segments");

    // Direct Generator with n_multiline = 2 over the same outlines.
    let outlines = vec![ring_set(square(20.0)); 3];
    let mut direct = Generator::new(
        outlines,
        0.2,
        4500,
        2,
        mm_to_units(0.2),
        45.0,
        5.0,
        5.0,
        mm_to_units(slicer_core::flow::line_width_to_spacing(0.45, 0.2).unwrap() * 0.5),
    );
    direct.generate_trees(&|| {});
    let direct_by_layer: Vec<Vec<[Point2; 2]>> = (0..3)
        .map(|layer| direct.committed_segments_for_layer(layer).to_vec())
        .collect();
    assert!(
        !direct_by_layer.iter().all(Vec::is_empty),
        "direct generator must emit segments"
    );

    let s_units =
        slicer_ir::mm_to_units(slicer_core::flow::line_width_to_spacing(0.45, 0.2).unwrap()) as f64;
    let expected_offset = 0.5 * s_units;
    let mut interior_vertices = 0usize;
    for (layer, segments) in &segments_two {
        let direct_segments = &direct_by_layer[*layer as usize];
        for [a, b] in segments {
            for p in [*a, *b] {
                let x = slicer_ir::units_to_mm(p.x);
                let y = slicer_ir::units_to_mm(p.y);
                if !(2.0..=18.0).contains(&x) || !(2.0..=18.0).contains(&y) {
                    continue;
                }
                let distance = pkt11_segments_distance(p, direct_segments);
                // The library-default Clipper2 arc tolerance is 0.002 * delta
                // (~4.07 units here), so an arc vertex may sit up to that
                // chord sagitta inside the ideal 0.5*s radius.
                assert!(
                    (distance - expected_offset).abs() <= 8.0,
                    "layer {layer} interior vertex {p:?} must lie at 0.5*s = {expected_offset} units from the n=2 committed segments, got {distance}"
                );
                interior_vertices += 1;
            }
        }
    }
    assert!(
        interior_vertices > 0,
        "plan must have interior multiline vertices"
    );

    // A config with no fill_multiline extension uses n_multiline = 1.
    let (_cfg_none, segments_none) = pkt11_plan_for(None);
    let (_cfg_one, segments_one) = pkt11_plan_for(Some(1));
    assert_eq!(
        segments_none, segments_one,
        "absent extension defaults to N = 1"
    );
    assert_ne!(
        segments_none, segments_two,
        "N = 2 must change the emitted geometry"
    );
    let mut one_offsets = 0usize;
    let mut direct_one = Generator::new(
        vec![ring_set(square(20.0)); 3],
        0.2,
        4500,
        1,
        mm_to_units(0.2),
        45.0,
        5.0,
        5.0,
        mm_to_units(slicer_core::flow::line_width_to_spacing(0.45, 0.2).unwrap() * 0.5),
    );
    direct_one.generate_trees(&|| {});
    let direct_one_by_layer: Vec<Vec<[Point2; 2]>> = (0..3)
        .map(|layer| direct_one.committed_segments_for_layer(layer).to_vec())
        .collect();
    for (layer, segments) in &segments_none {
        for [a, b] in segments {
            for p in [*a, *b] {
                let distance = pkt11_segments_distance(p, &direct_one_by_layer[*layer as usize]);
                if distance <= 1.0 {
                    one_offsets += 1;
                }
            }
        }
    }
    assert!(
        one_offsets > 0,
        "no-extension plan must lie on the n=1 committed segments"
    );

    // Disagreement on fill_multiline across two regions is a fatal
    // CONFIG_DISAGREEMENT_CODE naming fill_multiline.
    let mut regions = Vec::new();
    let mut configs = Vec::new();
    let (region0, config0) = pkt11_region_fixture(0, 1);
    let (region1, config1) = pkt11_region_fixture(1, 2);
    regions.push(region0);
    regions.push(region1);
    configs.push(config0);
    configs.push(config1);
    let error = crate::planning_input::build_planner_inputs(&regions, &configs)
        .expect_err("disagreeing fill_multiline must fail");
    assert_eq!(error.code, CONFIG_DISAGREEMENT_CODE);
    assert!(
        error.message.contains("fill_multiline"),
        "disagreement must name fill_multiline, got {:?}",
        error.message
    );
}
