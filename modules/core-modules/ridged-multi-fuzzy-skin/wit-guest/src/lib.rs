//! Component-model guest wrapper for `ridged-multi-fuzzy-skin`.
//!
//! This crate exists only to produce a real `slicer:world-layer`
//! component binary. It compiles the real `ridged-multi-fuzzy-skin` Rust implementation for the
//! `wasm32-unknown-unknown` target as a `cdylib` so the `#[slicer_module]`-emitted
//! exports are pulled into the final `.wasm`.

#[allow(unused_imports)]
pub use ridged_multi_fuzzy_skin::RidgedMultiFuzzySkin;
