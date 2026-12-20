// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Layer.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Default uniform layer planner for Pinch 'n Print.
//!
//! Implements the `PrepassModule` trait for the `PrePass::LayerPlanning` stage.
//! Computes global Z-plane sequences from typed per-object planning inputs.
//!
//! # Algorithm
//!
//! 1. Consume each object's resolved planning record
//! 2. Generate any object-specific raft prefix
//! 3. Generate each object's native layer sequence: when the host-derived
//!    `layer_zs` schedule is non-empty it is authoritative; otherwise the
//!    uniform `first_layer_height + n * layer_height` formula is used
//! 4. Merge the sequences: same-height uniform objects use the fast path; any
//!    explicit schedule routes the whole merge through the general union path
//! 5. Mixed uniform steps: sync planes sit at the highest first-layer top plus
//!    multiples of the steps' LCM (100 nm units). Between sync planes each
//!    object prints only at its own planes; an object that misses a sync plane
//!    gets one catch-up row up to it and restarts its grid there. Objects
//!    whose schedule is not uniform (layer ranges, variable layer height) are
//!    exempt (docs/01 "Catch-Up Layer Semantics")
//! 6. Push each layer proposal to output, sync planes marked `is_sync_layer`

use slicer_sdk::prelude::*;
use slicer_sdk::traits::LayerPlanningObject;

/// Fatal code for malformed host-derived explicit layer schedules.
///
/// Codes `1..=5` are already owned by the no-objects, scalar-validation, and
/// push-failure paths in `run_layer_planning`.
const ERR_INVALID_LAYER_ZS: u32 = 6;

/// Fatal code for a non-finite scalar height (`object_height`,
/// `layer_height`, `first_layer_height`). The `<= 0.0` checks below are
/// `false` for NaN and `+inf`, so without this boundary validation a
/// non-finite height reached the planner (a NaN `object_height` never
/// satisfies the layer loop's termination check). Packet 08, D5: the check
/// mirrors the `layer_zs` loop's `!is_finite()` predicate and runs before the
/// `<= 0.0` checks, so NaN reports as non-finite rather than slipping past
/// the "must be positive" message. The Z-plane sorts themselves already use
/// `f64::total_cmp` (packet 06, `c43e8809`) and are not touched here.
const ERR_NON_FINITE_HEIGHT: u32 = 7;

/// Default layer planner that produces uniform layer heights.
///
/// Consumes resolved per-object values from `LayerPlanningObject`. For
/// multi-object prints with different layer heights, it aligns objects on LCM
/// sync planes and inserts a catch-up row only where an object misses one.
pub struct DefaultLayerPlanner;

#[slicer_module]
impl PrepassModule for DefaultLayerPlanner {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_layer_planning(
        &self,
        objects: &[LayerPlanningObject],
        output: &mut LayerPlanOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if objects.is_empty() {
            return Err(ModuleError::fatal(
                1,
                "no objects provided for layer planning",
            ));
        }

        // Build per-object plans
        let mut plans = Vec::new();
        for object in objects {
            // Validate the explicit schedule before the zero-height skip: a
            // malformed host-derived schedule must never be silently dropped
            // just because this object happens not to be printable.
            for &z in &object.layer_zs {
                if !z.is_finite() || z <= 0.0 {
                    return Err(ModuleError::fatal(
                        ERR_INVALID_LAYER_ZS,
                        "layer_zs entries must be finite and positive",
                    ));
                }
            }
            // Non-finite scalar heights are rejected before the `<= 0.0`
            // checks: those comparisons are false for NaN and +inf, so the
            // old code planned a NaN-height object (and a NaN object_height
            // never terminates the layer loop). The message names the field
            // so a caller can tell `layer_height` from `first_layer_height`.
            if !object.object_height.is_finite() {
                return Err(ModuleError::fatal(
                    ERR_NON_FINITE_HEIGHT,
                    "object_height must be finite",
                ));
            }
            if !object.layer_height.is_finite() {
                return Err(ModuleError::fatal(
                    ERR_NON_FINITE_HEIGHT,
                    "layer_height must be finite",
                ));
            }
            if !object.first_layer_height.is_finite() {
                return Err(ModuleError::fatal(
                    ERR_NON_FINITE_HEIGHT,
                    "first_layer_height must be finite",
                ));
            }
            if object.object_height <= 0.0 {
                continue;
            }
            if object.layer_height <= 0.0 {
                return Err(ModuleError::fatal(2, "layer_height must be positive"));
            }
            if object.first_layer_height <= 0.0 {
                return Err(ModuleError::fatal(3, "first_layer_height must be positive"));
            }
            plans.push(ObjectPlan {
                object_id: object.object_id.clone(),
                height: object.object_height,
                layer_height: object.layer_height,
                first_layer_height: object.first_layer_height,
                raft_layers: object.support_raft_layers,
                layer_zs: object.layer_zs.clone(),
            });
        }

        if plans.is_empty() {
            return Err(ModuleError::fatal(4, "no objects with positive height"));
        }

        let raft_top = raft_top(&plans);
        for layer in merge_raft_sequences(&plans) {
            output
                .push_layer(LayerProposal {
                    z: layer.z,
                    active_regions: layer.regions,
                    is_raft: true,
                    is_sync_layer: false,
                })
                .map_err(|e| ModuleError::fatal(5, e))?;
        }

        // Merge layer sequences
        let merged = merge_layer_sequences(&plans, raft_top);

        // Push proposals to output
        for layer in merged {
            output
                .push_layer(LayerProposal {
                    z: layer.z,
                    active_regions: layer.regions,
                    is_raft: false,
                    is_sync_layer: layer.is_sync,
                })
                .map_err(|e| ModuleError::fatal(5, e))?;
        }

        Ok(())
    }
}

/// Information about an object's layer planning parameters.
#[derive(Debug, Clone)]
struct ObjectPlan {
    /// Object ID.
    object_id: ObjectId,
    /// Object height in mm.
    ///
    /// `f64` so the layer-Z formula's termination check (`z > height + 1e-6`)
    /// compares in the same precision as the formula itself. `height` only
    /// bounds the loop; it does not enter the Z value, so an `f32` source
    /// (e.g. `host::object_bounds`'s `Point3.z: f32`) is widened here once.
    height: f64,
    /// Layer height for this object in mm. `f64` — feeds the Z formula.
    layer_height: f64,
    /// First layer height in mm. `f64` — feeds the Z formula.
    first_layer_height: f64,
    /// Number of raft layers contributed by this object.
    raft_layers: u32,
    /// Host-derived object-local top Zs; empty means "generate uniformly".
    layer_zs: Vec<f64>,
}

impl ObjectPlan {
    /// True when this object's native tops are an explicit host-derived schedule.
    fn has_explicit_schedule(&self) -> bool {
        !self.layer_zs.is_empty()
    }

    /// True when this object takes part in sync (docs/01 "Catch-Up Layer
    /// Semantics"): it has no explicit schedule, or its schedule is the uniform
    /// one, i.e. the first top is `first_layer_height` and every later step is
    /// `layer_height` (within [`Z_EPS`]).
    ///
    /// The host derives a schedule for every object (`query_z_grid` fills
    /// `layer_z_tops` from the height profile), so a plain object arrives with
    /// a uniform schedule. Only layer-range or variable-height schedules are
    /// non-uniform; those have no single step and are exempt from sync.
    fn syncs_as_uniform(&self) -> bool {
        let Some(first) = self.layer_zs.first() else {
            return true;
        };
        (first - self.first_layer_height).abs() < Z_EPS
            && self
                .layer_zs
                .windows(2)
                .all(|pair| (pair[1] - pair[0] - self.layer_height).abs() < Z_EPS)
    }
}

/// A merged global layer with per-object participation info.
#[derive(Debug, Clone)]
struct MergedLayer {
    /// Z coordinate of this layer.
    z: f32,
    /// Regions active at this layer.
    regions: Vec<RegionLayerProposal>,
    /// True on a planner sync plane (`merge_different_heights`).
    is_sync: bool,
}

fn raft_top(plans: &[ObjectPlan]) -> f64 {
    plans
        .iter()
        .filter(|plan| plan.raft_layers > 0)
        .map(|plan| {
            plan.first_layer_height + (f64::from(plan.raft_layers) - 1.0) * plan.layer_height
        })
        .fold(0.0, f64::max)
}

fn merge_raft_sequences(plans: &[ObjectPlan]) -> Vec<MergedLayer> {
    // Plane identity is decided in `f64` with the same `same_plane` rule as
    // `merge_different_heights` (tolerance or equal `f32` narrowing); the
    // single narrowing to the `f32` wire type happens in the `MergedLayer`
    // literal below. Narrowing earlier lets two `f64` raft planes less than
    // `Z_EPS` apart straddle an `f32` rounding midpoint and survive the dedup
    // as two global raft layers for one physical plane.
    let mut all_zs: Vec<f64> = plans
        .iter()
        .flat_map(|plan| {
            (0..plan.raft_layers)
                .map(|index| plan.first_layer_height + f64::from(index) * plan.layer_height)
        })
        .collect();
    all_zs.sort_by(f64::total_cmp);
    all_zs.dedup_by(|a, b| same_plane(*a, *b));

    all_zs
        .into_iter()
        .map(|z| {
            let regions = plans
                .iter()
                .filter_map(|plan| {
                    (0..plan.raft_layers)
                        .find(|index| {
                            let object_z =
                                plan.first_layer_height + f64::from(*index) * plan.layer_height;
                            same_plane(object_z, z)
                        })
                        .map(|index| RegionLayerProposal {
                            object_id: plan.object_id.clone(),
                            region_id: "0".to_string(),
                            effective_layer_height: if index == 0 {
                                plan.first_layer_height as f32
                            } else {
                                plan.layer_height as f32
                            },
                            is_catchup: false,
                            catchup_z_bottom: 0.0,
                        })
                })
                .collect();
            MergedLayer {
                z: z as f32,
                regions,
                is_sync: false,
            }
        })
        .collect()
}

/// Generate an object's native Z-plane sequence (object-local, no raft offset).
///
/// When `plan.layer_zs` is non-empty it is the authoritative host-derived
/// schedule and is returned verbatim in `f64`; the uniform formula is never
/// reapplied. Otherwise the uniform sequence is computed in `f64` using the
/// direct formula `first_layer_height + n * layer_height`.
///
/// The loop terminates on the layer **midpoint**, mirroring canonical
/// `generate_object_layers` (`Slicing.cpp`): `slice_z = print_z + 0.5 × height`
/// breaks when `slice_z >= object_print_z_height`. A top-based test would drop
/// the final layer of an object whose height is not an exact multiple of its
/// layer height (OrcaSlicer keeps base's 496th layer at a 99.2 top on a
/// 99.1598 mm object).
fn generate_object_layers_f64(plan: &ObjectPlan) -> Vec<f64> {
    if plan.has_explicit_schedule() {
        return plan.layer_zs.clone();
    }

    let mut layers = Vec::new();
    let first = plan.first_layer_height;
    let step = plan.layer_height;
    let height = plan.height;
    let mut n: u32 = 0;
    loop {
        let z_f64 = first + (n as f64) * step;
        let layer_step = if n == 0 { first } else { step };
        let slice_z = z_f64 - 0.5 * layer_step;
        if slice_z >= height {
            break;
        }
        layers.push(z_f64);
        n += 1;
    }
    layers
}

/// Effective layer height of an explicit schedule's native plane at `index`.
///
/// The step comes from adjacent `f64` schedule entries, not from the `f32`
/// print Zs, so `0.5 - 0.4` yields exactly `0.1f32` instead of the `f32`
/// subtraction's `0.099999994`. The first native plane is credited
/// `first_layer_height` (the schedule is host-derived ascending, so index `0`
/// is that first plane regardless of how many catch-up planes precede it).
fn explicit_schedule_step(plan: &ObjectPlan, index: usize) -> f32 {
    if index == 0 {
        plan.first_layer_height as f32
    } else {
        (plan.layer_zs[index] - plan.layer_zs[index - 1]) as f32
    }
}

/// Merge layer sequences from multiple objects into a global Z-plane sequence.
///
/// For objects with different layer heights this aligns them on LCM sync
/// planes (`merge_different_heights`).
fn merge_layer_sequences(plans: &[ObjectPlan], raft_top: f64) -> Vec<MergedLayer> {
    if plans.is_empty() {
        return Vec::new();
    }

    // If all objects have the same layer height and none carries an explicit
    // schedule, simple merge. A single explicit schedule makes the merged
    // sequence non-uniform, so the general path must own the whole merge (the
    // fast path below has no schedule concept and would ignore `layer_zs`).
    let all_same_height = plans.iter().all(|p| {
        !p.has_explicit_schedule()
            && (p.layer_height - plans[0].layer_height).abs() < Z_EPS
            && (p.first_layer_height - plans[0].first_layer_height).abs() < Z_EPS
    });

    if all_same_height {
        return merge_same_height(plans, raft_top);
    }

    merge_different_heights(plans, raft_top)
}

/// Merge layers for objects that all share the same layer height.
fn merge_same_height(plans: &[ObjectPlan], raft_top: f64) -> Vec<MergedLayer> {
    // Find max height across all objects
    let max_height = plans.iter().map(|p| p.height).fold(0.0f64, f64::max);

    let first = &plans[0];
    let mut layers = Vec::new();
    let first_z_f64 = first.first_layer_height;
    let lh_f64 = first.layer_height;

    let mut n: u32 = 0;
    loop {
        let base_z_f64 = first_z_f64 + (n as f64) * lh_f64;
        // Canonical termination is the layer midpoint, not the top: the layer
        // exists while `slice_z = print_z + 0.5 × height` is below the object
        // height (`generate_object_layers`, `Slicing.cpp`).
        let layer_step = if n == 0 {
            first.first_layer_height
        } else {
            lh_f64
        };
        let slice_z_f64 = base_z_f64 - 0.5 * layer_step;
        if slice_z_f64 >= max_height {
            break;
        }
        let z_f64 = raft_top + base_z_f64;
        let regions: Vec<RegionLayerProposal> = plans
            .iter()
            .filter(|p| {
                let object_step = if n == 0 {
                    p.first_layer_height
                } else {
                    p.layer_height
                };
                base_z_f64 - 0.5 * object_step < p.height
            })
            .map(|p| {
                let effective_lh = if layers.is_empty() {
                    p.first_layer_height
                } else {
                    p.layer_height
                };
                RegionLayerProposal {
                    object_id: p.object_id.clone(),
                    region_id: "0".to_string(),
                    effective_layer_height: effective_lh as f32,
                    is_catchup: false,
                    catchup_z_bottom: 0.0,
                }
            })
            .collect();

        if !regions.is_empty() {
            // Single terminal `as f32` cast: the Z is computed entirely in `f64`.
            layers.push(MergedLayer {
                z: z_f64 as f32,
                regions,
                is_sync: false,
            });
        }
        n += 1;
    }
    layers
}

/// Plane-matching tolerance in millimetres. Every merge path spells it
/// `Z_EPS`: the sync grid, the global-Z and raft dedups, the per-object row
/// and raft-index matches, and `all_same_height`'s uniform-schedule comparison.
const Z_EPS: f64 = 1e-6;

/// Whether two `f64` plane Zs are one physical plane.
///
/// The first clause is the tolerance: two planes less than `Z_EPS` apart are
/// one plane regardless of what the `f32` wire type does with them — above
/// ~8.39 mm one `f32` ulp exceeds `Z_EPS`, so narrowing before comparing can
/// split one physical plane into two global layers. The second clause keeps
/// the emitted `LayerProposal.z` sequence strictly ascending when the wire
/// type cannot represent the gap: two planes `>= Z_EPS` apart that narrow to
/// the same `f32` must still merge, or the run would emit two proposals at
/// one z.
fn same_plane(a: f64, b: f64) -> bool {
    (a - b).abs() < Z_EPS || (a as f32) == (b as f32)
}

/// Millimetres per internal coordinate unit (1 unit = 100 nm,
/// `docs/08_coordinate_system.md`). Layer steps are reduced to whole units
/// before the LCM so the sync interval is always defined.
const UNITS_PER_MM: f64 = 10_000.0;

/// The sync planes of a mixed-height print, object-local (no raft offset):
/// `origin + k * interval` for `k >= 0`.
///
/// `origin` is the highest first-layer top among the uniform objects and
/// `interval` is the LCM of their layer steps in 100 nm units
/// (docs/01 "Catch-Up Layer Semantics").
#[derive(Debug, Clone, Copy, PartialEq)]
struct SyncGrid {
    origin: f64,
    interval: f64,
}

impl SyncGrid {
    /// The grid for `plans`, or `None` when fewer than two distinct uniform
    /// layer steps exist (no object pair needs re-aligning).
    ///
    /// Objects with a non-uniform schedule never take part: they have no
    /// single step (`ObjectPlan::syncs_as_uniform`).
    fn for_plans(plans: &[ObjectPlan]) -> Option<Self> {
        let uniform: Vec<&ObjectPlan> = plans
            .iter()
            .filter(|plan| plan.syncs_as_uniform())
            .collect();
        let mut steps: Vec<u64> = uniform
            .iter()
            .map(|plan| step_units(plan.layer_height))
            .collect();
        steps.sort_unstable();
        steps.dedup();
        if steps.len() < 2 {
            return None;
        }
        let origin = uniform
            .iter()
            .map(|plan| plan.first_layer_height)
            .fold(0.0_f64, f64::max);
        // A saturated LCM is larger than any printable object: only the
        // origin plane remains a sync plane.
        let interval_units = steps
            .iter()
            .try_fold(1_u64, |acc, &step| lcm(acc, step))
            .unwrap_or(u64::MAX);
        Some(Self {
            origin,
            interval: interval_units as f64 / UNITS_PER_MM,
        })
    }

    /// The first sync plane strictly above `z` (object-local).
    fn next_after(&self, z: f64) -> f64 {
        if z < self.origin - Z_EPS {
            return self.origin;
        }
        let mut k = ((z - self.origin) / self.interval).floor().max(0.0);
        let mut plane = self.origin + k * self.interval;
        while plane <= z + Z_EPS {
            k += 1.0;
            plane = self.origin + k * self.interval;
        }
        plane
    }

    /// True when `z` (object-local) is a sync plane.
    fn contains(&self, z: f64) -> bool {
        if z < self.origin - Z_EPS {
            return false;
        }
        let k = ((z - self.origin) / self.interval).round();
        (self.origin + k * self.interval - z).abs() < Z_EPS
    }
}

/// A layer step in whole 100 nm units (at least 1).
fn step_units(layer_height_mm: f64) -> u64 {
    ((layer_height_mm * UNITS_PER_MM).round() as u64).max(1)
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `None` on overflow.
fn lcm(a: u64, b: u64) -> Option<u64> {
    (a / gcd(a, b)).checked_mul(b)
}

/// One object's row on one global plane, before the global merge.
#[derive(Debug, Clone)]
struct ObjectRow {
    /// Object-local plane Z (no raft offset), used for sync-grid matching.
    local_z: f64,
    region: RegionLayerProposal,
}

/// Credit of an object's own schedule plane `index`: the explicit schedule's
/// own step, or `first_layer_height` then `layer_height` for the formula.
fn native_credit(plan: &ObjectPlan, index: usize) -> f32 {
    if plan.has_explicit_schedule() {
        explicit_schedule_step(plan, index)
    } else if index == 0 {
        plan.first_layer_height as f32
    } else {
        plan.layer_height as f32
    }
}

fn native_row(plan: &ObjectPlan, local_z: f64, credit: f32) -> ObjectRow {
    ObjectRow {
        local_z,
        region: RegionLayerProposal {
            object_id: plan.object_id.clone(),
            region_id: "0".to_string(),
            effective_layer_height: credit,
            is_catchup: false,
            catchup_z_bottom: 0.0,
        },
    }
}

/// An object's own schedule (`generate_object_layers_f64`) verbatim: the rows
/// of an object that does not sync, or of any object when no grid exists.
fn native_rows(plan: &ObjectPlan) -> Vec<ObjectRow> {
    generate_object_layers_f64(plan)
        .into_iter()
        .enumerate()
        .map(|(index, local_z)| native_row(plan, local_z, native_credit(plan, index)))
        .collect()
}

/// Rows of a syncing object under the sync model.
///
/// Between sync planes the object prints only at its own planes: its schedule
/// (`generate_object_layers_f64`) verbatim until its first catch-up. When a
/// sync plane falls strictly between its previous row and its next plane, it
/// emits one catch-up row from the previous row's top up to the sync plane and
/// restarts its grid there, so its following planes are
/// `sync + m * layer_height`. A plane is therefore always credited its own
/// step, never a band a catch-up already covered.
///
/// Schedule planes are taken as the schedule lists them. Catch-up and
/// re-based rows end on the canonical midpoint rule (`generate_object_layers`,
/// `Slicing.cpp`): a row exists while the middle of its band is below the
/// object height.
fn synced_rows(plan: &ObjectPlan, raft_top: f64, grid: SyncGrid) -> Vec<ObjectRow> {
    let schedule = generate_object_layers_f64(plan);
    let mut rows = Vec::new();
    let mut last = 0.0_f64;
    // `None` while following the schedule; `Some(anchor)` after a re-base.
    let mut rebased: Option<f64> = None;
    let mut m: usize = 0;
    loop {
        // The object's next own plane, if it has one left.
        let next = match rebased {
            None => schedule.get(m).map(|&z| (z, native_credit(plan, m))),
            Some(anchor) => {
                let z = anchor + m as f64 * plan.layer_height;
                (z - 0.5 * plan.layer_height < plan.height).then_some((z, plan.layer_height as f32))
            }
        };
        let sync = grid.next_after(last);
        // A sync plane below the next own plane (or past the object's last
        // one) is a catch-up candidate; it still ends on the midpoint rule.
        if sync < next.map_or(f64::INFINITY, |(z, _)| z) - Z_EPS {
            if 0.5 * (last + sync) >= plan.height {
                break;
            }
            rows.push(ObjectRow {
                local_z: sync,
                region: RegionLayerProposal {
                    object_id: plan.object_id.clone(),
                    region_id: "0".to_string(),
                    effective_layer_height: (sync - last) as f32,
                    is_catchup: true,
                    catchup_z_bottom: (raft_top + last) as f32,
                },
            });
            last = sync;
            rebased = Some(sync + plan.layer_height);
            m = 0;
            continue;
        }
        let Some((native, credit)) = next else {
            break;
        };
        rows.push(native_row(plan, native, credit));
        last = native;
        m += 1;
    }
    rows
}

/// Merge layers for objects with different layer heights (docs/01
/// "Catch-Up Layer Semantics").
///
/// Each object contributes rows only at its own planes, plus one catch-up row
/// per sync plane it would otherwise miss (`synced_rows`). A global
/// layer exists at every Z some object has a row at; objects without a row
/// there are absent from it. A global layer is a sync layer when it sits on
/// the sync grid and carries uniform rows of at least two distinct steps.
fn merge_different_heights(plans: &[ObjectPlan], raft_top: f64) -> Vec<MergedLayer> {
    let grid = SyncGrid::for_plans(plans);
    let per_object: Vec<Vec<ObjectRow>> = plans
        .iter()
        .map(|plan| match grid {
            Some(grid) if plan.syncs_as_uniform() => synced_rows(plan, raft_top, grid),
            _ => native_rows(plan),
        })
        .collect();

    // Plane identity is decided in `f64` (see `same_plane`); the single
    // narrowing to the `f32` wire type happens in the `MergedLayer` literal
    // below. Narrowing earlier drifts: the `f32` bit pattern of `0.2` is
    // `0.20000000298...`, so `93 * 0.2` re-widened lands on `18.80000114...`
    // instead of the STL's `f32(18.8) = 18.79999924`, which misses the vertex
    // in `classify_vertex` (the benchy z=18.8 regression), and two `f64`
    // planes less than `Z_EPS` apart can narrow to adjacent `f32`s and
    // survive an `f32` dedup as two global layers for one physical plane.
    // Canonical `generate_object_layers` (`Slicing.cpp`) computes layer Z in
    // `coordf_t`.
    let print_z = |row: &ObjectRow| raft_top + row.local_z;
    let mut all_zs: Vec<f64> = per_object.iter().flatten().map(print_z).collect();
    all_zs.sort_by(f64::total_cmp);
    all_zs.dedup_by(|a, b| same_plane(*a, *b));

    let mut cursors = vec![0_usize; plans.len()];
    let mut layers = Vec::with_capacity(all_zs.len());
    for z in all_zs {
        let mut regions = Vec::new();
        let mut uniform_steps: Vec<u64> = Vec::new();
        let mut on_grid = false;
        for (i, plan) in plans.iter().enumerate() {
            let Some(row) = per_object[i].get(cursors[i]) else {
                continue;
            };
            if !same_plane(print_z(row), z) {
                continue;
            }
            cursors[i] += 1;
            if plan.syncs_as_uniform() {
                uniform_steps.push(step_units(plan.layer_height));
                on_grid |= grid.is_some_and(|grid| grid.contains(row.local_z));
            }
            regions.push(row.region.clone());
        }
        uniform_steps.sort_unstable();
        uniform_steps.dedup();
        layers.push(MergedLayer {
            z: z as f32,
            regions,
            is_sync: on_grid && uniform_steps.len() >= 2,
        });
    }
    layers
}

#[cfg(test)]
mod numeric_guard_tests {
    use super::*;

    /// AC-7 (packet 08) — TEST_OR_DOC regression pin crediting packet 06
    /// commit `c43e8809`: both Z-plane sorts already compare with
    /// `f64::total_cmp` over `Vec<f64>`, so a plan carrying `raft_layers > 0`
    /// and a NaN `layer_height` returns a layer vector instead of panicking,
    /// sorted with the NaN plane last. This pins the packet-06 behaviour; it
    /// is not a red-first production-change test, and the sort substitution
    /// it once prescribed (`f32::total_cmp`) is obsolete — re-implementing it
    /// would revert packet 06's `f64` precision work.
    ///
    /// The pin constructs the private `ObjectPlan` directly, bypassing the
    /// AC-6 boundary validation that now rejects NaN heights upstream, so it
    /// exercises the sort itself.
    #[test]
    fn merge_raft_sequences_totally_orders_nan_planes() {
        // exhaustive: every field defines this raft-merge fixture.
        let finite = ObjectPlan {
            object_id: "finite".to_string(),
            height: 1.0,
            layer_height: 0.2,
            first_layer_height: 0.2,
            raft_layers: 2,
            layer_zs: Vec::new(),
        };
        // exhaustive: every field defines this NaN-height raft fixture.
        let nan = ObjectPlan {
            object_id: "nan".to_string(),
            height: 1.0,
            layer_height: f64::NAN,
            first_layer_height: 0.2,
            raft_layers: 1,
            layer_zs: Vec::new(),
        };

        // Pre-c43e8809 the `partial_cmp(...).unwrap()` sort panicked here.
        let layers = merge_raft_sequences(&[finite, nan]);

        // The finite plan contributes two planes (0.2, 0.4); the NaN plan
        // contributes one NaN plane (`first + 0 * NaN` is NaN).
        assert_eq!(layers.len(), 3, "expected 2 finite planes + 1 NaN plane");
        assert!(
            layers[..2].iter().all(|layer| layer.z.is_finite()),
            "finite planes sort before NaN under f64::total_cmp: {:?}",
            layers.iter().map(|layer| layer.z).collect::<Vec<_>>()
        );
        assert!(
            layers[2].z.is_nan(),
            "the NaN plane sorts last under f64::total_cmp, got {:?}",
            layers.iter().map(|layer| layer.z).collect::<Vec<_>>()
        );
    }
}

#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;
