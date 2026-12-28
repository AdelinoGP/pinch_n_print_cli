#![allow(missing_docs)]

use infill_linker::InfillLinker;
use slicer_core::flow::line_width_to_spacing;
use slicer_ir::{
    ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, InfillRegion, Point2, Point3WithWidth,
    Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::{ConfigViewBuilder, PerimeterRegionViewBuilder};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use slicer_sdk::traits::LayerModule;

fn square(x_mm: f32, width_mm: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x_mm, 0.0),
                Point2::from_mm(x_mm + width_mm, 0.0),
                Point2::from_mm(x_mm + width_mm, 10.0),
                Point2::from_mm(x_mm, 10.0),
            ],
        },
        holes: vec![],
    }
}

fn path(x_start_mm: f32, x_end_mm: f32, y_mm: f32, width_mm: f32) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![
            Point3WithWidth {
                x: x_start_mm,
                y: y_mm,
                z: 0.2,
                width: width_mm,
                ..Default::default()
            },
            Point3WithWidth {
                x: x_end_mm,
                y: y_mm,
                z: 0.2,
                width: width_mm,
                ..Default::default()
            },
        ],
        ..extrusion_path3d_base(ExtrusionRole::SparseInfill)
    }
}

fn vertical_path(x_mm: f32, width_mm: f32) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![
            Point3WithWidth {
                x: x_mm,
                y: 0.0,
                z: 0.2,
                width: width_mm,
                ..Default::default()
            },
            Point3WithWidth {
                x: x_mm,
                y: 10.0,
                z: 0.2,
                width: width_mm,
                ..Default::default()
            },
        ],
        ..extrusion_path3d_base(ExtrusionRole::SparseInfill)
    }
}

fn same_xy(point: &Point3WithWidth, expected: (f32, f32)) -> bool {
    (point.x - expected.0).abs() < 1e-3 && (point.y - expected.1).abs() < 1e-3
}

fn contour_stub_lengths(path: &ExtrusionPath3D, input_endpoints: &[(f32, f32)]) -> Vec<f32> {
    let is_input = |point: &Point3WithWidth| {
        input_endpoints
            .iter()
            .any(|expected| same_xy(point, *expected))
    };
    let mut lengths = Vec::new();

    for (start_index, point) in path.points.iter().enumerate() {
        if !is_input(point) {
            continue;
        }
        for direction in [-1_i32, 1_i32] {
            let next_index = start_index as i32 + direction;
            if next_index < 0
                || next_index >= path.points.len() as i32
                || is_input(&path.points[next_index as usize])
            {
                continue;
            }

            let mut index = next_index;
            let mut previous = point;
            let mut length = 0.0;
            while index >= 0
                && index < path.points.len() as i32
                && !is_input(&path.points[index as usize])
            {
                let current = &path.points[index as usize];
                length +=
                    ((previous.x - current.x).powi(2) + (previous.y - current.y).powi(2)).sqrt();
                previous = current;
                index += direction;
            }
            if length > 1e-3 {
                lengths.push(length);
            }
        }
    }

    lengths
}

fn config(line_width: f64, density: f64) -> ConfigView {
    // Packet 06 (AC-3): `infill_density`, `layer_height`, and
    // `infill_anchor_max` are required reads once a region config is present,
    // so every fixture view holds them at manifest-default values
    // (infill-linker.toml [config.schema]): layer_height 0.2 mm,
    // infill_anchor_max 20.0 mm absolute. `infill_overlap` and `line_width`
    // are the keys read on the module-config path, also at defaults.
    ConfigViewBuilder::new()
        .float("line_width", line_width)
        .float("sparse_infill_density", density * 100.0)
        .float("layer_height", 0.2)
        .float("infill_overlap", 0.45)
        .float_or_percent("infill_anchor_max", 20.0, false)
        .int("fill_multiline", 1)
        .build()
}

fn config_with_anchor(
    line_width: f64,
    density: f64,
    anchor_length: f64,
    anchor_max: f64,
) -> ConfigView {
    ConfigViewBuilder::new()
        .float("line_width", line_width)
        .float("sparse_infill_density", density * 100.0)
        .float("layer_height", 0.2)
        .float("infill_overlap", 0.45)
        .float("infill_anchor", anchor_length)
        .float("infill_anchor_max", anchor_max)
        .int("fill_multiline", 1)
        .build()
}

fn view(
    region_id: u64,
    area: ExPolygon,
    wall_source_region_id: Option<u64>,
    tool_index: u32,
    line_width: f64,
    density: f64,
) -> slicer_sdk::views::PerimeterRegionView {
    let mut view = PerimeterRegionViewBuilder::new()
        .object_id("object")
        .region_id(region_id)
        // Both the union (`infill_areas`) and the host's per-role partition are
        // populated, so these cross-region tests exercise the per-role boundary
        // lookup (`RoleBoundaries::for_role`) rather than the unpartitioned
        // fallback. All fixture paths are `SparseInfill`.
        .add_infill_area(area.clone())
        .sparse_infill_area(vec![area])
        .wall_source_region_id(wall_source_region_id)
        .tool_index(tool_index)
        .build();
    view.set_config(config(line_width, density));
    view
}

fn solid_view_with_anchor(
    region_id: u64,
    area: ExPolygon,
    wall_source_region_id: Option<u64>,
    tool_index: u32,
    line_width: f64,
    density: f64,
    anchor_length: f64,
    anchor_max: f64,
) -> slicer_sdk::views::PerimeterRegionView {
    let mut view = PerimeterRegionViewBuilder::new()
        .object_id("object")
        .region_id(region_id)
        .add_infill_area(area.clone())
        .sparse_infill_area(vec![area.clone()])
        .top_solid_fill(vec![area])
        .wall_source_region_id(wall_source_region_id)
        .tool_index(tool_index)
        .build();
    view.set_config(config_with_anchor(
        line_width,
        density,
        anchor_length,
        anchor_max,
    ));
    view
}

fn run(
    prior: &[InfillRegion],
    views: &[slicer_sdk::views::PerimeterRegionView],
) -> InfillOutputBuilder {
    let module_config = config(0.4, 0.2);
    run_with_config(prior, views, &module_config)
}

fn run_with_config(
    prior: &[InfillRegion],
    views: &[slicer_sdk::views::PerimeterRegionView],
    module_config: &ConfigView,
) -> InfillOutputBuilder {
    let module = InfillLinker::from_config(&module_config).unwrap();
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill_postprocess(0, views, prior, &mut output, &module_config)
        .unwrap();
    output
}

fn sparse_region(region_id: u64, paths: Vec<ExtrusionPath3D>) -> InfillRegion {
    // exhaustive: this fixture explicitly sets every InfillRegion field used by orchestration.
    InfillRegion {
        object_id: "object".to_string(),
        region_id,
        variant_chain: Vec::new(),
        sparse_infill: paths,
        solid_infill: vec![],
        ironing: vec![],
        internal_bridge_infill: Vec::new(),
        narrow_internal_solid_fill: Vec::new(),
    }
}

fn bridge_path(x_start_mm: f32, x_end_mm: f32, y_mm: f32, width_mm: f32) -> ExtrusionPath3D {
    let mut made = path(x_start_mm, x_end_mm, y_mm, width_mm);
    made.role = ExtrusionRole::BridgeInfill;
    made
}

fn bridge_region(region_id: u64, bridge: Vec<ExtrusionPath3D>) -> InfillRegion {
    // exhaustive: this fixture explicitly sets every InfillRegion field used by orchestration.
    InfillRegion {
        object_id: "object".to_string(),
        region_id,
        variant_chain: Vec::new(),
        sparse_infill: vec![],
        solid_infill: bridge,
        ironing: vec![],
        internal_bridge_infill: Vec::new(),
        narrow_internal_solid_fill: Vec::new(),
    }
}

fn bridge_view(region_id: u64, area: ExPolygon) -> slicer_sdk::views::PerimeterRegionView {
    let mut made = PerimeterRegionViewBuilder::new()
        .object_id("object")
        .region_id(region_id)
        .add_infill_area(area.clone())
        .bridge_areas(vec![area])
        .wall_source_region_id(None)
        .tool_index(0)
        .build();
    made.set_config(config(0.4, 0.2));
    made
}

#[test]
fn solid_bucket_short_bridge_paths_survive_the_linker() {
    // L45 benchy regression: the cabin-roof bridge bucket is one 9.45 mm scan
    // plus 35 degenerate stubs. The stubs legitimately cull, but the long scan
    // must survive `Layer::InfillPostProcess` as bridge extrusion — today the
    // zero-width sliver polygons the bridge detector emits collapse the linker
    // offset boundary and the scan below goes RED.
    //
    // Canonical `Fill::connect_infill`
    // (`src/libslic3r/Fill/FillBase.cpp`) routes the survivor along the bridge
    // contour instead of deleting it: the emitted paths stay non-empty.
    let area = square(0.0, 10.0);
    let mut bridge = vec![bridge_path(0.275, 9.725, 5.0, 0.45)];
    for index in 0..35 {
        bridge.push(bridge_path(0.0, 0.02, 0.1 * index as f32, 0.45));
    }
    let prior = vec![bridge_region(1, bridge)];
    let views = vec![bridge_view(1, area)];

    let output = run(&prior, &views);
    let kept: Vec<&ExtrusionPath3D> = output
        .solid_paths()
        .iter()
        .filter(|path| path.role == ExtrusionRole::BridgeInfill)
        .collect();

    assert!(
        !kept.is_empty(),
        "the 9.45 mm bridge scan must survive the linker; solid bucket is empty"
    );
    let longest = kept
        .iter()
        .map(|path| {
            path.points
                .windows(2)
                .map(|pair| {
                    ((pair[1].x - pair[0].x).powi(2) + (pair[1].y - pair[0].y).powi(2)).sqrt()
                })
                .sum::<f32>()
        })
        .fold(0.0_f32, f32::max);
    assert!(
        longest >= 9.0,
        "surviving bridge extrusion must keep the long scan, got longest {longest:.2} mm"
    );
}

#[test]
fn solid_bucket_keeps_outer_only_corner_scan_line() {
    // A 45-degree outer-only corner scan line is ~0.35 mm long. Canonical
    // `remove_short_polylines` filters at 0.8 * flow spacing
    // (0.8 * line_width_to_spacing(0.45, 0.2) = 0.3257 mm), so the line
    // survives; using raw line_width (0.8 * 0.45 = 0.36 mm) drops it and
    // leaves the perpendicular corner triangle unprinted.
    let area = square(0.0, 10.0);
    let corner_line = ExtrusionPath3D {
        points: vec![
            Point3WithWidth {
                x: 9.705,
                y: 9.95,
                z: 0.2,
                width: 0.45,
                ..Default::default()
            },
            Point3WithWidth {
                x: 9.95,
                y: 9.705,
                z: 0.2,
                width: 0.45,
                ..Default::default()
            },
        ],
        ..extrusion_path3d_base(ExtrusionRole::TopSolidInfill)
    };
    let line_length = ((0.245_f64).powi(2) + (0.245_f64).powi(2)).sqrt() as f32;
    assert!(
        line_length > 0.8 * line_width_to_spacing(0.45, 0.2).unwrap(),
        "fixture guard: line is above the flow-spacing short threshold"
    );
    assert!(
        line_length < 0.8 * 0.45,
        "fixture guard: line is below the raw-width short threshold"
    );
    // exhaustive: this fixture explicitly sets every InfillRegion field used by orchestration.
    let prior = vec![InfillRegion {
        object_id: "object".to_string(),
        region_id: 1,
        variant_chain: Vec::new(),
        sparse_infill: vec![],
        solid_infill: vec![corner_line],
        ironing: vec![],
        internal_bridge_infill: Vec::new(),
        narrow_internal_solid_fill: Vec::new(),
    }];
    let views = vec![solid_view_with_anchor(
        1, area, None, 0, 0.45, 0.2, 4.0, 20.0,
    )];
    let module_config = config(0.45, 0.2);

    let output = run_with_config(&prior, &views, &module_config);
    let kept: Vec<&ExtrusionPath3D> = output
        .solid_paths()
        .iter()
        .filter(|path| path.role == ExtrusionRole::TopSolidInfill)
        .collect();
    assert_eq!(
        kept.len(),
        1,
        "outer-only corner scan line must survive the solid-bucket linker"
    );
    let kept_length: f32 = kept[0]
        .points
        .windows(2)
        .map(|pair| ((pair[1].x - pair[0].x).powi(2) + (pair[1].y - pair[0].y).powi(2)).sqrt())
        .sum();
    assert!(
        (kept_length - line_length).abs() <= 0.002,
        "corner line must keep its full length {line_length:.4} mm, got {kept_length:.4} mm"
    );
}

#[test]
fn solid_bucket_ribbon_bridge_boundary_keeps_long_scan() {
    // L45 benchy production regression: bridge_areas[8] is a 0.0175 mm-wide
    // ribbon (two near-coincident rails ~175 units apart, joined at shared
    // cap vertices): a closing run walks out along one rail and returns on
    // the other, so the ring is a genuine zero-area needle, not a degenerate
    // quad. The linker's -0.0225 mm overlap inset erases the ribbon (the
    // inset is wider than the ribbon), and the 9.45 mm scan the band
    // contains clips away to nothing. Canonical never lets the link stage
    // delete a fill the emitter produced (`Fill::connect_infill` in
    // `src/libslic3r/Fill/FillBase.cpp` routes survivors along the contour).
    //
    // The ribbon below is the minimal faithful analogue: length 9.45 mm at
    // the production y (-5.586 mm), width 0.0175 mm, closed at shared cap
    // vertices exactly like the production ring. The scan sits 9 units
    // INSIDE the ribbon (production: scan y=-55860, rails at -55982/-55807
    // i.e. 78/53 units away) because `clip_polylines` pre-inflates the clip
    // universe by 1 unit and `Point2::from_mm` rounds to the unit grid.
    let ribbon = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 {
                    x: -164936,
                    y: -55982,
                },
                Point2 {
                    x: -70410,
                    y: -55982,
                },
                Point2 {
                    x: -70410,
                    y: -55807,
                },
                Point2 {
                    x: -164936,
                    y: -55807,
                },
            ],
        },
        holes: vec![],
    };
    let prior = vec![bridge_region(
        1,
        vec![bridge_path(-16.49, -7.04, -5.586, 0.45)],
    )];
    let views = vec![bridge_view(1, ribbon)];

    let output = run(&prior, &views);
    let kept_mm = output
        .solid_paths()
        .iter()
        .filter(|path| path.role == ExtrusionRole::BridgeInfill)
        .map(|path| {
            path.points
                .windows(2)
                .map(|pair| {
                    ((pair[1].x - pair[0].x).powi(2) + (pair[1].y - pair[0].y).powi(2)).sqrt()
                })
                .sum::<f32>()
        })
        .sum::<f32>();

    assert!(
        kept_mm >= 9.0,
        "the 9.45 mm bridge scan must survive the overlap inset, kept {kept_mm:.2} mm"
    );
}

#[test]
fn locked_paths_bypass_linking_and_clipping() {
    let mut first = path(-1.0, 4.0, 4.0, 0.4);
    first.order_lock = Some(7);
    let mut second = path(6.0, 11.0, 4.0, 0.8);
    second.order_lock = Some(7);
    let expected = vec![first.clone(), second.clone()];
    let prior = vec![sparse_region(1, vec![first, second])];
    let views = vec![view(1, square(0.0, 10.0), None, 0, 0.4, 0.2)];

    let output = run(&prior, &views);

    assert_eq!(output.sparse_paths(), expected.as_slice());
}

#[test]
fn locked_swept_footprint_carved_from_untagged_fill() {
    let mut locked = vertical_path(5.0, 0.4);
    locked.order_lock = Some(3);
    let prior = vec![sparse_region(
        1,
        vec![locked.clone(), path(0.0, 10.0, 5.0, 0.4)],
    )];
    let views = vec![view(1, square(0.0, 10.0), None, 0, 0.4, 0.2)];

    let output = run(&prior, &views);

    assert!(output.sparse_paths().contains(&locked));
    assert!(output
        .sparse_paths()
        .iter()
        .filter(|candidate| candidate.order_lock.is_none())
        .flat_map(|candidate| candidate.points.windows(2))
        .all(|segment| {
            let min_x = segment[0].x.min(segment[1].x);
            let max_x = segment[0].x.max(segment[1].x);
            !(min_x < 4.79
                && max_x > 5.21
                && segment[0].y >= 4.79
                && segment[0].y <= 5.21
                && segment[1].y >= 4.79
                && segment[1].y <= 5.21)
        }));
}

#[test]
fn locked_footprint_carved_from_solid_fill_of_same_region() {
    // Cross-role carve (AC-2): the locked sparse path's swept footprint must
    // also be carved out of the solid role's boundary in the same region.
    let mut locked = vertical_path(5.0, 0.4);
    locked.order_lock = Some(3);
    let mut solid_line = path(0.0, 10.0, 5.0, 0.4);
    solid_line.role = ExtrusionRole::TopSolidInfill;
    let mut prior_region = sparse_region(1, vec![locked.clone()]);
    prior_region.solid_infill = vec![solid_line];
    let area = square(0.0, 10.0);
    let mut region_view = PerimeterRegionViewBuilder::new()
        .object_id("object")
        .region_id(1)
        .add_infill_area(area.clone())
        .sparse_infill_area(vec![area.clone()])
        .top_solid_fill(vec![area])
        .wall_source_region_id(None)
        .tool_index(0)
        .build();
    region_view.set_config(config(0.4, 0.2));

    let output = run(&[prior_region], &[region_view]);

    assert_eq!(output.sparse_paths(), &[locked]);
    assert!(
        !output.solid_paths().is_empty(),
        "solid fill outside the carved band must survive"
    );
    assert!(output
        .solid_paths()
        .iter()
        .flat_map(|candidate| candidate.points.windows(2))
        .all(|segment| {
            let min_x = segment[0].x.min(segment[1].x);
            let max_x = segment[0].x.max(segment[1].x);
            !(min_x < 4.79
                && max_x > 5.21
                && segment[0].y >= 4.79
                && segment[0].y <= 5.21
                && segment[1].y >= 4.79
                && segment[1].y <= 5.21)
        }));
}

#[test]
fn locked_path_crossing_fill_domain_not_clipped() {
    let mut locked = path(-2.0, 12.0, 5.0, 0.6);
    locked.order_lock = Some(11);
    let prior = vec![sparse_region(1, vec![locked.clone()])];
    let views = vec![view(1, square(0.0, 10.0), None, 0, 0.4, 0.2)];

    let output = run(&prior, &views);

    assert_eq!(output.sparse_paths(), &[locked]);
}

#[test]
fn all_none_locks_neutrality() {
    let input = path(0.0, 10.0, 5.0, 0.4);
    assert_eq!(input.order_lock, None);
    let prior = vec![sparse_region(1, vec![input.clone()])];
    let views = vec![view(1, square(0.0, 10.0), None, 0, 0.4, 0.2)];

    let output = run(&prior, &views);
    let mut expected = input;
    expected.points[0].x = 0.0999;
    expected.points[1].x = 9.9001;

    assert_eq!(output.sparse_paths(), &[expected]);
    assert_eq!(
        output.sparse_path_origins(),
        &[Some(slicer_sdk::builders::RegionOrigin {
            object_id: "object".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
        })]
    );
}

#[test]
fn wall_sharing_same_config_union_link() {
    let paths_a = (1..=5)
        .map(|index| path(0.0, 10.0, index as f32, 0.4))
        .collect::<Vec<_>>();
    let paths_b = (1..=5)
        .map(|index| path(6.0, 15.0, index as f32, 0.4))
        .collect::<Vec<_>>();
    let prior = vec![sparse_region(1, paths_a), sparse_region(2, paths_b)];
    let views = vec![
        view(1, square(0.0, 10.0), Some(100), 0, 0.4, 0.2),
        view(2, square(5.0, 10.0), Some(100), 0, 0.4, 0.2),
        view(100, square(0.0, 15.0), None, 0, 0.4, 0.2),
    ];
    let output = run(&prior, &views);

    assert!(output
        .sparse_paths()
        .iter()
        .zip(output.sparse_path_origins())
        .any(|(path, origin)| {
            origin
                == &Some(slicer_sdk::builders::RegionOrigin {
                    object_id: "object".to_string(),
                    region_id: 1,
                    variant_chain: Vec::new(),
                })
                && path.points.iter().any(|point| point.x <= 0.1)
                && path.points.iter().any(|point| point.x >= 14.9)
        }));
}

#[test]
fn wall_sharing_diff_config_no_inset_on_shared_arc() {
    let prior = vec![
        sparse_region(1, vec![path(8.0, 10.0, 5.0, 0.4)]),
        sparse_region(2, vec![path(10.0, 12.0, 5.0, 0.8)]),
    ];
    let views = vec![
        view(1, square(0.0, 10.0), Some(100), 0, 0.4, 1.0),
        view(2, square(10.0, 10.0), Some(100), 0, 0.8, 1.0),
        view(100, square(0.0, 20.0), None, 0, 0.4, 0.2),
    ];
    let output = run(&prior, &views);

    for (path, origin) in output
        .sparse_paths()
        .iter()
        .zip(output.sparse_path_origins())
    {
        let min_x = path
            .points
            .iter()
            .map(|point| point.x)
            .fold(f32::INFINITY, f32::min);
        let max_x = path
            .points
            .iter()
            .map(|point| point.x)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(!(min_x < 9.9 && max_x > 10.1));
        match origin.as_ref().map(|origin| origin.region_id) {
            Some(1) => assert!(max_x >= 10.0 - 0.5 * 0.4),
            Some(2) => assert!(min_x <= 10.0 + 0.5 * 0.8),
            other => panic!("unexpected origin: {other:?}"),
        }
    }
}

#[test]
fn walls_separated_regions_never_connected() {
    let prior = vec![
        sparse_region(1, vec![path(8.0, 10.0, 5.0, 0.4)]),
        sparse_region(2, vec![path(10.0, 12.0, 5.0, 0.4)]),
    ];
    let views = vec![
        view(1, square(0.0, 10.0), None, 0, 0.4, 1.0),
        view(2, square(10.0, 10.0), None, 0, 0.4, 1.0),
    ];
    let output = run(&prior, &views);

    assert_eq!(output.sparse_paths().len(), 2);
    assert!(output.sparse_paths().iter().all(|path| {
        let min_x = path
            .points
            .iter()
            .map(|point| point.x)
            .fold(f32::INFINITY, f32::min);
        let max_x = path
            .points
            .iter()
            .map(|point| point.x)
            .fold(f32::NEG_INFINITY, f32::max);
        !(min_x < 9.9 && max_x > 10.1)
    }));
}

#[test]
fn different_tool_never_connected() {
    let prior = vec![
        sparse_region(1, vec![path(8.0, 10.0, 5.0, 0.4)]),
        sparse_region(2, vec![path(10.0, 12.0, 5.0, 0.4)]),
    ];
    let views = vec![
        view(1, square(0.0, 10.0), Some(100), 0, 0.4, 1.0),
        view(2, square(10.0, 10.0), Some(100), 1, 0.4, 1.0),
        view(100, square(0.0, 20.0), None, 0, 0.4, 0.2),
    ];
    let output = run(&prior, &views);

    assert_eq!(output.sparse_paths().len(), 2);
    assert!(output
        .sparse_path_origins()
        .iter()
        .all(|origin| origin.is_some()));
}

#[test]
fn solid_bucket_forces_unlimited_anchor_while_sparse_obeys_the_key() {
    let sparse = vec![path(0.0, 10.0, 2.0, 0.4), path(0.0, 10.0, 8.0, 0.4)];
    let mut solid_a = path(0.0, 10.0, 2.0, 0.4);
    solid_a.role = ExtrusionRole::TopSolidInfill;
    let mut solid_b = path(0.0, 10.0, 8.0, 0.4);
    solid_b.role = ExtrusionRole::TopSolidInfill;

    let prior = vec![
        // exhaustive: this fixture explicitly sets every InfillRegion field used by orchestration.
        InfillRegion {
            object_id: "object".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
            sparse_infill: sparse,
            solid_infill: vec![solid_a, solid_b],
            ironing: vec![],
            internal_bridge_infill: Vec::new(),
            narrow_internal_solid_fill: Vec::new(),
        },
    ];
    let views = vec![solid_view_with_anchor(
        1,
        square(0.0, 10.0),
        None,
        0,
        0.4,
        0.2,
        2.0,
        1.0,
    )];
    let module_config = config_with_anchor(0.4, 0.2, 2.0, 1.0);
    let output = run_with_config(&prior, &views, &module_config);

    assert_eq!(
        output.sparse_paths().len(),
        2,
        "the sparse bucket must obey the one-millimetre anchor maximum"
    );
    assert_eq!(
        output.solid_paths().len(),
        1,
        "solid paths must retain unlimited whole-arc linking"
    );
}

#[test]
fn absent_anchor_keys_fall_back_to_four_hundred_percent_of_flow_spacing() {
    let base = line_width_to_spacing(0.4, 0.2).unwrap();
    let prior = vec![sparse_region(
        1,
        vec![vertical_path(1.0, 0.4), vertical_path(29.0, 0.4)],
    )];
    let views = vec![view(1, square(0.0, 30.0), None, 0, 0.4, 0.2)];

    let sparse = run(&prior, &views);
    let dense_config = config(0.4, 0.8);
    let dense = run_with_config(&prior, &views, &dense_config);

    let input_endpoints = [(1.0, 0.0999), (1.0, 9.9001), (29.0, 0.0999), (29.0, 9.9001)];
    let mut sparse_anchor_lengths = sparse
        .sparse_paths()
        .iter()
        .flat_map(|path| contour_stub_lengths(path, &input_endpoints))
        .collect::<Vec<_>>();
    let mut dense_anchor_lengths = dense
        .sparse_paths()
        .iter()
        .flat_map(|path| contour_stub_lengths(path, &input_endpoints))
        .collect::<Vec<_>>();
    sparse_anchor_lengths.sort_by(f32::total_cmp);
    dense_anchor_lengths.sort_by(f32::total_cmp);

    let expected_anchor_length = 4.0 * base;
    assert!((expected_anchor_length - 1.4283185).abs() < 1e-4);
    let anchor_length = *sparse_anchor_lengths
        .first()
        .expect("fallback anchor must emit a contour stub");
    assert!((anchor_length - 1.4283185).abs() < 1e-4);
    assert_eq!(
        sparse_anchor_lengths, dense_anchor_lengths,
        "sparse_infill_density alone must not change the fallback anchor length"
    );
}

#[test]
fn cross_tool_paths_not_compatible_in_orchestrate() {
    // ADR-0058: the per-path authored `tool_index` is a region-compatibility
    // axis in `paths_compatible`. This is a DIFFERENT axis from the
    // region-level `RegionRecord.tool_index` covered by
    // `different_tool_never_connected`: here both regions share region tool 0
    // and differ only in the authored tool carried by their paths.
    //
    // Observable: two wall-sharing regions that are compatible are linked as a
    // union group against the union boundary, so their paths run all the way to
    // the shared wall at x = 10 (and can chain into one spanning path). When
    // `paths_compatible` rejects them, each region is linked against its own
    // inset boundary instead, so region 1's paths stop short of x = 10.
    struct Linked {
        spans_both_regions: bool,
        max_x_of_first_region_paths: f32,
    }

    fn link_with_path_tools(first_tool: Option<u32>, second_tool: Option<u32>) -> Linked {
        let paths_a = (1..=5)
            .map(|index| {
                let mut path = path(0.0, 10.0, index as f32, 0.4);
                path.tool_index = first_tool;
                path
            })
            .collect::<Vec<_>>();
        let paths_b = (1..=5)
            .map(|index| {
                let mut path = path(6.0, 15.0, index as f32, 0.4);
                path.tool_index = second_tool;
                path
            })
            .collect::<Vec<_>>();
        let prior = vec![sparse_region(1, paths_a), sparse_region(2, paths_b)];
        let views = vec![
            view(1, square(0.0, 10.0), Some(100), 0, 0.4, 0.2),
            view(2, square(5.0, 10.0), Some(100), 0, 0.4, 0.2),
            view(100, square(0.0, 15.0), None, 0, 0.4, 0.2),
        ];
        let output = run(&prior, &views);

        let spans_both_regions = output.sparse_paths().iter().any(|path| {
            path.points.iter().any(|point| point.x <= 0.1)
                && path.points.iter().any(|point| point.x >= 14.9)
        });
        let max_x_of_first_region_paths = output
            .sparse_paths()
            .iter()
            .filter(|path| path.tool_index == first_tool)
            .flat_map(|path| path.points.iter())
            .map(|point| point.x)
            .fold(f32::NEG_INFINITY, f32::max);
        Linked {
            spans_both_regions,
            max_x_of_first_region_paths,
        }
    }

    // Control: identical geometry with a shared authored tool IS compatible, so
    // the regions union-link across the shared wall.
    let same_tool = link_with_path_tools(Some(0), Some(0));
    assert!(
        same_tool.spans_both_regions,
        "control: same-tool wall-sharing regions must union-link into one spanning path"
    );
    assert!(
        same_tool.max_x_of_first_region_paths >= 9.99,
        "control: union linking must run region 1's paths up to the shared wall, got {}",
        same_tool.max_x_of_first_region_paths
    );

    // Same geometry, differing authored tools: incompatible, so each region is
    // linked on its own inset boundary and nothing spans the shared wall.
    let cross_tool = link_with_path_tools(Some(0), Some(1));
    assert!(
        !cross_tool.spans_both_regions,
        "differing per-path tool_index must prevent cross-region union linking"
    );
    assert!(
        cross_tool.max_x_of_first_region_paths <= 9.95,
        "incompatible regions must be linked on their own inset boundary, got {}",
        cross_tool.max_x_of_first_region_paths
    );
}

/// Length of `role` paths lying outside `boundary` grown by 0.05 mm.
fn length_outside_mm(ps: &[ExtrusionPath3D], role: &ExtrusionRole, boundary: &[ExPolygon]) -> f64 {
    use slicer_core::polygon_ops::{clip_polylines, offset, OffsetJoinType};
    let len = |pl: &[Point2]| -> f64 {
        pl.windows(2)
            .map(|w| ((w[1].x - w[0].x) as f64).hypot((w[1].y - w[0].y) as f64) / 1e4)
            .sum()
    };
    let grown = offset(boundary, 0.05, OffsetJoinType::Miter, 0.0);
    ps.iter()
        .filter(|p| &p.role == role)
        .map(|p| {
            let pl: Vec<Point2> = p.points.iter().map(|q| Point2::from_mm(q.x, q.y)).collect();
            let inside: f64 = clip_polylines(&[pl.clone()], &grown)
                .iter()
                .map(|c| len(c))
                .sum();
            len(&pl) - inside
        })
        .sum()
}

/// Regression (benchy z=8.0 internal bridge): internal-bridge lines must be
/// linked inside the bridge partition, never along the whole fill area.
/// Canonical `Fill.cpp::group_fills` gives `erInternalBridgeInfill` its own
/// surface fill, so its connectors stay within that surface. Without an
/// `InternalBridgeInfill` arm the linker fell back to the union boundary and
/// routed connectors along the curved outer edge, through the sparse area.
/// The curved, densely-vertexed edges are load-bearing: the connector walks
/// ring vertices, and a straight-edged boundary never detours.
#[test]
fn internal_bridge_paths_stay_in_bridge_partition() {
    use slicer_core::polygon_ops::difference;
    let bow = |t: f32| (std::f32::consts::PI * t).sin();
    let (x0, y0, x1, y1) = (-1.0f32, -1.0f32, 21.0f32, 11.0f32);
    let mut pts = Vec::new();
    for i in 0..220 {
        let t = i as f32 / 220.0;
        pts.push(Point2::from_mm(x0 + (x1 - x0) * t, y0 - bow(t)));
    }
    for i in 0..120 {
        pts.push(Point2::from_mm(x1, y0 + (y1 - y0) * i as f32 / 120.0));
    }
    for i in 0..220 {
        let t = i as f32 / 220.0;
        pts.push(Point2::from_mm(x1 - (x1 - x0) * t, y1 + bow(t)));
    }
    for i in 0..120 {
        pts.push(Point2::from_mm(x0, y1 - (y1 - y0) * i as f32 / 120.0));
    }
    let inset = ExPolygon {
        contour: Polygon { points: pts },
        holes: vec![],
    };
    let bridge = vec![square(0.0, 10.0)];
    let mut view = PerimeterRegionViewBuilder::new()
        .object_id("0")
        .region_id(0)
        .add_infill_area(inset.clone())
        .sparse_infill_area(difference(&[inset], &bridge))
        .bridge_areas(bridge.clone())
        .wall_source_region_id(None)
        .tool_index(0)
        .build();
    view.set_config(
        // Packet 06 (AC-3): `sparse_infill_density`, `layer_height`, and
        // `infill_anchor_max` are required reads once a region config is
        // present; this fixture also needs the module-config path's
        // `line_width` and `infill_overlap`, all at manifest defaults — the
        // same baseline `config()` holds, keyed to this fixture's 0.45 width.
        ConfigViewBuilder::new()
            .float("line_width", 0.45)
            .float("sparse_infill_density", 20.0)
            .float("layer_height", 0.2)
            .float("infill_overlap", 0.45)
            .float_or_percent("infill_anchor_max", 20.0, false)
            .int("fill_multiline", 1)
            .build(),
    );
    // 45° internal-bridge scan lines clipped to the 10×10 bridge, 0.5 mm apart.
    let mut lines = Vec::new();
    let mut c = -10.0f32;
    while c < 10.0 {
        let (lo, hi) = ((-c).max(0.0), (10.0 - c).min(10.0));
        if hi - lo > 0.3 {
            let pt = |x: f32| Point3WithWidth {
                x,
                y: x + c,
                z: 0.2,
                width: 0.45,
                flow_factor: 1.0,
                ..Default::default()
            };
            lines.push(ExtrusionPath3D {
                points: vec![pt(lo), pt(hi)],
                ..extrusion_path3d_base(ExtrusionRole::InternalBridgeInfill)
            });
        }
        c += 0.5 * std::f32::consts::SQRT_2;
    }
    // exhaustive: every InfillRegion field is part of the fixture.
    let prior = vec![InfillRegion {
        object_id: "0".to_string(),
        region_id: 0,
        variant_chain: Vec::new(),
        sparse_infill: vec![],
        solid_infill: lines,
        ironing: vec![],
        internal_bridge_infill: vec![],
        narrow_internal_solid_fill: Vec::new(),
    }];
    let mut out = InfillOutputBuilder::new();
    infill_linker::orchestrate::orchestrate_infill(&prior, &[view], 0.45, 0.4, &mut out)
        .expect("linker must not fail");
    let outside = length_outside_mm(
        out.solid_paths(),
        &ExtrusionRole::InternalBridgeInfill,
        &bridge,
    );
    assert!(
        outside < 0.05,
        "{outside:.2} mm of InternalBridgeInfill linked outside the bridge partition"
    );
}

fn multiline_view(
    region_id: u64,
    area: ExPolygon,
    fill_multiline: i64,
) -> slicer_sdk::views::PerimeterRegionView {
    let mut view = PerimeterRegionViewBuilder::new()
        .object_id("object")
        .region_id(region_id)
        .add_infill_area(area.clone())
        .sparse_infill_area(vec![area.clone()])
        .top_solid_fill(vec![area])
        .wall_source_region_id(None)
        .tool_index(0)
        .build();
    let cfg = ConfigViewBuilder::new()
        .float("line_width", 0.45)
        .float("sparse_infill_density", 20.0)
        .float("layer_height", 0.2)
        .float("infill_overlap", 0.45)
        .float_or_percent("infill_anchor_max", 20.0, false)
        .int("fill_multiline", fill_multiline)
        .build();
    view.set_config(cfg);
    view
}

fn bottom_segment(x_mm: f32, role: ExtrusionRole) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![
            Point3WithWidth {
                x: x_mm,
                y: 0.0,
                z: 0.2,
                width: 0.45,
                ..Default::default()
            },
            Point3WithWidth {
                x: x_mm,
                // 4 mm keeps every top endpoint closer to the bottom edge than
                // to the right edge, so the port's nearest-edge projection
                // anchors both ends of each segment to the bottom edge.
                y: 4.0,
                z: 0.2,
                width: 0.45,
                ..Default::default()
            },
        ],
        ..extrusion_path3d_base(role)
    }
}

fn orchestrate_bottom_pair(x1_mm: f32, x2_mm: f32, fill_multiline: i64, solid: bool) -> usize {
    let role = if solid {
        ExtrusionRole::TopSolidInfill
    } else {
        ExtrusionRole::SparseInfill
    };
    let paths = vec![
        bottom_segment(x1_mm, role.clone()),
        bottom_segment(x2_mm, role),
    ];
    let prior = vec![if solid {
        // exhaustive: this fixture explicitly sets every InfillRegion field used by orchestration.
        InfillRegion {
            object_id: "object".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
            sparse_infill: vec![],
            solid_infill: paths,
            ironing: vec![],
            internal_bridge_infill: Vec::new(),
            narrow_internal_solid_fill: Vec::new(),
        }
    } else {
        sparse_region(1, paths)
    }];
    let views = vec![multiline_view(1, square(0.0, 20.0), fill_multiline)];
    let module_config = config(0.45, 0.2);
    let output = run_with_config(&prior, &views, &module_config);
    if solid {
        output.solid_paths().len()
    } else {
        output.sparse_paths().len()
    }
}

/// AC-8: derived threshold through `orchestrate_infill`. `fill_multiline = 1`
/// derives `0.0` (canonical's `multiline > 1` guard), so the 0.3 mm sub-`s` arc
/// still connects; `fill_multiline = 2` derives `2 * anchor_base_mm` and skips
/// the 0.6 mm and 0.3 mm arcs while the 0.85 mm arc connects.
#[test]
fn ac8_orchestrated_multiline_threshold_cases() {
    assert_eq!(
        orchestrate_bottom_pair(15.0, 15.3, 1, false),
        1,
        "N = 1 keeps a 0.3 mm sub-s arc"
    );
    assert_eq!(
        orchestrate_bottom_pair(5.0, 5.6, 2, false),
        2,
        "N = 2 skips a 0.6 mm arc"
    );
    assert_eq!(
        orchestrate_bottom_pair(15.0, 15.3, 2, false),
        2,
        "N = 2 skips a 0.3 mm arc"
    );
    assert_eq!(
        orchestrate_bottom_pair(10.0, 10.85, 2, false),
        1,
        "N = 2 connects a 0.85 mm arc"
    );
}

/// AC-8: the solid bucket keeps the threshold at `0.0` and ignores N.
#[test]
fn ac8_orchestrated_solid_bucket_ignores_multiline() {
    assert_eq!(orchestrate_bottom_pair(5.0, 5.6, 2, true), 1);
    assert_eq!(orchestrate_bottom_pair(10.0, 10.85, 2, true), 1);
    assert_eq!(orchestrate_bottom_pair(15.0, 15.3, 2, true), 1);
}
