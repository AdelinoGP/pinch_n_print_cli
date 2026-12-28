/// Internal bridge-over-infill geometry.
pub mod bridge_over_infill;
/// Conical overhang slice-transform kernel (ungated for wasm32 guests).
pub mod conical_overhang;
/// Counterbore hole bridging (`PerimeterGenerator::process_no_bridge`).
#[cfg(feature = "host-algos")]
pub mod counterbore_bridge;
/// Elephant-foot compensation kernel (ungated for wasm32 guests).
pub mod elephant_foot;
/// Mesh analysis utilities.
#[cfg(feature = "host-algos")]
pub mod mesh_analysis;
/// Single-Z-plane cross-section helper (wraps `slice_mesh_ex`).
#[cfg(feature = "host-algos")]
pub mod mesh_cross_section;
/// Per-layer overhang quartile-band annotation.
#[cfg(feature = "host-algos")]
pub mod overhang_annotation;
/// Paint segmentation algorithms.
#[cfg(feature = "host-algos")]
pub mod paint_segmentation;
/// Hole-to-polyhole slice-transform kernel (ungated for wasm32 guests).
pub mod polyhole;
/// Pre-pass slicing routines.
#[cfg(feature = "host-algos")]
pub mod prepass_slice;
/// Pure region-mapping kernel (IR-only; no scheduler/runtime deps).
#[cfg(feature = "host-algos")]
pub mod region_mapping;
/// Support geometry computation.
#[cfg(feature = "host-algos")]
pub mod support_geometry;
/// Top-surface expansion and only-one-wall-top inner-wall replacement kernel.
/// Ungated so wasm32 perimeter guests share the exact host arithmetic.
pub mod top_surface_expansion;
/// Coupled XY size + elephant-foot slice-transform kernel (ungated for wasm32 guests).
pub mod xy_size_compensation;
/// Z Anti-Aliasing (ZAA) pure contouring kernel (ADR-0081). Ungated so wasm32
/// finalization guests share the exact host arithmetic.
pub mod z_anti_aliasing;
