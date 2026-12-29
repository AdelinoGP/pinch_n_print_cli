//! Direct host-trait contract coverage for `slice-region-view`.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;

use slicer_wasm_host::host::layer::slicer::config::config_types::HostConfigView;
use slicer_wasm_host::host::layer::slicer::ir_handles::ir_handles::HostSliceRegionView;
use slicer_wasm_host::host::{
    layer_perimeters, ConfigValueStorage, ConfigViewData, ExPolygon, HostExecutionContext,
    HostExecutionContextBuilder, PaintRegionLayerData, Point2, Polygon, SliceRegionData,
};
use slicer_wasm_host::marshal::OriginId;
use wasmtime::component::Resource;

fn own<T>(rep: u32) -> Resource<T> {
    Resource::new_own(rep)
}

fn square() -> ExPolygon {
    square_with_bounds(0, 10)
}

fn square_with_bounds(min: i64, max: i64) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: min, y: min },
                Point2 { x: max, y: min },
                Point2 { x: max, y: max },
                Point2 { x: min, y: max },
            ],
        },
        holes: Vec::new(),
    }
}

#[test]
fn slice_region_view_contract() {
    let mut ctx = HostExecutionContextBuilder::new("slice-region-contract", 1.25, 0.2).build();
    let mut config = HashMap::new();
    config.insert("region_metadata".to_string(), ConfigValueStorage::Int(17));
    ctx.set_config_fields_per_region(HashMap::from([(
        OriginId {
            object_id: "object-172".into(),
            region_id: 7,
            variant_chain: Vec::new(),
        },
        config,
    )]));

    let polygon = square();
    let region = ctx
        .push_slice_region(
            // exhaustive: slice-region view fixture supplies every stored field
            SliceRegionData {
                prev_layer_boundary: Vec::new(),
                object_id: "object-172".into(),
                region_id: "7".into(),
                polygons: vec![polygon.clone()],
                infill_areas: vec![polygon],
                effective_layer_height: 0.18,
                z: 1.32,
                has_nonplanar: true,
                segment_annotations: Vec::new(),
                variant_chain: Vec::new(),
                needs_support: true,
                top_shell_index: Some(2),
                bottom_shell_index: None,
                top_solid_fill: Vec::new(),
                top_surface_polygons: Vec::new(),
                bottom_surface_polygons: Vec::new(),
                bottom_solid_fill: Vec::new(),
                internal_solid_fill: Vec::new(),
                is_bridge: false,
                bridge_areas: Vec::new(),
                internal_bridge_areas: Vec::new(),
                internal_bridge_angles_deg: Vec::new(),
                bridge_orientation_deg: 0.0,
                sparse_infill_area: Vec::new(),
                sparse_infill_height_mm: None,
                combined_sparse_infill_areas: Vec::new(),
                sparse_infill_void_areas: Vec::new(),
                raft_fill: Vec::new(),
                held_claims: Vec::new(),
                overhang_areas: Vec::new(),
                overhang_band_width_mm: 0.0,
                overhang_quartile_polygons: Vec::new(),
                surface_group: None,
            },
        )
        .unwrap();
    let rep = region.rep();

    assert_eq!(
        HostSliceRegionView::object_id(&mut ctx, own(rep)).unwrap(),
        "object-172"
    );
    assert_eq!(
        HostSliceRegionView::region_id(&mut ctx, own(rep)).unwrap(),
        "7"
    );
    assert_eq!(HostSliceRegionView::z(&mut ctx, own(rep)).unwrap(), 1.32);
    assert_eq!(
        HostSliceRegionView::effective_layer_height(&mut ctx, own(rep)).unwrap(),
        0.18
    );
    assert_eq!(
        HostSliceRegionView::polygons(&mut ctx, own(rep))
            .unwrap()
            .len(),
        1
    );
    assert!(HostSliceRegionView::has_nonplanar(&mut ctx, own(rep)).unwrap());

    let config = HostSliceRegionView::config(&mut ctx, own(rep)).unwrap();
    let config_rep = config.rep();
    assert_eq!(
        HostConfigView::get_int(&mut ctx, own(config_rep), "region_metadata".into()).unwrap(),
        Some(17)
    );
    HostConfigView::drop(&mut ctx, own(config_rep)).unwrap();

    HostSliceRegionView::drop(&mut ctx, own(rep)).unwrap();
    assert!(HostSliceRegionView::object_id(&mut ctx, own(rep)).is_err());
}

#[test]
fn prev_layer_boundary_reaches_live_perimeters_guest_view() {
    let boundary = square_with_bounds(-20_000, 120_000);
    let mut ctx = HostExecutionContextBuilder::new("slice-region-live", 0.4, 0.2).build();
    // Contract-required reads (packet 06): the loaded guest is
    // `arachne-perimeters` (below), whose `run_perimeters` `require_*`-reads
    // every key on its classified path (mirroring
    // `modules/core-modules/arachne-perimeters/tests/arachne_parity_seam_candidate_tdd.rs::make_config`
    // at manifest defaults), so a partial view fails the typed call. This
    // fixture keeps its own `wall_count` / wall widths.
    let mut fields = HashMap::new();
    fields.insert("wall_loops".into(), ConfigValueStorage::Int(2));
    fields.insert("line_width".into(), ConfigValueStorage::Float(0.4));
    fields.insert("nozzle_diameter".into(), ConfigValueStorage::Float(0.4));
    fields.insert("layer_height".into(), ConfigValueStorage::Float(0.2));
    fields.insert("bridge_line_width".into(), ConfigValueStorage::Float(0.0));
    fields.insert(
        "initial_layer_line_width".into(),
        ConfigValueStorage::Float(0.0),
    );
    fields.insert(
        "outer_wall_line_width".into(),
        ConfigValueStorage::Float(0.4),
    );
    fields.insert(
        "inner_wall_line_width".into(),
        ConfigValueStorage::Float(0.4),
    );
    fields.insert(
        "seam_candidate_angle_threshold_deg".into(),
        ConfigValueStorage::Float(30.0),
    );
    fields.insert("gap_infill_speed".into(), ConfigValueStorage::Float(30.0));
    fields.insert("filter_out_gap_fill".into(), ConfigValueStorage::Float(0.5));
    fields.insert(
        "sparse_infill_density".into(),
        ConfigValueStorage::Float(20.0),
    );
    fields.insert("bridge_flow".into(), ConfigValueStorage::Float(1.0));
    fields.insert(
        "smaller_perimeter_line_width".into(),
        ConfigValueStorage::Float(0.25),
    );
    fields.insert(
        "small_perimeter_threshold".into(),
        ConfigValueStorage::Float(0.8),
    );
    fields.insert(
        "narrow_loop_length_threshold_mm".into(),
        ConfigValueStorage::Float(10.0),
    );
    fields.insert(
        "min_width_top_surface".into(),
        ConfigValueStorage::Float(0.0),
    );
    fields.insert(
        "infill_wall_overlap".into(),
        ConfigValueStorage::Percent(15.0),
    );
    fields.insert(
        "top_bottom_infill_wall_overlap".into(),
        ConfigValueStorage::Percent(25.0),
    );
    fields.insert("detect_thin_wall".into(), ConfigValueStorage::Bool(true));
    fields.insert(
        "gap_fill_medial_axis_on_painted".into(),
        ConfigValueStorage::Bool(false),
    );
    fields.insert("slice_has_paint".into(), ConfigValueStorage::Bool(false));
    fields.insert("precise_outer_wall".into(), ConfigValueStorage::Bool(false));
    fields.insert(
        "alternate_extra_wall".into(),
        ConfigValueStorage::Bool(false),
    );
    fields.insert("spiral_mode".into(), ConfigValueStorage::Bool(false));
    fields.insert(
        "extra_perimeters_on_overhangs".into(),
        ConfigValueStorage::Bool(false),
    );
    fields.insert("only_one_wall_top".into(), ConfigValueStorage::Bool(false));
    fields.insert(
        "only_one_wall_first_layer".into(),
        ConfigValueStorage::Bool(false),
    );
    fields.insert("thick_bridges".into(), ConfigValueStorage::Bool(false));
    fields.insert("extra_perimeters".into(), ConfigValueStorage::Int(0));
    fields.insert("support_raft_layers".into(), ConfigValueStorage::Int(0));
    fields.insert(
        "wall_sequence".into(),
        ConfigValueStorage::Str("InnerOuter".into()),
    );
    // Ticket 81 added the canonical slicing-time contour simplification to both
    // perimeter generators, so they now read `resolution` (manifest default
    // 0.01 mm) on every path.
    fields.insert("resolution".into(), ConfigValueStorage::Float(0.01));
    // Ticket 20 made the overhang distance stamps conditional on a live
    // consumer, so a fixture that asserts stamped points has to declare one:
    // overhang speed enabled with a non-zero band.
    fields.insert(
        "enable_overhang_speed".into(),
        ConfigValueStorage::Bool(true),
    );
    fields.insert("overhang_1_4_speed".into(), ConfigValueStorage::Float(10.0));
    fields.insert("overhang_2_4_speed".into(), ConfigValueStorage::Float(10.0));
    fields.insert("overhang_3_4_speed".into(), ConfigValueStorage::Float(10.0));
    fields.insert("overhang_4_4_speed".into(), ConfigValueStorage::Float(10.0));
    // Arachne-only classified reads (packet 151 Step 2, packet 06): the four
    // keys the arachne `run_perimeters` path reads that classic never touches,
    // at their `arachne-perimeters.toml` manifest defaults.
    fields.insert(
        "wall_direction".into(),
        ConfigValueStorage::Str("counter_clockwise".into()),
    );
    fields.insert(
        "detect_overhang_wall".into(),
        ConfigValueStorage::Bool(true),
    );
    fields.insert("overhang_reverse".into(), ConfigValueStorage::Bool(false));
    fields.insert(
        "overhang_reverse_internal_only".into(),
        ConfigValueStorage::Bool(false),
    );
    fields.insert(
        "overhang_reverse_threshold".into(),
        ConfigValueStorage::Float(0.0),
    );
    ctx.set_config_fields_per_region(HashMap::from([(
        OriginId {
            object_id: "object-live".into(),
            region_id: 7,
            variant_chain: Vec::new(),
        },
        fields.clone(),
    )]));
    let config_handle = ctx
        .push_config_view(ConfigViewData::new(fields))
        .expect("config resource");
    let region_handle = ctx
        .push_slice_region(
            // exhaustive: live-perimeter fixture supplies every stored field
            SliceRegionData {
                prev_layer_boundary: vec![boundary.clone()],
                object_id: "object-live".into(),
                region_id: "7".into(),
                polygons: vec![square_with_bounds(0, 100_000)],
                infill_areas: Vec::new(),
                effective_layer_height: 0.2,
                z: 0.4,
                has_nonplanar: false,
                segment_annotations: Vec::new(),
                variant_chain: Vec::new(),
                needs_support: true,
                top_shell_index: None,
                bottom_shell_index: None,
                top_solid_fill: Vec::new(),
                top_surface_polygons: Vec::new(),
                bottom_surface_polygons: Vec::new(),
                bottom_solid_fill: Vec::new(),
                internal_solid_fill: Vec::new(),
                is_bridge: false,
                bridge_areas: Vec::new(),
                internal_bridge_areas: Vec::new(),
                internal_bridge_angles_deg: Vec::new(),
                bridge_orientation_deg: 0.0,
                sparse_infill_area: Vec::new(),
                sparse_infill_height_mm: None,
                combined_sparse_infill_areas: Vec::new(),
                sparse_infill_void_areas: Vec::new(),
                raft_fill: Vec::new(),
                held_claims: Vec::new(),
                overhang_areas: Vec::new(),
                overhang_band_width_mm: 0.0,
                overhang_quartile_polygons: Vec::new(),
                surface_group: None,
            },
        )
        .expect("slice-region resource");
    let rep = region_handle.rep();
    let returned_boundary = HostSliceRegionView::prev_layer_boundary(&mut ctx, own(rep)).unwrap();
    assert_eq!(returned_boundary.len(), 1);
    assert_eq!(returned_boundary[0].holes.len(), boundary.holes.len());
    assert_eq!(
        returned_boundary[0].contour.points.len(),
        boundary.contour.points.len()
    );
    for (actual, expected) in returned_boundary[0]
        .contour
        .points
        .iter()
        .zip(boundary.contour.points.iter())
    {
        assert_eq!(actual.x, expected.x);
        assert_eq!(actual.y, expected.y);
    }
    let paint_handle = ctx
        .push_paint_region_layer_view(PaintRegionLayerData {
            layer_index: 0,
            ..Default::default()
        })
        .expect("paint resource");
    let output_handle = ctx
        .push_perimeter_output_builder()
        .expect("perimeter output resource");
    ctx.set_current_slice_region(Some(OriginId {
        object_id: "object-live".into(),
        region_id: 7,
        variant_chain: Vec::new(),
    }));

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let component_path = manifest_dir
        .parent()
        .and_then(|crates_dir| crates_dir.parent())
        .expect("slicer-wasm-host manifest directory should have a workspace root")
        .join("modules")
        .join("core-modules")
        .join("arachne-perimeters")
        .join("arachne-perimeters.wasm");
    let engine = crate::common::wasm_cache::shared_engine()
        .wasmtime_engine()
        .clone();
    let component = wasmtime::component::Component::from_file(&engine, &component_path)
        .expect("load production arachne-perimeters component");
    let mut linker = wasmtime::component::Linker::<HostExecutionContext>::new(&engine);
    layer_perimeters::LayerModule::add_to_linker::<_, wasmtime::component::HasSelf<_>>(
        &mut linker,
        |ctx| ctx,
    )
    .expect("add perimeters linker");
    let mut store = wasmtime::Store::new(&engine, ctx);
    let bindings = layer_perimeters::LayerModule::instantiate(&mut store, &component, &linker)
        .expect("instantiate production arachne-perimeters component");
    bindings
        .slicer_layer_perimeters_perimeters()
        .call_run(
            &mut store,
            0,
            &[own(region_handle.rep())],
            own(paint_handle.rep()),
            own(output_handle.rep()),
            own(config_handle.rep()),
        )
        .expect("call run-perimeters")
        .expect("guest run-perimeters result");

    let ctx = store.into_data();
    let perimeter = slicer_wasm_host::host::convert_perimeter_output(ctx.perimeter_output(), 0)
        .expect("convert perimeter output");
    let points = perimeter
        .regions
        .iter()
        .flat_map(|region| region.walls.iter())
        .flat_map(|wall| wall.path.points.iter())
        .collect::<Vec<_>>();
    assert!(!points.is_empty(), "guest should emit perimeter points");
    assert!(
        points
            .iter()
            .all(|point| point.overhang_distance_mm.is_some()),
        "a fully supported region must receive distance stamps through the live adapter"
    );
}
