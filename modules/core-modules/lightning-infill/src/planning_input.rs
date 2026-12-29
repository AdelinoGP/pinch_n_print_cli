//! Typed preparation records -> the lightning kernel's planner inputs.
//!
//! This adapter supplies the relocated algorithm's typed inputs and the
//! host-derived canonical width consumed by kernel geometry and spacing. The
//! planner consumes only `SliceIR::{global_layer_index, regions}` and, per
//! region, `object_id`, `region_id`, `variant_chain` and `sparse_infill_area`;
//! every other
//! `SlicedRegion` field keeps its default. `SliceIR::z` is carried unread for
//! layer identity. The fill surfaces are the canonical Lightning input; the
//! region outline (`polygons`) is not a planning domain because it includes the
//! wall-interior band.
//!
//! The remaining `ResolvedConfig` scalars the planner reads are print-wide on
//! the host but per-region on the typed surface, so density, layer height, and
//! direction must agree across every committed region config. A disagreement
//! is a named `57412` preparation failure, never a silent pick. Line width and
//! nozzle are deliberately absent: each object consumes the host-derived
//! canonical lightning width instead.

use std::collections::{BTreeMap, BTreeSet};

use slicer_core::polygon_ops::{difference, union};
use slicer_ir::{ConfigValue, ConfigView, ExPolygon, ResolvedConfig, SliceIR, SlicedRegion};
use slicer_sdk::error::ModuleError;
use slicer_sdk::host::{CanonicalLightningWidths, CANONICAL_LIGHTNING_WIDTH_PREFIX};
use slicer_sdk::preparation::{PreparationRegion, PreparationRegionConfig, PreparationRegionKey};

/// Module-scoped config-disagreement / unusable-config code (design D3/D2).
pub(crate) const CONFIG_DISAGREEMENT_CODE: u32 = 57412;

/// Return the resolved-config transport key for one object's canonical width.
pub(crate) fn canonical_width_transport_key(object_id: &str) -> String {
    format!("{CANONICAL_LIGHTNING_WIDTH_PREFIX}{object_id}")
}

/// Collect host transport entries without validating objects that the caller
/// may never use. Conflicting or wrong-typed entries become NaN so requiring
/// that object fails closed; unused objects remain lazy.
pub(crate) fn canonical_widths_from_views<'a>(
    views: impl IntoIterator<Item = &'a ConfigView>,
) -> CanonicalLightningWidths {
    let mut widths = CanonicalLightningWidths::new();
    for view in views {
        for (key, value) in view.iter_entries() {
            let Some(object_id) = key.strip_prefix(CANONICAL_LIGHTNING_WIDTH_PREFIX) else {
                continue;
            };
            let width = match value {
                ConfigValue::Float(width) if width.is_subnormal() => 0.0,
                ConfigValue::Float(width) => *width,
                _ => f64::NAN,
            };
            if let Some(existing) = widths.get_mut(object_id) {
                if existing.to_bits() != width.to_bits() {
                    *existing = f64::NAN;
                }
            } else {
                widths.insert(object_id.to_owned(), width);
            }
        }
    }
    widths
}

/// Construct the typed fatal error for an absent or unusable canonical width.
pub(crate) fn canonical_width_error(
    object_id: &str,
    detail: impl std::fmt::Display,
) -> ModuleError {
    ModuleError::fatal(
        CONFIG_DISAGREEMENT_CODE,
        format!("object {object_id:?} canonical lightning width: {detail}"),
    )
}

/// Require a finite, positive canonical width in millimeters.
pub(crate) fn validate_canonical_width(object_id: &str, width: f64) -> Result<f64, ModuleError> {
    if !width.is_finite() || width <= 0.0 {
        return Err(canonical_width_error(
            object_id,
            format!("must be finite and positive, got {width}"),
        ));
    }
    Ok(width)
}

/// Read and validate one object's width through the native/WASM host wrapper.
pub(crate) fn require_host_canonical_width(object_id: &str) -> Result<f64, ModuleError> {
    let width = slicer_sdk::host::canonical_lightning_width(object_id).ok_or_else(|| {
        canonical_width_error(object_id, "host service returned no width for this object")
    })?;
    validate_canonical_width(object_id, width)
}

/// Read and validate one object's width from planner config extensions.
pub(crate) fn require_extended_canonical_width(
    config: &ResolvedConfig,
    object_id: &str,
) -> Result<f64, ModuleError> {
    let key = canonical_width_transport_key(object_id);
    let width = match config.extensions.get(&key) {
        Some(ConfigValue::Float(width)) => *width,
        Some(other) => {
            return Err(canonical_width_error(
                object_id,
                format!("transport key {key:?} must be a float, got {other:?}"),
            ));
        }
        None => {
            return Err(canonical_width_error(
                object_id,
                format!("required transport key {key:?} is absent"),
            ));
        }
    };
    validate_canonical_width(object_id, width)
}

/// Narrow a validated width for the kernel/emission f32 surfaces without
/// allowing a finite f64 to become an infinite or zero f32 silently.
pub(crate) fn canonical_width_as_f32(object_id: &str, width: f64) -> Result<f32, ModuleError> {
    let width = validate_canonical_width(object_id, width)? as f32;
    if !width.is_finite() || width <= 0.0 {
        return Err(canonical_width_error(
            object_id,
            format!("cannot be represented as a finite positive f32: {width}"),
        ));
    }
    Ok(width)
}

/// The planner's agreeing scalars plus the pinned `sparse_fill_holder` key
/// that makes the host branch unreachable.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PlannerScalars {
    sparse_infill_density: f32,
    layer_height: f64,
    infill_direction: f32,
    fill_multiline: i64,
}

impl PlannerScalars {
    fn read(view: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self {
            // Canonical `sparse_infill_density` is coPercent (20 = 20%); the
            // typed `ResolvedConfig` field carries the percent, and the kernel
            // divides by 100 (wayfinder ticket 107).
            sparse_infill_density: view.require_abs_value("sparse_infill_density", 100.0)? as f32,
            layer_height: view.require_float("layer_height")?,
            infill_direction: view.require_float("infill_direction")? as f32,
            fill_multiline: view.require_int("fill_multiline")?,
        })
    }

    fn agree_with(&self, other: &Self) -> Result<(), ModuleError> {
        if self.sparse_infill_density.to_bits() != other.sparse_infill_density.to_bits() {
            return Err(disagreement("sparse_infill_density"));
        }
        if self.layer_height.to_bits() != other.layer_height.to_bits() {
            return Err(disagreement("layer_height"));
        }
        if self.infill_direction.to_bits() != other.infill_direction.to_bits() {
            return Err(disagreement("infill_direction"));
        }
        if self.fill_multiline != other.fill_multiline {
            return Err(disagreement("fill_multiline"));
        }
        Ok(())
    }
}

fn disagreement(key: &str) -> ModuleError {
    ModuleError::fatal(
        CONFIG_DISAGREEMENT_CODE,
        format!("config disagrees across committed regions: {key}"),
    )
}

fn region_matches(key: &PreparationRegionKey, region: &PreparationRegion) -> bool {
    key.global_layer_index == region.global_layer_index
        && key.object_id == region.object_id
        && key.region_id == region.region_id
        && key.variant_chain == region.variant_chain
}

/// Whether a committed region carries a real effective layer height.
///
/// Derived regions (paint segmentation, region split) are constructed from
/// `SlicedRegion::default()`, so the field keeps the `f32` default `0.0` rather
/// than a carried value. A 0 mm layer is not representable, so a non-positive
/// reading means "not supplied" and the cross-check has nothing to compare.
fn carries_layer_height(region: &PreparationRegion) -> bool {
    region.effective_layer_height > 0.0
}

/// The Lightning planning domain available at whole-print preparation time.
///
/// Canonical `Generator` consumes `stInternal`/`stInternalVoid` fill surfaces.
/// The host commits that set as `sparse_infill_area`, but that field is written
/// by `region_partition` during per-layer execution, *after* whole-print
/// preparation has already run; preparation therefore sees it empty on the
/// ordinary path. The prepass has already classified bridges and top/bottom
/// solid shells, so derive the sparse domain from `infill_areas` minus those
/// classified areas. When preparation is ever supplied a committed
/// `sparse_infill_area`, it is used verbatim. Wall-inset geometry remains
/// unavailable at this seam (the perimeter pass runs later), so this is closer
/// to canonical than the raw region outline but not identical to
/// `region_partition`'s final subtraction.
fn planning_fill_area(region: &PreparationRegion) -> Vec<ExPolygon> {
    let base_fill = if !region.sparse_infill_area.is_empty() {
        region.sparse_infill_area.clone()
    } else {
        let base = if region.infill_areas.is_empty() {
            &region.polygons
        } else {
            &region.infill_areas
        };
        let solid = union(
            &union(
                &union(&region.bridge_areas, &region.top_solid_fill),
                &region.bottom_solid_fill,
            ),
            &union(&region.internal_solid_fill, &region.internal_bridge_areas),
        );
        difference(base, &solid)
    };
    if region.sparse_infill_void_areas.is_empty() {
        base_fill
    } else {
        difference(&base_fill, &region.sparse_infill_void_areas)
    }
}

/// Build the kernel's `Vec<SliceIR>` and `ResolvedConfig` from committed typed
/// preparation records.
///
/// An empty region population is a valid successful empty preparation: it
/// yields no layers and a default config whose `sparse_fill_holder` is pinned.
/// A region population with no matching config is an input-contract failure,
/// not an empty plan.
pub(crate) fn build_planner_inputs(
    regions: &[PreparationRegion],
    configs: &[PreparationRegionConfig],
) -> Result<(Vec<SliceIR>, ResolvedConfig), ModuleError> {
    let mut scalars: Option<PlannerScalars> = None;
    let mut layer_heights: BTreeMap<u32, f32> = BTreeMap::new();

    for config in configs {
        let current = PlannerScalars::read(&config.config)?;
        match &scalars {
            Some(existing) => existing.agree_with(&current)?,
            None => scalars = Some(current),
        }
        // The committed config population and the committed region population are
        // not guaranteed to be key-identical. Measured on the painted
        // `hole_void_classic` case: layer 0's region geometry carries chain `[]`
        // while its region-map key carries `[("material", ToolIndex(1))]`, so a
        // config can name a key with no geometry on that layer (and, symmetrically,
        // a region need not have its own config). The planner reads one print-wide
        // config, so a config is only cross-checked when it does name a region;
        // requiring a 1:1 population would reject a valid painted print.
        let Some(region) = regions
            .iter()
            .find(|region| region_matches(&config.key, region))
        else {
            continue;
        };
        // `effective_layer_height` is carried evidence, not a planner input: the
        // planner multiplies `config.layer_height` in every case, so this
        // comparison exists only to catch a config that disagrees with the layer it
        // was committed for. Derived regions (paint segmentation, region split) are
        // built from `SlicedRegion::default()`, which leaves the field at the `f32`
        // default `0.0`; no layer can be 0 mm (`lightning-infill.toml` floors
        // `layer_height` at 0.01), so a non-positive value means "not supplied".
        if carries_layer_height(region)
            && (current.layer_height - f64::from(region.effective_layer_height)).abs() > 1.0e-6
        {
            return Err(disagreement("layer_height"));
        }
        if carries_layer_height(region) {
            match layer_heights.get(&config.key.global_layer_index).copied() {
                Some(existing) if existing.to_bits() != region.effective_layer_height.to_bits() => {
                    return Err(disagreement("layer_height"));
                }
                Some(_) => {}
                None => {
                    layer_heights
                        .insert(config.key.global_layer_index, region.effective_layer_height);
                }
            }
        }
    }

    if !regions.is_empty() && configs.is_empty() {
        return Err(ModuleError::fatal(
            CONFIG_DISAGREEMENT_CODE,
            "committed region configs are required for non-empty preparation".to_string(),
        ));
    }
    let Some(scalars) = scalars else {
        // Empty preparation: no regions, no configs, no work and no width read.
        return Ok((
            Vec::new(),
            ResolvedConfig {
                sparse_fill_holder: "lightning-infill".to_string(),
                ..Default::default()
            },
        ));
    };

    let object_ids: BTreeSet<String> = regions
        .iter()
        .map(|region| region.object_id.clone())
        .chain(configs.iter().map(|config| config.key.object_id.clone()))
        .collect();
    let mut extensions: BTreeMap<String, ConfigValue> =
        slicer_sdk::host::with_canonical_lightning_widths(
            canonical_widths_from_views(configs.iter().map(|config| &config.config)),
            || {
                object_ids
                    .iter()
                    .map(|object_id| {
                        let width = require_host_canonical_width(object_id)?;
                        Ok((
                            canonical_width_transport_key(object_id),
                            ConfigValue::Float(width),
                        ))
                    })
                    .collect::<Result<_, ModuleError>>()
            },
        )?;

    extensions.insert(
        "fill_multiline".to_string(),
        ConfigValue::Int(scalars.fill_multiline),
    );
    let mut layers: BTreeMap<u32, SliceIR> = BTreeMap::new();
    for region in regions {
        let layer = layers
            .entry(region.global_layer_index)
            .or_insert_with(|| SliceIR {
                global_layer_index: region.global_layer_index,
                z: region.z,
                ..SliceIR::default()
            });
        let sliced = SlicedRegion {
            object_id: region.object_id.clone(),
            region_id: region.region_id,
            // Canonical Lightning plans over the `stInternal`/`stInternalVoid`
            // fill surfaces; see `planning_fill_area` for the preparation-time
            // derivation. `polygons` is the full region outline and includes
            // wall-interior area.
            sparse_infill_area: planning_fill_area(region),
            sparse_infill_height_mm: region.sparse_infill_height_mm,
            combined_sparse_infill_areas: region.combined_sparse_infill_areas.clone(),
            sparse_infill_void_areas: region.sparse_infill_void_areas.clone(),
            variant_chain: region
                .variant_chain
                .iter()
                .map(|(key, value)| (key.clone(), slicer_ir::PaintValue::from(value)))
                .collect(),
            ..SlicedRegion::default()
        };
        layer.regions.push(sliced);
    }

    Ok((
        layers.into_values().collect(),
        ResolvedConfig {
            sparse_fill_holder: "lightning-infill".to_string(),
            sparse_infill_density: scalars.sparse_infill_density,
            layer_height: scalars.layer_height,
            infill_direction: scalars.infill_direction,
            extensions,
            ..Default::default()
        },
    ))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use slicer_ir::ConfigValue;
    use slicer_sdk::preparation::{PreparationInputPhase, PreparationRegionKey};

    use super::*;

    fn planner_config_with_transport(
        object_id: &str,
        line_width: f64,
        layer_height: f64,
        transport: Option<ConfigValue>,
    ) -> slicer_ir::ConfigView {
        let mut values = HashMap::new();
        values.insert("line_width".to_string(), ConfigValue::Float(line_width));
        values.insert(
            "sparse_infill_density".to_string(),
            ConfigValue::Float(20.0),
        );
        values.insert("layer_height".to_string(), ConfigValue::Float(layer_height));
        values.insert("infill_direction".to_string(), ConfigValue::Float(45.0));
        values.insert("fill_multiline".to_string(), ConfigValue::Int(1));
        if let Some(transport) = transport {
            values.insert(canonical_width_transport_key(object_id), transport);
        }
        slicer_ir::ConfigView::from_map(values)
    }

    fn region(
        object_id: &str,
        global_layer_index: u32,
        region_id: u64,
        effective_layer_height: f32,
    ) -> PreparationRegion {
        // exhaustive: `PreparationRegion` has no `Default`; every committed field is
        // spelled out so a new one is a visible compile error here rather than a
        // silently defaulted input.
        PreparationRegion {
            global_layer_index,
            z: 0.2,
            object_id: object_id.to_string(),
            region_id,
            variant_chain: Vec::new(),
            polygons: Vec::new(),
            infill_areas: Vec::new(),
            nonplanar_surface: None,
            effective_layer_height,
            segment_annotations: HashMap::new(),
            top_shell_index: None,
            bottom_shell_index: None,
            top_solid_fill: Vec::new(),
            bottom_solid_fill: Vec::new(),
            is_bridge: false,
            bridge_areas: Vec::new(),
            bridge_orientation_deg: 0.0,
            sparse_infill_area: Vec::new(),
            sparse_infill_height_mm: None,
            combined_sparse_infill_areas: Vec::new(),
            sparse_infill_void_areas: Vec::new(),
            internal_solid_fill: Vec::new(),
            internal_bridge_areas: Vec::new(),
            internal_bridge_angles_deg: Vec::new(),
            raft_fill: Vec::new(),
            phase: PreparationInputPhase::CommittedPrepass,
        }
    }

    fn config_for(
        region: &PreparationRegion,
        line_width: f64,
        layer_height: f64,
    ) -> PreparationRegionConfig {
        config_for_with_transport(
            region,
            line_width,
            layer_height,
            Some(ConfigValue::Float(0.45)),
        )
    }

    fn config_for_with_transport(
        region: &PreparationRegion,
        line_width: f64,
        layer_height: f64,
        transport: Option<ConfigValue>,
    ) -> PreparationRegionConfig {
        PreparationRegionConfig {
            key: PreparationRegionKey {
                global_layer_index: region.global_layer_index,
                object_id: region.object_id.clone(),
                region_id: region.region_id,
                variant_chain: region.variant_chain.clone(),
            },
            config: planner_config_with_transport(
                &region.object_id,
                line_width,
                layer_height,
                transport,
            ),
        }
    }

    fn rectangle(x0: i64, y0: i64, x1: i64, y1: i64) -> ExPolygon {
        ExPolygon {
            contour: slicer_ir::Polygon {
                points: vec![
                    slicer_ir::Point2 { x: x0, y: y0 },
                    slicer_ir::Point2 { x: x1, y: y0 },
                    slicer_ir::Point2 { x: x1, y: y1 },
                    slicer_ir::Point2 { x: x0, y: y1 },
                ],
            },
            holes: Vec::new(),
        }
    }

    #[test]
    fn preparation_derives_the_sparse_fill_area_when_the_committed_set_is_empty() {
        let mut source = region("obj", 0, 0, 0.2);
        source.polygons = vec![rectangle(0, 0, 20_000, 20_000)];
        source.infill_areas = source.polygons.clone();
        source.top_solid_fill = vec![rectangle(0, 10_000, 20_000, 20_000)];
        source.bridge_areas = vec![rectangle(0, 0, 2_000, 2_000)];

        let fill = planning_fill_area(&source);
        assert_eq!(fill.len(), 1);
        // 20x20 minus the 20x10 top band and the 2x2 bridge corner. The union
        // of the two cutters is one connected L, so the remainder is one
        // expolygon with one rectilinear contour.
        let points = &fill[0].contour.points;
        assert!(points.iter().all(|point| point.y <= 10_000));
        assert!(!points.contains(&slicer_ir::Point2 { x: 0, y: 0 }));
        assert!(points.contains(&slicer_ir::Point2 { x: 2_000, y: 0 }));
        assert!(points.contains(&slicer_ir::Point2 { x: 0, y: 2_000 }));

        source.sparse_infill_area = vec![rectangle(0, 0, 5_000, 5_000)];
        assert_eq!(
            planning_fill_area(&source),
            source.sparse_infill_area,
            "a committed sparse set is used verbatim"
        );
    }

    /// Regression: paint segmentation and region split rebuild their regions from
    /// `SlicedRegion::default()`, so `effective_layer_height` is `0.0` there. The
    /// painted `hole_void_classic` case failed preparation with `57412
    /// layer_height` before this was treated as "not supplied".
    #[test]
    fn derived_region_with_defaulted_height_is_not_a_disagreement() {
        let regions = vec![region("object-a-region-0", 0, 0, 0.0)];
        let configs = vec![config_for(&regions[0], 0.45, 0.2)];

        let (slices, resolved) = build_planner_inputs(&regions, &configs)
            .expect("a derived region's defaulted height is not a disagreement");

        assert_eq!(slices.len(), 1);
        assert_eq!(slices[0].regions.len(), 1);
        assert_eq!(slices[0].z, 0.2);
        assert_eq!(resolved.layer_height, 0.2);
        assert_eq!(resolved.sparse_fill_holder, "lightning-infill");
    }

    /// Regression: the committed config population and the committed region
    /// population are not key-identical. Measured on the painted
    /// `hole_void_classic` case, layer 0's geometry carries chain `[]` while its
    /// region-map key carries `[("material", ToolIndex(1))]`; requiring a 1:1
    /// population rejected the print with `57412` before planning.
    #[test]
    fn config_key_without_matching_region_is_accepted() {
        let regions = vec![region("object-a-region-0", 0, 0, 0.2)];
        let mut configs = vec![config_for(&regions[0], 0.45, 0.2)];
        configs[0].key.variant_chain = vec![(
            "material".to_string(),
            slicer_sdk::preparation::PreparationPaintValue::ToolIndex(1),
        )];

        let (slices, resolved) = build_planner_inputs(&regions, &configs)
            .expect("a painted config key with no geometry on that layer is not a defect");

        assert_eq!(slices.len(), 1);
        assert_eq!(slices[0].regions.len(), 1);
        assert_eq!(
            resolved
                .extensions
                .get(&canonical_width_transport_key("object-a-region-0")),
            Some(&ConfigValue::Float(0.45))
        );
    }

    #[test]
    fn supplied_layer_height_disagreement_is_57412() {
        let regions = vec![region("obj", 0, 0, 0.3)];
        let configs = vec![config_for(&regions[0], 0.45, 0.2)];

        let error = build_planner_inputs(&regions, &configs)
            .expect_err("a carried height that disagrees with the config must fail");

        assert_eq!(error.code, 57412);
        assert!(error.fatal);
        assert_eq!(
            error.message,
            "config disagrees across committed regions: layer_height"
        );
    }

    #[test]
    fn per_layer_height_disagreement_is_57412() {
        let regions = vec![region("obj", 0, 0, 0.2), region("obj", 0, 1, 0.21)];
        let configs = vec![
            config_for(&regions[0], 0.45, 0.2),
            config_for(&regions[1], 0.45, 0.2),
        ];

        let error = build_planner_inputs(&regions, &configs)
            .expect_err("two carried heights on one layer cannot both be right");

        assert_eq!(error.code, 57412);
        assert_eq!(
            error.message,
            "config disagrees across committed regions: layer_height"
        );
    }

    #[test]
    fn cross_region_line_width_difference_is_accepted() {
        let regions = vec![region("obj", 0, 0, 0.2), region("obj", 1, 0, 0.2)];
        let configs = vec![
            config_for(&regions[0], 0.45, 0.2),
            config_for(&regions[1], 0.6, 0.2),
        ];

        let (slices, resolved) = build_planner_inputs(&regions, &configs)
            .expect("line width no longer participates in planner agreement");

        assert_eq!(slices.len(), 2);
        assert_eq!(
            resolved
                .extensions
                .get(&canonical_width_transport_key("obj")),
            Some(&ConfigValue::Float(0.45)),
            "both regions consume the one object-canonical host width"
        );
    }

    #[test]
    fn zero_line_width_sentinel_is_ignored_when_host_width_is_present() {
        let regions = vec![region("obj", 0, 0, 0.2)];
        let configs = vec![config_for(&regions[0], 0.0, 0.2)];

        let (_, resolved) = build_planner_inputs(&regions, &configs)
            .expect("the host width replaces the old zero-sentinel rejection");

        assert_eq!(
            resolved
                .extensions
                .get(&canonical_width_transport_key("obj")),
            Some(&ConfigValue::Float(0.45))
        );
    }

    #[test]
    fn missing_wrong_typed_and_invalid_host_widths_are_fatal() {
        let regions = vec![region("obj", 0, 0, 0.2)];
        for transport in [
            None,
            Some(ConfigValue::String("0.45".to_string())),
            Some(ConfigValue::Float(0.0)),
            Some(ConfigValue::Float(f64::NAN)),
            Some(ConfigValue::Float(f64::INFINITY)),
        ] {
            let configs = vec![config_for_with_transport(&regions[0], 0.45, 0.2, transport)];
            let error = build_planner_inputs(&regions, &configs)
                .expect_err("an absent or unusable host width must fail preparation");
            assert_eq!(error.code, 57412);
            assert!(error.fatal);
            assert!(error.message.contains("canonical lightning width"));
        }
    }

    #[test]
    fn empty_preparation_does_not_require_a_host_width() {
        let (slices, resolved) =
            build_planner_inputs(&[], &[]).expect("empty preparation remains lazy");
        assert!(slices.is_empty());
        assert!(resolved.extensions.is_empty());
        assert_eq!(resolved.sparse_fill_holder, "lightning-infill");
    }
}
