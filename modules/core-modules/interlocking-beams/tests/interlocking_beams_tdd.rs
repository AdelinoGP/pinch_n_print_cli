//! OrcaSlicer interlocking-beams parity tests (packet 52).

use std::collections::{BTreeSet, HashMap};

use interlocking_beams::interlocking::{
    apply_microstructure_to_outlines, compute_unioned_volume_regions, expolygons_rotate,
    generate_interlocking_structure, generate_microstructure, get_shell_voxels,
    grow_border_areas_perpendicular, handle_thin_areas, polygons_rotate, InterlockingParams,
};
use interlocking_beams::voxel::{
    DilationKernel, DilationKernelType, GridPoint3, Vec3Units, VoxelGrid,
};
use interlocking_beams::{params_from_config, InterlockingBeams};
use slicer_core::polygon_ops::{intersection_ex, union_ex, xor};
use slicer_ir::polygon_measure::expolygon_area_units2;
use slicer_ir::{
    is_modifier_namespace_id, modifier_sub_region_id, ConfigValue, ConfigView, ExPolygon,
    PaintValue, Point2, Polygon, RegionKey, MODIFIER_FOOTPRINT_REGION_ID, UNITS_PER_MM,
};
use slicer_sdk::prepass_builders::SlicePostProcessOutput;
use slicer_sdk::prepass_types::{
    LayerPlanView, MeshObjectView, SlicePostProcessRegionInput, SlicePostProcessView,
};
use slicer_sdk::traits::PrepassModule;

fn rect_units(x0: i64, y0: i64, x1: i64, y1: i64) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: x0, y: y0 },
                Point2 { x: x1, y: y0 },
                Point2 { x: x1, y: y1 },
                Point2 { x: x0, y: y1 },
            ],
        },
        holes: Vec::new(),
    }
}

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

fn area_mm2(polygons: &[ExPolygon]) -> f64 {
    polygons.iter().map(expolygon_area_units2).sum::<f64>() / (UNITS_PER_MM * UNITS_PER_MM)
}

fn two_region_fixture(
    layers: usize,
    x_split_mm: f32,
) -> (Vec<Vec<ExPolygon>>, Vec<Vec<ExPolygon>>) {
    let a = rect_mm(0.0, 0.0, x_split_mm, 20.0);
    let b = rect_mm(x_split_mm, 0.0, 20.0, 20.0);
    (vec![vec![a]; layers], vec![vec![b]; layers])
}

fn base_params(beam_width_mm: f64, depth: i64) -> InterlockingParams {
    InterlockingParams {
        interlocking_beam: true,
        beam_width_mm,
        beam_layer_count: 2,
        depth,
        orientation_deg: 0.0,
        boundary_avoidance: 0,
        flow_width_units: 4_000,
    }
}

// ── AC-1 ───────────────────────────────────────────────────────────────────

#[test]
fn dilation_kernel_matches_canonical_shapes() {
    let prism_one = DilationKernel::new(GridPoint3::new(1, 1, 1), DilationKernelType::Prism);
    assert_eq!(prism_one.relative_cells, vec![GridPoint3::new(0, 0, 0)]);

    let prism_two: BTreeSet<_> =
        DilationKernel::new(GridPoint3::new(2, 2, 2), DilationKernelType::Prism)
            .relative_cells
            .into_iter()
            .collect();
    let mut expected_six = BTreeSet::new();
    for x in [-1, 0] {
        for y in [-1, 0] {
            if x == -1 && y == -1 {
                continue;
            }
            for z in [-1, 0] {
                expected_six.insert(GridPoint3::new(x, y, z));
            }
        }
    }
    assert_eq!(expected_six.len(), 6);
    assert_eq!(prism_two, expected_six);

    let prism_three: BTreeSet<_> =
        DilationKernel::new(GridPoint3::new(3, 3, 3), DilationKernelType::Prism)
            .relative_cells
            .into_iter()
            .collect();
    let mut expected_fifteen = BTreeSet::new();
    for z in [-1, 0, 1] {
        for x in -1_i64..=1 {
            for y in -1_i64..=1 {
                if x.abs() + y.abs() <= 1 {
                    expected_fifteen.insert(GridPoint3::new(x, y, z));
                }
            }
        }
    }
    assert_eq!(expected_fifteen.len(), 15);
    assert_eq!(prism_three, expected_fifteen);

    let cube = DilationKernel::new(GridPoint3::new(2, 2, 2), DilationKernelType::Cube);
    assert_eq!(cube.relative_cells.len(), 8);
    let diamond = DilationKernel::new(GridPoint3::new(2, 2, 2), DilationKernelType::Diamond);
    assert_eq!(diamond.relative_cells.len(), 4);
}

// ── AC-2 ───────────────────────────────────────────────────────────────────

#[test]
fn to_grid_coord_matches_canonical_formula() {
    let grid = VoxelGrid::new(Vec3Units::new(100, 100, 2));
    let cases = [(0, 0), (99, 0), (100, 1), (-1, -1), (-100, -2)];
    for (coord, expected) in cases {
        assert_eq!(
            grid.to_grid_coord(coord, 0),
            expected,
            "coord {coord} must map to {expected}"
        );
    }
}

// ── AC-3 ───────────────────────────────────────────────────────────────────

#[test]
fn cell_polygon_is_lower_corner_square() {
    let grid = VoxelGrid::new(Vec3Units::new(100, 100, 2));
    let polygon = grid.to_polygon(GridPoint3::new(3, -2, 5));
    let expected = vec![
        Point2 { x: 300, y: -200 },
        Point2 { x: 400, y: -200 },
        Point2 { x: 400, y: -100 },
        Point2 { x: 300, y: -100 },
    ];
    assert_eq!(polygon.points, expected);
}

// ── AC-4 ───────────────────────────────────────────────────────────────────

#[test]
fn walk_line_visits_every_crossed_cell() {
    let grid = VoxelGrid::new(Vec3Units::new(100, 100, 2));
    let start = Vec3Units::new(50, 50, 0);
    let end = Vec3Units::new(350, 50, 0);
    let mut visited = Vec::new();
    let completed = grid.walk_line(start, end, |cell| {
        visited.push(cell);
        true
    });
    assert!(completed);
    assert_eq!(
        visited,
        vec![
            GridPoint3::new(0, 0, 0),
            GridPoint3::new(1, 0, 0),
            GridPoint3::new(2, 0, 0),
            GridPoint3::new(3, 0, 0),
        ]
    );

    let mut halted = Vec::new();
    let completed = grid.walk_line(start, end, |cell| {
        halted.push(cell);
        halted.len() < 2
    });
    assert!(!completed, "callback returning false must halt the walk");
    assert_eq!(
        halted,
        vec![GridPoint3::new(0, 0, 0), GridPoint3::new(1, 0, 0)]
    );
}

// ── AC-5 ───────────────────────────────────────────────────────────────────

#[test]
fn interface_cells_track_shared_boundary_and_depth() {
    let (layers_a, layers_b) = two_region_fixture(8, 10.0);
    let params_two = base_params(0.8, 2);
    let cell_size = params_two.cell_size();
    let kernel_two = DilationKernel::new(GridPoint3::new(2, 2, 2), DilationKernelType::Prism);
    let shells = get_shell_voxels(&layers_a, &layers_b, 0.0, cell_size, &kernel_two);
    let cells: BTreeSet<GridPoint3> = shells[0].intersection(&shells[1]).cloned().collect();
    assert!(!cells.is_empty(), "shared interface must produce voxels");

    let interface_units = slicer_ir::mm_to_units(10.0);
    let depth_width = 2 * cell_size.x;
    for cell in &cells {
        let lower = cell.x * cell_size.x;
        let upper = lower + cell_size.x;
        let distance = if interface_units < lower {
            lower - interface_units
        } else if interface_units > upper {
            interface_units - upper
        } else {
            0
        };
        assert!(
            distance <= depth_width,
            "cell {cell:?} is {distance} units from the shared interface, exceeding depth 2 cells ({depth_width})"
        );
    }

    let kernel_one = DilationKernel::new(GridPoint3::new(1, 1, 1), DilationKernelType::Prism);
    let shells_one = get_shell_voxels(&layers_a, &layers_b, 0.0, cell_size, &kernel_one);
    let cells_one: BTreeSet<GridPoint3> = shells_one[0]
        .intersection(&shells_one[1])
        .cloned()
        .collect();
    assert!(!cells_one.is_empty());
    assert!(
        cells_one.len() < cells.len(),
        "depth 1 must produce fewer interface cells than depth 2"
    );
}

// ── AC-6 ───────────────────────────────────────────────────────────────────

fn config_with(overrides: &[(&str, ConfigValue)]) -> ConfigView {
    let mut fields: HashMap<String, ConfigValue> = HashMap::from([
        ("interlocking_beam".to_owned(), ConfigValue::Bool(true)),
        (
            "interlocking_beam_width".to_owned(),
            ConfigValue::Float(0.8),
        ),
        (
            "interlocking_beam_layer_count".to_owned(),
            ConfigValue::Int(2),
        ),
        ("interlocking_depth".to_owned(), ConfigValue::Int(2)),
        (
            "interlocking_orientation".to_owned(),
            ConfigValue::Float(0.0),
        ),
        (
            "interlocking_boundary_avoidance".to_owned(),
            ConfigValue::Int(0),
        ),
        ("line_width".to_owned(), ConfigValue::Float(0.4)),
        ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
        ("outer_wall_line_width".to_owned(), ConfigValue::Float(0.0)),
    ]);
    for (key, value) in overrides {
        fields.insert((*key).to_owned(), value.clone());
    }
    ConfigView::from_map(fields)
}

fn region_input(
    layer: u32,
    object: &str,
    region_id: u64,
    tool: Option<u32>,
    polygons: Vec<ExPolygon>,
) -> SlicePostProcessRegionInput {
    let variant_chain = tool
        .map(|tool| vec![("material".to_owned(), PaintValue::ToolIndex(tool))])
        .unwrap_or_default();
    SlicePostProcessRegionInput {
        key: RegionKey {
            global_layer_index: layer,
            object_id: object.to_owned(),
            region_id,
            variant_chain,
        },
        z: 0.2 * (layer + 1) as f32,
        polygons: polygons.clone(),
        infill_areas: polygons,
        ..SlicePostProcessRegionInput::default()
    }
}

fn run_module(
    config: &ConfigView,
    regions: Vec<SlicePostProcessRegionInput>,
) -> SlicePostProcessOutput {
    let view = SlicePostProcessView {
        regions,
        ..SlicePostProcessView::default()
    };
    let mut output = SlicePostProcessOutput::new();
    let module = InterlockingBeams::from_config(config).expect("module from_config");
    module
        .run_prepass_slice_postprocess(
            &[] as &[MeshObjectView],
            &LayerPlanView::default(),
            &mut output,
            config,
            &view,
        )
        .expect("slice postprocess run");
    output
}

fn two_tool_view_with_layers(
    layers: u32,
    tools: (Option<u32>, Option<u32>),
) -> Vec<SlicePostProcessRegionInput> {
    let mut regions = Vec::new();
    for layer in 0..layers {
        regions.push(region_input(
            layer,
            "obj",
            0,
            tools.0,
            vec![rect_mm(0.0, 0.0, 10.0, 20.0)],
        ));
        regions.push(region_input(
            layer,
            "obj",
            1,
            tools.1,
            vec![rect_mm(10.0, 0.0, 20.0, 20.0)],
        ));
    }
    regions
}

#[test]
fn single_tool_object_emits_no_updates() {
    let config = config_with(&[]);
    let equal_painted = run_module(&config, two_tool_view_with_layers(4, (Some(1), Some(1))));
    assert!(equal_painted.polygon_updates().is_empty());

    let unpainted = run_module(&config, two_tool_view_with_layers(4, (None, None)));
    assert!(unpainted.polygon_updates().is_empty());
    assert!(unpainted.uncompensated_updates().is_empty());
    assert!(unpainted.path_z_updates().is_empty());

    let control = run_module(&config, two_tool_view_with_layers(4, (None, Some(1))));
    assert!(
        !control.polygon_updates().is_empty(),
        "control: differing material tools must produce updates"
    );
}

// ── AC-7 ───────────────────────────────────────────────────────────────────

#[test]
fn boundary_avoidance_erases_air_touching_cells() {
    let (layers_a, layers_b) = two_region_fixture(8, 10.0);
    let params = base_params(0.8, 2);
    let cell_size = params.cell_size();
    let interface_kernel = DilationKernel::new(GridPoint3::new(2, 2, 2), DilationKernelType::Prism);
    let shells = get_shell_voxels(&layers_a, &layers_b, 0.0, cell_size, &interface_kernel);
    let baseline: BTreeSet<GridPoint3> = shells[0].intersection(&shells[1]).cloned().collect();
    assert!(!baseline.is_empty());

    let layer_regions = compute_unioned_volume_regions(&layers_a, &layers_b, 0.0);
    let air_kernel = DilationKernel::new(GridPoint3::new(2, 2, 2), DilationKernelType::Prism);
    let mut air_cells = BTreeSet::new();
    interlocking_beams::interlocking::add_boundary_cells(
        &layer_regions,
        &air_kernel,
        cell_size,
        &mut air_cells,
    );
    let surviving: BTreeSet<GridPoint3> = baseline.difference(&air_cells).cloned().collect();
    assert!(
        surviving.len() < baseline.len(),
        "air filtering must erase cells from the unfiltered shared interface"
    );
    assert!(surviving.is_subset(&baseline));
    let outer_max_x = slicer_ir::mm_to_units(20.0) / cell_size.x;
    let outer_max_y = slicer_ir::mm_to_units(20.0) / cell_size.y;
    for cell in &surviving {
        assert!(
            cell.x >= 2 && cell.x <= outer_max_x - 2 && cell.y >= 2 && cell.y <= outer_max_y - 2,
            "surviving cell {cell:?} must stay clear of the outer perimeter"
        );
    }
}

// ── AC-8 ───────────────────────────────────────────────────────────────────

#[test]
fn microstructure_phases_are_orthogonal_and_ccw() {
    let beam_width = slicer_ir::mm_to_units(0.8);
    let cell_size = Vec3Units::new(2 * beam_width, 2 * beam_width, 4);
    let microstructure = generate_microstructure(beam_width, cell_size);
    let phase0 = &microstructure[0];
    let phase1 = &microstructure[1];
    assert_eq!(
        phase0[0][0].contour.points,
        vec![
            Point2 { x: 0, y: 0 },
            Point2 {
                x: beam_width,
                y: 0
            },
            Point2 {
                x: beam_width,
                y: cell_size.y
            },
            Point2 {
                x: 0,
                y: cell_size.y
            },
        ]
    );
    assert_eq!(
        phase0[1][0].contour.points,
        vec![
            Point2 {
                x: beam_width,
                y: 0
            },
            Point2 {
                x: cell_size.x,
                y: 0
            },
            Point2 {
                x: cell_size.x,
                y: cell_size.y
            },
            Point2 {
                x: beam_width,
                y: cell_size.y
            },
        ]
    );
    for phase in [phase0, phase1] {
        for mesh in phase {
            assert!(!mesh.is_empty());
            for expoly in mesh {
                assert!(
                    slicer_ir::polygon_measure::signed_area_units2_i128(&expoly.contour.points) > 0,
                    "every microstructure contour must be CCW"
                );
            }
        }
    }
    // Phase 1 is the (x, y) transpose: mesh 0 becomes horizontal bottom half,
    // mesh 1 the horizontal top half.
    let phase1_outer = &phase1[0][0].contour.points;
    let xs: Vec<i64> = phase1_outer.iter().map(|p| p.x).collect();
    let ys: Vec<i64> = phase1_outer.iter().map(|p| p.y).collect();
    assert_eq!(xs.iter().min(), Some(&0));
    assert_eq!(xs.iter().max(), Some(&cell_size.x));
    assert_eq!(ys.iter().min(), Some(&0));
    assert_eq!(ys.iter().max(), Some(&beam_width));
}

// ── AC-9 ───────────────────────────────────────────────────────────────────

#[test]
fn beam_width_changes_tooth_pitch() {
    let mut results = Vec::new();
    for width_mm in [0.8_f64, 1.2_f64] {
        let (mut layers_a, mut layers_b) = two_region_fixture(8, 10.0);
        let params = base_params(width_mm, 2);
        assert_eq!(
            params.cell_size().x,
            2 * slicer_ir::mm_to_units(width_mm as f32)
        );
        generate_interlocking_structure(&mut layers_a, &mut layers_b, &params);
        results.push(layers_a[0].clone());
    }
    assert_ne!(
        results[0], results[1],
        "beam width must change tooth geometry"
    );
    let diff = xor(&results[0], &results[1]);
    assert!(
        area_mm2(&diff) > 0.01,
        "symmetric difference must be non-zero, got {} mm^2",
        area_mm2(&diff)
    );
}

// ── AC-10 ──────────────────────────────────────────────────────────────────

#[test]
fn phase_alternates_every_beam_layer_count_layers() {
    let (mut layers_a, mut layers_b) = two_region_fixture(12, 10.0);
    let params = InterlockingParams {
        beam_layer_count: 3,
        ..base_params(0.8, 2)
    };
    generate_interlocking_structure(&mut layers_a, &mut layers_b, &params);
    assert_eq!(layers_a[0], layers_a[1]);
    assert_eq!(layers_a[1], layers_a[2]);
    assert_eq!(layers_a[3], layers_a[4]);
    assert_eq!(layers_a[4], layers_a[5]);
    assert_eq!(layers_a[6], layers_a[7]);
    assert_eq!(layers_a[7], layers_a[8]);
    assert_ne!(layers_a[0], layers_a[3], "phase 0 and phase 1 must differ");
    assert_eq!(
        layers_a[0], layers_a[6],
        "layers 6..9 must return to phase 0"
    );
}

// ── AC-11 ──────────────────────────────────────────────────────────────────

#[test]
fn beams_interdigitate_and_conserve_total_area() {
    let (mut layers_a, mut layers_b) = two_region_fixture(8, 10.0);
    let params = base_params(0.8, 2);
    generate_interlocking_structure(&mut layers_a, &mut layers_b, &params);
    let a_orig = rect_mm(0.0, 0.0, 10.0, 20.0);
    let b_orig = rect_mm(10.0, 0.0, 20.0, 20.0);
    let gained_by_a = area_mm2(&intersection_ex(&layers_a[0], &[b_orig.clone()]));
    let gained_by_b = area_mm2(&intersection_ex(&layers_b[0], &[a_orig.clone()]));
    assert!(
        gained_by_a > 0.0,
        "region A must gain area inside B's original footprint"
    );
    assert!(
        gained_by_b > 0.0,
        "region B must gain area inside A's original footprint"
    );
    let before = area_mm2(&union_ex(&[a_orig, b_orig]));
    let after = area_mm2(&union_ex(
        &[layers_a[0].clone(), layers_b[0].clone()].concat(),
    ));
    assert!(
        (after - before).abs() <= 1.0e-3,
        "total union area must be conserved: before {before}, after {after}"
    );
}

// ── AC-12 ──────────────────────────────────────────────────────────────────

#[test]
fn orientation_rotates_lattice_without_drift() {
    let (mut layers_a_zero, mut layers_b_zero) = two_region_fixture(8, 10.0);
    generate_interlocking_structure(&mut layers_a_zero, &mut layers_b_zero, &base_params(0.8, 2));
    let (mut layers_a_45, mut layers_b_45) = two_region_fixture(8, 10.0);
    let params_45 = InterlockingParams {
        orientation_deg: 45.0,
        ..base_params(0.8, 2)
    };
    generate_interlocking_structure(&mut layers_a_45, &mut layers_b_45, &params_45);
    assert_ne!(
        layers_a_zero[0], layers_a_45[0],
        "45 degree orientation must change region A's polygons"
    );

    let theta = 22.5_f64.to_radians();
    let original = vec![Polygon {
        points: vec![
            Point2 { x: 10_000, y: 0 },
            Point2 { x: 0, y: 10_000 },
            Point2 { x: -10_000, y: 0 },
            Point2 { x: 0, y: -10_000 },
        ],
    }];
    let mut rotated = original.clone();
    polygons_rotate(&mut rotated, theta);
    polygons_rotate(&mut rotated, -theta);
    for (before, after) in original[0].points.iter().zip(&rotated[0].points) {
        assert!(
            (before.x - after.x).abs() <= 1 && (before.y - after.y).abs() <= 1,
            "polygon vertex drifted: {before:?} -> {after:?}"
        );
    }

    let mut expolys = vec![rect_units(0, 0, 10_000, 10_000)];
    let before = expolys.clone();
    expolygons_rotate(&mut expolys, theta);
    expolygons_rotate(&mut expolys, -theta);
    for (before, after) in before[0]
        .contour
        .points
        .iter()
        .zip(&expolys[0].contour.points)
    {
        assert!(
            (before.x - after.x).abs() <= 1 && (before.y - after.y).abs() <= 1,
            "expolygon vertex drifted: {before:?} -> {after:?}"
        );
    }
}

// ── AC-13 ──────────────────────────────────────────────────────────────────

#[test]
fn thin_areas_expand_only_under_air_filtering() {
    // Thin strip A (1.0 mm wide) placed so its shared interface with wide B
    // lands in the cell after the air-filtered outer boundary cell.
    let a_orig = rect_mm(0.9, 0.0, 1.9, 20.0);
    let b_orig = rect_mm(1.9, 0.0, 21.9, 20.0);
    let layers = 16_usize;
    let params_two = InterlockingParams {
        boundary_avoidance: 2,
        ..base_params(0.8, 2)
    };
    let cell_size = params_two.cell_size();
    let beam_width = params_two.beam_width_units();

    // Direct handle_thin_areas leg with a non-empty near-interlock cell at the
    // shared interface: expansion must add A material inside B.
    let mut layers_a_direct = vec![vec![a_orig.clone()]; layers];
    let mut layers_b_direct = vec![vec![b_orig.clone()]; layers];
    let interface_cells = BTreeSet::from([GridPoint3::new(1, 5, 1)]);
    handle_thin_areas(
        &interface_cells,
        &mut layers_a_direct,
        &mut layers_b_direct,
        beam_width,
        2,
        0.0,
        cell_size,
        4_000,
    );
    let gain = area_mm2(&intersection_ex(&layers_a_direct[5], &[b_orig.clone()]));
    assert!(
        gain > 0.0,
        "handle_thin_areas must expand thin A into wide B"
    );

    // Wider closing radius (resolve_role_width -> flow_width_units) changes
    // the closed result.
    let mut layers_a_wide = vec![vec![a_orig.clone()]; layers];
    let mut layers_b_wide = vec![vec![b_orig.clone()]; layers];
    handle_thin_areas(
        &interface_cells,
        &mut layers_a_wide,
        &mut layers_b_wide,
        beam_width,
        2,
        0.0,
        cell_size,
        16_000,
    );
    assert_ne!(
        layers_a_direct[5], layers_a_wide[5],
        "flow_width_units must drive the closing radius"
    );

    // Driver leg: boundary_avoidance = 0 skips both air filtering and
    // handle_thin_areas, so it equals microstructure-only application.
    let (layers_a_base, layers_b_base) = {
        let a = vec![vec![a_orig.clone()]; layers];
        let b = vec![vec![b_orig.clone()]; layers];
        (a, b)
    };
    let mut layers_a_zero = layers_a_base.clone();
    let mut layers_b_zero = layers_b_base.clone();
    generate_interlocking_structure(&mut layers_a_zero, &mut layers_b_zero, &base_params(0.8, 2));
    let mut expected_a = layers_a_base.clone();
    let mut expected_b = layers_b_base.clone();
    let kernel = DilationKernel::new(GridPoint3::new(2, 2, 2), DilationKernelType::Prism);
    let shells = get_shell_voxels(&layers_a_base, &layers_b_base, 0.0, cell_size, &kernel);
    let cells: BTreeSet<GridPoint3> = shells[0].intersection(&shells[1]).cloned().collect();
    let layer_regions = compute_unioned_volume_regions(&layers_a_base, &layers_b_base, 0.0);
    apply_microstructure_to_outlines(
        &cells,
        &layer_regions,
        &mut expected_a,
        &mut expected_b,
        beam_width,
        2,
        0.0,
        cell_size,
    );
    assert_eq!(
        layers_a_zero, expected_a,
        "boundary_avoidance=0 must skip thin-area handling"
    );

    // Driver leg with boundary_avoidance=2 must differ from the zero-avoidance
    // result because air filtering and thin-area handling are active.
    let mut layers_a_two = layers_a_base.clone();
    let mut layers_b_two = layers_b_base.clone();
    generate_interlocking_structure(&mut layers_a_two, &mut layers_b_two, &params_two);
    assert_ne!(
        layers_a_two, layers_a_zero,
        "boundary_avoidance=2 must change geometry relative to avoidance=0"
    );

    // grow_border_areas_perpendicular returns air-border regions for both.
    let (border_a, border_b) =
        grow_border_areas_perpendicular(&[a_orig], &[b_orig], beam_width * 2 + 1, 4_000);
    assert!(!border_a.is_empty() && !border_b.is_empty());
}

// ── AC-14 ──────────────────────────────────────────────────────────────────

#[test]
fn disabled_emits_no_updates() {
    let config = config_with(&[("interlocking_beam", ConfigValue::Bool(false))]);
    let output = run_module(&config, two_tool_view_with_layers(4, (None, Some(1))));
    assert!(output.polygon_updates().is_empty());
    assert!(output.uncompensated_updates().is_empty());
    assert!(output.path_z_updates().is_empty());
}

// ── AC-N1 .. AC-N3 ─────────────────────────────────────────────────────────

#[test]
fn zero_beam_layer_count_is_a_no_op() {
    let fixture = two_tool_view_with_layers(4, (None, Some(1)));
    for count in [0, -3] {
        let config = config_with(&[("interlocking_beam_layer_count", ConfigValue::Int(count))]);
        let output = run_module(&config, fixture.clone());
        assert!(
            output.polygon_updates().is_empty(),
            "beam_layer_count={count} must be a no-op"
        );
    }
}

#[test]
fn zero_beam_width_is_a_no_op() {
    let fixture = two_tool_view_with_layers(4, (None, Some(1)));
    for width in [0.0, 5.0e-5] {
        let config = config_with(&[("interlocking_beam_width", ConfigValue::Float(width))]);
        let output = run_module(&config, fixture.clone());
        assert!(
            output.polygon_updates().is_empty(),
            "beam_width={width} must be a no-op"
        );
    }
}

#[test]
fn zero_depth_is_a_no_op() {
    let fixture = two_tool_view_with_layers(4, (None, Some(1)));
    for depth in [0, -2] {
        let config = config_with(&[("interlocking_depth", ConfigValue::Int(depth))]);
        let output = run_module(&config, fixture.clone());
        assert!(
            output.polygon_updates().is_empty(),
            "depth={depth} must be a no-op"
        );
    }
}

// ── AC-N5 ──────────────────────────────────────────────────────────────────

#[test]
fn modifier_footprint_is_excluded() {
    let config = config_with(&[]);
    let modifier_id = modifier_sub_region_id(0, "obj", &[rect_mm(0.0, 0.0, 5.0, 5.0)]);
    assert!(is_modifier_namespace_id(modifier_id));
    let mut regions = Vec::new();
    for layer in 0..4_u32 {
        regions.push(region_input(
            layer,
            "obj",
            0,
            None,
            vec![rect_mm(0.0, 0.0, 10.0, 20.0)],
        ));
        regions.push(region_input(
            layer,
            "obj",
            1,
            Some(1),
            vec![rect_mm(10.0, 0.0, 20.0, 20.0)],
        ));
        regions.push(region_input(
            layer,
            "obj",
            MODIFIER_FOOTPRINT_REGION_ID,
            Some(2),
            vec![rect_mm(0.0, 0.0, 20.0, 20.0)],
        ));
        regions.push(region_input(
            layer,
            "obj",
            modifier_id,
            Some(3),
            vec![rect_mm(0.0, 0.0, 5.0, 5.0)],
        ));
    }
    let output = run_module(&config, regions);
    assert!(!output.polygon_updates().is_empty());
    for (key, _) in output.polygon_updates() {
        assert!(
            key.region_id != MODIFIER_FOOTPRINT_REGION_ID
                && !is_modifier_namespace_id(key.region_id),
            "modifier region {key:?} must never be updated"
        );
        assert!(key.region_id == 0 || key.region_id == 1);
    }
}

#[test]
fn config_params_read_all_six_keys_and_wall_width() {
    let config = config_with(&[
        ("interlocking_beam", ConfigValue::Bool(true)),
        ("interlocking_beam_width", ConfigValue::Float(1.2)),
        ("interlocking_beam_layer_count", ConfigValue::Int(3)),
        ("interlocking_depth", ConfigValue::Int(4)),
        ("interlocking_orientation", ConfigValue::Float(45.0)),
        ("interlocking_boundary_avoidance", ConfigValue::Int(1)),
        ("line_width", ConfigValue::Float(0.5)),
        ("outer_wall_line_width", ConfigValue::Float(0.6)),
    ]);
    let params = params_from_config(&config);
    assert!(params.interlocking_beam);
    assert_eq!(params.beam_width_mm, 1.2);
    assert_eq!(params.beam_layer_count, 3);
    assert_eq!(params.depth, 4);
    assert_eq!(params.orientation_deg, 45.0);
    assert_eq!(params.boundary_avoidance, 1);
    assert_eq!(params.flow_width_units, slicer_ir::mm_to_units(0.6));

    let auto = config_with(&[("line_width", ConfigValue::Float(0.5))]);
    assert_eq!(
        params_from_config(&auto).flow_width_units,
        slicer_ir::mm_to_units(0.5),
        "outer_wall_line_width=0 auto sentinel falls through to line_width"
    );
}
