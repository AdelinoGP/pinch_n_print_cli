//! WASM guest shim for fan-mover module.
//! Re-exports the #[slicer_module]-decorated type so the macro-generated
//! component exports are included in the wasm32 build.

use fan_mover::FanMover;
