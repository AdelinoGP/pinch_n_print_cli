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
        if !self.enabled || layers.is_empty() {
            return Vec::new();
        }

        if let Some(belt_floor) = self.belt_brim_floor() {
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

        // ---- Brim: contour-anchored concentric ring on layer 0 only --------
        let mut brim_points: Vec<(f32, f32)> = Vec::new();
        let mut brim_points_by_object: HashMap<String, Vec<(f32, f32)>> = HashMap::new();
        if self.brim_width > 0.0 {
            let mut object_order: Vec<String> = Vec::new();
            let mut footprints: HashMap<String, Vec<ExPolygon>> = HashMap::new();
            // Per-object outer-wall point widths. Canonical `make_brim` anchors
            // on the *slice contour*; the IR carries the outer-wall
            // **centerline**, half a wall width inside it. The contour is
            // reconstructed by offsetting the filled footprint outward by half
            // the wall width (the fourth recorded parity exception, t140/t144).
            let mut anchor_widths: HashMap<String, Vec<f32>> = HashMap::new();
            let mut brim_region_key: Option<RegionKey> = None;

            for entity in first.entities {
                if matches!(entity.role, ExtrusionRole::Skirt | ExtrusionRole::Brim) {
                    continue;
                }
                if entity.role != ExtrusionRole::OuterWall {
                    continue;
                }
                let points: Vec<(f32, f32)> =
                    entity.path.points.iter().map(|p| (p.x, p.y)).collect();
                let Some(poly) = geometry::closed_loop_to_ex_polygon(&points) else {
                    continue;
                };
                let key = entity.region_key.object_id.clone();
                if !footprints.contains_key(&key) {
                    object_order.push(key.clone());
                    footprints.insert(key.clone(), Vec::new());
                }
                if let Some(slot) = footprints.get_mut(&key) {
                    slot.push(poly);
                }
                anchor_widths
                    .entry(key.clone())
                    .or_default()
                    .extend(entity.path.points.iter().map(|p| p.width));
                if brim_region_key.is_none() {
                    brim_region_key = Some(RegionKey {
                        global_layer_index: first.layer_index,
                        // Brim is a distinct `ExtrusionRole::Brim` (packet-?, R1):
                        // the `__brim__` object_id marker is dropped, the role is the
                        // single source of truth for g-code labeling and host routing.
                        object_id: "brim".to_string(),
                        region_id: 0,
                        variant_chain: Vec::new(),
                    });
                }
            }

            // `make_brim`: brim_width is quantised to an even number of
            // extrusion spacings (`floor(brim_width / spacing / 2) * spacing * 2`)
            // so the ring closes on a whole number of lines.
            let quantised = ((self.brim_width / spacing) / 2.0).floor() * spacing * 2.0;
            let region_key = brim_region_key.unwrap_or(RegionKey {
                global_layer_index: first.layer_index,
                object_id: "brim".to_string(),
                region_id: 0,
                variant_chain: Vec::new(),
            });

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

                for object_id in object_order {
                    let loops = footprints.remove(&object_id).unwrap_or_default();
                    let footprint = geometry::union(loops);
                    if footprint.is_empty() {
                        continue;
                    }
                    // Canonical `outer_only` brims the *filled* outline: it
                    // offsets `ex_poly.contour` alone, so the object's own
                    // holes are filled and the ring never grows into them
                    // (`has_inner_brim` is false for this type).
                    let filled: Vec<ExPolygon> = footprint
                        .iter()
                        .map(|ex| ExPolygon {
                            contour: ex.contour.clone(),
                            holes: Vec::new(),
                        })
                        .collect();
                    // Reconstruct the slice contour `make_brim` anchors on:
                    // the filled wall-centerline footprint grown by half the
                    // resolved outer-wall width. The uniform form (per-object
                    // modal width) is the t140-settled approximation on
                    // Arachne, whose wall width varies per point.
                    let anchor_width = anchor_widths
                        .get(&object_id)
                        .and_then(|widths| geometry::modal_non_zero_width(widths))
                        .unwrap_or(self.line_width);
                    let contour = geometry::offset(
                        &filled,
                        0.5 * anchor_width,
                        OffsetJoinType::Round,
                        geometry::BRIM_ARC_TOLERANCE_MM,
                    );
                    // Canonical `make_brim` builds the brim *area* (an annulus
                    // between the gap-offset outline and the width-offset
                    // outline), subtracts the no-brim areas, and only then
                    // fills it with concentric lines (`tryExPolygonOffset`).
                    // Filling the area — rather than clipping individual
                    // ring lines — is what carries a support notch inward
                    // through every successive line.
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
                    if area.is_empty() {
                        continue;
                    }

                    // The skirt hull's brim input is the **brim area's outer
                    // contour**, not the emitted beads' centreline: canonical
                    // `Print::_make_skirt` appends
                    // `m_objectBrimAreasByInstance[...]` `area.contour.points`
                    // (holes excluded) to the group's `occupied_points`, and
                    // `make_brim` fills that map with the brim areas after the
                    // no-brim subtraction. Folding the centreline instead sat
                    // half a flow spacing (0.1786 mm at the matched job) inside
                    // canonical's hull input (t146 measured it, t151 fixes it).
                    // The contour is already in hand here; it is never
                    // re-derived from the beads.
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

                    // `tryExPolygonOffset`: the first line sits half a spacing
                    // inside the outer boundary; each successive pass steps one
                    // full spacing inward. Every pass emits both the outer and
                    // the hole boundary of the shrunken annulus, interleaving
                    // to a one-spacing line pitch.
                    let mut depth = spacing * 0.5;
                    loop {
                        let band = geometry::offset(
                            &area,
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
                                let Some(path) = self.contour_path(
                                    polygon,
                                    first.z,
                                    ExtrusionRole::Brim,
                                    self.line_width,
                                ) else {
                                    continue;
                                };
                                brim_entities.push(GeneratedEntity {
                                    layer_pos: 0,
                                    path,
                                    region_key: region_key.clone(),
                                });
                            }
                        }
                        depth += spacing;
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

        for entity in self.generate(&snapshots) {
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
