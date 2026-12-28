//! Packet 130 — `Layer::InfillPostProcess` boundary contract (ADR-0028
//! §Amendment).
//!
//! Drives the `infill-postprocess-echo-guest` test guest, which:
//! - echoes its `prior-infill` input back through the output builder with
//!   per-region `begin_region` tagging (AC-1), and
//! - when config `emit_view_witness == 1`, emits solid-bucket witness paths
//!   encoding the six enrichment fields of each incoming
//!   `perimeter-region-view` (AC-2/3/4). See the guest's crate docs for the
//!   exact encoding (header marker 777.0, field marker 888.0).

use crate::common::*;
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, GlobalLayer, InfillIR,
    InfillRegion, PaintValue, Point2, Point3WithWidth, Polygon, RegionKey, RegionMapIR, RegionPlan,
    ResolvedConfig, SemVer,
};
use slicer_runtime::manifest::LoadedModuleBuilder;
use slicer_runtime::{build_wasm_instance_pool, CompiledModuleBuilder, WasmArtifactMetadata};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use std::collections::HashMap;
use std::sync::Arc;

const HEADER_MARKER: f32 = 777.0;
const FIELD_MARKER: f32 = 888.0;

// ── Fixture helpers ───────────────────────────────────────────────────────

fn make_echo_bundle(config: ConfigView) -> TestModuleBundle {
    let component = wasm_cache::compiled_component_at(std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../slicer-wasm-host/test-guests/infill-postprocess-echo-guest.component.wasm"
    )));
    let loaded = LoadedModuleBuilder::new(
        "com.test.infill-echo",
        SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        "Layer::InfillPostProcess",
        std::path::PathBuf::from("/dev/null"),
    )
    .min_host_version(SemVer {
        major: 0,
        minor: 1,
        patch: 0,
    })
    .min_ir_schema(SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    })
    .max_ir_schema(SemVer {
        major: 2,
        minor: 0,
        patch: 0,
    })
    .layer_parallel_safe(true)
    .build();
    let pool = Arc::new(
        build_wasm_instance_pool(
            loaded.id(),
            loaded.stage(),
            loaded.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .unwrap(),
    );
    let module = CompiledModuleBuilder::new("com.test.infill-echo")
        .config_view(Arc::new(config))
        .build();
    TestModuleBundle {
        module,
        pool,
        component: Some(component),
    }
}

fn witness_config() -> ConfigView {
    let mut fields: HashMap<String, ConfigValue> = HashMap::new();
    fields.insert("emit_view_witness".into(), ConfigValue::Int(1));
    ConfigView::from_map(fields)
}

fn fixture_region_map(
    layer_index: u32,
    keys: &[(&str, u64, Vec<(String, PaintValue)>)],
    config: &ConfigView,
) -> RegionMapIR {
    let mut map = RegionMapIR::default();
    let config = map.intern_config(ResolvedConfig {
        extensions: config
            .iter_entries()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
        ..Default::default()
    });
    for (object_id, region_id, variant_chain) in keys {
        map.entries.insert(
            RegionKey {
                global_layer_index: layer_index,
                object_id: (*object_id).into(),
                region_id: *region_id,
                variant_chain: variant_chain.clone(),
            },
            RegionPlan {
                config,
                ..Default::default()
            },
        );
    }
    map
}

fn layer_at(index: u32, z: f32) -> GlobalLayer {
    // exhaustive: postprocess fixture explicitly defines every GlobalLayer field
    GlobalLayer {
        index,
        z,
        active_regions: Vec::new(),
        has_nonplanar: false,
        is_sync_layer: false,
        is_raft: false,
    }
}

fn expoly(contour: &[(i64, i64)], holes: &[&[(i64, i64)]]) -> ExPolygon {
    let mk = |pts: &[(i64, i64)]| Polygon {
        points: pts.iter().map(|&(x, y)| Point2 { x, y }).collect(),
    };
    ExPolygon {
        contour: mk(contour),
        holes: holes.iter().map(|h| mk(h)).collect(),
    }
}

fn path(role: ExtrusionRole, pts: &[(f32, f32, f32)]) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: pts
            .iter()
            .map(|&(x, y, z)| {
                // exhaustive: postprocess fixture explicitly defines every point field
                Point3WithWidth {
                    x,
                    y,
                    z,
                    width: 0.4,
                    flow_factor: 1.0,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                }
            })
            .collect(),
        ..extrusion_path3d_base(role)
    }
}

/// Per-region `(sparse, solid, ironing)` path counts keyed by
/// `(object_id, region_id)`.
fn bucket_counts(ir: &InfillIR) -> HashMap<(String, u64), (usize, usize, usize)> {
    ir.regions
        .iter()
        .map(|r| {
            (
                (r.object_id.clone(), r.region_id),
                (r.sparse_infill.len(), r.solid_infill.len(), r.ironing.len()),
            )
        })
        .collect()
}

/// Decoded per-view witness content emitted by the echo guest.
struct ViewWitness {
    tool_index: u32,
    /// `None` encoded as -1.0 by the guest.
    wall_source_region_id: Option<u64>,
    /// `fields[field_id]` = ordered polygons; each polygon =
    /// `(hole_count, flat vertex stream contour-then-holes as (x, y))`.
    fields: [Vec<(usize, Vec<(f32, f32)>)>; 4],
}

fn decode_witness(region: &InfillRegion) -> ViewWitness {
    let mut header: Option<(u32, Option<u64>)> = None;
    let mut fields: [Vec<(usize, Vec<(f32, f32)>)>; 4] = Default::default();
    for p in &region.solid_infill {
        let p0 = p.points.first().expect("witness path has a header point");
        if p0.width == HEADER_MARKER {
            assert!(header.is_none(), "exactly one header per witness region");
            let ws = if p0.y < 0.0 { None } else { Some(p0.y as u64) };
            header = Some((p0.x as u32, ws));
        } else if p0.width == FIELD_MARKER {
            let field_id = p0.x as usize;
            let poly_idx = p0.y as usize;
            let hole_count = p0.flow_factor as usize;
            assert_eq!(
                fields[field_id].len(),
                poly_idx,
                "field {field_id} polygons must arrive in order"
            );
            let verts = p.points[1..].iter().map(|v| (v.x, v.y)).collect();
            fields[field_id].push((hole_count, verts));
        } else {
            panic!(
                "unexpected solid path in witness region (width {})",
                p0.width
            );
        }
    }
    let (tool_index, wall_source_region_id) = header.expect("witness header path present");
    ViewWitness {
        tool_index,
        wall_source_region_id,
        fields,
    }
}

/// Expected flat vertex stream for an `ExPolygon` under the guest encoding.
fn expected_verts(poly: &ExPolygon) -> Vec<(f32, f32)> {
    poly.contour
        .points
        .iter()
        .chain(poly.holes.iter().flat_map(|h| h.points.iter()))
        .map(|p| (p.x as f32, p.y as f32))
        .collect()
}

fn run_echo_postprocess(fx: &mut DispatchFixtureHarness, layer: &GlobalLayer, config: ConfigView) {
    let bundle = make_echo_bundle(config);
    run_layer_and_commit_with_bundle(
        &fx.dispatcher,
        "Layer::InfillPostProcess",
        layer,
        &bundle,
        &fx.blackboard,
        &mut fx.arena,
    )
    .expect("Layer::InfillPostProcess echo dispatch should succeed");
}

type DispatchFixtureHarness = dispatch_fixture::DispatchFixture;

// ── AC-1: prior-infill round-trip ─────────────────────────────────────────

/// A layer where `Layer::Infill` actually emitted paths into `InfillIR`:
/// the echo guest re-emits its `prior-infill` input, and the committed
/// replacement `InfillIR` must carry the SAME per-region bucket counts,
/// keyed by `(object_id, region_id)` — a flat total is not asserted.
#[test]
fn infill_postprocess_prior_ir() {
    let mut fx = dispatch_fixture::for_stage("Layer::Infill")
        .with_region_map(fixture_region_map(
            3,
            &[("obj-0", 0, Vec::new())],
            &ConfigView::new(),
        ))
        .with_slice(
            ir_builders::slice_ir::with_count(1)
                .at_layer(3)
                .at_z(1.0)
                .build(),
        )
        .build();
    let layer = layer_at(3, 1.0);
    fx.run_layer(&layer)
        .expect("Layer::Infill dispatch should succeed");
    let prior = fx
        .arena
        .infill()
        .expect("Layer::Infill must have committed an InfillIR")
        .clone();
    assert!(
        !prior.regions.is_empty(),
        "precondition: Layer::Infill emitted at least one region"
    );
    let prior_counts = bucket_counts(&prior);

    run_echo_postprocess(&mut fx, &layer, ConfigView::from_map(HashMap::new()));

    let committed = fx
        .arena
        .infill()
        .expect("postprocess must commit a replacement InfillIR");
    assert_eq!(
        bucket_counts(committed),
        prior_counts,
        "echoed per-region (sparse, solid, ironing) counts must match the \
         committed InfillIR per (object_id, region_id) key"
    );
}

/// Multi-region, multi-bucket variant: a committed `InfillIR` with two
/// regions carrying distinct sparse/solid/ironing cardinalities must
/// round-trip per-region through the prior-infill parameter and the echo.
#[test]
fn infill_postprocess_prior_ir_multi_region_buckets() {
    let mk = |n: usize, role: ExtrusionRole| -> Vec<ExtrusionPath3D> {
        (0..n)
            .map(|i| {
                path(
                    role.clone(),
                    &[(i as f32, 0.0, 0.0), (i as f32 + 1.0, 2.0, 0.0)],
                )
            })
            .collect()
    };
    let prior = InfillIR {
        regions: vec![
            // exhaustive: InfillRegion contract fixture specifies every field under test.
            InfillRegion {
                object_id: "obj-a".into(),
                region_id: 7,
                variant_chain: Vec::new(),
                sparse_infill: mk(2, ExtrusionRole::SparseInfill),
                solid_infill: mk(1, ExtrusionRole::TopSolidInfill),
                ironing: mk(3, ExtrusionRole::Ironing),
                internal_bridge_infill: Vec::new(),
                narrow_internal_solid_fill: Vec::new(),
            },
            InfillRegion {
                object_id: "obj-b".into(),
                region_id: 9,
                sparse_infill: mk(1, ExtrusionRole::SparseInfill),
                solid_infill: mk(2, ExtrusionRole::TopSolidInfill),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let mut fx = dispatch_fixture::for_stage("Layer::InfillPostProcess").build();
    fx.arena
        .set_infill(prior.clone())
        .expect("stage prior InfillIR");
    let layer = layer_at(0, 0.0);

    run_echo_postprocess(&mut fx, &layer, ConfigView::from_map(HashMap::new()));

    let committed = fx
        .arena
        .infill()
        .expect("postprocess must commit a replacement InfillIR");
    assert_eq!(
        bucket_counts(committed),
        bucket_counts(&prior),
        "per-region keyed bucket counts must survive the echo round-trip"
    );
    // Stronger: the echoed path geometry itself is preserved region-by-region.
    assert_eq!(
        committed.regions, prior.regions,
        "echoed regions must be content-identical to the prior InfillIR regions"
    );
}

// ── AC-2: partitioned fill polygons on the view ───────────────────────────

#[test]
fn infill_postprocess_partitioned_polygons() {
    let sparse = vec![expoly(&[(0, 0), (5_000, 0), (5_000, 5_000)], &[])];
    let top = vec![expoly(
        &[(1_000, 1_000), (2_000, 1_000), (2_000, 2_000)],
        &[],
    )];
    let bottom = vec![
        expoly(&[(0, 0), (100, 0), (100, 100)], &[]),
        expoly(&[(300, 300), (400, 300), (400, 400)], &[]),
    ];
    let bridge = vec![expoly(
        &[(0, 0), (9_000, 0), (9_000, 9_000), (0, 9_000)],
        &[&[(3_000, 3_000), (3_000, 6_000), (6_000, 6_000)]],
    )];

    let mut slice = ir_builders::slice_ir::with_ids(&[("obj-0", 0)]).build();
    {
        let region = &mut slice.regions[0];
        region.sparse_infill_area = sparse.clone();
        region.top_solid_fill = top.clone();
        region.bottom_solid_fill = bottom.clone();
        region.bridge_areas = bridge.clone();
    }

    let mut fx = dispatch_fixture::for_stage("Layer::InfillPostProcess")
        .with_slice(slice)
        .with_perimeter(ir_builders::perimeter_ir::with_ids(&[("obj-0", 0)]).build())
        .with_region_map(fixture_region_map(
            0,
            &[("obj-0", 0, Vec::new())],
            &witness_config(),
        ))
        .build();
    let layer = layer_at(0, 0.0);

    run_echo_postprocess(&mut fx, &layer, witness_config());

    let committed = fx.arena.infill().expect("witness output committed");
    assert_eq!(committed.regions.len(), 1, "one view → one witness region");
    let region = &committed.regions[0];
    assert_eq!(region.object_id, "obj-0");
    assert_eq!(region.region_id, 0);
    let w = decode_witness(region);

    let expected: [&[ExPolygon]; 4] = [&sparse, &top, &bottom, &bridge];
    let names = [
        "sparse_infill_area",
        "top_solid_fill",
        "bottom_solid_fill",
        "bridge_areas",
    ];
    for (field_id, (exp, name)) in expected.iter().zip(names).enumerate() {
        assert_eq!(
            w.fields[field_id].len(),
            exp.len(),
            "{name}: polygon count must match the SliceIR region"
        );
        for (poly_idx, poly) in exp.iter().enumerate() {
            let (hole_count, verts) = &w.fields[field_id][poly_idx];
            assert_eq!(
                *hole_count,
                poly.holes.len(),
                "{name}[{poly_idx}]: hole count must match"
            );
            assert_eq!(
                verts,
                &expected_verts(poly),
                "{name}[{poly_idx}]: vertex data must match the SliceIR region"
            );
        }
    }
}

// ── AC-3: tool-index precedence ───────────────────────────────────────────

#[test]
fn infill_postprocess_tool_index_precedence() {
    // (a) painted material variant → ToolIndex(2) wins.
    // (b) no material variant, RegionMapIR extensions["extruder"] = 1 → 1.
    // (c) neither → 0.
    let mut slice = ir_builders::slice_ir::with_ids(&[
        ("obj-0", 1_000_002), // virtual paint variant of base region 1
        ("obj-0", 0),
        ("obj-1", 5),
    ])
    .build();
    slice.regions[0].variant_chain = vec![("material".to_string(), PaintValue::ToolIndex(2))];

    let mut rm = RegionMapIR::default();
    let mut rc = ResolvedConfig::default();
    rc.extensions
        .insert("extruder".to_string(), ConfigValue::Int(1));
    // When a region-map entry exists for the layer, the dispatcher rebuilds
    // the module's effective config from the region-map's resolved config
    // (filtered by the module's declared keys) — so the witness flag must be
    // present in the interned config too, or the guest never sees it.
    rc.extensions
        .insert("emit_view_witness".to_string(), ConfigValue::Int(1));
    let cfg_id = rm.intern_config(rc);
    rm.entries.insert(
        RegionKey {
            global_layer_index: 0,
            object_id: "obj-0".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        RegionPlan {
            config: cfg_id,
            ..Default::default()
        },
    );

    rm.entries.insert(
        RegionKey {
            global_layer_index: 0,
            object_id: "obj-0".into(),
            region_id: 1,
            variant_chain: slice.regions[0].variant_chain.clone(),
        },
        RegionPlan {
            config: cfg_id,
            ..Default::default()
        },
    );
    let default_config = rm.intern_config(ResolvedConfig {
        extensions: std::collections::BTreeMap::from([(
            "emit_view_witness".into(),
            ConfigValue::Int(1),
        )]),
        ..Default::default()
    });
    rm.entries.insert(
        RegionKey {
            global_layer_index: 0,
            object_id: "obj-1".into(),
            region_id: 5,
            variant_chain: Vec::new(),
        },
        RegionPlan {
            config: default_config,
            ..Default::default()
        },
    );

    let mut fx = dispatch_fixture::for_stage("Layer::InfillPostProcess")
        .with_slice(slice)
        .with_perimeter(ir_builders::perimeter_ir::with_ids(&[("obj-0", 0), ("obj-1", 5)]).build())
        .build();
    fx.blackboard
        .commit_region_map(Arc::new(rm))
        .expect("commit region map");
    let layer = layer_at(0, 0.0);

    run_echo_postprocess(&mut fx, &layer, witness_config());

    let committed = fx.arena.infill().expect("witness output committed");
    let by_key: HashMap<(String, u64), &InfillRegion> = committed
        .regions
        .iter()
        .map(|r| ((r.object_id.clone(), r.region_id), r))
        .collect();

    let variant = decode_witness(by_key[&("obj-0".to_string(), 1_000_002)]);
    assert_eq!(
        variant.tool_index, 2,
        "(a) variant_chain material ToolIndex(2) must win"
    );

    let mapped = decode_witness(by_key[&("obj-0".to_string(), 0)]);
    assert_eq!(
        mapped.tool_index, 1,
        "(b) RegionMapIR extensions[\"extruder\"]=1 must apply when no material variant"
    );

    let default = decode_witness(by_key[&("obj-1".to_string(), 5)]);
    assert_eq!(default.tool_index, 0, "(c) neither source → default tool 0");
}

// ── AC-4: wall-source region id ───────────────────────────────────────────

#[test]
fn infill_postprocess_wall_source() {
    // Virtual paint-variant region WITHOUT its own PerimeterIR entry: shares
    // the base region's walls → wall_source_region_id == Some(base).
    // Region WITH its own PerimeterIR entry: owns its walls → None.
    let mut slice = ir_builders::slice_ir::with_ids(&[
        ("obj-0", 2_000_001), // virtual variant of base region 2, no own entry
        ("obj-0", 3),         // has its own PerimeterIR entry
    ])
    .build();
    slice.regions[0].variant_chain = vec![("material".to_string(), PaintValue::ToolIndex(0))];

    let mut fx = dispatch_fixture::for_stage("Layer::InfillPostProcess")
        .with_region_map(fixture_region_map(
            0,
            &[
                ("obj-0", 2, slice.regions[0].variant_chain.clone()),
                ("obj-0", 3, Vec::new()),
            ],
            &witness_config(),
        ))
        .with_slice(slice)
        .with_perimeter(ir_builders::perimeter_ir::with_ids(&[("obj-0", 3)]).build())
        .build();
    let layer = layer_at(0, 0.0);

    run_echo_postprocess(&mut fx, &layer, witness_config());

    let committed = fx.arena.infill().expect("witness output committed");
    let by_key: HashMap<(String, u64), &InfillRegion> = committed
        .regions
        .iter()
        .map(|r| ((r.object_id.clone(), r.region_id), r))
        .collect();

    let virtual_variant = decode_witness(by_key[&("obj-0".to_string(), 2_000_001)]);
    assert_eq!(
        virtual_variant.wall_source_region_id,
        Some(2),
        "virtual variant without its own PerimeterIR entry borrows base walls"
    );

    let owner = decode_witness(by_key[&("obj-0".to_string(), 3)]);
    assert_eq!(
        owner.wall_source_region_id, None,
        "region with its own PerimeterIR entry owns its walls"
    );
}

// ── Single internal-bridge producer ────────────────────────────────────────

/// Internal bridges have exactly one producer: the ShellClassification prepass
/// authors `internal_bridge_areas` (+ per-polygon angles) and the fill module
/// holding the bridge claim emits them during `Layer::Infill`. The
/// `Layer::InfillPostProcess` commit must therefore never construct its own
/// `InternalBridgeInfill` strips, even on a layer whose qualified area is
/// flanked by walls and a sparse anchor line (the fixture on which the retired
/// packet-234a arm did construct them). A second producer drew the same area
/// again at an unrelated angle.
#[test]
fn infill_postprocess_never_constructs_internal_bridge_paths() {
    let area = expoly(
        &[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)],
        &[],
    );
    let mut slice = ir_builders::slice_ir::with_ids(&[("obj-0", 0)]).build();
    slice.regions[0].bridge_areas = vec![area.clone()];
    slice.regions[0].internal_bridge_areas = vec![area.clone()];
    slice.regions[0].internal_bridge_angles_deg = vec![90.0];
    slice.regions[0].sparse_infill_area = vec![area.clone()];

    let sparse = path(
        ExtrusionRole::SparseInfill,
        &[(0.0, 5.0, 0.2), (10.0, 5.0, 0.2)],
    );
    let prior = InfillIR {
        regions: vec![InfillRegion {
            object_id: "obj-0".into(),
            region_id: 0,
            sparse_infill: vec![sparse],
            ..Default::default()
        }],
        ..Default::default()
    };

    // Walls along the area's bottom and top edges: real-scale anchors that
    // an anchor-driven constructor would bridge between.
    let mut lower_wall = ir_builders::wall_loop().points(2).build();
    lower_wall.path.points[0].x = 0.0;
    lower_wall.path.points[0].y = 0.0;
    lower_wall.path.points[1].x = 10.0;
    lower_wall.path.points[1].y = 0.0;
    let mut upper_wall = lower_wall.clone();
    upper_wall
        .path
        .points
        .iter_mut()
        .for_each(|point| point.y = 10.0);

    let mut fx = dispatch_fixture::for_stage("Layer::InfillPostProcess")
        .with_slice(slice)
        .with_perimeter(
            ir_builders::perimeter_ir::with_ids(&[("obj-0", 0)])
                .walls_with(vec![lower_wall, upper_wall])
                .infill(1)
                .build(),
        )
        .with_region_map(fixture_region_map(
            0,
            &[("obj-0", 0, Vec::new())],
            &ConfigView::new(),
        ))
        .build();
    fx.arena.set_infill(prior).expect("stage prior InfillIR");
    let layer = layer_at(0, 0.2);
    run_echo_postprocess(&mut fx, &layer, ConfigView::from_map(HashMap::new()));

    let committed = fx.arena.infill().expect("postprocess output committed");
    let region = &committed.regions[0];
    assert_eq!(
        region.sparse_infill.len(),
        1,
        "the echoed module output must be what the stage committed"
    );
    assert!(
        region.internal_bridge_infill.is_empty(),
        "InfillPostProcess must not construct internal-bridge strips; got {} paths",
        region.internal_bridge_infill.len()
    );
    let slice_region = &fx.arena.slice().expect("slice stays staged").regions[0];
    assert_eq!(
        (
            slice_region.internal_bridge_areas.clone(),
            slice_region.internal_bridge_angles_deg.clone()
        ),
        (vec![area], vec![90.0]),
        "the prepass-authored internal-bridge carrier passes through unchanged"
    );
}

// ── AC-N1: absent module fails without mutating the committed InfillIR ───

#[test]
fn infill_postprocess_absent_module_is_fatal_without_mutating_infill() {
    let prior = InfillIR {
        regions: vec![InfillRegion {
            object_id: "obj-0".into(),
            region_id: 0,
            sparse_infill: vec![path(
                ExtrusionRole::SparseInfill,
                &[(0.0, 0.0, 0.0), (4.0, 4.0, 0.0)],
            )],
            ironing: vec![path(
                ExtrusionRole::Ironing,
                &[(1.0, 1.0, 0.0), (2.0, 2.0, 0.0)],
            )],

            ..Default::default()
        }],
        ..Default::default()
    };

    // No module component registered at Layer::InfillPostProcess — the
    // fatal MissingComponent path must not mutate the committed InfillIR.
    let mut fx = dispatch_fixture::for_stage("Layer::InfillPostProcess")
        .no_wasm()
        .build();
    fx.arena
        .set_infill(prior.clone())
        .expect("stage prior InfillIR");
    let before_bytes =
        serde_json::to_vec(fx.arena.infill().unwrap()).expect("serialize prior InfillIR");

    let layer = layer_at(0, 0.0);
    let result = fx.run_layer(&layer);
    let Err(slicer_ir::LayerStageError::FatalModule { message, .. }) = result else {
        panic!("missing component must produce a fatal module error: {result:?}");
    };
    assert!(
        message.contains("MissingComponent"),
        "error should identify the missing component: {message}"
    );
    assert!(
        message.contains("com.test.fixture"),
        "error should name the module: {message}"
    );

    let after = fx
        .arena
        .infill()
        .expect("infill slot must still be populated");
    let after_bytes = serde_json::to_vec(after).expect("serialize committed InfillIR");
    assert_eq!(
        after_bytes, before_bytes,
        "committed InfillIR must be byte-identical when no InfillPostProcess module runs"
    );
    assert_eq!(after, &prior, "structural equality must also hold");
}

// ── Wayfinder ticket 37: clipped-to-nothing commits the empty replacement ─

/// Build the real `com.core.infill-linker` bundle (the production module, not
/// the dispatch fixture guest) so the test drives an actual clip verdict.
fn linker_bundle() -> TestModuleBundle {
    let wasm_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/infill-linker/infill-linker.wasm");
    assert!(
        wasm_path.exists(),
        "infill-linker.wasm not found at {}. Build it with: `cargo xtask build-guests`",
        wasm_path.display()
    );
    let loaded = LoadedModuleBuilder::new(
        "com.core.infill-linker",
        SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        },
        "Layer::InfillPostProcess",
        wasm_path.clone(),
    )
    .ir_reads(vec!["SliceIR".to_string(), "InfillIR".to_string()])
    .ir_writes(vec!["InfillIR".to_string()])
    .claims(vec!["claim:infill-link".to_string()])
    .min_host_version(SemVer {
        major: 0,
        minor: 1,
        patch: 0,
    })
    .min_ir_schema(SemVer {
        major: 3,
        minor: 0,
        patch: 0,
    })
    .max_ir_schema(SemVer {
        major: 5,
        minor: 0,
        patch: 0,
    })
    .layer_parallel_safe(true)
    .build();
    let pool = Arc::new(
        build_wasm_instance_pool(
            loaded.id(),
            loaded.stage(),
            loaded.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("instance pool must build"),
    );
    let config = ConfigView::from_map(HashMap::from([
        // Bound-view required reads from infill-linker.toml. Before the SDK
        // adapter exposed region config, None silently bypassed their validation.
        ("layer_height".to_string(), ConfigValue::Float(0.2)),
        (
            "infill_anchor_max".to_string(),
            ConfigValue::FloatOrPercent {
                value: 20.0,
                is_percent: false,
            },
        ),
        ("infill_overlap".to_string(), ConfigValue::Float(0.45)),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
        (
            "sparse_infill_density".to_string(),
            ConfigValue::Float(20.0),
        ),
        // Declared `int` with default 1 in infill-linker.toml; the linker reads
        // it through `require_int` on the region view, so the fixture region
        // config must carry it.
        ("fill_multiline".to_string(), ConfigValue::Int(1)),
    ]));
    let module = CompiledModuleBuilder::new(loaded.id().to_string())
        .config_view(Arc::new(config))
        .build();
    TestModuleBundle {
        module,
        pool,
        component: Some(wasm_cache::compiled_component_at(&wasm_path)),
    }
}

// ── Packet 63: AC-8 runtime chain ─────────────────────────────────────────

/// The real `infill-gap-fill` core module bundle.
fn gap_fill_bundle(target: &str) -> TestModuleBundle {
    let wasm_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/infill-gap-fill/infill-gap-fill.wasm");
    assert!(
        wasm_path.exists(),
        "infill-gap-fill.wasm not found at {}. Build it with: `cargo xtask build-guests`",
        wasm_path.display()
    );
    let loaded = LoadedModuleBuilder::new(
        "com.core.infill-gap-fill",
        SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        },
        "Layer::InfillPostProcess",
        wasm_path.clone(),
    )
    .ir_reads(vec![
        "InfillIR".to_string(),
        "PerimeterIR".to_string(),
        "RegionMapIR".to_string(),
    ])
    .ir_writes(vec!["InfillIR".to_string()])
    .claims(vec!["claim:infill-gap-fill".to_string()])
    .after(vec!["com.core.infill-linker".to_string()])
    .min_host_version(SemVer {
        major: 0,
        minor: 1,
        patch: 0,
    })
    .min_ir_schema(SemVer {
        major: 3,
        minor: 0,
        patch: 0,
    })
    .max_ir_schema(SemVer {
        major: 5,
        minor: 0,
        patch: 0,
    })
    .layer_parallel_safe(true)
    .build();
    let pool = Arc::new(
        build_wasm_instance_pool(
            loaded.id(),
            loaded.stage(),
            loaded.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("instance pool must build"),
    );
    let config = ConfigView::from_map(HashMap::from([
        (
            "gap_fill_target".to_string(),
            ConfigValue::String(target.to_string()),
        ),
        ("filter_out_gap_fill".to_string(), ConfigValue::Float(0.5)),
        ("infill_overlap".to_string(), ConfigValue::Float(0.45)),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
        (
            "initial_layer_line_width".to_string(),
            ConfigValue::Float(0.4),
        ),
        (
            "top_surface_line_width".to_string(),
            ConfigValue::Float(0.4),
        ),
        (
            "internal_solid_infill_line_width".to_string(),
            ConfigValue::Float(0.4),
        ),
    ]));
    let module = CompiledModuleBuilder::new(loaded.id().to_string())
        .config_view(Arc::new(config))
        .build();
    TestModuleBundle {
        module,
        pool,
        component: Some(wasm_cache::compiled_component_at(&wasm_path)),
    }
}

/// A 10 x 1 mm top bucket with two raw solid segments the linker merges into
/// one polyline.
fn gap_fill_fixture() -> dispatch_fixture::DispatchFixture {
    let mut slice = ir_builders::slice_ir::with_ids(&[("obj-0", 0)]).build();
    slice.z = 0.2;
    slice.regions[0].effective_layer_height = 0.2;
    slice.regions[0].top_shell_index = Some(0);
    slice.regions[0].top_solid_fill = vec![expoly(
        &[(0, -5_000), (100_000, -5_000), (100_000, 5_000), (0, 5_000)],
        &[],
    )];
    let mut fx = dispatch_fixture::for_stage("Layer::InfillPostProcess")
        .with_slice(slice)
        .with_perimeter(ir_builders::perimeter_ir::with_ids(&[("obj-0", 0)]).build())
        .build();
    let prior = InfillIR {
        regions: vec![InfillRegion {
            object_id: "obj-0".into(),
            region_id: 0,
            solid_infill: vec![
                path(
                    ExtrusionRole::TopSolidInfill,
                    &[(0.0, 0.0, 0.2), (5.0, 0.0, 0.2)],
                ),
                path(
                    ExtrusionRole::TopSolidInfill,
                    &[(5.0, 0.0, 0.2), (10.0, 0.0, 0.2)],
                ),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    fx.arena.set_infill(prior).expect("stage prior InfillIR");
    fx
}

/// Run the real linker, then the real gap-fill module, on one arena.
fn run_linker_then_gap_fill(
    fx: &mut dispatch_fixture::DispatchFixture,
    target: &str,
) -> (InfillIR, InfillIR) {
    let layer = layer_at(0, 0.2);
    let linker = linker_bundle();
    let gap_fill = gap_fill_bundle(target);
    // One region map serves both modules: the host resolves a per-module view
    // from the same per-region config, so the fixture carries the union of both
    // modules' declared keys. The RegionMap slot may only be committed once.
    let mut merged: HashMap<String, ConfigValue> = HashMap::new();
    for view in [linker.module.config_view(), gap_fill.module.config_view()] {
        for (key, value) in view.iter_entries() {
            merged.insert(key.to_owned(), value.clone());
        }
    }
    let merged = ConfigView::from_map(merged);
    fx.blackboard
        .commit_region_map(Arc::new(fixture_region_map(
            0,
            &[("obj-0", 0, Vec::new())],
            &merged,
        )))
        .expect("commit the shared region map");
    run_layer_and_commit_with_bundle(
        &fx.dispatcher,
        "Layer::InfillPostProcess",
        &layer,
        &linker,
        &fx.blackboard,
        &mut fx.arena,
    )
    .expect("real linker dispatch+commit must succeed");
    let after_linker = fx
        .arena
        .infill()
        .expect("the linker always commits a replacement set")
        .clone();

    run_layer_and_commit_with_bundle(
        &fx.dispatcher,
        "Layer::InfillPostProcess",
        &layer,
        &gap_fill,
        &fx.blackboard,
        &mut fx.arena,
    )
    .expect("real gap-fill dispatch+commit must succeed");
    let after_gap_fill = fx
        .arena
        .infill()
        .expect("the gap-fill module always commits a replacement set")
        .clone();
    (after_linker, after_gap_fill)
}

/// AC-8 (`nowhere`): the committed `InfillIR` must equal the linker's commit,
/// exactly — the re-emit contract under a default-config run.
#[test]
fn infill_gap_fill_chain_nowhere_is_identity() {
    let mut fx = gap_fill_fixture();
    let (after_linker, after_gap_fill) = run_linker_then_gap_fill(&mut fx, "nowhere");
    assert!(
        !after_linker.regions[0].solid_infill.is_empty(),
        "the linker must produce solid paths for the fixture"
    );
    assert_eq!(
        after_gap_fill, after_linker,
        "`nowhere` re-emits the linker's InfillIR byte-for-byte"
    );
}

/// AC-8 (`everywhere`): the commit gains `GapFill` paths and every non-GapFill
/// path still equals the linker's commit.
#[test]
fn infill_gap_fill_chain_everywhere_appends_gap_fill() {
    let mut fx = gap_fill_fixture();
    let (after_linker, after_gap_fill) = run_linker_then_gap_fill(&mut fx, "everywhere");

    assert_eq!(after_gap_fill.regions.len(), after_linker.regions.len());
    let mut gap_total = 0_usize;
    for (linked, filled) in after_linker.regions.iter().zip(&after_gap_fill.regions) {
        assert_eq!(linked.object_id, filled.object_id);
        assert_eq!(linked.region_id, filled.region_id);
        assert_eq!(linked.sparse_infill, filled.sparse_infill);
        assert_eq!(linked.ironing, filled.ironing);
        assert_eq!(
            &filled.solid_infill[..linked.solid_infill.len()],
            linked.solid_infill.as_slice(),
            "every non-GapFill path equals the linker's commit"
        );
        let appended = &filled.solid_infill[linked.solid_infill.len()..];
        gap_total += appended.len();
        assert!(appended
            .iter()
            .all(|path| path.role == ExtrusionRole::GapFill));
    }
    assert!(
        gap_total >= 1,
        "`everywhere` must append at least one GapFill path"
    );
}

/// Root cause named by the regression: on several matched Benchy layers the
/// infill linker *ran* and correctly clipped every raw gyroid wave to nothing.
/// The empty-output protocol collapsed that verdict into `Ok(None)`, which
/// `apply` reads as "committed nothing", so the prior `InfillIR` — the raw,
/// bbox-expanded emitter envelope the linker had just rejected — was preserved
/// and printed (68.0% of classic Benchy's printed sparse mm; 88.7% of one
/// revived layer path outside the part cross-section).
///
/// The stage's contract is replace-with-complete-re-emit (ADR-0028 §Amendment
/// Change 3), so a ran invocation's empty output **is** the empty replacement
/// set and must supersede the prior IR. The companion AC-N1 test above pins the
/// other half: a genuinely absent module leaves the slot untouched.
#[test]
fn infill_postprocess_empty_replacement_supersedes_prior_ir() {
    // Prior IR: raw emitter output lying entirely outside the region's own
    // sparse partition (the "raw envelope" shape from the ticket-35 evidence,
    // exaggerated so both the offset boundary and the raw fallback clip it
    // away).
    let prior = InfillIR {
        regions: vec![InfillRegion {
            object_id: "obj-0".into(),
            region_id: 0,
            // exhaustive: containment regression pins the raw envelope bucket
            sparse_infill: vec![path(
                ExtrusionRole::SparseInfill,
                &[(-500.0, -500.0, 0.0), (-400.0, -400.0, 0.0)],
            )],
            ..Default::default()
        }],
        ..Default::default()
    };

    // The region's sparse partition is a 10x10 mm square at the origin.
    let mut slice = ir_builders::slice_ir::with_ids(&[("obj-0", 0)]).build();
    slice.regions[0].sparse_infill_area = vec![expoly(
        &[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)],
        &[],
    )];

    let mut fx = dispatch_fixture::for_stage("Layer::InfillPostProcess")
        .with_slice(slice)
        .with_perimeter(ir_builders::perimeter_ir::with_ids(&[("obj-0", 0)]).build())
        .build();
    fx.arena.set_infill(prior).expect("stage prior InfillIR");

    let layer = layer_at(0, 0.2);
    let bundle = linker_bundle();
    fx.blackboard
        .commit_region_map(Arc::new(fixture_region_map(
            0,
            &[("obj-0", 0, Vec::new())],
            bundle.module.config_view(),
        )))
        .expect("commit linker region map");
    run_layer_and_commit_with_bundle(
        &fx.dispatcher,
        "Layer::InfillPostProcess",
        &layer,
        &bundle,
        &fx.blackboard,
        &mut fx.arena,
    )
    .expect("real linker dispatch+commit must succeed");

    let committed = fx
        .arena
        .infill()
        .expect("a ran linker always commits its replacement set");
    let total_paths: usize = committed
        .regions
        .iter()
        .map(|r| {
            r.sparse_infill.len()
                + r.solid_infill.len()
                + r.ironing.len()
                + r.internal_bridge_infill.len()
        })
        .sum();
    assert_eq!(
        total_paths, 0,
        "the clipped-to-nothing verdict must supersede the raw prior envelope; \
         got {total_paths} resurrected paths"
    );
}

/// Positive control for the regression above: the SAME harness and the SAME
/// real linker bundle must keep a raw path that lies INSIDE the region's sparse
/// partition. Without this, the regression test could pass vacuously (e.g. if
/// the linker never ran, or the fixture fed it nothing to clip).
#[test]
fn infill_postprocess_inside_path_survives_so_the_clip_is_real() {
    let prior = InfillIR {
        regions: vec![InfillRegion {
            object_id: "obj-0".into(),
            region_id: 0,
            // exhaustive: positive-control pins the surviving sparse bucket
            sparse_infill: vec![path(
                ExtrusionRole::SparseInfill,
                &[(2.0, 2.0, 0.2), (8.0, 2.0, 0.2)],
            )],
            ..Default::default()
        }],
        ..Default::default()
    };

    let mut slice = ir_builders::slice_ir::with_ids(&[("obj-0", 0)]).build();
    slice.regions[0].sparse_infill_area = vec![expoly(
        &[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)],
        &[],
    )];

    let mut fx = dispatch_fixture::for_stage("Layer::InfillPostProcess")
        .with_slice(slice)
        .with_perimeter(ir_builders::perimeter_ir::with_ids(&[("obj-0", 0)]).build())
        .build();
    fx.arena.set_infill(prior).expect("stage prior InfillIR");

    let layer = layer_at(0, 0.2);
    let bundle = linker_bundle();
    fx.blackboard
        .commit_region_map(Arc::new(fixture_region_map(
            0,
            &[("obj-0", 0, Vec::new())],
            bundle.module.config_view(),
        )))
        .expect("commit linker region map");
    run_layer_and_commit_with_bundle(
        &fx.dispatcher,
        "Layer::InfillPostProcess",
        &layer,
        &bundle,
        &fx.blackboard,
        &mut fx.arena,
    )
    .expect("real linker dispatch+commit must succeed");

    let committed = fx.arena.infill().expect("linker committed");
    let total_paths: usize = committed
        .regions
        .iter()
        .map(|r| r.sparse_infill.len() + r.solid_infill.len() + r.ironing.len())
        .sum();
    assert!(
        total_paths >= 1,
        "a path inside the sparse partition must survive the linker's clip; \
         the zero-path regression above would otherwise be vacuous"
    );
}
