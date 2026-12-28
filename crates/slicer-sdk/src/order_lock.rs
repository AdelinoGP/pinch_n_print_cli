//! Allocation of invocation-local extrusion order-lock tags.

use slicer_ir::ExtrusionPath3D;

const GLOBAL_BIT: u64 = 1 << 63;

/// Allocates deterministic local order-lock tags.
pub struct OrderLockAllocator {
    next: u64,
}

impl OrderLockAllocator {
    /// Creates an allocator whose first tag is one.
    pub fn new() -> Self {
        Self { next: 1 }
    }

    /// Creates an allocator at a specific next tag for boundary testing.
    #[doc(hidden)]
    pub fn from_next(next: u64) -> Self {
        Self { next }
    }

    /// Allocates the next local tag, or `None` when the local space is exhausted.
    pub fn allocate(&mut self) -> Option<u64> {
        if self.next >= 1 << 63 {
            return None;
        }
        let tag = self.next;
        self.next += 1;
        Some(tag)
    }
}

impl Default for OrderLockAllocator {
    fn default() -> Self {
        Self::new()
    }
}

/// Rewrites local order-lock tags to global tags for a single output boundary.
///
/// Per ADR-0062, every path of one local-tag block maps to the same fresh
/// global tag: the map is `local tag -> global tag`, not one global per path.
/// A local tag that starts a new run after its earlier run ended is rejected
/// as non-contiguous, because ADR-0062 blocks are contiguous sequences.
///
/// The map is scoped to this call, which covers one extrusion vector of one
/// infill region. Callers thread `next_global` across calls; no producer
/// shares a local tag across two vectors.
pub fn remap_order_locks_to_global(
    paths: &mut [ExtrusionPath3D],
    next_global: &mut u64,
) -> Result<(), String> {
    let mut mapped: Vec<(u64, u64)> = Vec::new();
    let mut current_run: Option<u64> = None;
    for path in paths {
        let Some(tag) = path.order_lock else {
            current_run = None;
            continue;
        };

        if tag & GLOBAL_BIT != 0 {
            if tag >= GLOBAL_BIT | *next_global {
                return Err(format!("unknown global tag {tag}"));
            }
            current_run = None;
        } else {
            if tag == 0 {
                return Err("order-lock tag 0 is invalid".to_string());
            }
            if current_run == Some(tag) {
                let global = mapped
                    .iter()
                    .rev()
                    .find(|(local, _)| *local == tag)
                    .map(|(_, global)| *global)
                    .expect("active run must have a mapped global tag");
                path.order_lock = Some(global);
            } else if let Some((_, global)) = mapped.iter().find(|(local, _)| *local == tag) {
                let _ = global;
                return Err(format!("order-lock local tag {tag} is not contiguous"));
            } else {
                let global = GLOBAL_BIT | *next_global;
                *next_global += 1;
                mapped.push((tag, global));
                current_run = Some(tag);
                path.order_lock = Some(global);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{ExtrusionPath3D, ExtrusionRole, Point3WithWidth};

    fn path(lock: Option<u64>) -> ExtrusionPath3D {
        // exhaustive: unit fixture pins every ExtrusionPath3D field intentionally.
        ExtrusionPath3D {
            points: vec![Point3WithWidth {
                x: 0.0,
                y: 0.0,
                ..Default::default()
            }],
            role: ExtrusionRole::SparseInfill,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: lock,
        }
    }

    const G: u64 = 1 << 63;

    #[test]
    fn order_lock_remap_maps_each_local_run_to_one_global_tag() {
        let mut paths = vec![
            path(Some(7)),
            path(Some(7)),
            path(None),
            path(Some(9)),
            path(Some(9)),
        ];
        let mut next = 10;
        remap_order_locks_to_global(&mut paths, &mut next).expect("contiguous local runs remap");
        assert_eq!(
            paths.iter().map(|p| p.order_lock).collect::<Vec<_>>(),
            vec![Some(G | 10), Some(G | 10), None, Some(G | 11), Some(G | 11),]
        );
        assert_eq!(next, 12);

        // One local-tagged run of three paths shares one global and advances
        // `next` once.
        let mut run = vec![path(Some(4)), path(Some(4)), path(Some(4))];
        let mut next = 20;
        remap_order_locks_to_global(&mut run, &mut next).expect("single run remaps");
        assert_eq!(
            run.iter().map(|p| p.order_lock).collect::<Vec<_>>(),
            vec![Some(G | 20), Some(G | 20), Some(G | 20)]
        );
        assert_eq!(next, 21);
    }

    #[test]
    fn order_lock_remap_rejects_non_contiguous_local_tag() {
        let mut paths = vec![path(Some(1)), path(Some(2)), path(Some(1))];
        let mut next = 10;
        let error =
            remap_order_locks_to_global(&mut paths, &mut next).expect_err("non-contiguous tag");
        assert!(
            error.contains('1') && error.contains("not contiguous"),
            "{error}"
        );
    }

    #[test]
    fn order_lock_remap_rejects_zero_local_tag() {
        let mut paths = vec![path(Some(0))];
        let mut next = 10;
        let error = remap_order_locks_to_global(&mut paths, &mut next).expect_err("tag 0");
        assert_eq!(error, "order-lock tag 0 is invalid");
    }

    #[test]
    fn order_lock_remap_rejects_unknown_global_tag_and_accepts_known() {
        let mut unknown = vec![path(Some(G | 12))];
        let mut next = 12;
        let error = remap_order_locks_to_global(&mut unknown, &mut next).expect_err("unknown");
        assert!(error.contains("unknown global"), "{error}");

        let mut known = vec![path(Some(G | 3)), path(Some(G | 3))];
        let mut next = 12;
        remap_order_locks_to_global(&mut known, &mut next).expect("known global passes");
        assert_eq!(known[0].order_lock, Some(G | 3));
        assert_eq!(known[1].order_lock, Some(G | 3));
        assert_eq!(next, 12);
    }
}
