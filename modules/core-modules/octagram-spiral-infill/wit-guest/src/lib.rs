//! Component-model guest wrapper for `octagram-spiral-infill`.
//!
//! Exists solely to compile the real `octagram-spiral-infill` crate for the
//! `wasm32-unknown-unknown` target as a `cdylib` so the
//! `#[slicer_module]`-emitted component-export module is preserved
//! in the final `.wasm`. No logic lives here.

#[allow(unused_imports)]
pub use octagram_spiral_infill::OctagramSpiralInfill;
