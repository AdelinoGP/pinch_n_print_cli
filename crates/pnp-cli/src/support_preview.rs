#![allow(missing_docs)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use slicer_ir::{
    ConfigValue, ExPolygon, GlobalLayer, SupportGeometryIR, SupportPlanIR, SupportPlanRole,
};

#[derive(Debug, Serialize)]
pub struct SupportPreviewDoc {
    pub schema_version: String,
    pub units: String,
    pub layer_count: u32,
    pub skipped_intermediate_entries: u32,
    pub layers: Vec<SupportPreviewLayer>,
}

#[derive(Debug, Serialize)]
pub struct SupportPreviewLayer {
    pub layer_index: u32,
    pub z_mm: f64,
    pub support: Vec<SupportPreviewExPolygon>,
    /// Actual support structures (SupportPlanIR `SupportBody` role regions)
    /// at this layer, schema 1.1.0. Always emitted (possibly empty) so
    /// consumers can distinguish "no supports" from "old document"; the
    /// 1.0.0 `support` field carries the model's own cross-sections at
    /// support layers (coarse outlines of where supports attach).
    pub support_body: Vec<SupportPreviewExPolygon>,
    /// Interface role regions (SupportPlanIR `TopInterface`/`BaseInterface`/
    /// `BottomInterface`) at this layer, schema 1.2.0 — where the support
    /// meets the model and the bed. Always emitted (possibly empty) so
    /// consumers can distinguish "no interface" from "old document".
    pub support_interface: Vec<SupportPreviewExPolygon>,
}

#[derive(Debug, Serialize)]
pub struct SupportPreviewExPolygon {
    pub contour: Vec<[f64; 2]>,
    pub holes: Vec<Vec<[f64; 2]>>,
}

pub fn run_support_preview(
    input: &Path,
    output: &Path,
    config: Option<&Path>,
    module_dirs: &[PathBuf],
    no_default_module_paths: bool,
) -> Result<(), String> {
    let doc = support_preview_doc(input, config, module_dirs, no_default_module_paths)?;
    let serialized = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("failed to serialize preview: {e}"))?;
    let temporary = output.with_extension("tmp");
    fs::write(&temporary, serialized.as_bytes()).map_err(|e| {
        format!(
            "failed to write temporary output {}: {e}",
            temporary.display()
        )
    })?;
    fs::rename(&temporary, output).map_err(|e| {
        format!(
            "failed to finalize output {} from {}: {e}",
            output.display(),
            temporary.display()
        )
    })?;
    Ok(())
}

/// Build the support-geometry preview document in memory.
pub fn support_preview_doc(
    input: &Path,
    config: Option<&Path>,
    module_dirs: &[PathBuf],
    no_default_module_paths: bool,
) -> Result<SupportPreviewDoc, String> {
    if !input.exists() {
        return Err(format!("input path does not exist: {}", input.display()));
    }

    let mesh = slicer_model_io::load_model(input)
        .map_err(|e| format!("failed to load model {}: {e}", input.display()))?;
    let mut config_source = match config {
        Some(path) => {
            let text = fs::read_to_string(path)
                .map_err(|e| format!("failed to read config {}: {e}", path.display()))?;
            slicer_runtime::parse_cli_config_source(&text)
                .map_err(|e| format!("failed to parse config {}: {e}", path.display()))?
        }
        None => HashMap::new(),
    };
    // Seed the model's authored config (the 3MF project_settings.config
    // sidecar the GUI merges its translated config into) as defaults, exactly
    // like the slice path (slicer-runtime::run_slice): an explicit --config
    // file wins, the sidecar fills every other key.
    if let Some(sidecar) = slicer_model_io::read_3mf_project_settings(input) {
        for (key, value) in sidecar {
            config_source.entry(key).or_insert(value);
        }
    }
    let support_enabled = !matches!(
        config_source.get("enable_support"),
        Some(ConfigValue::Bool(false))
    );

    let ctx = slicer_runtime::prepare_prepass_context(
        Arc::new(mesh),
        config_source,
        Vec::new(),
        module_dirs,
        no_default_module_paths,
        false,
    )
    .map_err(|e| e.to_string())?;

    let doc = match (
        support_enabled,
        ctx.blackboard.support_geometry(),
        ctx.blackboard.support_plan().cloned(),
    ) {
        (false, _, _) => SupportPreviewDoc {
            schema_version: "1.2.0".to_owned(),
            units: "mm".to_owned(),
            layer_count: ctx.plan.global_layers.len() as u32,
            skipped_intermediate_entries: 0,
            layers: Vec::new(),
        },
        (true, Some(geometry), Some(plan)) => {
            build_preview_doc(geometry, &plan, ctx.plan.global_layers.as_ref())
        }
        // A committed plan is the normal prepass outcome; fall back to an
        // empty plan (no support_body) rather than fail when a planner
        // module did not run.
        (true, Some(geometry), None) => build_preview_doc(
            geometry,
            &SupportPlanIR::default(),
            ctx.plan.global_layers.as_ref(),
        ),
        (true, None, _) => SupportPreviewDoc {
            schema_version: "1.2.0".to_owned(),
            units: "mm".to_owned(),
            layer_count: ctx.plan.global_layers.len() as u32,
            skipped_intermediate_entries: 0,
            layers: Vec::new(),
        },
    };

    Ok(doc)
}

pub fn build_preview_doc(
    geometry: &SupportGeometryIR,
    plan: &SupportPlanIR,
    global_layers: &[GlobalLayer],
) -> SupportPreviewDoc {
    let mut entries: Vec<_> = geometry.entries.iter().collect();
    entries.sort_by(|(left, _), (right, _)| {
        left.global_support_layer_index
            .cmp(&right.global_support_layer_index)
            .then_with(|| left.object_id.cmp(&right.object_id))
            .then_with(|| left.region_id.cmp(&right.region_id))
    });

    let mut layers = Vec::new();
    let mut skipped_intermediate_entries = 0;

    for (key, polygons) in entries {
        if key.global_support_layer_index == u32::MAX {
            skipped_intermediate_entries += 1;
            continue;
        }

        let layer_index = key.global_support_layer_index;
        let Some(global_layer) = global_layers.get(layer_index as usize) else {
            eprintln!(
                "warning: skipping support geometry entry for out-of-range layer index {layer_index}"
            );
            continue;
        };

        if layers
            .last()
            .is_none_or(|layer: &SupportPreviewLayer| layer.layer_index != layer_index)
        {
            layers.push(SupportPreviewLayer {
                layer_index,
                z_mm: global_layer.z as f64,
                support: Vec::new(),
                support_body: Vec::new(),
                support_interface: Vec::new(),
            });
        }

        let layer = layers
            .last_mut()
            .expect("a support preview layer was just created or already exists");
        layer
            .support
            .extend(polygons.iter().map(|polygon| preview_expolygon(polygon)));
    }

    // Schema 1.1.0: the actual support structures, taken from the committed
    // SupportPlanIR `SupportBody` role regions (the tree/traditional support
    // cross-sections at each layer). Raft prefix entries (negative layer
    // index) carry no geometry and are skipped.
    let body_by_layer = role_regions_by_layer(plan, |role| role == SupportPlanRole::SupportBody);
    for (layer_index, body) in body_by_layer {
        if let Some(layer) = layers
            .iter_mut()
            .find(|layer| layer.layer_index == layer_index)
        {
            layer.support_body = body;
        } else if let Some(global_layer) = global_layers.get(layer_index as usize) {
            layers.push(SupportPreviewLayer {
                layer_index,
                z_mm: global_layer.z as f64,
                support: Vec::new(),
                support_body: body,
                support_interface: Vec::new(),
            });
        }
    }

    // Schema 1.2.0: the interface role regions (top/base/bottom interface) —
    // where the support meets the model and the bed. Same per-layer shape as
    // support_body; the fork renders them as a distinct band.
    let interface_by_layer = role_regions_by_layer(plan, |role| {
        matches!(
            role,
            SupportPlanRole::TopInterface
                | SupportPlanRole::BaseInterface
                | SupportPlanRole::BottomInterface
        )
    });
    for (layer_index, interface) in interface_by_layer {
        if let Some(layer) = layers
            .iter_mut()
            .find(|layer| layer.layer_index == layer_index)
        {
            layer.support_interface = interface;
        } else if let Some(global_layer) = global_layers.get(layer_index as usize) {
            layers.push(SupportPreviewLayer {
                layer_index,
                z_mm: global_layer.z as f64,
                support: Vec::new(),
                support_body: Vec::new(),
                support_interface: interface,
            });
        }
    }

    layers.sort_by_key(|layer| layer.layer_index);

    SupportPreviewDoc {
        schema_version: "1.2.0".to_owned(),
        units: "mm".to_owned(),
        layer_count: global_layers.len() as u32,
        skipped_intermediate_entries,
        layers,
    }
}

/// Collect the role regions matching `predicate` from a committed plan into a
/// per-layer map, skipping raft prefix entries (negative layer index), which
/// carry no geometry.
fn role_regions_by_layer(
    plan: &SupportPlanIR,
    predicate: impl Fn(SupportPlanRole) -> bool,
) -> HashMap<u32, Vec<SupportPreviewExPolygon>> {
    let mut by_layer: HashMap<u32, Vec<SupportPreviewExPolygon>> = HashMap::new();
    for entry in &plan.entries {
        if entry.global_layer_index < 0 {
            continue;
        }
        let layer_index = entry.global_layer_index as u32;
        for role in &entry.roles {
            if predicate(role.role) {
                by_layer
                    .entry(layer_index)
                    .or_default()
                    .extend(role.regions.iter().map(preview_expolygon));
            }
        }
    }
    by_layer
}

fn preview_expolygon(polygon: &ExPolygon) -> SupportPreviewExPolygon {
    let to_mm = |points: &[slicer_ir::Point2]| {
        points
            .iter()
            .map(|point| {
                let (x, y) = point.to_mm();
                [x as f64, y as f64]
            })
            .collect()
    };

    SupportPreviewExPolygon {
        contour: to_mm(&polygon.contour.points),
        holes: polygon
            .holes
            .iter()
            .map(|hole| to_mm(&hole.points))
            .collect(),
    }
}
