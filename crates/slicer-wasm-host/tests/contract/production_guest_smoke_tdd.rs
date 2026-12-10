use std::path::PathBuf;

use slicer_ir::{ExPolygon, Point2, Polygon, SlicedRegion};
use slicer_wasm_host::host::{
    config_view_to_data, HostExecutionContext, HostExecutionContextBuilder, LayerModule,
    PaintRegionLayerData,
};
use slicer_wasm_host::marshal::{convert_perimeter_output, sliced_region_to_data};
use wasmtime::component::Resource;

#[test]
fn production_classic_perimeters_instantiates_with_layer_linker() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(|crates_dir| crates_dir.parent())
        .expect("slicer-wasm-host manifest directory should have a workspace root");
    let component_path = workspace_root
        .join("modules")
        .join("core-modules")
        .join("classic-perimeters")
        .join("classic-perimeters.wasm");

    let engine = crate::common::wasm_cache::shared_engine()
        .wasmtime_engine()
        .clone();
    let component = wasmtime::component::Component::from_file(&engine, &component_path)
        .expect("load production classic-perimeters component");
    let mut linker = wasmtime::component::Linker::<HostExecutionContext>::new(&engine);
    LayerModule::add_to_linker::<_, wasmtime::component::HasSelf<_>>(&mut linker, |ctx| ctx)
        .expect("add_to_linker");

    let cfg = crate::shared_selection_dispatch_tdd::config(0.4);
    let mut ctx = HostExecutionContextBuilder::new("production-smoke", 0.0, 1.0).build();
    ctx.set_default_config_fields(config_view_to_data(cfg.as_ref()).fields);
    let mut store = wasmtime::Store::new(&engine, ctx);
    let config_handle = store
        .data_mut()
        .push_config_view(config_view_to_data(cfg.as_ref()))
        .expect("push config view");

    let bindings = LayerModule::instantiate(&mut store, &component, &linker)
        .expect("production classic-perimeters instantiation");

    let square = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: 0, y: 0 },
                Point2 { x: 100_000, y: 0 },
                Point2 {
                    x: 100_000,
                    y: 100_000,
                },
                Point2 { x: 0, y: 100_000 },
            ],
        },
        holes: Vec::new(),
    };
    let region = SlicedRegion {
        object_id: "smoke-object".into(),
        region_id: 0,
        polygons: vec![square],
        effective_layer_height: 0.2,
        ..SlicedRegion::default()
    };
    let layer_index = 0u32;
    let region_handle = store
        .data_mut()
        .push_slice_region(sliced_region_to_data(
            &region,
            0.2,
            Vec::new(),
            None,
            layer_index,
        ))
        .expect("push slice region");
    let paint = store
        .data_mut()
        .push_paint_region_layer_view(PaintRegionLayerData::default())
        .expect("push paint region layer view");
    let output = store
        .data_mut()
        .push_perimeter_output_builder()
        .expect("push perimeter output builder");

    let call_result = bindings.slicer_layer_perimeters_perimeters().call_run(
        &mut store,
        layer_index as i32,
        std::slice::from_ref(&region_handle),
        Resource::new_own(paint.rep()),
        Resource::new_own(output.rep()),
        Resource::new_own(config_handle.rep()),
    );
    assert!(
        matches!(call_result, Ok(Ok(_))),
        "classic-perimeters guest returned an error"
    );

    let perimeter = convert_perimeter_output(store.data().perimeter_output(), layer_index)
        .expect("convert perimeter output");
    let wall_regions: Vec<_> = perimeter
        .regions
        .iter()
        .filter(|region| !region.walls.is_empty())
        .collect();
    assert!(
        !wall_regions.is_empty(),
        "classic-perimeters produced no region with walls"
    );

    let mut wall_point_count = 0usize;
    for region in wall_regions {
        for wall in &region.walls {
            assert!(!wall.path.points.is_empty(), "wall has no points");
            for point in &wall.path.points {
                assert!(
                    (-1e-3..=10.0 + 1e-3).contains(&point.x)
                        && (-1e-3..=10.0 + 1e-3).contains(&point.y),
                    "wall point ({}, {}) lies outside the 10 mm square",
                    point.x,
                    point.y
                );
                wall_point_count += 1;
            }
        }
    }
    assert!(wall_point_count > 0, "no wall points were emitted");
}
