//! `wasm32` transport adapter over [`slicer_frontend`] with the linked
//! integrated-module tier.
//!
//! The crate is the `wasm-bindgen` counterpart to the native `pnp_cli`
//! subprocess transport:
//!
//! - **Integrated modules only** — the engine embeds the complete core module
//!   tier ([`slicer_integrated_modules::integrated_registrations`]); external
//!   `.wasm` guest components and filesystem module directories are rejected.
//! - **In-memory only** — models arrive as bytes and config values arrive in
//!   the request JSON; no `std::fs` or `std::process` is touched on `wasm32`.
//! - **Streaming progress** — runtime progress events fan out through a
//!   thread-safe queue and are delivered to the frontend event callback as
//!   versioned [`slicer_frontend::FrontendEvent`]s.
//! - **Cooperative cancellation** — [`PnpEngine::cancel_token`] shares the
//!   atomic cancel flag checked by the slicing pipeline.
//! - **Optional multi-threading** — the `threads` feature wires
//!   `wasm-bindgen-rayon`'s `initThreadPool` (requires nightly
//!   `+atomics,+bulk-memory,+mutable-globals`; built by `cargo xtask build-wasm`).
//! - **Optional SCAD** — the `scad` feature enables in-memory OpenSCAD
//!   inspection/evaluation through `slicer-model-io/scad`.

#![warn(missing_docs)]
#![warn(unused_imports)]
#![warn(unused_must_use)]

mod backend;
#[cfg(target_arch = "wasm32")]
mod bindings;
mod emit;
mod engine;

pub use emit::{progress_event_to_frontend, QueueEmitter};
pub use engine::{CancelToken, PnpEngine};
