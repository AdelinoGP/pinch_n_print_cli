// Re-export shim: the boundary-connect engine relocated to `slicer-path-connect`
// (packet orca-feature-gaps_61, ADR-0025). Keep `infill_linker::graph::*`
// paths resolving unchanged for orchestrate.rs, property_tests.rs and tests.
pub use slicer_path_connect::graph::*;
