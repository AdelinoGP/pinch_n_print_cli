# 165 — Audit upstream FFF additions after the 2026-05-19 gap-source snapshot

Type: research
Status: resolved
Assignee: wayfinder session (ff739845-db9f-4540-a822-81aeff7f9719) — claimed & resolved 2026-12-04
Blocked by: —
Map: ../map.md

## Question

**Which of the 95 FFF keys OrcaSlicer added after the gap source's 2026-05-19
snapshot are in-scope features for this port, and what queue or packet work does
each imply?**

Filed by [123](./123-audit-gap-source-key-set-completeness.md). Its
[asset](./123-asset-gap-source-key-set-completeness.md) Table B lists all 95 keys
with canonical type, default, first-add date, pipeline read sites, and a
first-pass status: **7 live**, **2 carried by packet 275**, **2 excluded as
Tier-D fast-purge keys** by ticket [05's](./05-asset-packet-list.md) P23 note,
and **84 untriaged** at the audit pin.

The gap source is a snapshot, not a live registry. It records 2026-05-19 and no
source revision. The audit's canonical pin was
`3e1daccd7c567a0a3d2b5721841d30845f21307e` (2026-09-15); re-derive the pin before
reusing the numbers — it is a ledger fact.

### What to answer

1. **Per-key rule 3.** For each untriaged key, verify a read site inside
   OrcaSlicer's slicing pipeline (`libslic3r/`, not `ConfigManipulation.cpp`,
   GUI tooltips, preset plumbing, or an `IGNORE`/legacy-alias set). The asset's
   bare-identifier probe is a first pass, not the ruling; 19 keys showed no
   pipeline read and must be re-checked before being called dead.
2. **Cluster rulings before per-key rulings.** Three clusters are single
   upstream features and should be decided once, not 30 times:
   - **Multi-nozzle / hotend engine** (2026-07-09, ~30 keys): the H2C/A2L
     multi-nozzle slicing engine. Decide whether this port's single-nozzle model
     takes any of it, and which parts are blocked on ticket
     [125](./125-rule-per-tool-config-model.md).
   - **Mixed-color / filament mixer** (2026-08-23, ~9 keys): `FilamentMixer.cpp`
     and the `filament_mixed_*` family. Decide in or out as a feature.
   - **Parallel printheads (GIGA)** (2026-06-01, 3 keys):
     `support_parallel_printheads`, `parallel_printheads_count`,
     `parallel_printheads_bed_exclude_areas`. No bare-identifier pipeline read
     was found; decide as a cluster whether this is printer-model plumbing or
     an in-scope multi-printhead feature.
   - **Plugin machinery** (`plugins`, `slicing_pipeline_plugin`): rule out
     explicitly if it is infrastructure rather than a slicing feature.
3. **Owner / queue disposition** for every survivor: existing module, new
   module, existing draft packet to fold into, or a new packet. Check the
   existing packets for folds before authoring (the map's "A queue ticket's keys
   may not belong in one packet — or in a new packet at all" rule).
4. **Update the queue.** Add the survivors to
   [04's tier table](./04-asset-tier-assignment.md) and
   [05's packet list](./05-asset-packet-list.md), and re-derive the scoped queue
   target from those files. Ticket 123 already invalidated the old 407 figure;
   do not carry it forward.
5. **Recommend a durable fix for the gap source.** Either regenerate
   `docs/ORCA_CONFIG_REFERENCE.md` from a pinned canonical revision with a
   machine-readable "in tables / in index / excluded why" column, or retire it
   as a completeness oracle and keep the mechanical diff as the inventory. The
   reference's own coverage report is internally inconsistent (ticket 123,
   finding 6), so a simple regeneration is not enough without a recorded
   exclusion rule.

### Scoping

Research ticket: produce the per-key disposition and file the surviving packet
or queue tickets; do not implement. Read
[123's asset](./123-asset-gap-source-key-set-completeness.md) Table B first; it
holds the full 95-key list and the reproduce commands. The four-month staleness
window is the finding, not a defect in the snapshot's source revision — do not
chase upstream beyond the pinned revision without saying so.

## Answer

**Resolved 2026-12-04 (research complete + HITL rulings on all 3 open clusters).** Full 95-key audit, canonical `file::function` citations (`OrcaSlicerDocumented` HEAD `3e1daccd7c567a0a3d2b5721841d30845f21307e`), and workspace checks live in [165-asset-post-snapshot-upstream-additions.md](./165-asset-post-snapshot-upstream-additions.md).

### 1. Exact 95 / 95 Table B Partition (after 2026-12-04 HITL cluster rulings)

| Bucket | Count | Disposition |
|---|---:|---|
| **Already live in port** | **7** | 6 `*_filament_id` (ticket 46 / P39) + `bridge_line_width` (packet 185); 0 of 84 untriaged became live since 2026-11-27 |
| **Already carried by existing packets/tickets** | **4** | `top_surface_fill_order`, `bottom_surface_fill_order` (`212`), `hole_to_polyhole_max_edges` (`217` / `_50`), `initial_layer_fan_speed` (`181`) |
| **Out of scope — Rule 3 dead in canonical** | **24** | All 19 zero-read keys (incl. 3 GIGA parallel-printhead keys, GUI-only in `Tab.cpp`) + 5 newly proven dead (`deretract_speed_extruder_change`, `filament_extruder_compatibility`, `filament_max_temperature_drop_when_ec`, `support_fast_purge_mode`, `use_3mf`) |
| **Out of scope — clear-cut policy/architecture** | **3** | `plugins` (also Rule 3 dead), `slicing_pipeline_plugin` (superseded by PnP WASM modules, Rule 4), `farthest_point_timelapse` (Bambu H2C/H2D `M9711`/`M971`, ticket 03/27 precedent) |
| **Surviving in-scope gaps (queued)** | **57** | **26** clear-cut + **31** accepted by 2026-12-04 HITL rulings (**16** folded into existing tickets + **41** across **7** new tickets `#229`–`#235`) |
| **Total** | **95** | `7 + 4 + 24 + 3 + 57 = 95` |

### 2. Cluster Rulings

- **Cluster 1e (H2C multi-nozzle / hotend-changer engine, 20 live keys) — HITL ruling: Accept all 20.** Filed as [235](./235-author-adr-and-packet-p97-multi-nozzle-hotend-changer-engine.md) (`P97`, Tier C: gating 3-tier `Extruder → Nozzle → Tool` ADR extending ADR-0075 + Type1/`_nc` tower semantics amending `DEV-201`; blocked on `171`, `147`, `139`, `209`).
- **Cluster 1d (Fast-purge / `prime_volume_mode`, 3 live keys) — HITL ruling: Queue all 3 together.** Filed as [233](./233-author-packet-p95-fast-purge-prime-volume-mode.md) (`P95`, Tier B; blocked on `171`, `209`).
- **Cluster 2 (Virtual mixed-color / `FilamentMixer.cpp`, 8 live keys — NOT mixing-extruder hardware) — HITL ruling: Queue as 1 new Tier-C packet.** Filed as [234](./234-author-packet-p96-virtual-mixed-color-filament-mixer.md) (`P96`, Tier C; blocked on `171`, `222`).
- **Cluster 3 (Parallel printheads GIGA, 3 keys) — Clear-cut OUT OF SCOPE (Rule 3 dead).** Zero `libslic3r/` slicing reads; only `slic3r/GUI/Tab.cpp` writing into `bed_exclude_area` (already queued in `210`).
- **Cluster 4 (Plugin machinery, 2 keys) — Clear-cut OUT OF SCOPE (Rule 3 / Rule 4).** Superseded by PnP's WASM module pipeline.

### 3. Folds & New Tickets Filed

- **16 clear-cut folds (+ 4 carried reconciliations):** `173` (+1 `chamber_minimal_temperature`), `181` (reconcile `initial_layer_fan_speed`), `209` (+1 `wait_for_temp_on_wipe_tower`), `210` (+1 `brim_ears_outer_only`), `212` (+3 `center_of_surface_pattern`, `separated_infills`, `sparse_infill_smooth_factor`; reconcile `top/bottom_surface_fill_order`), `214` (+3 `retract_after_wipe`, `wipe_inward`, `wipe_inward_distance`), `216` (+1 `gcode_skip_config_block`), `217` (reconcile `hole_to_polyhole_max_edges`), `220` (+2 `small_support_perimeter_speed`, `small_support_perimeter_threshold`), `221` (+3 `top_layer_direction`, `bottom_layer_direction`, `relative_bridge_angle`), `222` (+1 `toolchange_ordering`).
- **7 new tickets filed:** [229](./229-implement-lightning-infill-angle-keys.md) (3 Tier-A direct lightning angles), [230](./230-implement-gyroid-optimized.md) (1 Tier-B direct `gyroid_optimized`), [231](./231-author-packet-p94-top-surface-expansion.md) (3 Tier-B `P94` top-surface expansion), [232](./232-implement-bedslinger-mass-load-accel-and-weight-limit.md) (3 Tier-B bedslinger mass/force), [233](./233-author-packet-p95-fast-purge-prime-volume-mode.md) (3 Tier-B `P95` fast-purge), [234](./234-author-packet-p96-virtual-mixed-color-filament-mixer.md) (8 Tier-C `P96` virtual mixed-color), [235](./235-author-adr-and-packet-p97-multi-nozzle-hotend-changer-engine.md) (20 Tier-C `P97` 3-tier multi-nozzle engine).

### 4. Durable Fix Recommendation for `docs/ORCA_CONFIG_REFERENCE.md` (Item 5)

Retire `docs/ORCA_CONFIG_REFERENCE.md` as a completeness oracle and as the input to `xtask/src/gen_config_docs.rs::orca_defaults`. Introduce a committed, pinned `docs/config/orca-defaults.toml` generated deterministically by a new `cargo xtask sync-orca-defaults --oracle <path>` walking `PrintConfigDef::init_common_params` + `init_fff_params` (recording `oracle_commit`, `oracle_commit_date`, excluded commented-out keys, and all 726 active FFF keys), and point `gen_config_docs.rs::orca_defaults` at it for offline CI 100%-key default-deviation coverage.

### 5. Scoped Queue Target

Updated across `04-asset-tier-assignment.md`, `05-asset-packet-list.md`, and `map.md` (combined with `#166` and `#167`): **407 → 493 scoped queue keys** (`+6` from `#167`, `+21` from `#166`, `+59` from `#165` = 57 new gaps + 2 newly carried reconciliations `hole_to_polyhole_max_edges` and `initial_layer_fan_speed`; `top/bottom_surface_fill_order` were already counted in `04`/`05` P19).
