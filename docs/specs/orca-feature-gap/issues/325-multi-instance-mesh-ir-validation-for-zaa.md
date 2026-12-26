# 325 — Multi-instance `MeshIR` validation for ZAA

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_74_z-anti-aliasing` ([228](./228-author-packet-p93-z-anti-aliasing.md)).

- **Fact (re-derived):** Canonical `PrintObject.cpp::PrintObject::contour_z` throws `RuntimeError("ContourZ: unexpected number of instances")` when `m_model_object->instances.size() != 1`. PnP's `MeshIR` bakes per-object world transforms (`object_world_mesh`), losing raw instance grouping.
- **Scope:** Verify whether un-split multi-instance objects can reach `com.core.z-anti-aliasing` and enforce parity if `MeshIR` later exposes instance counts.

## Answer
