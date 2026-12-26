//! TDD tests for the traditional-support renderer wiring of canonical
//! `LoopInterfaceProcessor::generate` (`Support/SupportCommon.cpp`) behind
//! `support_interface_loop_pattern`.

#![allow(missing_docs)]

use std::sync::Arc;

use slicer_core::polygon_ops::{offset_polylines, OffsetJoinType};
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, SupportPlanIR,
    SupportPlanRole, SupportPlanRoleRegion, UNITS_PER_MM,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use traditional_support::TraditionalSupport;

const FIXTURE_Z_MM: f32 = 0.3;
const INTERFACE_WIDTH_MM: f32 = 0.4;
const CIRCLE_RADIUS_MM: f32 = 0.6;

fn loop_config_pairs(loop_pattern: Option<bool>) -> Vec<(&'static str, ConfigValue)> {
    let mut pairs = vec![
        ("enable_support", ConfigValue::Bool(true)),
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        ("support_angle", ConfigValue::Float(0.0)),
        ("support_speed", ConfigValue::Float(50.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
        ("support_style", ConfigValue::String("default".to_string())),
    ];
    if let Some(value) = loop_pattern {
        pairs.push(("support_interface_loop_pattern", ConfigValue::Bool(value)));
    }
    pairs
}

fn loop_config(loop_pattern: bool) -> ConfigView {
    config_with(&loop_config_pairs(Some(loop_pattern)))
}

fn fixture_region_polygon() -> ExPolygon {
    // 20 x 20 mm island at [-0.2, 19.8]^2, so the -0.5*w inset domain is
    // [0.0, 19.6]^2 exactly.
    square_polygon(9.8, 9.8, 20.0)
}

fn fixture_region() -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .z(FIXTURE_Z_MM)
        .add_polygon(fixture_region_polygon())
        .build()
}

fn plan_with_role(family: &str, role: SupportPlanRole) -> PaintRegionLayerView {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: 0,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: family.into(),
        roles: vec![SupportPlanRoleRegion {
            role,
            regions: vec![fixture_region_polygon()],
        }],
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index: 0,
        // On-grid at the region's own 0.3 mm plane.
        anchor_z: slicer_ir::mm_to_units(FIXTURE_Z_MM),
        skeleton: None,
        capabilities: if role == SupportPlanRole::TopInterface {
            vec!["support-top-contact".into()]
        } else {
            vec![]
        },
        provenance: vec!["test".into()],
        decline_reason: None,
        variant_chain: Vec::new(),
    };
    PaintRegionLayerView::new(0).with_support_plan(Arc::new(SupportPlanIR {
        entries: vec![entry],
        ..Default::default()
    }))
}

fn run_with_config(
    config: &ConfigView,
    family: &str,
    role: SupportPlanRole,
) -> Result<SupportOutputBuilder, slicer_sdk::error::ModuleError> {
    let module = TraditionalSupport::from_config(config)?;
    let region = fixture_region();
    let paint = plan_with_role(family, role);
    let mut output = SupportOutputBuilder::new();
    let mut collection = slicer_sdk::LayerCollectionBuilder::new();
    module
        .run_support(0, &[region], &paint, &mut output, &mut collection, config)
        .map(|()| output)
}

fn is_closed_multipoint(path: &ExtrusionPath3D) -> bool {
    path.points.len() > 2
        && path.points.first().map(|p| (p.x, p.y)) == path.points.last().map(|p| (p.x, p.y))
}

fn loop_paths(output: &SupportOutputBuilder) -> Vec<&ExtrusionPath3D> {
    output
        .interface_paths()
        .iter()
        .filter(|(path, is_top)| *is_top && is_closed_multipoint(path))
        .map(|(path, _)| path)
        .collect()
}

fn scan_fill_paths(output: &SupportOutputBuilder) -> Vec<&ExtrusionPath3D> {
    output
        .interface_paths()
        .iter()
        .filter(|(path, is_top)| *is_top && !is_closed_multipoint(path))
        .map(|(path, _)| path)
        .collect()
}

fn point_strictly_inside_expolygons(
    point_mm: (f32, f32),
    polys: &[ExPolygon],
    boundary_tol_units: f64,
) -> bool {
    let px = point_mm.0 as f64 * UNITS_PER_MM;
    let py = point_mm.1 as f64 * UNITS_PER_MM;
    let ring_contains = |ring: &[Point2]| -> bool {
        let n = ring.len();
        let mut inside = false;
        for i in 0..n {
            let a = ring[i];
            let b = ring[(i + 1) % n];
            let ax = a.x as f64;
            let ay = a.y as f64;
            let bx = b.x as f64;
            let by = b.y as f64;
            if (ay > py) != (by > py) {
                let x_int = ax + (py - ay) * (bx - ax) / (by - ay);
                if px < x_int {
                    inside = !inside;
                }
            }
        }
        inside
    };
    polys.iter().any(|expoly| {
        let on_boundary = |ring: &[Point2]| -> bool {
            let n = ring.len();
            (0..n).any(|i| {
                let a = ring[i];
                let b = ring[(i + 1) % n];
                let ax = a.x as f64;
                let ay = a.y as f64;
                let bx = b.x as f64;
                let by = b.y as f64;
                let dx = bx - ax;
                let dy = by - ay;
                let cross = (px - ax) * dy - (py - ay) * dx;
                let seg_len = dx.hypot(dy).max(1.0);
                cross.abs() <= boundary_tol_units * seg_len
                    && px >= ax.min(bx) - boundary_tol_units
                    && px <= ax.max(bx) + boundary_tol_units
                    && py >= ay.min(by) - boundary_tol_units
                    && py <= ay.max(by) + boundary_tol_units
            })
        };
        if on_boundary(&expoly.contour.points)
            || expoly.holes.iter().any(|hole| on_boundary(&hole.points))
        {
            return false;
        }
        if !ring_contains(&expoly.contour.points) {
            return false;
        }
        !expoly.holes.iter().any(|hole| ring_contains(&hole.points))
    })
}

#[test]
fn loop_pattern_key_is_declared_and_required() {
    let manifest_text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("traditional-support.toml"),
    )
    .expect("traditional-support.toml readable");
    assert!(
        manifest_text.contains(
            "This covers the top contact layer of the supports with loops. It is disabled by default."
        ),
        "manifest must carry canonical PrintConfig.cpp tooltip verbatim in a comment"
    );
    let manifest: toml::Value = manifest_text.parse().expect("manifest parses as TOML");
    let entry = manifest
        .get("config")
        .and_then(|config| config.get("schema"))
        .and_then(|schema| schema.get("support_interface_loop_pattern"))
        .expect("support_interface_loop_pattern schema table must be declared");
    assert_eq!(
        entry.get("type").and_then(toml::Value::as_str),
        Some("bool")
    );
    assert_eq!(
        entry.get("default").and_then(toml::Value::as_bool),
        Some(false)
    );
    assert_eq!(
        entry.get("display").and_then(toml::Value::as_str),
        Some("Loop Pattern Interface")
    );
    assert_eq!(
        entry.get("group").and_then(toml::Value::as_str),
        Some("Support")
    );

    // `from_config` reads the key with `require_bool`: a bound ConfigView
    // without it is a contract violation, not a silent false.
    let missing = config_with(&loop_config_pairs(None));
    assert!(
        TraditionalSupport::from_config(&missing).is_err(),
        "from_config must fail closed when support_interface_loop_pattern is absent"
    );
    let present_false = loop_config(false);
    assert!(TraditionalSupport::from_config(&present_false).is_ok());
    let present_true = loop_config(true);
    assert!(TraditionalSupport::from_config(&present_true).is_ok());
}

#[test]
fn loops_trim_the_interface_fill() {
    let config_false = loop_config(false);
    let config_true = loop_config(true);
    let output_false =
        run_with_config(&config_false, "traditional", SupportPlanRole::TopInterface).unwrap();
    let output_true =
        run_with_config(&config_true, "traditional", SupportPlanRole::TopInterface).unwrap();

    assert!(
        loop_paths(&output_false).is_empty(),
        "key false must not emit contact loops"
    );
    let loops = loop_paths(&output_true);
    assert!(
        !loops.is_empty(),
        "key true must emit at least one closed contact loop"
    );
    for path in &loops {
        assert_eq!(path.role, ExtrusionRole::SupportInterface);
        assert_eq!(
            path.points.first().map(|p| (p.x, p.y)),
            path.points.last().map(|p| (p.x, p.y))
        );
    }

    let scan_false = scan_fill_paths(&output_false);
    let scan_true = scan_fill_paths(&output_true);
    assert!(!scan_false.is_empty());
    assert!(!scan_true.is_empty());

    let loop_lines: Vec<Vec<Point2>> = loops
        .iter()
        .map(|path| {
            path.points
                .iter()
                .map(|point| Point2::from_mm(point.x, point.y))
                .collect()
        })
        .collect();
    let trim = offset_polylines(&loop_lines, CIRCLE_RADIUS_MM * 1.1, OffsetJoinType::Square);
    assert!(!trim.is_empty());
    let mut scan_true_length = 0.0_f64;
    for path in &scan_true {
        for pair in path.points.windows(2) {
            scan_true_length +=
                f64::from(pair[1].x - pair[0].x).hypot(f64::from(pair[1].y - pair[0].y));
        }
        for point in &path.points {
            assert!(
                !point_strictly_inside_expolygons((point.x, point.y), &trim, 2.0),
                "scan-fill vertex ({}, {}) lies strictly inside the loop trim band",
                point.x,
                point.y
            );
        }
    }
    let mut scan_false_length = 0.0_f64;
    for path in &scan_false {
        for pair in path.points.windows(2) {
            scan_false_length +=
                f64::from(pair[1].x - pair[0].x).hypot(f64::from(pair[1].y - pair[0].y));
        }
    }
    // Canonical `offset(loop_lines, 1.1 * r)` is an open-polyline band: it
    // trims scan length and can split boundary lines / leave small hex-bite
    // slivers, so path count is not the invariant (see packet Deviations).
    assert!(
        scan_true_length < 0.9 * scan_false_length
            && scan_true_length > 0.5 * scan_false_length,
        "loop trim must shorten but keep the interior scan fill: true={scan_true_length} false={scan_false_length}"
    );
}

#[test]
fn loops_are_top_interface() {
    let config = loop_config(true);
    let output = run_with_config(&config, "traditional", SupportPlanRole::TopInterface).unwrap();

    let loops = loop_paths(&output);
    assert!(!loops.is_empty(), "top-interface fixture must emit a loop");
    for path in &loops {
        assert_eq!(
            path.role,
            ExtrusionRole::SupportInterface,
            "loop path must be SupportInterface"
        );
        assert_eq!(path.speed_factor, 1.0);
        for point in &path.points {
            assert_eq!(point.width, INTERFACE_WIDTH_MM);
            assert_eq!(point.z, FIXTURE_Z_MM);
        }
    }
    // The builder's stored (path, bool) pair is the observable output: every
    // loop entry sits in interface_paths with is_top_interface == true.
    let stored_loops: Vec<&(ExtrusionPath3D, bool)> = output
        .interface_paths()
        .iter()
        .filter(|(path, _)| is_closed_multipoint(path))
        .collect();
    assert_eq!(stored_loops.len(), loops.len());
    for (path, is_top) in &stored_loops {
        assert!(*is_top, "loop path must carry the top-interface flag");
        assert_eq!(path.role, ExtrusionRole::SupportInterface);
    }
    // No loop path lands on SupportBaseInterface or SupportMaterial.
    for (path, _) in output.interface_paths() {
        assert_ne!(path.role, ExtrusionRole::SupportBaseInterface);
        assert_ne!(path.role, ExtrusionRole::SupportMaterial);
    }
    for path in output.support_paths() {
        assert!(!is_closed_multipoint(path));
    }
    for path in output.raft_paths() {
        assert!(!is_closed_multipoint(path));
    }
}

fn support_entry(
    role: SupportPlanRole,
    anchor_layer_index: u32,
    top_contact: bool,
) -> slicer_ir::SupportPlanEntry {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
    slicer_ir::SupportPlanEntry {
        global_layer_index: anchor_layer_index as i32,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: "traditional".into(),
        roles: vec![SupportPlanRoleRegion {
            role,
            regions: vec![fixture_region_polygon()],
        }],
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index,
        anchor_z: slicer_ir::mm_to_units(FIXTURE_Z_MM),
        skeleton: None,
        capabilities: if top_contact {
            vec!["support-top-contact".into()]
        } else {
            vec![]
        },
        provenance: vec!["test".into()],
        decline_reason: None,
        variant_chain: Vec::new(),
    }
}

#[test]
fn loops_only_on_top_contact_layer() {
    let config = loop_config(true);
    let module = TraditionalSupport::from_config(&config).unwrap();
    // Two layers of the same support column carry the TopInterface roof role;
    // canonical `LoopInterfaceProcessor::generate` runs on the top contact
    // layer only (the highest planned layer of the column), which the planner
    // marks with the `support-top-contact` capability.
    let plan = Arc::new(SupportPlanIR {
        entries: vec![
            support_entry(SupportPlanRole::TopInterface, 0, false),
            support_entry(SupportPlanRole::TopInterface, 1, true),
        ],
        ..Default::default()
    });

    for layer_index in [0u32, 1u32] {
        let region = fixture_region();
        let paint = PaintRegionLayerView::new(layer_index).with_support_plan(plan.clone());
        let mut output = SupportOutputBuilder::new();
        let mut collection = slicer_sdk::LayerCollectionBuilder::new();
        module
            .run_support(
                layer_index,
                &[region],
                &paint,
                &mut output,
                &mut collection,
                &config,
            )
            .unwrap();
        if layer_index == 0 {
            assert!(
                loop_paths(&output).is_empty(),
                "non-contact roof layer must not emit contact loops"
            );
        } else {
            assert!(
                !loop_paths(&output).is_empty(),
                "top contact layer must emit contact loops"
            );
        }
    }
}

#[test]
fn loops_are_top_interface_only() {
    let config = loop_config(true);

    // Control: TopInterface with the same fixture emits a loop.
    let top_output =
        run_with_config(&config, "traditional", SupportPlanRole::TopInterface).unwrap();
    assert!(
        !loop_paths(&top_output).is_empty(),
        "control: TopInterface must emit a loop"
    );

    for role in [
        SupportPlanRole::BottomInterface,
        SupportPlanRole::BaseInterface,
        SupportPlanRole::SupportBody,
    ] {
        let output = run_with_config(&config, "traditional", role).unwrap();
        assert!(
            loop_paths(&output).is_empty(),
            "role {role:?} must emit no contact loop"
        );
        for (path, _) in output.interface_paths() {
            assert!(
                !is_closed_multipoint(path),
                "role {role:?} emitted a closed loop path"
            );
        }
        for path in output.support_paths() {
            assert!(
                !is_closed_multipoint(path),
                "role {role:?} emitted a closed loop path"
            );
        }
    }

    // A tree(auto) region never reaches this renderer: the plan entry carries
    // the tree family and the traditional renderer rejects it without loops.
    let tree_pairs = {
        let mut pairs = loop_config_pairs(Some(true));
        pairs.push(("support_type", ConfigValue::String("tree(auto)".into())));
        pairs
    };
    let tree_config = config_with(&tree_pairs);
    let result = run_with_config(&tree_config, "tree", SupportPlanRole::TopInterface);
    assert!(
        result.is_err(),
        "a support_type=tree(auto) plan entry must not be rendered by traditional-support"
    );
}
