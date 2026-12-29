//! Component-model guest wrapper for `billow-fuzzy-skin`.
//!
//! This crate exists only to produce a real `slicer:world-layer`
//! component binary. It compiles the real `billow-fuzzy-skin` Rust implementation for the
//! `wasm32-unknown-unknown` target as a `cdylib` so the `#[slicer_module]`-emitted
//! exports are pulled into the final `.wasm`.

#[allow(unused_imports)]
pub use billow_fuzzy_skin::BillowFuzzySkin;
