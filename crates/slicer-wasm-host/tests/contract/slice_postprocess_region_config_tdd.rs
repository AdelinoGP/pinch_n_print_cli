//! Packet `orca-feature-gaps_43_conical-overhang-slice-prepass`, AC-N3:
//! `slice-postprocess-view.region-config` queried with an unknown `RegionKey`
//! returns `None` rather than falling back to another object's config.

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};

use slicer_ir::{ConfigValue, ConfigView, RegionKey as IrRegionKey};
use slicer_wasm_host::host::prepass_slice_postprocess as pspp;
use slicer_wasm_host::host::{HostExecutionContextBuilder, SlicePostprocessViewData};

fn config_for(enabled: bool, angle: f64) -> ConfigView {
    ConfigView::from_map(HashMap::from([
        (
            "make_overhang_printable".to_owned(),
            ConfigValue::Bool(enabled),
        ),
        (
            "make_overhang_printable_angle".to_owned(),
            ConfigValue::Float(angle),
        ),
        (
            "make_overhang_printable_hole_size".to_owned(),
            ConfigValue::Float(0.0),
        ),
    ]))
}

fn ir_key(object_id: &str, region_id: u64) -> IrRegionKey {
    IrRegionKey {
        global_layer_index: 0,
        object_id: object_id.to_owned(),
        region_id,
        variant_chain: Vec::new(),
    }
}

fn wit_key(object_id: &str, region_id: &str) -> pspp::RegionKey {
    pspp::RegionKey {
        global_layer_index: 0,
        object_id: object_id.to_owned(),
        region_id: region_id.to_owned(),
        variant_chain: Vec::new(),
    }
}

fn wit_region(object_id: &str) -> pspp::SliceRegion {
    pspp::SliceRegion {
        global_layer_index: 0,
        object_id: object_id.to_owned(),
        region_id: "0".to_owned(),
        variant_chain: Vec::new(),
        z: 0.2,
        polygons: Vec::new(),
        infill_areas: Vec::new(),
        uncompensated_polygons: None,
    }
}

#[test]
fn slice_postprocess_region_config_unknown_key() {
    let mut context =
        HostExecutionContextBuilder::new("com.core.conical-overhang", 0.0, 0.0).build();
    let data = SlicePostprocessViewData {
        regions: vec![wit_region("obj_a"), wit_region("obj_b")],
        region_configs: BTreeMap::from([
            (ir_key("obj_a", 0), config_for(true, 45.0)),
            (ir_key("obj_b", 0), config_for(false, 55.0)),
        ]),
    };
    let view = context
        .push_prepass_slice_postprocess_view(data)
        .expect("push slice-postprocess view");

    // Positive control: known keys resolve to their own object's config.
    let config_a = pspp::HostSlicePostprocessView::region_config(
        &mut context,
        wasmtime::component::Resource::new_own(view.rep()),
        wit_key("obj_a", "0"),
    )
    .expect("host call")
    .expect("known region obj_a/0 must resolve");
    assert_eq!(
        context
            .config_view_float(&config_a, "make_overhang_printable_angle")
            .expect("read angle"),
        Some(45.0),
        "obj_a must see its own object-scope angle"
    );
    let config_b = pspp::HostSlicePostprocessView::region_config(
        &mut context,
        wasmtime::component::Resource::new_own(view.rep()),
        wit_key("obj_b", "0"),
    )
    .expect("host call")
    .expect("known region obj_b/0 must resolve");
    assert_eq!(
        context
            .config_view_float(&config_b, "make_overhang_printable_angle")
            .expect("read angle"),
        Some(55.0),
        "obj_b must see its own object-scope angle"
    );

    // Unknown region identity on a known object must answer None, never
    // another region's config.
    let unknown_region = pspp::HostSlicePostprocessView::region_config(
        &mut context,
        wasmtime::component::Resource::new_own(view.rep()),
        wit_key("obj_b", "999"),
    )
    .expect("host call");
    assert!(
        unknown_region.is_none(),
        "unknown region key must return None, got a config resource"
    );

    // Unknown object must answer None too.
    let unknown_object = pspp::HostSlicePostprocessView::region_config(
        &mut context,
        wasmtime::component::Resource::new_own(view.rep()),
        wit_key("obj_missing", "0"),
    )
    .expect("host call");
    assert!(
        unknown_object.is_none(),
        "unknown object key must return None, got a config resource"
    );

    // A malformed region-id string is also an unknown key, not a fallback.
    let malformed = pspp::HostSlicePostprocessView::region_config(
        &mut context,
        wasmtime::component::Resource::new_own(view.rep()),
        wit_key("obj_a", "not-a-region-id"),
    )
    .expect("host call");
    assert!(
        malformed.is_none(),
        "malformed region id must return None, got a config resource"
    );
}
