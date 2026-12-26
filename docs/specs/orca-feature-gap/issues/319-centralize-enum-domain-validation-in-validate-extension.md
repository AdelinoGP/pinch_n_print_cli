# 319 — Enforce `entry.values` enum domain membership centrally in `validate_extension`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_73_top-surface-expansion` ([231](./231-author-packet-p94-top-surface-expansion.md)).

- **Fact (re-derived):** `crates/slicer-config/src/resolution.rs` (`validate_extension`, arm `"string" | "enum"`) currently checks only `ConfigValue::String(_)` and does not check whether the string is in `entry.values`.
- **Scope:** Centralize enum-domain enforcement inside `validate_extension` so every enum key in `HOST_RUNTIME_KEYS` and module manifests rejects unknown values automatically, with regression tests covering both sources.

## Answer
