//! Structural parity comparator for native-vs-wasm dispatch contract tests.
//!
//! ADR-0042: parity gates are structural invariants over a tolerance, never
//! byte equality of floats. ADR-0056 Decision item 4: the native/wasm parity
//! gate is structural, not byte-equal. This module is self-tested by
//! `contract/parity_invariants_selftest_tdd.rs` before any pilot module is
//! compared, so it cannot certify a broken path vacuously.

use slicer_ir::slice_ir::InfillRaftRegion;
use slicer_ir::{
    ExPolygon, ExtrusionPath3D, GCodeCommand, InfillIR, InfillRegion, LayerCollectionIR,
    LayerPlanIR, LayerStageCommit, PaintValue, PathOptimizationCommit, PerimeterIR,
    PerimeterRegion, Point3WithWidth, Polygon, RetractSpec, SeamPlanEntry, SeamPlanIR, SupportIR,
    SupportPlanEntry, SupportPlanIR, SupportPlanRoleRegion, SupportPlanSkeleton, TravelMoveDest,
    WallLoop,
};
use slicer_runtime::PrepassStageOutput;

/// Tolerances for the structural parity gate. No float is ever compared with
/// `==`; every comparison is within one of these tolerances.
#[derive(Debug, Clone, Copy)]
pub struct ParityTolerance {
    /// Per-coordinate (and per-width) tolerance in millimeters.
    pub coord_mm: f32,
    /// Loop-closure tolerance in millimeters (first ≈ last point, XY).
    pub closure_mm: f32,
    /// Upper bound on any bead width as a multiple of the loop's optimal width.
    pub max_bead_width_factor: f32,
}

impl Default for ParityTolerance {
    fn default() -> Self {
        Self {
            coord_mm: 1e-3,
            closure_mm: 1e-3,
            max_bead_width_factor: 2.0,
        }
    }
}

// ── Layer family: LayerStageCommit::Perimeters ─────────────────────────────

/// Structural parity gate for the per-layer commit family. Both commits must
/// be `LayerStageCommit::Perimeters`; a variant mismatch is itself a parity
/// failure. Returns `Err` naming the first violated invariant.
pub fn assert_parity_structural(
    native: &LayerStageCommit,
    wasm: &LayerStageCommit,
    tol: ParityTolerance,
    optimal_width_mm: f32,
) -> Result<(), String> {
    match (native, wasm) {
        (LayerStageCommit::Perimeters(n), LayerStageCommit::Perimeters(w)) => {
            compare_perimeter_ir(n, w, &tol, optimal_width_mm)
        }
        (
            LayerStageCommit::PerimetersPostProcess(n),
            LayerStageCommit::PerimetersPostProcess(w),
        ) => match (n, w) {
            (Some(n_ir), Some(w_ir)) => compare_perimeter_ir(n_ir, w_ir, &tol, optimal_width_mm),
            (None, None) => Ok(()),
            _ => Err(format!(
                "perimeters-postprocess Some/None mismatch: native={} wasm={}",
                option_state(n),
                option_state(w)
            )),
        },
        (LayerStageCommit::Infill(n), LayerStageCommit::Infill(w))
        | (LayerStageCommit::InfillPostProcess(n), LayerStageCommit::InfillPostProcess(w)) => {
            compare_infill_ir(n, w, &tol)
        }
        (LayerStageCommit::Support(n), LayerStageCommit::Support(w))
        | (LayerStageCommit::SupportPostProcess(n), LayerStageCommit::SupportPostProcess(w)) => {
            compare_support_ir(n, w, &tol)
        }
        (LayerStageCommit::PathOptimization(n), LayerStageCommit::PathOptimization(w)) => {
            compare_path_optimization(n, w, &tol)
        }
        _ => Err(format!(
            "variant mismatch: native={} wasm={} \
             (assert_parity_structural requires the same LayerStageCommit variant on both paths)",
            commit_variant_name(native),
            commit_variant_name(wasm)
        )),
    }
}

/// Structural parity gate for emitted G-code command sequences. Command kinds
/// and order are exact; numeric parameters use `tol.coord_mm`.
pub fn assert_gcode_sequence_parity_structural(
    native: &[GCodeCommand],
    wasm: &[GCodeCommand],
    tol: ParityTolerance,
) -> Result<(), String> {
    if native.len() != wasm.len() {
        return Err(format!(
            "gcode command count mismatch: native={} wasm={}",
            native.len(),
            wasm.len()
        ));
    }
    for (index, (n, w)) in native.iter().zip(wasm).enumerate() {
        compare_gcode_command(n, w, index, tol.coord_mm)?;
    }
    Ok(())
}

fn compare_path_optimization(
    native: &PathOptimizationCommit,
    wasm: &PathOptimizationCommit,
    tol: &ParityTolerance,
) -> Result<(), String> {
    if native.tool_changes != wasm.tool_changes {
        return Err(format!(
            "tool_changes mismatch: native={:?} wasm={:?}",
            native.tool_changes, wasm.tool_changes
        ));
    }
    compare_f32_slice(&native.z_hops, &wasm.z_hops, tol.coord_mm, "z_hops")?;
    if native.annotations != wasm.annotations {
        return Err(format!(
            "annotations mismatch: native={:?} wasm={:?}",
            native.annotations, wasm.annotations
        ));
    }
    if native.retracts.len() != wasm.retracts.len() {
        return Err(format!(
            "retracts count mismatch: native={} wasm={}",
            native.retracts.len(),
            wasm.retracts.len()
        ));
    }
    for (index, (n, w)) in native.retracts.iter().zip(&wasm.retracts).enumerate() {
        compare_retract(n, w, index, tol.coord_mm)?;
    }
    if native.travel_moves.len() != wasm.travel_moves.len() {
        return Err(format!(
            "travel_moves count mismatch: native={} wasm={}",
            native.travel_moves.len(),
            wasm.travel_moves.len()
        ));
    }
    for (index, (n, w)) in native
        .travel_moves
        .iter()
        .zip(&wasm.travel_moves)
        .enumerate()
    {
        compare_travel(n, w, index, tol.coord_mm)?;
    }
    if native.order_proposal != wasm.order_proposal {
        return Err(format!(
            "order_proposal mismatch: native={:?} wasm={:?}",
            native.order_proposal, wasm.order_proposal
        ));
    }
    Ok(())
}

fn compare_f32_slice(
    native: &[f32],
    wasm: &[f32],
    tolerance: f32,
    name: &str,
) -> Result<(), String> {
    if native.len() != wasm.len() {
        return Err(format!(
            "{name} count mismatch: native={} wasm={}",
            native.len(),
            wasm.len()
        ));
    }
    for (index, (n, w)) in native.iter().zip(wasm).enumerate() {
        if (*n - *w).abs() > tolerance {
            return Err(format!(
                "{name} mismatch at index {index}: native={n} wasm={w}"
            ));
        }
    }
    Ok(())
}

fn compare_retract(
    native: &RetractSpec,
    wasm: &RetractSpec,
    index: usize,
    tolerance: f32,
) -> Result<(), String> {
    if (native.length - wasm.length).abs() > tolerance
        || (native.speed - wasm.speed).abs() > tolerance
    {
        return Err(format!(
            "retracts mismatch at index {index}: native={native:?} wasm={wasm:?}"
        ));
    }
    if native.is_unretract != wasm.is_unretract || native.mode != wasm.mode {
        return Err(format!(
            "retracts mode mismatch at index {index}: native={native:?} wasm={wasm:?}"
        ));
    }
    Ok(())
}

fn compare_travel(
    native: &TravelMoveDest,
    wasm: &TravelMoveDest,
    index: usize,
    tolerance: f32,
) -> Result<(), String> {
    for (name, n, w) in [
        ("x", native.x, wasm.x),
        ("y", native.y, wasm.y),
        ("z", native.z, wasm.z),
        ("f", native.f, wasm.f),
    ] {
        match (n, w) {
            (Some(n), Some(w)) if (n - w).abs() <= tolerance => {}
            (None, None) => {}
            _ => {
                return Err(format!(
                    "travel_moves {name} mismatch at index {index}: native={n:?} wasm={w:?}"
                ))
            }
        }
    }
    Ok(())
}

fn compare_gcode_command(
    native: &GCodeCommand,
    wasm: &GCodeCommand,
    index: usize,
    tolerance: f32,
) -> Result<(), String> {
    let mismatch = || {
        Err(format!(
            "gcode command kind mismatch at index {index}: native={native:?} wasm={wasm:?}"
        ))
    };
    match (native, wasm) {
        (
            GCodeCommand::Move {
                x: nx,
                y: ny,
                z: nz,
                e: ne,
                f: nf,
                role: nr,
            },
            GCodeCommand::Move {
                x: wx,
                y: wy,
                z: wz,
                e: we,
                f: wf,
                role: wr,
            },
        ) => {
            for (name, n, w) in [
                ("x", nx, wx),
                ("y", ny, wy),
                ("z", nz, wz),
                ("e", ne, we),
                ("f", nf, wf),
            ] {
                compare_optional_float(n, w, tolerance, index, name)?;
            }
            if nr != wr {
                return mismatch();
            }
        }
        (
            GCodeCommand::Retract {
                length: nl,
                speed: ns,
                mode: nm,
            },
            GCodeCommand::Retract {
                length: wl,
                speed: ws,
                mode: wm,
            },
        )
        | (
            GCodeCommand::Unretract {
                length: nl,
                speed: ns,
                mode: nm,
            },
            GCodeCommand::Unretract {
                length: wl,
                speed: ws,
                mode: wm,
            },
        ) => {
            compare_float(nl, wl, tolerance, index, "length")?;
            compare_float(ns, ws, tolerance, index, "speed")?;
            if nm != wm {
                return mismatch();
            }
        }
        (GCodeCommand::FanSpeed { value: n }, GCodeCommand::FanSpeed { value: w }) if n == w => {}
        (
            GCodeCommand::Temperature {
                tool: nt,
                celsius: nc,
                wait: nw,
            },
            GCodeCommand::Temperature {
                tool: wt,
                celsius: wc,
                wait: ww,
            },
        ) => {
            if nt != wt || nw != ww {
                return mismatch();
            }
            compare_float(nc, wc, tolerance, index, "celsius")?;
        }
        (
            GCodeCommand::ToolChange {
                after_entity_index: na,
                from: nf,
                to: nt,
            },
            GCodeCommand::ToolChange {
                after_entity_index: wa,
                from: wf,
                to: wt,
            },
        ) if na == wa && nf == wf && nt == wt => {}
        (GCodeCommand::Comment { text: n }, GCodeCommand::Comment { text: w }) if n == w => {}
        (GCodeCommand::Raw { text: n }, GCodeCommand::Raw { text: w }) if n == w => {}
        (
            GCodeCommand::ExtrusionMode { absolute: n },
            GCodeCommand::ExtrusionMode { absolute: w },
        ) if n == w => {}
        _ => return mismatch(),
    }
    Ok(())
}

fn compare_float(
    native: &f32,
    wasm: &f32,
    tolerance: f32,
    index: usize,
    name: &str,
) -> Result<(), String> {
    if (*native - *wasm).abs() > tolerance {
        Err(format!(
            "gcode {name} mismatch at index {index}: native={native} wasm={wasm}"
        ))
    } else {
        Ok(())
    }
}

fn compare_optional_float(
    native: &Option<f32>,
    wasm: &Option<f32>,
    tolerance: f32,
    index: usize,
    name: &str,
) -> Result<(), String> {
    match (native, wasm) {
        (Some(n), Some(w)) => compare_float(n, w, tolerance, index, name),
        (None, None) => Ok(()),
        _ => Err(format!(
            "gcode {name} presence mismatch at index {index}: native={native:?} wasm={wasm:?}"
        )),
    }
}

fn option_state<T>(opt: &Option<T>) -> &'static str {
    if opt.is_some() {
        "Some"
    } else {
        "None"
    }
}

fn commit_variant_name(commit: &LayerStageCommit) -> &'static str {
    commit.stage_id().unwrap_or("SeedLayerCollection")
}

fn compare_perimeter_ir(
    native: &PerimeterIR,
    wasm: &PerimeterIR,
    tol: &ParityTolerance,
    optimal_width_mm: f32,
) -> Result<(), String> {
    if native.regions.len() != wasm.regions.len() {
        return Err(format!(
            "region count mismatch: native={} wasm={}",
            native.regions.len(),
            wasm.regions.len()
        ));
    }
    for n_region in &native.regions {
        let w_region = wasm
            .regions
            .iter()
            .find(|r| r.object_id == n_region.object_id && r.region_id == n_region.region_id)
            .ok_or_else(|| {
                format!(
                    "region key set mismatch: wasm missing region (object_id={}, region_id={})",
                    n_region.object_id, n_region.region_id
                )
            })?;
        compare_region(n_region, w_region, tol, optimal_width_mm)?;
    }
    // (h) symmetric coverage ratio, mirrored on the model's
    // `symmetric_coverage_ratio` (min extent / max extent).
    let n_cov = coverage_measure(native);
    let w_cov = coverage_measure(wasm);
    let (lo, hi) = (n_cov.min(w_cov), n_cov.max(w_cov));
    let ratio = if hi > 0.0 { lo / hi } else { 1.0 };
    if ratio < 1.0 - tol.coord_mm {
        return Err(format!(
            "coverage ratio mismatch: native_coverage={n_cov:.6} wasm_coverage={w_cov:.6} \
             symmetric ratio {ratio:.6} < {:.6}",
            1.0 - tol.coord_mm
        ));
    }
    Ok(())
}

fn compare_region(
    native: &PerimeterRegion,
    wasm: &PerimeterRegion,
    tol: &ParityTolerance,
    optimal_width_mm: f32,
) -> Result<(), String> {
    let region_label = format!(
        "region (object_id={}, region_id={})",
        native.object_id, native.region_id
    );
    // (a) loop count.
    if native.walls.len() != wasm.walls.len() {
        return Err(format!(
            "loop count mismatch in {region_label}: native={} wasm={}",
            native.walls.len(),
            wasm.walls.len()
        ));
    }
    for (idx, (n_wall, w_wall)) in native.walls.iter().zip(&wasm.walls).enumerate() {
        compare_wall(
            n_wall,
            w_wall,
            tol,
            optimal_width_mm,
            &format!("{region_label} wall {idx}"),
        )?;
    }
    Ok(())
}

fn compare_wall(
    native: &WallLoop,
    wasm: &WallLoop,
    tol: &ParityTolerance,
    optimal_width_mm: f32,
    label: &str,
) -> Result<(), String> {
    // (a) loop nesting depth sequence. The IR carries no explicit depth field;
    // `perimeter_index` (0 = outermost) is the per-loop nesting-depth proxy.
    if native.perimeter_index != wasm.perimeter_index {
        return Err(format!(
            "loop nesting depth mismatch at {label}: native perimeter_index={} wasm={}",
            native.perimeter_index, wasm.perimeter_index
        ));
    }
    let n_pts = &native.path.points;
    let w_pts = &wasm.path.points;
    // (b) per-loop point count.
    if n_pts.len() != w_pts.len() {
        return Err(format!(
            "point count mismatch at {label}: native={} wasm={}",
            n_pts.len(),
            w_pts.len()
        ));
    }
    // (c) closure within closure_mm on BOTH paths (first ≈ last point, XY).
    for (side, wall) in [("native", native), ("wasm", wasm)] {
        let pts = &wall.path.points;
        let (first, last) = match (pts.first(), pts.last()) {
            (Some(f), Some(l)) if pts.len() >= 2 => (f, l),
            _ => {
                return Err(format!(
                    "closure violation at {label} ({side}): loop has {} points (< 2)",
                    pts.len()
                ))
            }
        };
        let gap = ((last.x - first.x).powi(2) + (last.y - first.y).powi(2)).sqrt();
        if gap > tol.closure_mm {
            return Err(format!(
                "closure violation at {label} ({side}): first/last gap {gap:.6} mm \
                 > closure_mm {}",
                tol.closure_mm
            ));
        }
    }
    // Per-point (x, y, z, width) within coord_mm.
    for (i, (np, wp)) in n_pts.iter().zip(w_pts).enumerate() {
        let d = (np.x - wp.x)
            .abs()
            .max((np.y - wp.y).abs())
            .max((np.z - wp.z).abs())
            .max((np.width - wp.width).abs());
        if d > tol.coord_mm {
            return Err(format!(
                "point coordinates mismatch at {label} point {i}: max component delta {d:.6} mm \
                 > coord_mm {}",
                tol.coord_mm
            ));
        }
    }
    // (d)+(i) bead counts use the resolved module width supplied by the test.
    let n_beads = bead_counts(n_pts, optimal_width_mm);
    let w_beads = bead_counts(w_pts, optimal_width_mm);
    // (d) bead-count sequence per loop.
    if n_beads != w_beads {
        return Err(format!(
            "bead-count sequence mismatch at {label}: native={n_beads:?} wasm={w_beads:?}"
        ));
    }
    // (e) transitions-present: identical positions AND directions of
    // bead-count change between adjacent positions.
    let n_trans = transitions(&n_beads);
    let w_trans = transitions(&w_beads);
    if n_trans != w_trans {
        return Err(format!(
            "transitions-present mismatch at {label}: native={n_trans:?} wasm={w_trans:?}"
        ));
    }
    // (i) no bead wider than max_bead_width_factor × optimal_width on
    // EITHER path.
    let bound = tol.max_bead_width_factor * optimal_width_mm;
    for (side, pts) in [("native", n_pts), ("wasm", w_pts)] {
        for (i, p) in pts.iter().enumerate() {
            if p.width > bound {
                return Err(format!(
                    "max bead width violation at {label} ({side}) point {i}: width {:.6} \
                         > {} × optimal_width {:.6}",
                    p.width, tol.max_bead_width_factor, optimal_width_mm
                ));
            }
        }
    }
    // (f) ExtrusionRole sequence per loop.
    if native.path.role != wasm.path.role {
        return Err(format!(
            "ExtrusionRole sequence mismatch at {label}: native={:?} wasm={:?}",
            native.path.role, wasm.path.role
        ));
    }
    // (g) no self-intersection in any loop, on EITHER path.
    for (side, wall) in [("native", native), ("wasm", wasm)] {
        if let Some((i, j)) = first_self_intersection(&wall.path.points) {
            return Err(format!(
                "self-intersection at {label} ({side}): segments {i} and {j} cross"
            ));
        }
    }
    Ok(())
}

fn bead_counts(points: &[Point3WithWidth], optimal: f32) -> Vec<i64> {
    points
        .iter()
        .map(|p| (p.width / optimal).round() as i64)
        .collect()
}

/// Positions (point index where the new count begins) and directions (+1/-1)
/// of bead-count changes between adjacent positions.
fn transitions(beads: &[i64]) -> Vec<(usize, i64)> {
    beads
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] != w[1])
        .map(|(i, w)| (i + 1, (w[1] - w[0]).signum()))
        .collect()
}

/// O(n²) XY segment-intersection scan over the closed loop, skipping adjacent
/// segment pairs (which share an endpoint). Returns the first crossing pair.
fn first_self_intersection(points: &[Point3WithWidth]) -> Option<(usize, usize)> {
    let n = points.len();
    if n < 4 {
        return None;
    }
    let seg_count = n - 1; // closed loop: first == last, so segments are 0..n-1
    for i in 0..seg_count {
        for j in (i + 1)..seg_count {
            // Skip pairs sharing an endpoint (adjacent, incl. the closing pair).
            if j == i + 1 || (i == 0 && j == seg_count - 1) {
                continue;
            }
            if segments_cross(&points[i], &points[i + 1], &points[j], &points[j + 1]) {
                return Some((i, j));
            }
        }
    }
    None
}

fn segments_cross(
    a: &Point3WithWidth,
    b: &Point3WithWidth,
    c: &Point3WithWidth,
    d: &Point3WithWidth,
) -> bool {
    let orient = |p: &Point3WithWidth, q: &Point3WithWidth, r: &Point3WithWidth| {
        (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x)
    };
    let d1 = orient(c, d, a);
    let d2 = orient(c, d, b);
    let d3 = orient(a, b, c);
    let d4 = orient(a, b, d);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

/// Coverage proxy per path: Σ over loops of segment XY length × mean endpoint
/// width. Compared symmetrically (min/max), mirroring the model's
/// `symmetric_coverage_ratio` shape.
fn coverage_measure(ir: &PerimeterIR) -> f32 {
    let mut total = 0.0;
    for region in &ir.regions {
        for wall in &region.walls {
            for pair in wall.path.points.windows(2) {
                let (a, b) = (&pair[0], &pair[1]);
                let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
                total += len * (a.width + b.width) * 0.5;
            }
        }
    }
    total
}

// ── Layer family: LayerStageCommit::Infill / InfillPostProcess ─────────────

fn compare_infill_ir(
    native: &InfillIR,
    wasm: &InfillIR,
    tol: &ParityTolerance,
) -> Result<(), String> {
    if native.schema_version != wasm.schema_version {
        return Err(format!(
            "schema_version mismatch: native={} wasm={}",
            native.schema_version, wasm.schema_version
        ));
    }
    if native.global_layer_index != wasm.global_layer_index {
        return Err(format!(
            "global layer index mismatch: native={} wasm={}",
            native.global_layer_index, wasm.global_layer_index
        ));
    }
    if native.regions.len() != wasm.regions.len() {
        return Err(format!(
            "region count mismatch: native={} wasm={}",
            native.regions.len(),
            wasm.regions.len()
        ));
    }
    // Match on the FULL source key `(object_id, region_id, variant_chain)` and
    // sort by it so duplicate rows stay distinct rather than being collapsed by
    // a pair-only lookup. A region that differs only by a wrong or reversed
    // ordered chain is a key-set failure, not an accepted equal row.
    let region_key = |r: &InfillRegion| (r.object_id.clone(), r.region_id, r.variant_chain.clone());
    let mut native_regions: Vec<_> = native.regions.iter().collect();
    let mut wasm_regions: Vec<_> = wasm.regions.iter().collect();
    native_regions.sort_by_key(|r| region_key(r));
    wasm_regions.sort_by_key(|r| region_key(r));
    for (n_region, w_region) in native_regions.iter().zip(&wasm_regions) {
        let n_key = region_key(n_region);
        let w_key = region_key(w_region);
        if n_key != w_key {
            return Err(format!(
                "region key set mismatch: native=(object_id={}, region_id={}, variant_chain={:?}) \
                 wasm=(object_id={}, region_id={}, variant_chain={:?})",
                n_key.0, n_key.1, n_key.2, w_key.0, w_key.1, w_key.2
            ));
        }
        compare_infill_region(n_region, w_region, tol)?;
    }
    compare_infill_raft_regions(&native.raft_regions, &wasm.raft_regions)
}

fn compare_infill_region(
    native: &InfillRegion,
    wasm: &InfillRegion,
    tol: &ParityTolerance,
) -> Result<(), String> {
    let region_label = format!(
        "region (object_id={}, region_id={})",
        native.object_id, native.region_id
    );
    compare_path_vector(
        &native.sparse_infill,
        &wasm.sparse_infill,
        tol,
        &format!("{region_label} sparse_infill"),
    )?;
    compare_path_vector(
        &native.solid_infill,
        &wasm.solid_infill,
        tol,
        &format!("{region_label} solid_infill"),
    )?;
    compare_path_vector(
        &native.ironing,
        &wasm.ironing,
        tol,
        &format!("{region_label} ironing"),
    )?;
    Ok(())
}

/// Raft-fill rows carry their own full source chain and polygon geometry.
/// `InfillRaftRegion` is not an `InfillRegion`, so without this comparison a
/// raft-only divergence (including a chain-only one) was invisible to the
/// infill parity gate. Row multiplicity is preserved by sorting on the full
/// source key rather than collapsing rows through a pair-only lookup.
fn compare_infill_raft_regions(
    native: &[InfillRaftRegion],
    wasm: &[InfillRaftRegion],
) -> Result<(), String> {
    if native.len() != wasm.len() {
        return Err(format!(
            "raft region count mismatch: native={} wasm={}",
            native.len(),
            wasm.len()
        ));
    }
    let raft_key =
        |r: &InfillRaftRegion| (r.object_id.clone(), r.region_id, r.variant_chain.clone());
    let mut native_rows: Vec<_> = native.iter().collect();
    let mut wasm_rows: Vec<_> = wasm.iter().collect();
    native_rows.sort_by_key(|r| raft_key(r));
    wasm_rows.sort_by_key(|r| raft_key(r));
    for (row, (n_raft, w_raft)) in native_rows.iter().zip(&wasm_rows).enumerate() {
        let n_key = raft_key(n_raft);
        let w_key = raft_key(w_raft);
        if n_key != w_key {
            return Err(format!(
                "raft region key set mismatch at row {row}: \
                 native=(object_id={}, region_id={}, variant_chain={:?}) \
                 wasm=(object_id={}, region_id={}, variant_chain={:?})",
                n_key.0, n_key.1, n_key.2, w_key.0, w_key.1, w_key.2
            ));
        }
        if n_raft.polygons.len() != w_raft.polygons.len() {
            return Err(format!(
                "raft region polygon count mismatch at row {row} \
                 (object_id={}, region_id={}): native={} wasm={}",
                n_key.0,
                n_key.1,
                n_raft.polygons.len(),
                w_raft.polygons.len()
            ));
        }
        for (poly_idx, (n_poly, w_poly)) in n_raft.polygons.iter().zip(&w_raft.polygons).enumerate()
        {
            compare_expolygon(
                n_poly,
                w_poly,
                &format!("raft row {row} polygon {poly_idx}"),
            )?;
        }
    }
    Ok(())
}

// ── Layer family: LayerStageCommit::Support / SupportPostProcess ───────────

fn compare_support_ir(
    native: &SupportIR,
    wasm: &SupportIR,
    tol: &ParityTolerance,
) -> Result<(), String> {
    if native.schema_version != wasm.schema_version {
        return Err(format!(
            "schema_version mismatch: native={} wasm={}",
            native.schema_version, wasm.schema_version
        ));
    }
    if native.global_layer_index != wasm.global_layer_index {
        return Err(format!(
            "global layer index mismatch: native={} wasm={}",
            native.global_layer_index, wasm.global_layer_index
        ));
    }
    if native.entries.len() != wasm.entries.len() {
        return Err(format!(
            "entries count mismatch: native={} wasm={}",
            native.entries.len(),
            wasm.entries.len()
        ));
    }
    for (index, (n, w)) in native.entries.iter().zip(&wasm.entries).enumerate() {
        if n.family_id != w.family_id
            || n.body_id != w.body_id
            || n.demand_ids != w.demand_ids
            || n.object_id != w.object_id
            || n.region_id != w.region_id
            || n.role != w.role
        {
            return Err(format!("entry[{index}] identity mismatch"));
        }
        // `SupportEntry.variant_chain` is part of the source identity: an
        // entry whose ordered chain diverges while its geometry is identical
        // must fail here rather than pass as an equal-role row.
        compare_variant_chain(
            &n.variant_chain,
            &w.variant_chain,
            &format!("entry[{index}]"),
        )?;
        compare_path_vector(&n.paths, &w.paths, tol, &format!("entry[{index}] paths"))?;
    }
    Ok(())
}

/// Shared path-vector comparison: count equality, then element-wise
/// `compare_segment`. `label` names the owning region key and/or field.
fn compare_path_vector(
    native: &[ExtrusionPath3D],
    wasm: &[ExtrusionPath3D],
    tol: &ParityTolerance,
    label: &str,
) -> Result<(), String> {
    if native.len() != wasm.len() {
        return Err(format!(
            "{label} count mismatch: native={} wasm={}",
            native.len(),
            wasm.len()
        ));
    }
    for (idx, (n_path, w_path)) in native.iter().zip(wasm).enumerate() {
        compare_segment(n_path, w_path, tol, &format!("{label} path {idx}"))?;
    }
    Ok(())
}

// ── Shared ordered source-chain comparison ──────────────────────────────────

/// Ordered `(paint_semantic_name, value)` source chain: element-wise exact
/// comparison naming the first diverging position. `PaintValue`'s `PartialEq`
/// carries its established bit-level scalar semantics, and the chain order is
/// part of the source identity, so neither a wrong value nor a reversed order
/// is a tolerance-governed float comparison.
fn compare_variant_chain(
    native: &[(String, PaintValue)],
    wasm: &[(String, PaintValue)],
    label: &str,
) -> Result<(), String> {
    if native.len() != wasm.len() {
        return Err(format!(
            "variant_chain length mismatch at {label}: native={} wasm={}",
            native.len(),
            wasm.len()
        ));
    }
    for (index, (n_pair, w_pair)) in native.iter().zip(wasm).enumerate() {
        if n_pair != w_pair {
            return Err(format!(
                "variant_chain mismatch at {label} element {index}: \
                 native=({:?}, {:?}) wasm=({:?}, {:?})",
                n_pair.0, n_pair.1, w_pair.0, w_pair.1
            ));
        }
    }
    Ok(())
}

// ── Prepass family: PrepassStageOutput::SupportPlan ────────────────────────

/// Structural parity gate for the prepass output family. Both outputs must be
/// `PrepassStageOutput::SupportPlan`; a variant mismatch is itself a parity
/// failure. Returns `Err` naming the first violated invariant.
pub fn assert_prepass_parity_structural(
    native: &PrepassStageOutput,
    wasm: &PrepassStageOutput,
    tol: ParityTolerance,
) -> Result<(), String> {
    match (native, wasm) {
        (PrepassStageOutput::SupportPlan(n), PrepassStageOutput::SupportPlan(w)) => {
            compare_support_plan_ir(n, w, &tol)
        }
        _ => Err(format!(
            "variant mismatch: native={} wasm={} \
             (assert_prepass_parity_structural requires PrepassStageOutput::SupportPlan on both paths)",
            prepass_variant_name(native),
            prepass_variant_name(wasm)
        )),
    }
}

fn prepass_variant_name(output: &PrepassStageOutput) -> &'static str {
    match output {
        PrepassStageOutput::None => "None",
        PrepassStageOutput::SurfaceClassification(_) => "SurfaceClassification",
        PrepassStageOutput::LayerPlan(_) => "LayerPlan",
        PrepassStageOutput::SeamPlan(_) => "SeamPlan",
        PrepassStageOutput::SupportPlan(_) => "SupportPlan",
        PrepassStageOutput::RegionMap(_) => "RegionMap",
        PrepassStageOutput::SupportGeometry(_) => "SupportGeometry",
        PrepassStageOutput::MeshAnalysisAuxiliary(_) => "MeshAnalysisAuxiliary",
        PrepassStageOutput::SlicePostProcess { .. } => "SlicePostProcess",
    }
}

fn compare_support_plan_ir(
    native: &SupportPlanIR,
    wasm: &SupportPlanIR,
    tol: &ParityTolerance,
) -> Result<(), String> {
    if native.entries.len() != wasm.entries.len() {
        return Err(format!(
            "entries count mismatch: native={} wasm={}",
            native.entries.len(),
            wasm.entries.len()
        ));
    }
    // Sort by the FULL triple so duplicate keys remain distinct and are
    // compared pairwise rather than collapsed by a map; the ordered chain is
    // then compared per entry by `compare_support_plan_entry`.
    let mut native_entries: Vec<_> = native.entries.iter().collect();
    let mut wasm_entries: Vec<_> = wasm.entries.iter().collect();
    let key = |e: &SupportPlanEntry| (e.global_layer_index, e.object_id.clone(), e.region_id);
    native_entries.sort_by_key(|entry| key(entry));
    wasm_entries.sort_by_key(|entry| key(entry));
    for (n_entry, w_entry) in native_entries.iter().zip(&wasm_entries) {
        if key(n_entry) != key(w_entry) {
            return Err(format!(
                "entry key set mismatch: native=({},{},{}) wasm=({},{},{})",
                n_entry.global_layer_index,
                n_entry.object_id,
                n_entry.region_id,
                w_entry.global_layer_index,
                w_entry.object_id,
                w_entry.region_id
            ));
        }
        let label = format!(
            "entry (global_layer_index={}, object_id={}, region_id={})",
            n_entry.global_layer_index, n_entry.object_id, n_entry.region_id
        );
        compare_support_plan_entry(n_entry, w_entry, tol, &label)?;
    }
    Ok(())
}

/// Per-field comparison of one `SupportPlanEntry` (structural schema v2.0.0).
///
/// Every field is checked on its own so the error names the field that
/// diverged. The single blanket `!=` this carried before packet 224 reported
/// every divergence as "structural fields mismatch", which hid dropped role
/// regions behind one undifferentiated message and never reached the
/// skeleton's per-point geometry at all.
fn compare_support_plan_entry(
    native: &SupportPlanEntry,
    wasm: &SupportPlanEntry,
    tol: &ParityTolerance,
    label: &str,
) -> Result<(), String> {
    if native.family_id != wasm.family_id {
        return Err(format!(
            "family_id mismatch at {label}: native={} wasm={}",
            native.family_id, wasm.family_id
        ));
    }
    if native.demand_ids != wasm.demand_ids {
        return Err(format!(
            "demand_ids mismatch at {label}: native={:?} wasm={:?}",
            native.demand_ids, wasm.demand_ids
        ));
    }
    if native.body_ids != wasm.body_ids {
        return Err(format!(
            "body_ids mismatch at {label}: native={:?} wasm={:?}",
            native.body_ids, wasm.body_ids
        ));
    }
    if native.anchor_layer_index != wasm.anchor_layer_index {
        return Err(format!(
            "anchor_layer_index mismatch at {label}: native={} wasm={}",
            native.anchor_layer_index, wasm.anchor_layer_index
        ));
    }
    // `anchor_z` is in canonical integer units (1 unit = 100 nm), so it is
    // compared exactly; ParityTolerance governs float geometry only.
    if native.anchor_z != wasm.anchor_z {
        return Err(format!(
            "anchor_z mismatch at {label}: native={} wasm={}",
            native.anchor_z, wasm.anchor_z
        ));
    }
    compare_support_plan_roles(&native.roles, &wasm.roles, label)?;
    compare_support_plan_skeleton(&native.skeleton, &wasm.skeleton, tol, label)?;
    if native.capabilities != wasm.capabilities {
        return Err(format!(
            "capabilities mismatch at {label}: native={:?} wasm={:?}",
            native.capabilities, wasm.capabilities
        ));
    }
    if native.provenance != wasm.provenance {
        return Err(format!(
            "provenance mismatch at {label}: native={:?} wasm={:?}",
            native.provenance, wasm.provenance
        ));
    }
    if native.decline_reason != wasm.decline_reason {
        return Err(format!(
            "decline_reason mismatch at {label}: native={:?} wasm={:?}",
            native.decline_reason, wasm.decline_reason
        ));
    }
    // Ordered source chain: part of the entry's full identity. Entries are
    // matched pairwise on the triple above, so this check is what stops a
    // wrong or reversed chain from passing as an equal-geometry row.
    compare_variant_chain(&native.variant_chain, &wasm.variant_chain, label)?;
    Ok(())
}

/// Role-attributed analysis polygons: group count, then per-group role kind
/// and polygon geometry.
fn compare_support_plan_roles(
    native: &[SupportPlanRoleRegion],
    wasm: &[SupportPlanRoleRegion],
    label: &str,
) -> Result<(), String> {
    if native.len() != wasm.len() {
        return Err(format!(
            "roles count mismatch at {label}: native={} wasm={}",
            native.len(),
            wasm.len()
        ));
    }
    for (idx, (n_role, w_role)) in native.iter().zip(wasm).enumerate() {
        let role_label = format!("{label} role {idx}");
        if n_role.role != w_role.role {
            return Err(format!(
                "role kind mismatch at {role_label}: native={:?} wasm={:?}",
                n_role.role, w_role.role
            ));
        }
        if n_role.regions.len() != w_role.regions.len() {
            return Err(format!(
                "role regions count mismatch at {role_label}: native={} wasm={}",
                n_role.regions.len(),
                w_role.regions.len()
            ));
        }
        for (poly_idx, (n_poly, w_poly)) in n_role.regions.iter().zip(&w_role.regions).enumerate() {
            compare_expolygon(n_poly, w_poly, &format!("{role_label} polygon {poly_idx}"))?;
        }
    }
    Ok(())
}

fn compare_expolygon(native: &ExPolygon, wasm: &ExPolygon, label: &str) -> Result<(), String> {
    compare_polygon(&native.contour, &wasm.contour, &format!("{label} contour"))?;
    if native.holes.len() != wasm.holes.len() {
        return Err(format!(
            "holes count mismatch at {label}: native={} wasm={}",
            native.holes.len(),
            wasm.holes.len()
        ));
    }
    for (idx, (n_hole, w_hole)) in native.holes.iter().zip(&wasm.holes).enumerate() {
        compare_polygon(n_hole, w_hole, &format!("{label} hole {idx}"))?;
    }
    Ok(())
}

/// Polygon vertices are `Point2` — scaled integers (1 unit = 100 nm) — so they
/// are compared exactly. `ParityTolerance` exists because floats cannot be
/// compared with `==`; integer canonical coordinates carry no such hazard, and
/// widening them to a float tolerance would let a real divergence pass.
fn compare_polygon(native: &Polygon, wasm: &Polygon, label: &str) -> Result<(), String> {
    if native.points.len() != wasm.points.len() {
        return Err(format!(
            "polygon points count mismatch at {label}: native={} wasm={}",
            native.points.len(),
            wasm.points.len()
        ));
    }
    for (idx, (n_pt, w_pt)) in native.points.iter().zip(&wasm.points).enumerate() {
        if n_pt.x != w_pt.x || n_pt.y != w_pt.y {
            return Err(format!(
                "polygon vertex mismatch at {label} vertex {idx}: \
                 native=({}, {}) wasm=({}, {})",
                n_pt.x, n_pt.y, w_pt.x, w_pt.y
            ));
        }
    }
    Ok(())
}

/// Structural skeleton: presence, point count, then per-point coordinates
/// within `coord_mm`. `SupportPlanSkeleton.points` are `Point3` in
/// millimeters, so the same `coord_mm` convention `compare_point_with_width`
/// uses for path points applies here.
fn compare_support_plan_skeleton(
    native: &Option<SupportPlanSkeleton>,
    wasm: &Option<SupportPlanSkeleton>,
    tol: &ParityTolerance,
    label: &str,
) -> Result<(), String> {
    let (n_skel, w_skel) = match (native, wasm) {
        (None, None) => return Ok(()),
        (Some(n), Some(w)) => (n, w),
        _ => {
            return Err(format!(
                "skeleton presence mismatch at {label}: native={} wasm={}",
                option_state(native),
                option_state(wasm)
            ))
        }
    };
    if n_skel.points.len() != w_skel.points.len() {
        return Err(format!(
            "skeleton points count mismatch at {label}: native={} wasm={}",
            n_skel.points.len(),
            w_skel.points.len()
        ));
    }
    for (idx, (np, wp)) in n_skel.points.iter().zip(&w_skel.points).enumerate() {
        let d = (np.x - wp.x)
            .abs()
            .max((np.y - wp.y).abs())
            .max((np.z - wp.z).abs());
        if d > tol.coord_mm {
            return Err(format!(
                "skeleton point coordinates mismatch at {label} point {idx}: \
                 max component delta {d:.6} mm > coord_mm {}",
                tol.coord_mm
            ));
        }
    }
    Ok(())
}

fn compare_segment(
    native: &ExtrusionPath3D,
    wasm: &ExtrusionPath3D,
    tol: &ParityTolerance,
    label: &str,
) -> Result<(), String> {
    if native.points.len() != wasm.points.len() {
        return Err(format!(
            "points count mismatch at {label}: native={} wasm={}",
            native.points.len(),
            wasm.points.len()
        ));
    }
    if native.role != wasm.role {
        return Err(format!(
            "segment role mismatch at {label}: native={:?} wasm={:?}",
            native.role, wasm.role
        ));
    }
    for (i, (np, wp)) in native.points.iter().zip(&wasm.points).enumerate() {
        compare_point_with_width(
            np,
            wp,
            tol,
            &format!("{label} point {i}"),
            "point (x, y, z, width)",
        )?;
    }
    Ok(())
}

/// Shared per-point (x, y, z, width) comparison within coord_mm. `invariant`
/// names the invariant class in the error so families can distinguish a raw
/// path point from a chosen seam position.
fn compare_point_with_width(
    native: &Point3WithWidth,
    wasm: &Point3WithWidth,
    tol: &ParityTolerance,
    label: &str,
    invariant: &str,
) -> Result<(), String> {
    let d = (native.x - wasm.x)
        .abs()
        .max((native.y - wasm.y).abs())
        .max((native.z - wasm.z).abs())
        .max((native.width - wasm.width).abs());
    if d > tol.coord_mm {
        return Err(format!(
            "{invariant} mismatch at {label}: max component delta {d:.6} mm > coord_mm {}",
            tol.coord_mm
        ));
    }
    Ok(())
}

// ── Finalization family: merged LayerCollectionIR ──────────────────────────

/// Structural parity gate for the post-pass layer-finalization family
/// (overhang-classifier-default, part-cooling, skirt-brim, wipe-tower).
/// `FinalizationStageRunner::run_stage` appends into a caller-owned
/// `Vec<LayerCollectionIR>`; both dispatch paths hand their merged vectors
/// here. Returns `Err` naming the first violated invariant.
pub fn assert_finalization_parity_structural(
    native: &[LayerCollectionIR],
    wasm: &[LayerCollectionIR],
    tol: ParityTolerance,
) -> Result<(), String> {
    if native.len() != wasm.len() {
        return Err(format!(
            "layer count mismatch: native={} wasm={}",
            native.len(),
            wasm.len()
        ));
    }
    for (slot, (n_layer, w_layer)) in native.iter().zip(wasm).enumerate() {
        compare_finalization_layer(n_layer, w_layer, &tol, slot)?;
    }
    Ok(())
}

fn compare_finalization_layer(
    native: &LayerCollectionIR,
    wasm: &LayerCollectionIR,
    tol: &ParityTolerance,
    slot: usize,
) -> Result<(), String> {
    if native.global_layer_index != wasm.global_layer_index {
        return Err(format!(
            "global layer index mismatch at layer slot {slot}: native={} wasm={}",
            native.global_layer_index, wasm.global_layer_index
        ));
    }
    let label = format!("layer {}", native.global_layer_index);
    // (a) per-layer path count.
    if native.ordered_entities.len() != wasm.ordered_entities.len() {
        return Err(format!(
            "entity count mismatch at {label}: native={} wasm={}",
            native.ordered_entities.len(),
            wasm.ordered_entities.len()
        ));
    }
    for (entity_idx, (n_entity, w_entity)) in native
        .ordered_entities
        .iter()
        .zip(&wasm.ordered_entities)
        .enumerate()
    {
        let entity_label = format!("{label} entity {entity_idx}");
        // (b) ExtrusionRole sequence per layer.
        if n_entity.role != w_entity.role {
            return Err(format!(
                "entity role mismatch at {entity_label}: native={:?} wasm={:?}",
                n_entity.role, w_entity.role
            ));
        }
        // (c)+(d) per-path point count and coordinate equality within coord_mm.
        compare_segment(&n_entity.path, &w_entity.path, tol, &entity_label)?;
    }
    // (e) per-point speed profiles: entity id + factors, exact (packet 56).
    if native.speed_profiles.len() != wasm.speed_profiles.len() {
        return Err(format!(
            "speed_profiles count mismatch at {label}: native={} wasm={}",
            native.speed_profiles.len(),
            wasm.speed_profiles.len()
        ));
    }
    for (profile_idx, (n_profile, w_profile)) in native
        .speed_profiles
        .iter()
        .zip(&wasm.speed_profiles)
        .enumerate()
    {
        if n_profile.entity_id != w_profile.entity_id {
            return Err(format!(
                "speed_profile entity_id mismatch at {label} profile {profile_idx}: \
                 native={} wasm={}",
                n_profile.entity_id, w_profile.entity_id
            ));
        }
        if n_profile.factors != w_profile.factors {
            return Err(format!(
                "speed_profile factors mismatch at {label} profile {profile_idx} \
                 (entity {}): native={:?} wasm={:?}",
                n_profile.entity_id, n_profile.factors, w_profile.factors
            ));
        }
    }
    // (f) mid-path point annotations: entity id, point index and kind, exact
    // (packet 62, ADR-0080).
    if native.point_annotations.len() != wasm.point_annotations.len() {
        return Err(format!(
            "point_annotations count mismatch at {label}: native={} wasm={}",
            native.point_annotations.len(),
            wasm.point_annotations.len()
        ));
    }
    for (annotation_idx, (n_annotation, w_annotation)) in native
        .point_annotations
        .iter()
        .zip(&wasm.point_annotations)
        .enumerate()
    {
        if n_annotation != w_annotation {
            return Err(format!(
                "point_annotation mismatch at {label} annotation {annotation_idx}: \
                 native={n_annotation:?} wasm={w_annotation:?}"
            ));
        }
    }
    Ok(())
}

// ── Prepass family: PrepassStageOutput::SeamPlan ───────────────────────────

/// Structural parity gate for the seam-planning prepass output family
/// (seam-planner-default). Both outputs must be `PrepassStageOutput::SeamPlan`;
/// a variant mismatch is itself a parity failure. Returns `Err` naming the
/// first violated invariant.
pub fn assert_seam_parity_structural(
    native: &PrepassStageOutput,
    wasm: &PrepassStageOutput,
    tol: ParityTolerance,
) -> Result<(), String> {
    match (native, wasm) {
        (PrepassStageOutput::SeamPlan(n), PrepassStageOutput::SeamPlan(w)) => {
            compare_seam_plan_ir(n, w, &tol)
        }
        _ => Err(format!(
            "variant mismatch: native={} wasm={} \
             (assert_seam_parity_structural requires PrepassStageOutput::SeamPlan on both paths)",
            prepass_variant_name(native),
            prepass_variant_name(wasm)
        )),
    }
}

fn compare_seam_plan_ir(
    native: &SeamPlanIR,
    wasm: &SeamPlanIR,
    tol: &ParityTolerance,
) -> Result<(), String> {
    if native.entries.len() != wasm.entries.len() {
        return Err(format!(
            "entries count mismatch: native={} wasm={}",
            native.entries.len(),
            wasm.entries.len()
        ));
    }
    // RegionKey is the full entry identity (it includes variant_chain) and
    // entries are unique by key at commit time, so count + lookup gives a
    // pairwise comparison.
    for n_entry in &native.entries {
        let w_entry = wasm
            .entries
            .iter()
            .find(|e| e.region_key == n_entry.region_key)
            .ok_or_else(|| {
                format!(
                    "entry key set mismatch: wasm missing seam entry (layer={}, object_id={}, region_id={})",
                    n_entry.region_key.global_layer_index,
                    n_entry.region_key.object_id,
                    n_entry.region_key.region_id
                )
            })?;
        compare_seam_entry(n_entry, w_entry, tol)?;
    }
    Ok(())
}

fn compare_seam_entry(
    native: &SeamPlanEntry,
    wasm: &SeamPlanEntry,
    tol: &ParityTolerance,
) -> Result<(), String> {
    let label = format!(
        "entry (layer={}, object_id={}, region_id={})",
        native.region_key.global_layer_index,
        native.region_key.object_id,
        native.region_key.region_id
    );
    // Chosen seam position: wall index identity plus coordinates within
    // coord_mm.
    if native.chosen_candidate.wall_index != wasm.chosen_candidate.wall_index {
        return Err(format!(
            "chosen seam wall index mismatch at {label}: native={} wasm={}",
            native.chosen_candidate.wall_index, wasm.chosen_candidate.wall_index
        ));
    }
    compare_point_with_width(
        &native.chosen_candidate.point,
        &wasm.chosen_candidate.point,
        tol,
        label.as_str(),
        "chosen seam position",
    )?;
    // Scored candidate evidence list.
    if native.scored_candidates.len() != wasm.scored_candidates.len() {
        return Err(format!(
            "scored_candidates count mismatch at {label}: native={} wasm={}",
            native.scored_candidates.len(),
            wasm.scored_candidates.len()
        ));
    }
    for (cand_idx, (n_cand, w_cand)) in native
        .scored_candidates
        .iter()
        .zip(&wasm.scored_candidates)
        .enumerate()
    {
        let cand_label = format!("{label} candidate {cand_idx}");
        compare_point_with_width(
            &n_cand.position,
            &w_cand.position,
            tol,
            &cand_label,
            "candidate position",
        )?;
        // Candidate scores are normalized and unitless; coord_mm doubles as
        // the generic float tolerance.
        let d = (n_cand.score - w_cand.score).abs();
        if d > tol.coord_mm {
            return Err(format!(
                "candidate score mismatch at {cand_label}: score delta {d:.6} > coord_mm {}",
                tol.coord_mm
            ));
        }
        if n_cand.reason != w_cand.reason {
            return Err(format!(
                "candidate reason mismatch at {cand_label}: native={:?} wasm={:?}",
                n_cand.reason, w_cand.reason
            ));
        }
    }
    Ok(())
}

// ── Prepass family: PrepassStageOutput::LayerPlan ──────────────────────────

/// Structural parity gate for the layer-planning prepass output family
/// (layer-planner-default). Both outputs must be `PrepassStageOutput::LayerPlan`;
/// a variant mismatch is itself a parity failure. Returns `Err` naming the
/// first violated invariant.
///
/// Scope note: `ActiveRegion.resolved_config` contents are inputs resolved
/// upstream of the planner, not planner outputs, so the gate covers the
/// plan's geometry — layer indices, Z heights, active-region keys, effective
/// layer heights, and the object-participation mapping.
pub fn assert_layer_plan_parity_structural(
    native: &PrepassStageOutput,
    wasm: &PrepassStageOutput,
    tol: ParityTolerance,
) -> Result<(), String> {
    match (native, wasm) {
        (PrepassStageOutput::LayerPlan(n), PrepassStageOutput::LayerPlan(w)) => {
            compare_layer_plan_ir(n, w, &tol)
        }
        _ => Err(format!(
            "variant mismatch: native={} wasm={} \
             (assert_layer_plan_parity_structural requires PrepassStageOutput::LayerPlan on both paths)",
            prepass_variant_name(native),
            prepass_variant_name(wasm)
        )),
    }
}

fn compare_layer_plan_ir(
    native: &LayerPlanIR,
    wasm: &LayerPlanIR,
    tol: &ParityTolerance,
) -> Result<(), String> {
    if native.global_layers.len() != wasm.global_layers.len() {
        return Err(format!(
            "global_layers count mismatch: native={} wasm={}",
            native.global_layers.len(),
            wasm.global_layers.len()
        ));
    }
    for (n_layer, w_layer) in native.global_layers.iter().zip(&wasm.global_layers) {
        if n_layer.index != w_layer.index {
            return Err(format!(
                "global layer index mismatch: native={} wasm={}",
                n_layer.index, w_layer.index
            ));
        }
        let label = format!("global layer {}", n_layer.index);
        let dz = (n_layer.z - w_layer.z).abs();
        if dz > tol.coord_mm {
            return Err(format!(
                "layer z mismatch at {label}: |native.z - wasm.z| {dz:.6} mm > coord_mm {}",
                tol.coord_mm
            ));
        }
        if n_layer.active_regions.len() != w_layer.active_regions.len() {
            return Err(format!(
                "active region count mismatch at {label}: native={} wasm={}",
                n_layer.active_regions.len(),
                w_layer.active_regions.len()
            ));
        }
        for n_region in &n_layer.active_regions {
            let w_region = w_layer
                .active_regions
                .iter()
                .find(|r| r.object_id == n_region.object_id && r.region_id == n_region.region_id)
                .ok_or_else(|| {
                    format!(
                        "active region key set mismatch at {label}: wasm missing region (object_id={}, region_id={})",
                        n_region.object_id, n_region.region_id
                    )
                })?;
            let region_label = format!(
                "{label} region (object_id={}, region_id={})",
                n_region.object_id, n_region.region_id
            );
            let dh = (n_region.effective_layer_height - w_region.effective_layer_height).abs();
            if dh > tol.coord_mm {
                return Err(format!(
                    "effective layer height mismatch at {region_label}: delta {dh:.6} mm > coord_mm {}",
                    tol.coord_mm
                ));
            }
            if n_region.tool_index != w_region.tool_index {
                return Err(format!(
                    "tool index mismatch at {region_label}: native={} wasm={}",
                    n_region.tool_index, w_region.tool_index
                ));
            }
        }
    }
    // Object participation mapping: identical object key set, and per-object
    // ref sequences with matching indices and heights within coord_mm.
    if native.object_participation.len() != wasm.object_participation.len() {
        return Err(format!(
            "participation object count mismatch: native={} wasm={}",
            native.object_participation.len(),
            wasm.object_participation.len()
        ));
    }
    for (object_id, n_refs) in &native.object_participation {
        let w_refs = wasm.object_participation.get(object_id).ok_or_else(|| {
            format!("participation key set mismatch: wasm missing object '{object_id}'")
        })?;
        if n_refs.len() != w_refs.len() {
            return Err(format!(
                "participation ref count mismatch for object '{object_id}': native={} wasm={}",
                n_refs.len(),
                w_refs.len()
            ));
        }
        for (n_ref, w_ref) in n_refs.iter().zip(w_refs) {
            if n_ref.local_layer_index != w_ref.local_layer_index
                || n_ref.global_layer_index != w_ref.global_layer_index
            {
                return Err(format!(
                    "participation ref index mismatch for object '{object_id}': \
                     native=(local {}, global {}) wasm=(local {}, global {})",
                    n_ref.local_layer_index,
                    n_ref.global_layer_index,
                    w_ref.local_layer_index,
                    w_ref.global_layer_index
                ));
            }
            let dh = (n_ref.effective_layer_height - w_ref.effective_layer_height).abs();
            if dh > tol.coord_mm {
                return Err(format!(
                    "participation ref height mismatch for object '{object_id}' local layer {}: \
                     delta {dh:.6} mm > coord_mm {}",
                    n_ref.local_layer_index, tol.coord_mm
                ));
            }
        }
    }
    Ok(())
}
