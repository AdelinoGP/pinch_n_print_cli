//! Library surface for `pnp_cli` — exposed so integration tests can call
//! scaffolding functions directly without going through the binary.

pub mod frontend_rpc;
pub mod io;
pub mod module_new;
pub mod plugin_cmd;
pub mod profile_cmd;
pub mod support_preview;
pub mod visual_debug;
pub mod visual_debug_v2;
