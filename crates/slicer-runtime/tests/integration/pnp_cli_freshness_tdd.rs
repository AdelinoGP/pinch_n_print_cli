use std::time::{Duration, UNIX_EPOCH};

use crate::common::slicer_cache::staleness_reason;

// KEEP-review (runtime-reg-merges): pnp_cli staleness is the only coverage of pnp_cli_locator::staleness_reason; the stale reason must name the `cargo build -p pnp-cli` remedy.
#[test]
fn older_binary_is_stale() {
    let old_binary = UNIX_EPOCH + Duration::from_secs(10);
    let newer_source = UNIX_EPOCH + Duration::from_secs(20);

    let reason = staleness_reason(Some(old_binary), newer_source).expect("older binary is stale");
    assert!(reason.contains("pnp_cli"));
    assert!(reason.contains("stale"));
    // The remedy wording is part of the contract: a narrow `cargo test -p
    // slicer-runtime` does not rebuild another package's binary, so the reason
    // must tell the reader exactly what to run.
    assert!(
        reason.contains("cargo build -p pnp-cli"),
        "staleness reason must name the remedy: {reason}"
    );
}

// KEEP-review (runtime-reg-merges): an absent resolved binary is stale and names the build remedy.
#[test]
fn absent_binary_is_stale() {
    let reason = staleness_reason(None, UNIX_EPOCH).expect("absent binary is stale");
    assert!(reason.contains("pnp_cli"));
    assert!(
        reason.contains("cargo build -p pnp-cli"),
        "staleness reason must name the remedy: {reason}"
    );
}

// KEEP-review (runtime-reg-merges): a binary newer than every source is fresh.
#[test]
fn fresh_binary_is_not_stale() {
    let new_binary = UNIX_EPOCH + Duration::from_secs(20);
    let older_source = UNIX_EPOCH + Duration::from_secs(10);

    assert_eq!(staleness_reason(Some(new_binary), older_source), None);
}

// KEEP-review (runtime-reg-merges): pins the strict `newest_src_mtime > artifact_mtime` boundary — equal mtimes are NOT stale.
#[test]
fn equal_mtime_binary_is_not_stale() {
    let t = UNIX_EPOCH + Duration::from_secs(30);

    assert_eq!(staleness_reason(Some(t), t), None);
}
