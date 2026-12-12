//! TASK-109 round-trip guest: authored purely via `#[slicer_module]`.
//!
//! Demonstrates that the macro now emits real typed wit_bindgen export
//! glue for `PostPass::TextPostProcess` — no hand-rolled
//! `wit_bindgen::generate!` + `export!(Component)` block is written
//! here. When compiled to wasm32-unknown-unknown and converted via
//! `wasm-tools component new`, the resulting component implements the
//! documented `postpass-module` WIT world and round-trips the text
//! input through `PostpassModule::run_text_postprocess` with a real
//! typed `ConfigView` on the live path.

use slicer_ir::ConfigView;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::PostpassModule;

pub struct SdkPostpassTextModule;

#[slicer_module]
impl PostpassModule for SdkPostpassTextModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_text_postprocess(
        &self,
        gcode_text: &str,
        config: &ConfigView,
    ) -> Result<String, ModuleError> {
        // Round-trip proof points:
        // 1. The input text arrives typed (String from the host, seen
        //    here as &str after the macro's wit_bindgen glue).
        // 2. The ConfigView carries every declared key as typed values.
        //    Read one with a default so the test can assert that the
        //    config pathway really reached this trait body.
        // 3. ADR-0075 (AC-9): a per-tool child view survives the WIT
        //    boundary. The macro's `__slicer_adapt_config` hydrates
        //    `tool_views` by looping `host::tool_count()` and calling
        //    `config-view.for-tool(i)`, so reaching tool 1 here exercises
        //    the real component path: `host-services.tool-count`, the WIT
        //    `for-tool` call, the flat child adaptation, and the guest-side
        //    `slicer_ir::ConfigView::for_tool` that a module author writes.
        if let Some(tool_one) = config.for_tool(1) {
            if let Some(tool_prefix) = tool_one.get_string("postpass_text_prefix") {
                return Ok(format!("{tool_prefix}{gcode_text}"));
            }
        }

        let prefix = config
            .get_string("postpass_text_prefix")
            .map(|s| s.to_string())
            .unwrap_or_else(|| String::from(";; task-109 guest: "));

        Ok(format!("{prefix}{gcode_text}"))
    }
}
