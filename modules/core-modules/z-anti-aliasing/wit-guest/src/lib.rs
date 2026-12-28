//! Component-model guest wrapper for `z-anti-aliasing`.
//!
//! Exists solely to compile the real `z-anti-aliasing` crate for the
//! `wasm32-unknown-unknown` target as a `cdylib` so the `#[slicer_module]`
//! emitted component-export module is preserved in the final `.wasm`.

#[allow(unused_imports)]
pub use z_anti_aliasing::ZAntiAliasing;
