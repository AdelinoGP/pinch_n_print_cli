//! Packet 60, Step 4 (D3 / AC-12): bridge-classifier relocation measurement.
//!
//! Before packet 60, `PrePass::Slice` classified unsupported bottoms with
//! `classify_unsupported_bridge_areas` over the object's **raw, pre-closing**
//! cross-sections (current and previous plan-order layer, from
//! `batch_slice_objects_by_layer`), clipped to `region.infill_areas`. Packet 60
//! relocates it to `PrePass::ShellClassification`, where it reads canonical
//! `PrintObject::detect_surfaces_type`'s inputs instead: the current layer's
//! post-closing `region.polygons` and the previous layer's
//! `SliceIR::object_reference_footprint`
//! (`classify_unsupported_bridges_in_slices`).
//!
//! This test runs both wirings over the same `PrePass::Slice` output of a real
//! prepass (`resources/calicat.stl`, `resources/cube_4color.3mf`) at default
//! config and at `slice_closing_radius = 0`, compares `bridge_areas`,
//! `is_bridge` and `bridge_orientation_deg` per region, and writes the delta
//! table to `target/scratch/orca-diff-60/step4_delta_table.md`.
//!
//! The falsifiable claim (AC-12, second half): with `slice_closing_radius = 0`
//! the post-closing polygons *are* the raw cross-sections, so the two wirings
//! must agree exactly on every region. A delta at the default closing radius is
//! permitted by D3 only in canonical's direction (confirmed separately against
//! the installed OrcaSlicer binary), so that arm records but does not assert.
//!
//! It also writes a per-field SHA-256 digest of the fully committed
//! post-prepass `Vec<SliceIR>` to
//! `target/scratch/orca-diff-60/sliceir_digest_<fixture>_<radius>.txt`, the
//! AC-12 "every other field unchanged" evidence compared before/after the
//! relocation in the closure record.
//!
//! `cargo test -p slicer-runtime --test e2e -- bridge_relocation_invariance --nocapture`

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use slicer_core::algos::prepass_slice::{
    batch_slice_objects_by_layer, classify_unsupported_bridge_areas,
    classify_unsupported_bridges_in_slices, resolve_external_perimeter_width_mm,
    update_external_bridge_orientation,
};
use slicer_core::polygon_ops::expolygon_area;
use slicer_ir::{ConfigValue, ExPolygon, ObjectId, RegionKey, RegionMapIR, SliceIR};
use slicer_runtime::builtins::prepass_slice_producer::execute_prepass_slice_all_layers;

use crate::common::model_cache::cached_load_model;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("repo root canonicalize")
}

fn scratch_dir() -> PathBuf {
    let dir = repo_root()
        .join("target")
        .join("scratch")
        .join("orca-diff-60");
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

/// Default-width fallback the pre-relocation `PrePass::Slice` used for a
/// region without a `RegionMapIR` entry.
const LEGACY_DEFAULT_WIDTH_MM: f32 = 0.4;

/// The pre-relocation wiring, reproduced verbatim: raw current / raw previous
/// plan-order cross-sections per object, clipped to the region's
/// `infill_areas`, width resolved from the region's exact (empty-chain) key.
fn classify_with_raw_inputs(
    slices: &mut [SliceIR],
    raw: &HashMap<u32, HashMap<ObjectId, Vec<ExPolygon>>>,
    plan_indices: &[u32],
    region_map: &RegionMapIR,
) {
    for (i, slice) in slices.iter_mut().enumerate() {
        let current = raw.get(&plan_indices[i]);
        let previous = i
            .checked_sub(1)
            .and_then(|prev| raw.get(&plan_indices[prev]));
        for region in &mut slice.regions {
            let key = RegionKey {
                global_layer_index: slice.global_layer_index,
                object_id: region.object_id.clone(),
                region_id: region.region_id,
                variant_chain: Vec::new(),
            };
            let width = if region_map.entries.contains_key(&key) {
                resolve_external_perimeter_width_mm(region_map.config_for(&key))
            } else {
                LEGACY_DEFAULT_WIDTH_MM
            };
            let current_raw = current
                .and_then(|m| m.get(&region.object_id))
                .cloned()
                .unwrap_or_default();
            let previous_raw = previous
                .and_then(|m| m.get(&region.object_id))
                .map(Vec::as_slice);
            classify_unsupported_bridge_areas(region, &current_raw, previous_raw, width);
        }
    }
}

/// `update_external_bridge_orientation` with the anchors
/// `commit_shell_classification_builtin` hands it: the union of the object's
/// `infill_areas` on `global_layer_index - 1`.
fn apply_orientation(slices: &mut [SliceIR]) {
    let mut lower: HashMap<(ObjectId, u32), Vec<ExPolygon>> = HashMap::new();
    let mut present: HashSet<(ObjectId, u32)> = HashSet::new();
    for slice in slices.iter() {
        for region in &slice.regions {
            present.insert((region.object_id.clone(), slice.global_layer_index));
            lower
                .entry((region.object_id.clone(), slice.global_layer_index))
                .or_default()
                .extend(region.infill_areas.iter().cloned());
        }
    }
    for slice in slices.iter_mut() {
        let layer = slice.global_layer_index;
        for region in &mut slice.regions {
            let anchors = layer
                .checked_sub(1)
                .filter(|l| present.contains(&(region.object_id.clone(), *l)))
                .and_then(|l| lower.get(&(region.object_id.clone(), l)))
                .map(Vec::as_slice);
            update_external_bridge_orientation(region, anchors);
        }
    }
}

fn area_mm2(polys: &[ExPolygon]) -> f64 {
    polys.iter().map(expolygon_area).sum::<f64>() / 1e8
}

fn sha_of<T: serde::Serialize>(value: &T) -> String {
    let bytes = serde_json::to_vec(value).expect("serialize field");
    let digest = Sha256::digest(&bytes);
    digest.iter().take(8).fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// One line per (layer, object, region, field) of the committed SliceIR.
fn digest_slice_ir(slices: &[SliceIR]) -> String {
    let mut out = String::new();
    for slice in slices {
        let _ = writeln!(
            out,
            "L{} z={} regions={}",
            slice.global_layer_index,
            slice.z,
            slice.regions.len()
        );
        for region in &slice.regions {
            let id = format!(
                "  L{} {} r{} chain={}",
                slice.global_layer_index,
                region.object_id,
                region.region_id,
                sha_of(&region.variant_chain)
            );
            let fields: [(&str, String); 16] = [
                ("polygons", sha_of(&region.polygons)),
                ("infill_areas", sha_of(&region.infill_areas)),
                (
                    "uncompensated_polygons",
                    sha_of(&region.uncompensated_polygons),
                ),
                ("nonplanar_surface", sha_of(&region.nonplanar_surface)),
                (
                    "effective_layer_height",
                    sha_of(&region.effective_layer_height),
                ),
                ("top_shell_index", sha_of(&region.top_shell_index)),
                ("bottom_shell_index", sha_of(&region.bottom_shell_index)),
                ("top_solid_fill", sha_of(&region.top_solid_fill)),
                ("bottom_solid_fill", sha_of(&region.bottom_solid_fill)),
                ("sparse_infill_area", sha_of(&region.sparse_infill_area)),
                ("internal_solid_fill", sha_of(&region.internal_solid_fill)),
                (
                    "internal_bridge_areas",
                    sha_of(&region.internal_bridge_areas),
                ),
                (
                    "internal_bridge_angles_deg",
                    sha_of(&region.internal_bridge_angles_deg),
                ),
                ("raft_fill", sha_of(&region.raft_fill)),
                ("segment_annotations", {
                    let sorted: BTreeMap<String, String> = region
                        .segment_annotations
                        .iter()
                        .map(|(k, v)| (format!("{k:?}"), sha_of(v)))
                        .collect();
                    sha_of(&sorted)
                }),
                (
                    "bridge(is,areas,deg)",
                    sha_of(&(
                        region.is_bridge,
                        &region.bridge_areas,
                        region.bridge_orientation_deg,
                    )),
                ),
            ];
            for (name, hash) in fields {
                let _ = writeln!(out, "{id} {name}={hash}");
            }
        }
    }
    out
}

struct CaseResult {
    regions: usize,
    differing_regions: usize,
    is_bridge_flips: usize,
    orientation_deltas: usize,
    raw_bridge_area_mm2: f64,
    relocated_bridge_area_mm2: f64,
    raw_bridge_regions: usize,
    relocated_bridge_regions: usize,
    rows: Vec<String>,
}

fn measure(fixture: &str, closing_radius: Option<f64>) -> CaseResult {
    let model = repo_root().join("resources").join(fixture);
    let mesh = cached_load_model(&model);
    let mut config: HashMap<String, ConfigValue> = HashMap::new();
    if let Some(r) = closing_radius {
        config.insert("slice_closing_radius".into(), ConfigValue::Float(r));
    }
    let ctx = slicer_runtime::prepare_prepass_context(
        Arc::clone(&mesh),
        config,
        Vec::new(),
        &[repo_root().join("modules").join("core-modules")],
        false,
        true,
    )
    .expect("prepass context");

    let radius_tag = closing_radius.map_or("default".to_string(), |r| format!("r{r}"));
    let fixture_tag = fixture.replace('.', "_");
    let committed = ctx.blackboard.slice_ir().expect("committed SliceIR");
    std::fs::write(
        scratch_dir().join(format!("sliceir_digest_{fixture_tag}_{radius_tag}.txt")),
        digest_slice_ir(committed),
    )
    .expect("write digest");

    // The exact `PrePass::Slice` output both wirings start from.
    let sliced = execute_prepass_slice_all_layers(&ctx.blackboard).expect("PrePass::Slice");
    let plan = ctx.blackboard.layer_plan().expect("layer plan");
    let region_map = ctx.blackboard.region_map().expect("region map");
    let plan_indices: Vec<u32> = plan.global_layers.iter().map(|l| l.index).collect();
    assert_eq!(
        plan_indices,
        sliced
            .iter()
            .map(|s| s.global_layer_index)
            .collect::<Vec<_>>(),
        "PrePass::Slice emits one SliceIR per plan layer in plan order"
    );
    let raw = batch_slice_objects_by_layer(ctx.blackboard.mesh(), &plan.global_layers, None)
        .expect("slice batch succeeds");

    let mut before = sliced.clone();
    classify_with_raw_inputs(&mut before, &raw, &plan_indices, region_map);
    apply_orientation(&mut before);

    let mut after = sliced;
    classify_unsupported_bridges_in_slices(&mut after, Some(region_map));
    apply_orientation(&mut after);

    let mut result = CaseResult {
        regions: 0,
        differing_regions: 0,
        is_bridge_flips: 0,
        orientation_deltas: 0,
        raw_bridge_area_mm2: 0.0,
        relocated_bridge_area_mm2: 0.0,
        raw_bridge_regions: 0,
        relocated_bridge_regions: 0,
        rows: Vec::new(),
    };
    for (b_slice, a_slice) in before.iter().zip(&after) {
        for (b, a) in b_slice.regions.iter().zip(&a_slice.regions) {
            result.regions += 1;
            let b_area = area_mm2(&b.bridge_areas);
            let a_area = area_mm2(&a.bridge_areas);
            result.raw_bridge_area_mm2 += b_area;
            result.relocated_bridge_area_mm2 += a_area;
            result.raw_bridge_regions += usize::from(b.is_bridge);
            result.relocated_bridge_regions += usize::from(a.is_bridge);
            let differs = b.bridge_areas != a.bridge_areas
                || b.is_bridge != a.is_bridge
                || b.bridge_orientation_deg.to_bits() != a.bridge_orientation_deg.to_bits();
            if differs {
                result.differing_regions += 1;
                result.is_bridge_flips += usize::from(b.is_bridge != a.is_bridge);
                result.orientation_deltas += usize::from(
                    b.bridge_orientation_deg.to_bits() != a.bridge_orientation_deg.to_bits(),
                );
                result.rows.push(format!(
                    "| {fixture} | {radius_tag} | {} | {:.3} | {} r{} | {} -> {} | {:.4} -> {:.4} ({:+.4}) | {:.2} -> {:.2} |",
                    b_slice.global_layer_index,
                    b_slice.z,
                    b.object_id,
                    b.region_id,
                    b.is_bridge,
                    a.is_bridge,
                    b_area,
                    a_area,
                    a_area - b_area,
                    b.bridge_orientation_deg,
                    a.bridge_orientation_deg,
                ));
            }
        }
    }
    result
}

#[test]
fn bridge_relocation_invariance_delta_table() {
    let cases: [(&str, Option<f64>); 4] = [
        ("calicat.stl", None),
        ("calicat.stl", Some(0.0)),
        ("cube_4color.3mf", None),
        ("cube_4color.3mf", Some(0.0)),
    ];
    let mut summary = String::from(
        "# Packet 60 Step 4: bridge classifier relocation delta\n\n\
         Raw = pre-relocation wiring (raw pre-closing cross-sections, current/previous).\n\
         Relocated = union of `region.polygons` vs previous-layer `object_reference_footprint`.\n\
         Both clipped to `region.infill_areas`; orientation re-derived identically for both.\n\n\
         | fixture | slice_closing_radius | regions | differing regions | is_bridge flips | orientation deltas | bridge regions raw -> relocated | total bridge area mm^2 raw -> relocated |\n\
         |---|---|---|---|---|---|---|---|\n",
    );
    let mut details = String::from(
        "\n## Differing regions\n\n\
         | fixture | radius | layer | z | object region | is_bridge | bridge area mm^2 (delta) | orientation deg |\n\
         |---|---|---|---|---|---|---|---|\n",
    );
    let mut zero_radius_deltas = Vec::new();
    for (fixture, radius) in cases {
        let r = measure(fixture, radius);
        let radius_label = radius.map_or("default (0.049)".to_string(), |v| v.to_string());
        let _ = writeln!(
            summary,
            "| {fixture} | {radius_label} | {} | {} | {} | {} | {} -> {} | {:.4} -> {:.4} |",
            r.regions,
            r.differing_regions,
            r.is_bridge_flips,
            r.orientation_deltas,
            r.raw_bridge_regions,
            r.relocated_bridge_regions,
            r.raw_bridge_area_mm2,
            r.relocated_bridge_area_mm2,
        );
        for row in &r.rows {
            let _ = writeln!(details, "{row}");
        }
        if radius == Some(0.0) && r.differing_regions > 0 {
            zero_radius_deltas.push((fixture, r.differing_regions));
        }
    }
    let table = format!("{summary}{details}");
    std::fs::write(scratch_dir().join("step4_delta_table.md"), &table).expect("write table");
    println!("{table}");
    assert!(
        zero_radius_deltas.is_empty(),
        "with slice_closing_radius = 0 the relocated classifier must reproduce the \
         raw-input classifier exactly; differing regions per fixture: {zero_radius_deltas:?}"
    );
}

/// Binary STL of axis-aligned boxes `(x0, y0, z0, x1, y1, z1)` in mm.
fn write_boxes_stl(path: &std::path::Path, boxes: &[(f32, f32, f32, f32, f32, f32)]) {
    let mut triangles: Vec<[[f32; 3]; 3]> = Vec::new();
    for &(x0, y0, z0, x1, y1, z1) in boxes {
        let v = [
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y1, z0],
            [x0, y1, z0],
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
        ];
        for [a, b, c] in [
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ] {
            triangles.push([v[a], v[b], v[c]]);
        }
    }
    let mut bytes = vec![0_u8; 80];
    bytes.extend((triangles.len() as u32).to_le_bytes());
    for triangle in &triangles {
        bytes.extend([0_u8; 12]);
        for vertex in triangle {
            for coordinate in vertex {
                bytes.extend(coordinate.to_le_bytes());
            }
        }
        bytes.extend([0_u8; 2]);
    }
    std::fs::write(path, bytes).expect("write stl");
}

/// Layer-1 bridge area (mm²) of the comb model at `closing_radius`:
/// `(raw-input wiring, committed relocated classification)`.
fn comb_layer_1_bridge_mm2(model: &std::path::Path, closing_radius: f64) -> (f64, f64) {
    let mesh = Arc::new(slicer_model_io::load_model(model).expect("load comb"));
    let config = HashMap::from([(
        "slice_closing_radius".to_owned(),
        ConfigValue::Float(closing_radius),
    )]);
    let ctx = slicer_runtime::prepare_prepass_context(
        mesh,
        config,
        Vec::new(),
        &[repo_root().join("modules").join("core-modules")],
        false,
        true,
    )
    .expect("prepass context");
    let committed = ctx.blackboard.slice_ir().expect("committed SliceIR");
    let relocated = committed[1]
        .regions
        .iter()
        .map(|region| area_mm2(&region.bridge_areas))
        .sum();

    let plan = ctx.blackboard.layer_plan().expect("layer plan");
    let region_map = ctx.blackboard.region_map().expect("region map");
    let plan_indices: Vec<u32> = plan.global_layers.iter().map(|l| l.index).collect();
    let raw = batch_slice_objects_by_layer(ctx.blackboard.mesh(), &plan.global_layers, None)
        .expect("slice batch succeeds");
    let mut before = execute_prepass_slice_all_layers(&ctx.blackboard).expect("PrePass::Slice");
    classify_with_raw_inputs(&mut before, &raw, &plan_indices, region_map);
    let raw_area = before[1]
        .regions
        .iter()
        .map(|region| area_mm2(&region.bridge_areas))
        .sum();
    (raw_area, relocated)
}

/// D3's canonical-direction case, pinned from the Rule 8 differential.
///
/// A comb of ten 1 x 10 mm teeth separated by 0.15 mm slots (z 0..0.2) under a
/// solid block (z 0.2..3). With `slice_closing_radius = 0.1` the slots close
/// in layer 0 (0.15 < 2 × 0.1), so canonical `detect_surfaces_type` — diffing
/// layer 1 against the *post-closing* `lower_layer->lslices` — finds no
/// unsupported bottom. Installed OrcaSlicer 2.5.1 (Custom "MyKlipper 0.4
/// nozzle" / "0.20mm Standard" presets) prints no `;TYPE:Bridge` on layer 1 at
/// 0.1 and 187.4 mm of it at 0 and 0.049; evidence under
/// `target/scratch/orca-diff-60/rule8/`.
///
/// The pre-packet-60 raw-input wiring still reports the nine open slots at 0.1;
/// the relocated classifier must not. At 0 both report the nine
/// `0.15 − 0.0002` mm strips (the lower set grows by one unit on each side):
/// `9 × 0.1498 × 10 = 13.482 mm²`.
#[test]
fn bridge_relocation_closed_lower_slot_is_not_a_bridge() {
    let dir = tempfile::tempdir().expect("tempdir");
    let model = dir.path().join("comb_gap0p15.stl");
    let mut boxes = Vec::new();
    let mut x = 0.0_f32;
    for tooth in 0..10 {
        boxes.push((x, 0.0, 0.0, x + 1.0, 10.0, 0.2));
        x += 1.0 + if tooth < 9 { 0.15 } else { 0.0 };
    }
    boxes.push((0.0, 0.0, 0.2, x, 10.0, 3.0));
    write_boxes_stl(&model, &boxes);

    let slots_mm2 = 9.0 * (0.15 - 0.0002) * 10.0;
    let (raw_open, relocated_open) = comb_layer_1_bridge_mm2(&model, 0.0);
    assert!(
        (raw_open - slots_mm2).abs() < 0.05 && (relocated_open - slots_mm2).abs() < 0.05,
        "closing radius 0: both wirings bridge the nine open slots ({slots_mm2:.3} mm²), \
         got raw {raw_open:.4}, relocated {relocated_open:.4}"
    );
    let (raw_closed, relocated_closed) = comb_layer_1_bridge_mm2(&model, 0.1);
    assert!(
        (raw_closed - slots_mm2).abs() < 0.05,
        "fixture precondition: the raw-input wiring still sees the slots at 0.1, got {raw_closed:.4}"
    );
    assert_eq!(
        relocated_closed, 0.0,
        "closing radius 0.1 closes the slots in layer 0; canonical (and the installed \
         OrcaSlicer) bridge nothing on layer 1"
    );
}
