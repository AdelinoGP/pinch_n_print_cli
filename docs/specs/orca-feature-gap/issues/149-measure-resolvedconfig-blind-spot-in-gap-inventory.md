# 149 — Measure ticket 01's `ResolvedConfig` blind spot in the gap inventory

Type: research
Status: resolved
Assignee: wayfinder session (84f4886f-c060-474c-bbb6-094b81f1e9fe) — claimed and resolved 2026-11-28
Blocked by: —
Map: ../map.md

## Question

Filed by ticket 96 (2026-09-10). **Ticket 01's asset cannot see a key implemented as a
host-side `ResolvedConfig` field, so an unknown number of queue keys are already live and
counted as gaps.**

Ticket 01's own Reproduction section defines its `live` probe as: module `[config.schema]`
manifests, `docs/config/host-keys.toml`, and a `get_*` / `ConfigKey::from` string-literal
scrape. **`ResolvedConfig`'s `cli "..."` / `cli_opt "..."` macro declarations
(`crates/slicer-ir/src/resolved_config.rs`) are not among them.** A key that is CLI-bound,
resolved host-side, read by a host algorithm, and never declared in any manifest therefore
reads `live=no` — indistinguishable in the asset from a key that does not exist. The asset's
four caveats cover renames, declaration-vs-consumption, `get_*` false positives and CI
drift; none covers this.

**Measured at filing:** of the 73 `cli` / `cli_opt` key declarations in
`crates/slicer-ir/src/resolved_config.rs`, **30 are marked `live=no`** in
[`01-asset-gap-inventory.md`](./01-asset-gap-inventory.md). Reproduce:

```bash
grep -oE '^\s*cli(_opt)?\s+(@[a-z]+\s+)?"[a-z_0-9]+"' crates/slicer-ir/src/resolved_config.rs \
  | grep -oE '"[a-z_0-9]+"' | tr -d '"' | sort -u > /tmp/rc_cli_keys.txt
awk -F'|' '/^\| `[a-z_0-9]+` \|/ {k=$2; gsub(/[ `]/,"",k); live=$4; gsub(/ /,"",live);
           if(live=="no") print k}' \
  docs/specs/orca-feature-gap/issues/01-asset-gap-inventory.md | sort -u > /tmp/asset_live_no.txt
comm -12 /tmp/rc_cli_keys.txt /tmp/asset_live_no.txt
```

30 is an **upper bound**, and the whole point of this ticket is that nobody has split it.
It mixes two populations:

- **Original false negatives** — live in the tree on 2026-08-07 when the asset was
  generated, and still marked absent. Three are proven: `mmu_segmented_region_max_width`,
  `mmu_segmented_region_interlocking_depth` and the beam bool all landed in `b18c00b3`
  (2026-06-13), two months before the asset. **Ticket 98 (2026-09-10) confirmed the first
  two against the tree and closed them**: both drive the host built-in
  `run_phase5_width_limit` with e2e coverage at non-default values, P91 is dissolved, and
  the queue target dropped 409 → 407. So the blind spot has already cost the queue two
  keys of phantom work on top of ticket 96's beam bool — evidence for question 2 below,
  not a substitute for answering it.
- **Post-generation rot** — landed since, e.g. by the rename workstream (`printable_area`
  arrived with ticket 100, `wall_loops` with ticket 102's neighbourhood). Those are the
  asset ageing normally, not a methodology defect.

Separating them is `git log -S'<key>' --before=2026-08-07` per key, 30 times.

## What this ticket must answer

1. **How many of the 30 were live on 2026-08-07?** Per-key, with the commit that introduced
   each. That is the true size of the blind spot.
2. **Is the queue count wrong, and by how much?** The map's scoped target is 407 (409 before ticket 98; re-derive it from the map rather than trusting this line). Every
   original false negative that is also a queue key is a key already implemented and still
   being counted as a gap. `mmu_segmented_region_max_width` and
   `mmu_segmented_region_interlocking_depth` are two such — and they are **ticket 98's
   entire key list**.
3. **Does the probe need a fourth source, or a fifth caveat?** Either extend ticket 01's
   `live` scrape to include `ResolvedConfig`'s `cli` declarations and regenerate the asset,
   or add an explicit caveat naming this class. Extending is better if it is cheap: the
   asset is the thing the map's Notes tell every packet ticket to size work off.
4. **Which open queue tickets are affected?** Give the list, so each one's session checks
   before authoring rather than discovering it at claim time as ticket 96 did.

## Why it matters

The map's Notes already say **"Never size anything off that column — use ticket 01's asset,
or re-derive."** That instruction is now weaker than it reads: the asset has its own
false-negative class, in the same direction as the ✅/❌ column it was built to replace
(over-reporting gaps). Ticket 96 hit it by accident — it went looking for
`interlocking_beam` and found the behaviour already shipped under a PnP name. Ticket 98 is
about to hit it head-on.

## Scope expansion (2026-11-23 re-alignment wave)

Since this ticket was filed (2026-09-10), `origin/master` landed
`ConfigSchemaRegistry` (`crates/slicer-config/src/lib.rs`, ADR-0067) plus new
keys (such as `infill_shift_step`, `support_base_pattern`,
`prepared_plan_diagnostic`) across `config-scope-resolution`,
`layer-module-preparation`, `perf-vs-orca`, and `proptest-openrscad`.

In addition to measuring the original 30-key `ResolvedConfig` blind spot above,
**mechanically re-derive the current internal live-key inventory directly from
`ConfigSchemaRegistry` (and `crates/slicer-ir/src/resolved_config.rs` for any
unregistered fields)** and diff it against `01-asset-gap-inventory.md` /
`04-asset-tier-assignment.md` so post-Sept master additions and previously
blind-spotted live keys are both surfaced in one asset before
[158 — Triage all 52 draft packets for architectural drift, SOTA quality gaps, and Phase 2 batching](./158-triage-draft-packets-for-drift-and-phase2-batching.md)
runs.

## Answer

Resolved 2026-11-28. **The blind spot is real but small: 7 of the ticket's 30
(upper bound) were live on 2026-08-07** — measured below, mechanically
reproduced twice (the ticket's Reproduction, re-run; then this ticket's
split + ConfigSchemaRegistry re-derivation). Post-asset rot is the other 24.
The queue count is **not** wrong beyond what ticket 98 already fixed. The
probe needs a fourth source; the re-derivation surfaced in one asset and is
handed to [158](./158-triage-draft-packets-for-drift-and-phase2-batching.md).

Reproduction (the split that was never run):

```bash
grep -oE '^\s*cli(_opt)?\s+(@[a-z]+\s+)?"[a-z_0-9]+"' crates/slicer-ir/src/resolved_config.rs \
  | grep -oE '"[a-z_0-9]+"' | tr -d '"' | sort -u > /tmp/rc_cli_keys.txt
awk -F'|' '/^\| `[a-z_0-9]+` \|/ {k=$2; gsub(/[ `]/,"",k); live=$4; gsub(/ /,"",live);
         if(live=="no") print k}' \
  docs/specs/orca-feature-gap/issues/01-asset-gap-inventory.md | sort -u > /tmp/asset_live_no.txt
comm -12 /tmp/rc_cli_keys.txt /tmp/asset_live_no.txt   # 31 today (30 at filing)
# per key: git log -S'<key>' --before=2026-08-07 --format='%h %ad' \
#   crates/slicer-ir/src/resolved_config.rs — first appearance decides the split
```

Note: the naive `git log -S` hit for `wall_loops` (commit `d6ff9062`,
2026-07-24) is a doc-comment mention, not a declaration; at the asset-era
commit (`a352c6b5`) the declaration is `cli "wall_count"`. One string-mention
false positive, removed by checking the asset-era file content directly.
Every row below was verified as a `cli`/`cli_opt` declaration in the
asset-era `crates/slicer-ir/src/resolved_config.rs` (commit `a352c6b5`).

### Q1 — How many of the 30 were live on 2026-08-07? Seven

| key | first `cli`/`cli_opt` declaration | channel at asset time |
|---|---|---|
| `mmu_segmented_region_max_width` | `b18c00b3` 2026-06-13 | `resolved_config.rs` |
| `mmu_segmented_region_interlocking_depth` | `b18c00b3` 2026-06-13 | `resolved_config.rs` |
| `filament_diameter` | `17bb59bd` 2026-06-26 | `resolved_config.rs` |
| `filament_density` | `2060b50c` 2026-07-17 | `resolved_config.rs` |
| `machine_max_acceleration_extruding` | `2060b50c` 2026-07-17 | `resolved_config.rs` |
| `machine_max_acceleration_travel` | `2060b50c` 2026-07-17 | `resolved_config.rs` |
| `disable_m73` | `72c11544` 2026-07-19 | `resolved_config.rs` |

The remaining **24** all first appear after 2026-08-07 (support cluster
`787ce004` 2026-08-25; `printable_area`/`enable_prime_tower` `e1da8b36`
2026-08-28; rename-wave `infill_direction` / `initial_layer_print_height`
2026-08-31; `wall_loops` rename `3904c361` 2026-08-30; PA/flush cluster
`6ab3ee66`/`a21e70ee` 2026-09-05–06; `silent_mode` 2026-09-11). Those are the
asset ageing normally, not a methodology defect. The blind-spot intersection
grew 30 → 31 between filing and today because the rename wave landed new
`ResolvedConfig` fields (`infill_direction`, `initial_layer_print_height`)
that the asset never saw.

Behavioural liveness of the 7 (all read at a live decision point today):

- `mmu_segmented_region_max_width` / `mmu_segmented_region_interlocking_depth`
  — drive the host built-in `run_phase5_width_limit` (ticket 98).
- `filament_diameter` — `EstimatorLimits` tool diameters
  (`crates/slicer-runtime/src/run.rs` → `crates/slicer-gcode/src/estimator.rs`).
- `filament_density` — filament-weight stats block
  (`crate::m73::filament_stats_comment_block`, `crates/slicer-gcode/src/emit.rs`).
- `machine_max_acceleration_extruding` / `..._travel` — the estimator's
  acceleration limits (`EstimatorLimits::from_config`, same file).
- `disable_m73` — the m73 gate (`DefaultGCodeEmitter`, ticket 25/packet 267).

### Q2 — Is the queue count wrong, and by how much? Not beyond ticket 98

Of the 7, only two are queue keys that were pure phantoms (counted with a
key-list slot but no missing behaviour) — and ticket 98 already removed them
(409 → 407; P91 dissolved). The other five were already special-ruled in
[04](./04-asset-tier-assignment.md)'s "ResolvedConfig-only keys" clause as
Tier A declaration work, and the re-derivation above confirms their remaining
gap is real, just smaller and differently shaped than a missing key:

- `disable_m73` — Tier A plumbing; closed by ticket 25 (decision point live,
  declared in `machine-gcode-emit.toml`).
- `filament_density` / `filament_diameter` — still Tier A "declare in
  manifest" rows, but the declaration home is now `docs/config/host-keys.toml`
  (ticket 98's amendment), not a module manifest; and `filament_density`'s
  behaviour migration rides packet 171 per ADR-0075 (map Notes). Cell-level
  fix: reword the two tier-table rows to names the host-side declaration home
  instead of "owning module's manifest".
- `machine_max_acceleration_extruding` / `..._travel` — the tier rows describe
  missing emitter behaviour (M201/M203 emission, packet 267), not a missing
  key; the keys are resolvable inputs the estimator already reads. Count
  unaffected; the tier rows' decision-point text is accurate as written.

**Net count effect: zero.** The 407 already reflects the removal of the only
two true phantoms (the map Notes' staleness warning about 407 stands for
ticket 123's reasons, not this one).

### Q3 — Fourth source, not a fifth caveat

Extend the probe: add `ResolvedConfig`'s `cli`/`cli_opt` declarations
(`crates/slicer-ir/src/resolved_config.rs`) as a fourth `live` source
alongside manifests, `host-keys.toml`, and the `get_*`/`ConfigKey::from`
literal sweep. It is cheap (one regex, reproduced above) and the same regex
is the assembly point of `ConfigSchemaRegistry`
(`crates/slicer-config/src/lib.rs`): every `cli`/`cli_opt` row also lands in
`ResolvedConfig::host_config_keys()`, so a registry-based scrape subsumes it
going forward. A fifth caveat alone is rejected — the asset is what the map
Notes tell every packet ticket to size work off, so it must be fixed in the
probe, not caveated in prose.

### Q4 — Which open queue tickets are affected?

The three still-standing "ResolvedConfig-only" cells in
[04](./04-asset-tier-assignment.md): `filament_density`, `filament_diameter`,
`disable_m73` (since closed by ticket 25 — the tier-table row is stale).
Their editor is ticket 171 (two-tier config model) plus the three rows'
declaration-home rewording, not a new packet. All other open queue tickets
need no blind-spot check: none of the 7 keys is a key-list member of any open
ticket.

### Scope expansion — current live-key inventory (post-Sept master)

Re-derived mechanically per the ticket's scope expansion. Current live
inventory = module `[config.schema]` keys (all core-module manifests) ∪
`docs/config/host-keys.toml` keys ∪ `ResolvedConfig` `cli`/`cli_opt` keys ∪
`HOST_RUNTIME_KEYS` ∪ `SPEED_KEYS`: **249 keys**, up from the asset-era
~115 marked live.

- **78** asset `live=no` keys are live now. Decomposition: **31** are the
  blind-spot candidates above (ResolvedConfig channel), **47** became live
  through manifest / `host-keys.toml` declarations since the asset — the
  packets 253–266 + rename workstream paying down the queue. Every one of
  them now sits in a queue ticket that is not claiming them as gaps (the
  already-closed tickets 08–25 stand as their records).
- **9** asset `live=yes` keys are no longer in the inventory: `filament_colour`,
  `initial_layer_min_bead_width`, `min_bead_width`, `min_length_factor`,
  `wall_direction`, `wall_distribution_count`, `wall_transition_angle`,
  `wall_transition_filter_deviation`, `wall_transition_length`. These are
  rename remnants (the rename pool of tickets 99–107 and the wall-generator
  rename), not silent deletions — one side of each pair is in the current
  inventory.
- Handed to [158](./158-triage-draft-packets-for-drift-and-phase2-batching.md):
  the 47 manifest-side keys above are the input to its drift check (packets
  claiming keys now live), and the 31-key blind-spot set is the input to the
  `live` probe extension in Q3.

### Side findings (not required by the ticket, recorded)

- The asset's per-key table should be regenerated by the extended probe; its
  "never size off the ❌ column" instruction now has a second false-negative
  class documented here, also in the same (over-reporting-gaps) direction.
- No queue ticket, packet, or tier-table cell invented by this blind spot was
  found outside the seven keys above: ticket 96's `interlocking_beam`
  discovery and ticket 98 were the only observed downstream hits, and both
  closed correctly.

