//! AC-5 / AC-6 / AC-7 — Phase 5 (`cut_segmented_layers`) integration gates.
//!
//! These slice `cube_4color.3mf` with non-default MMU config injected via a JSON
//! config file and assert the geometric effect of Phase 5:
//!   - AC-5: `mmu_segmented_region_max_width` erodes painted variant regions, so
//!     the geometry changes versus the default (un-eroded) slice.
//!   - AC-6: `mmu_segmented_region_interlocking_depth` erodes EVEN layers only,
//!     so it differs both from the default AND from a uniform width erosion of
//!     every layer (the even/odd alternation in the kernel).
//!   - AC-7: `interlocking_beam = true` skips Phase 5 at the
//!     driver, so the geometry is byte-identical to the default despite non-zero
//!     width/depth.
//!   - Ticket 150: width limiting must return the eroded interior to BASE, not
//!     let it belong to no region (sparse/internal fill and total extrusion
//!     conservation at a non-default width).
//!
//! Comparisons use MOTION lines only (`G0`/`G1`): setting a config key adds it to
//! the gcode CONFIG_BLOCK header, which would change a whole-file hash even when
//! the toolpath is identical (AC-7), so the header is intentionally excluded.

#![allow(missing_docs)]
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;

use slicer_runtime::{run_slice, SliceRunOptions};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must be resolvable")
}

fn cube_4color_path() -> PathBuf {
    workspace_root().join("resources").join("cube_4color.3mf")
}

fn core_modules_dir() -> PathBuf {
    workspace_root().join("modules").join("core-modules")
}

/// Slice `cube_4color.3mf` with an optional JSON config override; return gcode.
/// `name` disambiguates the temporary config file per call.
pub(crate) fn slice_cube(name: &str, config_json: Option<&str>) -> String {
    let model = cube_4color_path();
    assert!(model.exists(), "fixture missing: {}", model.display());

    let config_path = config_json.map(|json| {
        let p = std::env::temp_dir().join(format!("p96_phase5_{name}.json"));
        std::fs::write(&p, json).expect("write temp config");
        p
    });

    let mesh = Arc::new(
        slicer_model_io::load_model(&model)
            .unwrap_or_else(|e| panic!("load_model({}) failed: {e}", model.display())),
    );
    let opts = SliceRunOptions {
        mesh,
        model_label: "cube_4color".to_string(),
        config_path,
        module_dirs: vec![core_modules_dir()],
        no_default_module_paths: true,
        // omitted options retain their quiet Default values.
        ..Default::default()
    };
    run_slice(opts)
        .unwrap_or_else(|e| panic!("run_slice failed: {e}"))
        .gcode_text
}

/// Toolpath motion lines only (`G0`/`G1`), excluding header/config/comments.
pub(crate) fn motion(gcode: &str) -> Vec<String> {
    gcode
        .lines()
        .map(|l| l.trim())
        .filter(|l| l.starts_with("G0 ") || l.starts_with("G1 "))
        .map(|l| l.to_string())
        .collect()
}

/// Sum relative-E extrusion per `;TYPE:` role.
///
/// `cube_4color.3mf` slices with `M83` (relative extrusion), so each `E` token
/// is the amount deposited on that move. The guard below makes an absolute-E
/// change fail loudly instead of silently turning this measurement into a
/// meaningless sum of absolute positions.
fn extrusion_by_type(gcode: &str) -> std::collections::BTreeMap<String, f64> {
    assert!(
        gcode.lines().any(|line| line.trim() == "M83"),
        "measurement requires relative extrusion (M83) in the sliced G-code"
    );
    let mut totals: std::collections::BTreeMap<String, f64> = std::collections::BTreeMap::new();
    let mut current: Option<String> = None;
    for line in gcode.lines() {
        let line = line.trim();
        if let Some(role) = line.strip_prefix(";TYPE:") {
            current = Some(role.to_string());
            continue;
        }
        if !(line.starts_with("G0 ") || line.starts_with("G1 ")) {
            continue;
        }
        let Some(role) = current.as_ref() else {
            continue;
        };
        if let Some(extrusion) = line
            .split_whitespace()
            .find_map(|token| token.strip_prefix('E'))
            .and_then(|value| value.parse::<f64>().ok())
        {
            *totals.entry(role.clone()).or_insert(0.0) += extrusion.abs();
        }
    }
    totals
}

/// AC-5 — width limiting erodes painted variant regions (geometry changes).
#[test]
fn cube_4color_phase5_width_limit_bands() {
    let default_g = slice_cube("ac5_default", None);
    let width_g = slice_cube(
        "ac5_width2",
        Some(r#"{"mmu_segmented_region_max_width": 2.0}"#),
    );

    assert_ne!(
        motion(&default_g),
        motion(&width_g),
        "mmu_segmented_region_max_width=2.0 must change the sliced toolpath: \
         Phase 5 erodes each painted variant region by the configured width."
    );
}

/// AC-6 — interlocking depth erodes EVEN layers only (alternation), so it differs
/// from both the default slice AND a uniform all-layer width erosion.
#[test]
fn cube_4color_phase5_interlocking_alternates() {
    let default_g = slice_cube("ac6_default", None);
    let depth_g = slice_cube(
        "ac6_depth05",
        Some(r#"{"mmu_segmented_region_interlocking_depth": 0.5}"#),
    );
    let width_g = slice_cube(
        "ac6_width05",
        Some(r#"{"mmu_segmented_region_max_width": 0.5}"#),
    );

    assert_ne!(
        motion(&default_g),
        motion(&depth_g),
        "interlocking_depth=0.5 must change the toolpath (Phase 5 active)."
    );
    assert_ne!(
        motion(&depth_g),
        motion(&width_g),
        "interlocking_depth (even layers only) must differ from uniform width \
         (all layers) — proving the even/odd alternation in cut_segmented_layers."
    );
}

/// AC-7 — `interlocking_beam = true` skips Phase 5 at the driver: geometry is
/// byte-identical to the default despite non-zero width/depth.
#[test]
fn cube_4color_phase5_interlocking_beam_skips_phase5() {
    let default_g = slice_cube("ac7_default", None);
    // `interlocking_depth = 0` disables the now-shipped
    // `com.core.interlocking-beams` beam structure module at its enabling gate
    // so this test isolates Phase 5's driver-level `interlocking_beam` skip
    // (AC-18 separately proves non-zero interlocking depth changes toolpaths).
    let beam_g = slice_cube(
        "ac7_beam",
        Some(
            r#"{"mmu_segmented_region_max_width": 2.0, "mmu_segmented_region_interlocking_depth": 0.5, "interlocking_beam": true, "interlocking_depth": 0}"#,
        ),
    );

    assert_eq!(
        motion(&default_g),
        motion(&beam_g),
        "interlocking_beam=true must skip Phase 5 at the driver, so the toolpath \
         is identical to the default slice even with non-zero width/depth \
         (OrcaSlicer parity, MultiMaterialSegmentation.cpp:2452)."
    );
}

/// Ticket 150 — the width limit must return the eroded interior to BASE.
///
/// Before the fix, eroding every painted chain left the interior belonging to
/// no region: on this fixture the sparse infill collapsed from ~1568 mm to
/// ~55 mm and internal solid infill from ~198 mm to ~70 mm at width 0.5 mm.
/// The fix makes BASE absorb `painted_before − painted_after`, restoring the
/// interior fill and conserving extruded material.
#[test]
fn cube_4color_phase5_width_limit_returns_interior_to_base() {
    let default_g = slice_cube("ac8_default", None);
    let width_g = slice_cube(
        "ac8_width05",
        Some(r#"{"mmu_segmented_region_max_width": 0.5}"#),
    );

    let default_types = extrusion_by_type(&default_g);
    let width_types = extrusion_by_type(&width_g);
    let get =
        |map: &std::collections::BTreeMap<String, f64>, key: &str| *map.get(key).unwrap_or(&0.0);

    let sparse_default = get(&default_types, "Sparse infill");
    let sparse_width = get(&width_types, "Sparse infill");
    let internal_default = get(&default_types, "Internal solid infill");
    let internal_width = get(&width_types, "Internal solid infill");
    let total = |map: &std::collections::BTreeMap<String, f64>| {
        map.iter()
            .filter(|(role, _)| role.as_str() != "Prime tower")
            .map(|(_, length)| *length)
            .sum::<f64>()
    };
    let total_default = total(&default_types);
    let total_width = total(&width_types);

    assert!(sparse_default > 0.0 && internal_default > 0.0);
    assert!(
        sparse_width >= 0.5 * sparse_default,
        "eroded interior must return to BASE: sparse infill {sparse_width:.2} mm \
         vs default {sparse_default:.2} mm"
    );
    assert!(
        internal_width >= 0.75 * internal_default,
        "eroded interior must return to BASE: internal solid infill \
         {internal_width:.2} mm vs default {internal_default:.2} mm"
    );
    assert!(
        total_width >= 0.95 * total_default,
        "Phase 5 must conserve extruded material: total {total_width:.2} mm \
         vs default {total_default:.2} mm"
    );
}
