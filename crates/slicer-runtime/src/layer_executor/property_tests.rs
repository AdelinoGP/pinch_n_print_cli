//! Registry-backed property for the paint-derived dominant-tool rule
//! (`H-RUNTIME-TOOL-DOMINANCE`); charter:
//! `docs/testing/properties.md#h-runtime-tool-dominance`.
//!
//! The `#[cfg(test)]` and `#[cfg(feature = "property_testing")]` attributes are
//! stacked separately on the declaration in `layer_executor.rs`, never combined
//! into `#[cfg(all(...))]`: `xtask`'s literal scanner recognizes only an exact
//! `#[cfg(test)]` ident and treats the module as test-only code, so the stacked
//! form keeps these fixtures visible to both the struct-literal and
//! test-quality scanners while compiling exactly the same code as the combined
//! gate would (the same note as `region_partition.rs`'s declaration).
//!
//! The generative body reads its profile and bounds from the registry runner's
//! `PNP_PROPERTY_CONTEXT` through `PropertyRun`; under a plain `cargo test` it
//! fails loudly with `missing_property_context`, which is the intended
//! plain-run result, not a skipped test. The tie control and the mutation
//! control live inside the recorded test body so the registry lane
//! (`--exact <test_name>`) exercises them on every tier run.

use std::cell::Cell;
use std::collections::BTreeMap;

use proptest::prelude::*;
use proptest::test_runner::TestCaseResult;
use slicer_ir::WallFeatureFlags;
use slicer_sdk::test_support::property_testing::PropertyRun;

use super::dominant_tool_index;

/// Registry identity of this charter.
const PROPERTY_ID: &str = "H-RUNTIME-TOOL-DOMINANCE";
/// Exact registry test name (the inline libtest identity).
const TEST_NAME: &str =
    "layer_executor::property_tests::proptest_dominant_tool_index_is_permutation_invariant";

/// One generated case: the flag multiset, the drawn shuffle sequence, and the
/// two distinct tools the mutation control flips one flag between.
#[derive(Debug, Clone)]
struct DominanceCase {
    /// The drawn multiset of per-flag tool indices (`None` = no tool).
    flags: Vec<Option<u32>>,
    /// Seeds for the drawn shuffle sequence checked for permutation invariance.
    shuffle_seeds: Vec<u64>,
    /// Tool that strictly wins after the mutation control changes one flag.
    challenger: u32,
    /// Distinct tool that strictly wins the mutation control's base multiset.
    incumbent: u32,
}

/// Per-flag tool counts, shared by the oracle and the tie control.
fn count_tools(flags: &[Option<u32>]) -> BTreeMap<u64, usize> {
    let mut counts: BTreeMap<u64, usize> = BTreeMap::new();
    for tool in flags.iter().flatten() {
        *counts.entry(u64::from(*tool)).or_default() += 1;
    }
    counts
}

/// Independent oracle for the documented rule — most occurrences wins, equal
/// counts resolve to the lowest tool index, `None` when no flag carries a
/// tool. It is deliberately not the production shape: it finds the maximum
/// count first and then takes the smallest tool among those reaching it,
/// rather than production's single `max_by_key` pass, and it never calls
/// `dominant_tool_index`.
fn oracle(flags: &[Option<u32>]) -> Option<u64> {
    let counts = count_tools(flags);
    let max_count = *counts.values().max()?;
    counts
        .into_iter()
        .filter(|(_, count)| *count == max_count)
        .map(|(tool, _)| tool)
        .min()
}

/// Project the generated multiset onto the production input type.
fn wall_flags(flags: &[Option<u32>]) -> Vec<WallFeatureFlags> {
    flags
        .iter()
        .map(|tool_index| WallFeatureFlags {
            tool_index: *tool_index,
            ..Default::default()
        })
        .collect()
}

/// Deterministic per-seed Fisher-Yates shuffle over a splitmix64 stream, so a
/// retained case input reproduces its exact shuffle sequence.
fn shuffled(flags: &[Option<u32>], seed: u64) -> Vec<Option<u32>> {
    let mut state = seed;
    let mut next = || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let mut out = flags.to_vec();
    for index in (1..out.len()).rev() {
        let swap_with = (next() % (index as u64 + 1)) as usize;
        out.swap(index, swap_with);
    }
    out
}

/// The generated case strategy: a multiset of up to `max_flags` flags over
/// tools `0..max_tools` (each flag independently `None` with probability 1/2),
/// up to four drawn shuffle seeds, and two distinct mutation tools
/// (`incumbent != challenger` by construction, so no rejection budget is ever
/// consumed).
fn dominance_strategy(max_flags: usize, max_tools: u32) -> BoxedStrategy<DominanceCase> {
    let flags = prop::collection::vec(prop::option::of(0..max_tools), 0..=max_flags);
    let shuffle_seeds = prop::collection::vec(any::<u64>(), 0..=4usize);
    let mutation_tools = (0..max_tools, 1..max_tools)
        .prop_map(move |(challenger, delta)| (challenger, (challenger + delta) % max_tools));
    (flags, shuffle_seeds, mutation_tools)
        .prop_map(
            |(flags, shuffle_seeds, (challenger, incumbent))| DominanceCase {
                flags,
                shuffle_seeds,
                challenger,
                incumbent,
            },
        )
        .boxed()
}

/// Per-case contract: oracle equality, membership, permutation invariance
/// across the drawn shuffle sequence, the tie control, and the mutation
/// control.
fn check_case(case: &DominanceCase, ties_seen: &Cell<usize>) -> TestCaseResult {
    let produced = dominant_tool_index(&wall_flags(&case.flags));
    let expected = oracle(&case.flags);
    if produced != expected {
        return Err(TestCaseError::fail(format!(
            "dominant_tool_index({:?}) returned {produced:?}, the independent oracle expects {expected:?}",
            case.flags
        )));
    }

    // Membership: the returned tool must be present in the input, and `None`
    // only when no flag carries a tool.
    match produced {
        Some(tool) => {
            if !case.flags.contains(&Some(tool as u32)) {
                return Err(TestCaseError::fail(format!(
                    "returned tool {tool} is not present in the input {:?}",
                    case.flags
                )));
            }
        }
        None => {
            if case.flags.iter().any(Option::is_some) {
                return Err(TestCaseError::fail(format!(
                    "returned None although the input {:?} carries a tool",
                    case.flags
                )));
            }
        }
    }

    // Permutation invariance across the drawn shuffle sequence: every shuffle
    // of the same multiset must return the same answer.
    for seed in &case.shuffle_seeds {
        let shuffled_flags = shuffled(&case.flags, *seed);
        let shuffled_answer = dominant_tool_index(&wall_flags(&shuffled_flags));
        if shuffled_answer != produced {
            return Err(TestCaseError::fail(format!(
                "shuffle seed {seed} of {:?} returned {shuffled_answer:?}, expected the same {produced:?}",
                case.flags
            )));
        }
    }

    // Tie control (AC-N2): when the maximum count is shared by two or more
    // tools, the returned tool is the lowest tied index and never the highest.
    let counts = count_tools(&case.flags);
    if let Some(&max_count) = counts.values().max() {
        let tied: Vec<u64> = counts
            .iter()
            .filter(|(_, count)| **count == max_count)
            .map(|(tool, _)| *tool)
            .collect();
        if tied.len() >= 2 {
            ties_seen.set(ties_seen.get() + 1);
            let lowest = tied[0];
            let highest = tied[tied.len() - 1];
            if produced == Some(highest) {
                return Err(TestCaseError::fail(format!(
                    "tie at count {max_count} among {tied:?} in {:?} returned the higher tool {highest}",
                    case.flags
                )));
            }
            if produced != Some(lowest) {
                return Err(TestCaseError::fail(format!(
                    "tie at count {max_count} among {tied:?} in {:?} must resolve to the lowest tool {lowest}, got {produced:?}",
                    case.flags
                )));
            }
        }
    }

    // Mutation control (AC-N2): changing exactly one flag's tool so a
    // different tool strictly wins must move the answer to the new maximum.
    // `incumbent != challenger` by construction, so the base multiset strictly
    // elects the incumbent (2 vs 1) and the mutated multiset — one flag tool
    // changed at index 1 from incumbent to challenger — strictly elects the
    // challenger (2 vs 1).
    let base = [
        Some(case.challenger),
        Some(case.incumbent),
        Some(case.incumbent),
    ];
    let mutated = [
        Some(case.challenger),
        Some(case.challenger),
        Some(case.incumbent),
    ];
    let base_answer = dominant_tool_index(&wall_flags(&base));
    if base_answer != Some(u64::from(case.incumbent)) {
        return Err(TestCaseError::fail(format!(
            "mutation base {base:?} must strictly elect the incumbent tool {}, got {base_answer:?}",
            case.incumbent
        )));
    }
    let mutated_answer = dominant_tool_index(&wall_flags(&mutated));
    if mutated_answer != Some(u64::from(case.challenger)) {
        return Err(TestCaseError::fail(format!(
            "after one flag tool change {base:?} -> {mutated:?}, the challenger tool {} strictly wins and the answer must follow the new maximum, got {mutated_answer:?}",
            case.challenger
        )));
    }

    Ok(())
}

/// Run the registry-selected `H-RUNTIME-TOOL-DOMINANCE` property.
#[test]
fn proptest_dominant_tool_index_is_permutation_invariant() {
    let run = PropertyRun::new(PROPERTY_ID, TEST_NAME)
        .expect("H-RUNTIME-TOOL-DOMINANCE registry context");
    let max_flags = usize::try_from(run.bound("max_flags").expect("max_flags bound"))
        .expect("max_flags fits usize");
    let max_tools = u32::try_from(run.bound("max_tools").expect("max_tools bound"))
        .expect("max_tools fits u32");
    assert!(
        max_tools >= 2,
        "H-RUNTIME-TOOL-DOMINANCE needs max_tools >= 2 for the mutation control, got {max_tools}"
    );
    let ties_seen = Cell::new(0usize);
    let strategy = dominance_strategy(max_flags, max_tools);
    run.check(&strategy, |case, _guard| check_case(&case, &ties_seen))
        .expect("H-RUNTIME-TOOL-DOMINANCE dominant-tool contract");
    assert!(
        ties_seen.get() > 0,
        "the drawn cases must exercise at least one maximum-count tie, or the tie control is vacuous"
    );
}
