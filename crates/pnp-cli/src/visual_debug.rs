#![allow(missing_docs)]

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[path = "visual_debug_gcode.rs"]
pub mod visual_debug_gcode;

// Schema 1.4.0 preparation bundle serializer (packet 06, Step 15): private
// companions that serialize the common legacy manifest plus typed preparation
// entries, without widening `Manifest`/`ImageEntry`.
#[path = "visual_debug_preparation.rs"]
pub(crate) mod visual_debug_preparation;

const VERSION: &str = "1.0.0";
/// Schema 1.1.0: adds `color_by`/`tool_color_source` on geometry
/// visualizations, and `overlays` (isolated per-event-class images +
/// manifest `overlay_events`) on `diagnostic_overlay`. A 1.0.0 request stays
/// valid and behaves exactly as before; the new options are rejected under
/// 1.0.0 (fail-closed, never silently ignored).
const VERSION_1_1: &str = "1.1.0";

/// Schema 1.2.0 (packet 247): adds the `silhouette` visualization kind
/// (one composite X-Z / Y-Z side-view image per tap) and its
/// `options.view` selector. Everything 1.1.0 accepts stays accepted;
/// `silhouette` and `view` are rejected under any earlier declared version
/// (fail-closed, never silently ignored).
const VERSION_1_2: &str = "1.2.0";

/// Schema 1.3.0 (config-scope-resolution packet 09): adds the additive
/// `scheduled_layer_zs` manifest field - the resolved layer-top Z schedule
/// behind a model-source bundle. Everything 1.2.0 accepts stays accepted;
/// the field is emitted under a declared 1.3.0 or later, so `1.0.0`/`1.1.0`/
/// `1.2.0` manifests stay byte-unchanged (the key is skipped entirely).
const VERSION_1_3: &str = "1.3.0";

/// Schema 1.4.0 (layer-module-preparation packet 06): adds the
/// [`TapSelector::Preparation`] selector class — a post-Ready committed
/// preparation snapshot, deliberately not a scheduler stage — and the
/// `preparation_geometry` visualization kind that renders it. Everything
/// 1.3.0 accepts stays accepted; both new surfaces are rejected under any
/// earlier declared version (fail-closed, never silently ignored).
pub const VERSION_1_4: &str = "1.4.0";

/// The schema 1.2.0 side-view visualization kind.
const SILHOUETTE_KIND: &str = "silhouette";

/// The schema 1.4.0 preparation-projection visualization kind. It applies
/// only to [`TapSelector::Preparation`] taps; scheduler-stage taps never
/// accept it, and preparation taps never accept a stage kind.
const PREPARATION_GEOMETRY_KIND: &str = "preparation_geometry";

/// The taps a `silhouette` visualization may be requested for (packet 247):
/// the four `CapturedIr::Slice` taps plus the support-plan tap - the
/// Z-attributable set. Every other tap is rejected with a stated reason;
/// later packets extend this list rather than bypassing validation.
/// Why a silhouette requested against a standalone final-G-code source
/// cannot honour a named tap: that source has no pipeline to tap.
const GCODE_SILHOUETTE_NO_TAPS_REASON: &str =
    "the standalone gcode source has no pipeline taps: it carries only the final toolpath,      so there is no stage capture to project";

const SILHOUETTE_TAP_STAGE_IDS: &[&str] = &[
    "Layer::Slice",
    "PrePass::SliceTransform",
    "PrePass::SlicePostProcess",
    "PrePass::PaintSegmentation",
    "PrePass::RegionMapping",
    "PrePass::OverhangAnnotation",
    "Layer::PaintRegionAnnotation",
    "PrePass::SupportGeometry",
    "PostPass::LayerFinalization",
    "PostPass::GCodeEmit",
];

/// Whether a declared schema version gets the strict typed `options` parse
/// (`deny_unknown_fields`, typed option validation). True for 1.1.0 and every
/// later supported version; a 1.0.0 request keeps the legacy loose read, and
/// an unsupported string stays `false` (fail-closed), exactly as the retired
/// equality chain answered.
fn strict_options(schema_version: &str) -> bool {
    schema_at_least(schema_version, VERSION_1_1)
}

/// The resolved silhouette projection plane name for a visualization's
/// options: `"front"` (X-Z, the default) or `"side"` (Y-Z). Unknown values
/// fail closed.
fn silhouette_view_name(view: Option<&str>) -> Result<&'static str, ValidationError> {
    match view {
        None | Some("front") => Ok("front"),
        Some("side") => Ok("side"),
        Some(other) => Err(ValidationError::InvalidSilhouetteView {
            message: format!("view must be \"front\" (X-Z) or \"side\" (Y-Z), got \"{other}\""),
        }),
    }
}

/// Why a tap outside [`SILHOUETTE_TAP_STAGE_IDS`] cannot carry a
/// silhouette. Never empty: a rejection that does not say why trains
/// callers to guess.
fn silhouette_tap_rejection_reason(tap: &str) -> String {
    match tap {
        "Layer::Perimeters" => "its captured geometry is arena-owned toolpath data with no \
             per-region layer height to attribute a Z slab to"
            .to_string(),
        "PrePass::MeshAnalysis" | "PrePass::SeamPlanning" => {
            "its capture carries no per-layer geometry, so no Z slab can be attributed to it"
                .to_string()
        }
        "PostPass::LayerFinalization" | "PostPass::GCodeEmit" => {
            "its whole-print capture would have to be re-attributed to model-layer slabs; \
             not supported by this packet"
                .to_string()
        }
        _ => format!(
            "'{tap}' is not one of the Z-attributable silhouette taps ({})",
            SILHOUETTE_TAP_STAGE_IDS.join(", ")
        ),
    }
}

/// The supported-schema rank table: each supported `schema_version` string
/// maps to its ordinal position on the version line (1.0.0 -> 0, 1.1.0 -> 1,
/// and so on). The table IS the supported set — supporting a new version
/// means adding a rank here, not extending an equality chain at every gate.
fn schema_rank(version: &str) -> Option<u8> {
    match version {
        VERSION => Some(0),
        VERSION_1_1 => Some(1),
        VERSION_1_2 => Some(2),
        VERSION_1_3 => Some(3),
        VERSION_1_4 => Some(4),
        _ => None,
    }
}

/// Whether `declared` sits at or above `floor` on the supported-version
/// line. Over the supported set this is an ordered comparison, so a version
/// that adds a field inherits every earlier version's gates automatically
/// and the next version cannot repeat the exact-equality defect; over an
/// unsupported string `schema_rank` is `None` and the answer is `false`
/// (fail-closed), exactly as the retired equality chains answered.
fn schema_at_least(declared: &str, floor: &str) -> bool {
    match (schema_rank(declared), schema_rank(floor)) {
        (Some(declared_rank), Some(floor_rank)) => declared_rank >= floor_rank,
        _ => false,
    }
}

fn schema_supported(version: &str) -> bool {
    schema_rank(version).is_some()
}

/// The legend version recorded for a bundle: a 1.0.0 request renders only
/// the v1 legend; a 1.1.0 request's images may use the v1.1 glyph legend
/// (a strict superset — see `slicer_runtime::visual_debug_style`).
/// A 1.2.0 request records the same legend as 1.1.0: silhouettes add fill
/// classes, not glyphs, so `LEGEND_VERSION` is deliberately not bumped.
/// A 1.3.0 request records the same legend again: `scheduled_layer_zs` adds
/// a schedule readout, not glyphs. A 1.4.0 request records it once more:
/// preparation entries carry their own `class_legend` (the projection DTO's
/// classes), so the ordinary glyph legend is deliberately not bumped either.
fn legend_version_for(schema_version: &str) -> &str {
    if schema_version == VERSION_1_1
        || schema_version == VERSION_1_2
        || schema_version == VERSION_1_3
        || schema_version == VERSION_1_4
    {
        slicer_runtime::LEGEND_VERSION
    } else {
        VERSION
    }
}

/// Typed view of a `VisualizationSpec::Detail`'s `options` object
/// (schema 1.1.0). `deny_unknown_fields` so a misspelled option fails
/// closed instead of silently rendering the default.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisualizationOptions {
    /// `diagnostic_overlay` base geometry view
    /// (`"filled_areas"` | `"filament_lines"`); pre-1.1 field.
    #[serde(default)]
    pub base: Option<String>,
    /// `"role"` (default) | `"tool"` — geometry visualizations only.
    #[serde(default)]
    pub color_by: Option<String>,
    /// `"palette"` (default) | `"filament"` — only with `color_by: "tool"`.
    #[serde(default)]
    pub tool_color_source: Option<String>,
    /// Overlay event classes to render as isolated images —
    /// `diagnostic_overlay` only. Each name must be one of
    /// `slicer_runtime::OverlayKind`'s (`travel`, `seams`, `retractions`,
    /// `z_hops`, `tool_changes`).
    #[serde(default)]
    pub overlays: Option<Vec<String>>,
    /// Schema 1.2.0: the silhouette projection plane - `"front"` (X-Z,
    /// the default) or `"side"` (Y-Z). `silhouette` visualizations only;
    /// rejected on any other kind and under any pre-1.2.0 schema.
    #[serde(default)]
    pub view: Option<String>,
    /// Schema 1.2.0 (packet 251): overlay event classes composited onto the
    /// silhouette image itself (not isolated images). `silhouette`
    /// visualizations only; `"seams"` is the only member.
    #[serde(default)]
    pub composited_overlays: Option<Vec<String>>,
}

impl VisualizationOptions {
    fn color_by(&self) -> slicer_runtime::ColorBy {
        match self.color_by.as_deref() {
            Some("tool") => slicer_runtime::ColorBy::Tool,
            _ => slicer_runtime::ColorBy::Role,
        }
    }

    fn overlay_kinds(&self) -> Vec<slicer_runtime::OverlayKind> {
        self.overlays
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|n| slicer_runtime::OverlayKind::parse(n))
            .collect()
    }
}

/// Parse one visualization's options into the typed 1.1.0 view. A bare
/// `Name` spec (or a `Detail` with `null` options) is all-defaults.
fn visualization_options(viz: &VisualizationSpec) -> Result<VisualizationOptions, ValidationError> {
    match viz {
        VisualizationSpec::Name(_) => Ok(VisualizationOptions::default()),
        VisualizationSpec::Detail { kind, options } => {
            if options.is_null() {
                return Ok(VisualizationOptions::default());
            }
            serde_json::from_value(options.clone()).map_err(|e| {
                ValidationError::InvalidVisualizationOptions {
                    kind: kind.clone(),
                    message: e.to_string(),
                }
            })
        }
    }
}

/// The options a render path acts on, honoring the declared schema version:
/// a 1.0.0 request keeps the legacy loose read (only `options.base` is
/// consulted; stray keys stay tolerated, exactly as before this schema
/// existed), while a 1.1.0 request gets the strict typed parse
/// `validate_request` already accepted.
fn effective_visualization_options(
    schema_version: &str,
    viz: &VisualizationSpec,
) -> VisualizationOptions {
    if strict_options(schema_version) {
        return visualization_options(viz)
            .expect("validate_request already accepted these options");
    }
    let base = match viz {
        VisualizationSpec::Detail { options, .. } => options
            .get("base")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        VisualizationSpec::Name(_) => None,
    };
    VisualizationOptions {
        base,
        ..VisualizationOptions::default()
    }
}

/// Whether a tap is a schema 1.4.0 preparation (post-Ready snapshot) tap
/// rather than a scheduler-stage tap. The two selector classes are
/// disjoint by construction; validation partitions visualizations across
/// them rather than applying the Cartesian product.
fn is_preparation_tap(tap: &TapSelector) -> bool {
    matches!(tap, TapSelector::Preparation { .. })
}

/// Validate one `preparation_geometry` visualization's options (schema
/// 1.4.0). The projection DTO is a top-down XY scene: only an omitted
/// `view` or `view: "xy"` is representable. Every legacy geometry/overlay
/// option (`base`, `color_by`, `tool_color_source`, `overlays`,
/// `composited_overlays`) is meaningless for a committed preparation
/// snapshot, so a populated one fails closed instead of being ignored.
/// Unknown keys already fail in [`visualization_options`] via the typed
/// `deny_unknown_fields` parse (`InvalidVisualizationOptions`).
fn validate_preparation_geometry_options(viz: &VisualizationSpec) -> Result<(), ValidationError> {
    let opts = visualization_options(viz)?;
    match opts.view.as_deref() {
        None | Some("xy") => {}
        Some(view) => {
            return Err(ValidationError::PreparationUnsupportedDimension {
                view: view.to_string(),
            })
        }
    }
    let populated = [
        ("base", opts.base.is_some()),
        ("color_by", opts.color_by.is_some()),
        ("tool_color_source", opts.tool_color_source.is_some()),
        ("overlays", opts.overlays.is_some()),
        ("composited_overlays", opts.composited_overlays.is_some()),
    ];
    if let Some((option, _)) = populated.iter().find(|(_, set)| *set) {
        return Err(ValidationError::InvalidPreparationSelector {
            message: format!(
                "option '{option}' does not apply to '{PREPARATION_GEOMETRY_KIND}': a committed \
                 preparation projection is a top-down XY diagnostic with its own class legend; \
                 it takes no base geometry, coloring, or overlay options"
            ),
        });
    }
    Ok(())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisualDebugRequest {
    pub schema_version: String,
    pub source: VisualDebugSource,
    pub layers: Vec<LayerSelector>,
    pub taps: Vec<TapSelector>,
    pub visualizations: Vec<VisualizationSpec>,
    #[serde(default = "default_resolution_scale")]
    pub resolution_scale: u32,
    #[serde(default)]
    pub gcode_line_width_mm: Option<f64>,
    /// What the bundle's shared viewport is framed to. Defaults to
    /// [`FrameMode::Model`].
    ///
    /// `#[serde(default)]` is required, not cosmetic: this struct is
    /// `deny_unknown_fields`, and without a default every request written
    /// before this field existed would fail to deserialize.
    #[serde(default)]
    pub frame: FrameMode,
}

/// What the bundle-wide viewport is framed to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FrameMode {
    /// The model's own world-space XY extent (unioned with the captured
    /// geometry, so brim/skirt/support are never clipped), plus a fixed
    /// margin. The default, and the only mode a standalone-G-code source
    /// supports.
    #[default]
    Model,
    /// The printer's `printable_area` polygon extent, plus the same fixed margin.
    /// Frames every render to the whole plate, so a small part renders small
    /// — useful for judging placement, not for inspecting a feature.
    ///
    /// Model-source only: a standalone `.gcode` loads no config, so there is
    /// no bed to read.
    Plate,
}

impl FrameMode {
    /// Stable lowercase name, as accepted in a request and recorded in the
    /// manifest.
    pub fn name(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Plate => "plate",
        }
    }
}

pub fn default_resolution_scale() -> u32 {
    1
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum VisualDebugSource {
    #[serde(rename = "model")]
    Model {
        model: Option<PathBuf>,
        config: Option<PathBuf>,
        #[serde(default)]
        module_dirs: Vec<PathBuf>,
        path: Option<PathBuf>,
    },
    #[serde(rename = "gcode")]
    Gcode {
        path: Option<PathBuf>,
        model: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum LayerSelector {
    Index(i64),
    Name(String),
    /// An explicit `{start, end}` layer-index range (inclusive), resolved
    /// against the real layer schedule in Phase 2 (ADR-0041).
    Range {
        start: i64,
        end: i64,
    },
    Detail {
        index: Option<i64>,
        z: Option<f64>,
    },
}

/// Manual `Deserialize` for [`LayerSelector`]: serde's derive has no
/// per-variant `deny_unknown_fields` for an untagged enum (it is only a
/// container attribute), so a naive `#[serde(untagged)]` derive lets an
/// object with unrecognized fields (e.g. a malformed `{start, end, ...}`)
/// silently fall through to `Detail` with every known field defaulted to
/// `None` — the exact bug ADR-0041 fixes. This impl enforces each object
/// variant's field set exactly: `{start, end}` only for `Range`, and a
/// subset of `{index, z}` only for `Detail`; anything else is a hard
/// deserialization error, never a silent empty `Detail`.
impl<'de> Deserialize<'de> for LayerSelector {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;
        let value = serde_json::Value::deserialize(deserializer)?;
        match value {
            serde_json::Value::Number(n) => n
                .as_i64()
                .map(LayerSelector::Index)
                .ok_or_else(|| D::Error::custom("layer selector index must be an integer")),
            serde_json::Value::String(s) => Ok(LayerSelector::Name(s)),
            serde_json::Value::Object(map) => {
                let keys: std::collections::BTreeSet<&str> =
                    map.keys().map(String::as_str).collect();
                let range_keys: std::collections::BTreeSet<&str> =
                    ["start", "end"].into_iter().collect();
                let detail_keys: [&str; 2] = ["index", "z"];
                if keys == range_keys {
                    let start = map["start"].as_i64().ok_or_else(|| {
                        D::Error::custom("layer selector range 'start' must be an integer")
                    })?;
                    let end = map["end"].as_i64().ok_or_else(|| {
                        D::Error::custom("layer selector range 'end' must be an integer")
                    })?;
                    Ok(LayerSelector::Range { start, end })
                } else if keys.iter().all(|k| detail_keys.contains(k)) {
                    let index = match map.get("index") {
                        None | Some(serde_json::Value::Null) => None,
                        Some(v) => Some(v.as_i64().ok_or_else(|| {
                            D::Error::custom("layer selector 'index' must be an integer")
                        })?),
                    };
                    let z = match map.get("z") {
                        None | Some(serde_json::Value::Null) => None,
                        Some(v) => Some(v.as_f64().ok_or_else(|| {
                            D::Error::custom("layer selector 'z' must be a number")
                        })?),
                    };
                    Ok(LayerSelector::Detail { index, z })
                } else {
                    Err(D::Error::custom(format!(
                        "unrecognized layer selector object fields {:?}; expected an integer \
                         index, a {{start, end}} range, or an {{index, z}} detail",
                        map.keys().collect::<Vec<_>>()
                    )))
                }
            }
            other => Err(D::Error::custom(format!("invalid layer selector: {other}"))),
        }
    }
}

/// A preparation tap's payload: the owner module whose committed
/// post-Ready preparation snapshot is captured, and one of that owner's
/// declared projection views. Private with accessors so the only public
/// construction path is [`PreparationTapSelector::new`], and JSON parsing
/// must go through [`TapSelector`]'s strict manual `Deserialize` (which
/// rejects extra keys and empty values).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PreparationTapSelector {
    module_id: String,
    view: String,
}

impl PreparationTapSelector {
    /// Build a preparation selector without JSON. Empty values are rejected
    /// by [`validate_request`] (`InvalidPreparationSelector`), matching the
    /// strict deserializer.
    pub fn new(module_id: impl Into<String>, view: impl Into<String>) -> Self {
        Self {
            module_id: module_id.into(),
            view: view.into(),
        }
    }

    /// The owning module id this tap captures.
    #[must_use]
    pub fn module_id(&self) -> &str {
        &self.module_id
    }

    /// The owner-declared projection view this tap captures.
    #[must_use]
    pub fn view(&self) -> &str {
        &self.view
    }
}

/// A tap to capture.
///
/// `Name` and `Detail` are the legacy scheduler-stage selector forms and
/// keep their original accepted shapes byte-for-byte. `Preparation` is the
/// schema 1.4.0 post-Ready preparation-snapshot class: it names an owner
/// module and one of that owner's declared projection views, and is never a
/// scheduler stage.
///
/// Serialization is derived (untagged): a preparation tap round-trips as
/// `{"preparation": {"module_id": ..., "view": ...}}`.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum TapSelector {
    Name(String),
    Detail { id: String },
    Preparation { preparation: PreparationTapSelector },
}

/// Manual `Deserialize` for [`TapSelector`], extending the ADR-0041 strict
/// precedent set by [`LayerSelector`]'s impl. The former `#[serde(untagged)]`
/// derive had no per-variant field-set enforcement, so a preparation object
/// (`{"preparation": {...}}`) fell through to `Detail` with its preparation
/// fields dropped, and an object containing both `id` and `preparation`
/// silently became a `Detail` — exactly the disappearing-selection failure
/// this packet forbids.
///
/// Accepted shapes, exactly:
/// - a JSON string => `Name`;
/// - `{"id": "<stage id>"}` (unknown sibling keys tolerated exactly as the
///   legacy untagged derive tolerated them) => `Detail`;
/// - `{"preparation": {"module_id": "<nonempty>", "view": "<nonempty>"}}`
///   with no other key in either object => `Preparation`.
///
/// Everything else is a hard deserialization error: no preparation
/// selection may ever be reinterpreted as a stage, and an object with
/// neither selector form names the accepted shapes.
impl<'de> Deserialize<'de> for TapSelector {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;
        let value = serde_json::Value::deserialize(deserializer)?;
        match value {
            serde_json::Value::String(name) => Ok(TapSelector::Name(name)),
            serde_json::Value::Object(map) => {
                if let Some(preparation) = map.get("preparation") {
                    if map.len() != 1 {
                        return Err(D::Error::custom(format!(
                            "a preparation tap selector object must contain only 'preparation'; \
                             got fields {:?} (mixing 'id' and 'preparation', or any extra key, is \
                             rejected rather than resolving to one of them)",
                            map.keys().collect::<Vec<_>>()
                        )));
                    }
                    let serde_json::Value::Object(preparation) = preparation else {
                        return Err(D::Error::custom(
                            "tap selector 'preparation' must be an object with exactly \
                             'module_id' and 'view'",
                        ));
                    };
                    let keys: std::collections::BTreeSet<&str> =
                        preparation.keys().map(String::as_str).collect();
                    let expected: std::collections::BTreeSet<&str> =
                        ["module_id", "view"].into_iter().collect();
                    if keys != expected {
                        return Err(D::Error::custom(format!(
                            "a preparation tap selector must contain exactly 'module_id' and \
                             'view' with nonempty string values; got fields {:?}",
                            preparation.keys().collect::<Vec<_>>()
                        )));
                    }
                    let nonempty = |field: &str| -> Result<String, D::Error> {
                        match preparation.get(field) {
                            Some(serde_json::Value::String(value)) if !value.is_empty() => {
                                Ok(value.clone())
                            }
                            _ => Err(D::Error::custom(format!(
                                "preparation tap selector '{field}' must be a nonempty string"
                            ))),
                        }
                    };
                    Ok(TapSelector::Preparation {
                        preparation: PreparationTapSelector::new(
                            nonempty("module_id")?,
                            nonempty("view")?,
                        ),
                    })
                } else if let Some(id) = map.get("id") {
                    let Some(id) = id.as_str() else {
                        return Err(D::Error::custom(
                            "tap selector 'id' must be a string naming a scheduler stage",
                        ));
                    };
                    Ok(TapSelector::Detail { id: id.to_string() })
                } else {
                    Err(D::Error::custom(
                        "unrecognized tap selector object; expected a tap name string, \
                         {\"id\": \"<stage id>\"}, or {\"preparation\": {\"module_id\": \
                         \"<module id>\", \"view\": \"<view>\"}}",
                    ))
                }
            }
            other => Err(D::Error::custom(format!("invalid tap selector: {other}"))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum VisualizationSpec {
    Name(String),
    Detail {
        #[serde(rename = "type")]
        kind: String,
        #[serde(default)]
        options: serde_json::Value,
    },
}

impl VisualizationSpec {
    fn kind(&self) -> &str {
        match self {
            Self::Name(name) => name,
            Self::Detail { kind, .. } => kind,
        }
    }
}

#[derive(Debug)]
pub enum ValidationError {
    SchemaVersion,
    MutuallyExclusiveSource,
    MissingSource,
    ResolutionScale,
    GcodeLineWidth,
    /// A gcode source's `layers` selector contains a variant that isn't
    /// index-based (`LayerSelector::Name` or a z-only `Detail`). The
    /// standalone final-G-code source has no named-layer table — only
    /// `;LAYER_CHANGE`/`;Z:` markers indexed by parse order — so such a
    /// selector is meaningless, not a valid alias for layer 0.
    GcodeUnsupportedLayerSelector,
    MissingField(String),
    /// Phase 1 (ADR-0041): the request names a visualization kind this
    /// packet does not recognize for any source (`filled_areas`,
    /// `filament_lines`, `diagnostic_overlay` are the only supported
    /// kinds). Previously silently skipped by `render_view_for_visualization`'s
    /// dispatch loop (a `None`/`continue`) — now rejected before any render
    /// or bundle write.
    UnknownVisualizationKind {
        kind: String,
    },
    /// Phase 1 (ADR-0041): `diagnostic_overlay` requires a `Model` source —
    /// the standalone final-G-code source has no `PrepassContext`/blackboard
    /// to source the overlay's LayerPlanning flags from. Previously silently
    /// dropped by the gcode branch's visualization filter; now a named
    /// source/visualization mismatch.
    DiagnosticOverlayRequiresModelSource,
    /// Phase 1 (ADR-0041, Model source): a `LayerSelector::Name` selector
    /// has no resolution target — `GlobalLayer` carries `index`/`z`/flags
    /// but no name — so it is rejected rather than silently discarded (the
    /// prior behavior of `resolve_requested_layer_indices`'s catch-all arm).
    /// The standalone G-code source's equivalent rejection is
    /// `GcodeUnsupportedLayerSelector` (preserved separately: it long
    /// predates this packet and its exact variant is pinned by an existing
    /// test).
    AnonymousLayerSelector,
    /// Phase 2 (ADR-0041): a selector (`Index`/`Range`/z-only `Detail`)
    /// resolved against the real layer schedule (model:
    /// `LayerPlanIR.global_layers`; gcode: parsed `;Z:` layers) matched no
    /// layer. Fails closed before any bundle write rather than silently
    /// contributing zero layers.
    LayerSelectorResolvesToNoLayer {
        selector: String,
    },
    /// Schema 1.1.0: a visualization's `options` object failed to parse as
    /// the typed option set (unknown key, wrong type).
    InvalidVisualizationOptions {
        kind: String,
        message: String,
    },
    /// A 1.1.0-only option appeared in a `schema_version: "1.0.0"` request.
    /// Fail-closed: silently ignoring it would render an image other than
    /// the one asked for.
    OptionRequiresSchema11 {
        option: &'static str,
    },
    /// `options.color_by`/`tool_color_source` carried an unrecognized value,
    /// or was set on a visualization kind it doesn't apply to.
    InvalidColorBy {
        message: String,
    },
    /// `options.overlays` named an unknown overlay, was empty, or was set on
    /// a non-`diagnostic_overlay` visualization.
    InvalidOverlays {
        message: String,
    },
    /// A gcode-source `diagnostic_overlay` request selected an overlay the
    /// standalone parser cannot source (`seams` — final G-code carries no
    /// seam marker).
    OverlayUnsupportedOnGcode {
        name: String,
    },
    /// Schema 1.2.0 (packet 247): a `silhouette` visualization appeared in a
    /// request declaring an earlier schema version. Named rather than
    /// folded into `UnknownVisualizationKind` so the message can state the
    /// fix (declare 1.2.0), exactly like `OptionRequiresSchema11`.
    SilhouetteRequiresSchema12,
    /// A `silhouette` visualization was mixed with a top-down kind in one
    /// request. A silhouette bundle projects to one plane and every entry
    /// shares one byte-identical `world_bounds_mm`; mixing planes would
    /// break that pinned invariant. Two bundles cover the workflow.
    SilhouetteMixedWithOtherKinds {
        other_kind: String,
    },
    /// `frame: "plate"` was requested alongside a silhouette. The bed is an
    /// XY polygon with no machine-height concept, so it cannot frame a
    /// Z-bearing projection.
    SilhouettePlateFrameUnsupported,
    /// `options.view` carried an unknown value, was set on a non-silhouette
    /// kind, was set under a pre-1.2.0 schema, or two silhouette
    /// visualizations in one request resolved to different planes.
    InvalidSilhouetteView {
        message: String,
    },
    /// A silhouette was requested for a tap outside
    /// [`SILHOUETTE_TAP_STAGE_IDS`]. Carries the tap and the reason.
    SilhouetteUnsupportedForTap {
        tap: String,
        reason: String,
    },
    /// Schema 1.4.0 (layer-module-preparation packet 06): a preparation
    /// selector is empty, or preparation taps and visualizations are
    /// mismatched (a selector without a `preparation_geometry`
    /// visualization, a `preparation_geometry` visualization without a
    /// preparation selector, or a stage/legacy pairing that would silently
    /// render nothing). Carries the specific defect.
    InvalidPreparationSelector {
        message: String,
    },
    /// A preparation selector or `preparation_geometry` visualization
    /// appeared under a schema below 1.4.0. Named separately so the message
    /// states the fix (declare 1.4.0), like `SilhouetteRequiresSchema12`.
    PreparationRequiresSchema14,
    /// A preparation tap was requested against a standalone final-G-code
    /// source, which has no preparation lifecycle or committed snapshot.
    PreparationUnsupportedSource,
    /// A `preparation_geometry` visualization requested a non-XY
    /// (`front`/`side`/3D) dimension. The preparation projection DTO is a
    /// top-down XY scene; other planes are not representable.
    PreparationUnsupportedDimension {
        /// The rejected `view` value, verbatim.
        view: String,
    },
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SchemaVersion => write!(f, "schema_version must be 1.0.0"),
            Self::MutuallyExclusiveSource => write!(f, "source modes are mutually exclusive"),
            Self::MissingSource => write!(f, "missing source model or path"),
            Self::ResolutionScale => write!(f, "resolution_scale must be 1, 2, 3"),
            Self::GcodeLineWidth => write!(f, "gcode_line_width_mm is required for filled_areas"),
            Self::GcodeUnsupportedLayerSelector => write!(
                f,
                "gcode source layer selectors must be index-based (LayerSelector::Index or \
                 Detail with an index); Name/z-only selectors are not supported"
            ),
            Self::MissingField(field) => write!(f, "missing required field: {field}"),
            Self::UnknownVisualizationKind { kind } => {
                write!(f, "unknown visualization kind: '{kind}'")
            }
            Self::DiagnosticOverlayRequiresModelSource => write!(
                f,
                "diagnostic_overlay requires a model source; the standalone gcode source has \
                 no PrepassContext/blackboard to source it from"
            ),
            Self::AnonymousLayerSelector => write!(
                f,
                "layers are anonymous; LayerSelector::Name has no resolution target"
            ),
            Self::LayerSelectorResolvesToNoLayer { selector } => {
                write!(f, "layer selector {selector} matched no scheduled layer")
            }
            Self::InvalidVisualizationOptions { kind, message } => {
                write!(f, "invalid options for visualization '{kind}': {message}")
            }
            Self::OptionRequiresSchema11 { option } => write!(
                f,
                "option '{option}' requires schema_version \"1.1.0\" (this request declares \"1.0.0\")"
            ),
            Self::InvalidColorBy { message } => write!(f, "invalid color_by request: {message}"),
            Self::InvalidOverlays { message } => write!(f, "invalid overlays request: {message}"),
            Self::OverlayUnsupportedOnGcode { name } => write!(
                f,
                "overlay '{name}' is not supported on a standalone gcode source"
            ),
            Self::SilhouetteRequiresSchema12 => write!(
                f,
                "visualization kind '{SILHOUETTE_KIND}' requires schema_version \"{VERSION_1_2}\""
            ),
            Self::SilhouetteMixedWithOtherKinds { other_kind } => write!(
                f,
                "a silhouette bundle may contain only silhouette visualizations; this request \
                 also asks for '{other_kind}' - render it as a separate bundle"
            ),
            Self::SilhouettePlateFrameUnsupported => write!(
                f,
                "frame: \"plate\" is not supported for silhouette visualizations: the bed is an \
                 XY polygon with no machine-height extent; use frame: \"model\""
            ),
            Self::InvalidSilhouetteView { message } => {
                write!(f, "invalid silhouette view request: {message}")
            }
            Self::SilhouetteUnsupportedForTap { tap, reason } => write!(
                f,
                "silhouette is not supported for tap '{tap}': {reason}"
            ),
            Self::InvalidPreparationSelector { message } => {
                write!(f, "invalid preparation selector request: {message}")
            }
            Self::PreparationRequiresSchema14 => write!(
                f,
                "preparation selectors and the '{PREPARATION_GEOMETRY_KIND}' visualization require \
                 schema_version \"{VERSION_1_4}\""
            ),
            Self::PreparationUnsupportedSource => write!(
                f,
                "preparation selectors are not supported on a standalone gcode source: that \
                 source carries only the final toolpath and no post-Ready preparation snapshot"
            ),
            Self::PreparationUnsupportedDimension { view } => write!(
                f,
                "'{PREPARATION_GEOMETRY_KIND}' supports only the top-down XY view (omit 'view' or \
                 set view: \"xy\"); the requested view '{view}' is not supported"
            ),
        }
    }
}
impl Error for ValidationError {}

impl VisualDebugSource {
    fn validate_model_config(&self) -> Result<(), ValidationError> {
        let Self::Model {
            config,
            module_dirs,
            ..
        } = self
        else {
            return Ok(());
        };
        if config
            .as_ref()
            .is_none_or(|path| path.as_os_str().is_empty())
        {
            return Err(ValidationError::MissingField("config".into()));
        }
        if module_dirs.is_empty() || module_dirs.iter().any(|path| path.as_os_str().is_empty()) {
            return Err(ValidationError::MissingField("module_dirs".into()));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub enum VisualDebugError {
    Validation(ValidationError),
    NonEmptyOutputRequiresOverwrite,
    Write(String),
    /// The request JSON could not be read or deserialized. Distinct from
    /// [`Self::Write`]: a malformed request is an input error, and
    /// labelling it "write error" sends the reader to look at the output
    /// directory instead of at their request file.
    RequestParse(String),
    /// A requested tap is not one of the documented, supported taps
    /// (packet 158). Carries the offending tap name verbatim.
    UnsupportedTap(String),
    /// A tap was selected but no requested layer resolves to a real layer
    /// in the model (packet 158).
    NoApplicableLayer,
    /// Typed tap capture failed for a reason other than an unsupported tap
    /// or an inapplicable layer (model/module load failure, unavailable tap
    /// source, or a fatal executor error) (packet 158).
    CaptureFailed(String),
    /// `frame: "plate"` was requested but the resolved `printable_area` does not
    /// describe a usable bed polygon. Only reachable after config resolution,
    /// so it cannot be a `ValidationError` (which runs before any config is
    /// loaded). Carries the specific defect.
    InvalidBedShape(String),
    /// The intermediate renderer (packet 159) rejected a requested
    /// visualization for a typed capture — an unsupported `resolution_scale`,
    /// a missing/empty documented geometry field, or a `filled_areas`
    /// request over a typed path with no usable width. Carries the
    /// renderer's own typed-error message verbatim.
    RenderFailed(String),
    /// The standalone final-G-code source (packet 160) contains zero
    /// supported, renderable `G0`/`G1` moves anywhere in the file. A caller
    /// must fail the whole request rather than report a successful
    /// empty/partial bundle — see `visual_debug_gcode::GcodeRenderError::NoRenderableMoves`.
    NoRenderableGcodeMoves(String),
    /// A `silhouette` render over a standalone final-G-code source could not
    /// derive a bead width from flow for an extruding move, and the request
    /// supplied no `gcode_line_width_mm` fallback. Carries the renderer's
    /// own detail, which names the missing datum and the remedy — see
    /// `visual_debug_gcode::GcodeRenderError::SilhouetteWidthUnderivable`.
    SilhouetteWidthUnderivable(String),
    /// Schema 1.4.0 (layer-module-preparation packet 06): the preparation
    /// selector names an owner module that is not declared by the loaded
    /// module set.
    // The preparation capture errors are constructed by the run-wiring
    // slice; this slice owns request/validation only, so the bin cannot
    // observe a construction site yet.
    UnknownPreparationOwner {
        module_id: String,
    },
    /// The named owner is declared, but not with this projection view.
    UnknownPreparationView {
        module_id: String,
        view: String,
    },
    /// The named owner is declared but is not a layer-preparation module
    /// (it cannot publish committed preparation snapshots).
    PreparationUnsupportedOwner {
        module_id: String,
    },
    /// The named owner is declared and supported, but did not become active
    /// in this slice's real selection, so it never produced a snapshot.
    InactivePreparationOwner {
        module_id: String,
    },
    /// The runtime's typed projection gate rejected a scene for this
    /// owner/view. Carries the projection enum name and identity; mapped by
    /// enum match, never by parsing `SliceRunError` text.
    PreparationProjectionRejected {
        module_id: String,
        view: String,
        reason: slicer_schema::preparation::PreparationProjectionError,
    },
}

impl fmt::Display for VisualDebugError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(e) => write!(f, "validation error: {e}"),
            Self::NonEmptyOutputRequiresOverwrite => {
                write!(f, "output directory is non-empty; use --overwrite")
            }
            Self::Write(e) => write!(f, "write error: {e}"),
            Self::RequestParse(e) => write!(f, "invalid request: {e}"),
            Self::UnsupportedTap(tap) => write!(f, "unsupported visual-debug tap: '{tap}'"),
            Self::NoApplicableLayer => write!(
                f,
                "no requested layer applies to this model; nothing to capture"
            ),
            Self::CaptureFailed(e) => write!(f, "typed tap capture failed: {e}"),
            Self::InvalidBedShape(e) => write!(f, "frame: \"plate\" is unusable: {e}"),
            Self::RenderFailed(e) => write!(f, "intermediate render failed: {e}"),
            Self::NoRenderableGcodeMoves(e) => write!(f, "gcode render failed: {e}"),
            Self::SilhouetteWidthUnderivable(e) => {
                write!(f, "gcode silhouette render failed: {e}")
            }
            Self::UnknownPreparationOwner { module_id } => {
                write!(f, "unknown preparation owner '{module_id}'")
            }
            Self::UnknownPreparationView { module_id, view } => write!(
                f,
                "preparation owner '{module_id}' declares no projection view '{view}'"
            ),
            Self::PreparationUnsupportedOwner { module_id } => write!(
                f,
                "module '{module_id}' is not a layer-preparation owner: it cannot publish \
                 committed preparation snapshots"
            ),
            Self::InactivePreparationOwner { module_id } => write!(
                f,
                "preparation owner '{module_id}' is declared but did not become active for this \
                 slice, so it produced no snapshot to capture"
            ),

            Self::PreparationProjectionRejected {
                module_id,
                view,
                reason,
            } => write!(
                f,
                "preparation projection rejected for owner '{module_id}', view '{view}': {reason}"
            ),
        }
    }
}
impl Error for VisualDebugError {}

#[derive(Debug, Clone)]
pub struct ValidatedRequest(pub VisualDebugRequest);

pub fn validate_request(req: VisualDebugRequest) -> Result<ValidatedRequest, ValidationError> {
    if !schema_supported(&req.schema_version) {
        return Err(ValidationError::SchemaVersion);
    }
    let strict = strict_options(&req.schema_version);
    // Schema 1.2.0 introduced `silhouette`; 1.3.0 and 1.4.0 are strict
    // supersets of 1.2.0 (additive manifest readout and preparation
    // selectors respectively), so every 1.2.0-gated surface stays accepted
    // there.
    let is_v1_2_plus = schema_at_least(&req.schema_version, VERSION_1_2);
    let is_v1_4 = schema_at_least(&req.schema_version, VERSION_1_4);
    if !(1..=3).contains(&req.resolution_scale) {
        return Err(ValidationError::ResolutionScale);
    }
    // Phase 1 (ADR-0041): visualization-kind and source/visualization
    // mismatch checks, before any render or bundle write. Unrecognized
    // kinds and a `diagnostic_overlay` request against a G-code source were
    // previously silently dropped downstream (the model dispatch loop's
    // `None`/`continue`, and the gcode branch's visualization filter); both
    // are now named, fail-closed rejections.
    for viz in &req.visualizations {
        let kind = viz.kind();
        if kind == PREPARATION_GEOMETRY_KIND {
            // Schema 1.4.0: the preparation kind is version gated. Its
            // options are validated in the preparation block below (the
            // legacy option gates must not run against it), so skip the
            // stage-kind dispatch here.
            if !is_v1_4 {
                return Err(ValidationError::PreparationRequiresSchema14);
            }
            continue;
        }
        if kind == SILHOUETTE_KIND {
            // Schema 1.2.0 (packet 247): the silhouette kind is version
            // gated, so a pre-1.2 request gets a named requires-1.2.0
            // error naming the fix rather than the generic unknown-kind
            // rejection.
            if !is_v1_2_plus {
                return Err(ValidationError::SilhouetteRequiresSchema12);
            }
        } else if !matches!(
            kind,
            "filled_areas" | "filament_lines" | "diagnostic_overlay"
        ) {
            return Err(ValidationError::UnknownVisualizationKind {
                kind: kind.to_string(),
            });
        }
        // Schema 1.1.0 option validation. Under 1.0.0, options keep their
        // legacy loose treatment (stray keys tolerated, only `base` read) —
        // EXCEPT that the 1.1-only option names are hard-rejected so an old
        // schema declaration can never silently drop a requested behavior.
        if !strict {
            if let VisualizationSpec::Detail { options, .. } = viz {
                for option in ["color_by", "tool_color_source", "overlays"] {
                    if options.get(option).is_some() {
                        return Err(ValidationError::OptionRequiresSchema11 { option });
                    }
                }
                // `view` is 1.2.0-only. Under 1.0.0 the options object is
                // read loosely, so probe the raw key: tolerating it as a
                // stray would silently render the default plane instead of
                // the requested one.
                if options.get("view").is_some() {
                    return Err(ValidationError::InvalidSilhouetteView {
                        message: format!(
                            "option 'view' requires schema_version \"{VERSION_1_2}\" (this request declares \
                             '{}')",
                            req.schema_version
                        ),
                    });
                }
                // `composited_overlays` is 1.2.0-only (packet 251). Same
                // fail-closed probe as `view`: the loose read would
                // otherwise silently drop the requested overlay.
                if options.get("composited_overlays").is_some() {
                    return Err(ValidationError::InvalidOverlays {
                        message: format!(
                            "option 'composited_overlays' requires schema_version \"{VERSION_1_2}\" \
                             (this request declares '{}')",
                            req.schema_version
                        ),
                    });
                }
            }
            if kind == "diagnostic_overlay" && matches!(req.source, VisualDebugSource::Gcode { .. })
            {
                return Err(ValidationError::DiagnosticOverlayRequiresModelSource);
            }
            continue;
        }
        let opts = visualization_options(viz)?;
        // Schema 1.2.0: `options.view` is silhouette-only and 1.2.0-only.
        match opts.view.as_deref() {
            None => {}
            Some(_) if !is_v1_2_plus => {
                return Err(ValidationError::InvalidSilhouetteView {
                    message: format!(
                        "option 'view' requires schema_version \"{VERSION_1_2}\" (this request declares '{}')",
                        req.schema_version
                    ),
                });
            }
            Some(_) if kind != SILHOUETTE_KIND => {
                return Err(ValidationError::InvalidSilhouetteView {
                    message: format!(
                        "view applies to '{SILHOUETTE_KIND}' visualizations, not '{kind}'"
                    ),
                });
            }
            Some(view) => {
                silhouette_view_name(Some(view))?;
            }
        }
        match opts.color_by.as_deref() {
            None | Some("role") | Some("tool") => {}
            Some(other) => {
                return Err(ValidationError::InvalidColorBy {
                    message: format!("color_by must be \"role\" or \"tool\", got \"{other}\""),
                });
            }
        }
        if opts.color_by.is_some() && kind == "diagnostic_overlay" {
            return Err(ValidationError::InvalidColorBy {
                message: "color_by applies to filled_areas/filament_lines, not diagnostic_overlay"
                    .into(),
            });
        }
        match opts.tool_color_source.as_deref() {
            None | Some("palette") | Some("filament") => {}
            Some(other) => {
                return Err(ValidationError::InvalidColorBy {
                    message: format!(
                        "tool_color_source must be \"palette\" or \"filament\", got \"{other}\""
                    ),
                });
            }
        }
        if opts.tool_color_source.is_some() && opts.color_by.as_deref() != Some("tool") {
            return Err(ValidationError::InvalidColorBy {
                message: "tool_color_source is only meaningful with color_by: \"tool\"".into(),
            });
        }
        if let Some(overlays) = &opts.overlays {
            if kind != "diagnostic_overlay" && kind != SILHOUETTE_KIND {
                return Err(ValidationError::InvalidOverlays {
                    message: format!("overlays applies to diagnostic_overlay, not '{kind}'"),
                });
            }
            if overlays.is_empty() {
                return Err(ValidationError::InvalidOverlays {
                    message: "overlays must name at least one overlay".into(),
                });
            }
            if kind == SILHOUETTE_KIND {
                // Packet 251 (R9): a silhouette's only overlayable event
                // class is seams; anything else fails closed by name.
                for name in overlays {
                    if name != "seams" {
                        return Err(ValidationError::InvalidOverlays {
                            message: format!(
                                "unknown silhouette overlay '{name}' (\"seams\" is the only \
                                 silhouette overlay kind)"
                            ),
                        });
                    }
                }
            } else {
                for name in overlays {
                    if slicer_runtime::OverlayKind::parse(name).is_none() {
                        return Err(ValidationError::InvalidOverlays {
                            message: format!(
                                "unknown overlay '{name}' (expected travel, seams, retractions, \
                                 z_hops, or tool_changes)"
                            ),
                        });
                    }
                }
            }
        }
        // Schema 1.2.0 (packet 251, R9): `composited_overlays` is
        // silhouette-only and 1.2.0-only. The schema gate runs first so a
        // pre-1.2.0 request hears about the version, not the kind; the kind
        // gate is a named validation error, never a parse/unknown-key one.
        if let Some(composited) = &opts.composited_overlays {
            if !is_v1_2_plus {
                return Err(ValidationError::InvalidOverlays {
                    message: format!(
                        "option 'composited_overlays' requires schema_version \"{VERSION_1_2}\" \
                         (this request declares '{}')",
                        req.schema_version
                    ),
                });
            }
            if kind != SILHOUETTE_KIND {
                return Err(ValidationError::InvalidOverlays {
                    message: format!(
                        "composited_overlays applies to '{SILHOUETTE_KIND}' visualizations, \
                         not '{kind}'"
                    ),
                });
            }
            if composited.is_empty() {
                return Err(ValidationError::InvalidOverlays {
                    message: "composited_overlays must name at least one overlay".into(),
                });
            }
            for name in composited {
                if name != "seams" {
                    return Err(ValidationError::InvalidOverlays {
                        message: format!(
                            "unknown silhouette overlay '{name}' (\"seams\" is the only \
                             silhouette overlay kind)"
                        ),
                    });
                }
            }
        }
        if kind == SILHOUETTE_KIND && matches!(req.source, VisualDebugSource::Gcode { .. }) {
            // R10 (packet 251): final G-code carries no seam marker, so BOTH
            // silhouette seam-overlay forms are unsourceable on a standalone
            // gcode source — the same named rejection as the
            // diagnostic_overlay arm below. Runs after the member checks, so
            // a non-seam member keeps the normal InvalidOverlays path.
            for name in opts
                .overlays
                .iter()
                .flatten()
                .chain(opts.composited_overlays.iter().flatten())
            {
                if name == "seams" {
                    return Err(ValidationError::OverlayUnsupportedOnGcode { name: name.clone() });
                }
            }
        }
        if kind == "diagnostic_overlay" && matches!(req.source, VisualDebugSource::Gcode { .. }) {
            // The legacy composited diagnostic overlay needs a
            // PrepassContext/blackboard, which a standalone gcode source has
            // none of. The 1.1.0 isolated-overlay form IS supported on
            // gcode for the event classes the parser can source — every
            // class except seams (final G-code carries no seam marker).
            match &opts.overlays {
                None => return Err(ValidationError::DiagnosticOverlayRequiresModelSource),
                Some(overlays) => {
                    for name in overlays {
                        if name == "seams" {
                            return Err(ValidationError::OverlayUnsupportedOnGcode {
                                name: name.clone(),
                            });
                        }
                    }
                }
            }
        }
    }
    // Schema 1.4.0 (layer-module-preparation packet 06): preparation
    // selector validation. This block is entered only when the new surface
    // is present, so every 1.0.0-1.3.0 request without it keeps exactly the
    // legacy path and errors. Fail-closed ordering: schema, source, then
    // selector contents, then option/dimension, then the tap/visualization
    // partition pairing.
    let preparation_vizs: Vec<&VisualizationSpec> = req
        .visualizations
        .iter()
        .filter(|viz| viz.kind() == PREPARATION_GEOMETRY_KIND)
        .collect();
    let has_preparation_tap = req.taps.iter().any(is_preparation_tap);
    if has_preparation_tap || !preparation_vizs.is_empty() {
        if !is_v1_4 {
            return Err(ValidationError::PreparationRequiresSchema14);
        }
        if has_preparation_tap && matches!(req.source, VisualDebugSource::Gcode { .. }) {
            return Err(ValidationError::PreparationUnsupportedSource);
        }
        // Programmatic construction bypasses the strict deserializer, so
        // the empty-value rule is enforced here too. The deserializer is
        // still the primary gate for JSON requests.
        for tap in &req.taps {
            let TapSelector::Preparation { preparation } = tap else {
                continue;
            };
            if preparation.module_id().is_empty() || preparation.view().is_empty() {
                return Err(ValidationError::InvalidPreparationSelector {
                    message: format!(
                        "preparation tap '{}' requires a nonempty module_id and view",
                        tap_name(tap)
                    ),
                });
            }
        }
        for viz in &preparation_vizs {
            validate_preparation_geometry_options(viz)?;
        }
        let stage_vizs: Vec<&VisualizationSpec> = req
            .visualizations
            .iter()
            .filter(|viz| viz.kind() != PREPARATION_GEOMETRY_KIND)
            .collect();
        let stage_taps: Vec<&TapSelector> = req
            .taps
            .iter()
            .filter(|tap| !is_preparation_tap(tap))
            .collect();
        if has_preparation_tap && preparation_vizs.is_empty() {
            return Err(ValidationError::InvalidPreparationSelector {
                message: format!(
                    "preparation taps require a '{PREPARATION_GEOMETRY_KIND}' visualization; this \
                     request names none (a preparation tap is rejected rather than silently \
                     rendering nothing)"
                ),
            });
        }
        if !has_preparation_tap && !preparation_vizs.is_empty() {
            return Err(ValidationError::InvalidPreparationSelector {
                message: format!(
                    "visualization kind '{PREPARATION_GEOMETRY_KIND}' applies only to preparation \
                     taps; this request names none"
                ),
            });
        }
        if !stage_taps.is_empty() && stage_vizs.is_empty() {
            return Err(ValidationError::InvalidPreparationSelector {
                message: format!(
                    "stage tap '{}' has no stage visualization: '{PREPARATION_GEOMETRY_KIND}' \
                     applies only to preparation taps, never to scheduler stages",
                    tap_name(stage_taps[0])
                ),
            });
        }
        if stage_taps.is_empty() && !stage_vizs.is_empty() {
            return Err(ValidationError::InvalidPreparationSelector {
                message: format!(
                    "stage visualization kind '{}' applies only to scheduler-stage taps; this \
                     request names none",
                    stage_vizs[0].kind()
                ),
            });
        }
    }
    // Schema 1.2.0 (packet 247): bundle-wide silhouette rules. Ordered so
    // the most specific misuse is named first: mixing, then the bundle
    // plane, then frame / source / tap support.
    if is_v1_2_plus
        && req
            .visualizations
            .iter()
            .any(|v| v.kind() == SILHOUETTE_KIND)
    {
        if let Some(other) = req
            .visualizations
            .iter()
            .map(VisualizationSpec::kind)
            .find(|k| *k != SILHOUETTE_KIND)
        {
            return Err(ValidationError::SilhouetteMixedWithOtherKinds {
                other_kind: other.to_string(),
            });
        }
        // One silhouette plane per bundle: every entry shares one
        // byte-identical `world_bounds_mm`, which two planes cannot.
        let mut bundle_view: Option<&'static str> = None;
        for viz in &req.visualizations {
            let opts = visualization_options(viz)?;
            let view = silhouette_view_name(opts.view.as_deref())?;
            match bundle_view {
                None => bundle_view = Some(view),
                Some(previous) if previous != view => {
                    return Err(ValidationError::InvalidSilhouetteView {
                        message: format!(
                            "one silhouette plane per bundle: this request asks for both \
                             '{previous}' and '{view}'; render them as two bundles"
                        ),
                    });
                }
                Some(_) => {}
            }
        }
        // Packet 251 (R9): overlay options are per-GROUP, not per-spec. One
        // composite image is rendered per (tap, view, color mode) group and
        // every silhouette spec applies to every selected tap, so two specs
        // resolving to the same group must agree on BOTH overlay options
        // (absent = absent, present-with-same-members = agree) — otherwise
        // whichever spec the grouping happened to keep would silently win.
        let mut group_overlay_options: std::collections::BTreeMap<
            (&'static str, bool),
            (Option<Vec<String>>, Option<Vec<String>>),
        > = std::collections::BTreeMap::new();
        for viz in &req.visualizations {
            let opts = visualization_options(viz)?;
            let key = (
                silhouette_view_name(opts.view.as_deref())?,
                opts.color_by() == slicer_runtime::ColorBy::Tool,
            );
            let overlay_options = (opts.overlays.clone(), opts.composited_overlays.clone());
            match group_overlay_options.entry(key) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(overlay_options);
                }
                std::collections::btree_map::Entry::Occupied(entry) => {
                    if entry.get() != &overlay_options {
                        return Err(ValidationError::InvalidOverlays {
                            message: format!(
                                "silhouette visualizations in the same (tap, view, color mode) \
                                 group must agree on 'overlays' and 'composited_overlays' \
                                 (view '{}', color mode '{}'): they render one composite image, \
                                 so render the differing forms as separate bundles",
                                key.0,
                                if key.1 { "tool" } else { "role" }
                            ),
                        });
                    }
                }
            }
        }
        if matches!(req.frame, FrameMode::Plate) {
            return Err(ValidationError::SilhouettePlateFrameUnsupported);
        }
        // Packet 248: a standalone final-G-code source IS a silhouette
        // source. It has no pipeline, though, so it has no taps to select
        // from: a request that names one is asking for something the source
        // cannot produce, and is rejected with that stated reason rather
        // than silently rendering the single whole-file projection.
        let gcode_source = matches!(req.source, VisualDebugSource::Gcode { .. });
        for tap in &req.taps {
            let id = match tap {
                TapSelector::Name(name) => name.as_str(),
                TapSelector::Detail { id } => id.as_str(),
                // Schema 1.4.0: a preparation tap is not a scheduler stage
                // and carries no Z-attributable stage capture. The
                // preparation block above already rejects a preparation tap
                // without `preparation_geometry` and any mixing of
                // `preparation_geometry` with a silhouette, so reaching
                // here is a named rejection rather than an empty stage id.
                TapSelector::Preparation { preparation } => {
                    return Err(ValidationError::SilhouetteUnsupportedForTap {
                        tap: tap_name(tap),
                        reason: format!(
                            "preparation tap 'Preparation::{}::{}' captures a post-Ready \
                             committed snapshot, not a Z-attributable scheduler stage",
                            preparation.module_id(),
                            preparation.view()
                        ),
                    });
                }
            };
            if gcode_source {
                return Err(ValidationError::SilhouetteUnsupportedForTap {
                    tap: id.to_string(),
                    reason: GCODE_SILHOUETTE_NO_TAPS_REASON.to_string(),
                });
            }
            if !SILHOUETTE_TAP_STAGE_IDS.contains(&id) {
                return Err(ValidationError::SilhouetteUnsupportedForTap {
                    tap: id.to_string(),
                    reason: silhouette_tap_rejection_reason(id),
                });
            }
        }
    }
    // NOTE: `frame: "plate"` is supported on BOTH sources. A standalone
    // `.gcode` resolves no printer profile, but it carries the slicer's own
    // config block, whose `printable_area` comment is the bed polygon. That
    // request can only fail once the file is parsed (no such comment), so it
    // is a render-time `NoPrintableArea`, not a validation-time rejection.
    match &req.source {
        VisualDebugSource::Model {
            model,
            config: _,
            module_dirs: _,
            path,
        } => {
            if path.is_some() && model.is_some() {
                return Err(ValidationError::MutuallyExclusiveSource);
            }
            if path.is_some() {
                return Err(ValidationError::MutuallyExclusiveSource);
            }
            if model.is_none() {
                return Err(ValidationError::MissingSource);
            }
            req.source.validate_model_config()?;
            // Phase 1 (ADR-0041, Model source): layers are anonymous —
            // `GlobalLayer` carries `index`/`z`/flags but no name — so
            // `LayerSelector::Name` has no resolution target and is
            // rejected here rather than silently discarded by
            // `resolve_requested_layer_indices`'s old catch-all arm. (The
            // standalone G-code source rejects `Name` separately, via the
            // pre-existing `GcodeUnsupportedLayerSelector` check in its own
            // branch of `run_visual_debug`.)
            if req
                .layers
                .iter()
                .any(|l| matches!(l, LayerSelector::Name(_)))
            {
                return Err(ValidationError::AnonymousLayerSelector);
            }
        }
        VisualDebugSource::Gcode { path, model } => {
            if path.is_some() && model.is_some() {
                return Err(ValidationError::MutuallyExclusiveSource);
            }
            if model.is_some() {
                return Err(ValidationError::MutuallyExclusiveSource);
            }
            if path.is_none() {
                return Err(ValidationError::MissingSource);
            }
            if req
                .visualizations
                .iter()
                .any(|v| v.kind() == "filled_areas")
                && req.gcode_line_width_mm.is_none()
            {
                return Err(ValidationError::GcodeLineWidth);
            }
        }
    }
    Ok(ValidatedRequest(req))
}

#[derive(Debug, Serialize)]
pub struct Manifest {
    pub schema_version: String,
    pub source: ManifestSource,
    pub resolution_scale: u32,
    pub viewport: Viewport,
    /// What the bundle's shared viewport was framed to (`"model"` /
    /// `"plate"`). Recorded so a consumer can tell a plate-framed render from
    /// a model-framed one without inferring it from the bounds.
    pub frame: String,
    pub legend_version: String,
    pub ir_schema_version: Option<String>,
    pub gcode_parser_version: Option<String>,
    pub images: Vec<ImageEntry>,
    pub warnings: Vec<String>,
    /// The per-layer stage closure that actually ran for a typed-tap
    /// capture, in fixed scheduler order (packet 158). Empty when no typed
    /// capture was requested (including the standalone G-code path).
    #[serde(default)]
    pub executed_stage_ids: Vec<String>,
    /// Layers the closure executed for scheduler-fixed-order correctness
    /// but that were not in the request's selected layers (packet 158):
    /// executed, not rendered/retained.
    #[serde(default)]
    pub layer_expansions: Vec<LayerExpansionEntry>,
    /// Global layer indices the closure actually ran the truncated stage
    /// sequence for (follow-up fix: layer-skip). Empty when no typed
    /// capture was requested. Equal to the request's selected layers today
    /// — a non-selected layer is never executed, so it never appears here.
    #[serde(default)]
    pub executed_layer_indices: Vec<i64>,
    /// Schema 1.3.0 (config-scope-resolution packet 09): the resolved
    /// layer-top Z schedule behind a model-source bundle, in millimetres
    /// (each entry is a `GlobalLayer.z` from `LayerPlanIR.global_layers`,
    /// i.e. the layer top). Present only for a model source whose request
    /// declared `schema_version` `"1.3.0"` or later; `None` — and therefore absent
    /// from the JSON — on a standalone G-code source, on a model request
    /// with no taps (no schedule is ever resolved), and on every
    /// 1.0.0/1.1.0/1.2.0 bundle, whose manifests stay byte-unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_layer_zs: Option<Vec<f64>>,
    /// Schema 1.1.0: the per-tool color table, emitted whenever any
    /// visualization in this bundle used `color_by: "tool"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_palette: Option<Vec<ToolPaletteEntry>>,
}

/// One entry in [`Manifest::layer_expansions`].
#[derive(Debug, Serialize)]
pub struct LayerExpansionEntry {
    pub layer_index: i64,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct ManifestSource {
    pub kind: String,
    pub model: Option<PathBuf>,
    pub path: Option<PathBuf>,
}

#[derive(Debug, Serialize, Clone)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Serialize)]
pub struct ImageEntry {
    pub source: String,
    pub tap: String,
    /// The global layer index this entry rendered. `None` (and absent from
    /// the manifest) only on a schema 1.2.0 silhouette entry, which is a
    /// composite over many layers and has no single index; every 1.0/1.1
    /// entry still serializes it, byte-unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer_index: Option<i64>,
    /// Tri-state, deliberately: `Some(Some(z))` serializes the number,
    /// `Some(None)` serializes JSON `null`, and `None` omits the key.
    /// The middle state is load-bearing - a standalone-G-code layer with no
    /// `;Z:` marker has always serialized `"layer_z": null`
    /// (`visual_debug_gcode::ParsedLayer::layer_z` is `None` there), so a
    /// plain `Option<f64>` + `skip_serializing_if` would silently flip that
    /// `null` to an absent key and break 1.0/1.1 byte-compatibility. Only a
    /// silhouette entry omits the key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer_z: Option<Option<f64>>,
    pub visualization: String,
    pub png_path: String,
    pub viewport: Viewport,
    pub legend_version: String,
    pub ir_schema_version: Option<String>,
    pub gcode_parser_version: Option<String>,
    pub warnings: Vec<String>,
    /// Renderer-owned typed IR payload for a typed-tap capture (packet
    /// 158). `None` for placeholder / standalone G-code entries; a rendered
    /// visualization is out of scope for this packet, so `png_path` stays
    /// empty whenever this is `Some`.
    #[serde(default)]
    pub typed_capture: Option<serde_json::Value>,
    /// The shared, bundle-wide world-space (mm) viewport this entry was
    /// rendered against (follow-up gap fix, AC-4): populated verbatim from
    /// the single `slicer_runtime::compute_viewport_bounds` call
    /// `run_model_source` makes once per bundle, before its per-capture
    /// render loop. Additive alongside `viewport` (pixel raster
    /// width/height) — AC-4 treats "viewport bounds" (world-space) and
    /// "raster dimensions" (pixel) as two distinct properties, and only
    /// `viewport` covered the latter before this field existed. `None` for
    /// an unrendered `typed_ir`-only entry (no visualization requested) or a
    /// standalone G-code-source placeholder entry — both never call the
    /// renderer, so no bounds were computed. Every entry produced by the
    /// per-capture render loop below carries the identical value, byte for
    /// byte, because they all share one `viewport_bounds` binding.
    #[serde(default)]
    pub world_bounds_mm: Option<slicer_runtime::ViewportBoundsMm>,
    /// Schema 1.1.0: the overlay event class this isolated-overlay image
    /// renders (`travel`, `seams`, ...). `None` for geometry/legacy entries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay: Option<String>,
    /// Schema 1.1.0: the structured events this overlay image's glyphs were
    /// drawn from — the LLM-primary channel; the PNG is confirmation. Same
    /// order the glyphs were drawn in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_events: Option<Vec<slicer_runtime::OverlayEvent>>,
    /// Schema 1.1.0: `"tool"` when this entry was tool-colored. Absent for
    /// the default role coloring.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_by: Option<String>,
    /// Schema 1.1.0: the resolved tool color source (`"palette"` /
    /// `"filament"`) when `color_by` is `"tool"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_color_source: Option<String>,
    /// Schema 1.2.0: the silhouette projection plane this composite was
    /// rendered on (`"front"` = X-Z, `"side"` = Y-Z). Absent on every
    /// non-silhouette entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    /// Schema 1.2.0: the global layer indices the silhouette composite
    /// actually drew, compressed to inclusive ranges. Absent on every
    /// non-silhouette entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layers_rendered: Option<Vec<LayerRangeEntry>>,
    /// Schema 1.2.0: overlay kinds composited onto this silhouette image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub composited_overlays: Option<Vec<String>>,
}

/// Resolve the seam plan required by a silhouette seam overlay. Overlay
/// requests fail closed when the seam-planner prepass did not publish a plan.
pub fn require_seam_plan(
    plan: Option<&Arc<slicer_ir::SeamPlanIR>>,
) -> Result<&slicer_ir::SeamPlanIR, VisualDebugError> {
    plan.map(Arc::as_ref).ok_or_else(|| {
        VisualDebugError::CaptureFailed("silhouette seam overlay requires a seam plan".into())
    })
}

/// One inclusive global-layer-index range in
/// [`ImageEntry::layers_rendered`]. A single layer is `start == end`, so the
/// encoding round-trips losslessly for any index set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LayerRangeEntry {
    pub start: i64,
    pub end: i64,
}

/// One row of [`Manifest::tool_palette`]: the exact RGB a tool renders as
/// under `color_by: "tool"`, so a consumer never has to reverse-map pixels.
#[derive(Debug, Serialize)]
pub struct ToolPaletteEntry {
    pub tool_index: u32,
    /// The fixed palette RGB for this index.
    pub palette_rgb: [u8; 3],
    /// The config `filament_colour` RGB, when one was resolvable (model
    /// source with `tool_color_source: "filament"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filament_rgb: Option<[u8; 3]>,
}

/// Map one requested `VisualizationSpec` to the intermediate renderer's
/// (packet 159) `RenderView`. `validate_request`'s Phase 1 (ADR-0041)
/// rejects any visualization kind this dispatch does not recognize before a
/// `ValidatedRequest` can exist, so every kind reaching this function is
/// guaranteed to be one of the three below — the former silent
/// `None`/`continue` drop is unreachable.
///
/// `diagnostic_overlay` composes with a base geometry view named via
/// `options.base` (`"filled_areas"` | `"filament_lines"`), defaulting to
/// `"filled_areas"` when `options` omits it or isn't a `Detail` spec.
fn render_view_for_visualization(
    viz: &VisualizationSpec,
    opts: &VisualizationOptions,
) -> slicer_runtime::RenderView {
    use slicer_runtime::{GeometryView, RenderView};
    match viz.kind() {
        "filled_areas" => RenderView::Geometry(GeometryView::FilledAreas),
        "filament_lines" => RenderView::Geometry(GeometryView::FilamentLines),
        "diagnostic_overlay" => match opts.base.as_deref() {
            Some("filament_lines") => RenderView::DiagnosticOverlay(GeometryView::FilamentLines),
            _ => RenderView::DiagnosticOverlay(GeometryView::FilledAreas),
        },
        other => unreachable!(
            "validate_request rejects unknown visualization kind {other:?} before this dispatch runs"
        ),
    }
}

/// Resolve per-tool colors for `tool_color_source: "filament"` from the raw
/// config source's `filament_colour` value (a `#RRGGBB` list, semicolon-
/// separated string or ConfigValue list — the same shape
/// `slicer-gcode/src/serialize.rs` reads). Unparseable entries stay `None`
/// and fall back to the fixed palette, never guessed.
fn filament_tool_colors(
    config_source: &HashMap<String, slicer_ir::ConfigValue>,
) -> slicer_runtime::ToolColors {
    let mut filament: Vec<Option<[u8; 3]>> = Vec::new();
    match config_source.get("filament_colour") {
        Some(slicer_ir::ConfigValue::String(s)) => {
            for part in s.split(';') {
                filament.push(slicer_runtime::parse_hex_color(part));
            }
        }
        Some(slicer_ir::ConfigValue::List(values)) => {
            for v in values {
                filament.push(match v {
                    slicer_ir::ConfigValue::String(s) => slicer_runtime::parse_hex_color(s),
                    _ => None,
                });
            }
        }
        _ => {}
    }
    slicer_runtime::ToolColors { filament }
}

/// The manifest's per-tool color table (schema 1.1.0), covering every fixed
/// palette slot plus any config filament colors beyond it.
fn tool_palette_entries(tool_colors: &slicer_runtime::ToolColors) -> Vec<ToolPaletteEntry> {
    let count = slicer_runtime::visual_debug_style::TOOL_PALETTE
        .len()
        .max(tool_colors.filament.len());
    (0..count as u32)
        .map(|tool_index| ToolPaletteEntry {
            tool_index,
            palette_rgb: slicer_runtime::visual_debug_style::tool_palette_color(tool_index),
            filament_rgb: tool_colors
                .filament
                .get(tool_index as usize)
                .copied()
                .flatten(),
        })
        .collect()
}

/// Filename disambiguator for a resolved `RenderView`: `Some(base)` only for
/// `DiagnosticOverlay`, naming the composed base geometry view
/// (`"filled_areas"` | `"filament_lines"`) so two `diagnostic_overlay`
/// visualizations with different `options.base` never collide on the same
/// filename (Finding 1). `None` for a plain `Geometry` view — its `viz.kind()`
/// already names the geometry view unambiguously, so no suffix is needed.
fn diagnostic_overlay_base_suffix(view: slicer_runtime::RenderView) -> Option<&'static str> {
    use slicer_runtime::{GeometryView, RenderView};
    match view {
        RenderView::DiagnosticOverlay(GeometryView::FilledAreas)
        | RenderView::OverlayIsolated(GeometryView::FilledAreas, _) => Some("filled_areas"),
        RenderView::DiagnosticOverlay(GeometryView::FilamentLines)
        | RenderView::OverlayIsolated(GeometryView::FilamentLines, _) => Some("filament_lines"),
        RenderView::Geometry(_) => None,
    }
}

/// Sanitize a tap/stage id (e.g. `"Layer::Perimeters"`) for use as a
/// filesystem path component: `:` is reserved on Windows (drive letters /
/// alternate data streams), so it is replaced with `_`.
fn sanitize_path_component(s: &str) -> String {
    s.chars().map(|c| if c == ':' { '_' } else { c }).collect()
}

/// Stable display/capture name for a tap selector.
///
/// `Name`/`Detail` yield the scheduler-stage id verbatim. A preparation tap
/// is not a stage and has no stage id: it yields the documented diagnostic
/// identity `Preparation::<module_id>::<view>` — a stable, reversible-shaped
/// name used for error messages and manifest keys, never substituted for a
/// stage id (`Preparation::` cannot collide with the `PrePass::` /
/// `PostPass::` / `Layer::` stage namespaces).
fn tap_name(tap: &TapSelector) -> String {
    match tap {
        TapSelector::Name(s) => s.clone(),
        TapSelector::Detail { id } => id.clone(),
        TapSelector::Preparation { preparation } => format!(
            "Preparation::{}::{}",
            preparation.module_id(),
            preparation.view()
        ),
    }
}
/// One real, scheduled layer against which `LayerSelector::Index` / `Range`
/// / a z-only `Detail` resolve in Phase 2 (ADR-0041). Source-agnostic: the
/// `Model` source builds this from `LayerPlanIR.global_layers`; the
/// standalone G-code source builds it from parsed `;Z:` layers
/// (`visual_debug_gcode::ParsedLayer`).
#[derive(Debug, Clone, Copy)]
struct ScheduledLayer {
    index: i64,
    z: Option<f64>,
}

/// Resolve every selector in `layers` against the real `schedule` (Phase 2,
/// ADR-0041), failing closed the instant any individual selector matches no
/// scheduled layer — a request is never silently satisfied by a subset of
/// its selectors, and no partial bundle is ever written for the rest.
/// `LayerSelector::Name` must already be rejected by `validate_request`'s
/// Phase 1 (Model source) or the gcode branch's own pre-check (G-code
/// source) by the time this runs; there is no schedule-based resolution for
/// an anonymous name in either universe.
fn resolve_layers_against_schedule(
    layers: &[LayerSelector],
    schedule: &[ScheduledLayer],
) -> Result<Vec<i64>, ValidationError> {
    let mut resolved = std::collections::BTreeSet::new();
    for selector in layers {
        let matches: Vec<i64> = match selector {
            LayerSelector::Index(i) => schedule
                .iter()
                .filter(|l| l.index == *i)
                .map(|l| l.index)
                .collect(),
            LayerSelector::Range { start, end } => schedule
                .iter()
                .filter(|l| l.index >= *start && l.index <= *end)
                .map(|l| l.index)
                .collect(),
            LayerSelector::Detail { index: Some(i), .. } => schedule
                .iter()
                .filter(|l| l.index == *i)
                .map(|l| l.index)
                .collect(),
            LayerSelector::Detail {
                index: None,
                z: Some(z),
            } => schedule
                .iter()
                .filter(|l| l.z.is_some_and(|lz| (lz - z).abs() < 1e-6))
                .map(|l| l.index)
                .collect(),
            LayerSelector::Detail {
                index: None,
                z: None,
            } => Vec::new(),
            LayerSelector::Name(_) => unreachable!(
                "LayerSelector::Name must already be rejected before schedule resolution runs"
            ),
        };
        if matches.is_empty() {
            return Err(ValidationError::LayerSelectorResolvesToNoLayer {
                selector: format!("{selector:?}"),
            });
        }
        resolved.extend(matches);
    }
    Ok(resolved.into_iter().collect())
}

/// Parse the visual-debug request's `source.config` file (the same
/// `--config` JSON format `pnp_cli slice` accepts) into a raw config-source
/// map. `None` (no `config` supplied) yields an empty map — resolved config
/// defaults still apply.
fn load_visual_debug_config(
    config: Option<&Path>,
) -> Result<HashMap<String, slicer_ir::ConfigValue>, VisualDebugError> {
    let Some(path) = config else {
        return Ok(HashMap::new());
    };
    let text = fs::read_to_string(path).map_err(|e| {
        VisualDebugError::CaptureFailed(format!("failed to read config {}: {e}", path.display()))
    })?;
    slicer_runtime::parse_cli_config_source(&text).map_err(|e| {
        VisualDebugError::CaptureFailed(format!("failed to parse config {}: {e}", path.display()))
    })
}

/// The loaded model's world-space XY extent in millimeters, margin included,
/// or `None` if the mesh carries no usable extent (no objects, or a degenerate
/// box) — in which case the caller falls back to the captured geometry's own
/// bounds.
///
/// Reads `MeshIR::build_volume`, which `slicer_model_io::load_model` already
/// computes as the union AABB over every object's vertices. Those vertices are
/// the exact ones the prepass slices (every `ObjectMesh.transform` is identity
/// out of `assemble_object`), so this box and the downstream `SliceIR`
/// polygons share one origin and one mm scale.
///
/// The Z extent is deliberately ignored: this is the model's silhouette across
/// *all* layers, which is precisely why the viewport it produces is stable no
/// matter which layers a request selects.
fn mesh_xy_bounds(mesh: &slicer_ir::MeshIR) -> Option<slicer_runtime::ViewportBoundsMm> {
    if mesh.objects.is_empty() {
        return None;
    }
    let bv = mesh.build_volume;
    let bounds = slicer_runtime::ViewportBoundsMm {
        min_x: bv.min.x,
        min_y: bv.min.y,
        max_x: bv.max.x,
        max_y: bv.max.y,
    };
    let degenerate = !(bounds.min_x.is_finite()
        && bounds.min_y.is_finite()
        && bounds.max_x.is_finite()
        && bounds.max_y.is_finite())
        || bounds.max_x <= bounds.min_x
        || bounds.max_y <= bounds.min_y;
    if degenerate {
        return None;
    }
    Some(bounds.with_margin())
}

/// The model-wide silhouette plane extent in millimeters (packet 247, D3):
/// horizontal axis = the mesh's X (front) or Y (side) extent, vertical axis
/// = its **Z** extent, both read from the same `MeshIR::build_volume`
/// `mesh_xy_bounds` reads.
///
/// This is what makes the Z frame *model-wide* rather than selection-wide: it
/// never varies with which layers a request selected, so two silhouette
/// bundles over one model are directly comparable (AC-7).
///
/// Returned **unmargined**, unlike `mesh_xy_bounds`:
/// `compute_silhouette_viewport_bounds` applies `with_margin` itself after
/// unioning with the captured geometry. Degenerate handling mirrors
/// `mesh_xy_bounds` — a non-finite or collapsed box yields `None` and the
/// viewport falls back to captured geometry alone.
fn mesh_silhouette_plane_extent(
    mesh: &slicer_ir::MeshIR,
    view: slicer_runtime::SilhouetteView,
) -> Option<slicer_runtime::ViewportBoundsMm> {
    if mesh.objects.is_empty() {
        return None;
    }
    let bv = mesh.build_volume;
    let (min_h, max_h) = match view {
        slicer_runtime::SilhouetteView::Front => (bv.min.x, bv.max.x),
        slicer_runtime::SilhouetteView::Side => (bv.min.y, bv.max.y),
    };
    let bounds = slicer_runtime::ViewportBoundsMm {
        min_x: min_h,
        min_y: bv.min.z,
        max_x: max_h,
        max_y: bv.max.z,
    };
    let degenerate = !(bounds.min_x.is_finite()
        && bounds.min_y.is_finite()
        && bounds.max_x.is_finite()
        && bounds.max_y.is_finite())
        || bounds.max_x <= bounds.min_x
        || bounds.max_y <= bounds.min_y;
    if degenerate {
        return None;
    }
    Some(bounds)
}

/// Compress an ascending, de-duplicated global-layer-index list into maximal
/// inclusive runs for [`ImageEntry::layers_rendered`]. Lossless: a lone index
/// becomes `start == end`.
fn compress_layer_ranges(indices: &[i64]) -> Vec<LayerRangeEntry> {
    let mut out: Vec<LayerRangeEntry> = Vec::new();
    for &i in indices {
        match out.last_mut() {
            Some(last) if i == last.end + 1 => last.end = i,
            _ => out.push(LayerRangeEntry { start: i, end: i }),
        }
    }
    out
}

/// The printer bed's XY extent in millimeters, margin included, for
/// `frame: "plate"`.
///
/// `printable_area` is an interleaved `[x0, y0, x1, y1, ...]` polygon in mm
/// (`slicer-ir/src/resolved_config.rs`), so this takes its bounding box —
/// correct for the rectangular beds the default describes, and a sane
/// enclosing frame for a delta's circular bed.
///
/// Fails closed rather than silently falling back to model framing: a request
/// that asked for the plate and quietly got the model would be a misleading
/// image, which is the one thing a debugging tool must never produce.
fn plate_xy_bounds(
    config: &slicer_ir::ResolvedConfig,
) -> Result<slicer_runtime::ViewportBoundsMm, VisualDebugError> {
    let pts = &config.printable_area;
    if pts.len() < 6 || !pts.len().is_multiple_of(2) {
        return Err(VisualDebugError::InvalidBedShape(format!(
            "printable_area must be at least 3 points as interleaved [x0, y0, x1, y1, ...] mm; \
             got {} value(s)",
            pts.len()
        )));
    }
    let (mut min_x, mut min_y) = (f64::MAX, f64::MAX);
    let (mut max_x, mut max_y) = (f64::MIN, f64::MIN);
    for xy in pts.as_chunks::<2>().0 {
        if !xy[0].is_finite() || !xy[1].is_finite() {
            return Err(VisualDebugError::InvalidBedShape(
                "printable_area has a non-finite coordinate".into(),
            ));
        }
        min_x = min_x.min(xy[0]);
        max_x = max_x.max(xy[0]);
        min_y = min_y.min(xy[1]);
        max_y = max_y.max(xy[1]);
    }
    if max_x <= min_x || max_y <= min_y {
        return Err(VisualDebugError::InvalidBedShape(format!(
            "printable_area encloses no area; got x [{min_x}..{max_x}], y [{min_y}..{max_y}]"
        )));
    }
    Ok(slicer_runtime::ViewportBoundsMm {
        min_x: min_x as f32,
        min_y: min_y as f32,
        max_x: max_x as f32,
        max_y: max_y as f32,
    }
    .with_margin())
}

/// Shared error mapping for both capture closures (arena `execute_captured_stages`
/// and Blackboard-read `execute_blackboard_taps`, packet 161 Step 3): both
/// return `slicer_runtime::CaptureExecutionError`, so one mapping keeps the
/// two call sites in [`run_model_source`] from drifting.
fn map_capture_error(e: slicer_runtime::CaptureExecutionError) -> VisualDebugError {
    match e {
        slicer_runtime::CaptureExecutionError::UnknownTap { tap } => {
            VisualDebugError::UnsupportedTap(tap)
        }
        slicer_runtime::CaptureExecutionError::NoApplicableLayer => {
            VisualDebugError::NoApplicableLayer
        }
        other => VisualDebugError::CaptureFailed(other.to_string()),
    }
}

/// Drives the whole-print pipeline prefix (all layers -> finalization ->
/// postpass) so the two PostPass taps (`PostPass::LayerFinalization`,
/// `PostPass::GCodeEmit` — packet 161, Step 5, the third tap class per
/// ADR-0040) can read IR that only exists after the whole print's per-layer
/// and finalization tiers complete — unlike the arena
/// (`execute_captured_stages`) and Blackboard-read (`execute_blackboard_taps`)
/// closures, there is no bounded per-layer truncation available here: the
/// finalized `Vec<LayerCollectionIR>` and the emitted `GCodeIR` are each a
/// single whole-print artifact.
///
/// This is the one documented minimal-closure deviation: the returned
/// [`slicer_runtime::CaptureOutput`]'s `closure_stage_ids` and
/// `executed_layer_indices` report every stage and every real layer in the
/// print, not just the request's selected subset — even though only the
/// request's selected layers end up as [`slicer_runtime::StageCapture`] rows
/// (the renderer, packet 161 Step 6, further restricts
/// `CapturedIr::LayerFinalization` to just the requested layer when it
/// renders it; `CapturedIr::GCodeEmit` has no per-layer marker to restrict
/// on at all — see `gcode_shapes`'s doc comment in
/// `visual_debug_render.rs` — so it renders the whole captured `GCodeIR`
/// unfiltered).
///
/// The `DefaultGCodeEmitter`/`DefaultGCodeSerializer` instances constructed
/// here are deliberately minimal — no per-object/per-tool resolved-config
/// threading, no thumbnail/CONFIG_BLOCK wiring — mirroring
/// `prepare_prepass_context`'s own "deliberately narrower than `run_slice`"
/// scope note: none of that machinery changes the finalized
/// `LayerCollectionIR`/`GCodeIR` shape this capture needs, only cosmetic
/// G-code formatting choices that belong to `pnp_cli slice`'s production
/// emission path, not visual-debug capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostpassCaptureShape {
    PerLayer,
    WholePrint,
}

/// Builds deterministic visual-debug rows from whole-print postpass artifacts.
pub fn postpass_stage_captures(
    capture: &slicer_runtime::postpass::PostPassCapture,
    stage_ids: &[String],
    applicable: &[u32],
    applicable_layer_z: &dyn Fn(u32) -> f32,
    shape: PostpassCaptureShape,
) -> Vec<slicer_runtime::StageCapture> {
    let mut captures = Vec::new();
    match shape {
        PostpassCaptureShape::PerLayer => {
            for &layer_index in applicable {
                let layer_z = applicable_layer_z(layer_index);
                for tap in stage_ids {
                    let ir = match tap.as_str() {
                        "PostPass::LayerFinalization" => {
                            slicer_runtime::CapturedIr::LayerFinalization(
                                capture.finalized_layers.clone(),
                            )
                        }
                        "PostPass::GCodeEmit" => {
                            slicer_runtime::CapturedIr::GCodeEmit(capture.gcode_ir.clone())
                        }
                        _ => unreachable!(
                            "tap validated against POSTPASS_TAP_STAGE_IDS at function entry"
                        ),
                    };
                    captures.push(slicer_runtime::StageCapture {
                        stage_id: tap.clone(),
                        layer_index,
                        layer_z,
                        ir,
                    });
                }
            }
        }
        PostpassCaptureShape::WholePrint => {
            for tap in stage_ids {
                let ir = match tap.as_str() {
                    "PostPass::LayerFinalization" => slicer_runtime::CapturedIr::LayerFinalization(
                        capture.finalized_layers.clone(),
                    ),
                    "PostPass::GCodeEmit" => {
                        slicer_runtime::CapturedIr::GCodeEmit(capture.gcode_ir.clone())
                    }
                    _ => unreachable!(
                        "tap validated against POSTPASS_TAP_STAGE_IDS at function entry"
                    ),
                };
                // Whole-print rows have no meaningful layer identity.
                captures.push(slicer_runtime::StageCapture {
                    stage_id: tap.clone(),
                    layer_index: 0,
                    layer_z: 0.0,
                    ir,
                });
            }
        }
    }
    captures.sort_by_key(|c| {
        (
            slicer_runtime::STAGE_ORDER
                .iter()
                .position(|s| *s == c.stage_id.as_str())
                .unwrap_or(usize::MAX),
            c.layer_index,
        )
    });
    captures
}

/// The model-mode `PostPass::GCodeEmit` emitter: builds the feedrate table
/// from the request's already-parsed config source through the same
/// `FeedrateConfig::from_raw_config` path `pnp_cli slice` uses, and hands over
/// the resolved configs the model path already resolved.
///
/// This exists so the request's `[speeds]` keys reach the emitted `F` values:
/// a request with `outer_wall_speed = 0` is asking to see the automatic
/// volumetric branch, and `DefaultGCodeEmitter::new`'s
/// `FeedrateConfig::default()` (60 mm/s outer wall) would emit a different
/// feedrate than the request specified.
///
/// `tool_configs` is the map the normal runtime resolver produced and
/// `prepare_prepass_context` retained on [`slicer_runtime::PrepassContext`];
/// it is passed straight to `with_tool_configs` — no second resolution.
fn model_gcode_emitter(
    config_source: &HashMap<String, slicer_ir::ConfigValue>,
    resolved_config: &slicer_ir::ResolvedConfig,
    tool_configs: &std::collections::BTreeMap<u32, slicer_ir::ResolvedConfig>,
) -> slicer_runtime::DefaultGCodeEmitter {
    slicer_runtime::DefaultGCodeEmitter::new_with_config(
        "pnp_cli visual-debug".to_string(),
        slicer_ir::FeedrateConfig::from_raw_config(config_source),
    )
    .with_resolved_config(resolved_config.clone())
    .with_tool_configs(tool_configs.clone())
}

fn run_postpass_taps(
    ctx: &mut slicer_runtime::PrepassContext,
    config_source: &HashMap<String, slicer_ir::ConfigValue>,
    request: &slicer_runtime::CaptureRequest,
    support_tools: slicer_runtime::layer_executor::SupportToolSelection,
    shape: PostpassCaptureShape,
) -> Result<(slicer_runtime::CaptureOutput, Vec<(u32, f32)>), VisualDebugError> {
    for tap in &request.stage_ids {
        if !slicer_runtime::layer_executor::POSTPASS_TAP_STAGE_IDS.contains(&tap.as_str()) {
            return Err(VisualDebugError::UnsupportedTap(tap.clone()));
        }
    }
    if request.stage_ids.is_empty() {
        return Ok((slicer_runtime::CaptureOutput::default(), Vec::new()));
    }

    // Tier 2: run every per-layer stage for every layer (no truncation —
    // the finalization/emission tiers below need every layer's committed
    // LayerCollectionIR).
    //
    // visual-debug builds its `PrepassContext` directly and never constructs a
    // `PipelineConfig`, so it has no anchored-entity payload of its own: the
    // empty slice below is the behaviour-preserving choice.
    let (committed_events, _layer_audits) =
        slicer_runtime::layer_executor::execute_per_layer_with_committed_anchored_events_and_support_tools(
            &ctx.plan,
            &ctx.blackboard,
            &ctx.layer_runner,
            &slicer_runtime::NoopLayerProgressSink,
            &ctx.wasm_handles,
            support_tools,
            &[],
        )
        .map_err(|e| VisualDebugError::CaptureFailed(e.to_string()))?;
    let mut layer_irs = slicer_runtime::anchored_rows::synthesize_anchored_rows(committed_events)
        .map_err(|e| VisualDebugError::CaptureFailed(e.to_string()))?;

    // Tier 3: layer finalization (module-based, if any is bound in this plan).
    slicer_runtime::execute_layer_finalization(
        &ctx.plan,
        &ctx.blackboard,
        &ctx.layer_runner,
        &mut layer_irs,
        &ctx.wasm_handles,
    )
    .map_err(|e| VisualDebugError::CaptureFailed(e.to_string()))?;

    // Tier 4: postpass, with the read-only capture sink enabled so we get
    // back the finalized (travel-reconciled) layers and the initially
    // emitted GCodeIR without altering what would ordinarily be emitted.
    let emitter = model_gcode_emitter(
        config_source,
        &ctx.default_resolved_config,
        &ctx.tool_configs,
    );
    let serializer = slicer_runtime::DefaultGCodeSerializer::new();
    let mut capture = slicer_runtime::postpass::PostPassCapture::default();
    slicer_runtime::postpass::execute_postpass_with_capture(
        &ctx.plan,
        &layer_irs,
        &ctx.blackboard,
        &emitter,
        &serializer,
        &mut ctx.layer_runner,
        &slicer_runtime::NoopInstrumentation,
        &ctx.wasm_handles,
        Some(&mut capture),
    )
    .map_err(|e| VisualDebugError::CaptureFailed(e.to_string()))?;

    let real_layer_indices: std::collections::BTreeSet<u32> = capture
        .finalized_layers
        .iter()
        .map(|l| l.global_layer_index)
        .collect();
    let mut finalized_schedule: Vec<(u32, f32)> = capture
        .finalized_layers
        .iter()
        .map(|layer| (layer.global_layer_index, layer.z))
        .collect();
    finalized_schedule.sort_by_key(|(index, _)| *index);
    let applicable: std::collections::BTreeSet<u32> = request
        .layer_indices
        .iter()
        .copied()
        .filter(|i| real_layer_indices.contains(i))
        .collect();
    if applicable.is_empty() {
        return Err(VisualDebugError::NoApplicableLayer);
    }

    let captures = postpass_stage_captures(
        &capture,
        &request.stage_ids,
        &applicable.iter().copied().collect::<Vec<_>>(),
        &|layer_index| {
            capture
                .finalized_layers
                .iter()
                .find(|l| l.global_layer_index == layer_index)
                .map(|l| l.z)
                .unwrap_or(0.0)
        },
        shape,
    );

    // Whole-print closure (this function's documented minimal-closure
    // deviation): every per-layer / finalization / postpass stage, and
    // every real layer in the print — not just the request's selected
    // subset — because neither tap's source IR exists until the whole
    // print has run through postpass.
    let mut closure_stage_ids: Vec<String> = ctx
        .plan
        .per_layer_stages
        .iter()
        .map(|s| s.stage_id.clone())
        .collect();
    closure_stage_ids.push("PostPass::LayerFinalization".to_string());
    closure_stage_ids.push("PostPass::GCodeEmit".to_string());
    closure_stage_ids.extend(ctx.plan.postpass_stages.iter().map(|s| s.stage_id.clone()));
    closure_stage_ids.push("PostPass::GCodeSerialize".to_string());

    Ok((
        slicer_runtime::CaptureOutput {
            captures,
            expansions: Vec::new(),
            closure_stage_ids,
            executed_layer_indices: real_layer_indices.into_iter().collect(),
        },
        finalized_schedule,
    ))
}

/// Canonical stable string name for a [`slicer_ir::PaintSemantic`], mirroring
/// `slicer_core`'s `compose_variants::semantic_name`. Used only for JSON
/// serialization of `segment_annotations` map keys in
/// [`capture_ir_to_json`].
fn paint_semantic_name(semantic: &slicer_ir::PaintSemantic) -> String {
    match semantic {
        slicer_ir::PaintSemantic::Material => "material".to_owned(),
        slicer_ir::PaintSemantic::FuzzySkin => "fuzzy_skin".to_owned(),
        slicer_ir::PaintSemantic::SupportEnforcer => "support_enforcer".to_owned(),
        slicer_ir::PaintSemantic::SupportBlocker => "support_blocker".to_owned(),
        slicer_ir::PaintSemantic::Custom(name) => name.clone(),
    }
}

/// Serialize a [`slicer_runtime::CapturedIr`] to a JSON value, or `None` on
/// serialization failure.
///
/// A straight `serde_json::to_value(&capture.ir)` silently produced `None` —
/// and therefore a null `typed_capture` — for any `Layer::Slice` tap whose
/// regions carry custom paint annotations. Root cause: `serde_json`'s map
/// `KeySerializer` rejects the `PaintSemantic::Custom(String)` *newtype
/// variant* when it appears as a `HashMap` key, raising
/// `"key must be a string"`. `Custom` semantics are production-standard
/// (`seam_enforcer`, `seam_blocker`, module IDs), so this was a latent
/// production bug for any model with a non-empty
/// `SlicedRegion.segment_annotations`, not a fixture artifact — a synthetic
/// mixed-density fixture only *exposed* it because calicat's slices happen to
/// carry an empty `segment_annotations` map.
///
/// The `Slice` variant is therefore rebuilt with `segment_annotations` keys
/// normalized to their canonical string names via [`paint_semantic_name`]
/// (the same mapping the rest of the codebase uses to name variants); every
/// other `CapturedIr` variant serializes through its derived `Serialize`
/// unchanged. The field list mirrors `SlicedRegion`/`SliceIR` in
/// `crates/slicer-ir/src/slice_ir.rs` — keep them in the same order.
fn capture_ir_to_json(ir: &slicer_runtime::CapturedIr) -> Option<serde_json::Value> {
    let slice = match ir {
        slicer_runtime::CapturedIr::Slice(slice) => slice,
        other => return serde_json::to_value(other).ok(),
    };
    let mut regions = Vec::with_capacity(slice.regions.len());
    for region in &slice.regions {
        let mut obj = serde_json::Map::new();
        obj.insert(
            "object_id".into(),
            serde_json::to_value(&region.object_id).ok()?,
        );
        obj.insert(
            "region_id".into(),
            serde_json::to_value(&region.region_id).ok()?,
        );
        obj.insert(
            "polygons".into(),
            serde_json::to_value(&region.polygons).ok()?,
        );
        obj.insert(
            "infill_areas".into(),
            serde_json::to_value(&region.infill_areas).ok()?,
        );
        obj.insert(
            "nonplanar_surface".into(),
            serde_json::to_value(&region.nonplanar_surface).ok()?,
        );
        obj.insert(
            "effective_layer_height".into(),
            serde_json::to_value(&region.effective_layer_height).ok()?,
        );
        let mut annotations = serde_json::Map::new();
        for (semantic, per_layer) in &region.segment_annotations {
            annotations.insert(
                paint_semantic_name(semantic),
                serde_json::to_value(per_layer).ok()?,
            );
        }
        obj.insert(
            "segment_annotations".into(),
            serde_json::Value::Object(annotations),
        );
        obj.insert(
            "variant_chain".into(),
            serde_json::to_value(&region.variant_chain).ok()?,
        );
        obj.insert(
            "top_shell_index".into(),
            serde_json::to_value(&region.top_shell_index).ok()?,
        );
        obj.insert(
            "bottom_shell_index".into(),
            serde_json::to_value(&region.bottom_shell_index).ok()?,
        );
        obj.insert(
            "top_solid_fill".into(),
            serde_json::to_value(&region.top_solid_fill).ok()?,
        );
        obj.insert(
            "bottom_solid_fill".into(),
            serde_json::to_value(&region.bottom_solid_fill).ok()?,
        );
        obj.insert(
            "is_bridge".into(),
            serde_json::to_value(&region.is_bridge).ok()?,
        );
        obj.insert(
            "bridge_areas".into(),
            serde_json::to_value(&region.bridge_areas).ok()?,
        );
        obj.insert(
            "bridge_orientation_deg".into(),
            serde_json::to_value(&region.bridge_orientation_deg).ok()?,
        );
        obj.insert(
            "sparse_infill_area".into(),
            serde_json::to_value(&region.sparse_infill_area).ok()?,
        );
        obj.insert(
            "internal_solid_fill".into(),
            serde_json::to_value(&region.internal_solid_fill).ok()?,
        );
        obj.insert(
            "internal_bridge_areas".into(),
            serde_json::to_value(&region.internal_bridge_areas).ok()?,
        );
        obj.insert(
            "internal_bridge_angles_deg".into(),
            serde_json::to_value(&region.internal_bridge_angles_deg).ok()?,
        );
        obj.insert(
            "raft_fill".into(),
            serde_json::to_value(&region.raft_fill).ok()?,
        );
        regions.push(serde_json::Value::Object(obj));
    }
    let mut slice_obj = serde_json::Map::new();
    slice_obj.insert(
        "schema_version".into(),
        serde_json::to_value(&slice.schema_version).ok()?,
    );
    slice_obj.insert(
        "global_layer_index".into(),
        serde_json::to_value(&slice.global_layer_index).ok()?,
    );
    slice_obj.insert("z".into(), serde_json::to_value(&slice.z).ok()?);
    slice_obj.insert("regions".into(), serde_json::Value::Array(regions));
    // `CapturedIr` is internally tagged (`#[serde(tag = "kind", content = "value")]`
    // in `layer_executor.rs`), so the SliceIR must be wrapped in `{"kind": ..., "value": ...}`.
    let mut tagged = serde_json::Map::new();
    tagged.insert("kind".into(), serde_json::Value::String("Slice".into()));
    tagged.insert("value".into(), serde_json::Value::Object(slice_obj));
    Some(serde_json::Value::Object(tagged))
}

/// Render the ordinary scheduler-stage entries of one bundle from captures
/// that have already been taken by a real pipeline run.
///
/// Shared by [`run_model_source`]'s non-silhouette path and the schema-1.4.0
/// preparation path ([`run_preparation_visual_debug`]), which mixes ordinary
/// stage taps with preparation taps without ever re-running the slice (AC-5).
/// Preparation projection captures are skipped here: they are rendered and
/// written as typed preparation entries by the preparation path, never as an
/// ordinary stage image.
///
/// `layer_plan` is the prepass-committed `LayerPlanIR` when the caller still
/// holds one (the legacy `PrepassContext`). The preparation facade returns
/// typed captures only, so a mixed preparation bundle passes `None` and its
/// `diagnostic_overlay` images carry no layer-plan flags marker; every other
/// entry field and every filename matches the legacy loop exactly.
#[allow(clippy::type_complexity)]
fn render_stage_entries(
    captures: &[slicer_runtime::StageCapture],
    req: &VisualDebugRequest,
    viewport: &Viewport,
    viewport_bounds: slicer_runtime::ViewportBoundsMm,
    config_source_raw: &HashMap<String, slicer_ir::ConfigValue>,
    layer_plan: Option<&slicer_ir::LayerPlanIR>,
) -> Result<
    (
        Vec<ImageEntry>,
        Vec<(String, Vec<u8>)>,
        Option<Vec<ToolPaletteEntry>>,
    ),
    VisualDebugError,
> {
    let legend = legend_version_for(&req.schema_version).to_string();
    let mut images: Vec<ImageEntry> = Vec::new();
    let mut rendered_files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut tool_palette: Option<Vec<ToolPaletteEntry>> = None;
    for capture in captures {
        if matches!(
            capture.ir,
            slicer_runtime::CapturedIr::PreparationProjection(_)
        ) {
            continue;
        }
        for viz in req
            .visualizations
            .iter()
            .filter(|viz| viz.kind() != PREPARATION_GEOMETRY_KIND)
        {
            let opts = effective_visualization_options(&req.schema_version, viz);
            let render_view = render_view_for_visualization(viz, &opts);
            // Schema 1.1.0 style: color_by / tool_color_source.
            let color_by = opts.color_by();
            let use_filament = opts.tool_color_source.as_deref() == Some("filament");
            let tool_colors = if use_filament {
                filament_tool_colors(config_source_raw)
            } else {
                slicer_runtime::ToolColors::default()
            };
            if color_by == slicer_runtime::ColorBy::Tool && tool_palette.is_none() {
                tool_palette = Some(tool_palette_entries(&tool_colors));
            }
            let render_style = slicer_runtime::RenderStyle {
                color_by,
                tool_colors,
            };
            // Schema 1.1.0 isolated overlays: one image per enabled
            // overlay kind, faint base + that kind's glyphs, with the
            // events mirrored onto the manifest entry.
            let overlay_kinds = opts.overlay_kinds();
            if !overlay_kinds.is_empty() {
                let base_view = match render_view {
                    slicer_runtime::RenderView::DiagnosticOverlay(g) => g,
                    _ => unreachable!("overlays validate only on diagnostic_overlay"),
                };
                for kind in overlay_kinds {
                    let view = slicer_runtime::RenderView::OverlayIsolated(base_view, kind);
                    let (rendered, events) = slicer_runtime::render_stage_capture_styled(
                        capture,
                        view,
                        req.resolution_scale,
                        viewport_bounds,
                        None,
                        &slicer_runtime::RenderStyle::default(),
                    )
                    .map_err(|e| VisualDebugError::RenderFailed(e.to_string()))?;
                    let file_name = format!(
                        "{}_overlay_{}_l{}.png",
                        sanitize_path_component(&capture.stage_id),
                        kind.name(),
                        capture.layer_index
                    );
                    let relative_path = format!("images/{file_name}");
                    rendered_files.push((relative_path.clone(), rendered.png_bytes));
                    images.push(ImageEntry {
                        source: "model".into(),
                        tap: capture.stage_id.clone(),
                        layer_index: Some(capture.layer_index as i64),
                        layer_z: Some(Some(capture.layer_z as f64)),
                        visualization: viz.kind().to_string(),
                        png_path: relative_path,
                        viewport: viewport.clone(),
                        legend_version: legend.clone(),
                        ir_schema_version: Some(capture.ir.schema_version_string()),
                        gcode_parser_version: None,
                        warnings: Vec::new(),
                        typed_capture: capture_ir_to_json(&capture.ir),
                        world_bounds_mm: Some(viewport_bounds),
                        overlay: Some(kind.name().to_string()),
                        overlay_events: Some(events),
                        color_by: None,
                        tool_color_source: None,
                        view: None,
                        layers_rendered: None,
                        composited_overlays: None,
                    });
                }
                continue;
            }
            // `LayerPlanIR` diagnostic overlay (packet 161, Step 7):
            // `LayerPlanning` has no standalone tap/`CapturedIr`
            // variant, so its sync/non-planar/active-region flags only
            // ever reach a rendered image here, threaded from the
            // Model-source `PrepassContext::blackboard` opt-in — never
            // drawn for a plain `RenderView::Geometry` request (see
            // `render_stage_capture`'s doc comment), and never available
            // for a preparation-only facade (which returns no blackboard).
            let layer_plan_layer = if matches!(
                render_view,
                slicer_runtime::RenderView::DiagnosticOverlay(_)
            ) {
                layer_plan.and_then(|lp| {
                    lp.global_layers
                        .iter()
                        .find(|gl| gl.index == capture.layer_index)
                })
            } else {
                None
            };
            let (rendered, _events) = slicer_runtime::render_stage_capture_styled(
                capture,
                render_view,
                req.resolution_scale,
                viewport_bounds,
                layer_plan_layer,
                &render_style,
            )
            .map_err(|e| VisualDebugError::RenderFailed(e.to_string()))?;
            // `viz.kind()` alone collides for two `diagnostic_overlay`
            // visualizations with different `options.base` (both kind
            // "diagnostic_overlay") — append the resolved base geometry
            // view so two different bases never share a filename/manifest
            // row (Finding 1). Non-overlay kinds have no such ambiguity:
            // `viz.kind()` already names the geometry view directly.
            let base_suffix = diagnostic_overlay_base_suffix(render_view);
            let file_name = match base_suffix {
                Some(base) => format!(
                    "{}_{}_{}_l{}.png",
                    sanitize_path_component(&capture.stage_id),
                    viz.kind(),
                    base,
                    capture.layer_index
                ),
                None => format!(
                    "{}_{}_l{}.png",
                    sanitize_path_component(&capture.stage_id),
                    viz.kind(),
                    capture.layer_index
                ),
            };
            let relative_path = format!("images/{file_name}");
            rendered_files.push((relative_path.clone(), rendered.png_bytes));
            images.push(ImageEntry {
                source: "model".into(),
                tap: capture.stage_id.clone(),
                layer_index: Some(capture.layer_index as i64),
                layer_z: Some(Some(capture.layer_z as f64)),
                visualization: viz.kind().to_string(),
                png_path: relative_path,
                viewport: viewport.clone(),
                legend_version: legend.clone(),
                ir_schema_version: Some(capture.ir.schema_version_string()),
                gcode_parser_version: None,
                warnings: Vec::new(),
                typed_capture: capture_ir_to_json(&capture.ir),
                world_bounds_mm: Some(viewport_bounds),
                overlay: None,
                overlay_events: None,
                color_by: (color_by == slicer_runtime::ColorBy::Tool).then(|| "tool".to_string()),
                tool_color_source: (color_by == slicer_runtime::ColorBy::Tool)
                    .then(|| if use_filament { "filament" } else { "palette" }.to_string()),
                view: None,
                layers_rendered: None,
                composited_overlays: None,
            });
        }
    }
    Ok((images, rendered_files, tool_palette))
}

/// The `Model`-source body of [`run_visual_debug`] (packet 158): validates
/// the requested taps and layers, and — only when taps were actually
/// requested — loads the model and modules, runs the scheduler dependency
/// closure through the furthest requested tap, and translates the typed
/// captures into `ImageEntry` rows. An empty `taps` list produces an empty
/// bundle (no model load, no module load, no execution) exactly like the
/// packet-157 placeholder, so requests that only exercise the standalone
/// bundle contract (create/overwrite/atomicity) are unaffected.
#[allow(clippy::type_complexity)]
fn run_model_source(
    model: &Option<PathBuf>,
    config: &Option<PathBuf>,
    module_dirs: &[PathBuf],
    req: &VisualDebugRequest,
    viewport: &Viewport,
) -> Result<
    (
        ManifestSource,
        Option<String>,
        Option<String>,
        Vec<ImageEntry>,
        Vec<String>,
        Vec<LayerExpansionEntry>,
        Vec<i64>,
        Option<Vec<f64>>,
        Vec<(String, Vec<u8>)>,
        Option<Vec<ToolPaletteEntry>>,
    ),
    VisualDebugError,
> {
    let source = ManifestSource {
        kind: "model".into(),
        model: model.clone(),
        path: None,
    };

    let tap_ids: Vec<String> = req.taps.iter().map(tap_name).collect();
    for tap in &tap_ids {
        if !slicer_runtime::SUPPORTED_TAP_STAGE_IDS.contains(&tap.as_str())
            && !slicer_runtime::layer_executor::BLACKBOARD_TAP_STAGE_IDS.contains(&tap.as_str())
            && !slicer_runtime::layer_executor::POSTPASS_TAP_STAGE_IDS.contains(&tap.as_str())
        {
            return Err(VisualDebugError::UnsupportedTap(tap.clone()));
        }
    }
    if tap_ids.is_empty() {
        // No taps selected: nothing to capture. Model/modules are never
        // touched (AC-N1 — ordinary slicing and no-tap requests must not
        // pay any capture cost). No schedule is ever resolved, so no
        // `scheduled_layer_zs` is reported either.
        return Ok((
            source,
            Some(VERSION.into()),
            None,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
            None,
        ));
    }

    // A literal empty `layers` list has no selector to resolve at all — fail
    // before ever touching the model/config/modules (AC-N4's coarse guard,
    // preserved from the prior implementation). A non-empty list may still
    // contain a selector that resolves to no layer once the real schedule
    // is known (Phase 2, below) — that is a distinct, later failure mode.
    if req.layers.is_empty() {
        return Err(VisualDebugError::NoApplicableLayer);
    }

    let model_path = model
        .clone()
        .expect("validate_request: model source requires `model`");
    let mesh = slicer_model_io::load_model(&model_path).map_err(|e| {
        VisualDebugError::CaptureFailed(format!(
            "failed to load model {}: {e}",
            model_path.display()
        ))
    })?;
    let config_source = load_visual_debug_config(config.as_deref())?;
    // Model-authored layer ranges live only in a 3MF project's
    // `Metadata/layer_config_ranges.xml` member; bare meshes (STL/OBJ) cannot
    // carry them and are not probed. Parse once here and map one-based object
    // ordinals onto the loaded MeshIR object order, matching the slice arm in
    // `main.rs`; a malformed member or unmappable ordinal fails the whole
    // request before any module loads.
    let layer_ranges: Vec<slicer_config::LayerRangeInput> = if matches!(
        slicer_model_io::detect_format(&model_path),
        Ok(slicer_model_io::ModelFormat::ThreeMf)
    ) {
        let raw = slicer_model_io::read_3mf_layer_config_ranges(&model_path).map_err(|e| {
            VisualDebugError::CaptureFailed(format!(
                "failed to read layer ranges from {}: {e}",
                model_path.display()
            ))
        })?;
        let object_ids: Vec<slicer_ir::ObjectId> = mesh
            .objects
            .iter()
            .map(|object| object.id.clone())
            .collect();
        slicer_model_io::map_layer_config_ranges(&raw, &object_ids)
            .map_err(|e| {
                VisualDebugError::CaptureFailed(format!(
                    "failed to map layer ranges from {}: {e}",
                    model_path.display()
                ))
            })?
            .into_iter()
            .map(|range| slicer_config::LayerRangeInput {
                object_id: range.object_id,
                source_index: range.source_index,
                min_z: range.min_z,
                max_z: range.max_z,
                values: range.values,
            })
            .collect()
    } else {
        Vec::new()
    };
    // Retained raw copy: `tool_color_source: "filament"` reads the authored
    // `filament_colour` palette from the raw source map (the same key
    // `slicer-gcode`'s serializer reads), which `prepare_prepass_context`
    // consumes below.
    let config_source_raw = config_source.clone();

    // The model-wide XY extent, captured before `mesh` is moved into the
    // prepass context below.
    //
    // `load_model` already computed this as the union AABB over every object
    // (`slicer-model-io/src/loader.rs`, `compute_bounding_box_union`), and
    // `assemble_object` leaves every `ObjectMesh.transform` as identity — a
    // 3MF's authored world transform is baked into its vertices at load. The
    // prepass slices those same vertices through that same (identity)
    // transform, so `build_volume` and the resulting `SliceIR` polygons share
    // one mm origin: there is no centering, auto-arrange, or instance
    // placement anywhere in this pipeline to offset them.
    //
    // This is what makes the viewport *model-wide* rather than
    // selection-wide: it does not vary with which layers a request selected,
    // so two bundles over one model can be compared stage-to-stage.
    let model_bounds = mesh_xy_bounds(&mesh);

    // Schema 1.2.0 silhouette bundle (packet 247): one bundle is either
    // all-silhouette or all-XY (the mixing ban, enforced in
    // `validate_request`), and every silhouette visualization in it resolves
    // to the same plane, so the bundle's projection plane is a single value
    // read off the first silhouette spec. The model-wide plane extent must be
    // taken here, while `mesh` is still owned by this frame.
    let silhouette_view: Option<slicer_runtime::SilhouetteView> = req
        .visualizations
        .iter()
        .find(|v| v.kind() == SILHOUETTE_KIND)
        .map(|v| {
            let opts = effective_visualization_options(&req.schema_version, v);
            silhouette_view_name(opts.view.as_deref()).map_err(VisualDebugError::Validation)
        })
        .transpose()?
        .map(|name| {
            slicer_runtime::SilhouetteView::parse(name)
                .expect("silhouette_view_name only yields parseable plane names")
        });
    let silhouette_model_extent =
        silhouette_view.and_then(|view| mesh_silhouette_plane_extent(&mesh, view));

    let mut ctx = slicer_runtime::prepare_prepass_context(
        Arc::new(mesh),
        config_source,
        layer_ranges,
        module_dirs,
        false,
        true,
    )
    .map_err(|e| VisualDebugError::CaptureFailed(e.to_string()))?;

    // ADR-0075: the print's tool count is host-computed topology, not a raw
    // `filament_density` list length. `prepare_prepass_context` resolved one
    // config per tool, so its map length *is* the tool count for this run.
    let tool_count = u32::try_from(ctx.tool_configs.len())
        .unwrap_or(u32::MAX)
        .max(1);
    let support_tools =
        slicer_runtime::run::parse_support_tool_selection(&config_source_raw, tool_count);

    // Phase 2 (ADR-0041): resolve every requested layer selector
    // (`Index`/`Range`/z-only `Detail`) against the real, just-committed
    // layer schedule (`LayerPlanIR.global_layers`, a prepass-committed
    // Blackboard slot — available immediately after `prepare_prepass_context`
    // returns, before Tier 2 per-layer execution). Fails closed before any
    // capture/render/bundle write the moment any selector matches no layer.
    let schedule: Vec<ScheduledLayer> = ctx
        .blackboard
        .layer_plan()
        .map(|lp| {
            lp.global_layers
                .iter()
                .map(|gl| ScheduledLayer {
                    index: i64::from(gl.index),
                    z: Some(f64::from(gl.z)),
                })
                .collect()
        })
        .unwrap_or_default();
    let layer_indices: Vec<u32> = resolve_layers_against_schedule(&req.layers, &schedule)
        .map_err(VisualDebugError::Validation)?
        .into_iter()
        .map(|i| i as u32)
        .collect();

    // Schema 1.3.0 (config-scope-resolution packet 09): a 1.3.0-or-later model
    // request reports the resolved schedule itself — the layer top Z of
    // every `LayerPlanIR.global_layers` entry, in millimetres. Older
    // declared versions get `None`, so their manifests carry no
    // `scheduled_layer_zs` key at all and stay byte-identical. This is
    // read straight off the just-committed plan the selectors resolved
    // against, so it is the schedule the pipeline actually ran, never a
    // re-derivation.
    let scheduled_layer_zs: Option<Vec<f64>> = schema_at_least(&req.schema_version, VERSION_1_3)
        .then(|| schedule.iter().filter_map(|s| s.z).collect());

    // Split the requested taps into the three closures that source them
    // (ADR-0040 "three tap classes"): the seven arena taps still run
    // `execute_captured_stages`'s truncated per-layer closure; the
    // SliceIR-family/composite taps (packet 161, Steps 3-4) route to the
    // Blackboard-read closure instead — prepass only, no arena, no module
    // dispatch; the two PostPass taps (packet 161, Step 5) route to
    // `run_postpass_taps`, which drives the whole-print pipeline prefix
    // (all layers -> finalization -> postpass) since their source IR does
    // not exist until that whole prefix has run. Tap membership across the
    // three `*_TAP_STAGE_IDS` sets is disjoint (validated above).
    let (arena_tap_ids, rest): (Vec<String>, Vec<String>) = tap_ids
        .into_iter()
        .partition(|t| slicer_runtime::SUPPORTED_TAP_STAGE_IDS.contains(&t.as_str()));
    let (blackboard_tap_ids, postpass_tap_ids): (Vec<String>, Vec<String>) =
        rest.into_iter().partition(|t| {
            slicer_runtime::layer_executor::BLACKBOARD_TAP_STAGE_IDS.contains(&t.as_str())
        });

    let mut arena_output = slicer_runtime::CaptureOutput::default();
    if !arena_tap_ids.is_empty() {
        let capture_request = slicer_runtime::CaptureRequest {
            stage_ids: arena_tap_ids,
            layer_indices: layer_indices.clone(),
        };
        arena_output = slicer_runtime::layer_executor::execute_captured_stages_with_support_tools(
            &ctx.plan,
            &ctx.blackboard,
            &ctx.layer_runner,
            &ctx.wasm_handles,
            support_tools,
            &capture_request,
        )
        .map_err(map_capture_error)?;
    }

    let mut blackboard_output = slicer_runtime::CaptureOutput::default();
    if !blackboard_tap_ids.is_empty() {
        let capture_request = slicer_runtime::CaptureRequest {
            stage_ids: blackboard_tap_ids,
            layer_indices: layer_indices.clone(),
        };
        blackboard_output = slicer_runtime::layer_executor::execute_blackboard_taps(
            &ctx.blackboard,
            &capture_request,
        )
        .map_err(map_capture_error)?;
    }

    let mut postpass_output = slicer_runtime::CaptureOutput::default();
    let mut postpass_schedule: Vec<(u32, f32)> = Vec::new();
    if !postpass_tap_ids.is_empty() {
        let capture_request = slicer_runtime::CaptureRequest {
            stage_ids: postpass_tap_ids,
            layer_indices: layer_indices.clone(),
        };
        (postpass_output, postpass_schedule) = run_postpass_taps(
            &mut ctx,
            &config_source_raw,
            &capture_request,
            support_tools,
            if silhouette_view.is_some() {
                PostpassCaptureShape::WholePrint
            } else {
                PostpassCaptureShape::PerLayer
            },
        )?;
    }

    // Merge the three closures' outputs into one, deterministically ordered
    // the same way each closure orders its own captures (STAGE_ORDER
    // position, then layer index) so a bundle mixing arena, Blackboard-read,
    // and PostPass taps still produces one stable manifest order.
    let mut captures = arena_output.captures;
    captures.extend(blackboard_output.captures);
    captures.extend(postpass_output.captures);
    captures.sort_by_key(|c| {
        (
            slicer_runtime::STAGE_ORDER
                .iter()
                .position(|s| *s == c.stage_id.as_str())
                .unwrap_or(usize::MAX),
            c.layer_index,
        )
    });
    let mut expansions = arena_output.expansions;
    expansions.extend(blackboard_output.expansions);
    expansions.extend(postpass_output.expansions);
    // Blackboard-read taps contribute no arena closure (ADR-0040: prepass
    // only). PostPass taps contribute their own whole-print closure
    // (`run_postpass_taps`'s documented minimal-closure deviation — every
    // stage, not just the arena path's truncated per-layer sequence) when
    // requested.
    let mut closure_stage_ids = arena_output.closure_stage_ids;
    closure_stage_ids.extend(postpass_output.closure_stage_ids);
    let mut executed_layer_indices: std::collections::BTreeSet<u32> =
        arena_output.executed_layer_indices.into_iter().collect();
    executed_layer_indices.extend(blackboard_output.executed_layer_indices);
    executed_layer_indices.extend(postpass_output.executed_layer_indices);
    let executed_layer_indices: Vec<u32> = executed_layer_indices.into_iter().collect();

    let output = slicer_runtime::CaptureOutput {
        captures,
        expansions,
        closure_stage_ids,
        executed_layer_indices,
    };

    // Renderer-owned typed IR → PNG rendering (packet 159): additive to
    // packet 158's typed capture above. When the request selected no
    // `visualizations`, behavior is unchanged from packet 158 — one
    // unrendered `ImageEntry` per capture, `png_path` empty. When it did,
    // render each requested visualization for each capture (packet 159's
    // pure `slicer_runtime::render_stage_capture`) against one shared,
    // bundle-wide viewport (AC-4) computed once over every selected
    // capture's geometry.
    let mut images: Vec<ImageEntry> = Vec::new();
    let mut rendered_files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut tool_palette: Option<Vec<ToolPaletteEntry>> = None;
    if let Some(view) = silhouette_view {
        // Schema 1.2.0 silhouette bundle (packet 247). Disjoint from the
        // per-capture render loop below by the mixing ban: a silhouette
        // request produces exactly one composite image per (tap, view) group,
        // never one per (capture, visualization) pair — which is also why two
        // identical silhouette specs collapse into a single image (AC-9).

        // One shared viewport for the whole bundle, framed model-wide (D3):
        // horizontal = the mesh's X (front) / Y (side) extent, vertical = its
        // Z extent, both unioned with the captured geometry. The selection
        // never moves the frame, which is exactly what AC-7 pins. `frame:
        // "plate"` has no silhouette meaning (a bed polygon carries no Z), so
        // silhouette framing is always model-wide.
        let mut viewport_schedule = slicer_runtime::SilhouetteSlabSchedule::default();
        if !postpass_schedule.is_empty() {
            let mut previous_z = 0.0f32;
            for (index, z) in &postpass_schedule {
                viewport_schedule
                    .slabs
                    .push(slicer_runtime::SilhouetteScheduleSlab {
                        index: *index,
                        z_bottom: previous_z,
                        z_top: *z,
                    });
                previous_z = *z;
            }
        } else if let Some(lp) = ctx.blackboard.layer_plan() {
            let mut previous_z = 0.0f32;
            for gl in &lp.global_layers {
                viewport_schedule
                    .slabs
                    .push(slicer_runtime::SilhouetteScheduleSlab {
                        index: gl.index,
                        z_bottom: previous_z,
                        z_top: gl.z,
                    });
                previous_z = gl.z;
            }
        }
        let viewport_bounds = slicer_runtime::compute_silhouette_viewport_bounds(
            &output.captures,
            view,
            &viewport_schedule,
            silhouette_model_extent,
        );

        // Group by tap and requested color mode. An ordered map keeps role
        // before tool within each tap and makes duplicate specs collapse.
        let mut groups: std::collections::BTreeMap<
            (usize, String, bool),
            Vec<slicer_runtime::StageCapture>,
        > = std::collections::BTreeMap::new();
        for capture in &output.captures {
            let position = slicer_runtime::STAGE_ORDER
                .iter()
                .position(|s| *s == capture.stage_id.as_str())
                .unwrap_or(usize::MAX);
            for viz in &req.visualizations {
                let opts = effective_visualization_options(&req.schema_version, viz);
                groups
                    .entry((
                        position,
                        capture.stage_id.clone(),
                        opts.color_by() == slicer_runtime::ColorBy::Tool,
                    ))
                    .or_default()
                    .push(capture.clone());
            }
        }

        let legend = legend_version_for(&req.schema_version).to_string();
        let seam_requested = req.visualizations.iter().any(|viz| {
            let opts = effective_visualization_options(&req.schema_version, viz);
            opts.overlays
                .as_deref()
                .unwrap_or_default()
                .iter()
                .any(|name| name == "seams")
                || opts
                    .composited_overlays
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .any(|name| name == "seams")
        });
        let seam_plan = seam_requested
            .then(|| require_seam_plan(ctx.blackboard.seam_plan()))
            .transpose()?;
        let mut emitted_isolated_seams = std::collections::BTreeSet::<(String, String)>::new();
        let silhouette_height_index = slicer_runtime::build_silhouette_slice_height_index(
            ctx.blackboard
                .slice_ir()
                .map_or(&[], |slice_ir| slice_ir.as_ref()),
        );
        for ((_, tap, is_tool), group) in groups {
            let layer_index = group.first().map_or(0, |capture| capture.layer_index);
            let mut schedule = slicer_runtime::SilhouetteSlabSchedule::default();
            let mut previous_z = 0.0f32;
            for (index, z) in &postpass_schedule {
                schedule.slabs.push(slicer_runtime::SilhouetteScheduleSlab {
                    index: *index,
                    z_bottom: previous_z,
                    z_top: *z,
                });
                previous_z = *z;
            }
            if schedule.slabs.is_empty() {
                let mut previous_z = 0.0f32;
                if let Some(lp) = ctx.blackboard.layer_plan() {
                    for gl in &lp.global_layers {
                        schedule.slabs.push(slicer_runtime::SilhouetteScheduleSlab {
                            index: gl.index,
                            z_bottom: previous_z,
                            z_top: gl.z,
                        });
                        previous_z = gl.z;
                    }
                }
            }
            let selected: std::collections::BTreeSet<u32> = layer_indices.iter().copied().collect();
            let full_schedule = schedule;
            let mut schedule = full_schedule.clone();
            schedule.slabs.retain(|slab| selected.contains(&slab.index));
            let indices: Vec<i64> = schedule
                .slabs
                .iter()
                .filter(|slab| selected.contains(&slab.index))
                .map(|slab| i64::from(slab.index))
                .collect();
            let selected_slabs: Vec<u32> = indices.iter().map(|index| *index as u32).collect();
            let rendered_layers: std::collections::BTreeSet<u32> =
                selected_slabs.iter().copied().collect();
            let (isolated_seams, composited_seams) = req
                .visualizations
                .iter()
                .filter(|viz| {
                    let opts = effective_visualization_options(&req.schema_version, viz);
                    opts.color_by()
                        == if is_tool {
                            slicer_runtime::ColorBy::Tool
                        } else {
                            slicer_runtime::ColorBy::Role
                        }
                })
                .fold((false, false), |(isolated, composited), viz| {
                    let opts = effective_visualization_options(&req.schema_version, viz);
                    (
                        isolated
                            || opts
                                .overlays
                                .as_deref()
                                .unwrap_or_default()
                                .iter()
                                .any(|name| name == "seams"),
                        composited
                            || opts
                                .composited_overlays
                                .as_deref()
                                .unwrap_or_default()
                                .iter()
                                .any(|name| name == "seams"),
                    )
                });
            let tool_color_source = if is_tool {
                req.visualizations.iter().find_map(|viz| {
                    let opts = effective_visualization_options(&req.schema_version, viz);
                    (opts.color_by() == slicer_runtime::ColorBy::Tool).then(|| {
                        opts.tool_color_source
                            .clone()
                            .unwrap_or_else(|| "palette".to_string())
                    })
                })
            } else {
                None
            };
            let tool_colors = if tool_color_source.as_deref() == Some("filament") {
                filament_tool_colors(&config_source_raw)
            } else {
                slicer_runtime::ToolColors::default()
            };
            if is_tool && tool_palette.is_none() {
                tool_palette = Some(tool_palette_entries(&tool_colors));
            }
            let render_style = slicer_runtime::RenderStyle {
                color_by: if is_tool {
                    slicer_runtime::ColorBy::Tool
                } else {
                    slicer_runtime::ColorBy::Role
                },
                tool_colors,
            };
            let (rendered, overlay_events, warnings) = if tap == "PostPass::GCodeEmit" {
                let gcode = group
                    .iter()
                    .find_map(|capture| match &capture.ir {
                        slicer_runtime::CapturedIr::GCodeEmit(gcode) => Some(gcode),
                        _ => None,
                    })
                    .ok_or_else(|| {
                        VisualDebugError::RenderFailed("missing GCodeEmit capture".into())
                    })?;
                if composited_seams {
                    slicer_runtime::render_gcode_emit_silhouette_seamed(
                        gcode,
                        view,
                        req.resolution_scale,
                        viewport_bounds,
                        &full_schedule,
                        &render_style,
                        ctx.default_resolved_config.filament_diameter,
                        &selected_slabs,
                        Some((
                            seam_plan.expect("seam plan resolved above"),
                            &rendered_layers,
                        )),
                    )
                } else {
                    slicer_runtime::render_gcode_emit_silhouette(
                        gcode,
                        view,
                        req.resolution_scale,
                        viewport_bounds,
                        &full_schedule,
                        &render_style,
                        ctx.default_resolved_config.filament_diameter,
                        &selected_slabs,
                    )
                    .map(|(image, warnings)| (image, Vec::new(), warnings))
                }
            } else if tap == "PrePass::OverhangAnnotation" {
                if is_tool {
                    return Err(VisualDebugError::RenderFailed(
                        slicer_runtime::RenderError::ToolColorUnavailable {
                            tap: tap.clone(),
                            layer_index,
                        }
                        .to_string(),
                    ));
                }
                slicer_runtime::render_silhouette_overhang_composite(
                    &group,
                    view,
                    req.resolution_scale,
                    viewport_bounds,
                    &silhouette_height_index,
                )
                .map(|(image, warnings)| (image, Vec::new(), warnings))
            } else {
                if is_tool && tap == "PrePass::RegionMapping" {
                    return Err(VisualDebugError::RenderFailed(
                        slicer_runtime::RenderError::ToolColorUnavailable {
                            tap: tap.clone(),
                            layer_index,
                        }
                        .to_string(),
                    ));
                }
                if composited_seams {
                    slicer_runtime::render_silhouette_composite_seamed(
                        &group,
                        view,
                        req.resolution_scale,
                        viewport_bounds,
                        &schedule,
                        &render_style,
                        Some((
                            seam_plan.expect("seam plan resolved above"),
                            &rendered_layers,
                        )),
                    )
                } else {
                    slicer_runtime::render_silhouette_composite_styled(
                        &group,
                        view,
                        req.resolution_scale,
                        viewport_bounds,
                        &schedule,
                        &render_style,
                    )
                    .map(|(image, warnings)| (image, Vec::new(), warnings))
                }
            }
            .map_err(|e| VisualDebugError::RenderFailed(e.to_string()))?;
            if isolated_seams
                && emitted_isolated_seams.insert((tap.clone(), view.name().to_string()))
            {
                let (isolated, events, isolated_warnings) =
                    slicer_runtime::render_silhouette_seam_overlay(
                        &group,
                        view,
                        req.resolution_scale,
                        viewport_bounds,
                        &schedule,
                        seam_plan.expect("seam plan resolved above"),
                        &rendered_layers,
                    )
                    .map_err(|e| VisualDebugError::RenderFailed(e.to_string()))?;
                let relative_path = format!(
                    "images/{}_silhouette_{}_overlay_seams.png",
                    sanitize_path_component(&tap),
                    view.name()
                );
                rendered_files.push((relative_path.clone(), isolated.png_bytes));
                images.push(ImageEntry {
                    source: "model".into(),
                    tap: tap.clone(),
                    layer_index: None,
                    layer_z: None,
                    visualization: SILHOUETTE_KIND.to_string(),
                    png_path: relative_path,
                    viewport: viewport.clone(),
                    legend_version: legend.clone(),
                    ir_schema_version: group.first().map(|c| c.ir.schema_version_string()),
                    gcode_parser_version: None,
                    warnings: isolated_warnings,
                    typed_capture: None,
                    world_bounds_mm: Some(viewport_bounds),
                    overlay: Some("seams".into()),
                    overlay_events: Some(events),
                    // The isolated base is uniformly `FAINT_BASE` regardless
                    // of the group's color mode (one image per (tap, view)),
                    // so the entry is never tool-colored — the manifest
                    // marker would depend on which color-mode group emitted
                    // it first.
                    color_by: None,
                    tool_color_source: None,
                    view: Some(view.name().into()),
                    layers_rendered: Some(compress_layer_ranges(&indices)),
                    composited_overlays: None,
                });
            }
            let file_name = format!(
                "{}_silhouette_{}{}.png",
                sanitize_path_component(&tap),
                view.name(),
                if is_tool { "_tool" } else { "" }
            );
            let relative_path = format!("images/{file_name}");
            rendered_files.push((relative_path.clone(), rendered.png_bytes));
            images.push(ImageEntry {
                source: "model".into(),
                tap: tap.clone(),
                // A composite spans many layers: no single index or Z is
                // truthful, so both keys are absent (D7).
                layer_index: None,
                layer_z: None,
                visualization: SILHOUETTE_KIND.to_string(),
                png_path: relative_path,
                viewport: viewport.clone(),
                legend_version: legend.clone(),
                ir_schema_version: group.first().map(|c| c.ir.schema_version_string()),
                gcode_parser_version: None,
                warnings,
                typed_capture: None,
                world_bounds_mm: Some(viewport_bounds),
                overlay: None,
                overlay_events: (!overlay_events.is_empty()).then_some(overlay_events),
                color_by: is_tool.then(|| "tool".to_string()),
                tool_color_source,
                view: Some(view.name().to_string()),
                layers_rendered: Some(compress_layer_ranges(&indices)),
                composited_overlays: composited_seams.then(|| vec!["seams".to_string()]),
            });
        }
    } else if req.visualizations.is_empty() {
        images.extend(output.captures.iter().map(|capture| ImageEntry {
            source: "model".into(),
            tap: capture.stage_id.clone(),
            layer_index: Some(capture.layer_index as i64),
            layer_z: Some(Some(capture.layer_z as f64)),
            visualization: "typed_ir".into(),
            png_path: String::new(),
            viewport: viewport.clone(),
            legend_version: VERSION.into(),
            ir_schema_version: Some(capture.ir.schema_version_string()),
            gcode_parser_version: None,
            warnings: Vec::new(),
            typed_capture: capture_ir_to_json(&capture.ir),
            world_bounds_mm: None,
            overlay: None,
            overlay_events: None,
            color_by: None,
            tool_color_source: None,
            view: None,
            layers_rendered: None,
            composited_overlays: None,
        }));
    } else {
        let viewport_bounds = match req.frame {
            // Plate framing is exactly the bed: it must NOT widen to the
            // geometry, or "frame to the plate" would stop meaning the plate
            // the moment anything sat near an edge.
            FrameMode::Plate => plate_xy_bounds(&ctx.default_resolved_config)?,
            // Model-wide extent, widened to cover anything the captures put
            // outside the mesh footprint. The union is load-bearing, not
            // defensive: brim, skirt, and support all extrude beyond the
            // model's own XY silhouette, and a mesh-only viewport would
            // silently clip them off the edge of the raster. It only ever
            // grows, so framing stays mesh-dominated and stable across
            // requests.
            FrameMode::Model => {
                let captured = slicer_runtime::compute_viewport_bounds(&output.captures);
                model_bounds.map_or(captured, |m| m.union(captured))
            }
        };
        let (stage_images, stage_files, stage_palette) = render_stage_entries(
            &output.captures,
            req,
            viewport,
            viewport_bounds,
            &config_source_raw,
            ctx.blackboard.layer_plan().map(Arc::as_ref),
        )?;
        images.extend(stage_images);
        rendered_files.extend(stage_files);
        tool_palette = stage_palette;
    }
    let layer_expansions: Vec<LayerExpansionEntry> = output
        .expansions
        .iter()
        .map(|expansion| LayerExpansionEntry {
            layer_index: expansion.layer_index as i64,
            reason: expansion.reason.clone(),
        })
        .collect();
    let executed_layer_indices: Vec<i64> = output
        .executed_layer_indices
        .iter()
        .map(|i| *i as i64)
        .collect();

    Ok((
        source,
        Some(VERSION.into()),
        None,
        images,
        output.closure_stage_ids,
        layer_expansions,
        executed_layer_indices,
        scheduled_layer_zs,
        rendered_files,
        tool_palette,
    ))
}

/// Resolve a preparation bundle's layer selectors to concrete global layer
/// indices.
///
/// Preparation layer resolution is index-based on purpose: the runtime facade
/// validates the indices against the committed schedule it actually ran, so a
/// z-only selector would have to be resolved against a pre-run schedule the
/// shared preparation prefix owns (and that does not exist yet at this point).
/// A z-only `LayerSelector::Detail` is therefore a named pre-invocation
/// rejection rather than a late guess. `LayerSelector::Name` is already
/// rejected by `validate_request` for a model source; it is still matched here
/// explicitly so this resolver never has an `unreachable!` arm of its own.
fn resolve_preparation_layer_indices(
    layers: &[LayerSelector],
) -> Result<Vec<u32>, VisualDebugError> {
    if layers.is_empty() {
        return Err(VisualDebugError::NoApplicableLayer);
    }
    let mut resolved = std::collections::BTreeSet::new();
    for selector in layers {
        let (start, end) = match selector {
            LayerSelector::Index(index) => (*index, *index),
            LayerSelector::Range { start, end } => (*start, *end),
            // `Detail { index: Some(i) }` is index-based exactly like `Index`;
            // a concurrent `z` is ignored, matching
            // `resolve_layers_against_schedule`'s legacy resolution.
            LayerSelector::Detail {
                index: Some(index), ..
            } => (*index, *index),
            LayerSelector::Detail { index: None, .. } => {
                return Err(VisualDebugError::Validation(
                    ValidationError::InvalidPreparationSelector {
                        message: format!(
                            "preparation layer resolution is index-based; selector {selector:?} \
                             carries no index and a Z-only resolution needs the pre-run schedule \
                             the shared preparation prefix owns"
                        ),
                    },
                ));
            }
            LayerSelector::Name(name) => {
                return Err(VisualDebugError::Validation(
                    ValidationError::InvalidPreparationSelector {
                        message: format!(
                            "preparation layer resolution is index-based; anonymous layer name \
                             '{name}' has no resolution target"
                        ),
                    },
                ));
            }
        };
        let (Ok(start), Ok(end)) = (u32::try_from(start), u32::try_from(end)) else {
            return Err(VisualDebugError::Validation(
                ValidationError::InvalidPreparationSelector {
                    message: format!(
                        "preparation layer selector {selector:?} is not a non-negative global \
                         layer index"
                    ),
                },
            ));
        };
        if start > end {
            return Err(VisualDebugError::Validation(
                ValidationError::InvalidPreparationSelector {
                    message: format!(
                        "preparation layer range {start}..={end} is empty (start must not exceed \
                         end)"
                    ),
                },
            ));
        }
        resolved.extend(start..=end);
    }
    if resolved.is_empty() {
        return Err(VisualDebugError::NoApplicableLayer);
    }
    Ok(resolved.into_iter().collect())
}

/// The plate-framed viewport for a preparation bundle.
///
/// The preparation facade returns typed captures but no `PrepassContext`, so
/// the resolved config is not reachable. `bed_shape` is a host `cli` key whose
/// only inputs are the raw config source and the built-in default, so the
/// existing [`plate_xy_bounds`] helper is reused with exactly that pair — the
/// same value `pnp_cli slice` reads for bed placement (`main.rs`'s
/// `read_bed_shape`). Plate framing stays exactly the bed: no captured
/// geometry is unioned in, matching the legacy model path.
fn preparation_plate_xy_bounds(
    config_source: &HashMap<String, slicer_ir::ConfigValue>,
) -> Result<slicer_runtime::ViewportBoundsMm, VisualDebugError> {
    let printable_area = match config_source.get("printable_area") {
        None => slicer_ir::ResolvedConfig::default().printable_area,
        Some(value) => slicer_ir::resolved_config::extract_float_list("printable_area", value)
            .map_err(|error| {
                VisualDebugError::InvalidBedShape(format!("printable_area: {error}"))
            })?,
    };
    plate_xy_bounds(&slicer_ir::ResolvedConfig {
        printable_area,
        ..slicer_ir::ResolvedConfig::default()
    })
}

/// Map the runtime's separate typed visual-capture error onto the CLI surface.
///
/// Deliberately a variant match: `SliceRunError` is opaque (private
/// kind/message fields, no longer a `pub String` tuple), so no owner/view/layer
/// identity is ever recovered by parsing its message.
/// `UnknownLayer` carries only the offending index; the CLI attributes it to
/// the request's first preparation module (or `""` when the request somehow
/// named none), which is the identity its own error surface reports.
fn map_preparation_visual_error(
    error: slicer_runtime::PreparationVisualCaptureError,
) -> VisualDebugError {
    use slicer_runtime::PreparationVisualCaptureError as CaptureError;

    match error {
        CaptureError::InvalidRequest { detail } => {
            VisualDebugError::Validation(ValidationError::InvalidPreparationSelector {
                message: detail,
            })
        }
        CaptureError::UnknownOwner { module_id } => {
            VisualDebugError::UnknownPreparationOwner { module_id }
        }
        CaptureError::UnknownView { module_id, view } => {
            VisualDebugError::UnknownPreparationView { module_id, view }
        }
        CaptureError::UnsupportedOwner { module_id } => {
            VisualDebugError::PreparationUnsupportedOwner { module_id }
        }
        CaptureError::InactiveOwner { module_id } => {
            VisualDebugError::InactivePreparationOwner { module_id }
        }
        CaptureError::UnknownLayer {
            // The runtime's offending index is consumed here and never
            // re-derived from a message string; AC-N2 names this CLI surface
            // `NoApplicableLayer`.
            global_layer_index: _,
        } => VisualDebugError::NoApplicableLayer,
        CaptureError::ProjectionRejected {
            module_id,
            view,
            reason,
        } => VisualDebugError::PreparationProjectionRejected {
            module_id,
            view,
            reason,
        },
        CaptureError::Slice(error) => VisualDebugError::CaptureFailed(error.to_string()),
    }
}

/// Run a schema-1.4.0 visual-debug request that names at least one
/// [`TapSelector::Preparation`] tap.
///
/// One real prepared print runs through
/// [`slicer_runtime::run_slice_preparation_visual_capture`]: preparation runs
/// exactly once, the committed Ready plans are consumed by the ordinary stage
/// taps when the request also names one (AC-5), and the preparation snapshots
/// are rendered from the returned captures. No second slice is ever started to
/// "compare" output.
///
/// Everything that can be rejected before module invocation — selector class,
/// layer shape, tap membership, model/config load — fails closed here, before
/// the output directory is touched. The bundle writer repeats the
/// non-destructive guard as a last line of defence.
fn run_preparation_visual_debug(
    req: &VisualDebugRequest,
    output_dir: &Path,
    overwrite: bool,
) -> Result<PathBuf, VisualDebugError> {
    let VisualDebugSource::Model {
        model,
        config,
        module_dirs,
        ..
    } = &req.source
    else {
        return Err(VisualDebugError::Validation(
            ValidationError::PreparationUnsupportedSource,
        ));
    };

    // Partition the tap classes: preparation taps become owner-scoped view
    // requests, scheduler-stage taps become their real stage ids (never
    // `Preparation::...`). Duplicates collapse in first-occurrence order:
    // the runtime rejects a duplicate view request, and two identical taps
    // describe one image, exactly like duplicate silhouette specs.
    let mut preparation_views: Vec<slicer_runtime::PreparationViewRequest> = Vec::new();
    let mut seen_views = std::collections::BTreeSet::<(String, String)>::new();
    let mut stage_taps: Vec<String> = Vec::new();
    let mut seen_taps = std::collections::BTreeSet::<String>::new();
    for tap in &req.taps {
        match tap {
            TapSelector::Preparation { preparation } => {
                if seen_views.insert((
                    preparation.module_id().to_string(),
                    preparation.view().to_string(),
                )) {
                    preparation_views.push(slicer_runtime::PreparationViewRequest {
                        module_id: preparation.module_id().to_string(),
                        view: preparation.view().to_string(),
                    });
                }
            }
            TapSelector::Name(_) | TapSelector::Detail { .. } => {
                let id = tap_name(tap);
                if !slicer_runtime::SUPPORTED_TAP_STAGE_IDS.contains(&id.as_str())
                    && !slicer_runtime::layer_executor::BLACKBOARD_TAP_STAGE_IDS
                        .contains(&id.as_str())
                    && !slicer_runtime::layer_executor::POSTPASS_TAP_STAGE_IDS
                        .contains(&id.as_str())
                {
                    return Err(VisualDebugError::UnsupportedTap(id));
                }
                if seen_taps.insert(id.clone()) {
                    stage_taps.push(id);
                }
            }
        }
    }

    let layer_indices = resolve_preparation_layer_indices(&req.layers)?;

    let model_path = model
        .clone()
        .expect("validate_request: model source requires `model`");
    let mesh = slicer_model_io::load_model(&model_path).map_err(|e| {
        VisualDebugError::CaptureFailed(format!(
            "failed to load model {}: {e}",
            model_path.display()
        ))
    })?;
    let config_source = load_visual_debug_config(config.as_deref())?;
    // Model-authored layer ranges live only in a 3MF project's
    // `Metadata/layer_config_ranges.xml` member; bare meshes (STL/OBJ) cannot
    // carry them and are not probed. Same parse/mapping as `run_model_source`,
    // so both paths seed the shared prefix identically.
    let layer_ranges: Vec<slicer_config::LayerRangeInput> = if matches!(
        slicer_model_io::detect_format(&model_path),
        Ok(slicer_model_io::ModelFormat::ThreeMf)
    ) {
        let raw = slicer_model_io::read_3mf_layer_config_ranges(&model_path).map_err(|e| {
            VisualDebugError::CaptureFailed(format!(
                "failed to read layer ranges from {}: {e}",
                model_path.display()
            ))
        })?;
        let object_ids: Vec<slicer_ir::ObjectId> = mesh
            .objects
            .iter()
            .map(|object| object.id.clone())
            .collect();
        slicer_model_io::map_layer_config_ranges(&raw, &object_ids)
            .map_err(|e| {
                VisualDebugError::CaptureFailed(format!(
                    "failed to map layer ranges from {}: {e}",
                    model_path.display()
                ))
            })?
            .into_iter()
            .map(|range| slicer_config::LayerRangeInput {
                object_id: range.object_id,
                source_index: range.source_index,
                min_z: range.min_z,
                max_z: range.max_z,
                values: range.values,
            })
            .collect()
    } else {
        Vec::new()
    };
    let model_bounds = mesh_xy_bounds(&mesh);

    let viewport = Viewport {
        width: 1024 * req.resolution_scale,
        height: 1024 * req.resolution_scale,
    };
    let opts = slicer_runtime::SliceRunOptions {
        mesh: Arc::new(mesh),
        model_label: model_path.display().to_string(),
        config_path: config.clone(),
        output_path: None,
        module_dirs: module_dirs.to_vec(),
        no_default_module_paths: false,
        // Match the model-source visual-debug path (`prepare_prepass_context`
        // with `no_integrated_modules = true`): the request's `module_dirs` are
        // the explicit capture root, so the in-process integrated tier must not
        // preempt a staged external component's claim.
        no_integrated_modules: true,
        thumbnail: None,
        report: None,
        report_verbose: false,
        instrument_stderr: false,
        profile: false,
        profile_verbose: false,
        progress_events: false,
        cancel_flag: None,
        config_overrides: std::collections::HashMap::new(),
        layer_ranges,
    };
    let extensions =
        slicer_runtime::SliceRuntimeExtensions::default().with_preparation_views(preparation_views);
    let capture = slicer_runtime::run_slice_preparation_visual_capture(
        opts,
        extensions,
        layer_indices,
        stage_taps,
    )
    .map_err(map_preparation_visual_error)?;

    // One bundle-wide viewport (AC-5: every mixed entry shares it). Model
    // framing is the full requested scene unioned with the full model, so a
    // subset render frames identically to an all-layer render; plate framing
    // is exactly the bed.
    let viewport_bounds = match req.frame {
        FrameMode::Plate => preparation_plate_xy_bounds(&config_source)?,
        FrameMode::Model => {
            let captured = slicer_runtime::compute_viewport_bounds(capture.captures());
            model_bounds.map_or(captured, |m| m.union(captured))
        }
    };

    // Render every captured preparation projection. The renderer's
    // preparation arm ignores the ordinary geometry view (it dispatches on
    // `CapturedIr` before interpreting `GeometryView`), so a benign
    // `FilledAreas` view and the default style are the exact request it
    // expects; passing a diagnostic/tool style is rejected by the renderer.
    let mut rendered: Vec<visual_debug_preparation::PreparationRenderedImage> = Vec::new();
    for (capture_index, stage_capture) in capture.captures().iter().enumerate() {
        let slicer_runtime::CapturedIr::PreparationProjection(projection) = &stage_capture.ir
        else {
            continue;
        };
        let (image, _events) = slicer_runtime::render_stage_capture_styled(
            stage_capture,
            slicer_runtime::RenderView::Geometry(slicer_runtime::GeometryView::FilledAreas),
            req.resolution_scale,
            viewport_bounds,
            None,
            &slicer_runtime::RenderStyle::default(),
        )
        .map_err(|e| VisualDebugError::RenderFailed(e.to_string()))?;
        rendered.push(visual_debug_preparation::PreparationRenderedImage {
            capture_index,
            png_path: visual_debug_preparation::preparation_image_path(
                projection.owner_module_id(),
                projection.view(),
                i64::from(stage_capture.layer_index),
            ),
            png_bytes: image.png_bytes,
            world_bounds_mm: viewport_bounds,
        });
    }
    if rendered.is_empty() {
        return Err(VisualDebugError::CaptureFailed(
            "the preparation visual capture returned no typed preparation projection captures, \
             so the request cannot produce a successful bundle"
                .into(),
        ));
    }

    // Ordinary stage entries of a mixed request come from the same captures:
    // the slice is never re-run to render them. `None` is the facade's missing
    // blackboard (see `render_stage_entries`); everything else is the legacy
    // non-silhouette loop unchanged.
    let (legacy_images, legacy_files, tool_palette) = render_stage_entries(
        capture.captures(),
        req,
        &viewport,
        viewport_bounds,
        &config_source,
        None,
    )?;

    let metadata = visual_debug_preparation::PreparationBundleMetadata {
        source: ManifestSource {
            kind: "model".into(),
            model: model.clone(),
            path: None,
        },
        resolution_scale: req.resolution_scale,
        viewport,
        frame: req.frame.name().to_string(),
        legend_version: legend_version_for(&req.schema_version).to_string(),
        ir_schema_version: None,
        gcode_parser_version: None,
        warnings: Vec::new(),
        layer_expansions: Vec::new(),
        tool_palette,
    };
    let (manifest, mut files) = visual_debug_preparation::build_preparation_bundle(
        &capture,
        metadata,
        legacy_images,
        rendered,
    )?;
    files.extend(legacy_files);
    visual_debug_preparation::write_preparation_bundle(output_dir, overwrite, &manifest, &files)
}

pub fn run_visual_debug(
    req: VisualDebugRequest,
    output_dir: &Path,
    overwrite: bool,
) -> Result<PathBuf, VisualDebugError> {
    let ValidatedRequest(req) = validate_request(req).map_err(VisualDebugError::Validation)?;

    // Non-destructive guard only: reject a non-empty `output_dir` without
    // `--overwrite` before doing any other work. This never mutates
    // `output_dir`, so its position relative to the fallible source
    // resolution below is immaterial.
    if output_dir.exists() {
        let mut entries =
            fs::read_dir(output_dir).map_err(|e| VisualDebugError::Write(e.to_string()))?;
        if entries.next().is_some() && !overwrite {
            return Err(VisualDebugError::NonEmptyOutputRequiresOverwrite);
        }
    }

    // Schema 1.4.0 (layer-module-preparation packet 06, Step 15): a request
    // naming any preparation tap runs one real prepared print through the
    // runtime facade and writes the typed preparation bundle. Every stage-only
    // request keeps the legacy tuple/manifest/writer path below byte-identically.
    if req.taps.iter().any(is_preparation_tap) {
        return run_preparation_visual_debug(&req, output_dir, overwrite);
    }

    let scale = req.resolution_scale;
    let viewport = Viewport {
        width: 1024 * scale,
        height: 1024 * scale,
    };
    // Resolve/capture the source BEFORE touching `output_dir` destructively
    // (packet 158 fix): tap/layer validation and typed-tap capture can fail
    // (`UnsupportedTap`, `NoApplicableLayer`, `CaptureFailed`). A rejected
    // request must never wipe or replace an existing bundle — previously the
    // `--overwrite` wipe below ran unconditionally before this fallible
    // step, so an invalid request (e.g. an unknown tap) silently deleted an
    // existing bundle's manifest and left the directory empty.
    let (
        source,
        ir,
        parser,
        images,
        executed_stage_ids,
        layer_expansions,
        executed_layer_indices,
        scheduled_layer_zs,
        rendered_files,
        tool_palette,
    ) = match &req.source {
        VisualDebugSource::Model {
            model,
            config,
            module_dirs,
            ..
        } => run_model_source(model, config, module_dirs, &req, &viewport)?,
        VisualDebugSource::Gcode { path, .. } => {
            let gcode_path = path
                .clone()
                .expect("validate_request: gcode source requires `path`");
            let source = ManifestSource {
                kind: "gcode".into(),
                model: None,
                path: Some(gcode_path.clone()),
            };
            // `validate_request`'s Phase 1 (ADR-0041) already rejected any
            // unrecognized visualization kind; `diagnostic_overlay` reaches
            // this dispatch only in its 1.1.0 isolated-overlay form
            // (validated: `overlays` present, no `seams`). Geometry
            // visualizations are grouped by their requested `color_by` —
            // the standalone renderer takes one color mode per call, so a
            // request mixing role- and tool-colored views renders in two
            // passes over the same parse.
            // Schema 1.2.0 (packet 248): a silhouette is a whole-bundle
            // composite, not a per-layer image, so it is collected here as
            // "which color modes were asked for" rather than pushed onto the
            // per-layer visualization lists. `validate_request`'s mixing ban
            // guarantees these flags and those lists are never both set.
            let mut silhouette_role = false;
            let mut silhouette_tool = false;
            let mut role_visualizations: Vec<visual_debug_gcode::GcodeVisualization> = Vec::new();
            let mut tool_visualizations: Vec<visual_debug_gcode::GcodeVisualization> = Vec::new();
            for v in &req.visualizations {
                let opts = effective_visualization_options(&req.schema_version, v);
                match v.kind() {
                    "filament_lines" => match opts.color_by() {
                        slicer_runtime::ColorBy::Tool => tool_visualizations
                            .push(visual_debug_gcode::GcodeVisualization::FilamentLines),
                        slicer_runtime::ColorBy::Role => role_visualizations
                            .push(visual_debug_gcode::GcodeVisualization::FilamentLines),
                    },
                    "filled_areas" => match opts.color_by() {
                        slicer_runtime::ColorBy::Tool => tool_visualizations
                            .push(visual_debug_gcode::GcodeVisualization::FilledAreas),
                        slicer_runtime::ColorBy::Role => role_visualizations
                            .push(visual_debug_gcode::GcodeVisualization::FilledAreas),
                    },
                    "diagnostic_overlay" => {
                        for kind in opts.overlay_kinds() {
                            role_visualizations
                                .push(visual_debug_gcode::GcodeVisualization::Overlay(kind));
                        }
                    }
                    SILHOUETTE_KIND => match opts.color_by() {
                        slicer_runtime::ColorBy::Tool => silhouette_tool = true,
                        slicer_runtime::ColorBy::Role => silhouette_role = true,
                    },
                    other => unreachable!(
                        "validate_request rejects unknown/mismatched visualization kind \
                         {other:?} before this dispatch runs"
                    ),
                }
            }
            // One silhouette plane per bundle (packet 247's invariant, which
            // is source-independent), so the bundle's plane is a single value
            // read off the first silhouette spec.
            let gcode_silhouette_view: Option<slicer_runtime::SilhouetteView> = req
                .visualizations
                .iter()
                .find(|v| v.kind() == SILHOUETTE_KIND)
                .map(|v| {
                    let opts = effective_visualization_options(&req.schema_version, v);
                    silhouette_view_name(opts.view.as_deref()).map_err(VisualDebugError::Validation)
                })
                .transpose()?
                .map(|name| {
                    slicer_runtime::SilhouetteView::parse(name)
                        .expect("silhouette_view_name only yields parseable plane names")
                });
            let any_tool_colored = !tool_visualizations.is_empty();
            let visualizations: Vec<visual_debug_gcode::GcodeVisualization> = role_visualizations
                .iter()
                .chain(tool_visualizations.iter())
                .copied()
                .collect();

            if visualizations.is_empty() && gcode_silhouette_view.is_none() {
                // Nothing to render: skip opening/parsing the gcode file
                // entirely, mirroring `run_model_source`'s "no taps -> no
                // capture" short-circuit. A request that only exercises the
                // standalone bundle/exclusive-source contract (no
                // visualizations) must never require the referenced gcode
                // path to actually exist on disk.
                (
                    source,
                    None,
                    None,
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    // Standalone G-code sources have no `LayerPlanIR` and
                    // therefore no resolved schedule to report: always `None`
                    // (spec Step 7), independent of the declared version.
                    None,
                    Vec::new(),
                    None,
                )
            } else {
                let taps: Vec<String> = if req.taps.is_empty() {
                    vec![String::new()]
                } else {
                    req.taps.iter().map(tap_name).collect()
                };

                // An empty `layers` list with non-empty `visualizations`
                // must fail the whole command, not silently succeed with an
                // empty bundle (mirrors `run_model_source`'s
                // `NoApplicableLayer` guard for the Model source).
                if req.layers.is_empty() {
                    return Err(VisualDebugError::NoApplicableLayer);
                }
                // The standalone final-G-code source has no named-layer
                // table (only `;LAYER_CHANGE`/`;Z:` markers indexed by parse
                // order): a `LayerSelector::Name` is meaningless here, not a
                // valid alias for layer 0 — reject it explicitly rather than
                // ever falling through to a silent default.
                for layer in &req.layers {
                    if matches!(layer, LayerSelector::Name(_)) {
                        return Err(VisualDebugError::Validation(
                            ValidationError::GcodeUnsupportedLayerSelector,
                        ));
                    }
                }
                // Phase 2 (ADR-0041): resolve every requested layer selector
                // (`Index`/`Range`/z-only `Detail`) against the real, parsed
                // `;Z:` layer schedule. Fails closed before any render/bundle
                // write the moment any selector matches no layer.
                let gcode_text = fs::read_to_string(&gcode_path).map_err(|e| {
                    VisualDebugError::CaptureFailed(format!(
                        "failed to read gcode file {}: {e}",
                        gcode_path.display()
                    ))
                })?;
                let parsed_for_schedule = visual_debug_gcode::parse_gcode(&gcode_text);
                let schedule: Vec<ScheduledLayer> = parsed_for_schedule
                    .layers
                    .iter()
                    .map(|l| ScheduledLayer {
                        index: l.layer_index,
                        z: l.layer_z,
                    })
                    .collect();
                let layer_indices: Vec<i64> =
                    resolve_layers_against_schedule(&req.layers, &schedule)
                        .map_err(VisualDebugError::Validation)?;

                let map_gcode_error = |e: visual_debug_gcode::GcodeRenderError| match e {
                    visual_debug_gcode::GcodeRenderError::NoPrintableArea => {
                        VisualDebugError::InvalidBedShape(format!(
                            "{} carries no usable `printable_area` config comment to frame to",
                            gcode_path.display()
                        ))
                    }
                    visual_debug_gcode::GcodeRenderError::Io(msg) => {
                        VisualDebugError::CaptureFailed(format!(
                            "failed to read gcode file {}: {msg}",
                            gcode_path.display()
                        ))
                    }
                    visual_debug_gcode::GcodeRenderError::NoRenderableMoves => {
                        VisualDebugError::NoRenderableGcodeMoves(format!(
                            "{} contains no supported G0/G1 X/Y/Z/E/F renderable moves",
                            gcode_path.display()
                        ))
                    }
                    visual_debug_gcode::GcodeRenderError::MissingLineWidth => {
                        // Defensive only: packet-157 request validation
                        // (`ValidationError::GcodeLineWidth`) already rejects
                        // a `filled_areas` request with no
                        // `gcode_line_width_mm` before this arm ever runs
                        // (AC-N1), so this branch should be unreachable in
                        // practice.
                        VisualDebugError::CaptureFailed(
                            "filled_areas requires an explicit gcode_line_width_mm".into(),
                        )
                    }
                    visual_debug_gcode::GcodeRenderError::SilhouetteWidthUnderivable { detail } => {
                        VisualDebugError::SilhouetteWidthUnderivable(format!(
                            "{}: {detail}",
                            gcode_path.display()
                        ))
                    }
                };
                let gcode_frame = match req.frame {
                    FrameMode::Model => visual_debug_gcode::GcodeFrame::Model,
                    FrameMode::Plate => visual_debug_gcode::GcodeFrame::Plate,
                };
                if let Some(view) = gcode_silhouette_view {
                    // Schema 1.2.0 silhouette bundle over a standalone
                    // final-G-code source (packet 248). Disjoint from the
                    // per-layer render loop below by the validation-level
                    // mixing ban: a silhouette bundle contains only
                    // silhouette visualizations, so this branch and that loop
                    // never both run for one request.
                    //
                    // One image per (view, color mode) group, never one per
                    // spec — two identical silhouette specs collapse into a
                    // single render.
                    let legend = legend_version_for(&req.schema_version).to_string();
                    let mut images: Vec<ImageEntry> = Vec::new();
                    let mut rendered_files: Vec<(String, Vec<u8>)> = Vec::new();
                    let mut parser_version: Option<String> = None;
                    for (is_tool, requested) in [(false, silhouette_role), (true, silhouette_tool)]
                    {
                        if !requested {
                            continue;
                        }
                        let out = visual_debug_gcode::render_gcode_silhouette(
                            &gcode_text,
                            &layer_indices,
                            view,
                            viewport.width,
                            viewport.height,
                            req.gcode_line_width_mm,
                            if is_tool {
                                slicer_runtime::ColorBy::Tool
                            } else {
                                slicer_runtime::ColorBy::Role
                            },
                        )
                        .map_err(map_gcode_error)?;
                        let file_name = if is_tool {
                            format!("gcode_silhouette_{}_tool.png", view.name())
                        } else {
                            format!("gcode_silhouette_{}.png", view.name())
                        };
                        let relative_path = format!("images/{file_name}");
                        rendered_files.push((relative_path.clone(), out.png_bytes));
                        let mut indices = out.layers_rendered;
                        indices.sort_unstable();
                        indices.dedup();
                        parser_version.get_or_insert_with(|| out.parser_version.clone());
                        images.push(ImageEntry {
                            source: "gcode".into(),
                            // The standalone gcode bundle's existing empty-tap
                            // convention: this source has no captured stage to
                            // name, and a pseudo-tap would read like one.
                            tap: String::new(),
                            // A composite spans many layers: no single index
                            // or Z is truthful, so both keys are absent (D7).
                            layer_index: None,
                            layer_z: None,
                            visualization: SILHOUETTE_KIND.to_string(),
                            png_path: relative_path,
                            // The raster the renderer actually produced,
                            // read back off its own output rather than
                            // re-asserted from the request.
                            viewport: Viewport {
                                width: out.width,
                                height: out.height,
                            },
                            legend_version: legend.clone(),
                            ir_schema_version: None,
                            gcode_parser_version: Some(out.parser_version),
                            warnings: out.warnings,
                            typed_capture: None,
                            world_bounds_mm: Some(out.world_bounds_mm),
                            overlay: None,
                            overlay_events: None,
                            color_by: is_tool.then(|| "tool".to_string()),
                            // A standalone `.gcode` resolves no config, so the
                            // fixed palette is the only available color source.
                            tool_color_source: is_tool.then(|| "palette".to_string()),
                            view: Some(view.name().to_string()),
                            layers_rendered: Some(compress_layer_ranges(&indices)),
                            composited_overlays: None,
                        });
                    }
                    let gcode_tool_palette = silhouette_tool
                        .then(|| tool_palette_entries(&slicer_runtime::ToolColors::default()));
                    let parser_version = parser_version
                        .unwrap_or_else(|| visual_debug_gcode::GCODE_PARSER_VERSION.to_string());
                    (
                        source,
                        None,
                        Some(parser_version),
                        images,
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        // Standalone G-code sources never carry a resolved
                        // layer-plan schedule (spec Step 7).
                        None,
                        rendered_files,
                        gcode_tool_palette,
                    )
                } else {
                    // One render pass per color mode (the standalone renderer
                    // takes one `color_by` per call); both passes share the
                    // already-read text, and their outputs are merged in
                    // role-then-tool order.
                    let mut outputs: Vec<(visual_debug_gcode::GcodeVisualDebugOutput, bool)> =
                        Vec::new();
                    for (group, is_tool) in
                        [(&role_visualizations, false), (&tool_visualizations, true)]
                    {
                        if group.is_empty() {
                            continue;
                        }
                        let output = visual_debug_gcode::render_gcode_visual_debug_styled(
                            &gcode_text,
                            &layer_indices,
                            group,
                            viewport.width,
                            viewport.height,
                            req.gcode_line_width_mm,
                            gcode_frame,
                            if is_tool {
                                slicer_runtime::ColorBy::Tool
                            } else {
                                slicer_runtime::ColorBy::Role
                            },
                        )
                        .map_err(map_gcode_error)?;
                        outputs.push((output, is_tool));
                    }
                    let parser_version = outputs
                        .first()
                        .map(|(o, _)| o.parser_version.clone())
                        .unwrap_or_else(|| visual_debug_gcode::GCODE_PARSER_VERSION.to_string());
                    let world_bounds = outputs.first().map(|(o, _)| o.world_bounds_mm);
                    // A standalone gcode source has no config to read filament
                    // colors from — the table is always the fixed palette here.
                    let gcode_tool_palette = any_tool_colored
                        .then(|| tool_palette_entries(&slicer_runtime::ToolColors::default()));

                    let legend = legend_version_for(&req.schema_version).to_string();
                    let mut images = Vec::new();
                    let mut rendered_files: Vec<(String, Vec<u8>)> = Vec::new();
                    for (output, is_tool) in &outputs {
                        for image in &output.images {
                            let overlay_kind = match image.visualization {
                                visual_debug_gcode::GcodeVisualization::Overlay(k) => Some(k),
                                _ => None,
                            };
                            for tap in &taps {
                                let file_name = match overlay_kind {
                                    Some(kind) => format!(
                                        "{}_overlay_{}_l{}.png",
                                        sanitize_path_component(tap),
                                        kind.name(),
                                        image.layer_index
                                    ),
                                    None if *is_tool => format!(
                                        "{}_{}_tool_l{}.png",
                                        sanitize_path_component(tap),
                                        image.visualization.name(),
                                        image.layer_index
                                    ),
                                    None => format!(
                                        "{}_{}_l{}.png",
                                        sanitize_path_component(tap),
                                        image.visualization.name(),
                                        image.layer_index
                                    ),
                                };
                                let relative_path = format!("images/{file_name}");
                                rendered_files
                                    .push((relative_path.clone(), image.png_bytes.clone()));
                                images.push(ImageEntry {
                                    source: "gcode".into(),
                                    tap: tap.clone(),
                                    layer_index: Some(image.layer_index),
                                    // `Some(None)` when the layer had no `;Z:`
                                    // marker: preserves the historical
                                    // `"layer_z": null` exactly.
                                    layer_z: Some(image.layer_z),
                                    visualization: image.visualization.name().to_string(),
                                    png_path: relative_path,
                                    viewport: viewport.clone(),
                                    legend_version: legend.clone(),
                                    ir_schema_version: None,
                                    gcode_parser_version: Some(output.parser_version.clone()),
                                    warnings: output.warnings.clone(),
                                    typed_capture: None,
                                    // The whole-file mm viewport every image in
                                    // this bundle was projected through.
                                    // Identical across entries, like the model
                                    // path's.
                                    world_bounds_mm: world_bounds,
                                    overlay: overlay_kind.map(|k| k.name().to_string()),
                                    overlay_events: overlay_kind
                                        .map(|_| image.overlay_events.clone()),
                                    color_by: (*is_tool && overlay_kind.is_none())
                                        .then(|| "tool".to_string()),
                                    tool_color_source: (*is_tool && overlay_kind.is_none())
                                        .then(|| "palette".to_string()),
                                    view: None,
                                    layers_rendered: None,
                                    composited_overlays: None,
                                });
                            }
                        }
                    }

                    (
                        source,
                        None,
                        Some(parser_version),
                        images,
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        // Standalone G-code sources never carry a resolved
                        // layer-plan schedule (spec Step 7).
                        None,
                        rendered_files,
                        gcode_tool_palette,
                    )
                }
            }
        }
    };

    // Only now — after the fallible source resolution above has succeeded —
    // mutate `output_dir`: wipe it (if `--overwrite`'d and non-empty) or
    // create it. A request that failed above never reaches this point, so
    // an existing bundle is left untouched on any validation/capture error.
    if output_dir.exists() {
        if overwrite {
            for entry in
                fs::read_dir(output_dir).map_err(|e| VisualDebugError::Write(e.to_string()))?
            {
                let path = entry
                    .map_err(|e| VisualDebugError::Write(e.to_string()))?
                    .path();
                let result = if path.is_dir() {
                    fs::remove_dir_all(path)
                } else {
                    fs::remove_file(path)
                };
                result.map_err(|e| VisualDebugError::Write(e.to_string()))?;
            }
        }
    } else {
        fs::create_dir_all(output_dir).map_err(|e| VisualDebugError::Write(e.to_string()))?;
    }

    // Write the intermediate renderer's (packet 159) PNG bytes before the
    // manifest that references them by `png_path`, so a write failure here
    // never leaves a manifest pointing at a nonexistent image.
    for (relative_path, bytes) in &rendered_files {
        let file_path = output_dir.join(relative_path);
        if let Some(parent) = file_path.parent() {
            fs::create_dir_all(parent).map_err(|e| VisualDebugError::Write(e.to_string()))?;
        }
        fs::write(&file_path, bytes).map_err(|e| VisualDebugError::Write(e.to_string()))?;
    }

    let manifest = Manifest {
        // The manifest mirrors the request's declared schema: a 1.0.0
        // request keeps producing a byte-compatible 1.0.0 bundle.
        schema_version: req.schema_version.clone(),
        source,
        resolution_scale: scale,
        viewport,
        frame: req.frame.name().into(),
        legend_version: legend_version_for(&req.schema_version).into(),
        ir_schema_version: ir,
        gcode_parser_version: parser,
        images,
        warnings: Vec::new(),
        executed_stage_ids,
        layer_expansions,
        executed_layer_indices,
        scheduled_layer_zs,
        tool_palette,
    };
    let manifest_path = output_dir.join("manifest.json");
    let temp_path = output_dir.join("manifest.json.tmp");
    let result = (|| {
        let json = serde_json::to_vec_pretty(&manifest)
            .map_err(|e| VisualDebugError::Write(e.to_string()))?;
        let mut file =
            fs::File::create(&temp_path).map_err(|e| VisualDebugError::Write(e.to_string()))?;
        file.write_all(&json)
            .map_err(|e| VisualDebugError::Write(e.to_string()))?;
        file.sync_all()
            .map_err(|e| VisualDebugError::Write(e.to_string()))?;
        fs::rename(&temp_path, &manifest_path)
            .map_err(|e| VisualDebugError::Write(e.to_string()))?;
        Ok(manifest_path.clone())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

/// Augment a request-deserialization failure with the one piece of context
/// serde cannot supply: [`VisualDebugSource`] is internally tagged on `kind`,
/// while a `visualizations` entry is tagged on `type`. The two keys sitting
/// in one request file is a genuine trap — the bare serde message
/// (`missing field \`kind\``) says neither what the field should contain nor
/// that its sibling deliberately spells the same idea differently.
///
/// The wire format is untouched: renaming the tag would invalidate every
/// existing request file. Only the error text changes.
fn request_parse_hint(serde_message: &str) -> String {
    format!(
        "the visual-debug request JSON could not be parsed: {serde_message}\n\
         hint: `source` is tagged by a `kind` field — `{{\"kind\": \"model\", ...}}` or \
         `{{\"kind\": \"gcode\", ...}}`. This is NOT a typo for `type`: entries in \
         `visualizations` are tagged by `type` (e.g. `{{\"type\": \"silhouette\", ...}}`), \
         and the two keys are intentionally different."
    )
}

pub fn run_cli(
    req_path: &Path,
    output_dir: &Path,
    overwrite: bool,
) -> Result<PathBuf, VisualDebugError> {
    let bytes = fs::read(req_path)
        .map_err(|e| VisualDebugError::RequestParse(format!("{}: {e}", req_path.display())))?;
    let request = serde_json::from_slice(&bytes)
        .map_err(|e| VisualDebugError::RequestParse(request_parse_hint(&e.to_string())))?;
    run_visual_debug(request, output_dir, overwrite)
}

#[cfg(test)]
mod framing_tests {
    use super::*;

    fn config_with_bed(printable_area: Vec<f64>) -> slicer_ir::ResolvedConfig {
        slicer_ir::ResolvedConfig {
            printable_area,
            ..Default::default()
        }
    }

    /// The default 250x250 bed frames to its own extent plus the shared fixed
    /// margin — the same margin the model path uses, so the two framing modes
    /// are directly comparable.
    #[test]
    fn plate_bounds_are_the_bed_extent_plus_the_fixed_margin() {
        let cfg = config_with_bed(vec![0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0]);
        let b = plate_xy_bounds(&cfg).expect("the default bed is usable");
        let m = slicer_runtime::VIEWPORT_MARGIN_MM;
        assert_eq!((b.min_x, b.min_y), (-m, -m));
        assert_eq!((b.max_x, b.max_y), (250.0 + m, 250.0 + m));
    }

    /// A non-rectangular bed (e.g. a delta's circular plate, approximated as a
    /// polygon) frames to its enclosing box.
    #[test]
    fn plate_bounds_take_the_bounding_box_of_a_non_rectangular_bed() {
        // A diamond inscribed in [0, 200]^2.
        let cfg = config_with_bed(vec![100.0, 0.0, 200.0, 100.0, 100.0, 200.0, 0.0, 100.0]);
        let b = plate_xy_bounds(&cfg).expect("a diamond bed is usable");
        let m = slicer_runtime::VIEWPORT_MARGIN_MM;
        assert_eq!((b.min_x, b.max_x), (-m, 200.0 + m));
        assert_eq!((b.min_y, b.max_y), (-m, 200.0 + m));
    }

    /// A printable_area that cannot describe a plate fails closed. Falling back to
    /// model framing would silently hand back an image that is not the one the
    /// request asked for.
    #[test]
    fn unusable_printable_areas_are_rejected_rather_than_silently_ignored() {
        for (name, pts) in [
            ("empty", vec![]),
            (
                "two points (a line, not a polygon)",
                vec![0.0, 0.0, 10.0, 10.0],
            ),
            (
                "odd length (a dangling coordinate)",
                vec![0.0, 0.0, 10.0, 10.0, 5.0],
            ),
            ("zero area", vec![5.0, 5.0, 5.0, 5.0, 5.0, 5.0]),
            ("non-finite", vec![0.0, 0.0, f64::NAN, 0.0, 10.0, 10.0]),
        ] {
            let err = plate_xy_bounds(&config_with_bed(pts))
                .expect_err(&format!("{name} printable_area must be rejected"));
            assert!(
                matches!(err, VisualDebugError::InvalidBedShape(_)),
                "{name}: expected InvalidBedShape, got {err:?}"
            );
        }
    }

    /// A mesh whose loader-computed extent is unusable yields `None`, so the
    /// caller falls back to the captured geometry's own bounds instead of
    /// framing to a degenerate box.
    #[test]
    fn mesh_bounds_are_none_for_a_mesh_with_no_objects() {
        let mesh = slicer_ir::MeshIR {
            objects: vec![],
            ..Default::default()
        };
        assert!(mesh_xy_bounds(&mesh).is_none());
    }

    /// AC-4 (config-scope-resolution packet 10, Step 4B): the request's parsed
    /// config must reach the model `PostPass::GCodeEmit` emitter, and the
    /// emitter must actually consume it — not merely retain it.
    ///
    /// The two-key JSON below is the global request config for this inline
    /// probe: `outer_wall_speed = 0` asks for the automatic volumetric branch,
    /// and `filament_max_volumetric_speed = 8.0` is its limit. The companion
    /// CLI fixture adds a tool-0 limit of 12.0 to distinguish the prepass tool
    /// map from this global value. A width-0.4, height-0.2, flow-1.0 move gives
    /// `mm3_per_mm = 0.08`, so this global base is `8.0 / 0.08 = 100 mm/s` and
    /// `F = 100 × 60 = 6000` — the literal below (derived by hand here, never
    /// by calling the emitter).
    ///
    /// The control proves the assertion can fail: `FeedrateConfig::default()`
    /// has `outer_wall_speed = 60.0`, so the same move under the default
    /// feedrate table would emit `F3600`, not `F6000`. A construction that
    /// dropped the parsed config would therefore land on the control value and
    /// fail this test.
    ///
    /// Both halves go through the same production seam the model path uses:
    /// the JSON is parsed by `parse_cli_config_source`, and the emitter is the
    /// private `model_gcode_emitter` helper `run_postpass_taps` itself calls.
    #[test]
    fn visual_debug_volumetric_auto_config_reaches_emitter() {
        use slicer_ir::{ExtrusionRole, GCodeCommand, Point3WithWidth, PrintEntity};
        use slicer_runtime::GCodeEmitter as _;

        let parsed = slicer_runtime::parse_cli_config_source(
            r#"{"outer_wall_speed": 0, "filament_max_volumetric_speed": 8.0}"#,
        )
        .expect("the AC-4 two-key global config must parse");
        assert_eq!(
            parsed.get("outer_wall_speed"),
            Some(&slicer_ir::ConfigValue::Int(0)),
            "the fixture's outer_wall_speed must survive parsing as written"
        );
        assert_eq!(
            parsed.get("filament_max_volumetric_speed"),
            Some(&slicer_ir::ConfigValue::Float(8.0)),
            "the fixture's volumetric limit must survive parsing as written"
        );

        // Use the public registry-backed resolver rather than applying only
        // known ResolvedConfig fields: the volumetric maximum is a registered
        // extension and must be read through its typed accessor.
        let registry =
            slicer_config::assemble_registry(&[], &slicer_config::HostChannels::from_live())
                .expect("live host config registry must assemble")
                .registry;
        let scoped = slicer_config::ScopedConfig {
            deltas: std::collections::BTreeMap::from([(
                slicer_config::ConfigScope::Global,
                slicer_config::ScopeDelta {
                    values: parsed
                        .iter()
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect(),
                },
            )]),
            ..Default::default()
        };
        let resolved = slicer_config::resolve_scope_stack(
            &registry,
            &scoped,
            &slicer_config::ResolutionTarget::default(),
            &slicer_config::ExpansionContext {
                nozzle_diameter_mm: 0.4,
                ..Default::default()
            },
        )
        .expect("the parsed global request config must resolve");
        assert_eq!(resolved.outer_wall_speed, 0.0);
        assert_eq!(
            resolved
                .filament_max_volumetric_speed()
                .expect("the resolved global volumetric limit must be numeric"),
            8.0
        );

        // Same production helper `run_postpass_taps` constructs its emitter
        // with — a test that hand-built an equivalent emitter could pass while
        // the model path still used the default feedrate table.
        let emitter = model_gcode_emitter(&parsed, &resolved, &std::collections::BTreeMap::new());

        // The literal fixture move: width 0.4 mm, first-layer height 0.2 mm
        // (`first_layer_height` seeds layer 0's height_delta), flow 1.0.
        let layer = slicer_ir::LayerCollectionIR {
            z: 0.2,
            ordered_entities: vec![PrintEntity {
                path: slicer_ir::ExtrusionPath3D {
                    points: vec![
                        Point3WithWidth {
                            x: 0.0,
                            y: 0.0,
                            z: 0.2,
                            width: 0.4,
                            flow_factor: 1.0,
                            ..Default::default()
                        },
                        Point3WithWidth {
                            x: 10.0,
                            y: 0.0,
                            z: 0.2,
                            width: 0.4,
                            flow_factor: 1.0,
                            ..Default::default()
                        },
                    ],
                    speed_factor: 1.0,
                    ..slicer_sdk::test_support::fixtures::extrusion_path3d_base(
                        ExtrusionRole::OuterWall,
                    )
                },
                role: ExtrusionRole::OuterWall,
                ..slicer_sdk::test_support::fixtures::print_entity_base(ExtrusionRole::OuterWall)
            }],
            ..Default::default()
        };

        let emitted = emitter
            .emit_gcode(std::slice::from_ref(&layer))
            .expect("the AC-4 fixture move must emit");
        let outer_wall_f: Vec<f32> = emitted
            .commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Move {
                    f: Some(f), role, ..
                } if *role == ExtrusionRole::OuterWall => Some(*f),
                _ => None,
            })
            .collect();
        assert_eq!(
            outer_wall_f.len(),
            2,
            "the two-point fixture must emit two outer-wall moves"
        );
        assert_eq!(
            outer_wall_f[1], 6000.0,
            "the extruding move must carry the request-derived F6000 \
             (8.0 mm³/s ÷ (0.4 × 0.2 × 1.0) = 100 mm/s), not the default \
             feedrate table's F3600"
        );

        // Control: the same move under an emitter built the pre-fix way (no
        // request feedrate config) emits the default outer-wall speed.
        let default_emitter =
            slicer_runtime::DefaultGCodeEmitter::new("pnp_cli visual-debug".to_string())
                .with_resolved_config(resolved.clone());
        let control = default_emitter
            .emit_gcode(&[layer])
            .expect("the control fixture move must emit");
        let control_f = control.commands.iter().find_map(|command| match command {
            GCodeCommand::Move {
                f: Some(f), role, ..
            } if *role == ExtrusionRole::OuterWall => Some(*f),
            _ => None,
        });
        assert_eq!(
            control_f,
            Some(60.0 * 60.0),
            "the default feedrate table must produce F3600 for the same move; \
             if this equals F6000 the test cannot distinguish the fix"
        );
    }

    /// Registry-typed ingestion and resolution must retain each request tool
    /// override, and the exact emitter helper used by `run_postpass_taps` must
    /// consume those configs per extrusion. Tool 2 is intentionally absent
    /// from the map, so it uses the global limit.
    #[test]
    fn visual_debug_volumetric_auto_tool_configs_reach_emitter() {
        use std::collections::{BTreeMap, BTreeSet};

        use slicer_ir::{
            ExtrusionPath3D, ExtrusionRole, GCodeCommand, LayerCollectionIR, Point3WithWidth,
            PrintEntity, RegionKey, ToolChange,
        };
        use slicer_runtime::GCodeEmitter as _;

        let parsed = slicer_runtime::parse_cli_config_source(
            r#"{"outer_wall_speed": 0, "filament_max_volumetric_speed": 20.0, "tool_config:0:filament_max_volumetric_speed": 8.0, "tool_config:1:filament_max_volumetric_speed": 12.0}"#,
        )
        .expect("the global and per-tool request config must parse");
        let registry =
            slicer_config::assemble_registry(&[], &slicer_config::HostChannels::from_live())
                .expect("live host config registry must assemble")
                .registry;
        let mut ingestor = slicer_config::ConfigIngestor::new(&registry);
        ingestor
            .ingest_flat(&parsed)
            .expect("request global and tool config keys must ingest");
        let scoped = ingestor.finish().scoped;
        let expansion = slicer_config::ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..Default::default()
        };
        let resolved = slicer_config::resolve_scope_stack(
            &registry,
            &scoped,
            &slicer_config::ResolutionTarget::default(),
            &expansion,
        )
        .expect("the request global config must resolve");
        let configured_tools = scoped
            .deltas
            .keys()
            .filter_map(|scope| match scope {
                slicer_config::ConfigScope::Tool(tool_index) => Some(*tool_index),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        let tool_configs = configured_tools
            .into_iter()
            .map(|tool_index| {
                let config = slicer_config::resolve_scope_stack(
                    &registry,
                    &scoped,
                    &slicer_config::ResolutionTarget {
                        tool_index: Some(tool_index),
                        ..Default::default()
                    },
                    &expansion,
                )
                .unwrap_or_else(|error| panic!("tool {tool_index} config must resolve: {error}"));
                (tool_index, config)
            })
            .collect::<BTreeMap<_, _>>();

        assert_eq!(tool_configs.keys().copied().collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(
            tool_configs[&0]
                .filament_max_volumetric_speed()
                .expect("tool 0 volumetric limit must be numeric"),
            8.0
        );
        assert_eq!(
            tool_configs[&1]
                .filament_max_volumetric_speed()
                .expect("tool 1 volumetric limit must be numeric"),
            12.0
        );
        assert_eq!(
            resolved
                .filament_max_volumetric_speed()
                .expect("global volumetric limit must be numeric"),
            20.0
        );

        // Three literal two-point outer-wall entities, each with width 0.4,
        // first-layer Z/height 0.2, and flow 1.0; tool_index selects the active
        // emitter config while the points independently pin move geometry.
        let entities = (0..=2)
            .map(|tool_index| PrintEntity {
                entity_id: u64::from(tool_index) + 1,
                path: ExtrusionPath3D {
                    points: vec![
                        Point3WithWidth {
                            x: 0.0,
                            y: 0.0,
                            z: 0.2,
                            width: 0.4,
                            flow_factor: 1.0,
                            ..Default::default()
                        },
                        Point3WithWidth {
                            x: 10.0,
                            y: 0.0,
                            z: 0.2,
                            width: 0.4,
                            flow_factor: 1.0,
                            ..Default::default()
                        },
                    ],
                    speed_factor: 1.0,
                    ..slicer_sdk::test_support::fixtures::extrusion_path3d_base(
                        ExtrusionRole::OuterWall,
                    )
                },
                tool_index,
                region_key: RegionKey {
                    global_layer_index: 0,
                    object_id: "visual-debug-tool-config".to_owned(),
                    region_id: u64::from(tool_index),
                    variant_chain: Vec::new(),
                },
                ..slicer_sdk::test_support::fixtures::print_entity_base(ExtrusionRole::OuterWall)
            })
            .collect();
        let layer = LayerCollectionIR {
            global_layer_index: 0,
            z: 0.2,
            ordered_entities: entities,
            // Intra-layer transitions are carried the way production records
            // them (`apply_cross_layer_tool_rotation` recomputes this same
            // entity-indexed list); without them the emitter never switches
            // tools and this test would not exercise per-tool limits.
            tool_changes: vec![
                ToolChange {
                    after_entity_index: 0,
                    from_tool: 0,
                    to_tool: 1,
                },
                ToolChange {
                    after_entity_index: 1,
                    from_tool: 1,
                    to_tool: 2,
                },
            ],
            ..Default::default()
        };

        let emitted = model_gcode_emitter(&parsed, &resolved, &tool_configs)
            .emit_gcode(&[layer])
            .expect("the three-tool fixture must emit");
        assert!(!emitted.commands.is_empty(), "emission must not be empty");

        let mut active_tool = 0;
        let mut tool_changes = Vec::new();
        let mut role_f_by_tool: BTreeMap<u32, Vec<f32>> = BTreeMap::new();
        for command in &emitted.commands {
            match command {
                GCodeCommand::ToolChange { from, to, .. } => {
                    assert_eq!(*from, active_tool, "tool changes must follow emitted state");
                    active_tool = *to;
                    tool_changes.push((*from, *to));
                }
                GCodeCommand::Move {
                    f: Some(f), role, ..
                } if *role == ExtrusionRole::OuterWall => {
                    role_f_by_tool.entry(active_tool).or_default().push(*f);
                }
                _ => {}
            }
        }
        assert_eq!(tool_changes, vec![(0, 1), (1, 2)]);
        assert_eq!(
            role_f_by_tool,
            BTreeMap::from([
                (0, vec![6000.0, 6000.0]),
                (1, vec![9000.0, 9000.0]),
                (2, vec![15000.0, 15000.0]),
            ]),
            "tool 0 must emit F6000, tool 1 F9000, and unconfigured tool 2 must fall back to global F15000"
        );
    }
}

#[cfg(test)]
mod preparation_visual_error_tests {
    use super::*;

    /// Every runtime visual-capture variant maps to the exact named CLI
    /// surface, including the owner-state variants that the fixture-driven
    /// end-to-end matrix can only reach on one leg.
    #[test]
    fn preparation_visual_error_mapping_is_exact_for_every_variant() {
        use slicer_runtime::PreparationVisualCaptureError as CaptureError;
        use slicer_schema::preparation::PreparationProjectionError;

        let module_id = "test.preparation-visual".to_string();
        let view = "probe_xy".to_string();

        assert!(matches!(
            map_preparation_visual_error(CaptureError::InvalidRequest {
                detail: "bad request".into()
            }),
            VisualDebugError::Validation(ValidationError::InvalidPreparationSelector { .. })
        ));
        assert!(matches!(
            map_preparation_visual_error(CaptureError::UnknownOwner {
                module_id: module_id.clone()
            }),
            VisualDebugError::UnknownPreparationOwner { .. }
        ));
        assert!(matches!(
            map_preparation_visual_error(CaptureError::UnknownView {
                module_id: module_id.clone(),
                view: view.clone()
            }),
            VisualDebugError::UnknownPreparationView { .. }
        ));
        assert!(matches!(
            map_preparation_visual_error(CaptureError::UnsupportedOwner {
                module_id: module_id.clone()
            }),
            VisualDebugError::PreparationUnsupportedOwner { .. }
        ));
        assert!(matches!(
            map_preparation_visual_error(CaptureError::InactiveOwner {
                module_id: module_id.clone()
            }),
            VisualDebugError::InactivePreparationOwner { .. }
        ));
        assert!(matches!(
            map_preparation_visual_error(CaptureError::UnknownLayer {
                global_layer_index: 99
            }),
            VisualDebugError::NoApplicableLayer
        ));
        assert!(matches!(
            map_preparation_visual_error(CaptureError::ProjectionRejected {
                module_id: module_id.clone(),
                view: view.clone(),
                reason: PreparationProjectionError::MissingScene,
            }),
            VisualDebugError::PreparationProjectionRejected { .. }
        ));
        assert!(matches!(
            map_preparation_visual_error(CaptureError::Slice(
                slicer_runtime::SliceRunError::internal("slice failed")
            )),
            VisualDebugError::CaptureFailed(_)
        ));
    }
}
