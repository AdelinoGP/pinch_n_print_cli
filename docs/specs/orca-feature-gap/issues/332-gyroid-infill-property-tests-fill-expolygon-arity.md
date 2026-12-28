# 332: Update gyroid-infill property_tests fill_expolygon arity (7 -> 10 args)

Status: open
Kind: bug
Origin: Rule 9 deferral discovered during packet `orca-feature-gaps_13_infill-pattern-specific-keys` implementation (follow-up to packet `orca-feature-gaps_11_multiline-sparse-infill-and-model-aligned-fill-directions`)

## Problem

`modules/core-modules/gyroid-infill/src/property_tests.rs` still calls `slicer_core::fill_lines::fill_expolygon` with 7 arguments, whereas packet `11` expanded `fill_expolygon` to 10 arguments (adding multiline / model-aligned fill direction parameters). Because `property_tests.rs` is gated behind `#[cfg(feature = "property-tests")]` (or test-only proptest feature), normal workspace builds do not compile it, leaving the property-test lane for `gyroid-infill` broken.

## Acceptance

1. Update all `fill_expolygon` call sites in `modules/core-modules/gyroid-infill/src/property_tests.rs` to the current 10-argument signature.
2. Verify `cargo test -p gyroid-infill` (including its property-test feature / lane via `cargo xtask test`) compiles and passes cleanly.
