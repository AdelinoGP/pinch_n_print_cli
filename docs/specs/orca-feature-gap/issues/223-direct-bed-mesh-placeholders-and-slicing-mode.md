# 223 — Direct: adaptive bed-mesh placeholders and `slicing_mode` (packets 26, 42)

Type: task
Status: open
Assignee: —
Blocked by: 159
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(direct batch D4). **Direct implementation, no packet**, under Rules 1–9
with a Rule 8 live differential.

- **26.** Port canonical `GCode::_do_export`:
  - vector placeholders (`adaptive_bed_mesh_min`/`max`, `bed_mesh_probe_count`);
  - the bbox from the first-layer convex hull;
  - the Klipper floor only in the bicubic branch.
  Reuse packet 59's dynamic-variable path (`site_lookup`). Verify
  `[key[0]]` indexing in the placeholder parser.
- **42.** `slicing_mode`, threaded into the batch
  `PrepassSliceCache.raw_polygons` builder (not only the `slice_mesh_ex`
  fallback). Per-object through `ConfigScope::Object`. Note that it feeds
  `classify_unsupported_bridge_areas`.

Delete the dissolved draft directories in the landing commit.
Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 26 and 42.

## Answer
