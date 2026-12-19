//! Host service wrappers.
//!
//! These wrappers are the SDK-side entry points that mirror the WIT
//! `host-services` interface (see `wit/host-api.wit` and
//! `crates/slicer-runtime/src/wit_host.rs`). They are no longer silent
//! placeholders — each wrapper either performs the same work the host
//! does on the WASM boundary, or returns an explicit, observable signal
//! when the underlying service is unavailable.
//!
//! Specifically:
//! - Logging is forwarded to the host's WIT `log` import on `wasm32`
//!   (the guest target). On native targets it is routed through an
//!   installable thread-local sink that defaults to writing to `stderr`;
//!   tests install a capture sink to assert log behavior.
//! - Geometry helpers (`clip_polygons`, `offset_polygons`,
//!   `simplify_polygon`) delegate to `slicer_core::polygon_ops`, the same
//!   crate the host uses, ensuring SDK and host produce identical results.
//! - Mesh queries (`raycast_z_down`, `surface_normal_at`, `object_bounds`)
//!   route through an optional thread-local [`MeshSource`]. When no source
//!   is installed, ray/normal queries return `None` (the documented
//!   "no surface found" signal) and `object_bounds` returns
//!   `Err(HostUnavailable)` instead of a meaningless zero box.
//! - Timestamps come from a monotonic process-start `Instant`, matching
//!   the host's per-call deterministic profiling baseline.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::Instant;

#[cfg(target_arch = "wasm32")]
use slicer_ir::Point2;
use slicer_ir::{BoundingBox3, ExPolygon, Point3, Polygon};

#[cfg(target_arch = "wasm32")]
mod __sdk_host_services_import {
    ::wit_bindgen::generate!({
        inline: r#"
package slicer:sdk-host-services-helper;

package slicer:types {
    interface geometry {
        record point2 { x: s64, y: s64 }
        record point3 { x: f32, y: f32, z: f32 }
        record bounding-box3 { min: point3, max: point3 }
        record polygon { points: list<point2> }
        record ex-polygon { contour: polygon, holes: list<polygon> }
    }
}

package slicer:common {
    interface host-services {
        use slicer:types/geometry.{point3, bounding-box3, ex-polygon, polygon};
        type object-id = string;
        enum clip-operation { union, intersection, difference, xor }
        enum offset-join-type { miter, round, square }
        raycast-z-down: func(object-id: object-id, x: f32, y: f32, start-z: f32) -> option<f32>;
        surface-normal-at: func(object-id: object-id, x: f32, y: f32, z: f32) -> option<point3>;
        object-bounds: func(object-id: object-id) -> bounding-box3;
        clip-polygons: func(subject: list<ex-polygon>, clip: list<ex-polygon>, op: clip-operation) -> list<ex-polygon>;
        offset-polygons: func(polygons: list<ex-polygon>, delta-mm: f32, join: offset-join-type, arc-tolerance-mm: f32, miter-limit: option<f32>) -> list<ex-polygon>;
        hatch-areas: func(areas: list<ex-polygon>, spacing-mm: f32, angle-degrees: f32) -> list<polygon>;
        simplify-polygon: func(polygon: polygon, tolerance-mm: f32) -> polygon;
        now-us: func() -> u64;
        tool-count: func() -> u32;
        extruder-count: func() -> u32;
        extruder-for-tool: func(tool-index: u32) -> option<u32>;
        canonical-lightning-width: func(object-id: object-id) -> option<f64>;
    }
}

world sdk-host-services {
    import slicer:common/host-services;
}

"#,
        world: "sdk-host-services",
        generate_all,
    });

    use slicer::types::geometry as g;

    pub fn to_wit_polygon(p: &slicer_ir::Polygon) -> g::Polygon {
        g::Polygon {
            points: p
                .points
                .iter()
                .map(|pt| g::Point2 { x: pt.x, y: pt.y })
                .collect(),
        }
    }

    pub fn from_wit_polygon(p: &g::Polygon) -> slicer_ir::Polygon {
        slicer_ir::Polygon {
            points: p
                .points
                .iter()
                .map(|pt| slicer_ir::Point2 { x: pt.x, y: pt.y })
                .collect(),
        }
    }

    pub fn to_wit_expolygon(e: &slicer_ir::ExPolygon) -> g::ExPolygon {
        g::ExPolygon {
            contour: to_wit_polygon(&e.contour),
            holes: e.holes.iter().map(to_wit_polygon).collect(),
        }
    }

    pub fn from_wit_expolygon(e: &g::ExPolygon) -> slicer_ir::ExPolygon {
        slicer_ir::ExPolygon {
            contour: from_wit_polygon(&e.contour),
            holes: e.holes.iter().map(from_wit_polygon).collect(),
        }
    }

    pub fn to_wit_clip_op(
        op: super::ClipOperation,
    ) -> slicer::common::host_services::ClipOperation {
        use slicer::common::host_services::ClipOperation as W;
        match op {
            super::ClipOperation::Union => W::Union,
            super::ClipOperation::Intersection => W::Intersection,
            super::ClipOperation::Difference => W::Difference,
            super::ClipOperation::Xor => W::Xor,
        }
    }

    pub fn to_wit_join(
        join: super::OffsetJoinType,
    ) -> slicer::common::host_services::OffsetJoinType {
        use slicer::common::host_services::OffsetJoinType as W;
        match join {
            super::OffsetJoinType::Miter => W::Miter,
            super::OffsetJoinType::Round => W::Round,
            super::OffsetJoinType::Square => W::Square,
        }
    }
}

/// Generates open, parallel hatch lines clipped to polygon areas.
#[must_use]
pub fn hatch_areas(areas: &[ExPolygon], spacing_mm: f32, angle_degrees: f32) -> Vec<Polygon> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        slicer_core::polygon_ops::hatch_areas(areas, spacing_mm, angle_degrees)
            .into_iter()
            .map(|l| Polygon {
                points: vec![l.start, l.end],
            })
            .collect()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let areas = areas
            .iter()
            .map(__sdk_host_services_import::to_wit_expolygon)
            .collect::<Vec<_>>();
        __sdk_host_services_import::slicer::common::host_services::hatch_areas(
            &areas,
            spacing_mm,
            angle_degrees,
        )
        .into_iter()
        .map(|p| Polygon {
            points: p
                .points
                .into_iter()
                .map(|p| Point2 { x: p.x, y: p.y })
                .collect(),
        })
        .collect()
    }
}

/// Wall emission sequence, mirroring
/// `slicer_core::perimeter_utils::WallSequence`. Re-exported here so
/// module authors can refer to the SDK's host-side `ArachneParams.wall_sequence`
/// field without taking a direct dependency on `slicer-core` (which is
/// `host-algos`-gated and unavailable on `wasm32` guest builds — the
/// `WallSequence` type itself is plain data, so the re-export is safe on
/// both targets).
pub use slicer_core::perimeter_utils::WallSequence;

/// Log levels accepted by [`log`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    /// Verbose trace diagnostics.
    Trace,
    /// Debug diagnostics.
    Debug,
    /// Informational diagnostics.
    Info,
    /// Warning diagnostics.
    Warn,
    /// Error diagnostics.
    Error,
}

impl LogLevel {
    /// Returns the canonical lower-case label used by the host
    /// (matches `wit_host::hs::LogLevel` mapping).
    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Trace => "trace",
            LogLevel::Debug => "debug",
            LogLevel::Info => "info",
            LogLevel::Warn => "warn",
            LogLevel::Error => "error",
        }
    }
}

/// Polygon clipping operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipOperation {
    /// Merge all input areas.
    Union,
    /// Keep only overlap between subject and clip sets.
    Intersection,
    /// Subtract clip set from subject set.
    Difference,
    /// Keep non-overlapping portions.
    Xor,
}

/// Join type for polygon offset operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffsetJoinType {
    /// Miter joins.
    Miter,
    /// Round joins.
    Round,
    /// Square joins.
    Square,
}

/// Returned by host services that require backing data the SDK was not
/// given (typically mesh data for `object_bounds`). Callers MUST treat
/// this as a contract failure rather than silently substituting a zero
/// or default value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostUnavailable {
    /// Name of the missing service or backing data source.
    pub service: &'static str,
    /// Identifier the caller asked about (e.g. an object id).
    pub subject: String,
}

impl std::fmt::Display for HostUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "host service '{}' is unavailable for '{}': install a backing source via slicer_sdk::host::test_support",
            self.service, self.subject
        )
    }
}

impl std::error::Error for HostUnavailable {}

// ── Logging sink ────────────────────────────────────────────────────────

thread_local! {
    static LOG_CAPTURE: RefCell<Option<Vec<(LogLevel, String)>>> = const { RefCell::new(None) };
}

/// Logs a message with the requested level.
///
/// On native targets: if a capture sink is installed via
/// [`test_support::install_log_capture`], the message is appended there;
/// otherwise the message is written to `stderr`. Module unit tests run on this
/// path and need no runtime.
///
/// On wasm32 the call is forwarded to the host through the
/// `slicer:common/host-services#log` WIT import — mirroring [`medial_axis`]'s
/// own native-vs-wasm32 split. Guests build for `wasm32-unknown-unknown` (no
/// WASI), so the native `eprintln!`/thread-local path is a total no-op inside a
/// guest; without this arm the WIT import was never called and every module log
/// was silently discarded before reaching `hs::Host::log` on the host side.
pub fn log(level: LogLevel, message: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        LOG_CAPTURE.with(|cell| {
            if let Some(buf) = cell.borrow_mut().as_mut() {
                buf.push((level, message.to_string()));
                return;
            }
            eprintln!("[{}] {}", level.as_str(), message);
        });
    }
    #[cfg(target_arch = "wasm32")]
    {
        // Self-contained mini WIT world scoped to just this one function, as
        // with `medial_axis`'s equivalent inline binding: it does not depend on
        // the full world generated by the `#[slicer_module]` macro (private
        // inner module, not accessible from this crate). Component imports
        // resolve structurally against the real host runtime's
        // `slicer:common/host-services` interface, so only the wire shape has
        // to match the canonical `log-level` enum and `log` signature in
        // `crates/slicer-schema/wit/deps/common.wit`.
        #[allow(dead_code)]
        mod __sdk_host_log_import {
            ::wit_bindgen::generate!({
                inline: r#"
package slicer:sdk-log-helper;

package slicer:common {
    interface host-services {
        enum log-level { trace, debug, info, warn, error }
        log: func(level: log-level, message: string);
    }
}

world sdk-log {
    import slicer:common/host-services;
}
"#,
                world: "sdk-log",
                generate_all,
            });
        }

        let wit_level = match level {
            LogLevel::Trace => {
                __sdk_host_log_import::slicer::common::host_services::LogLevel::Trace
            }
            LogLevel::Debug => {
                __sdk_host_log_import::slicer::common::host_services::LogLevel::Debug
            }
            LogLevel::Info => __sdk_host_log_import::slicer::common::host_services::LogLevel::Info,
            LogLevel::Warn => __sdk_host_log_import::slicer::common::host_services::LogLevel::Warn,
            LogLevel::Error => {
                __sdk_host_log_import::slicer::common::host_services::LogLevel::Error
            }
        };
        __sdk_host_log_import::slicer::common::host_services::log(wit_level, message);
    }
}

/// Logs a trace message.
pub fn log_trace(message: &str) {
    log(LogLevel::Trace, message);
}

/// Logs a debug message.
pub fn log_debug(message: &str) {
    log(LogLevel::Debug, message);
}

/// Logs an informational message.
pub fn log_info(message: &str) {
    log(LogLevel::Info, message);
}

/// Logs a warning message.
pub fn log_warn(message: &str) {
    log(LogLevel::Warn, message);
}

/// Logs an error message.
pub fn log_error(message: &str) {
    log(LogLevel::Error, message);
}

// ── Mesh source injection ───────────────────────────────────────────────

/// Backing source for mesh queries (`raycast_z_down`, `surface_normal_at`,
/// `object_bounds`). Installed via [`test_support::install_mesh_source`]
/// for tests; production embedders install a real implementation that
/// reads from the host's MeshIR.
pub trait MeshSource: Send + Sync + 'static {
    /// Cast a ray from `(x, y, start_z)` straight down `-Z`. Returns the
    /// hit Z if any, `None` if no surface is hit.
    fn raycast_z_down(&self, object_id: &str, x: f32, y: f32, start_z: f32) -> Option<f32>;
    /// Returns the surface normal at the given world-space point, if known.
    fn surface_normal_at(&self, object_id: &str, x: f32, y: f32, z: f32) -> Option<Point3>;
    /// Returns axis-aligned object bounds (mm) or `None` if the object is
    /// unknown to the source.
    fn object_bounds(&self, object_id: &str) -> Option<BoundingBox3>;
}

thread_local! {
    static MESH_SOURCE: RefCell<Option<Box<dyn MeshSource>>> = const { RefCell::new(None) };
}

fn with_mesh_source<R>(f: impl FnOnce(Option<&dyn MeshSource>) -> R) -> R {
    MESH_SOURCE.with(|cell| {
        let borrow = cell.borrow();
        f(borrow.as_deref())
    })
}

/// Casts a vertical ray downward against an object mesh.
///
/// Returns `Some(z)` for a hit, `None` for "no surface found" — the
/// documented signal callers must already handle. When no [`MeshSource`]
/// is installed, returns `None`.
#[must_use]
pub fn raycast_z_down(object_id: &str, x: f32, y: f32, start_z: f32) -> Option<f32> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        with_mesh_source(|src| src.and_then(|s| s.raycast_z_down(object_id, x, y, start_z)))
    }
    #[cfg(target_arch = "wasm32")]
    {
        __sdk_host_services_import::slicer::common::host_services::raycast_z_down(
            object_id, x, y, start_z,
        )
    }
}

/// Queries the surface normal at a 3D point. `None` when unknown or when
/// no [`MeshSource`] is installed.
#[must_use]
pub fn surface_normal_at(object_id: &str, x: f32, y: f32, z: f32) -> Option<Point3> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        with_mesh_source(|src| src.and_then(|s| s.surface_normal_at(object_id, x, y, z)))
    }
    #[cfg(target_arch = "wasm32")]
    {
        __sdk_host_services_import::slicer::common::host_services::surface_normal_at(
            object_id, x, y, z,
        )
        .map(|p| Point3 {
            x: p.x,
            y: p.y,
            z: p.z,
        })
    }
}

/// Returns axis-aligned object bounds in millimeters, or
/// `Err(HostUnavailable)` when no [`MeshSource`] is installed (or the
/// source does not know the object). This replaces the previous silent
/// zero-box no-op so callers cannot accidentally proceed with bogus
/// bounds.
pub fn object_bounds(object_id: &str) -> Result<BoundingBox3, HostUnavailable> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        with_mesh_source(|src| {
            src.and_then(|s| s.object_bounds(object_id))
                .ok_or_else(|| HostUnavailable {
                    service: "object_bounds",
                    subject: object_id.to_string(),
                })
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        let bb =
            __sdk_host_services_import::slicer::common::host_services::object_bounds(object_id);
        Ok(BoundingBox3 {
            min: Point3 {
                x: bb.min.x,
                y: bb.min.y,
                z: bb.min.z,
            },
            max: Point3 {
                x: bb.max.x,
                y: bb.max.y,
                z: bb.max.z,
            },
        })
    }
}

// ── Geometry (delegates to slicer-core, the same backing the host uses) ─

fn to_core_clip_op(op: ClipOperation) -> slicer_core::polygon_ops::ClipOperation {
    match op {
        ClipOperation::Union => slicer_core::polygon_ops::ClipOperation::Union,
        ClipOperation::Intersection => slicer_core::polygon_ops::ClipOperation::Intersection,
        ClipOperation::Difference => slicer_core::polygon_ops::ClipOperation::Difference,
        ClipOperation::Xor => slicer_core::polygon_ops::ClipOperation::Xor,
    }
}

fn to_core_join(join: OffsetJoinType) -> slicer_core::polygon_ops::OffsetJoinType {
    match join {
        OffsetJoinType::Miter => slicer_core::polygon_ops::OffsetJoinType::Miter,
        OffsetJoinType::Round => slicer_core::polygon_ops::OffsetJoinType::Round,
        OffsetJoinType::Square => slicer_core::polygon_ops::OffsetJoinType::Square,
    }
}

/// Applies host-side polygon clipping. Backed by the same Clipper2
/// implementation the host uses on the WASM boundary
/// (`slicer_core::polygon_ops::clip_polygons`).
#[must_use]
pub fn clip_polygons(
    subject: &[ExPolygon],
    clip: &[ExPolygon],
    op: ClipOperation,
) -> Vec<ExPolygon> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        slicer_core::polygon_ops::clip_polygons(subject, clip, to_core_clip_op(op))
    }
    #[cfg(target_arch = "wasm32")]
    {
        use __sdk_host_services_import::slicer::common::host_services as svc;
        let op = match op {
            ClipOperation::Union => svc::ClipOperation::Union,
            ClipOperation::Intersection => svc::ClipOperation::Intersection,
            ClipOperation::Difference => svc::ClipOperation::Difference,
            ClipOperation::Xor => svc::ClipOperation::Xor,
        };
        svc::clip_polygons(
            &subject
                .iter()
                .map(__sdk_host_services_import::to_wit_expolygon)
                .collect::<Vec<_>>(),
            &clip
                .iter()
                .map(__sdk_host_services_import::to_wit_expolygon)
                .collect::<Vec<_>>(),
            op,
        )
        .iter()
        .map(__sdk_host_services_import::from_wit_expolygon)
        .collect()
    }
}

/// Applies host-side polygon offsetting. Backed by
/// `slicer_core::polygon_ops::offset`.
#[must_use]
pub fn offset_polygons(
    polygons: &[ExPolygon],
    delta_mm: f32,
    join: OffsetJoinType,
    arc_tolerance_mm: f32,
) -> Vec<ExPolygon> {
    offset_polygons_with_optional_miter_limit(polygons, delta_mm, join, arc_tolerance_mm, None)
}

/// Applies host-side polygon offsetting with an explicit Clipper miter limit.
#[must_use]
pub fn offset_polygons_with_miter_limit(
    polygons: &[ExPolygon],
    delta_mm: f32,
    join: OffsetJoinType,
    arc_tolerance_mm: f32,
    miter_limit: f32,
) -> Vec<ExPolygon> {
    offset_polygons_with_optional_miter_limit(
        polygons,
        delta_mm,
        join,
        arc_tolerance_mm,
        Some(miter_limit),
    )
}

fn offset_polygons_with_optional_miter_limit(
    polygons: &[ExPolygon],
    delta_mm: f32,
    join: OffsetJoinType,
    arc_tolerance_mm: f32,
    miter_limit: Option<f32>,
) -> Vec<ExPolygon> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        match miter_limit {
            Some(miter_limit) => slicer_core::polygon_ops::offset_with_miter_limit(
                polygons,
                delta_mm,
                to_core_join(join),
                miter_limit,
                arc_tolerance_mm,
            ),
            None => slicer_core::polygon_ops::offset(
                polygons,
                delta_mm,
                to_core_join(join),
                arc_tolerance_mm,
            ),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        use __sdk_host_services_import::slicer::common::host_services as svc;
        let join = match join {
            OffsetJoinType::Miter => svc::OffsetJoinType::Miter,
            OffsetJoinType::Round => svc::OffsetJoinType::Round,
            OffsetJoinType::Square => svc::OffsetJoinType::Square,
        };
        let polygons = polygons
            .iter()
            .map(__sdk_host_services_import::to_wit_expolygon)
            .collect::<Vec<_>>();
        svc::offset_polygons(&polygons, delta_mm, join, arc_tolerance_mm, miter_limit)
            .iter()
            .map(__sdk_host_services_import::from_wit_expolygon)
            .collect()
    }
}

/// Simplifies a polygon ring to a Douglas-Peucker tolerance given in
/// millimetres, mirroring the host's `simplify_polygon` impl.
///
/// `tolerance_mm > 0.0` runs Douglas-Peucker; zero, negative and `NaN`
/// tolerances take the exact collinear drop. Both branches live in the
/// shared owner `slicer_core::polygon_ops::simplify_polygon_mm`, so the
/// native arm, the wasm arm (through the host) and the host impl cannot
/// drift apart.
#[must_use]
pub fn simplify_polygon(polygon: &Polygon, tolerance_mm: f32) -> Polygon {
    #[cfg(target_arch = "wasm32")]
    {
        let polygon = __sdk_host_services_import::slicer::common::host_services::simplify_polygon(
            &__sdk_host_services_import::to_wit_polygon(polygon),
            tolerance_mm,
        );
        return __sdk_host_services_import::from_wit_polygon(&polygon);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        slicer_core::polygon_ops::simplify_polygon_mm(polygon, tolerance_mm)
    }
}

// ── Medial axis (host-only Voronoi; cfg-split native vs wasm32) ─────────

/// Compute the medial axis (centerline) of an [`ExPolygon`] returning
/// variable-width [`ThickPolyline`] chains.
///
/// On native targets this delegates directly to
/// `slicer_core::medial_axis::medial_axis` (host-algos feature, available
/// via the target-specific dep in Cargo.toml).  On wasm32 targets the
/// boostvoronoi implementation is unavailable so the call is forwarded to
/// the host through the `slicer:common/host-services#medial-axis` WIT import.
pub fn medial_axis(
    input: &ExPolygon,
    min_width: f32,
    max_width: f32,
) -> Result<Vec<slicer_ir::ThickPolyline>, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        slicer_core::medial_axis::medial_axis(input, min_width, max_width)
            .map_err(|e| format!("{:?}", e))
    }
    #[cfg(target_arch = "wasm32")]
    {
        // On wasm32, invoke the host import generated by wit-bindgen.
        // We generate a minimal import-only binding here so we can call
        // host-services::medial-axis without depending on the full world
        // generated by the #[slicer_module] macro (which lives in a private
        // inner module and is not accessible from this crate).
        #[allow(dead_code)]
        mod __sdk_host_medial_axis_import {
            ::wit_bindgen::generate!({
                inline: r#"
package slicer:sdk-medial-axis-helper;

package slicer:types {
    interface geometry {
        record point2 { x: s64, y: s64 }
        record point3 { x: f32, y: f32, z: f32 }
        record point3-with-width { x: f32, y: f32, z: f32, width: f32, flow-factor: f32, overhang-quartile: option<u8>, dist-to-top-mm: f32, overhang-distance-mm: option<f32> }
        record bounding-box2 { min: point2, max: point2 }
        record bounding-box3 { min: point3, max: point3 }
        record polygon       { points: list<point2> }
        record ex-polygon    { contour: polygon, holes: list<polygon> }
        record extrusion-path3d { points: list<point3-with-width>, role: extrusion-role, speed-factor: f32 }
        variant extrusion-role {
            outer-wall, inner-wall, thin-wall,
            top-solid-infill, bottom-solid-infill, sparse-infill,
            support-material, support-interface,
            ironing, bridge-infill, wipe-tower, gap-fill, custom(string),
        }
        record semver { major: u32, minor: u32, patch: u32 }
        record point2-with-width { x: f32, y: f32, width: f32 }
        record thick-polyline { points: list<point2-with-width> }
    }
}

package slicer:common {
    interface host-services {
        use slicer:types/geometry.{ex-polygon, thick-polyline};
        medial-axis: func(input: ex-polygon, min-width: f32, max-width: f32) -> result<list<thick-polyline>, string>;
    }
}

world sdk-medial-axis {
    import slicer:common/host-services;
}
"#,
                world: "sdk-medial-axis",
                generate_all,
            });
        }

        // Build WIT ex-polygon from slicer_ir::ExPolygon
        let wit_input = __sdk_host_medial_axis_import::slicer::types::geometry::ExPolygon {
            contour: __sdk_host_medial_axis_import::slicer::types::geometry::Polygon {
                points: input
                    .contour
                    .points
                    .iter()
                    .map(
                        |p| __sdk_host_medial_axis_import::slicer::types::geometry::Point2 {
                            x: p.x,
                            y: p.y,
                        },
                    )
                    .collect(),
            },
            holes: input
                .holes
                .iter()
                .map(
                    |h| __sdk_host_medial_axis_import::slicer::types::geometry::Polygon {
                        points: h
                            .points
                            .iter()
                            .map(|p| {
                                __sdk_host_medial_axis_import::slicer::types::geometry::Point2 {
                                    x: p.x,
                                    y: p.y,
                                }
                            })
                            .collect(),
                    },
                )
                .collect(),
        };

        let result = __sdk_host_medial_axis_import::slicer::common::host_services::medial_axis(
            &wit_input, min_width, max_width,
        );

        result.map(|polylines| {
            polylines
                .into_iter()
                .map(|tp| slicer_ir::ThickPolyline {
                    points: tp
                        .points
                        .into_iter()
                        .map(|p| slicer_ir::Point2WithWidth {
                            x: p.x,
                            y: p.y,
                            width: p.width,
                        })
                        .collect(),
                })
                .collect()
        })
    }
}

// ── Arachne wall generation (host-only Voronoi/SKT; cfg-split native vs wasm32) ─

/// Parameters for [`generate_arachne_walls`], mirroring
/// `slicer_core::arachne::pipeline::ArachneParams` field-for-field.
///
/// Defined locally rather than re-exported from `slicer_core`:
/// `slicer_core::arachne::pipeline` (and the `skeletal_trapezoidation`/
/// `beading` stack it orchestrates) is gated behind the `host-algos`
/// feature, which `crates/slicer-sdk/Cargo.toml` enables only for this
/// crate's native target (`cfg(not(target_arch = "wasm32"))`) — the wasm32
/// guest build has no such type to alias. Matches [`medial_axis`]'s own
/// native-vs-wasm32 type-boundary handling (that function's inputs/outputs
/// happen to be plain `slicer_ir` types available on both targets, so it
/// needed no equivalent mirror struct; `ArachneParams` does, since its
/// canonical home is host-algos-gated).
///
/// Every distance/width field is in millimeters, matching
/// `slicer_core::arachne::pipeline::ArachneParams`'s own convention.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArachneParams {
    /// Nominal wall width (mm).
    pub optimal_width: f64,
    /// Target width for the outermost/innermost bead (mm).
    pub preferred_bead_width_outer: f64,
    /// Maximum bead count the composed beading strategy will ever request.
    pub max_bead_count: u32,
    /// Gaussian decay radius (bead-count units) for the base distribution
    /// strategy.
    pub distribution_count: u32,
    /// Whisker-dissolve length budget (mm) for the centrality filter.
    pub transition_filter_dist: f64,
    /// Depth floor (mm) for the centrality filter.
    pub min_central_distance: f64,
    /// Visvalingam-Whyatt width-weighted area threshold (mm²) for toolpath
    /// simplification.
    /// Length-factor multiplier for the small-line removal threshold.
    pub min_length_factor: f64,
    /// Nominal width (mm) used by the small-line removal threshold.
    pub min_width: f64,
    /// Gates whether the composed beading-strategy stack's thin-wall
    /// decorator (`WideningBeadingStrategy`) is wrapped in at all. Maps to
    /// the `detect_thin_wall` config key (packet 112, Step 9C).
    pub print_thin_walls: bool,
    /// Threshold (mm) below which the thin-wall decorator reports no beads
    /// at all. Maps to the `min_feature_size` config key.
    pub min_feature_size: f64,
    /// Minimum bead width (mm) the thin-wall decorator clamps its emitted
    /// bead up to. Maps to the `min_bead_width` config key.
    pub min_bead_width: f64,
    /// Layer height (mm). Used by `create_stack` to convert the bead-width
    /// spacings back to extrusion widths for the canonical middle-threshold
    /// denominators.
    pub layer_height: f64,
    /// Transition-ramp length (mm) for the base distribution strategy. Maps
    /// to the `wall_transition_length` config key.
    pub wall_transition_length: f64,
    /// Transition angle (radians) used by beading strategies that reject a
    /// transition when the turn exceeds this angle. Converted from the
    /// `wall_transition_angle` config key (degrees) by
    /// `arachne_params_from_config`.
    pub wall_transition_angle: f64,
    /// Minimum bead width (mm) for the initial layer, overriding the general
    /// thin-wall clamp where the strategy supports layer-specific output.
    /// Maps to the `initial_layer_min_bead_width` config key.
    pub initial_layer_min_bead_width: f64,
    /// Inward offset (mm) applied to the outer wall's toolpath location.
    /// Maps to the `outer_wall_offset` config key.
    pub outer_wall_offset: f64,
    /// Whether this run corresponds to the initial layer, which lets layer-
    /// aware beading strategies override `min_output_width` with
    /// `initial_layer_min_bead_width`.
    pub is_initial_layer: bool,
    /// Whether this run corresponds to the bottom layer of the object (layer
    /// index 0 in object coordinates). Mirrors `is_initial_layer` but kept
    /// distinct (per packet 152): the classic "first/last layer" small-line
    /// threshold keys on this alone. Both fire on layer 0.
    pub is_bottom_layer: bool,
    /// Whether this run corresponds to the topmost shell of the object
    /// (`top_shell_index == Some(0)`, Orca's `upper_slices == nullptr`).
    /// Region metadata, not a layer-wide property — only meaningful in the
    /// per-region module path. Combined with `is_bottom_layer` it derives
    /// `is_top_or_bottom_layer` for the G10 lenient small-line threshold.
    pub is_topmost_layer: bool,
    /// Squared distance gate (mm²) from meshfix_maximum_resolution.
    pub smallest_line_segment_squared: f64,
    /// Squared error distance gate (mm²) from meshfix_maximum_deviation.
    pub allowed_error_distance_squared: f64,
    /// Area deviation threshold (mm²) for near-colinear fast-path guard.
    pub maximum_extrusion_area_deviation: f64,
    /// Wall emission sequence, matching the core Arachne pipeline.
    pub wall_sequence: WallSequence,
}

impl Default for ArachneParams {
    /// Mirrors `slicer_core::arachne::pipeline::ArachneParams::default()`
    /// exactly (see that type's own doc comment for the rationale behind
    /// each default value).
    fn default() -> Self {
        Self {
            optimal_width: 0.4,
            preferred_bead_width_outer: 0.4,
            max_bead_count: 9,
            distribution_count: 1,
            transition_filter_dist: 0.1,
            min_central_distance: 0.0,
            min_length_factor: 0.5,
            min_width: 0.4,
            print_thin_walls: false,
            min_feature_size: 0.1,
            min_bead_width: 0.34,
            layer_height: 0.2,
            wall_transition_length: 0.4,
            wall_transition_angle: 10.0_f64.to_radians(),
            initial_layer_min_bead_width: 0.34,
            outer_wall_offset: 0.0,
            is_initial_layer: false,
            is_bottom_layer: false,
            is_topmost_layer: false,
            smallest_line_segment_squared: 0.0025,
            allowed_error_distance_squared: 0.000025,
            // 2e-6 mm², derived from canonical's `scaled<coord_t>(2.)`; must
            // stay in step with `ArachneParams::default` in
            // `crates/slicer-core/src/arachne/pipeline.rs`, which carries the
            // full derivation.
            maximum_extrusion_area_deviation: 2e-6,
            wall_sequence: WallSequence::InnerOuter,
        }
    }
}

/// Runs the full Arachne beading-strategy pipeline over `polygons`, producing
/// variable-width wall [`slicer_ir::ExtrusionLine`]s.
///
/// On native targets this delegates directly to
/// `slicer_core::arachne::pipeline::run_arachne_pipeline` (host-algos
/// feature). On wasm32 targets the voronoi/SKT stack is unavailable so the
/// call is forwarded to the host through the
/// `slicer:common/host-services#generate-arachne-walls` WIT import —
/// mirroring [`medial_axis`]'s own native-vs-wasm32 split.
pub fn generate_arachne_walls(
    polygons: &[ExPolygon],
    params: &ArachneParams,
) -> Result<(Vec<slicer_ir::ExtrusionLine>, Vec<slicer_ir::ExtrusionLine>), String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let core_params = slicer_core::arachne::pipeline::ArachneParams {
            optimal_width: params.optimal_width,
            preferred_bead_width_outer: params.preferred_bead_width_outer,
            max_bead_count: params.max_bead_count,
            distribution_count: params.distribution_count,
            transition_filter_dist: params.transition_filter_dist,
            min_central_distance: params.min_central_distance,
            min_length_factor: params.min_length_factor,
            min_width: params.min_width,
            print_thin_walls: params.print_thin_walls,
            min_feature_size: params.min_feature_size,
            min_bead_width: params.min_bead_width,
            layer_height: params.layer_height,
            wall_transition_length: params.wall_transition_length,
            wall_transition_angle: params.wall_transition_angle,
            initial_layer_min_bead_width: params.initial_layer_min_bead_width,
            outer_wall_offset: params.outer_wall_offset,
            is_initial_layer: params.is_initial_layer,
            is_bottom_layer: params.is_bottom_layer,
            is_topmost_layer: params.is_topmost_layer,
            smallest_line_segment_squared: params.smallest_line_segment_squared,
            allowed_error_distance_squared: params.allowed_error_distance_squared,
            maximum_extrusion_area_deviation: params.maximum_extrusion_area_deviation,
            wall_sequence: params.wall_sequence,
        };
        slicer_core::arachne::pipeline::run_arachne_pipeline(
            polygons,
            &core_params,
            core_params.is_initial_layer,
        )
        .map_err(|e| format!("{:?}", e))
    }
    #[cfg(target_arch = "wasm32")]
    {
        // On wasm32, invoke the host import generated by wit-bindgen. As with
        // `medial_axis`'s equivalent inline binding, this is a self-contained
        // mini WIT world scoped to just this one function — it does not
        // depend on the full world generated by the `#[slicer_module]` macro
        // (private inner module, not accessible from this crate). Component
        // imports resolve structurally against the real host runtime's
        // `slicer:common/host-services` interface, so this mini world's
        // internal organization (e.g. placing `extrusion-line` under
        // `slicer:types/geometry` here vs. `slicer:ir-handles/ir-handles` in
        // the canonical schema) does not need to match — only the wire shape
        // does.
        #[allow(dead_code)]
        mod __sdk_host_arachne_import {
            ::wit_bindgen::generate!({
                inline: r#"
package slicer:sdk-arachne-helper;

package slicer:types {
    interface geometry {
        record point2 { x: s64, y: s64 }
        record point3-with-width { x: f32, y: f32, z: f32, width: f32, flow-factor: f32, overhang-quartile: option<u8>, dist-to-top-mm: f32, overhang-distance-mm: option<f32> }
        record polygon       { points: list<point2> }
        record ex-polygon    { contour: polygon, holes: list<polygon> }
        record extrusion-junction { p: point3-with-width, perimeter-index: u32 }
        record extrusion-line { junctions: list<extrusion-junction>, inset-idx: u32, is-odd: bool, is-closed: bool }
    }
}

package slicer:common {
    interface host-services {
        use slicer:types/geometry.{ex-polygon, extrusion-line};
        enum wall-sequence { inner-outer, outer-inner, inner-outer-inner }
        record arachne-params {
            optimal-width: f32,
            preferred-bead-width-outer: f32,
            max-bead-count: u32,
            distribution-count: u32,
            transition-filter-dist: f32,
            min-central-distance: f32,
            min-length-factor: f32,
            min-width: f32,
            print-thin-walls: bool,
            min-feature-size: f32,
            min-bead-width: f32,
            layer-height: f32,
            wall-transition-length: f32,
            wall-transition-angle: f32,
            initial-layer-min-bead-width: f32,
            outer-wall-offset: f32,
            is-initial-layer: bool,
            is-bottom-layer: bool,
            is-topmost-layer: bool,
            smallest-line-segment-squared: f32,
            allowed-error-distance-squared: f32,
            maximum-extrusion-area-deviation: f32,
            wall-sequence: wall-sequence,
        }
        generate-arachne-walls: func(polygons: list<ex-polygon>, params: arachne-params) -> result<tuple<list<extrusion-line>, list<extrusion-line>>, string>;
    }
}

world sdk-arachne {
    import slicer:common/host-services;
}
"#,
                world: "sdk-arachne",
                generate_all,
            });
        }

        let wit_polygons: Vec<__sdk_host_arachne_import::slicer::types::geometry::ExPolygon> =
            polygons
                .iter()
                .map(
                    |input| __sdk_host_arachne_import::slicer::types::geometry::ExPolygon {
                        contour: __sdk_host_arachne_import::slicer::types::geometry::Polygon {
                            points: input
                                .contour
                                .points
                                .iter()
                                .map(|p| {
                                    __sdk_host_arachne_import::slicer::types::geometry::Point2 {
                                        x: p.x,
                                        y: p.y,
                                    }
                                })
                                .collect(),
                        },
                        holes: input
                            .holes
                            .iter()
                            .map(
                                |h| {
                                    __sdk_host_arachne_import::slicer::types::geometry::Polygon {
                                points: h
                                    .points
                                    .iter()
                                    .map(|p| {
                                        __sdk_host_arachne_import::slicer::types::geometry::Point2 {
                                            x: p.x,
                                            y: p.y,
                                        }
                                    })
                                    .collect(),
                            }
                                },
                            )
                            .collect(),
                    },
                )
                .collect();

        let wit_params = __sdk_host_arachne_import::slicer::common::host_services::ArachneParams {
            optimal_width: params.optimal_width as f32,
            preferred_bead_width_outer: params.preferred_bead_width_outer as f32,
            max_bead_count: params.max_bead_count,
            distribution_count: params.distribution_count,
            transition_filter_dist: params.transition_filter_dist as f32,
            min_central_distance: params.min_central_distance as f32,
            min_length_factor: params.min_length_factor as f32,
            min_width: params.min_width as f32,
            print_thin_walls: params.print_thin_walls,
            min_feature_size: params.min_feature_size as f32,
            min_bead_width: params.min_bead_width as f32,
            layer_height: params.layer_height as f32,
            wall_transition_length: params.wall_transition_length as f32,
            wall_transition_angle: params.wall_transition_angle as f32,
            initial_layer_min_bead_width: params.initial_layer_min_bead_width as f32,
            outer_wall_offset: params.outer_wall_offset as f32,
            is_initial_layer: params.is_initial_layer,
            is_bottom_layer: params.is_bottom_layer,
            is_topmost_layer: params.is_topmost_layer,
            smallest_line_segment_squared: params.smallest_line_segment_squared as f32,
            allowed_error_distance_squared: params.allowed_error_distance_squared as f32,
            maximum_extrusion_area_deviation: params.maximum_extrusion_area_deviation as f32,
            wall_sequence: match params.wall_sequence {
                WallSequence::InnerOuter => {
                    __sdk_host_arachne_import::slicer::common::host_services::WallSequence::InnerOuter
                }
                WallSequence::OuterInner => {
                    __sdk_host_arachne_import::slicer::common::host_services::WallSequence::OuterInner
                }
                WallSequence::InnerOuterInner => {
                    __sdk_host_arachne_import::slicer::common::host_services::WallSequence::InnerOuterInner
                }
            },
        };

        let result =
            __sdk_host_arachne_import::slicer::common::host_services::generate_arachne_walls(
                &wit_polygons,
                wit_params,
            );

        result.map(|(toolpaths, inner_contour)| {
            let to_ir_lines =
                |lines: Vec<__sdk_host_arachne_import::slicer::types::geometry::ExtrusionLine>| {
                    lines
                        .into_iter()
                        .map(|line| slicer_ir::ExtrusionLine {
                            junctions: line
                                .junctions
                                .into_iter()
                                .map(|j| slicer_ir::ExtrusionJunction {
                                    p: slicer_ir::Point3WithWidth {
                                        x: j.p.x,
                                        y: j.p.y,
                                        z: j.p.z,
                                        width: j.p.width,
                                        flow_factor: j.p.flow_factor,
                                        overhang_quartile: j.p.overhang_quartile,
                                        dist_to_top_mm: 0.0,
                                        overhang_distance_mm: j.p.overhang_distance_mm,
                                    },
                                    perimeter_index: j.perimeter_index,
                                })
                                .collect(),
                            inset_idx: line.inset_idx,
                            is_odd: line.is_odd,
                            is_closed: line.is_closed,
                        })
                        .collect()
                };
            (to_ir_lines(toolpaths), to_ir_lines(inner_contour))
        })
    }
}

// ── Time ────────────────────────────────────────────────────────────────

fn process_start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

/// Returns a monotonic microsecond timestamp measured from the SDK's
/// process-start `Instant`. Matches the host's per-call deterministic
/// profiling baseline (`HostExecutionContext::start_time.elapsed()`).
#[must_use]
pub fn now_us() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        process_start().elapsed().as_micros() as u64
    }
    #[cfg(target_arch = "wasm32")]
    {
        __sdk_host_services_import::slicer::common::host_services::now_us()
    }
}

// ── Tools ───────────────────────────────────────────────────────────────

/// Returns the number of configured tools/filaments for this print, minimum 1.
///
/// Use this to range-check an authored per-path tool index: an
/// `ExtrusionPath3D::tool_index` of `Some(t)` is honored by the host only when
/// `t < tool_count()` AND the two-sided authored-coloring grant holds
/// (ADR-0058) — this module's manifest must disclose `claim:authored-coloring`,
/// and the fill-role claim it holds for the region must be listed in that
/// region's `fill_authored_coloring` config key. Ungranted or out of range, the
/// value is stripped and the host falls back to its own per-region resolution
/// rather than clamping or erroring. Passing this range check is therefore
/// necessary but not sufficient for the authored tool to survive.
///
/// The count is host-computed (ADR-0075) from authored evidence, so a module
/// does **not** have to declare `filament_density` to get a truthful answer.
///
/// Off-wasm (native integrated dispatch) the host installs a
/// [`with_tool_topology`] scope around the invocation; with no scope installed
/// this returns `1` — a single-tool machine, the honest default for a context
/// with no configured filament list.
#[must_use]
pub fn tool_count() -> u32 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        TOOL_TOPOLOGY.with(|scope| scope.borrow().as_ref().map_or(1, |t| t.tool_count))
    }
    #[cfg(target_arch = "wasm32")]
    {
        __sdk_host_services_import::slicer::common::host_services::tool_count()
    }
}

/// Returns the number of physical extruders for this print, minimum 1.
///
/// Distinct from [`tool_count`]: several logical tools may share one extruder.
/// Canonical OrcaSlicer `Print::extruder_count`.
///
/// Off-wasm this reads the [`with_tool_topology`] scope and defaults to `1`.
#[must_use]
pub fn extruder_count() -> u32 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        TOOL_TOPOLOGY.with(|scope| scope.borrow().as_ref().map_or(1, |t| t.extruder_count))
    }
    #[cfg(target_arch = "wasm32")]
    {
        __sdk_host_services_import::slicer::common::host_services::extruder_count()
    }
}

/// Returns the physical extruder index that prints logical tool `tool_index`.
///
/// `None` for a tool this print does not model when the machine has more than
/// one extruder. On a single-extruder machine every tool maps to extruder 0,
/// matching canonical `Print::get_extruder_id`. This is the canonical
/// `filament_map` lookup, so a caller never has to reimplement the fallback.
///
/// Off-wasm this reads the [`with_tool_topology`] scope and defaults to the
/// single-extruder answer.
#[must_use]
pub fn extruder_for_tool(tool_index: u32) -> Option<u32> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        TOOL_TOPOLOGY.with(|scope| match scope.borrow().as_ref() {
            Some(topology) => topology.extruder_for_tool(tool_index),
            // No scope installed: the single-extruder machine, matching the
            // `tool_count` / `extruder_count` defaults.
            None => ToolTopology::single().extruder_for_tool(tool_index),
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        __sdk_host_services_import::slicer::common::host_services::extruder_for_tool(tool_index)
    }
}

/// Transport prefix for the host-computed per-object lightning widths.
pub const CANONICAL_LIGHTNING_WIDTH_PREFIX: &str = "canonical_lightning_width:";

/// Complete per-object width map installed for one native module invocation.
pub type CanonicalLightningWidths = std::collections::BTreeMap<String, f64>;

/// Return the canonical lightning width carried for `object_id`, if any.
///
/// Native integrated modules read the innermost [`with_canonical_lightning_widths`]
/// scope. WASM guests call the same `host-services` function through WIT.
#[must_use]
pub fn canonical_lightning_width(object_id: &str) -> Option<f64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        CANONICAL_LIGHTNING_WIDTHS.with(|scope| {
            scope
                .borrow()
                .as_ref()
                .and_then(|widths| widths.get(object_id).copied())
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        __sdk_host_services_import::slicer::common::host_services::canonical_lightning_width(
            object_id,
        )
    }
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    /// Innermost call-local canonical width map for this native worker.
    static CANONICAL_LIGHTNING_WIDTHS: RefCell<Option<CanonicalLightningWidths>> =
        const { RefCell::new(None) };
}

/// Install a complete per-object width map for the duration of `run` on this
/// thread. The previous map is restored on normal return and on unwind.
#[cfg(not(target_arch = "wasm32"))]
pub fn with_canonical_lightning_widths<R>(
    widths: CanonicalLightningWidths,
    run: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<CanonicalLightningWidths>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            CANONICAL_LIGHTNING_WIDTHS.with(|scope| *scope.borrow_mut() = previous);
        }
    }
    let previous = CANONICAL_LIGHTNING_WIDTHS.with(|scope| scope.borrow_mut().replace(widths));
    let _restore = Restore(previous);
    run()
}

/// WASM reads the map from `host-services`; this pass-through keeps native
/// module call sites target-independent.
#[cfg(target_arch = "wasm32")]
pub fn with_canonical_lightning_widths<R>(
    _widths: CanonicalLightningWidths,
    run: impl FnOnce() -> R,
) -> R {
    run()
}

// ── Native tool topology scope ──────────────────────────────────────────

/// Host-computed tool/extruder topology for one native module invocation.
///
/// Mirrors the two `host-services` accessors a WASM guest reaches through the
/// boundary, so a natively-linked module can call [`tool_count`],
/// [`extruder_count`] and [`extruder_for_tool`] unchanged.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolTopology {
    /// Number of logical tools, at least `1`.
    pub tool_count: u32,
    /// Number of physical extruders, at least `1`.
    pub extruder_count: u32,
    /// Zero-based extruder index for the tool at the same position.
    pub filament_map: Vec<u32>,
}

#[cfg(not(target_arch = "wasm32"))]
impl ToolTopology {
    /// Single-tool, single-extruder topology: tool 0 prints on extruder 0.
    #[must_use]
    pub fn single() -> Self {
        Self {
            tool_count: 1,
            extruder_count: 1,
            filament_map: vec![0],
        }
    }

    /// Physical extruder for `tool_index`, or `None` when this topology does
    /// not model that tool and the machine has more than one extruder.
    #[must_use]
    pub fn extruder_for_tool(&self, tool_index: u32) -> Option<u32> {
        match self.filament_map.get(usize::try_from(tool_index).ok()?) {
            Some(extruder) => Some(*extruder),
            None if self.extruder_count == 1 => Some(0),
            None => None,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for ToolTopology {
    fn default() -> Self {
        Self::single()
    }
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    /// Innermost installed topology for this thread, if any.
    static TOOL_TOPOLOGY: std::cell::RefCell<Option<ToolTopology>> =
        const { std::cell::RefCell::new(None) };
}

/// Install `topology` for the duration of `run` on this thread.
///
/// The previous value is restored on normal return *and* on unwind, so a
/// panicking module cannot leak its topology into the next invocation. Native
/// integrated dispatch wraps every module invocation in this scope, mirroring
/// what the WASM boundary gives a guest for free.
#[cfg(not(target_arch = "wasm32"))]
pub fn with_tool_topology<R>(topology: ToolTopology, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<ToolTopology>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            TOOL_TOPOLOGY.with(|scope| *scope.borrow_mut() = previous);
        }
    }
    let previous = TOOL_TOPOLOGY.with(|scope| scope.borrow_mut().replace(topology));
    let _restore = Restore(previous);
    run()
}

/// Install `topology` for the duration of `run` on this thread.
///
/// WASM guests read the host through `host-services`, so this is a pass-through
/// there; it exists so the same call compiles on both legs and a module never
/// has to branch on the target.
#[cfg(target_arch = "wasm32")]
pub fn with_tool_topology<R>(_topology: ToolTopology, run: impl FnOnce() -> R) -> R {
    run()
}

/// Host-computed tool/extruder topology for one WASM module invocation.
///
/// On `wasm32` the topology lives in the host and is reached through
/// `host-services`; this mirrored type exists so a module can name the shape
/// without a target-conditional import.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolTopology {
    /// Number of logical tools, at least `1`.
    pub tool_count: u32,
    /// Number of physical extruders, at least `1`.
    pub extruder_count: u32,
    /// Zero-based extruder index for the tool at the same position.
    pub filament_map: Vec<u32>,
}

// ── Test support ────────────────────────────────────────────────────────

/// Test hooks for installing log capture and mesh sources. Production
/// embedders install a real `MeshSource`; tests use these helpers to
/// observe wrapper behavior without crossing the WASM boundary.
pub mod test_support {
    use super::*;

    /// Install a per-thread log capture sink. Subsequent `log*` calls on
    /// this thread append to the sink instead of writing to stderr.
    pub fn install_log_capture() {
        LOG_CAPTURE.with(|cell| *cell.borrow_mut() = Some(Vec::new()));
    }

    /// Drain captured log messages and uninstall the sink.
    pub fn take_log_messages() -> Vec<(LogLevel, String)> {
        LOG_CAPTURE.with(|cell| cell.borrow_mut().take().unwrap_or_default())
    }

    /// Install a per-thread [`MeshSource`].
    pub fn install_mesh_source<S: MeshSource>(source: S) {
        MESH_SOURCE.with(|cell| *cell.borrow_mut() = Some(Box::new(source)));
    }

    /// Uninstall the per-thread mesh source.
    pub fn clear_mesh_source() {
        MESH_SOURCE.with(|cell| *cell.borrow_mut() = None);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod canonical_lightning_width_tests {
    use super::*;

    fn widths(entries: &[(&str, f64)]) -> CanonicalLightningWidths {
        entries
            .iter()
            .map(|(object_id, width)| ((*object_id).to_owned(), *width))
            .collect()
    }

    #[test]
    fn canonical_width_scope_is_nested_and_restored_after_unwind() {
        assert_eq!(canonical_lightning_width("object"), None);
        let outer = widths(&[("object", 0.675), ("other", 0.9)]);
        with_canonical_lightning_widths(outer, || {
            assert_eq!(canonical_lightning_width("object"), Some(0.675));
            assert_eq!(canonical_lightning_width("other"), Some(0.9));
            with_canonical_lightning_widths(widths(&[("object", 0.5)]), || {
                assert_eq!(canonical_lightning_width("object"), Some(0.5));
                assert_eq!(canonical_lightning_width("other"), None);
            });
            assert_eq!(canonical_lightning_width("object"), Some(0.675));

            let panicked = std::panic::catch_unwind(|| {
                with_canonical_lightning_widths(widths(&[("object", 1.2)]), || {
                    panic!("scope unwind witness");
                });
            });
            assert!(panicked.is_err());
            assert_eq!(canonical_lightning_width("object"), Some(0.675));
        });
        assert_eq!(canonical_lightning_width("object"), None);
    }

    #[test]
    fn canonical_width_scope_does_not_leak_across_worker_threads() {
        with_canonical_lightning_widths(widths(&[("object", 0.675)]), || {
            std::thread::spawn(|| {
                assert_eq!(canonical_lightning_width("object"), None);
            })
            .join()
            .expect("worker thread");
            assert_eq!(canonical_lightning_width("object"), Some(0.675));
        });
    }
}
