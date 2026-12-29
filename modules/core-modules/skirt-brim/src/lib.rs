// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Brim.cpp / Print.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Skirt and brim module for priming and adhesion paths.
//!
//! Runs in the `PostPass::LayerFinalization` stage, operating on the full
//! set of `LayerCollectionIR` outputs. Generates skirt loops around the
//! print for priming and/or brim adhesion paths at the base.
//!
//! Geometry is the canonical family at the pinned OrcaSlicer `v2.5.0`
//! (`40ecc66f78`): the brim is a contour-anchored concentric ring
//! (`make_brim` / `tryExPolygonOffset`, `Brim.cpp`) and the skirt is anchored
//! to the convex hull of the occupied outline, brim included
//! (`Print::_make_skirt`, `Print.cpp`).

#![warn(missing_docs)]
#![warn(unused_imports)]

mod geometry;

use std::collections::{BTreeMap, HashMap};

use slicer_ir::{
    ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point3WithWidth, PrintEntity, RegionKey,
};
use slicer_sdk::error::ModuleError;
use slicer_sdk::host::OffsetJoinType;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{FinalizationModule, FinalizationOutputBuilder, LayerCollectionView};

/// Safety cap on the number of rings `min_skirt_length` expansion may emit.
///
/// Canonical stops expanding when the offset polygon becomes empty, but an
/// axis-aligned rectangle grown outward never collapses. A large enough target
/// (`min_skirt_length = 1.0e9`) would otherwise allocate unbounded rings, so
/// expansion stops here and returns `Ok` with the capped count.
pub const MAX_MIN_LENGTH_LOOPS: u32 = 256;

const DEFAULT_SKIRT_TYPE: &str = "combined";
const DEFAULT_MIN_SKIRT_LENGTH_MM: f32 = 0.0;
const DEFAULT_SKIRT_START_ANGLE_DEG: f32 = -135.0;
const DEFAULT_DRAFT_SHIELD: &str = "disabled";
const DEFAULT_SINGLE_LOOP_DRAFT_SHIELD: bool = false;
const DEFAULT_LAYER_HEIGHT_MM: f32 = 0.2;
const DEFAULT_FILAMENT_DIAMETER_MM: f32 = 1.75;

/// Skirt grouping mode (`skirt_type` canonical enum).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SkirtType {
    Combined,
    PerObject,
}

/// 2D axis-aligned bounding box in millimetres.
#[derive(Clone, Copy, Debug)]
struct BBox2D {
    x_min: f32,
    y_min: f32,
    x_max: f32,
    y_max: f32,
}

impl BBox2D {
    fn from_points(points: &[(f32, f32)]) -> Option<Self> {
        let mut bbox: Option<Self> = None;
        for &(x, y) in points {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            bbox = Some(match bbox {
                Some(current) => Self {
                    x_min: current.x_min.min(x),
                    y_min: current.y_min.min(y),
                    x_max: current.x_max.max(x),
                    y_max: current.y_max.max(y),
                },
                None => Self {
                    x_min: x,
                    y_min: y,
                    x_max: x,
                    y_max: y,
                },
            });
        }
        bbox
    }

    fn union(&self, other: &Self) -> Self {
        Self {
            x_min: self.x_min.min(other.x_min),
            y_min: self.y_min.min(other.y_min),
            x_max: self.x_max.max(other.x_max),
            y_max: self.y_max.max(other.y_max),
        }
    }

    /// Whether the two boxes, each grown outward by `offset`, intersect.
    fn grown_intersects(&self, other: &Self, offset: f32) -> bool {
        self.x_min - offset <= other.x_max + offset
            && other.x_min - offset <= self.x_max + offset
            && self.y_min - offset <= other.y_max + offset
            && other.y_min - offset <= self.y_max + offset
    }

    fn width(&self) -> f32 {
        self.x_max - self.x_min
    }

    fn height(&self) -> f32 {
        self.y_max - self.y_min
    }
}

/// One skirt grouping unit: the hull input points of one object (or merged
/// cluster) and their bounding box.
#[derive(Clone, Debug)]
struct SkirtGroup {
    bbox: BBox2D,
    points: Vec<(f32, f32)>,
}

/// One generated bed-adhesion entity, addressed by its position in the input
/// layer slice so `run_finalization` can place it through the output builder.
struct GeneratedEntity {
    layer_pos: usize,
    path: ExtrusionPath3D,
    region_key: RegionKey,
}

/// Shipped canonical `BrimType` values (`PrintConfig.hpp` `enum BrimType`),
/// in declared order.
///
/// `painted` has no point-valued paint carrier in this tree; it is parsed
/// only so `from_config` can reject it by name instead of silently falling
/// back to a default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrimType {
    AutoBrim,
    BrimEars,
    OuterOnly,
    InnerOnly,
    OuterAndInner,
    NoBrim,
}

impl BrimType {
    /// Parses a canonical `brim_type` spelling. Unknown and unshipped values
    /// are fatal errors naming the key and the offending value.
    fn parse(value: &str) -> Result<Self, ModuleError> {
        match value {
            "auto_brim" => Ok(Self::AutoBrim),
            "brim_ears" => Ok(Self::BrimEars),
            "outer_only" => Ok(Self::OuterOnly),
            "inner_only" => Ok(Self::InnerOnly),
            "outer_and_inner" => Ok(Self::OuterAndInner),
            "no_brim" => Ok(Self::NoBrim),
            "painted" => Err(ModuleError::fatal(
                3,
                "skirt-brim: brim_type value 'painted' is unshipped: this tree \
                 has no point-valued brim paint carrier",
            )),
            other => Err(ModuleError::fatal(
                3,
                format!(
                    "skirt-brim: invalid brim_type value '{other}' (expected one \
                     of: auto_brim, brim_ears, painted, outer_only, inner_only, \
                     outer_and_inner, no_brim)"
                ),
            )),
        }
    }

    /// Canonical wire spelling.
    fn as_str(self) -> &'static str {
        match self {
            Self::AutoBrim => "auto_brim",
            Self::BrimEars => "brim_ears",
            Self::OuterOnly => "outer_only",
            Self::InnerOnly => "inner_only",
            Self::OuterAndInner => "outer_and_inner",
            Self::NoBrim => "no_brim",
        }
    }

    /// Canonical `has_outer_brim` (`Brim.cpp` `outer_inner_brim_area`).
    /// `auto_brim` maps onto the outer band (DIV-4); `brim_ears` always has
    /// an outer ear branch.
    fn has_outer_brim(self) -> bool {
        matches!(
            self,
            Self::AutoBrim | Self::BrimEars | Self::OuterOnly | Self::OuterAndInner
        )
    }

    /// Canonical `has_inner_brim` (`Brim.cpp` `outer_inner_brim_area`).
    /// For ear modes canonical sets `has_inner_brim = !brim_ears_outer_only`,
    /// and `brim_ears_outer_only` defaults to `false`; this packet fixes the
    /// flag at that default (DIV-3).
    fn has_inner_brim(self) -> bool {
        matches!(self, Self::BrimEars | Self::InnerOnly | Self::OuterAndInner)
    }
}

/// One object's derived layer-0 contour with its reconstructed outer-wall
/// anchor width.
struct ObjectContour {
    object_id: String,
    /// Union of the object's closed layer-0 outer-wall loops, with holes
    /// resolved by the host union.
    footprint: Vec<ExPolygon>,
    /// Modal outer-wall point width, or the configured line width fallback.
    anchor_width: f32,
}

/// Read-only view of one layer, identical for the owned IR and the WIT view.
#[derive(Clone, Copy)]
struct LayerSnapshot<'a> {
    layer_index: u32,
    z: f32,
    entities: &'a [PrintEntity],
}

/// Skirt and brim path generator.
///
/// Generates a convex-hull-anchored skirt around the print for extruder
/// priming, and optionally a contour-anchored concentric brim for bed
/// adhesion.
pub struct SkirtBrim {
    skirt_loops: u32,
    skirt_distance: f32,
    skirt_height: u32,
    brim_width: f32,
    brim_object_gap: f32,
    brim_type: BrimType,
    /// Canonical `make_brim_ears_auto` turning-angle threshold in radians,
    /// converted once from `brim_ears_max_angle` degrees as
    /// `(180 - max_angle) * PI / 180` in [`SkirtBrim::from_config`].
    ear_angle_threshold_rad: f32,
    /// `brim_ears_detection_length` in mm: Douglas-Peucker tolerance applied
    /// to the contour before ear detection; `0.0` disables decimation.
    brim_ears_detection_length: f32,
    min_skirt_length: f32,
    line_width: f32,
    /// Skirt grouping mode: combined around all objects or per object.
    skirt_type: SkirtType,
    /// Start-corner angle in degrees for the first-layer innermost loop.
    skirt_start_angle: f32,
    /// Whether the skirt spans every layer (`draft_shield = "enabled"`).
    draft_shield_enabled: bool,
    /// Whether upper layers emit only the innermost skirt ring.
    single_loop_draft_shield: bool,
    /// Layer height in mm used by the extruded-length flow model.
    layer_height: f32,
    /// Filament diameter in mm used by the extruded-length flow model.
    filament_diameter: f32,
    /// Initial-layer height in mm, used for the canonical flow spacing. `0.0`
    /// when neither `initial_layer_print_height` nor `layer_height` is
    /// readable, which falls back to `line_width` as the spacing.
    first_layer_height: f32,
    enabled: bool,
    /// Belt-printer floor plane in the slicing frame (`None` in Cartesian mode).
    belt_floor: Option<slicer_sdk::belt_floor::BeltFloor>,
}

impl SkirtBrim {
    /// Construct from a config view, reading skirt/brim settings.
    ///
    /// Required reads (packet 06 fail-closed semantics; mirrors
    /// arachne-perimeters): every key is declared in skirt-brim.toml with a
    /// registry default, and the registry seeds those defaults into a bound
    /// view — absence is a contract violation, not a configurable fallback.
    pub fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let enabled = config.require_bool("skirt_brim_enabled")?;

        let skirt_loops = config.require_int("skirt_loops")? as u32;

        let skirt_distance = config.require_float("skirt_distance")? as f32;

        let skirt_height = config.require_int("skirt_height")? as u32;

        let brim_width = config.require_float("brim_width")? as f32;

        let brim_object_gap = config.require_float("brim_object_gap")? as f32;

        let brim_type = BrimType::parse(config.require_string("brim_type")?)?;

        let brim_ears_max_angle = config.require_float("brim_ears_max_angle")?;
        // Canonical `make_brim_ears_auto` (`Brim.cpp`):
        // `angle_threshold = (180 - brim_ears_max_angle) * PI / 180.0`.
        // Converted once here; the detection helper takes radians.
        let ear_angle_threshold_rad =
            ((180.0 - brim_ears_max_angle) * std::f64::consts::PI / 180.0) as f32;
        let brim_ears_detection_length = config.require_float("brim_ears_detection_length")? as f32;

        let min_skirt_length = config
            .get_float("min_skirt_length")
            .unwrap_or(f64::from(DEFAULT_MIN_SKIRT_LENGTH_MM))
            as f32;

        let line_width = config.require_float("line_width")? as f32;

        // The five skirt decision keys default to their manifest values when
        // absent from a partial/direct ConfigView; the registry seeds the same
        // defaults into a production bound view.
        let skirt_type = match config
            .get_string("skirt_type")
            .unwrap_or(DEFAULT_SKIRT_TYPE)
        {
            "combined" => SkirtType::Combined,
            "perobject" => SkirtType::PerObject,
            other => {
                return Err(ModuleError::fatal(
                    2,
                    format!("skirt-brim: skirt_type must be \"combined\" or \"perobject\", got {other:?}"),
                ));
            }
        };
        let skirt_start_angle = config
            .get_float("skirt_start_angle")
            .unwrap_or(f64::from(DEFAULT_SKIRT_START_ANGLE_DEG))
            as f32;
        let draft_shield_enabled = match config
            .get_string("draft_shield")
            .unwrap_or(DEFAULT_DRAFT_SHIELD)
        {
            "disabled" => false,
            "enabled" => true,
            other => {
                return Err(ModuleError::fatal(
                        2,
                        format!("skirt-brim: draft_shield must be \"disabled\" or \"enabled\", got {other:?}"),
                    ));
            }
        };
        let single_loop_draft_shield = config
            .get_bool("single_loop_draft_shield")
            .unwrap_or(DEFAULT_SINGLE_LOOP_DRAFT_SHIELD);
        let layer_height = config
            .get_float("layer_height")
            .unwrap_or(f64::from(DEFAULT_LAYER_HEIGHT_MM)) as f32;
        let filament_diameter = config
            .get_float("filament_diameter")
            .unwrap_or(f64::from(DEFAULT_FILAMENT_DIAMETER_MM))
            as f32;

        // Canonical flow spacing needs the initial-layer height. The key is the
        // host's typed `initial_layer_print_height`, declared in this module's
        // manifest so the filtered module view carries it; `layer_height` is a
        // defensive fallback for a partial view, and a plain `line_width`
        // spacing is used when neither is present.
        let first_layer_height = config
            .get_float("initial_layer_print_height")
            .or_else(|| config.get_float("layer_height"))
            .unwrap_or(0.0) as f32;

        let belt_floor = slicer_sdk::belt_floor::BeltFloor::from_config(config)?;

        Ok(Self {
            skirt_loops,
            skirt_distance,
            skirt_height,
            brim_width,
            brim_object_gap,
            brim_type,
            ear_angle_threshold_rad,
            brim_ears_detection_length,
            min_skirt_length,
            line_width,
            skirt_type,
            skirt_start_angle,
            draft_shield_enabled,
            single_loop_draft_shield,
            layer_height,
            filament_diameter,
            first_layer_height,
            enabled,
            belt_floor,
        })
    }

    /// Generates every bed-adhesion entity for the given layer set.
    ///
    /// Mirrors the canonical split: the brim is built from the first layer's
    /// outer-wall footprint, one concentric ring per line width, and the skirt
    /// is built from the convex hull of the occupied outline up to
    /// `skirt_height`, with the brim footprint folded in (`Print::_make_skirt`
    /// groups brim areas into the skirt hull).
    fn generate(&self, layers: &[LayerSnapshot<'_>]) -> Vec<GeneratedEntity> {
        self.generate_with_object_types(layers, &HashMap::new())
    }

    /// Per-object generation variant used by `run_finalization` after it has
    /// resolved each layer-0 object's `brim_type` from its region config view.
    fn generate_with_object_types(
        &self,
        layers: &[LayerSnapshot<'_>],
        object_types: &HashMap<String, BrimType>,
    ) -> Vec<GeneratedEntity> {
        if !self.enabled || layers.is_empty() {
            return Vec::new();
        }

        if let Some(belt_floor) = self.belt_brim_floor() {
            if self.brim_type == BrimType::NoBrim {
                return Vec::new();
            }
            return self.generate_belt_brim(layers, belt_floor);
        }

        let spacing = self.flow_spacing();
        let span = if self.draft_shield_enabled && self.skirt_loops > 0 {
            layers.len()
        } else {
            (self.skirt_height as usize).min(layers.len())
        };
        let first = layers[0];
        // Skirt entities are emitted before brim entities: canonical prints the
        // priming skirt first, then the adhesion brim, then the part.
        let mut brim_entities: Vec<GeneratedEntity> = Vec::new();
        let mut generated: Vec<GeneratedEntity> = Vec::new();

        // ---- Brim: per-object contour-anchored bands on layer 0 only -------
        let mut brim_points: Vec<(f32, f32)> = Vec::new();
        let mut brim_points_by_object: HashMap<String, Vec<(f32, f32)>> = HashMap::new();
        if self.brim_width > 0.0 {
            // `make_brim`: brim_width is quantised to an even number of
            // extrusion spacings (`floor(brim_width / spacing / 2) * spacing * 2`)
            // so the ring closes on a whole number of lines.
            let quantised = ((self.brim_width / spacing) / 2.0).floor() * spacing * 2.0;

            if quantised > 0.0 {
                // `no_brim_area_support`: canonical subtracts the first layer's
                // support footprint from every brim area, so the brim never
                // prints through a support pad that reaches the bed. Closed
                // support contours contribute their filled footprint; open
                // infill polylines contribute one bead-width strip per segment
                // (`polygons_covered_by_spacing()`).
                let mut support_polys: Vec<ExPolygon> = Vec::new();
                for entity in first.entities.iter().filter(|entity| {
                    matches!(
                        entity.role,
                        ExtrusionRole::SupportMaterial
                            | ExtrusionRole::SupportInterface
                            | ExtrusionRole::SupportBaseInterface
                    )
                }) {
                    let points: Vec<(f32, f32)> =
                        entity.path.points.iter().map(|p| (p.x, p.y)).collect();
                    if points.len() >= 4 {
                        let first_pt = points[0];
                        let last_pt = *points.last().expect("non-empty");
                        let closed = (first_pt.0 - last_pt.0).abs() < 1e-4
                            && (first_pt.1 - last_pt.1).abs() < 1e-4;
                        if closed {
                            if let Some(poly) = geometry::closed_loop_to_ex_polygon(&points) {
                                support_polys.push(poly);
                                continue;
                            }
                        }
                    }
                    support_polys.extend(geometry::polyline_strips(&points, self.line_width));
                }
                let support_area: Vec<ExPolygon> = {
                    let beads = geometry::union(support_polys);
                    // Canonical subtracts the support *slice contour*
                    // (`ex_poly.contour` for tree supports), which the IR does
                    // not carry: it carries beads. Merge each island's beads
                    // with a closing whose radius bridges the inter-bead gap,
                    // then fill the island so the brim is clipped at the
                    // support boundary rather than threading between lines.
                    let merged = geometry::closing(
                        &beads,
                        self.support_area_closing_mm(),
                        geometry::BRIM_ARC_TOLERANCE_MM,
                    );
                    merged
                        .iter()
                        .map(|ex| ExPolygon {
                            contour: ex.contour.clone(),
                            holes: Vec::new(),
                        })
                        .collect()
                };

                let objects = self.derive_layer0_contours(&first);
                for object in objects {
                    if object.footprint.is_empty() {
                        continue;
                    }
                    let object_id = object.object_id;
                    let brim_type = object_types
                        .get(&object_id)
                        .copied()
                        .unwrap_or(self.brim_type);
                    if !brim_type.has_outer_brim() && !brim_type.has_inner_brim() {
                        continue;
                    }
                    let region_key = RegionKey {
                        global_layer_index: first.layer_index,
                        // Each brim loop keeps `ExtrusionRole::Brim` as the
                        // label/routing truth and carries its owning object's
                        // id here so per-object dispatch is observable.
                        object_id: object_id.clone(),
                        region_id: 0,
                        variant_chain: Vec::new(),
                    };
                    // `brim_ears` is its own pass (`make_brim_ears_auto`), not
                    // a band mode; packet 257a's four band arms below stay
                    // byte-identical for every other value (AC-N5).
                    if brim_type == BrimType::BrimEars {
                        // Canonical `outer_inner_brim_area`:
                        // `size_ear = brim_width_mod - brim_offset - scaled_spacing`.
                        // For `btEar`, `brim_width_mod == brim_width` (the
                        // flow-spacing-quantised width), and
                        // `flow.scaled_spacing()` is this module's
                        // `flow_spacing()`; `brim_offset` is `brim_object_gap`.
                        let size_ear = quantised - self.brim_object_gap - spacing;
                        // Canonical `make_brim_ears_auto` returns nothing when
                        // `size_ear <= 0`.
                        if size_ear > 0.0 {
                            let outer_area = self.outer_ear_area(
                                &object.footprint,
                                object.anchor_width,
                                size_ear,
                                &support_area,
                            );
                            if !outer_area.is_empty() {
                                for ex in &outer_area {
                                    let contour_points: Vec<(f32, f32)> = ex
                                        .contour
                                        .points
                                        .iter()
                                        .map(slicer_ir::Point2::to_mm)
                                        .collect();
                                    brim_points.extend(contour_points.iter().copied());
                                    brim_points_by_object
                                        .entry(object_id.clone())
                                        .or_default()
                                        .extend(contour_points);
                                }
                                self.emit_band(
                                    &outer_area,
                                    &region_key,
                                    first.z,
                                    spacing,
                                    &mut brim_entities,
                                );
                            }
                            let inner_areas = self.inner_ear_areas(
                                &object.footprint,
                                object.anchor_width,
                                size_ear,
                                quantised,
                                &support_area,
                            );
                            for area in &inner_areas {
                                if !area.is_empty() {
                                    self.emit_band(
                                        area,
                                        &region_key,
                                        first.z,
                                        spacing,
                                        &mut brim_entities,
                                    );
                                }
                            }
                        }
                        continue;
                    }
                    if brim_type.has_outer_brim() {
                        // Canonical `outer_only` brims the *filled* outline:
                        // it offsets `ex_poly.contour` alone, so the object's
                        // own holes are filled and the ring never grows into
                        // them (`has_inner_brim` is false for this type).
                        let filled: Vec<ExPolygon> = object
                            .footprint
                            .iter()
                            .map(|ex| ExPolygon {
                                contour: ex.contour.clone(),
                                holes: Vec::new(),
                            })
                            .collect();
                        // Reconstruct the slice contour `make_brim` anchors
                        // on: the filled wall-centerline footprint grown by
                        // half the resolved outer-wall width. The uniform
                        // form (per-object modal width) is the t140-settled
                        // approximation on Arachne, whose wall width varies
                        // per point.
                        let contour = geometry::offset(
                            &filled,
                            0.5 * object.anchor_width,
                            OffsetJoinType::Round,
                            geometry::BRIM_ARC_TOLERANCE_MM,
                        );
                        // Canonical `make_brim` builds the brim *area* (an
                        // annulus between the gap-offset outline and the
                        // width-offset outline), subtracts the no-brim areas,
                        // and only then fills it with concentric lines
                        // (`tryExPolygonOffset`). Filling the area — rather
                        // than clipping individual ring lines — is what
                        // carries a support notch inward through every
                        // successive line.
                        let inner = geometry::offset(
                            &contour,
                            self.brim_object_gap,
                            OffsetJoinType::Round,
                            geometry::BRIM_ARC_TOLERANCE_MM,
                        );
                        let outer = geometry::offset(
                            &contour,
                            self.brim_object_gap + quantised,
                            OffsetJoinType::Round,
                            geometry::BRIM_ARC_TOLERANCE_MM,
                        );
                        let mut area = slicer_sdk::host::clip_polygons(
                            &outer,
                            &inner,
                            slicer_sdk::host::ClipOperation::Difference,
                        );
                        if !support_area.is_empty() {
                            area = slicer_sdk::host::clip_polygons(
                                &area,
                                &support_area,
                                slicer_sdk::host::ClipOperation::Difference,
                            );
                        }
                        if !area.is_empty() {
                            // The skirt hull's brim input is the **brim
                            // area's outer contour**, not the emitted beads'
                            // centreline: canonical `Print::_make_skirt`
                            // appends `m_objectBrimAreasByInstance[...]`
                            // `area.contour.points` (holes excluded) to the
                            // group's `occupied_points`. Folding the centreline
                            // instead sat half a flow spacing (0.1786 mm at the
                            // matched job) inside canonical's hull input (t146
                            // measured it, t151 fixes it).
                            for ex in &area {
                                let contour_points: Vec<(f32, f32)> = ex
                                    .contour
                                    .points
                                    .iter()
                                    .map(slicer_ir::Point2::to_mm)
                                    .collect();
                                brim_points.extend(contour_points.iter().copied());
                                brim_points_by_object
                                    .entry(object_id.clone())
                                    .or_default()
                                    .extend(contour_points);
                            }
                            self.emit_band(
                                &area,
                                &region_key,
                                first.z,
                                spacing,
                                &mut brim_entities,
                            );
                        }
                    }
                    if brim_type.has_inner_brim() {
                        // Reconstruct the slice outline WITH holes: offsetting
                        // the full footprint by half the wall width grows the
                        // contour and shrinks each hole to the deposited edge.
                        let reconstructed = geometry::offset(
                            &object.footprint,
                            0.5 * object.anchor_width,
                            OffsetJoinType::Round,
                            geometry::BRIM_ARC_TOLERANCE_MM,
                        );
                        for ex in &reconstructed {
                            for hole in &ex.holes {
                                let hole_filled = [ExPolygon {
                                    contour: hole.clone(),
                                    holes: Vec::new(),
                                }];
                                // Canonical `outer_inner_brim_area` shrinks the
                                // reversed holes by `brim_offset` and
                                // `brim_width + brim_offset`; this tree's hole
                                // orientation gives the same geometry with
                                // negative offsets on the hole polygon.
                                let near = geometry::offset(
                                    &hole_filled,
                                    -self.brim_object_gap,
                                    OffsetJoinType::Round,
                                    geometry::BRIM_ARC_TOLERANCE_MM,
                                );
                                if near.is_empty() {
                                    continue;
                                }
                                let far = geometry::offset(
                                    &hole_filled,
                                    -(self.brim_object_gap + quantised),
                                    OffsetJoinType::Round,
                                    geometry::BRIM_ARC_TOLERANCE_MM,
                                );
                                let mut area = if far.is_empty() {
                                    near
                                } else {
                                    slicer_sdk::host::clip_polygons(
                                        &near,
                                        &far,
                                        slicer_sdk::host::ClipOperation::Difference,
                                    )
                                };
                                if !support_area.is_empty() {
                                    area = slicer_sdk::host::clip_polygons(
                                        &area,
                                        &support_area,
                                        slicer_sdk::host::ClipOperation::Difference,
                                    );
                                }
                                if area.is_empty() {
                                    continue;
                                }
                                self.emit_band(
                                    &area,
                                    &region_key,
                                    first.z,
                                    spacing,
                                    &mut brim_entities,
                                );
                            }
                        }
                    }
                }
            }
        }

        // ---- Skirt: convex-hull anchored, grouped/expanded per config -----
        if self.skirt_loops > 0 && span > 0 {
            for group in self.skirt_groups(layers, span, &brim_points, &brim_points_by_object) {
                let hull = geometry::convex_hull(&group.points);
                if hull.len() < 3 {
                    continue;
                }
                let hull_poly = ExPolygon {
                    contour: slicer_ir::Polygon {
                        points: hull
                            .iter()
                            .map(|&(x, y)| slicer_ir::Point2::from_mm(x, y))
                            .collect(),
                    },
                    holes: Vec::new(),
                };
                let ring_count = self.ring_count(&group.bbox);
                if ring_count == 0 {
                    continue;
                }
                let ring_step = if self.min_skirt_length > 0.0 {
                    self.line_width.max(1e-4)
                } else {
                    spacing
                };
                // Outermost first: `Print::_make_skirt` generates inward to
                // outward and its callers reverse before G-code export.
                let mut loops: Vec<(u32, Vec<(f32, f32)>)> =
                    Vec::with_capacity(usize::try_from(ring_count).unwrap_or(0));
                for i in (0..ring_count).rev() {
                    let distance = self.skirt_distance + spacing * 0.5 + (i as f32) * ring_step;
                    let offset = geometry::offset(
                        std::slice::from_ref(&hull_poly),
                        distance,
                        OffsetJoinType::Round,
                        geometry::SKIRT_ARC_TOLERANCE_MM,
                    );
                    let Some(outer) = offset
                        .iter()
                        .max_by(|a, b| {
                            geometry::ring_area_mm2(&a.contour)
                                .partial_cmp(&geometry::ring_area_mm2(&b.contour))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .map(|ex| ex.contour.clone())
                    else {
                        continue;
                    };
                    loops.push((
                        i,
                        outer.points.iter().map(slicer_ir::Point2::to_mm).collect(),
                    ));
                }

                for (layer_pos, layer) in layers.iter().take(span).enumerate() {
                    let region_key = RegionKey {
                        global_layer_index: layer.layer_index,
                        object_id: "__skirt__".to_string(),
                        region_id: 0,
                        variant_chain: Vec::new(),
                    };
                    for (ring_index, loop_points) in &loops {
                        if self.single_loop_draft_shield && layer_pos > 0 && *ring_index != 0 {
                            continue;
                        }
                        let rotated;
                        let contour_points: &[(f32, f32)] = if layer_pos == 0
                            && *ring_index == 0
                            && (self.skirt_start_angle - DEFAULT_SKIRT_START_ANGLE_DEG).abs()
                                > 1.0e-6
                        {
                            rotated = rotate_rect_start(loop_points, self.skirt_start_angle);
                            &rotated
                        } else {
                            loop_points
                        };
                        let contour = slicer_ir::Polygon {
                            points: contour_points
                                .iter()
                                .map(|&(x, y)| slicer_ir::Point2::from_mm(x, y))
                                .collect(),
                        };
                        let Some(path) =
                            self.contour_path(&contour, layer.z, ExtrusionRole::Skirt, spacing)
                        else {
                            continue;
                        };
                        generated.push(GeneratedEntity {
                            layer_pos,
                            path,
                            region_key: region_key.clone(),
                        });
                    }
                }
            }
        }

        generated.extend(brim_entities);
        if let Some(belt_floor) = self.belt_floor {
            let mut clipped = Vec::with_capacity(generated.len());
            for entity in generated {
                let z = layers[entity.layer_pos].z;
                for seg in belt_floor.clip_polyline_above_floor(&entity.path.points, z) {
                    let mut path = entity.path.clone();
                    path.points = seg;
                    clipped.push(GeneratedEntity {
                        layer_pos: entity.layer_pos,
                        path,
                        region_key: entity.region_key.clone(),
                    });
                }
            }
            return clipped;
        }
        generated
    }

    /// Partition the skirt input points into hull groups.
    ///
    /// `"combined"` returns one group around every occupied point (the
    /// pre-packet global hull input). `"perobject"` buckets entities by
    /// `region_key.object_id`, then merges any two object envelopes whose
    /// boxes grown by `grouping_offset = skirt_distance + skirt_loops *
    /// line_width` intersect, repeating to a fixed point (canonical
    /// `Print::_make_skirt`'s union-find grouping). Surviving groups are
    /// ordered by `(x_min, y_min)` so entity push order is deterministic.
    fn skirt_groups(
        &self,
        layers: &[LayerSnapshot<'_>],
        span: usize,
        brim_points: &[(f32, f32)],
        brim_points_by_object: &HashMap<String, Vec<(f32, f32)>>,
    ) -> Vec<SkirtGroup> {
        if self.skirt_type == SkirtType::Combined {
            let mut hull_points: Vec<(f32, f32)> = Vec::new();
            for (layer_pos, layer) in layers.iter().take(span).enumerate() {
                let mut layer_points: Vec<(f32, f32)> = Vec::new();
                let mut layer_widths: Vec<f32> = Vec::new();
                for entity in layer.entities {
                    if matches!(entity.role, ExtrusionRole::Skirt | ExtrusionRole::Brim) {
                        continue;
                    }
                    layer_points.extend(entity.path.points.iter().map(|p| (p.x, p.y)));
                    if entity.role == ExtrusionRole::OuterWall {
                        layer_widths.extend(entity.path.points.iter().map(|p| p.width));
                    }
                }
                // Layer 0 is dominated by the brim footprint (`brim_points`
                // joins the hull below) and needs no separate contour offset.
                // Higher layers carry only wall centerlines, so each layer's
                // hull is reconstructed by half the outer-wall width before it
                // joins the final hull: the convex hull commutes with a
                // Minkowski sum, so the hull of the offset contours is the
                // offset of the hull.
                if layer_pos == 0 {
                    hull_points.extend(layer_points);
                    continue;
                }
                let layer_hull = geometry::convex_hull(&layer_points);
                if layer_hull.len() < 3 {
                    continue;
                }
                let layer_poly = ExPolygon {
                    contour: slicer_ir::Polygon {
                        points: layer_hull
                            .iter()
                            .map(|&(x, y)| slicer_ir::Point2::from_mm(x, y))
                            .collect(),
                    },
                    holes: Vec::new(),
                };
                let anchor_width =
                    geometry::modal_non_zero_width(&layer_widths).unwrap_or(self.line_width);
                let contour = geometry::offset(
                    std::slice::from_ref(&layer_poly),
                    0.5 * anchor_width,
                    OffsetJoinType::Round,
                    geometry::BRIM_ARC_TOLERANCE_MM,
                );
                for ex in &contour {
                    hull_points.extend(ex.contour.points.iter().map(slicer_ir::Point2::to_mm));
                }
            }
            hull_points.extend_from_slice(brim_points);
            let Some(bbox) = BBox2D::from_points(&hull_points) else {
                return Vec::new();
            };
            return vec![SkirtGroup {
                bbox,
                points: hull_points,
            }];
        }

        // Per-object bucket accumulation: each object gets the same layer-0
        // raw points / higher-layer half-wall-width reconstruction as the
        // combined path, plus its own layer-0 brim-area contour points.
        let mut per_object: BTreeMap<String, Vec<(f32, f32)>> = BTreeMap::new();
        for (layer_pos, layer) in layers.iter().take(span).enumerate() {
            let mut layer_points: BTreeMap<String, Vec<(f32, f32)>> = BTreeMap::new();
            let mut layer_widths: BTreeMap<String, Vec<f32>> = BTreeMap::new();
            for entity in layer.entities {
                if matches!(entity.role, ExtrusionRole::Skirt | ExtrusionRole::Brim) {
                    continue;
                }
                let object_id = entity.region_key.object_id.clone();
                layer_points
                    .entry(object_id.clone())
                    .or_default()
                    .extend(entity.path.points.iter().map(|p| (p.x, p.y)));
                if entity.role == ExtrusionRole::OuterWall {
                    layer_widths
                        .entry(object_id)
                        .or_default()
                        .extend(entity.path.points.iter().map(|p| p.width));
                }
            }
            for (object_id, points) in layer_points {
                let target = per_object.entry(object_id.clone()).or_default();
                if layer_pos == 0 {
                    target.extend(points);
                    continue;
                }
                let layer_hull = geometry::convex_hull(&points);
                if layer_hull.len() < 3 {
                    continue;
                }
                let layer_poly = ExPolygon {
                    contour: slicer_ir::Polygon {
                        points: layer_hull
                            .iter()
                            .map(|&(x, y)| slicer_ir::Point2::from_mm(x, y))
                            .collect(),
                    },
                    holes: Vec::new(),
                };
                let widths = layer_widths
                    .get(&object_id)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let anchor_width =
                    geometry::modal_non_zero_width(widths).unwrap_or(self.line_width);
                let contour = geometry::offset(
                    std::slice::from_ref(&layer_poly),
                    0.5 * anchor_width,
                    OffsetJoinType::Round,
                    geometry::BRIM_ARC_TOLERANCE_MM,
                );
                for ex in &contour {
                    target.extend(ex.contour.points.iter().map(slicer_ir::Point2::to_mm));
                }
            }
        }
        for (object_id, points) in brim_points_by_object {
            per_object
                .entry(object_id.clone())
                .or_default()
                .extend(points.iter().copied());
        }

        let mut groups: Vec<SkirtGroup> = Vec::new();
        for points in per_object.into_values() {
            let Some(bbox) = BBox2D::from_points(&points) else {
                continue;
            };
            groups.push(SkirtGroup { bbox, points });
        }
        let grouping_offset = self.skirt_distance + (self.skirt_loops as f32) * self.line_width;
        loop {
            let mut merged_any = false;
            'restart: for i in 0..groups.len() {
                for j in (i + 1)..groups.len() {
                    if groups[i]
                        .bbox
                        .grown_intersects(&groups[j].bbox, grouping_offset)
                    {
                        let other = groups.remove(j);
                        groups[i].bbox = groups[i].bbox.union(&other.bbox);
                        groups[i].points.extend(other.points);
                        merged_any = true;
                        break 'restart;
                    }
                }
            }
            if !merged_any {
                break;
            }
        }
        groups.sort_by(|a, b| {
            a.bbox
                .x_min
                .total_cmp(&b.bbox.x_min)
                .then_with(|| a.bbox.y_min.total_cmp(&b.bbox.y_min))
        });
        groups
    }

    /// Extruded filament millimetres per millimetre of skirt path
    /// (`Print::skirt_flow`'s rounded-rectangle `mm3_per_mm` divided by the
    /// resolved filament cross-section area).
    fn e_per_mm(&self) -> f64 {
        let width = f64::from(self.line_width);
        let height = f64::from(self.layer_height);
        let diameter = f64::from(self.filament_diameter);
        let filament_area = std::f64::consts::PI * (diameter * 0.5).powi(2);
        if filament_area <= 0.0 || height <= 0.0 {
            return 0.0;
        }
        let mm3_per_mm = (width - height) * height + std::f64::consts::PI * (height * 0.5).powi(2);
        mm3_per_mm / filament_area
    }

    /// Perimeter in millimetres of ring `ring_index` around `bbox`, using the
    /// closed-form rectangle model (`off_i = skirt_distance + i * line_width`).
    fn ring_perimeter_mm(&self, width: f64, height: f64, ring_index: u32) -> f64 {
        let off =
            f64::from(self.skirt_distance) + f64::from(ring_index) * f64::from(self.line_width);
        2.0 * ((width + 2.0 * off) + (height + 2.0 * off))
    }

    /// Number of rings to emit around `bbox`.
    ///
    /// Returns `skirt_loops` when `min_skirt_length <= 0`. Otherwise expands
    /// outward one ring at a time until the accumulated `Σ perimeter_i *
    /// e_per_mm` reaches `min_skirt_length`, capped at
    /// [`MAX_MIN_LENGTH_LOOPS`].
    fn ring_count(&self, bbox: &BBox2D) -> u32 {
        if self.min_skirt_length <= 0.0 || self.skirt_loops == 0 {
            return self.skirt_loops;
        }
        let e_per_mm = self.e_per_mm();
        if e_per_mm <= 0.0 {
            return self.skirt_loops;
        }
        let width = f64::from(bbox.width().max(0.0));
        let height = f64::from(bbox.height().max(0.0));
        let target = f64::from(self.min_skirt_length);
        let mut count = self.skirt_loops.min(MAX_MIN_LENGTH_LOOPS);
        let mut accumulated = 0.0_f64;
        for i in 0..count {
            accumulated += self.ring_perimeter_mm(width, height, i) * e_per_mm;
        }
        while accumulated < target && count < MAX_MIN_LENGTH_LOOPS {
            accumulated += self.ring_perimeter_mm(width, height, count) * e_per_mm;
            count += 1;
        }
        count
    }

    /// Derives each layer-0 object's contour from its closed `OuterWall` loops.
    ///
    /// Loops are grouped by `PrintEntity.region_key.object_id` and unioned
    /// through the host clip service, which resolves contours and holes. An
    /// object with no outer-wall loop keeps an empty entry and records a
    /// diagnostic (DIV-2) instead of silently losing its brim.
    fn derive_layer0_contours(&self, first: &LayerSnapshot<'_>) -> Vec<ObjectContour> {
        let mut order: Vec<String> = Vec::new();
        let mut loops: HashMap<String, Vec<ExPolygon>> = HashMap::new();
        let mut widths: HashMap<String, Vec<f32>> = HashMap::new();

        for entity in first.entities {
            if matches!(entity.role, ExtrusionRole::Skirt | ExtrusionRole::Brim) {
                continue;
            }
            let object_id = entity.region_key.object_id.clone();
            if !loops.contains_key(&object_id) {
                order.push(object_id.clone());
                loops.insert(object_id.clone(), Vec::new());
                widths.insert(object_id.clone(), Vec::new());
            }
            if entity.role != ExtrusionRole::OuterWall {
                continue;
            }
            let points: Vec<(f32, f32)> = entity.path.points.iter().map(|p| (p.x, p.y)).collect();
            if let Some(poly) = geometry::closed_loop_to_ex_polygon(&points) {
                if let Some(slot) = loops.get_mut(&object_id) {
                    slot.push(poly);
                }
                if let Some(slot) = widths.get_mut(&object_id) {
                    slot.extend(entity.path.points.iter().map(|p| p.width));
                }
            }
        }

        let mut out = Vec::with_capacity(order.len());
        for object_id in order {
            let object_loops = loops.remove(&object_id).unwrap_or_default();
            let footprint = if object_loops.is_empty() {
                Vec::new()
            } else {
                geometry::union(object_loops)
            };
            if footprint.is_empty() {
                slicer_sdk::host::log_warn(&format!(
                    "skirt-brim: object '{object_id}' has no layer-0 outer-wall \
                     contour; no brim will be emitted for it"
                ));
            }
            let object_widths = widths.remove(&object_id).unwrap_or_default();
            let anchor_width =
                geometry::modal_non_zero_width(&object_widths).unwrap_or(self.line_width);
            out.push(ObjectContour {
                object_id,
                footprint,
                anchor_width,
            });
        }
        out
    }

    /// Outer ear annulus for one object (`Brim.cpp` `make_brim_ears_auto`
    /// called from `outer_inner_brim_area`'s outer auto-ear branch).
    ///
    /// Canonical offsets the slice contour by `brim_offset` (`brim_object_gap`)
    /// with round joins to form `innerExpoly`, detects ears on that
    /// gap-offset contour, selects its convex vertices against
    /// `angle_threshold = (180 - brim_ears_max_angle) * PI / 180`, builds one
    /// regular `POLY_SIDE_COUNT`-gon of radius `size_ear` per anchor, and
    /// subtracts the same gap-offset island so only the annulus outside the
    /// part survives. This module reconstructs the slice contour from the
    /// deposited outer-wall centerlines (packet 257a's DIV-1): 257a's band
    /// offset uses round joins, whose corner arcs turn by sub-threshold angles
    /// and would hide every sharp corner from detection at gap 0, so the ear
    /// pass rebuilds the same deposited outline with miter joins, preserving
    /// the original corner angles while staying anchored on the deposited
    /// outline (this packet's DIV-2). At gap 0 `geometry::offset` is the
    /// identity (sharp corners, matching canonical); above 0 the island is the
    /// same round-joined gap offset canonical detects on.
    fn outer_ear_area(
        &self,
        footprint: &[ExPolygon],
        anchor_width: f32,
        size_ear: f32,
        support_area: &[ExPolygon],
    ) -> Vec<ExPolygon> {
        let filled: Vec<ExPolygon> = footprint
            .iter()
            .map(|ex| ExPolygon {
                contour: ex.contour.clone(),
                holes: Vec::new(),
            })
            .collect();
        let contours = offset_miter(&filled, 0.5 * anchor_width);
        if contours.is_empty() {
            return Vec::new();
        }
        // The gap-offset object island `outer_inner_brim_area` subtracts from
        // every ear polygon: the contour offset outward by `brim_object_gap`
        // with round joins (the same offset expression 257a uses for its outer
        // band's inner boundary; `geometry::offset` is the identity at gap 0).
        let island = geometry::offset(
            &contours,
            self.brim_object_gap,
            OffsetJoinType::Round,
            geometry::BRIM_ARC_TOLERANCE_MM,
        );
        let mut ears: Vec<ExPolygon> = Vec::new();
        // Canonical `make_brim_ears_auto(innerExpoly, ...)` inspects the
        // gap-offset contour; at gap 0 `island` is the sharp contour above.
        for ex in &island {
            let ring: Vec<(f32, f32)> = ex.contour.points.iter().map(|p| p.to_mm()).collect();
            let decimated = decimate_contour(&ring, self.brim_ears_detection_length);
            for (ax, ay) in detect_ear_anchors(&decimated, self.ear_angle_threshold_rad, true) {
                ears.push(ear_polygon((ax, ay), size_ear));
            }
        }
        if ears.is_empty() {
            return Vec::new();
        }
        let mut area = slicer_sdk::host::clip_polygons(
            &ears,
            &island,
            slicer_sdk::host::ClipOperation::Difference,
        );
        if !support_area.is_empty() {
            area = slicer_sdk::host::clip_polygons(
                &area,
                support_area,
                slicer_sdk::host::ClipOperation::Difference,
            );
        }
        area
    }

    /// Inner ear annuli for one object (`Brim.cpp` `outer_inner_brim_area`'s
    /// inner auto-ear branch).
    ///
    /// Canonical reverses each slice hole to a CCW cavity polygon, shrinks it
    /// by `brim_object_gap` (default miter join), selects its *concave*
    /// vertices against the same threshold, clips the ear discs to the cavity,
    /// and removes the region deeper than `brim_width + brim_object_gap`.
    /// `brim_ears_outer_only` is fixed at canonical's default `false`
    /// (DIV-3), so inner ears are active for `brim_ears`.
    fn inner_ear_areas(
        &self,
        footprint: &[ExPolygon],
        anchor_width: f32,
        size_ear: f32,
        quantised_width: f32,
        support_area: &[ExPolygon],
    ) -> Vec<Vec<ExPolygon>> {
        let reconstructed = offset_miter(footprint, 0.5 * anchor_width);
        let mut areas = Vec::new();
        for ex in &reconstructed {
            for hole in &ex.holes {
                let mut cavity_ring = hole.clone();
                // ExPolygon holes are CW; canonical `polygons_reverse` turns
                // them into CCW cavity polygons before concave detection.
                cavity_ring.points.reverse();
                let cavity = [ExPolygon {
                    contour: cavity_ring,
                    holes: Vec::new(),
                }];
                let detection = offset_miter(&cavity, -self.brim_object_gap);
                if detection.is_empty() {
                    continue;
                }
                let mut ears: Vec<ExPolygon> = Vec::new();
                for detect_ex in &detection {
                    let ring: Vec<(f32, f32)> =
                        detect_ex.contour.points.iter().map(|p| p.to_mm()).collect();
                    let decimated = decimate_contour(&ring, self.brim_ears_detection_length);
                    for (ax, ay) in
                        detect_ear_anchors(&decimated, self.ear_angle_threshold_rad, false)
                    {
                        ears.push(ear_polygon((ax, ay), size_ear));
                    }
                }
                if ears.is_empty() {
                    continue;
                }
                let deep = offset_miter(&cavity, -(quantised_width + self.brim_object_gap));
                let mut area = if deep.is_empty() {
                    ears
                } else {
                    slicer_sdk::host::clip_polygons(
                        &ears,
                        &deep,
                        slicer_sdk::host::ClipOperation::Difference,
                    )
                };
                area = slicer_sdk::host::clip_polygons(
                    &area,
                    &cavity,
                    slicer_sdk::host::ClipOperation::Intersection,
                );
                if !support_area.is_empty() {
                    area = slicer_sdk::host::clip_polygons(
                        &area,
                        support_area,
                        slicer_sdk::host::ClipOperation::Difference,
                    );
                }
                if !area.is_empty() {
                    areas.push(area);
                }
            }
        }
        areas
    }

    /// Emits the concentric loops of a brim band (`tryExPolygonOffset`).
    ///
    /// The first line sits half a spacing inside the outer boundary; each
    /// successive pass steps one full spacing inward. Every pass emits both
    /// the outer and the hole boundary of the shrunken band, interleaving to a
    /// one-spacing line pitch.
    fn emit_band(
        &self,
        area: &[ExPolygon],
        region_key: &RegionKey,
        z: f32,
        spacing: f32,
        out: &mut Vec<GeneratedEntity>,
    ) {
        let mut depth = spacing * 0.5;
        loop {
            let band = geometry::offset(
                area,
                -depth,
                OffsetJoinType::Round,
                geometry::BRIM_ARC_TOLERANCE_MM,
            );
            if band.is_empty() {
                break;
            }
            for ex in &band {
                let mut polygons = Vec::with_capacity(1 + ex.holes.len());
                polygons.push(&ex.contour);
                polygons.extend(ex.holes.iter());
                for polygon in polygons {
                    let Some(path) =
                        self.contour_path(polygon, z, ExtrusionRole::Brim, self.line_width)
                    else {
                        continue;
                    };
                    out.push(GeneratedEntity {
                        layer_pos: 0,
                        path,
                        region_key: region_key.clone(),
                    });
                }
            }
            depth += spacing;
        }
    }

    /// Belt floor when belt mode is active and the tilt lies inside upstream's
    /// belt-brim window `[1°, 85°]` (`BeltBrim.hpp`: `BELT_BRIM_{MIN,MAX}_TILT_DEG`).
    fn belt_brim_floor(&self) -> Option<slicer_sdk::belt_floor::BeltFloor> {
        let bf = self.belt_floor?;
        let abs_shear = bf.context().floor.shear.abs();
        let min_shear = 1.0_f64.to_radians().tan();
        let max_shear = 85.0_f64.to_radians().tan();
        (abs_shear >= min_shear && abs_shear <= max_shear).then_some(bf)
    }

    /// Generates belt-adhesion brim strips along the first-layer belt-contact
    /// band of every layer where part geometry touches the belt.
    ///
    /// On a tilted belt, layer 0 lies inside the `frame_margin` below the part
    /// and every layer intersects the belt plane along `u = u_floor(z)`. Each
    /// belt-contacting island gets cross-belt brim strokes flanking it at
    /// `u = u_floor(z)` (so `z_bed == 0` in bed frame), trimmed clear of all
    /// part and support contact footprints on that layer.
    fn generate_belt_brim(
        &self,
        layers: &[LayerSnapshot<'_>],
        belt_floor: slicer_sdk::belt_floor::BeltFloor,
    ) -> Vec<GeneratedEntity> {
        if self.brim_width <= 0.0 {
            return Vec::new();
        }
        let spacing = self.flow_spacing();
        let quantised = ((self.brim_width / spacing) / 2.0).floor() * spacing * 2.0;
        let width = if quantised > 0.0 {
            quantised
        } else {
            self.brim_width
        };
        let from_axis = belt_floor.context().floor.from_axis;
        let gap = self.brim_object_gap.max(0.0);
        let mut out = Vec::new();

        for (layer_pos, layer) in layers.iter().enumerate() {
            if layer.entities.is_empty() {
                continue;
            }
            let layer_dz = if layer_pos > 0 {
                (layer.z - layers[layer_pos - 1].z).max(0.05)
            } else if self.first_layer_height > 0.0 {
                self.first_layer_height
            } else {
                0.2
            };
            let band_dz = (2.0 * layer_dz).max(0.4);

            // Gather outer-wall contours and support footprints on this layer.
            let mut wall_polys: Vec<ExPolygon> = Vec::new();
            let mut anchor_widths: Vec<f32> = Vec::new();
            let mut support_polys: Vec<ExPolygon> = Vec::new();
            for entity in layer.entities {
                match entity.role {
                    ExtrusionRole::OuterWall => {
                        let pts: Vec<(f32, f32)> =
                            entity.path.points.iter().map(|p| (p.x, p.y)).collect();
                        if let Some(poly) = geometry::closed_loop_to_ex_polygon(&pts) {
                            wall_polys.push(poly);
                            anchor_widths.extend(entity.path.points.iter().map(|p| p.width));
                        }
                    }
                    ExtrusionRole::SupportMaterial
                    | ExtrusionRole::SupportInterface
                    | ExtrusionRole::SupportBaseInterface => {
                        let pts: Vec<(f32, f32)> =
                            entity.path.points.iter().map(|p| (p.x, p.y)).collect();
                        support_polys.extend(geometry::polyline_strips(&pts, self.line_width));
                    }
                    _ => {}
                }
            }
            if wall_polys.is_empty() {
                continue;
            }
            let anchor_width =
                geometry::modal_non_zero_width(&anchor_widths).unwrap_or(self.line_width);
            let wall_contour = geometry::offset(
                &geometry::union(wall_polys),
                0.5 * anchor_width,
                OffsetJoinType::Round,
                geometry::BRIM_ARC_TOLERANCE_MM,
            );
            let contact_islands =
                belt_floor.clip_polygons_to_contact_band(&wall_contour, layer.z, band_dz);
            if contact_islands.is_empty() {
                continue;
            }

            let span_v = |poly: &ExPolygon| -> Option<(f32, f32)> {
                let mut lo = f32::INFINITY;
                let mut hi = f32::NEG_INFINITY;
                for pt in &poly.contour.points {
                    let (x, y) = pt.to_mm();
                    let v = if from_axis == 0 { y } else { x };
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
                (lo < hi).then_some((lo, hi))
            };

            let mut exclusions: Vec<(f32, f32)> = Vec::new();
            let mut candidates: Vec<(f32, f32)> = Vec::new();
            for island in &contact_islands {
                if let Some((lo, hi)) = span_v(island) {
                    exclusions.push((lo - gap, hi + gap));
                    candidates.push((lo - gap - width, lo - gap));
                    candidates.push((hi + gap, hi + gap + width));
                }
            }
            if !support_polys.is_empty() {
                let sup_band =
                    belt_floor.clip_polygons_to_contact_band(&support_polys, layer.z, band_dz);
                for sup in &sup_band {
                    if let Some((lo, hi)) = span_v(sup) {
                        exclusions.push((lo - gap, hi + gap));
                    }
                }
            }

            let segments = subtract_intervals(merge_intervals(candidates), &exclusions);
            let u_floor = belt_floor.u_floor_at_z(layer.z);
            let region_key = RegionKey {
                global_layer_index: layer.layer_index,
                object_id: "brim".to_string(),
                region_id: 0,
                variant_chain: Vec::new(),
            };
            for (v0, v1) in segments {
                if v1 - v0 < self.line_width * 0.5 {
                    continue;
                }
                let (x0, y0, x1, y1) = if from_axis == 0 {
                    (u_floor, v0, u_floor, v1)
                } else {
                    (v0, u_floor, v1, u_floor)
                };
                let path = ExtrusionPath3D {
                    points: vec![
                        Point3WithWidth {
                            x: x0,
                            y: y0,
                            z: layer.z,
                            width: spacing,
                            flow_factor: 1.0,
                            overhang_quartile: None,
                            dist_to_top_mm: 0.0,
                            overhang_distance_mm: None,
                        },
                        Point3WithWidth {
                            x: x1,
                            y: y1,
                            z: layer.z,
                            width: spacing,
                            flow_factor: 1.0,
                            overhang_quartile: None,
                            dist_to_top_mm: 0.0,
                            overhang_distance_mm: None,
                        },
                    ],
                    role: ExtrusionRole::Brim,
                    speed_factor: 1.0,
                    tool_index: None,
                    order_lock: None,
                };
                out.push(GeneratedEntity {
                    layer_pos,
                    path,
                    region_key: region_key.clone(),
                });
            }
        }
        out
    }

    /// Canonical flow spacing: `width - height x (1 - pi/4)`
    /// (`Flow::rounded_rectangle_extrusion_spacing`, `Flow.cpp`).
    ///
    /// The brim's ring width is quantised in these units and the concentric
    /// lines step by one spacing, exactly as `make_brim` / `tryExPolygonOffset`
    /// do. Falls back to `line_width` when no first-layer height is readable,
    /// and never returns less than half the line width (a spacing below that is
    /// a degenerate flow).
    fn flow_spacing(&self) -> f32 {
        let spacing =
            self.line_width - self.first_layer_height * (1.0 - std::f32::consts::FRAC_PI_4);
        if spacing.is_finite() && spacing > self.line_width * 0.5 {
            spacing.max(1e-4)
        } else {
            self.line_width.max(1e-4)
        }
    }

    /// Radius of the morphological closing used to turn support beads into
    /// their island footprint, in mm.
    ///
    /// Canonical clips the brim against the support *slice contour*; the IR
    /// carries bead centerlines only, so the beads are closed by a radius that
    /// bridges the inter-bead gap. `2.5 x line_width` (1.0 mm at the matched
    /// job) is the declared approximation; it is a parity tolerance, not a
    /// physical constant.
    fn support_area_closing_mm(&self) -> f32 {
        self.line_width * 2.5
    }

    /// Builds a closed extrusion loop from a polygon contour.
    fn contour_path(
        &self,
        contour: &slicer_ir::Polygon,
        z: f32,
        role: ExtrusionRole,
        width: f32,
    ) -> Option<ExtrusionPath3D> {
        if contour.points.len() < 3 {
            return None;
        }
        let mk = |x: f32, y: f32| Point3WithWidth {
            x,
            y,
            z,
            width,
            flow_factor: 1.0,
            overhang_quartile: None,
            dist_to_top_mm: 0.0,
            overhang_distance_mm: None,
        };
        let mut points: Vec<Point3WithWidth> = contour
            .points
            .iter()
            .map(|p| {
                let (x, y) = p.to_mm();
                mk(x, y)
            })
            .collect();
        points.push(points[0]);
        Some(ExtrusionPath3D {
            points,
            role,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        })
    }

    /// Whether the module is enabled.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Number of skirt loops.
    pub fn skirt_loops(&self) -> u32 {
        self.skirt_loops
    }

    /// Skirt distance from print in mm.
    pub fn skirt_distance(&self) -> f32 {
        self.skirt_distance
    }

    /// Number of layers to apply skirt to.
    pub fn skirt_height(&self) -> u32 {
        self.skirt_height
    }

    /// Brim width in mm (0 = disabled).
    pub fn brim_width(&self) -> f32 {
        self.brim_width
    }

    /// Gap between the object outline and the brim in mm.
    pub fn brim_object_gap(&self) -> f32 {
        self.brim_object_gap
    }

    /// Canonical `brim_type` spelling.
    pub fn brim_type(&self) -> &'static str {
        self.brim_type.as_str()
    }

    /// Canonical ear turning-angle threshold in radians (derived from
    /// `brim_ears_max_angle`).
    pub fn ear_angle_threshold_rad(&self) -> f32 {
        self.ear_angle_threshold_rad
    }

    /// `brim_ears_detection_length` in mm (`0` disables decimation).
    pub fn brim_ears_detection_length(&self) -> f32 {
        self.brim_ears_detection_length
    }

    /// Minimum skirt filament length in mm (0 = disabled).
    pub fn min_skirt_length(&self) -> f32 {
        self.min_skirt_length
    }

    /// Line width in mm.
    pub fn line_width(&self) -> f32 {
        self.line_width
    }

    /// Skirt grouping mode: `"combined"` or `"perobject"`.
    pub fn skirt_type(&self) -> &'static str {
        match self.skirt_type {
            SkirtType::Combined => "combined",
            SkirtType::PerObject => "perobject",
        }
    }

    /// Start-corner angle in degrees for the first-layer innermost loop.
    pub fn skirt_start_angle(&self) -> f32 {
        self.skirt_start_angle
    }

    /// Whether `draft_shield = "enabled"` spans every layer.
    pub fn draft_shield_enabled(&self) -> bool {
        self.draft_shield_enabled
    }

    /// Whether upper layers emit only the innermost skirt ring.
    pub fn single_loop_draft_shield(&self) -> bool {
        self.single_loop_draft_shield
    }

    /// Layer height in mm used by the extruded-length flow model.
    pub fn layer_height(&self) -> f32 {
        self.layer_height
    }

    /// Filament diameter in mm used by the extruded-length flow model.
    pub fn filament_diameter(&self) -> f32 {
        self.filament_diameter
    }
}

// `from_config` delegates to `from_config`; `run_finalization` is
// implemented via `LayerCollectionView` + `FinalizationOutputBuilder`
// (packet 16, TASK-142).
#[slicer_module]
impl FinalizationModule for SkirtBrim {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        Self::from_config(config)
    }

    fn run_finalization(
        &self,
        layers: &[LayerCollectionView],
        output: &mut FinalizationOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if !self.enabled || layers.is_empty() {
            return Ok(());
        }
        let mut needed_layers = 0usize;
        if self.brim_width > 0.0 {
            needed_layers = needed_layers.max(1);
        }
        if self.skirt_loops > 0 {
            if self.draft_shield_enabled {
                needed_layers = needed_layers.max(layers.len());
            } else if self.skirt_height > 0 {
                needed_layers = needed_layers.max(self.skirt_height as usize);
            }
        }
        if self.belt_brim_floor().is_some() && self.brim_width > 0.0 {
            needed_layers = layers.len();
        }
        if needed_layers == 0 {
            return Ok(());
        }
        let needed_layers = needed_layers.min(layers.len());

        let snapshots: Vec<LayerSnapshot<'_>> = layers
            .iter()
            .take(needed_layers)
            .map(|view| LayerSnapshot {
                layer_index: view.layer_index(),
                z: view.z(),
                entities: view.ordered_entities(),
            })
            .collect();

        // Resolve per-object `brim_type` from the host's per-region config
        // views (ADR-0081), falling back to the module-wide value when a
        // region has no view or no statement.
        let mut object_brim_types: HashMap<String, BrimType> = HashMap::new();
        if self.brim_width > 0.0 {
            if let Some(first) = snapshots.first() {
                for entity in first.entities {
                    if matches!(entity.role, ExtrusionRole::Skirt | ExtrusionRole::Brim) {
                        continue;
                    }
                    let object_id = &entity.region_key.object_id;
                    if object_brim_types.contains_key(object_id) {
                        continue;
                    }
                    let Some(region_config) = output.config_for_region(&entity.region_key) else {
                        continue;
                    };
                    let Some(raw) = region_config.get_string("brim_type") else {
                        continue;
                    };
                    let parsed = BrimType::parse(raw).map_err(|error| {
                        ModuleError::fatal(
                            error.code,
                            format!("skirt-brim: object '{object_id}': {}", error.message),
                        )
                    })?;
                    object_brim_types.insert(object_id.clone(), parsed);
                }
            }
        }

        let generated = if object_brim_types.is_empty() {
            self.generate(&snapshots)
        } else {
            self.generate_with_object_types(&snapshots, &object_brim_types)
        };
        for entity in generated {
            let Some(view) = layers.get(entity.layer_pos) else {
                continue;
            };
            // Skirt/brim print with the base tool (T0); region_id stays a pure
            // identity and is never read as the tool (D-125 invariant).
            let tool_index = 0u32;
            output
                .push_entity_to_layer(
                    view.layer_index(),
                    entity.path,
                    tool_index,
                    entity.region_key,
                )
                .map_err(|e| ModuleError::fatal(1, e))?;
        }

        Ok(())
    }
}

#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;

/// Canonical `POLY_SIDE_COUNT` (`libslic3r.h`): the ear "circle" is a regular
/// 24-gon at radius `size_ear` (`Brim.cpp` `make_brim_ears_auto`).
const POLY_SIDE_COUNT: usize = 24;

/// Offsets polygon rings with miter joins at OrcaSlicer's default 3.0 miter
/// limit (`ClipperUtils.hpp` `DefaultMiterLimit`), preserving original corner
/// angles for the ear anchor contour.
fn offset_miter(polys: &[ExPolygon], delta_mm: f32) -> Vec<ExPolygon> {
    if polys.is_empty() || !delta_mm.is_finite() || delta_mm.abs() < 1e-4 {
        return polys.to_vec();
    }
    slicer_sdk::host::offset_polygons_with_miter_limit(
        polys,
        delta_mm,
        OffsetJoinType::Miter,
        geometry::BRIM_ARC_TOLERANCE_MM,
        3.0,
    )
}

/// Douglas-Peucker simplification of a closed contour ring in millimetres,
/// mirroring canonical `MultiPoint::_douglas_peucker` (`MultiPoint.cpp`) as
/// called by `make_brim_ears_auto` (`Brim.cpp`).
///
/// Two guards are explicit (DIV-1):
/// - `tolerance_mm <= 0.0` returns the input untouched: canonical's documented
///   disable (`brim_ears_detection_length = 0`), never "decimate at zero".
/// - A result with fewer than four distinct points is discarded in favour of
///   the input: canonical installs the decimated ring only when the closed
///   point list has more than four entries (at least four distinct vertices).
///
/// Distances are clamped point-to-segment distances and the split test is
/// strict (`max_dist_sq > tolerance_sq`), matching canonical.
fn decimate_contour(points: &[(f32, f32)], tolerance_mm: f32) -> Vec<(f32, f32)> {
    if points.len() < 4 || !tolerance_mm.is_finite() || tolerance_mm <= 0.0 {
        return points.to_vec();
    }
    let mut closed: Vec<(f64, f64)> = points
        .iter()
        .map(|&(x, y)| (f64::from(x), f64::from(y)))
        .collect();
    let first = closed[0];
    closed.push(first);
    let last = closed.len() - 1;
    let tolerance_sq = f64::from(tolerance_mm) * f64::from(tolerance_mm);
    let mut keep = vec![false; closed.len()];
    keep[0] = true;
    keep[last] = true;
    let mut stack: Vec<(usize, usize)> = vec![(0, last)];
    while let Some((anchor, floater)) = stack.pop() {
        if floater <= anchor + 1 {
            continue;
        }
        let a = closed[anchor];
        let b = closed[floater];
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let seg_len_sq = dx * dx + dy * dy;
        let mut best_index = anchor;
        let mut best_dist_sq = -1.0_f64;
        for (offset, &p) in closed[anchor + 1..floater].iter().enumerate() {
            let px = p.0 - a.0;
            let py = p.1 - a.1;
            let dist_sq = if seg_len_sq <= f64::EPSILON {
                px * px + py * py
            } else {
                let t = ((px * dx + py * dy) / seg_len_sq).clamp(0.0, 1.0);
                let ex = px - t * dx;
                let ey = py - t * dy;
                ex * ex + ey * ey
            };
            if dist_sq > best_dist_sq {
                best_dist_sq = dist_sq;
                best_index = anchor + 1 + offset;
            }
        }
        if best_dist_sq > tolerance_sq {
            keep[best_index] = true;
            stack.push((anchor, best_index));
            stack.push((best_index, floater));
        }
    }
    let mut simplified: Vec<(f32, f32)> = closed
        .iter()
        .zip(keep)
        .filter_map(|(&(x, y), kept)| kept.then_some((x as f32, y as f32)))
        .collect();
    // Drop the duplicated closing vertex (always kept as `last`).
    simplified.pop();
    if simplified.len() < 4 {
        return points.to_vec();
    }
    simplified
}

/// Canonical `Polygon::convex_points` / `Polygon::concave_points`
/// (`Polygon.cpp`) for a CCW contour ring in millimetres.
///
/// `angle_threshold_rad` is the turning-angle threshold from
/// `make_brim_ears_auto`; a vertex qualifies when its turn from incoming to
/// outgoing edge direction is strictly greater than the threshold (equivalently
/// the interior angle is strictly below `brim_ears_max_angle`). `convex`
/// selects left turns (`cross > 0`, `convex_points`); `false` selects right
/// turns (`cross < 0`, `concave_points`). At or below canonical's `EPSILON`
/// (1e-4) the angle test is skipped, leaving the turn-direction filter alone.
fn detect_ear_anchors(
    contour: &[(f32, f32)],
    angle_threshold_rad: f32,
    convex: bool,
) -> Vec<(f32, f32)> {
    let n = contour.len();
    if n < 3 {
        return Vec::new();
    }
    let threshold = f64::from(angle_threshold_rad);
    let angle_test = threshold > 1e-4;
    // `std::nextafter(angle_threshold, +INFINITY)` makes an exact-threshold
    // vertex fail the strict `dot < cos(threshold)` comparison.
    let cos_threshold = threshold.next_up().cos();
    let mut anchors = Vec::with_capacity(n);
    for index in 0..n {
        let prev = contour[(index + n - 1) % n];
        let curr = contour[index];
        let next = contour[(index + 1) % n];
        let v1 = (
            f64::from(curr.0) - f64::from(prev.0),
            f64::from(curr.1) - f64::from(prev.1),
        );
        let v2 = (
            f64::from(next.0) - f64::from(curr.0),
            f64::from(next.1) - f64::from(curr.1),
        );
        let cross = v1.0 * v2.1 - v1.1 * v2.0;
        if convex {
            if !(cross > 0.0) {
                continue;
            }
        } else if !(cross < 0.0) {
            continue;
        }
        if angle_test {
            let len1 = (v1.0 * v1.0 + v1.1 * v1.1).sqrt();
            let len2 = (v2.0 * v2.0 + v2.1 * v2.1).sqrt();
            if len1 <= 0.0 || len2 <= 0.0 {
                continue;
            }
            let dot = (v1.0 * v2.0 + v1.1 * v2.1) / (len1 * len2);
            if !(dot < cos_threshold) {
                continue;
            }
        }
        anchors.push(curr);
    }
    anchors
}

/// One canonical brim ear: a regular [`POLY_SIDE_COUNT`]-gon of radius
/// `size_ear` centred on `center`, vertices at `angle = 2*PI*i /
/// POLY_SIDE_COUNT` with no rotation offset (`Brim.cpp` `make_brim_ears_auto`).
fn ear_polygon(center: (f32, f32), size_ear: f32) -> ExPolygon {
    let mut points = Vec::with_capacity(POLY_SIDE_COUNT);
    for i in 0..POLY_SIDE_COUNT {
        let angle = 2.0 * std::f64::consts::PI * (i as f64) / (POLY_SIDE_COUNT as f64);
        let x = f64::from(center.0) + f64::from(size_ear) * angle.cos();
        let y = f64::from(center.1) + f64::from(size_ear) * angle.sin();
        points.push(slicer_ir::Point2::from_mm(x as f32, y as f32));
    }
    ExPolygon {
        contour: slicer_ir::Polygon { points },
        holes: Vec::new(),
    }
}

/// Rotate a closed-loop polygon's distinct vertices so the loop begins at the
/// vertex nearest `bbox_center + r·(cos θ, sin θ)`, where `r` is the half
/// diagonal of the loop's own bounding box.
///
/// This is the rect/hull-loop port of canonical `Skirt::find_start_point`
/// (`GCode.cpp`): the caller re-closes the rotated loop through
/// `contour_path`, so the point count and closure are preserved.
fn rotate_rect_start(points: &[(f32, f32)], angle_deg: f32) -> Vec<(f32, f32)> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let Some(bbox) = BBox2D::from_points(points) else {
        return points.to_vec();
    };
    let center_x = 0.5 * (bbox.x_min + bbox.x_max);
    let center_y = 0.5 * (bbox.y_min + bbox.y_max);
    let half_diagonal =
        0.5 * ((bbox.x_max - bbox.x_min).powi(2) + (bbox.y_max - bbox.y_min).powi(2)).sqrt();
    let radians = angle_deg.to_radians();
    let target_x = center_x + half_diagonal * radians.cos();
    let target_y = center_y + half_diagonal * radians.sin();
    let mut best_index = 0usize;
    let mut best_distance = f32::INFINITY;
    for (index, &(x, y)) in points.iter().enumerate() {
        let dx = x - target_x;
        let dy = y - target_y;
        let distance = dx * dx + dy * dy;
        if distance < best_distance {
            best_distance = distance;
            best_index = index;
        }
    }
    let mut rotated = Vec::with_capacity(points.len());
    rotated.extend_from_slice(&points[best_index..]);
    rotated.extend_from_slice(&points[..best_index]);
    rotated
}

/// Merge overlapping or touching 1D intervals `[lo, hi]`.
fn merge_intervals(mut intervals: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    intervals.retain(|&(a, b)| a.is_finite() && b.is_finite() && b > a);
    intervals.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut merged: Vec<(f32, f32)> = Vec::with_capacity(intervals.len());
    for (lo, hi) in intervals {
        if let Some(last) = merged.last_mut() {
            if lo <= last.1 + 1e-4 {
                last.1 = last.1.max(hi);
                continue;
            }
        }
        merged.push((lo, hi));
    }
    merged
}

/// Subtract exclusion intervals from a sorted, non-overlapping interval list.
fn subtract_intervals(base: Vec<(f32, f32)>, exclusions: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut current = base;
    for &(ex_lo, ex_hi) in exclusions {
        if ex_hi <= ex_lo {
            continue;
        }
        let mut next = Vec::with_capacity(current.len());
        for (lo, hi) in current {
            if hi <= ex_lo || lo >= ex_hi {
                next.push((lo, hi));
            } else {
                if lo < ex_lo {
                    next.push((lo, ex_lo));
                }
                if hi > ex_hi {
                    next.push((ex_hi, hi));
                }
            }
        }
        current = next;
    }
    current
}

#[cfg(test)]
mod contour_derivation_tests {
    use super::*;
    use slicer_ir::{ConfigValue, LayerCollectionIR, Point3WithWidth};
    use slicer_sdk::test_prelude::{print_entity, LayerCollectionFixtureBuilder};
    use std::collections::HashMap;

    fn square_entity(entity_id: u64, region_id: u64, half: f32, clockwise: bool) -> PrintEntity {
        let mut pts = vec![
            (20.0 - half, 20.0 - half),
            (20.0 + half, 20.0 - half),
            (20.0 + half, 20.0 + half),
            (20.0 - half, 20.0 + half),
        ];
        if clockwise {
            pts.reverse();
        }
        let points = pts
            .into_iter()
            .map(|(x, y)| Point3WithWidth {
                x,
                y,
                z: 0.2,
                width: 0.4,
                ..Default::default()
            })
            .collect();
        print_entity(
            entity_id,
            ExtrusionRole::OuterWall,
            points,
            RegionKey {
                global_layer_index: 0,
                object_id: "holed".to_string(),
                region_id,
                variant_chain: Vec::new(),
            },
            0,
        )
    }

    #[test]
    fn derive_layer0_contours_returns_one_expolygon_with_one_hole() {
        let config = ConfigView::from_map(HashMap::from([
            ("skirt_brim_enabled".to_string(), ConfigValue::Bool(true)),
            ("skirt_loops".to_string(), ConfigValue::Int(0)),
            ("skirt_distance".to_string(), ConfigValue::Float(3.0)),
            ("skirt_height".to_string(), ConfigValue::Int(1)),
            ("brim_width".to_string(), ConfigValue::Float(2.0)),
            ("brim_object_gap".to_string(), ConfigValue::Float(0.0)),
            (
                "brim_type".to_string(),
                ConfigValue::String("auto_brim".to_string()),
            ),
            ("brim_ears_max_angle".to_string(), ConfigValue::Float(125.0)),
            (
                "brim_ears_detection_length".to_string(),
                ConfigValue::Float(1.0),
            ),
            ("min_skirt_length".to_string(), ConfigValue::Float(0.0)),
            ("line_width".to_string(), ConfigValue::Float(0.4)),
        ]));
        let module = SkirtBrim::from_config(&config).expect("config valid");
        let layer: LayerCollectionIR = LayerCollectionFixtureBuilder::new()
            .global_layer_index(0)
            .z(0.2)
            .add_entity(square_entity(1, 1, 10.0, false))
            .add_entity(square_entity(2, 2, 3.0, true))
            .build();
        let snapshot = LayerSnapshot {
            layer_index: 0,
            z: 0.2,
            entities: &layer.ordered_entities,
        };
        let derived = module.derive_layer0_contours(&snapshot);
        assert_eq!(derived.len(), 1);
        assert_eq!(derived[0].object_id, "holed");
        assert_eq!(derived[0].footprint.len(), 1);
        assert_eq!(derived[0].footprint[0].holes.len(), 1);
        assert!(
            derived[0].footprint[0].contour.points.len() >= 4,
            "outer contour must survive the union"
        );
        assert!(
            derived[0].footprint[0].holes[0].points.len() >= 4,
            "inner hole must survive the union"
        );
    }
}

#[cfg(test)]
mod ear_helper_tests {
    use super::*;

    #[test]
    fn decimate_contour_zero_tolerance_returns_input_untouched() {
        let contour = [
            (0.0, 0.0),
            (5.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
        ];
        assert_eq!(decimate_contour(&contour, 0.0), contour.to_vec());
        assert_eq!(decimate_contour(&contour, -1.0), contour.to_vec());
    }

    #[test]
    fn decimate_contour_keeps_input_when_result_would_fall_below_four_points() {
        let contour = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let result = decimate_contour(&contour, 1000.0);
        assert_eq!(result, contour.to_vec());
    }

    #[test]
    fn decimate_contour_collapses_shallow_bumps_above_four_points() {
        let contour = [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (5.0, 9.5),
            (0.0, 10.0),
        ];
        let result = decimate_contour(&contour, 1.0);
        assert_eq!(
            result,
            vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
        );
    }
}
