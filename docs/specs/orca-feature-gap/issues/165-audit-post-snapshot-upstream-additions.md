# 165 — Audit upstream FFF additions after the 2026-05-19 gap-source snapshot

Type: research
Status: open
Assignee: —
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
