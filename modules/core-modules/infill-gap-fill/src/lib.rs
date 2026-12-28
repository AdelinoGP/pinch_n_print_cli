// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillBase.cpp +
// src/libslic3r/Fill/Fill.cpp + src/libslic3r/PrintConfig.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Fill-side gap fill for `Layer::InfillPostProcess` (packet 63).
//!
//! Canonical runs gap fill on the fill side as well as the wall side:
//! `Fill::fill_surface_extrusion` (`Fill/FillBase.cpp`) ends every solid-surface
//! fill with `Fill::_create_gap_fill`. That function takes the area the fill
//! lines did not cover, keeps the part whose width falls in a fixed band
//! (`0.12 * spacing .. 2 * spacing`), runs a medial axis over it, drops chains
//! shorter than `filter_out_gap_fill`, and appends `erGapFill` paths.
//! `gap_fill_target` (`PrintConfig.cpp`, `enum GapFillTarget`) gates this pass
//! and nothing else.
//!
//! This module runs **after** `com.core.infill-linker`: under ADR-0025 the
//! paths present before the linker are raw, unclipped, bbox-expanded segments,
//! and coverage only reaches its final form after linking. Both modules read
//! and write `InfillIR` on this stage, so the pair relies on ADR-0077's
//! self-cycle exemption (`Layer::InfillPostProcess` is soft-ordered) with the
//! one ordering edge from `compatibility.after`.
//!
//! It connects, clips and chains nothing: it re-emits the linker's paths
//! verbatim (ADR-0028 full-replacement contract) and appends its `GapFill`
//! chains, so path *connection* stays single-owner under ADR-0025 Decision 2.

#![allow(missing_docs)]

pub mod classify;
pub mod coverage;
pub mod emit;

use slicer_core::flow::{resolve_role_width, RoleWidthContext};
use slicer_ir::{ConfigValue, ConfigView, ExtrusionPath3D, InfillRegion};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

use classify::{GapFillTarget, SolidGroup};
use emit::BandLimits;

/// Fill-side gap fill module.
#[derive(Debug)]
pub struct InfillGapFill {
    target: GapFillTarget,
    filter_out_gap_fill: f32,
    infill_overlap: f32,
    width_context: RoleWidthContext,
}

/// The four absolute-width keys this module reads, in manifest order.
const WIDTH_KEYS: [&str; 4] = [
    "initial_layer_line_width",
    "top_surface_line_width",
    "internal_solid_infill_line_width",
    // Read only through `RoleWidthContext::line_width`; listed so the
    // absolute-width contract is checked for it too.
    "line_width",
];

impl InfillGapFill {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let target = read_target(config, None)?;
        let filter_out_gap_fill = read_float(config, "filter_out_gap_fill")?;
        let infill_overlap = read_float(config, "infill_overlap")?;
        let width_context = build_width_context(config, None)?;
        Ok(Self {
            target,
            filter_out_gap_fill: filter_out_gap_fill as f32,
            infill_overlap: infill_overlap as f32,
            width_context,
        })
    }

    /// Settings for one region: the region view's config overrides the module
    /// config key by key (D5). Canonical reads `gap_fill_target` from
    /// `PrintObjectConfig`; reading it per region also honours modifier,
    /// layer-range and paint overrides (recorded divergence with rationale, D5).
    fn region_settings(
        &self,
        view: &PerimeterRegionView,
        module: &ConfigView,
        layer_index: u32,
    ) -> Result<RegionSettings, ModuleError> {
        let region = view.config();
        let target = read_target(region.unwrap_or(module), Some(self.target))?;
        let filter_out_gap_fill = f64::from(self.filter_out_gap_fill);
        let filter_out_gap_fill =
            read_float_override(region, filter_out_gap_fill, "filter_out_gap_fill")? as f32;
        let infill_overlap = f64::from(self.infill_overlap);
        let infill_overlap = read_float_override(region, infill_overlap, "infill_overlap")? as f32;
        let width_context = match region {
            Some(region) => build_width_context(region, Some(&self.width_context))?,
            None => self.width_context,
        };
        let line_width = if width_context.line_width > 0.0 {
            width_context.line_width
        } else {
            resolve_role_width(
                slicer_ir::ExtrusionRole::SparseInfill,
                layer_index == 0,
                false,
                &width_context,
            )
        };
        Ok(RegionSettings {
            target,
            filter_out_gap_fill,
            infill_overlap,
            width_context,
            line_width,
        })
    }

    /// Compute the `GapFill` paths this module appends for one region.
    fn region_gap_paths(
        &self,
        view: &PerimeterRegionView,
        settings: &RegionSettings,
        prior_infill: &[InfillRegion],
        layer_index: u32,
    ) -> Result<Vec<ExtrusionPath3D>, ModuleError> {
        if settings.target == GapFillTarget::Nowhere {
            return Ok(Vec::new());
        }
        let groups = classify::solid_groups(view, settings.target);
        if groups.is_empty() {
            return Ok(Vec::new());
        }
        let layer_height = view.effective_layer_height();
        if !(layer_height > 0.0) {
            // The dispatch populates `effective_layer_height` from the slice
            // region; a zero value means the view was not enriched, so there is
            // no canonical `flow.height()` to size the band with.
            slicer_sdk::host::log_warn(
                "infill-gap-fill: region has no effective layer height; skipping gap fill",
            );
            return Ok(Vec::new());
        }
        let z = view.z();
        let mut out = Vec::new();
        for group in &groups {
            out.extend(self.group_gap_paths(
                view,
                group,
                settings,
                prior_infill,
                layer_index,
                layer_height,
                z,
            )?);
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn group_gap_paths(
        &self,
        view: &PerimeterRegionView,
        group: &SolidGroup,
        settings: &RegionSettings,
        prior_infill: &[InfillRegion],
        layer_index: u32,
        layer_height: f32,
        z: f32,
    ) -> Result<Vec<ExtrusionPath3D>, ModuleError> {
        let object_id = view.object_id();
        let candidates = coverage::object_role_paths(prior_infill, object_id, &group.role);
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        let role_width = resolve_role_width(
            group.role.clone(),
            layer_index == 0,
            false,
            &settings.width_context,
        );
        let limits = BandLimits::from_role_width(role_width, layer_height).map_err(|message| {
            ModuleError::fatal(
                4,
                format!("infill-gap-fill: resolved role line width rejected: {message}"),
            )
        })?;
        // `b = max(0, (infill_overlap - 0.5) * line_width_E)`: the band the
        // linker lets its own lines reach beyond a bucket (D4.3).
        let b_mm = coverage::clip_band_mm(settings.infill_overlap, settings.line_width);
        let domain = slicer_core::polygon_ops::union_ex(&group.polygons);
        let mut out = Vec::new();
        for expoly in &domain {
            let Some(coverage) =
                coverage::coverage_for_expolygon(expoly, b_mm, &candidates, layer_height)
            else {
                continue;
            };
            let uncovered =
                slicer_core::polygon_ops::difference_ex(std::slice::from_ref(expoly), &coverage);
            for gap in emit::band_gaps(&uncovered, limits) {
                out.extend(emit::gap_paths_for_gap(
                    &gap,
                    limits,
                    settings.filter_out_gap_fill,
                    layer_height,
                    z,
                ));
            }
        }
        Ok(out)
    }

    fn find_region<'a>(
        regions: &'a [PerimeterRegionView],
        prior: &InfillRegion,
    ) -> Option<&'a PerimeterRegionView> {
        regions.iter().find(|view| {
            view.object_id() == &prior.object_id
                && view.region_id() == &prior.region_id
                && view.variant_chain() == prior.variant_chain.as_slice()
        })
    }
}

/// A region's resolved settings (D5/D6).
struct RegionSettings {
    target: GapFillTarget,
    filter_out_gap_fill: f32,
    infill_overlap: f32,
    width_context: RoleWidthContext,
    /// `line_width_E` for the D4.3 clip band.
    line_width: f32,
}

#[slicer_module]
impl LayerModule for InfillGapFill {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        InfillGapFill::from_config(config)
    }

    fn run_infill_postprocess(
        &self,
        layer_index: u32,
        regions: &[PerimeterRegionView],
        prior_infill: &[InfillRegion],
        output: &mut InfillOutputBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        // Resolve every region's settings first (fail-closed on an unknown
        // `gap_fill_target` or an unexpanded percent width), then compute all
        // gap paths against the *prior* infill, then emit region by region.
        let mut gap_paths: Vec<Vec<ExtrusionPath3D>> = Vec::with_capacity(prior_infill.len());
        for prior in prior_infill {
            let Some(view) = Self::find_region(regions, prior) else {
                gap_paths.push(Vec::new());
                continue;
            };
            let settings = self.region_settings(view, config, layer_index)?;
            gap_paths.push(self.region_gap_paths(view, &settings, prior_infill, layer_index)?);
        }

        for (prior, gaps) in prior_infill.iter().zip(gap_paths) {
            output.begin_region(&prior.object_id, prior.region_id, &prior.variant_chain);
            for path in &prior.sparse_infill {
                output
                    .push_sparse_path(path.clone())
                    .map_err(|error| ModuleError::fatal(1, error))?;
            }
            for path in &prior.solid_infill {
                output
                    .push_solid_path(path.clone())
                    .map_err(|error| ModuleError::fatal(1, error))?;
            }
            // Canonical `out->append(gap)` after the fill entities.
            for path in gaps {
                output
                    .push_solid_path(path)
                    .map_err(|error| ModuleError::fatal(1, error))?;
            }
            for path in &prior.ironing {
                output
                    .push_ironing_path(path.clone())
                    .map_err(|error| ModuleError::fatal(1, error))?;
            }
            if !prior.narrow_internal_solid_fill.is_empty() {
                output
                    .push_narrow_internal_solid_fill(prior.narrow_internal_solid_fill.clone())
                    .map_err(|error| ModuleError::fatal(1, error))?;
            }
        }
        Ok(())
    }
}

// ── Config reads ───────────────────────────────────────────────────────────

/// Read the `gap_fill_target` enum key, falling back to `fallback` when the
/// view does not carry it.
fn read_target(
    config: &ConfigView,
    fallback: Option<GapFillTarget>,
) -> Result<GapFillTarget, ModuleError> {
    match config.get("gap_fill_target") {
        None => fallback.ok_or_else(|| {
            ModuleError::fatal(
                2,
                "infill-gap-fill: required config key \"gap_fill_target\" is absent",
            )
        }),
        Some(ConfigValue::String(value)) => GapFillTarget::parse(value).ok_or_else(|| {
            ModuleError::fatal(
                2,
                format!(
                    "infill-gap-fill: gap_fill_target = \"{value}\" is not one of \
                     \"everywhere\", \"topbottom\", \"nowhere\""
                ),
            )
        }),
        Some(other) => Err(ModuleError::fatal(
            2,
            format!(
                "infill-gap-fill: gap_fill_target must be a string enum \
                 (\"everywhere\" | \"topbottom\" | \"nowhere\"), got {other:?}"
            ),
        )),
    }
}

/// Read `key` from the region view when it states it, else keep
/// `module_value`. A present-but-malformed override stays fatal rather than
/// silently falling back.
fn read_float_override(
    region: Option<&ConfigView>,
    module_value: f64,
    key: &str,
) -> Result<f64, ModuleError> {
    match region {
        Some(view) if view.get(key).is_some() => read_float(view, key),
        _ => Ok(module_value),
    }
}

/// Read a plain numeric key (`filter_out_gap_fill`, `infill_overlap`).
fn read_float(config: &ConfigView, key: &str) -> Result<f64, ModuleError> {
    match config.get(key) {
        Some(ConfigValue::Float(value)) => Ok(*value),
        Some(ConfigValue::Int(value)) => Ok(*value as f64),
        Some(ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        }) => Ok(*value),
        Some(other) => Err(ModuleError::fatal(
            2,
            format!("infill-gap-fill: {key} must be a float, got {other:?}"),
        )),
        None => Err(ModuleError::fatal(
            2,
            format!("infill-gap-fill: required config key \"{key}\" is absent"),
        )),
    }
}

/// Read one absolute width key under the host's expansion contract (D4.4).
///
/// `resolve_scope_stack` runs `expand_automatic_values` before any module sees
/// a value: `line_width = 0` becomes `1.125 * nozzle_diameter`, and every
/// percent value of a key with a `base_key` is rewritten absolute. So the
/// module accepts `Float`, `Int` and `FloatOrPercent { is_percent: false }`,
/// keeps `0.0` as the canonical auto sentinel, and treats every percent form as
/// a contract violation — it can only mean the host expansion was bypassed.
fn read_absolute_width(config: &ConfigView, key: &str) -> Result<f32, ModuleError> {
    match config.get(key) {
        None => Ok(0.0),
        Some(ConfigValue::Float(value)) => Ok(*value as f32),
        Some(ConfigValue::Int(value)) => Ok(*value as f32),
        Some(ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        }) => Ok(*value as f32),
        Some(ConfigValue::FloatOrPercent {
            value,
            is_percent: true,
        }) => Err(ModuleError::fatal(
            5,
            format!(
                "infill-gap-fill: {key} arrived as the unexpanded percent {value}%; \
                 the host must expand it to an absolute width before dispatch"
            ),
        )),
        Some(ConfigValue::Percent(value)) => Err(ModuleError::fatal(
            5,
            format!(
                "infill-gap-fill: {key} arrived as the unexpanded percent {value}%; \
                 the host must expand it to an absolute width before dispatch"
            ),
        )),
        Some(ConfigValue::String(text)) if text.trim_end().ends_with('%') => {
            Err(ModuleError::fatal(
                5,
                format!(
                    "infill-gap-fill: {key} arrived as the unexpanded percent \"{text}\"; \
                     the host must expand it to an absolute width before dispatch"
                ),
            ))
        }
        Some(other) => Err(ModuleError::fatal(
            5,
            format!("infill-gap-fill: {key} must be an absolute width, got {other:?}"),
        )),
    }
}

/// Build the role-width context from the four width keys
/// `RectilinearInfill::from_config` reads (D6).
///
/// No `nozzle_diameter` read: widths arrive absolute (D4.4), and ticket 239's
/// fixed `0.4` nozzle is deliberately not copied. `fallback` supplies the
/// module-level context when reading a region view.
fn build_width_context(
    config: &ConfigView,
    fallback: Option<&RoleWidthContext>,
) -> Result<RoleWidthContext, ModuleError> {
    let mut context = fallback.copied().unwrap_or_default();
    let mut saw_any = false;
    for key in WIDTH_KEYS {
        if config.get(key).is_none() {
            continue;
        }
        saw_any = true;
        let value = read_absolute_width(config, key)?;
        match key {
            "initial_layer_line_width" => context.initial_layer_line_width = value,
            "top_surface_line_width" => context.top_surface_line_width = value,
            "internal_solid_infill_line_width" => {
                context.internal_solid_infill_line_width = value;
            }
            "line_width" => context.line_width = value,
            other => {
                return Err(ModuleError::fatal(
                    5,
                    format!("infill-gap-fill: unexpected width key {other}"),
                ))
            }
        }
    }
    if !saw_any {
        if let Some(fallback) = fallback {
            return Ok(*fallback);
        }
    }
    Ok(context)
}
