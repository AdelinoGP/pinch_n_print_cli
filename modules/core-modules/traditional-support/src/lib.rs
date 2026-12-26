// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/SupportMaterial.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Per-layer rectilinear scan-line filler for Layer::Support
//!
//! Implements `LayerModule::run_support` for the `Layer::Support` stage.
//! Generates parallel scan-line fill patterns for support material areas
//! with per-layer 90-degree angle alternation.
//!
//! # Planned-polygon renderer
//!
//! This module is a narrow polygon scan-fill adapter. It consumes validated
//! structural plan entries for the `traditional` support family via the
//! anchored support events (`PaintRegionLayerView::support_plan_entries_for`)
//! and scan-fills only the planned body/interface polygons into attributed
//! `SupportIR`. It never reads `region.polygons()` or derives support
//! eligibility independently; eligibility is resolved upstream by the
//! `traditional-support-planner`.
//!
//! # Speed
//!
//! Support paths carry the neutral `speed_factor = 1.0`. The host emitter
//! resolves the absolute feedrate per role from the same raw keys
//! (`support_speed` for `SupportMaterial`, `support_interface_speed` for the
//! interface roles), so dividing by a module-private base here multiplied a
//! configured speed twice (wayfinder ticket 168, the ticket-134 contract).

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_ir::{ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point3WithWidth};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::config_predicates::required_percent_magnitude;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use slicer_sdk::LayerCollectionBuilder;

/// Canonical `#define SUPPORT_MATERIAL_MARGIN 1.5` (`Support/SupportCommon.cpp`):
/// the radial margin by which contact loops are clipped to the contact region.
const SUPPORT_MATERIAL_MARGIN_MM: f32 = 1.5;

/// Traditional support fill generator.
///
/// Produces parallel fill lines via scan-line polygon intersection
/// for support material areas, alternating direction by 90 degrees
/// on each layer.
pub struct TraditionalSupport {
    /// Whether support generation is enabled.
    enabled: bool,
    /// Canonical support base-pattern spacing in millimeters.
    base_pattern_spacing_mm: f32,
    /// Base support angle in degrees.
    base_angle: f32,
    /// Extrusion line width in millimeters.
    line_width: f32,
    /// Resolved interface flow ratio as a percentage.
    interface_flow_percent: f32,
    /// Configured top-interface line gap in millimeters (canonical
    /// `support_interface_spacing`). This is the *gap*, not the pitch: the
    /// printed pitch adds the interface flow spacing (see
    /// `interface_pitch_mm`).
    top_interface_spacing_mm: f32,
    /// Configured bottom-interface line gap in millimeters (canonical
    /// `support_bottom_interface_spacing`). Automatic values are expanded by
    /// the host before this guest sees config.
    bottom_interface_spacing_mm: f32,
    /// Canonical `support_params.support_style != smsGrid` — whether interface
    /// regularization runs the `closing` + `smooth_outward` branch of
    /// `generate_interface_layers`' `regularize` lambda, or the plain
    /// `union_safety_offset` branch.
    ///
    /// Resolved from `support_style` exactly as canonical `SupportParameters`
    /// resolves it for a **non-tree** `support_type`: any tree style is invalid
    /// here and falls back to `smsDefault`, and `smsDefault` for non-tree is
    /// `smsGrid`. So only an explicit `snug` smooths.
    smooth_supports: bool,
    /// Canonical `support_interface_loop_pattern`: when true, the top-interface
    /// contact layer is covered by scalloped contact loops and the scan fill is
    /// trimmed away from them (`LoopInterfaceProcessor::generate`,
    /// `Support/SupportCommon.cpp`).
    interface_loop_pattern: bool,
}

#[slicer_module]
impl LayerModule for TraditionalSupport {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Every key below is declared in `traditional-support.toml`, so the
        // registry seeds its default into every bound view and absence is a
        // contract violation. Required reads abort instead of silently
        // restoring a stale in-code literal (the pre-migration fallbacks).
        let enabled = config.require_bool("enable_support")?;

        let base_angle = config.require_float("support_angle")? as f32;

        let line_width = config.require_float("line_width")? as f32;

        // Required read (packet 06): `nozzle_diameter` is `float` in the
        // manifest with a seeded 0.4 default (matching the registry's
        // existing declarers), so absence is a contract violation, not a
        // fallback case.
        let nozzle_diameter = config.require_float("nozzle_diameter")?;
        // Canonical auto rule (`Flow::support_material_flow`, `Flow.cpp`): a
        // non-positive `support_line_width` falls back to `line_width`, and a
        // non-positive `line_width` (Orca's auto `0`) to the nozzle diameter.
        let line_width = match line_width {
            w if w > 0.0 => w,
            _ if nozzle_diameter > 0.0 => nozzle_diameter as f32,
            _ => 0.4,
        };
        let line_width = config
            .get_abs_value("support_line_width", nozzle_diameter)
            .or_else(|| config.get_int("support_line_width").map(|v| v as f64))
            .map(|width| {
                if width > 0.0 {
                    width as f32
                } else {
                    line_width
                }
            })
            .filter(|width| *width > 0.0)
            .unwrap_or(line_width);
        let base_pattern_spacing_mm = config.require_float("support_base_pattern_spacing")? as f32;
        // `support_interface_flow` is declared `percent`: the registry seeds
        // `ConfigValue::Percent(100.0)` and ingestion delivers authored values
        // as `Percent` too. The raw magnitude is what
        // `resolved_interface_flow_ratio` consumes (it is a ratio, not a
        // width), so there is no base to resolve against and no literal
        // fallback: a missing or mistyped value aborts.
        let interface_flow_percent = required_percent_magnitude(config, "support_interface_flow")?;

        let top_interface_spacing_mm = config.require_float("support_interface_spacing")? as f32;

        let bottom_interface_spacing_mm =
            config.require_float("support_bottom_interface_spacing")? as f32;

        // Canonical `SupportParameters` resolves `support_style` against
        // `support_type` first: a tree style on a non-tree object degrades to
        // `smsDefault`, and `smsDefault` for a non-tree object is `smsGrid`.
        // `smooth_supports` is then `support_style != smsGrid`, so within the
        // traditional family only an explicit `snug` regularizes.
        let smooth_supports = config
            .require_string("support_style")?
            .eq_ignore_ascii_case("snug");

        let interface_loop_pattern = config.require_bool("support_interface_loop_pattern")?;

        Ok(Self {
            enabled,
            base_pattern_spacing_mm,
            base_angle,
            line_width,
            interface_flow_percent,
            top_interface_spacing_mm,
            bottom_interface_spacing_mm,
            smooth_supports,
            interface_loop_pattern,
        })
    }

    fn run_support(
        &self,
        layer_index: u32,
        regions: &[SliceRegionView],
        paint: &PaintRegionLayerView,
        output: &mut SupportOutputBuilder,
        anchored_collection: &mut LayerCollectionBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if !self.enabled {
            return Ok(());
        }

        // Compute angle: base + 90 degree alternation per layer
        let layer_rotation = if layer_index.is_multiple_of(2) {
            0.0_f64
        } else {
            90.0_f64
        };
        let angle_deg = self.base_angle as f64 + layer_rotation;
        let angle_rad = angle_deg.to_radians();

        let cos_a = angle_rad.cos();
        let sin_a = angle_rad.sin();

        // Packet 02 step 5: off-grid paths from EVERY handled plan entry in
        // this dispatch accumulate here, in role-then-path order, so they can
        // be proposed as ONE anchored collection per dispatch (the builder
        // rejects a second proposal). `local_id` is the running position in
        // this vec, which keeps ids unique across entries for
        // `commit_ordered_event_collections`' physical-Z-then-local_id sort.
        let mut off_grid_entities: Vec<slicer_ir::AnchoredEntity> = Vec::new();

        for region in regions {
            let z = region.z();
            // Canonical `SupportParameters` derives the interface *pitch* as
            // `support_interface_spacing + interface_flow.spacing()`; the
            // config key is the gap between adjacent extrusions, not the
            // centre-to-centre distance. Using the key directly as the pitch
            // over-extruded every interface layer by roughly the ratio of the
            // two (0.4 vs 0.757 mm at a 0.4 mm width / 0.2 mm layer).
            let layer_height = if region.effective_layer_height() > 0.0 {
                region.effective_layer_height()
            } else {
                // Required read (packet 06): `layer_height` is `float`
                // (seeded default 0.2) in the manifest.
                _config.require_float("layer_height")? as f32
            };
            let (
                interface_width_mm,
                interface_flow_spacing_mm,
                body_pitch_mm,
                top_interface_pitch_mm,
                bottom_interface_pitch_mm,
            ) = self.pitches_mm(layer_height)?;
            let line_spacing = slicer_ir::mm_to_units(body_pitch_mm);
            let top_interface_line_spacing = slicer_ir::mm_to_units(top_interface_pitch_mm);
            let bottom_interface_line_spacing = slicer_ir::mm_to_units(bottom_interface_pitch_mm);

            // Structural support plans carry semantic regions, not printable
            // paths. The lookup is the exact full source identity (object,
            // source region and ordered variant chain), so a same-number
            // different-chain sibling cannot lend this region its entries.
            // A missing entry means this demand was declined; do not
            // resurrect it with a legacy filler.
            let planned_entries = paint.support_plan_entries_for(
                region.object_id().as_str(),
                *region.region_id(),
                region.variant_chain(),
            );

            if planned_entries.is_empty() {
                continue;
            }

            for entry in planned_entries.iter().filter(|entry| {
                entry.anchor_layer_index == layer_index && entry.decline_reason.is_none()
            }) {
                if entry.family_id != "traditional" {
                    return Err(ModuleError::non_fatal(
                        333,
                        format!(
                            "traditional support family-attribution mismatch: {}",
                            entry.family_id
                        ),
                    ));
                }
                if !entry.roles.iter().any(|role| !role.regions.is_empty()) {
                    return Err(ModuleError::non_fatal(
                        334,
                        "traditional support plan-required: no planned polygon",
                    ));
                }
                // Packet 239c Step 4: the plan entry DECLARES its own print
                // plane (`entry.anchor_z`, canonical units). On-grid entries
                // render at `region.z()` through the unchanged on-grid push
                // route; off-grid entries render at the declared plane and
                // leave as an anchored event collection through 239b's drain
                // (the `collection` parameter this `run_support` receives),
                // so `region.z()` can never misplace an off-grid row. The
                // single on-grid/off-grid discriminator is
                // `AnchoredGeometryContract::COORDINATE_TOLERANCE_UNITS`, the
                // same constant the planner used to derive the plane.
                let plan_z_units = slicer_ir::mm_to_units(z);
                let off_grid = entry.anchor_z.abs_diff(plan_z_units)
                    > slicer_ir::AnchoredGeometryContract::COORDINATE_TOLERANCE_UNITS as u64;
                let print_z_mm = if off_grid {
                    slicer_ir::units_to_mm(entry.anchor_z)
                } else {
                    z
                };

                output.begin_region(
                    region.object_id(),
                    *region.region_id(),
                    region.variant_chain(),
                );
                // F-37: canonical `generate_interface_layers` regularizes every
                // interface band (`closing` + `smooth_outward`) and subtracts
                // the result from the base area before anything is filled.
                // `None` means the entry carries no interface role, so the
                // planner's partition is rendered verbatim.
                let regularized = slicer_core::support_regularize::regularize_entry_roles(
                    &entry.roles,
                    interface_flow_spacing_mm,
                    top_interface_pitch_mm,
                    bottom_interface_pitch_mm,
                    self.smooth_supports,
                );
                let rendered: Vec<(slicer_ir::SupportPlanRole, Vec<ExPolygon>)> = regularized
                    .unwrap_or_else(|| {
                        entry
                            .roles
                            .iter()
                            .map(|r| (r.role, r.regions.clone()))
                            .collect()
                    });
                // Canonical `LoopInterfaceProcessor::generate` runs once per
                // support layer on `top_contact_layer` only, i.e. the topmost
                // support layer of a column. The planner marks every layer of
                // the `support_interface_top_layers` roof band `TopInterface`,
                // and stamps the highest support layer with the
                // `support-top-contact` capability that names the contact
                // layer for this renderer.
                let is_top_contact_layer = entry
                    .capabilities
                    .iter()
                    .any(|capability| capability == "support-top-contact");
                for (role, regions) in rendered.iter() {
                    let role = *role;
                    let spacing = match role {
                        slicer_ir::SupportPlanRole::SupportBody => line_spacing,
                        slicer_ir::SupportPlanRole::TopInterface => top_interface_line_spacing,
                        slicer_ir::SupportPlanRole::BaseInterface => top_interface_line_spacing,
                        slicer_ir::SupportPlanRole::BottomInterface => {
                            bottom_interface_line_spacing
                        }
                        slicer_ir::SupportPlanRole::RaftRelated => line_spacing,
                    };
                    // Canonical `LoopInterfaceProcessor::generate` at
                    // `n_contact_loops = 1`: only the top contact layer gets
                    // loops, and the interface scan fill is trimmed by the loop
                    // band. Off-grid anchored entries keep the plain fill (see
                    // packet `orca-feature-gaps_15` Deviations).
                    let loop_residual: Option<Vec<ExPolygon>> = if role
                        == slicer_ir::SupportPlanRole::TopInterface
                        && self.interface_loop_pattern
                        && !off_grid
                        && is_top_contact_layer
                    {
                        let contact = slicer_core::support_loops::contact_loops(
                            regions,
                            interface_width_mm,
                            SUPPORT_MATERIAL_MARGIN_MM,
                        );
                        for loop_points in &contact.loops {
                            let path = ExtrusionPath3D {
                                points: loop_points
                                    .iter()
                                    .map(|point| Point3WithWidth {
                                        x: slicer_ir::units_to_mm(point.x),
                                        y: slicer_ir::units_to_mm(point.y),
                                        z: print_z_mm,
                                        width: interface_width_mm,
                                        flow_factor: 1.0,
                                        overhang_quartile: None,
                                        dist_to_top_mm: 0.0,
                                        overhang_distance_mm: None,
                                    })
                                    .collect(),
                                role: ExtrusionRole::SupportInterface,
                                speed_factor: 1.0,
                                tool_index: None,
                                order_lock: None,
                            };
                            let _ = output.push_interface_path(path, true);
                        }
                        Some(contact.residual)
                    } else {
                        None
                    };
                    let fill_regions = loop_residual.as_deref().unwrap_or(regions);
                    for expoly in fill_regions.iter() {
                        let _ = expoly;
                        let interface = matches!(
                            role,
                            slicer_ir::SupportPlanRole::TopInterface
                                | slicer_ir::SupportPlanRole::BaseInterface
                                | slicer_ir::SupportPlanRole::BottomInterface
                        );
                        let path_role = match role {
                            // The extrusion role must be stamped here, not
                            // left as `SupportMaterial`: `;TYPE:Support
                            // interface` and `support_interface_speed` are
                            // both selected from `ExtrusionRole` in
                            // `crates/slicer-gcode/src/emit.rs`, so an
                            // interface path that keeps the body role is
                            // emitted and fed as plain support.
                            slicer_ir::SupportPlanRole::SupportBody => {
                                ExtrusionRole::SupportMaterial
                            }
                            slicer_ir::SupportPlanRole::TopInterface => {
                                ExtrusionRole::SupportInterface
                            }
                            slicer_ir::SupportPlanRole::BaseInterface => {
                                ExtrusionRole::SupportBaseInterface
                            }
                            slicer_ir::SupportPlanRole::BottomInterface => {
                                ExtrusionRole::SupportInterface
                            }
                            slicer_ir::SupportPlanRole::RaftRelated => {
                                ExtrusionRole::SupportMaterial
                            }
                        };
                        let paths = self.fill_expolygon(
                            expoly,
                            spacing,
                            cos_a,
                            sin_a,
                            print_z_mm,
                            1.0,
                            interface,
                            if interface {
                                interface_width_mm
                            } else {
                                self.line_width
                            },
                        );
                        // Packet 239c Step 4: the off-grid branch carries its
                        // paths as ordered anchored events (declared plane =
                        // `entry.anchor_z`, mm points) with the plan entry's
                        // identity retained in the provenance; the on-grid
                        // route below is byte-identical to pre-239c.
                        if off_grid {
                            for mut path in paths {
                                path.role = path_role.clone();
                                off_grid_entities.push(slicer_ir::AnchoredEntity {
                                    local_id: off_grid_entities.len() as u64,
                                    anchor_global_layer_index: entry.anchor_layer_index,
                                    geometry: slicer_ir::AnchoredGeometryContract::Planar {
                                        z: entry.anchor_z,
                                    },
                                    input_capabilities: vec!["support.plan".to_string()],
                                    output_capabilities: vec!["extrusion.paths".to_string()],
                                    provenance: slicer_ir::AnchoredEntityProvenance {
                                        requesting_feature: "support-stage".to_string(),
                                        source_plan_entry: format!(
                                            "{}:{}:{}",
                                            entry.object_id,
                                            entry.region_id,
                                            entry.body_ids.first().cloned().unwrap_or_default()
                                        ),
                                    },
                                    path_points: path
                                        .points
                                        .iter()
                                        .map(|point| slicer_ir::Point3WithWidth {
                                            z: slicer_ir::units_to_mm(entry.anchor_z),
                                            ..*point
                                        })
                                        .collect(),
                                    role: path.role.clone(),
                                });
                            }
                            continue;
                        }
                        for mut path in paths {
                            match role {
                                slicer_ir::SupportPlanRole::SupportBody => {
                                    let _ = output.push_support_path(path);
                                }
                                slicer_ir::SupportPlanRole::TopInterface => {
                                    path.role = ExtrusionRole::SupportInterface;
                                    let _ = output.push_interface_path(path, true);
                                }
                                slicer_ir::SupportPlanRole::BaseInterface => {
                                    path.role = ExtrusionRole::SupportBaseInterface;
                                    let _ = output.push_base_interface_path(path, true);
                                }
                                slicer_ir::SupportPlanRole::BottomInterface => {
                                    path.role = ExtrusionRole::SupportInterface;
                                    let _ = output.push_interface_path(path, false);
                                }
                                slicer_ir::SupportPlanRole::RaftRelated => {}
                            }
                        }
                    }
                }
            }
        }

        // Packet 239c Step 4 + packet 02 step 5: propose the whole dispatch's
        // off-grid batch as ONE atomic anchored collection through 239b's
        // drain, after every region and entry has accumulated into
        // `off_grid_entities`. The declared plane stays per entity
        // (`entry.anchor_z`); the collection anchor is `layer_index` — every
        // handled entry already satisfies `entry.anchor_layer_index ==
        // layer_index`, which is what the plan-entry filter above guarantees.
        // The builder rejects a second proposal, so this must stay the only
        // call in the dispatch; the `non_fatal(336)` mapping remains the
        // contract defence.
        if !off_grid_entities.is_empty() {
            anchored_collection
                .set_anchored_event_collection(slicer_ir::OrderedEventCollection {
                    anchor_global_layer_index: layer_index,
                    events: off_grid_entities,
                    runtime_hooks: slicer_ir::AnchoredEventRuntimeHooks::default(),
                })
                .map_err(|e| ModuleError::non_fatal(336, e))?;
        }

        Ok(())
    }
}

impl TraditionalSupport {
    /// Return `(interface width, interface flow spacing, body pitch, top pitch, bottom pitch)`
    /// from the shared canonical support-flow derivation.
    fn pitches_mm(&self, layer_height_mm: f32) -> Result<(f32, f32, f32, f32, f32), ModuleError> {
        let slicer_core::support_regularize::SupportPitches {
            interface_width_mm,
            interface_flow_spacing_mm,
            body_pitch_mm,
            top_pitch_mm,
            bottom_pitch_mm,
        } = slicer_core::support_regularize::support_pitches_mm(
            self.line_width,
            self.interface_flow_percent,
            self.base_pattern_spacing_mm,
            self.top_interface_spacing_mm,
            self.bottom_interface_spacing_mm,
            layer_height_mm,
        )
        .map_err(|error| ModuleError::non_fatal(333, error.to_string()))?;
        Ok((
            interface_width_mm,
            interface_flow_spacing_mm,
            body_pitch_mm,
            top_pitch_mm,
            bottom_pitch_mm,
        ))
    }

    /// Generate fill lines for a single ExPolygon.
    fn fill_expolygon(
        &self,
        expoly: &ExPolygon,
        line_spacing: i64,
        cos_a: f64,
        sin_a: f64,
        z: f32,
        speed_factor: f32,
        interface: bool,
        path_width: f32,
    ) -> Vec<ExtrusionPath3D> {
        // Collect all edges (contour + holes)
        let mut edges: Vec<(i64, i64, i64, i64)> = Vec::new();
        collect_edges(&expoly.contour.points, &mut edges);
        for hole in &expoly.holes {
            collect_edges(&hole.points, &mut edges);
        }

        // Compute the unrotated bounding-box centre and rotate around it.
        let (mut min_x, mut max_x) = (i64::MAX, i64::MIN);
        let (mut min_y, mut max_y) = (i64::MAX, i64::MIN);
        for &(x1, y1, x2, y2) in &edges {
            min_x = min_x.min(x1).min(x2);
            max_x = max_x.max(x1).max(x2);
            min_y = min_y.min(y1).min(y2);
            max_y = max_y.max(y1).max(y2);
        }
        if min_x >= max_x || min_y >= max_y || line_spacing <= 0 {
            return Vec::new();
        }
        let refpt_x = min_x + (max_x - min_x) / 2;
        let refpt_y = min_y + (max_y - min_y) / 2;

        let rotated_edges: Vec<(i64, i64, i64, i64)> = edges
            .iter()
            .map(|&(x1, y1, x2, y2)| {
                let (rx1, ry1) = rotate_point(x1 - refpt_x, y1 - refpt_y, cos_a, -sin_a);
                let (rx2, ry2) = rotate_point(x2 - refpt_x, y2 - refpt_y, cos_a, -sin_a);
                (rx1, ry1, rx2, ry2)
            })
            .collect();

        // Compute bounding box in rotated space
        let (mut min_y, mut max_y) = (i64::MAX, i64::MIN);
        for &(_, ry1, _, ry2) in &rotated_edges {
            min_y = min_y.min(ry1).min(ry2);
            max_y = max_y.max(ry1).max(ry2);
        }

        if min_y >= max_y {
            return Vec::new();
        }

        // Generate scan lines
        let mut paths = Vec::new();
        let mut scan_y = min_y;

        while scan_y < max_y {
            // Find intersections with all edges
            let mut x_intersections: Vec<i64> = Vec::new();

            for &(rx1, ry1, rx2, ry2) in &rotated_edges {
                if ry1 == ry2 {
                    continue;
                }
                let (lo, hi) = if ry1 < ry2 { (ry1, ry2) } else { (ry2, ry1) };
                if scan_y < lo || scan_y >= hi {
                    continue;
                }
                let x =
                    rx1 as f64 + (scan_y - ry1) as f64 * (rx2 - rx1) as f64 / (ry2 - ry1) as f64;
                x_intersections.push(x.round() as i64);
            }

            x_intersections.sort();

            // Pair intersections as enter/exit segments
            let mut i = 0;
            while i + 1 < x_intersections.len() {
                let x_start = x_intersections[i];
                let x_end = x_intersections[i + 1];

                if x_start == x_end {
                    i += 2;
                    continue;
                }

                // Rotate back by +angle
                let (start_x, start_y) = rotate_point(x_start, scan_y, cos_a, sin_a);
                let (end_x, end_y) = rotate_point(x_end, scan_y, cos_a, sin_a);

                let start = Point3WithWidth {
                    x: slicer_ir::units_to_mm(start_x + refpt_x),
                    y: slicer_ir::units_to_mm(start_y + refpt_y),
                    z,
                    width: path_width,
                    flow_factor: 1.0,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                };
                let end = Point3WithWidth {
                    x: slicer_ir::units_to_mm(end_x + refpt_x),
                    y: slicer_ir::units_to_mm(end_y + refpt_y),
                    z,
                    width: path_width,
                    flow_factor: 1.0,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                };

                paths.push(ExtrusionPath3D {
                    points: vec![start, end],
                    role: ExtrusionRole::SupportMaterial,
                    speed_factor,
                    tool_index: None,
                    order_lock: None,
                });

                i += 2;
            }

            scan_y += line_spacing;
        }

        // Centroid fallback: when the polygon is smaller than `line_spacing`
        // along the scan axis, the scan-line loop emits nothing. Drop a
        // single horizontal segment across the polygon's centroid so any
        // non-empty support polygon yields at least one fill path.
        if paths.is_empty() {
            let centroid_y = (min_y + max_y) / 2;
            let mut centroid_xs: Vec<i64> = Vec::new();
            for &(rx1, ry1, rx2, ry2) in &rotated_edges {
                let (edge_min_y, edge_max_y) = if ry1 < ry2 { (ry1, ry2) } else { (ry2, ry1) };
                if centroid_y > edge_min_y && centroid_y < edge_max_y {
                    let x = rx1 as f64
                        + (centroid_y - ry1) as f64 * (rx2 - rx1) as f64 / (ry2 - ry1) as f64;
                    centroid_xs.push(x.round() as i64);
                }
            }
            centroid_xs.sort();
            let mut i = 0;
            while i + 1 < centroid_xs.len() {
                // Same degeneracy rejection the scan-line branch applies: a
                // coincident pair is a zero-length span, not a stroke. Without
                // it a two-point ring emits one zero-length path.
                if centroid_xs[i] == centroid_xs[i + 1] {
                    i += 2;
                    continue;
                }
                let (start_x, start_y) = rotate_point(centroid_xs[i], centroid_y, cos_a, sin_a);
                let (end_x, end_y) = rotate_point(centroid_xs[i + 1], centroid_y, cos_a, sin_a);
                paths.push(ExtrusionPath3D {
                    points: vec![
                        Point3WithWidth {
                            // `rotate_point` works in bbox-centre-relative
                            // coordinates, so the fallback needs the same
                            // translation back that the scan-line branch adds.
                            x: slicer_ir::units_to_mm(start_x + refpt_x),
                            y: slicer_ir::units_to_mm(start_y + refpt_y),
                            z,
                            width: path_width,
                            flow_factor: 1.0,
                            overhang_quartile: None,
                            dist_to_top_mm: 0.0,
                            overhang_distance_mm: None,
                        },
                        Point3WithWidth {
                            x: slicer_ir::units_to_mm(end_x + refpt_x),
                            y: slicer_ir::units_to_mm(end_y + refpt_y),
                            z,
                            width: path_width,
                            flow_factor: 1.0,
                            overhang_quartile: None,
                            dist_to_top_mm: 0.0,
                            overhang_distance_mm: None,
                        },
                    ],
                    role: ExtrusionRole::SupportMaterial,
                    speed_factor,
                    tool_index: None,
                    order_lock: None,
                });
                i += 2;
            }
        }

        // Contact polygons can have no scan-line span. Keep the
        // contact-inclusive interface layer printable without restoring body
        // geometry that was carved out by the planner.
        if interface && paths.is_empty() && expoly.contour.points.len() >= 2 {
            let mut points = expoly
                .contour
                .points
                .iter()
                .map(|point| Point3WithWidth {
                    x: slicer_ir::units_to_mm(point.x),
                    y: slicer_ir::units_to_mm(point.y),
                    z,
                    width: path_width,
                    flow_factor: 1.0,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                })
                .collect::<Vec<_>>();
            points.push(points[0]);
            paths.push(ExtrusionPath3D {
                points,
                role: ExtrusionRole::SupportMaterial,
                speed_factor,
                tool_index: None,
                order_lock: None,
            });
        }

        paths
    }
}

// expolygon_centroid was an artifact of the deleted local support_paint_policy
// stub.  The v2 query lives in `PaintRegionLayerView::paint_policy_for` (slicer-sdk).

/// Collect edges from a polygon's point list as (x1, y1, x2, y2) tuples.
fn collect_edges(points: &[slicer_ir::Point2], edges: &mut Vec<(i64, i64, i64, i64)>) {
    let n = points.len();
    if n < 2 {
        return;
    }
    for i in 0..n {
        let j = (i + 1) % n;
        edges.push((points[i].x, points[i].y, points[j].x, points[j].y));
    }
}

/// Rotate a point by angle. cos_a, sin_a are cos/sin of the rotation angle.
/// x' = x*cos - y*sin, y' = x*sin + y*cos
fn rotate_point(x: i64, y: i64, cos_a: f64, sin_a: f64) -> (i64, i64) {
    let xf = x as f64;
    let yf = y as f64;
    let rx = (xf * cos_a - yf * sin_a).round() as i64;
    let ry = (xf * sin_a + yf * cos_a).round() as i64;
    (rx, ry)
}

#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::ConfigValue;

    /// Packet 06 made `nozzle_diameter` and `support_base_pattern_spacing`
    /// required reads (`require_float`) in `from_config`; the fail-closed
    /// migration made the remaining manifest-declared keys required too. The
    /// host seeds all of these at their manifest defaults, so unit fixtures
    /// seed the same values — exactly the pre-B4 in-code fallbacks, keeping
    /// the assertion constants below unchanged.
    fn seeded_fields() -> std::collections::HashMap<String, ConfigValue> {
        let mut map = std::collections::HashMap::new();
        map.insert("nozzle_diameter".to_string(), ConfigValue::Float(0.4));
        map.insert("layer_height".to_string(), ConfigValue::Float(0.2));
        map.insert(
            "support_base_pattern_spacing".to_string(),
            ConfigValue::Float(2.5),
        );
        map.insert("enable_support".to_string(), ConfigValue::Bool(false));
        map.insert("support_angle".to_string(), ConfigValue::Float(60.0));
        map.insert("support_speed".to_string(), ConfigValue::Float(50.0));
        map.insert("line_width".to_string(), ConfigValue::Float(0.4));
        map.insert(
            "support_interface_flow".to_string(),
            ConfigValue::Percent(100.0),
        );
        map.insert(
            "support_interface_spacing".to_string(),
            ConfigValue::Float(0.4),
        );
        map.insert(
            "support_bottom_interface_spacing".to_string(),
            ConfigValue::Float(0.4),
        );
        map.insert(
            "support_style".to_string(),
            ConfigValue::String("default".to_string()),
        );
        map.insert(
            "support_interface_loop_pattern".to_string(),
            ConfigValue::Bool(false),
        );
        map
    }

    fn seeded_config() -> ConfigView {
        ConfigView::from_map(seeded_fields())
    }

    #[test]
    fn from_config_defaults() {
        let config = seeded_config();
        let module = TraditionalSupport::from_config(&config).unwrap();
        assert!(!module.enabled);
        assert!((module.base_pattern_spacing_mm - 2.5).abs() < 0.001);
        assert!((module.line_width - 0.4).abs() < 0.001);
        assert!((module.top_interface_spacing_mm - 0.4).abs() < 0.001);
        assert!((module.bottom_interface_spacing_mm - 0.4).abs() < 0.001);
    }

    #[test]
    fn support_line_width_explicit_and_auto_forms() {
        // A non-default value drives the extrusion width directly.
        let mut fields = seeded_fields();
        fields.insert("support_line_width".to_string(), ConfigValue::Float(0.8));
        let module = TraditionalSupport::from_config(&ConfigView::from_map(fields)).unwrap();
        assert!((module.line_width - 0.8).abs() < 0.001);
        // Canonical auto (`Flow::support_material_flow`): explicit zero falls
        // back to `line_width`.
        let mut fields = seeded_fields();
        fields.insert("support_line_width".to_string(), ConfigValue::Float(0.0));
        fields.insert("line_width".to_string(), ConfigValue::Float(0.5));
        let module = TraditionalSupport::from_config(&ConfigView::from_map(fields)).unwrap();
        assert!((module.line_width - 0.5).abs() < 0.001);
        // Zero line width (Orca's auto `0`) resolves on to the nozzle diameter.
        let mut fields = seeded_fields();
        fields.insert("support_line_width".to_string(), ConfigValue::Float(0.0));
        fields.insert("line_width".to_string(), ConfigValue::Float(0.0));
        fields.insert("nozzle_diameter".to_string(), ConfigValue::Float(0.6));
        let module = TraditionalSupport::from_config(&ConfigView::from_map(fields)).unwrap();
        assert!((module.line_width - 0.6).abs() < 0.001);
    }

    /// The `pitches_mm` width guard stays live for directly-constructed
    /// structs: `from_config` can no longer produce a non-positive width
    /// (auto resolves to `line_width`, then the nozzle), but the arithmetic
    /// below still rejects one.
    #[test]
    fn pitches_mm_rejects_nonpositive_width() {
        let config = seeded_config();
        let mut module = TraditionalSupport::from_config(&config).unwrap();
        module.line_width = 0.0;
        assert!(module.pitches_mm(0.2).is_err());
    }

    /// F-7: the interface pitch is the configured gap **plus** the interface
    /// flow spacing, not the configured gap alone. Measured against the
    /// authoritative OrcaSlicer reference: 0.4 mm gap at a 0.4 mm width and
    /// 0.2 mm layer height prints a 0.757 mm X pitch.
    #[test]
    fn interface_pitch_adds_flow_spacing() {
        let config = seeded_config();
        let module = TraditionalSupport::from_config(&config).unwrap();
        let (_, _, _, top_mm, bottom_mm) = module.pitches_mm(0.2).unwrap();
        let (top, bottom) = (
            slicer_ir::mm_to_units(top_mm),
            slicer_ir::mm_to_units(bottom_mm),
        );
        let expected =
            slicer_ir::mm_to_units(0.4 + (0.4 - 0.2 * (1.0 - core::f32::consts::PI / 4.0)));
        assert_eq!(top, expected, "top interface pitch must add flow spacing");
        assert_eq!(
            bottom, top,
            "expanded default bottom spacing matches the top gap"
        );
        assert!(
            (slicer_ir::units_to_mm(top) - 0.757).abs() < 0.002,
            "measured Orca pitch is 0.757 mm, got {}",
            slicer_ir::units_to_mm(top)
        );
    }

    /// Regression for the centroid fallback's missing bbox-centre translation.
    ///
    /// Root cause: `fill_expolygon` rotates every edge into bbox-centre-relative
    /// coordinates once, runs the scan there, and adds `refpt_x`/`refpt_y` back
    /// when it converts a crossing to millimetres. The centroid fallback —
    /// reached when the scan loop emits no pair — did the same rotation but
    /// omitted that translation, so on any polygon whose bbox centre is not the
    /// origin it emitted a band around the *relative* centroid, i.e. outside the
    /// polygon. Because the fallback runs before the interface-contour branch,
    /// its bogus output also suppressed a correct printable fallback.
    ///
    /// Previously failing input: the downward-pointing triangle
    /// `(5,4), (6,4.5), (4,4.5)` mm at angle 0 with `line_spacing = 2 mm`
    /// (greater than the 0.5 mm height, so only the apex row is scanned and its
    /// two crossings coincide), `z = 1.0`, `speed_factor = 1.0`,
    /// `path_width = 0.4`, `interface = false`. The bbox centre is
    /// `(5, 4.25)` mm, so the fallback must emit exactly one band from
    /// `(4.5, 4.25)` to `(5.5, 4.25)` mm; pre-fix it emitted
    /// `(-0.5, 0) -> (0.5, 0)` mm.
    #[test]
    fn narrow_translated_tip_fallback_is_placed_at_the_bbox_centre_regression() {
        let config = seeded_config();
        let module = TraditionalSupport::from_config(&config).unwrap();
        let triangle = ExPolygon {
            contour: slicer_ir::Polygon {
                points: vec![
                    slicer_ir::Point2::from_mm(5.0, 4.0),
                    slicer_ir::Point2::from_mm(6.0, 4.5),
                    slicer_ir::Point2::from_mm(4.0, 4.5),
                ],
            },
            holes: vec![],
        };
        let paths = module.fill_expolygon(
            &triangle,
            slicer_ir::mm_to_units(2.0),
            1.0,
            0.0,
            1.0,
            1.0,
            false,
            0.4,
        );
        assert_eq!(paths.len(), 1, "the fallback must emit exactly one band");
        let starts = &paths[0].points;
        assert_eq!(starts.len(), 2);
        for (actual, expected) in starts.iter().zip([(4.5_f32, 4.25_f32), (5.5, 4.25)]) {
            assert_eq!(
                (actual.x, actual.y),
                expected,
                "the fallback band must sit on the bbox centre, not the relative origin"
            );
        }
        assert_eq!(paths[0].role, ExtrusionRole::SupportMaterial);
    }

    /// Regression for the centroid fallback emitting a zero-length stroke.
    ///
    /// Root cause: the scan-line branch drops a crossing pair whose endpoints
    /// coincide (`x_start == x_end`), but the centroid fallback pushed every
    /// pair unconditionally. A two-point ring is traversed once in each
    /// direction, so its two centroid-row crossings always coincide and the
    /// branch emitted one zero-length path at the bbox centre. That path is an
    /// extruded move to its own start point, so it carries no material and only
    /// adds a degenerate travel.
    ///
    /// Previously failing input: contour `(0,0), (1,1)` mm at angle 0 with
    /// `line_spacing = 2 mm`, `z = 1.0`, `speed_factor = 1.0`,
    /// `path_width = 0.4`, `interface = false`. Pre-fix this returned one path
    /// whose two points were both `(0.5, 0.5)` mm; post-fix it returns none.
    #[test]
    fn two_point_ring_emits_no_zero_length_fallback_regression() {
        let config = seeded_config();
        let module = TraditionalSupport::from_config(&config).unwrap();
        let ring = ExPolygon {
            contour: slicer_ir::Polygon {
                points: vec![
                    slicer_ir::Point2::from_mm(0.0, 0.0),
                    slicer_ir::Point2::from_mm(1.0, 1.0),
                ],
            },
            holes: vec![],
        };
        let paths = module.fill_expolygon(
            &ring,
            slicer_ir::mm_to_units(2.0),
            1.0,
            0.0,
            1.0,
            1.0,
            false,
            0.4,
        );
        assert!(
            paths.is_empty(),
            "a two-point ring must not emit a zero-length fallback stroke, got {paths:?}"
        );
    }
}
