// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/ShortestPath.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Shortest-path ordering of point chains (canonical `chain_points`).
//!
//! Ports `ShortestPath.cpp`'s `chain_points` and the `chain_segments_greedy`
//! template it instantiates, restricted to the call shape this tree uses:
//! every "segment" is a single point (both segment ends coincide), so the
//! reversal flag carries no geometric meaning and only the visiting order is
//! returned.

use slicer_ir::Point2;

#[derive(Debug, Clone, Copy)]
struct EndPoint {
    pos: [f64; 2],
    chain_id: usize,
    edge_out: Option<usize>,
    distance_out: f64,
    in_queue: bool,
}

struct EquivalentChains {
    equivalent_with: Vec<usize>,
    last_chain_id: usize,
}

impl EquivalentChains {
    fn new(reserve: usize) -> Self {
        let mut equivalent_with = Vec::with_capacity(reserve);
        equivalent_with.push(0);
        Self {
            equivalent_with,
            last_chain_id: 0,
        }
    }

    fn next(&mut self) -> usize {
        self.last_chain_id += 1;
        self.equivalent_with.push(self.last_chain_id);
        self.last_chain_id
    }

    fn get(&mut self, chain_id: usize) -> usize {
        if chain_id == 0 {
            return 0;
        }
        let mut id = chain_id;
        loop {
            let lower = self.equivalent_with[id];
            if lower == id {
                self.equivalent_with[chain_id] = lower;
                return lower;
            }
            id = lower;
        }
    }

    fn merge(&mut self, chain_id1: usize, chain_id2: usize) -> usize {
        let chain_id = self.get(chain_id1).min(self.get(chain_id2));
        self.equivalent_with[chain_id1] = chain_id;
        self.equivalent_with[chain_id2] = chain_id;
        chain_id
    }
}

fn squared_distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy
}

/// Order `points` by canonical `chain_segments_greedy` over point segments.
///
/// With `start_near = None` the chain starts from the end selected by the
/// greedy links; with `Some(p)` it starts from the point nearest `p`.
#[must_use]
pub fn chain_points(points: &[Point2], start_near: Option<Point2>) -> Vec<usize> {
    let num_segments = points.len();
    if num_segments == 0 {
        return Vec::new();
    }
    if num_segments == 1 {
        return vec![0];
    }

    let mut end_points: Vec<EndPoint> = Vec::with_capacity(num_segments * 2);
    for point in points {
        let pos = [point.x as f64, point.y as f64];
        end_points.push(EndPoint {
            pos,
            chain_id: 0,
            edge_out: None,
            distance_out: f64::MAX,
            in_queue: true,
        });
        end_points.push(EndPoint {
            pos,
            chain_id: 0,
            edge_out: None,
            distance_out: f64::MAX,
            in_queue: true,
        });
    }

    let mut equivalent_chain = EquivalentChains::new(num_segments);

    let mut first_point_idx: Option<usize> = None;
    if let Some(start) = start_near {
        let start_pos = [start.x as f64, start.y as f64];
        let mut best_idx = 0usize;
        let mut best_dist = f64::MAX;
        for (idx, ep) in end_points.iter().enumerate() {
            let d = squared_distance(ep.pos, start_pos);
            if d < best_dist {
                best_dist = d;
                best_idx = idx;
            }
        }
        let chain_id = equivalent_chain.next();
        end_points[best_idx].distance_out = 0.0;
        end_points[best_idx].chain_id = chain_id;
        end_points[best_idx].in_queue = false;
        first_point_idx = Some(best_idx);
    }

    for this_idx in 0..end_points.len() {
        if Some(this_idx) == first_point_idx {
            continue;
        }
        let this_pos = end_points[this_idx].pos;
        let mut next_idx = None;
        let mut next_dist = f64::MAX;
        for (idx, candidate) in end_points.iter().enumerate() {
            if Some(idx) == first_point_idx || (idx ^ this_idx) <= 1 {
                continue;
            }
            let d = squared_distance(candidate.pos, this_pos);
            if d < next_dist {
                next_dist = d;
                next_idx = Some(idx);
            }
        }
        if let Some(next_idx) = next_idx {
            end_points[this_idx].edge_out = Some(next_idx);
            end_points[this_idx].distance_out = next_dist;
        }
    }

    let top_of_queue = |end_points: &[EndPoint]| -> Option<usize> {
        let mut best: Option<usize> = None;
        let mut best_dist = f64::MAX;
        for (idx, ep) in end_points.iter().enumerate() {
            if ep.in_queue && ep.distance_out < best_dist {
                best_dist = ep.distance_out;
                best = Some(idx);
            }
        }
        best
    };

    let mut iter: isize = num_segments as isize - 2;
    loop {
        let top = top_of_queue(&end_points).expect("queue must hold an endpoint");
        let ep1 = top;
        let ep2 = end_points[ep1].edge_out.expect("edge_out must be set");
        let mut valid = true;
        let mut c1 = 0usize;
        let mut c2 = 0usize;
        if end_points[ep2].chain_id > 0 {
            valid = false;
        } else {
            c1 = equivalent_chain.get(end_points[ep1 ^ 1].chain_id);
            c2 = equivalent_chain.get(end_points[ep2 ^ 1].chain_id);
            if c1 == c2 && c1 != 0 {
                valid = false;
            }
        }

        if valid {
            end_points[ep1].in_queue = false;
            end_points[ep2].in_queue = false;
            end_points[ep1].edge_out = Some(ep2);
            end_points[ep2].edge_out = Some(ep1);
            end_points[ep2].distance_out = end_points[ep1].distance_out;
            let chain_id = if c1 == 0 {
                if c2 == 0 {
                    equivalent_chain.next()
                } else {
                    c2
                }
            } else if c2 == 0 || c1 == c2 {
                c1
            } else {
                equivalent_chain.merge(c1, c2)
            };
            end_points[ep1].chain_id = chain_id;
            end_points[ep2].chain_id = chain_id;

            if iter == 0 {
                if first_point_idx.is_none() {
                    let first = top_of_queue(&end_points).expect("final first endpoint");
                    end_points[first].in_queue = false;
                    end_points[first].edge_out = None;
                    first_point_idx = Some(first);
                }
                let last = top_of_queue(&end_points).expect("final last endpoint");
                end_points[last].in_queue = false;
                end_points[last].edge_out = None;
                break;
            }
        } else {
            // This edge forms a loop: recompute ep1's closest valid endpoint.
            end_points[ep1].edge_out = None;
            let this_idx = ep1;
            let this_pos = end_points[this_idx].pos;
            let chain1 = equivalent_chain.get(end_points[this_idx ^ 1].chain_id);
            let mut next_idx = None;
            let mut next_dist = f64::MAX;
            for (idx, candidate) in end_points.iter().enumerate() {
                if (idx ^ this_idx) <= 1 || candidate.chain_id != 0 || !candidate.in_queue {
                    continue;
                }
                let chain2 = equivalent_chain.get(end_points[idx ^ 1].chain_id);
                if chain1 != chain2 || chain1 == 0 {
                    let d = squared_distance(candidate.pos, this_pos);
                    if d < next_dist {
                        next_dist = d;
                        next_idx = Some(idx);
                    }
                }
            }
            let next_idx = next_idx.expect("a valid next endpoint must exist");
            end_points[ep1].edge_out = Some(next_idx);
            end_points[ep1].distance_out = next_dist;
            continue;
        }
        iter -= 1;
    }

    let mut out = Vec::with_capacity(num_segments);
    let mut current = first_point_idx;
    while let Some(point_idx) = current {
        assert!(
            out.len() < num_segments,
            "chain_points must visit each point once"
        );
        out.push(point_idx >> 1);
        current = end_points[point_idx ^ 1].edge_out;
    }
    assert_eq!(out.len(), num_segments);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points_mm(values: &[(f32, f32)]) -> Vec<Point2> {
        values.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect()
    }

    /// Canonical `chain_points` (`ShortestPath.cpp`) on
    /// `[(0,0), (7,0), (7,5), (0,11)]` mm: pairwise distances are
    /// `5 (1-2), 7 (0-1), sqrt(74) (0-2), sqrt(85) (2-3), 11 (0-3), sqrt(170) (1-3)`,
    /// all distinct. `chain_segments_greedy_constrained_reversals_` connects the
    /// shortest available links first: 1-2 (5), then 0-1 (7), then 2-3 (sqrt 85);
    /// the chain's outer ends are 0 and 3, and the final iteration picks the end
    /// with the smaller `distance_out` as `first_point` (point 3, whose edge was
    /// connected last and carries distance 85, vs point 0 whose recomputed edge
    /// is 121), so the visiting sequence is `[3, 2, 1, 0]`.
    #[test]
    fn ac4_chain_points_hand_derived_order_and_shuffle_invariance() {
        let points = points_mm(&[(0.0, 0.0), (7.0, 0.0), (7.0, 5.0), (0.0, 11.0)]);
        assert_eq!(chain_points(&points, None), vec![3, 2, 1, 0]);

        let shuffled = points_mm(&[(7.0, 5.0), (0.0, 11.0), (7.0, 0.0), (0.0, 0.0)]);
        // In shuffled order: 0=(7,5) is original 2, 1=(0,11) is original 3,
        // 2=(7,0) is original 1, 3=(0,0) is original 0. The visiting sequence
        // must be the same physical points: original 3,2,1,0 -> 1,0,2,3.
        assert_eq!(chain_points(&shuffled, None), vec![1, 0, 2, 3]);
    }

    /// Canonical `find_closest_point` over the endpoint KD tree with
    /// `start_near = Some((7,4))`: `(7,5)` is distance 1 away, so the first
    /// index returned is 2 regardless of its `first_point` reversal twin.
    #[test]
    fn ac4_chain_points_start_near_starts_at_nearest_index() {
        let points = points_mm(&[(0.0, 0.0), (7.0, 0.0), (7.0, 5.0), (0.0, 11.0)]);
        let order = chain_points(&points, Some(Point2::from_mm(7.0, 4.0)));
        assert_eq!(order.len(), 4);
        assert_eq!(
            order[0], 2,
            "start_near (7,4) must select the point at (7,5)"
        );
    }
}
