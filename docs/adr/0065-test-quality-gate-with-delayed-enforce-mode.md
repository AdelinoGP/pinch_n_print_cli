# ADR-0065 Test-quality gate ships in report mode, enforce mode after remediation

Status: accepted (2026-09-09, test-quality remediation program).

## Context

`docs/21_data_defaults_and_fixtures.md` exists because prose guidance alone did
not stop struct-literal churn — it had to become the `check-literals` gate. The
test-quality audit found the same dynamic for false-green test patterns. But the
new gate's rules (`cargo xtask check-test-quality`, R1–R8 in
`docs/22_test_quality.md`) match existing tests that are legitimate: compile
witnesses, documented count pins, deliberate opt-in probes. Enforcing on day one
would force writing a large waiver backlog before any false green is actually
repaired — and bulk-written waivers are rubber stamps, not reviews.

## Decision

The gate ships in `--report` mode: it prints findings and exits 0, and
`cargo xtask test` runs it in its preflight non-blockingly. Each crate wave of
the remediation program closes with zero unwaived findings for that crate
(waivers written per-test during the earn-their-keep review, per ADR-0064).
Enforce mode — exit 1 on unwaived findings, preflight-blocking — is switched on
only when the remediation program's final wave closes. The single promotion
point is the `TEST_QUALITY_ENFORCED` constant in `xtask/src/test.rs`.

## Consequences

Until promotion, the gate cannot block a bad commit; the promotion step is a
required deliverable of the program's final wave, not an optional follow-up.
The finding list is the shared work queue: a crate wave that closes with
findings still open has not met its exit criterion.

## Implemented

Row #28 of the remediation program
(`docs/spec_packets/test-quality-remediation_28_final-promotion/`) promoted the
gate. `TEST_QUALITY_ENFORCED` is `true`, and the constant lives in
`xtask/src/check_test_quality.rs` (the Decision paragraph above names
`xtask/src/test.rs`; the constant moved into the gate module).
`cargo xtask check-test-quality` now exits 1 on unwaived findings, `cargo xtask
test` runs it as a blocking preflight, and the scan covers
`modules/core-modules/**` and `xtask/src/**` in addition to the crate test
trees. The Decision text is left as written.

### Amendment — a file that cannot be parsed is not a finding-less file (rust-audit-remediation_01_ci-gate-fail-closed)

The Decision's "prints findings and exits 0" for report mode has a second carve-out, alongside the pre-existing zero-file guard: report mode downgrades real findings, never a scan that could not read its input. A file that cannot be parsed refuses to pass in report mode too. `xtask/src/check_test_quality.rs::scan_violations` returns `Err(ScanFailure::Unparseable(..))` when any enforced file fails to parse, and `run_with` writes one `check-test-quality: error: cannot parse <label>: <error>` line per unreadable file and returns 1 before the report/enforce fallthrough — the same refusal the zero-file guard already makes when `ScanFailure::NoFiles` is returned. `xtask/src/check_literals.rs` follows the same rule through its `run_with` seam. The Decision text is left as written.