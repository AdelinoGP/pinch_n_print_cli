//! Component-model guest wrapper for `lateral-honeycomb-infill`.
//!
//! Exists solely to compile the real `lateral-honeycomb-infill` crate for the
//! `wasm32-unknown-unknown` target as a `cdylib` so the
//! `#[slicer_module]`-emitted component-export module is preserved
//! in the final `.wasm`. No logic lives here.

#[allow(unused_imports)]
pub use lateral_honeycomb_infill::LateralHoneycombInfill;
