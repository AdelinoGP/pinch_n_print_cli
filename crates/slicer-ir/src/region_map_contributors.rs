//! Deterministic region-map overflow contributor aggregation.

use std::collections::{BTreeSet, HashMap};

/// Default number of objects named by a region-map overflow diagnostic.
pub const DEFAULT_TOP_CONTRIBUTOR_LIMIT: usize = 5;

/// One object's share of a region-map overflow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopContributor {
    /// Object that contributed the regions.
    pub object_id: String,
    /// Number of region entries contributed by this object.
    pub region_count: usize,
    /// Number of distinct layers this object appears on.
    pub layer_count: usize,
}

/// Aggregate `(object_id, layer_index)` pairs and return at most `limit`
/// contributors ordered by region count descending, layer count descending,
/// then object id ascending.
pub fn top_contributors_by_object<I>(pairs: I, limit: usize) -> Vec<TopContributor>
where
    I: IntoIterator<Item = (String, u32)>,
{
    let mut by_object: HashMap<String, (usize, BTreeSet<u32>)> = HashMap::new();
    for (object_id, layer_index) in pairs {
        let (region_count, layers) = by_object.entry(object_id).or_default();
        *region_count += 1;
        layers.insert(layer_index);
    }

    let mut contributors: Vec<TopContributor> = by_object
        .into_iter()
        .map(|(object_id, (region_count, layers))| TopContributor {
            object_id,
            region_count,
            layer_count: layers.len(),
        })
        .collect();
    contributors.sort_by(|a, b| {
        b.region_count
            .cmp(&a.region_count)
            .then_with(|| b.layer_count.cmp(&a.layer_count))
            .then_with(|| a.object_id.cmp(&b.object_id))
    });
    contributors.truncate(limit);
    contributors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_ties_and_truncates_deterministically() {
        let pairs = vec![
            ("gamma".to_string(), 0),
            ("gamma".to_string(), 0),
            ("beta".to_string(), 0),
            ("beta".to_string(), 1),
            ("alpha".to_string(), 0),
            ("alpha".to_string(), 0),
            ("delta".to_string(), 0),
        ];
        let contributors = top_contributors_by_object(pairs, 3);
        let summary: Vec<(&str, usize, usize)> = contributors
            .iter()
            .map(|c| (c.object_id.as_str(), c.region_count, c.layer_count))
            .collect();
        assert_eq!(
            summary,
            vec![("beta", 2, 2), ("alpha", 2, 1), ("gamma", 2, 1)]
        );
    }

    #[test]
    fn counts_distinct_layers_and_honors_zero_limit() {
        let pairs = vec![
            ("alpha".to_string(), 2),
            ("alpha".to_string(), 2),
            ("alpha".to_string(), 3),
        ];
        let contributors = top_contributors_by_object(pairs.clone(), 5);
        assert_eq!(contributors.len(), 1);
        assert_eq!(contributors[0].region_count, 3);
        assert_eq!(contributors[0].layer_count, 2);
        assert!(top_contributors_by_object(pairs, 0).is_empty());
    }
}
