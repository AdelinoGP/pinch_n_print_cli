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

// ── chain_polylines (canonical `ShortestPath.cpp`) ──────────────────────────

/// Canonical `SCALED_EPSILON` (100 nm) in port units (1 port unit = 100 nm).
const SCALED_EPSILON_PORT_UNITS: f64 = 1.0;

fn norm(a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    (dx * dx + dy * dy).sqrt()
}

#[derive(Debug, Clone, Default)]
struct GreedyEndPoint {
    pos: [f64; 2],
    edge_candidate: Option<usize>,
    distance_out: f64,
    chain_id: usize,
    edge_out: Option<usize>,
}

struct MinHeap {
    data: Vec<usize>,
    pos: Vec<Option<usize>>,
    keys: Vec<f64>,
}

impl MinHeap {
    fn new(n: usize) -> Self {
        Self {
            data: Vec::with_capacity(n),
            pos: vec![None; n],
            keys: vec![f64::MAX; n],
        }
    }

    fn peek(&self) -> Option<usize> {
        self.data.first().copied()
    }

    fn push(&mut self, ep: usize, key: f64) {
        self.keys[ep] = key;
        let idx = self.data.len();
        self.data.push(ep);
        self.pos[ep] = Some(idx);
        self.sift_up(idx);
    }

    fn update(&mut self, ep: usize, key: f64) {
        self.keys[ep] = key;
        let idx = self.pos[ep].expect("update of endpoint not in heap");
        let parent = idx.saturating_sub(1) / 2;
        if idx > 0 && self.keys[self.data[idx]] < self.keys[self.data[parent]] {
            self.sift_up(idx);
        } else {
            self.sift_down(idx);
        }
    }

    fn remove(&mut self, ep: usize) {
        let Some(idx) = self.pos[ep].take() else {
            return;
        };
        let last = self.data.pop().expect("non-empty heap");
        if idx < self.data.len() {
            self.data[idx] = last;
            self.pos[last] = Some(idx);
            let parent = if idx > 0 { (idx - 1) / 2 } else { 0 };
            if idx > 0 && self.keys[self.data[idx]] < self.keys[self.data[parent]] {
                self.sift_up(idx);
            } else {
                self.sift_down(idx);
            }
        }
    }

    fn pop(&mut self) -> Option<usize> {
        if self.data.is_empty() {
            return None;
        }
        let first = self.data[0];
        self.pos[first] = None;
        let last = self.data.pop().expect("non-empty heap");
        if !self.data.is_empty() {
            self.data[0] = last;
            self.pos[last] = Some(0);
            self.sift_down(0);
        }
        Some(first)
    }

    fn swap(&mut self, a: usize, b: usize) {
        self.data.swap(a, b);
        self.pos[self.data[a]] = Some(a);
        self.pos[self.data[b]] = Some(b);
    }

    fn sift_up(&mut self, mut idx: usize) {
        while idx > 0 {
            let parent = (idx - 1) / 2;
            if self.keys[self.data[idx]] < self.keys[self.data[parent]] {
                self.swap(idx, parent);
                idx = parent;
            } else {
                break;
            }
        }
    }

    fn sift_down(&mut self, mut idx: usize) {
        let n = self.data.len();
        loop {
            let left = 2 * idx + 1;
            let right = left + 1;
            let mut smallest = idx;
            if left < n && self.keys[self.data[left]] < self.keys[self.data[smallest]] {
                smallest = left;
            }
            if right < n && self.keys[self.data[right]] < self.keys[self.data[smallest]] {
                smallest = right;
            }
            if smallest == idx {
                break;
            }
            self.swap(idx, smallest);
            idx = smallest;
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct PolylineChain {
    num_segments: usize,
    cost: f64,
    cost_flipped: f64,
    begin: Option<usize>,
    end: Option<usize>,
    equivalent_with: usize,
}

/// Canonical `Chains` helper class inside `chain_segments_greedy_constrained_reversals2_`.
struct Chains {
    chains: Vec<PolylineChain>,
    last_id: usize,
}

impl Chains {
    fn new() -> Self {
        Self {
            chains: vec![PolylineChain::default()],
            last_id: 0,
        }
    }

    fn next_id(&mut self) -> usize {
        self.last_id += 1;
        let id = self.last_id;
        self.chains.push(PolylineChain {
            equivalent_with: id,
            ..Default::default()
        });
        id
    }

    fn equivalent(&mut self, chain_id: usize) -> usize {
        if chain_id == 0 {
            return 0;
        }
        let mut last = chain_id;
        loop {
            let lower = self.chains[last].equivalent_with;
            if lower == last {
                self.chains[chain_id].equivalent_with = lower;
                return lower;
            }
            last = lower;
        }
    }

    fn merge(&mut self, chain_id1: usize, chain_id2: usize) -> usize {
        if chain_id1 == 0 {
            return if chain_id2 == 0 {
                self.next_id()
            } else {
                chain_id2
            };
        }
        if chain_id2 == 0 {
            return chain_id1;
        }
        let chain_id = chain_id1.min(chain_id2);
        self.chains[chain_id1].equivalent_with = chain_id;
        self.chains[chain_id2].equivalent_with = chain_id;
        chain_id
    }

    fn flip_penalty(&mut self, chain_id: usize) -> f64 {
        let id = self.equivalent(chain_id);
        self.chains[id].cost_flipped - self.chains[id].cost
    }

    /// Canonical `Chain::flip`: reverses the linked endpoint chain in place and
    /// swaps the stored normal/flipped costs and endpoints.
    fn flip(&mut self, chain_id: usize, end_points: &mut [GreedyEndPoint]) {
        let begin = self.chains[chain_id].begin.expect("chain begin");
        let end = self.chains[chain_id].end.expect("chain end");
        let mut ept = begin;
        let mut ept_prev: Option<usize> = None;
        loop {
            let ept_end = ept ^ 1;
            let ept_next = end_points[ept_end].edge_out;
            end_points[ept_end].edge_out = ept_prev;
            if let Some(prev) = ept_prev {
                end_points[prev].edge_out = Some(ept_end);
            }
            ept_prev = Some(ept);
            match ept_next {
                Some(next) => ept = next,
                None => break,
            }
        }
        end_points[ept_prev.expect("at least one endpoint")].edge_out = None;
        let chain = &mut self.chains[chain_id];
        std::mem::swap(&mut chain.cost, &mut chain.cost_flipped);
        let new_begin = begin ^ 1;
        let new_end = end ^ 1;
        let swap_chain_ids = |end_points: &mut [GreedyEndPoint], a: usize, b: usize| {
            if a == b {
                return;
            }
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            let (left, right) = end_points.split_at_mut(hi);
            std::mem::swap(&mut left[lo].chain_id, &mut right[0].chain_id);
        };
        swap_chain_ids(end_points, begin, new_begin);
        swap_chain_ids(end_points, end, new_end);
        self.chains[chain_id].begin = Some(new_begin);
        self.chains[chain_id].end = Some(new_end);
    }
}

fn closest_endpoint<F: Fn(usize) -> bool>(
    end_points: &[GreedyEndPoint],
    from: [f64; 2],
    filter: F,
) -> Option<usize> {
    let mut best_idx = None;
    let mut best_dist = f64::MAX;
    for (idx, candidate) in end_points.iter().enumerate() {
        if !filter(idx) {
            continue;
        }
        let dx = candidate.pos[0] - from[0];
        let dy = candidate.pos[1] - from[1];
        let d = dx * dx + dy * dy;
        if d < best_dist {
            best_dist = d;
            best_idx = Some(idx);
        }
    }
    best_idx
}

/// Read-only equivalence resolution for the `find_closest_point` filter.
fn chains_equivalent_read(chains: &Chains, chain_id: usize) -> usize {
    if chain_id == 0 {
        return 0;
    }
    let mut last = chain_id;
    loop {
        let lower = chains.chains[last].equivalent_with;
        if lower == last {
            return lower;
        }
        last = lower;
    }
}

/// Canonical `update_end_point_in_queue` with `first_point == nullptr` and
/// `start_near == nullptr` (the `chain_polylines` call shape).
fn update_end_point_in_queue(
    heap: &mut MinHeap,
    chains: &mut Chains,
    end_points: &mut [GreedyEndPoint],
    this_idx: usize,
) {
    end_points[this_idx].edge_candidate = None;
    let chain1a = end_points[this_idx].chain_id;
    let chain1b = end_points[this_idx ^ 1].chain_id;
    let this_chain = chains.equivalent(chain1a.max(chain1b));
    let from = end_points[this_idx].pos;
    let next_idx = closest_endpoint(end_points, from, |idx| {
        if (idx ^ this_idx) <= 1 {
            return false;
        }
        let chain2a = end_points[idx].chain_id;
        let chain2b = end_points[idx ^ 1].chain_id;
        if chain2a > 0 && chain2b > 0 {
            return false;
        }
        let chain2 = chains_equivalent_read(chains, chain2a.max(chain2b));
        if this_chain == chain2 {
            return this_chain == 0;
        }
        true
    })
    .expect("a valid candidate endpoint must exist");
    end_points[this_idx].edge_candidate = Some(next_idx);
    let mut distance_out = norm(end_points[next_idx].pos, from);
    if end_points[this_idx].chain_id > 0 {
        distance_out += chains.flip_penalty(this_chain);
    }
    if end_points[next_idx].chain_id > 0 {
        distance_out += chains.flip_penalty(end_points[next_idx].chain_id);
    }
    end_points[this_idx].distance_out = distance_out;
    if heap.pos[this_idx].is_none() {
        heap.push(this_idx, distance_out);
    } else {
        heap.update(this_idx, distance_out);
    }
}

/// Canonical `chain_segments_greedy_constrained_reversals2_` for
/// `chain_polylines` with no `start_near` and `could_reverse` always true.
/// Returns `(polyline index, reverse)` in traversal order.
fn chain_segments_greedy2(polylines: &[Vec<Point2>]) -> Vec<(usize, bool)> {
    let num_segments = polylines.len();
    if num_segments == 0 {
        return Vec::new();
    }
    if num_segments == 1 {
        return vec![(0, false)];
    }

    let mut end_points: Vec<GreedyEndPoint> = Vec::with_capacity(num_segments * 2);
    for polyline in polylines {
        let first = *polyline.first().expect("polyline must have a first point");
        let last = *polyline.last().expect("polyline must have a last point");
        end_points.push(GreedyEndPoint {
            pos: [first.x as f64, first.y as f64],
            distance_out: f64::MAX,
            ..Default::default()
        });
        end_points.push(GreedyEndPoint {
            pos: [last.x as f64, last.y as f64],
            distance_out: f64::MAX,
            ..Default::default()
        });
    }

    let mut chains = Chains::new();

    // Assign the closest candidate to each endpoint.
    for this_idx in 0..end_points.len() {
        let from = end_points[this_idx].pos;
        let next_idx = closest_endpoint(&end_points, from, |idx| (idx ^ this_idx) > 1)
            .expect("at least one other segment must exist");
        let distance_out = norm(end_points[next_idx].pos, from);
        end_points[this_idx].edge_candidate = Some(next_idx);
        end_points[this_idx].distance_out = distance_out;
    }

    let mut heap = MinHeap::new(end_points.len());
    for (idx, ep) in end_points.iter().enumerate() {
        heap.push(idx, ep.distance_out);
    }

    let mut first_point: Option<usize> = None;
    let mut remaining_connections = num_segments - 1;
    let mut num_iter = num_segments * 16;
    while num_iter > 0 {
        num_iter -= 1;
        let ep1 = heap.peek().expect("heap must hold an endpoint");
        let ep1_other = ep1 ^ 1;
        let chain1_flip = end_points[ep1].chain_id > 0;
        let ep2 = end_points[ep1]
            .edge_candidate
            .expect("heap endpoint must have a candidate");
        let ep2_other = ep2 ^ 1;
        let chain2_flip = end_points[ep2].chain_id > 0;

        let mut valid = true;
        let mut ep1_chain_id = 0usize;
        let mut ep2_chain_id = 0usize;
        if end_points[ep2].chain_id > 0 && end_points[ep2_other].chain_id > 0 {
            valid = false;
        } else {
            let ep1_ref = if chain1_flip { ep1 } else { ep1_other };
            let ep2_ref = if chain2_flip { ep2 } else { ep2_other };
            ep1_chain_id = chains.equivalent(end_points[ep1_ref].chain_id);
            ep2_chain_id = chains.equivalent(end_points[ep2_ref].chain_id);
            if ep1_chain_id == ep2_chain_id && ep1_chain_id != 0 {
                valid = false;
            } else {
                let mut dist = norm(end_points[ep2].pos, end_points[ep1].pos);
                if chain1_flip {
                    dist += chains.flip_penalty(ep1_chain_id);
                }
                if chain2_flip {
                    dist += chains.flip_penalty(ep2_chain_id);
                }
                if (dist - end_points[ep1].distance_out).abs() > SCALED_EPSILON_PORT_UNITS {
                    valid = false;
                }
            }
        }

        if valid {
            heap.pop();
            heap.remove(ep2);
            let chain1_present = ep1_chain_id != 0;
            let chain2_present = ep2_chain_id != 0;
            if chain1_flip {
                chains.flip(ep1_chain_id, &mut end_points);
            }
            if chain2_flip {
                chains.flip(ep2_chain_id, &mut end_points);
            }
            let chain_id = chains.merge(ep1_chain_id, ep2_chain_id);
            let chain1 = chain1_present.then(|| chains.chains[ep1_chain_id]);
            let chain2 = chain2_present.then(|| chains.chains[ep2_chain_id]);
            let chain_dst = PolylineChain {
                num_segments: chain1.map_or(1, |c| c.num_segments)
                    + chain2.map_or(1, |c| c.num_segments),
                cost: chain1.map_or(0.0, |c| c.cost)
                    + chain2.map_or(0.0, |c| c.cost)
                    + norm(end_points[ep2].pos, end_points[ep1].pos),
                cost_flipped: chain1.map_or(0.0, |c| c.cost_flipped)
                    + chain2.map_or(0.0, |c| c.cost_flipped)
                    + norm(end_points[ep2_other].pos, end_points[ep1_other].pos),
                begin: Some(match chain1 {
                    None => ep1_other,
                    Some(c) => {
                        if c.begin == Some(ep1) {
                            c.end.expect("chain end")
                        } else {
                            c.begin.expect("chain begin")
                        }
                    }
                }),
                end: Some(match chain2 {
                    None => ep2_other,
                    Some(c) => {
                        if c.begin == Some(ep2) {
                            c.end.expect("chain end")
                        } else {
                            c.begin.expect("chain begin")
                        }
                    }
                }),
                equivalent_with: chain_id,
            };
            chains.chains[chain_id] = chain_dst;
            let chain = chains.chains[chain_id];
            if chain.begin != Some(ep1_other) && heap.pos[ep1_other].is_some() {
                heap.remove(ep1_other);
            }
            if chain.end != Some(ep2_other) && heap.pos[ep2_other].is_some() {
                heap.remove(ep2_other);
            }
            end_points[ep1].edge_out = Some(ep2);
            end_points[ep2].edge_out = Some(ep1);
            end_points[ep1].chain_id = chain_id;
            end_points[ep2].chain_id = chain_id;
            end_points[ep1_other].chain_id = chain_id;
            end_points[ep2_other].chain_id = chain_id;
            // `first_point` is always null during the greedy pass.
            end_points[chain.begin.expect("chain begin")].chain_id = 0;
            end_points[chain.end.expect("chain end")].chain_id = 0;

            remaining_connections -= 1;
            if remaining_connections == 0 {
                loop {
                    let top = heap.pop().expect("first remaining end point");
                    if end_points[top].edge_out.is_none() {
                        first_point = Some(top);
                        break;
                    }
                }
                loop {
                    let top = heap.pop().expect("last remaining end point");
                    if end_points[top].edge_out.is_none() {
                        break;
                    }
                }
                break;
            }
            update_end_point_in_queue(
                &mut heap,
                &mut chains,
                &mut end_points,
                chain.begin.expect("chain begin") ^ 1,
            );
            update_end_point_in_queue(
                &mut heap,
                &mut chains,
                &mut end_points,
                chain.end.expect("chain end") ^ 1,
            );
            if chain1_flip {
                update_end_point_in_queue(
                    &mut heap,
                    &mut chains,
                    &mut end_points,
                    chain.begin.expect("chain begin"),
                );
            }
            if chain2_flip {
                update_end_point_in_queue(
                    &mut heap,
                    &mut chains,
                    &mut end_points,
                    chain.end.expect("chain end"),
                );
            }
        } else {
            update_end_point_in_queue(&mut heap, &mut chains, &mut end_points, ep1);
        }
    }

    let mut out = Vec::with_capacity(num_segments);
    let mut current = first_point;
    while let Some(first_point_id) = current {
        assert!(
            out.len() < num_segments,
            "chain must visit each polyline once"
        );
        out.push((first_point_id >> 1, (first_point_id & 1) != 0));
        let second_point = first_point_id ^ 1;
        current = end_points[second_point].edge_out;
    }
    assert_eq!(out.len(), num_segments);
    out
}

// ── improve_ordering_by_two_exchanges_with_segment_flipping ─────────────────

#[derive(Debug, Clone, Copy)]
struct FlipEdge {
    p1: [f64; 2],
    p2: [f64; 2],
    source_index: usize,
}

impl FlipEdge {
    fn flip(&mut self) {
        std::mem::swap(&mut self.p1, &mut self.p2);
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct ConnectionCost {
    cost: f64,
    cost_flipped: f64,
}

impl ConnectionCost {
    fn sub(self, rhs: Self) -> Self {
        Self {
            cost: self.cost - rhs.cost,
            cost_flipped: self.cost_flipped - rhs.cost_flipped,
        }
    }
}

fn point_of(edges: &[FlipEdge], span: (usize, usize), start: bool, flipped: bool) -> [f64; 2] {
    let first_point = |span: (usize, usize), flipped: bool| {
        if flipped {
            edges[span.0].p2
        } else {
            edges[span.0].p1
        }
    };
    let last_point = |span: (usize, usize), flipped: bool| {
        if flipped {
            edges[span.1 - 1].p1
        } else {
            edges[span.1 - 1].p2
        }
    };
    if start {
        first_point(span, flipped)
    } else {
        last_point(span, flipped)
    }
}

fn connection_cost_value(cost: ConnectionCost, flipped: bool) -> f64 {
    if flipped {
        cost.cost_flipped
    } else {
        cost.cost
    }
}

#[allow(clippy::too_many_arguments)]
fn three_span_connection_cost(
    edges: &[FlipEdge],
    span1: (usize, usize),
    cost1: ConnectionCost,
    reversed1: bool,
    flipped1: bool,
    span2: (usize, usize),
    cost2: ConnectionCost,
    reversed2: bool,
    flipped2: bool,
    span3: (usize, usize),
    cost3: ConnectionCost,
    reversed3: bool,
    flipped3: bool,
) -> f64 {
    let simple_span_ignore =
        |span: (usize, usize), reversed: bool| span.0 + 1 == span.1 && reversed;
    if simple_span_ignore(span1, reversed1)
        || simple_span_ignore(span2, reversed2)
        || simple_span_ignore(span3, reversed3)
    {
        return f64::MAX;
    }
    connection_cost_value(cost1, flipped1)
        + connection_cost_value(cost2, flipped2)
        + connection_cost_value(cost3, flipped3)
        + norm(
            point_of(edges, span2, !reversed2, flipped2),
            point_of(edges, span1, reversed1, flipped1),
        )
        + norm(
            point_of(edges, span3, !reversed3, flipped3),
            point_of(edges, span2, reversed2, flipped2),
        )
}

#[allow(clippy::too_many_arguments)]
fn minimum_crossover_cost(
    edges: &[FlipEdge],
    span1: (usize, usize),
    cost1: ConnectionCost,
    span2: (usize, usize),
    cost2: ConnectionCost,
    span3: (usize, usize),
    cost3: ConnectionCost,
    cost_current: f64,
) -> (f64, usize) {
    let mut cost_min = cost_current;
    let mut flip_min = 0usize;
    for i in 0..(1usize << 6) {
        let r1 = (i & 1) != 0;
        let f1 = (i & (1 << 1)) != 0;
        let r2 = (i & (1 << 2)) != 0;
        let f2 = (i & (1 << 3)) != 0;
        let r3 = (i & (1 << 4)) != 0;
        let f3 = (i & (1 << 5)) != 0;
        let c1 = if i == 0 {
            cost_current
        } else {
            three_span_connection_cost(
                edges, span1, cost1, r1, f1, span2, cost2, r2, f2, span3, cost3, r3, f3,
            )
        };
        let c2 = three_span_connection_cost(
            edges, span1, cost1, r1, f1, span3, cost3, r2, f2, span2, cost2, r3, f3,
        );
        let c3 = three_span_connection_cost(
            edges, span2, cost2, r1, f1, span1, cost1, r2, f2, span3, cost3, r3, f3,
        );
        if c1 < cost_min {
            cost_min = c1;
            flip_min = i;
        }
        if c2 < cost_min {
            cost_min = c2;
            flip_min = i + (1 << 6);
        }
        if c3 < cost_min {
            cost_min = c3;
            flip_min = i + (2 << 6);
        }
    }
    (cost_min, flip_min)
}

fn do_crossover(
    edges_in: &[FlipEdge],
    edges_out: &mut Vec<FlipEdge>,
    span1: (usize, usize),
    span2: (usize, usize),
    span3: (usize, usize),
    i: usize,
) {
    edges_out.clear();
    let mut copy_span = |span: (usize, usize), reversed: bool, flipped: bool| {
        let start = edges_out.len();
        if reversed {
            for edge in edges_in[span.0..span.1].iter().rev() {
                edges_out.push(*edge);
            }
        } else {
            for edge in &edges_in[span.0..span.1] {
                edges_out.push(*edge);
            }
        }
        if reversed != flipped {
            for edge in &mut edges_out[start..] {
                edge.flip();
            }
        }
    };
    let bits = |shift: usize| ((i & (1 << shift)) != 0, (i & (1 << (shift + 1))) != 0);
    match i >> 6 {
        0 => {
            let (r1, f1) = bits(0);
            let (r2, f2) = bits(2);
            let (r3, f3) = bits(4);
            copy_span(span1, r1, f1);
            copy_span(span2, r2, f2);
            copy_span(span3, r3, f3);
        }
        1 => {
            let (r1, f1) = bits(0);
            let (r3, f3) = bits(2);
            let (r2, f2) = bits(4);
            copy_span(span1, r1, f1);
            copy_span(span3, r3, f3);
            copy_span(span2, r2, f2);
        }
        _ => {
            let (r2, f2) = bits(0);
            let (r1, f1) = bits(2);
            let (r3, f3) = bits(4);
            copy_span(span2, r2, f2);
            copy_span(span1, r1, f1);
            copy_span(span3, r3, f3);
        }
    }
}

fn reorder_by_two_exchanges_with_segment_flipping(edges: &mut Vec<FlipEdge>) {
    if edges.len() < 2 {
        return;
    }
    let n = edges.len();
    let mut connections = vec![ConnectionCost::default(); n];
    let mut edges_tmp = edges.clone();
    let mut connection_lengths: Vec<(f64, usize)> = vec![(0.0, 0); n - 1];
    let mut connection_tried = vec![false; n];
    let max_iterations = n.min(100);
    for _ in 0..max_iterations {
        for i in 1..n {
            let e1 = edges[i - 1];
            let e2 = edges[i];
            let mut c = connections[i - 1];
            let l = norm(e2.p1, e1.p2);
            c.cost += l;
            c.cost_flipped += norm(e2.p2, e1.p1);
            connections[i] = c;
            connection_lengths[i - 1] = (l, i);
        }
        connection_lengths.sort_by(|l, r| r.0.total_cmp(&l.0));
        connection_tried.fill(false);
        let mut crossover1_pos_final = usize::MAX;
        let mut crossover2_pos_final = usize::MAX;
        let mut crossover_flip_final = 0usize;
        for &(_, longest_connection_idx) in &connection_lengths {
            connection_tried[longest_connection_idx] = true;
            let mut crossover_pos_min = usize::MAX;
            let mut crossover_cost_min = connections[n - 1].cost;
            let mut crossover_flip_min = 0usize;
            for j in 1..n {
                if connection_tried[j] {
                    continue;
                }
                let a = j.min(longest_connection_idx);
                let b = j.max(longest_connection_idx);
                let cost_and_flip = minimum_crossover_cost(
                    edges,
                    (0, a),
                    connections[a - 1],
                    (a, b),
                    connections[b - 1].sub(connections[a]),
                    (b, n),
                    connections[n - 1].sub(connections[b]),
                    connections[n - 1].cost,
                );
                if cost_and_flip.1 > 0 && cost_and_flip.0 < crossover_cost_min {
                    crossover_pos_min = j;
                    crossover_cost_min = cost_and_flip.0;
                    crossover_flip_min = cost_and_flip.1;
                }
            }
            if crossover_cost_min < connections[n - 1].cost {
                crossover1_pos_final = longest_connection_idx;
                crossover2_pos_final = crossover_pos_min;
                crossover_flip_final = crossover_flip_min;
                break;
            }
        }
        if crossover_flip_final > 0 {
            if crossover1_pos_final > crossover2_pos_final {
                std::mem::swap(&mut crossover1_pos_final, &mut crossover2_pos_final);
            }
            do_crossover(
                edges,
                &mut edges_tmp,
                (0, crossover1_pos_final),
                (crossover1_pos_final, crossover2_pos_final),
                (crossover2_pos_final, n),
                crossover_flip_final,
            );
            std::mem::swap(edges, &mut edges_tmp);
        } else {
            break;
        }
    }
}

/// Canonical `chain_polylines` (`ShortestPath.cpp`) with `start_near == nullptr`:
/// orders polylines end-to-start by `chain_segments_greedy2`, reversing a
/// polyline when needed, then lowers the total connection length with
/// `improve_ordering_by_two_exchanges_with_segment_flipping`.
#[must_use]
pub fn chain_polylines(polylines: Vec<Vec<Point2>>) -> Vec<Vec<Point2>> {
    if polylines.is_empty() {
        return Vec::new();
    }
    let ordered = chain_segments_greedy2(&polylines);
    let mut slots: Vec<Option<Vec<Point2>>> = polylines.into_iter().map(Some).collect();
    let mut out: Vec<Vec<Point2>> = Vec::with_capacity(slots.len());
    for (index, reverse) in ordered {
        let mut polyline = slots[index].take().expect("each polyline visited once");
        if reverse {
            polyline.reverse();
        }
        out.push(polyline);
    }
    if out.len() > 1 {
        let mut edges: Vec<FlipEdge> = out
            .iter()
            .enumerate()
            .map(|(source_index, pl)| {
                let first = pl.first().expect("non-empty polyline");
                let last = pl.last().expect("non-empty polyline");
                FlipEdge {
                    p1: [first.x as f64, first.y as f64],
                    p2: [last.x as f64, last.y as f64],
                    source_index,
                }
            })
            .collect();
        reorder_by_two_exchanges_with_segment_flipping(&mut edges);
        let mut reordered_slots: Vec<Option<Vec<Point2>>> = out.into_iter().map(Some).collect();
        let mut result = Vec::with_capacity(reordered_slots.len());
        for edge in edges {
            let mut polyline = reordered_slots[edge.source_index]
                .take()
                .expect("each polyline placed once");
            let first = *polyline.first().expect("non-empty polyline");
            if edge.p2 == [first.x as f64, first.y as f64] {
                polyline.reverse();
            }
            result.push(polyline);
        }
        return result;
    }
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

    /// AC-4: `chain_polylines` on
    /// `[(20,0)→(30,0)], [(40,0)→(50,0)], [(30,0)→(40,0)], [(60,0)→(50,0)]`.
    /// `chain_segments_greedy2` is forced to connect the zero-length links
    /// `(30,0)-(30,0)`, `(40,0)-(40,0)` and `(50,0)-(50,0)`, yielding the
    /// chain `(20,0)→(30,0)→(40,0)→(50,0)` with the fourth input path reversed
    /// to `(50,0)→(60,0)`; `improve_ordering_by_two_exchanges_with_segment_flipping`
    /// cannot lower a zero total connection cost and leaves the chain
    /// unchanged. Only the traversal direction is free; the port starts from
    /// the endpoint that the greedy queue pops first with `edge_out == None`
    /// and yields the pinned sequence below.
    #[test]
    fn ac4_chain_polylines_hand_derived_sequence() {
        let p = |x: i64, y: i64| Point2 { x, y };
        let input = vec![
            vec![p(20, 0), p(30, 0)],
            vec![p(40, 0), p(50, 0)],
            vec![p(30, 0), p(40, 0)],
            vec![p(60, 0), p(50, 0)],
        ];
        let out = chain_polylines(input);
        assert_eq!(
            out,
            vec![
                vec![p(20, 0), p(30, 0)],
                vec![p(30, 0), p(40, 0)],
                vec![p(40, 0), p(50, 0)],
                vec![p(50, 0), p(60, 0)],
            ]
        );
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
