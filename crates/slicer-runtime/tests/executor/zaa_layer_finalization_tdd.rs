//! AC-8 (packet `orca-feature-gaps_74`): end-to-end `com.core.z-anti-aliasing`
//! on `PostPass::LayerFinalization`, including per-region `config-for-region`
//! across a two-object ramp plate.

#![allow(missing_docs)]

use crate::common::zaa_fixture::{assert_zaa_layers, run_zaa_both_legs, zaa_fixture};

#[test]
fn zaa_layer_finalization_end_to_end() {
    let fixture = zaa_fixture();
    let (native, wasm) = run_zaa_both_legs(&fixture);
    assert_zaa_layers(&native, &wasm);
}
