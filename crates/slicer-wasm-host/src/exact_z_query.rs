//! Host-owned exact-Z geometry queries for support family planners.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use slicer_core::algos::mesh_cross_section::cross_section_at_z;
use slicer_core::{slice_mesh_ex, sort_slice_planes};
use slicer_ir::{
    mm_to_units, units_to_mm, ExPolygon, MeshIR, ObjectMesh, PaintValue, Point2, Point3, Polygon,
    SliceIR, SupportAnalysisIR,
};

/// Immutable result of one normalized support geometry query.
#[derive(Debug, Clone, PartialEq)]
pub struct ExactZSupportQuery {
    /// Requested physical Z in canonical repository units.
    pub z_units: i64,
    /// Model occupancy at the requested exact Z.
    pub occupancy: Vec<ExPolygon>,
    /// Geometry that blocks support routing at this Z.
    pub blockers: Vec<ExPolygon>,
    /// Model top surfaces and the build-plate termination surface.
    pub termination_surfaces: Vec<ExPolygon>,
    /// Conservative envelope before family-specific tightening.
    pub baseline_envelope: Vec<ExPolygon>,
}

/// Full immutable-cache identity: object, region, ordered source chain, and Z.
/// The chain is part of the identity even though occupancy remains object-wide;
/// an empty chain is the exact identity of a genuinely chain-less source,
/// never a wildcard.
type QueryKey = (String, u64, Vec<(String, PaintValue)>, i64);

/// Geometry terms that depend on the object alone, never on the requested Z.
struct ObjectGeometry {
    /// World-space mesh; also the source of every per-Z cross-section.
    world_mesh: slicer_ir::IndexedTriangleSet,
    /// Build-plate termination rectangle derived from the world bounds.
    plate: ExPolygon,
    /// Cross-section at the object's constant maximum Z.
    top: Vec<ExPolygon>,
    /// Cross-sections already computed, keyed by canonical Z units.
    ///
    /// The mesh occupancy is object-wide (the query's `region_id` is reserved
    /// for future clipping, not part of this computation), so one entry serves
    /// every region queried at the same Z. [`ExactZQueryService::prefetch_cross_sections`]
    /// fills this in a single batched mesh walk.
    cross_sections: Mutex<HashMap<i64, Arc<Vec<ExPolygon>>>>,
}

/// Thread-safe, immutable-result cache for exact-Z support geometry.
pub struct ExactZQueryService {
    mesh: Arc<MeshIR>,
    cache: Mutex<HashMap<QueryKey, Arc<ExactZSupportQuery>>>,
    object_geometry: Mutex<HashMap<String, Arc<ObjectGeometry>>>,
    geometry_builds: AtomicUsize,
    /// Host print-plane occupancy this service may serve without slicing (see
    /// [`ExactZQueryService::with_print_plane_occupancy`]).
    print_planes: Option<Arc<SupportAnalysisIR>>,
    /// `object_id -> plane f32 bits -> index into print_planes' entries`.
    seeded: HashMap<String, HashMap<u32, usize>>,
}

impl ExactZQueryService {
    /// Create a service over host-owned mesh data.
    pub fn new(mesh: Arc<MeshIR>) -> Self {
        Self {
            mesh,
            cache: Mutex::new(HashMap::new()),
            object_geometry: Mutex::new(HashMap::new()),
            geometry_builds: AtomicUsize::new(0),
            print_planes: None,
            seeded: HashMap::new(),
        }
    }

    /// A service that serves the host's own print-plane occupancy instead of
    /// re-slicing the mesh at those planes.
    ///
    /// `SupportAnalysisIR::print_plane_occupancy` is, per `(object, layer)`,
    /// `slice_mesh_ex(object_world_mesh(object), [units_to_mm(mm_to_units(z))])`
    /// with `z` the layer's slice Z (`collect_print_plane_occupancy`,
    /// `crates/slicer-runtime/src/builtins/support_analysis_producer.rs`). The
    /// occupancy this service would compute for the same object at the same
    /// `f32` plane is `slice_mesh_ex(world_mesh(object), [plane])`, and
    /// `slice_mesh_ex` builds each plane independently of the rest of its
    /// batch. The two are therefore identical whenever the two world meshes
    /// are, and an entry is seeded only when that holds by construction:
    ///
    /// - the object exists in `mesh` with at least one vertex, so the per-query
    ///   path would have answered rather than refused;
    /// - its transform is affine with `m[15] == 1`, where
    ///   `slicer_core::transform_point3` and this module's `transform` perform
    ///   the identical `f64` arithmetic (they differ only for projective or
    ///   all-zero matrices);
    /// - the plane is keyed by its exact `f32` bits, recomputed from `slices`
    ///   exactly as the producer computed it.
    ///
    /// Anything else — another object, a plane that is not a print plane, an
    /// unseedable object — falls through to the unchanged slicing path. The
    /// caller must pass the analysis committed from this same `mesh` (the
    /// prepass passes its blackboard's, which only the host builtin writes).
    pub fn with_print_plane_occupancy(
        mesh: Arc<MeshIR>,
        analysis: Arc<SupportAnalysisIR>,
        slices: &[SliceIR],
    ) -> Self {
        let mut seeded: HashMap<String, HashMap<u32, usize>> = HashMap::new();
        for (index, entry) in analysis.print_plane_occupancy.iter().enumerate() {
            let Some(object) = mesh
                .objects
                .iter()
                .find(|object| object.id == entry.object_id)
            else {
                continue;
            };
            if object.mesh.vertices.is_empty() || !is_plain_affine(&object.transform.matrix) {
                continue;
            }
            // The producer's plane for this (object, layer): the first slice of
            // that layer carrying a non-empty region of the object.
            let Some(slice) = slices.iter().find(|slice| {
                slice.global_layer_index == entry.global_support_layer_index
                    && slice.regions.iter().any(|region| {
                        region.object_id == entry.object_id && !region.polygons.is_empty()
                    })
            }) else {
                continue;
            };
            let plane = units_to_mm(mm_to_units(slice.z));
            seeded
                .entry(entry.object_id.clone())
                .or_default()
                .entry(plane.to_bits())
                .or_insert(index);
        }
        Self {
            print_planes: Some(analysis),
            seeded,
            ..Self::new(mesh)
        }
    }

    /// Number of `(object, plane)` print planes served without slicing.
    pub fn seeded_plane_count(&self) -> usize {
        self.seeded.values().map(HashMap::len).sum()
    }

    fn seeded_occupancy(&self, object_id: &str, physical_z_mm: f32) -> Option<&[ExPolygon]> {
        let index = *self.seeded.get(object_id)?.get(&physical_z_mm.to_bits())?;
        Some(&self.print_planes.as_ref()?.print_plane_occupancy[index].polygons)
    }

    /// Run `read` on the model occupancy at `physical_z_mm` — exactly
    /// [`ExactZQueryService::query`]'s `occupancy`, with the same refusals —
    /// without building the rest of the query result.
    pub fn with_occupancy<R>(
        &self,
        object_id: &str,
        physical_z_mm: f32,
        read: impl FnOnce(&[ExPolygon]) -> R,
    ) -> Result<R, String> {
        if !physical_z_mm.is_finite() {
            return Err("exact-z-support-query: Z must be finite".into());
        }
        if let Some(occupancy) = self.seeded_occupancy(object_id, physical_z_mm) {
            return Ok(read(occupancy));
        }
        let geometry = self.object_geometry(object_id)?;
        let section = Self::cross_section(&geometry, mm_to_units(physical_z_mm), physical_z_mm)?;
        Ok(read(&section))
    }

    /// The memoized cross-section at `z_units`, computing it at
    /// `physical_z_mm` on a miss.
    fn cross_section(
        geometry: &ObjectGeometry,
        z_units: i64,
        physical_z_mm: f32,
    ) -> Result<Arc<Vec<ExPolygon>>, String> {
        if let Some(section) = geometry
            .cross_sections
            .lock()
            .map_err(|_| "exact-z-support-query: cache poisoned")?
            .get(&z_units)
        {
            return Ok(Arc::clone(section));
        }
        let section = Arc::new(cross_section_at_z(&geometry.world_mesh, physical_z_mm));
        Ok(Arc::clone(
            geometry
                .cross_sections
                .lock()
                .map_err(|_| "exact-z-support-query: cache poisoned")?
                .entry(z_units)
                .or_insert(section),
        ))
    }

    /// Number of per-object geometry entries this service has built.
    ///
    /// Diagnostic surface for the memo's identity contract: the z-independent
    /// terms (world mesh, bounds, plate rectangle, top-Z cross-section) are
    /// built once per object, however many Z values that object is queried at.
    pub fn geometry_build_count(&self) -> usize {
        self.geometry_builds.load(Ordering::Relaxed)
    }

    /// Query one object and source region at an exact physical Z in millimeters.
    /// The region and ordered `variant_chain` are part of the cache identity
    /// even though mesh occupancy is currently object-wide, so two queries that
    /// differ only by chain (including chain order) never share a cached
    /// result; an empty slice is the exact identity of a chain-less source.
    pub fn query(
        &self,
        object_id: &str,
        region_id: u64,
        variant_chain: &[(String, PaintValue)],
        physical_z_mm: f32,
    ) -> Result<Arc<ExactZSupportQuery>, String> {
        if !physical_z_mm.is_finite() {
            return Err("exact-z-support-query: Z must be finite".into());
        }
        let z_units = mm_to_units(physical_z_mm);
        let key = (
            object_id.to_owned(),
            region_id,
            variant_chain.to_vec(),
            z_units,
        );
        if let Some(result) = self
            .cache
            .lock()
            .map_err(|_| "exact-z-support-query: cache poisoned")?
            .get(&key)
        {
            return Ok(Arc::clone(result));
        }

        let geometry = self.object_geometry(object_id)?;
        let occupancy = (*Self::cross_section(&geometry, z_units, physical_z_mm)?).clone();
        let result = Arc::new(ExactZSupportQuery {
            z_units,
            blockers: occupancy.clone(),
            occupancy,
            termination_surfaces: geometry
                .top
                .iter()
                .cloned()
                .chain(std::iter::once(geometry.plate.clone()))
                .collect(),
            baseline_envelope: vec![geometry.plate.clone()],
        });
        self.cache
            .lock()
            .map_err(|_| "exact-z-support-query: cache poisoned")?
            .insert(key, Arc::clone(&result));
        Ok(result)
    }

    /// Precompute the cross-sections at a set of physical Z values for one
    /// object in a single batched mesh walk.
    ///
    /// `slice_mesh_ex` assigns each triangle to the planes it crosses and
    /// builds every plane independently, so the batched result for a plane is
    /// identical to the single-plane call the per-query path makes; t95 measured
    /// 431 of 431 planes equal, polygon for polygon, on the base supports-on
    /// cells.
    ///
    /// Plane ordering and finiteness are owned by [`sort_slice_planes`]: the
    /// deduped candidate list is normalized through it, and a list containing
    /// a non-finite plane is rejected all-or-nothing, filling nothing.
    ///
    /// Failures are deliberately not surfaced: an unknown object or a poisoned
    /// lock only means the prefetch filled nothing, and the per-query path then
    /// degrades that entry exactly as it does today
    /// (`body rejected: exact-Z query unavailable`).
    pub fn prefetch_cross_sections(&self, object_id: &str, zs_mm: &[f32]) {
        // Seeded print planes are never read from the memo, so they are not
        // sliced; an all-seeded object needs no geometry at all.
        let zs_mm: Vec<f32> = zs_mm
            .iter()
            .copied()
            .filter(|&z| self.seeded_occupancy(object_id, z).is_none())
            .collect();
        if zs_mm.is_empty() {
            return;
        }
        let Ok(geometry) = self.object_geometry(object_id) else {
            return;
        };
        // Collect the deduped candidate planes, keyed by canonical Z units and
        // skipping planes the memo already holds.
        let candidates: Vec<f32> = {
            let Ok(memo) = geometry.cross_sections.lock() else {
                return;
            };
            let mut seen = std::collections::HashSet::new();
            let mut candidates = Vec::new();
            for &z in &zs_mm {
                let z_units = mm_to_units(z);
                if memo.contains_key(&z_units) || !seen.insert(z_units) {
                    continue;
                }
                candidates.push(z);
            }
            candidates
        };
        // `slice_mesh_ex` binary-searches the plane list, so it must be
        // ascending and finite; sort_slice_planes owns that precondition and
        // rejects a non-finite list all-or-nothing (filling nothing), which is
        // what the per-query path degrades to anyway.
        let Ok(planes) = sort_slice_planes(&candidates) else {
            return;
        };
        if planes.is_empty() {
            return;
        }
        // Rebuild (plane, z_units) from the sorted planes: mm_to_units(plane)
        // is the same canonical key the dedup used, and the returned layers
        // follow the sorted order.
        let pending: Vec<(f32, i64)> = planes.iter().map(|&z| (z, mm_to_units(z))).collect();
        let sections = slice_mesh_ex(&geometry.world_mesh, &planes);
        let Ok(mut memo) = geometry.cross_sections.lock() else {
            return;
        };
        for ((_, z_units), section) in pending.into_iter().zip(sections) {
            memo.entry(z_units).or_insert_with(|| Arc::new(section));
        }
    }

    /// Resolve (building once per object) the terms that do not depend on Z.
    ///
    /// The lookup, the world-space transform, the bounds-derived plate and the
    /// constant top-Z cross-section all read the object alone, so a cache hit
    /// here returns values identical to every earlier query on that object.
    /// Concurrent first queries may build the same terms twice; only the first
    /// inserted entry is retained, and the terms are equal either way.
    fn object_geometry(&self, object_id: &str) -> Result<Arc<ObjectGeometry>, String> {
        if let Some(geometry) = self
            .object_geometry
            .lock()
            .map_err(|_| "exact-z-support-query: cache poisoned")?
            .get(object_id)
        {
            return Ok(Arc::clone(geometry));
        }
        let object = self
            .mesh
            .objects
            .iter()
            .find(|object| object.id == object_id)
            .ok_or_else(|| format!("exact-z-support-query: object '{object_id}' not found"))?;
        let world_mesh = world_mesh(object);
        let bbox = world_bounds(&world_mesh)
            .ok_or_else(|| format!("exact-z-support-query: object '{object_id}' has empty mesh"))?;
        let geometry = Arc::new(ObjectGeometry {
            plate: rectangle(bbox.0, bbox.1, bbox.2, bbox.3),
            top: cross_section_at_z(&world_mesh, bbox.5),
            world_mesh,
            cross_sections: Mutex::new(HashMap::new()),
        });
        let mut guard = self
            .object_geometry
            .lock()
            .map_err(|_| "exact-z-support-query: cache poisoned")?;
        match guard.entry(object_id.to_owned()) {
            Entry::Occupied(entry) => Ok(Arc::clone(entry.get())),
            Entry::Vacant(entry) => {
                self.geometry_builds.fetch_add(1, Ordering::Relaxed);
                Ok(Arc::clone(entry.insert(geometry)))
            }
        }
    }
}

/// Affine with `m[15] == 1` and no projective row: the matrices for which this
/// module's `transform` and `slicer_core::transform_point3` agree bit for bit
/// (`transform_point3` divides by `w = 1.0` and only special-cases the all-zero
/// matrix, which `m[15] == 1` excludes).
fn is_plain_affine(matrix: &[f64; 16]) -> bool {
    matrix[3] == 0.0 && matrix[7] == 0.0 && matrix[11] == 0.0 && matrix[15] == 1.0
}

fn world_mesh(object: &ObjectMesh) -> slicer_ir::IndexedTriangleSet {
    slicer_ir::IndexedTriangleSet {
        vertices: object
            .mesh
            .vertices
            .iter()
            .map(|p| transform(&object.transform.matrix, p))
            .collect(),
        indices: object.mesh.indices.clone(),
    }
}

fn transform(matrix: &[f64; 16], p: &Point3) -> Point3 {
    Point3 {
        x: (matrix[0] * p.x as f64 + matrix[4] * p.y as f64 + matrix[8] * p.z as f64 + matrix[12])
            as f32,
        y: (matrix[1] * p.x as f64 + matrix[5] * p.y as f64 + matrix[9] * p.z as f64 + matrix[13])
            as f32,
        z: (matrix[2] * p.x as f64 + matrix[6] * p.y as f64 + matrix[10] * p.z as f64 + matrix[14])
            as f32,
    }
}

fn world_bounds(mesh: &slicer_ir::IndexedTriangleSet) -> Option<(i64, i64, i64, i64, f32, f32)> {
    let first = mesh.vertices.first()?;
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (first.x, first.x, first.y, first.y);
    let (mut min_z, mut max_z) = (first.z, first.z);
    for p in &mesh.vertices[1..] {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
        min_z = min_z.min(p.z);
        max_z = max_z.max(p.z);
    }
    Some((
        mm_to_units(min_x),
        mm_to_units(max_x),
        mm_to_units(min_y),
        mm_to_units(max_y),
        min_z,
        max_z,
    ))
}

fn rectangle(min_x: i64, max_x: i64, min_y: i64, max_y: i64) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: min_x, y: min_y },
                Point2 { x: max_x, y: min_y },
                Point2 { x: max_x, y: max_y },
                Point2 { x: min_x, y: max_y },
            ],
        },
        holes: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{ExactZQueryService, QueryKey};
    use slicer_ir::{IndexedTriangleSet, MeshIR, ObjectMesh, PaintValue, Point3, Transform3d};
    use std::collections::BTreeSet;
    use std::sync::Arc;

    /// One nonempty physical object (a 10 mm cube) shared by every query in
    /// `query_cache_identity_includes_ordered_source_chain`; only the chain
    /// varies across calls.
    fn cube_mesh() -> MeshIR {
        MeshIR {
            objects: vec![ObjectMesh {
                id: "object-a".into(),
                mesh: IndexedTriangleSet {
                    vertices: vec![
                        Point3 {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        Point3 {
                            x: 10.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        Point3 {
                            x: 10.0,
                            y: 10.0,
                            z: 0.0,
                        },
                        Point3 {
                            x: 0.0,
                            y: 10.0,
                            z: 0.0,
                        },
                        Point3 {
                            x: 0.0,
                            y: 0.0,
                            z: 10.0,
                        },
                        Point3 {
                            x: 10.0,
                            y: 0.0,
                            z: 10.0,
                        },
                        Point3 {
                            x: 10.0,
                            y: 10.0,
                            z: 10.0,
                        },
                        Point3 {
                            x: 0.0,
                            y: 10.0,
                            z: 10.0,
                        },
                    ],
                    indices: vec![
                        0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 4, 5, 0, 5, 1, 1, 5, 6, 1, 6, 2, 2,
                        6, 7, 2, 7, 3, 3, 7, 4, 3, 4, 0,
                    ],
                },
                transform: Transform3d {
                    matrix: [
                        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0,
                        1.0,
                    ],
                },
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn query_cache_identity_includes_ordered_source_chain() {
        let service = ExactZQueryService::new(Arc::new(cube_mesh()));
        let object_id = "object-a";
        let region_id = 7u64;
        // Intermediate Z through the 10 mm cube: nonempty physical occupancy,
        // shared by every call below.
        let physical_z_mm = 4.321f32;

        let empty: Vec<(String, PaintValue)> = Vec::new();
        let chain_a: Vec<(String, PaintValue)> = vec![
            ("wall".to_string(), PaintValue::ToolIndex(1)),
            ("top".to_string(), PaintValue::Flag(true)),
        ];
        let reversed: Vec<(String, PaintValue)> = chain_a.iter().cloned().rev().collect();
        let sibling: Vec<(String, PaintValue)> = vec![
            ("wall".to_string(), PaintValue::ToolIndex(2)),
            ("top".to_string(), PaintValue::Flag(true)),
        ];

        let empty_result = service
            .query(object_id, region_id, &empty, physical_z_mm)
            .expect("empty-chain query");
        let chain_a_result = service
            .query(object_id, region_id, &chain_a, physical_z_mm)
            .expect("chain query");
        let chain_a_cached = service
            .query(object_id, region_id, &chain_a, physical_z_mm)
            .expect("cached chain query");
        let reversed_result = service
            .query(object_id, region_id, &reversed, physical_z_mm)
            .expect("reversed-chain query");
        let sibling_result = service
            .query(object_id, region_id, &sibling, physical_z_mm)
            .expect("sibling-chain query");

        // Same full key (object, region, ordered chain, Z) reuses the immutable
        // cached Arc; differing chains never do.
        assert!(
            Arc::ptr_eq(&chain_a_result, &chain_a_cached),
            "same full key must reuse one cached Arc"
        );
        assert!(
            !Arc::ptr_eq(&chain_a_result, &reversed_result),
            "reordered chain must not reuse another chain's Arc"
        );
        assert!(
            !Arc::ptr_eq(&chain_a_result, &sibling_result),
            "sibling chain must not reuse another chain's Arc"
        );
        assert!(
            !Arc::ptr_eq(&empty_result, &chain_a_result),
            "empty chain must not reuse a nonempty chain's Arc"
        );

        // Actual cached entries: one per distinct full identity. The expected
        // keys are built independently from the literal unit conversion
        // (4.321 mm = 43_210 canonical units).
        let cached: BTreeSet<QueryKey> = service
            .cache
            .lock()
            .expect("exact-z cache lock")
            .keys()
            .cloned()
            .collect();
        let expected: BTreeSet<QueryKey> = [
            (object_id.to_string(), region_id, empty.clone(), 43_210i64),
            (object_id.to_string(), region_id, chain_a.clone(), 43_210i64),
            (
                object_id.to_string(),
                region_id,
                reversed.clone(),
                43_210i64,
            ),
            (object_id.to_string(), region_id, sibling.clone(), 43_210i64),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            cached.len(),
            4,
            "each distinct full source identity has its own cache entry"
        );
        assert_eq!(
            cached, expected,
            "cached keys are exactly the independently expected full identities"
        );

        // The query geometry stays object-wide: every result is the identical
        // physical result, regardless of which source chain asked.
        assert_eq!(empty_result.z_units, 43_210);
        assert!(
            !empty_result.occupancy.is_empty(),
            "the cube intersects the intermediate Z with nonempty occupancy"
        );
        for (label, result) in [
            ("nonempty chain", &chain_a_result),
            ("reversed chain", &reversed_result),
            ("sibling chain", &sibling_result),
        ] {
            assert_eq!(result.z_units, empty_result.z_units, "{label}: z_units");
            assert_eq!(
                result.occupancy, empty_result.occupancy,
                "{label}: occupancy remains object-wide"
            );
            assert_eq!(
                result.blockers, empty_result.blockers,
                "{label}: blockers remain object-wide"
            );
            assert_eq!(
                result.termination_surfaces, empty_result.termination_surfaces,
                "{label}: termination surfaces remain object-wide"
            );
            assert_eq!(
                result.baseline_envelope, empty_result.baseline_envelope,
                "{label}: baseline envelope remains object-wide"
            );
        }
    }
}
