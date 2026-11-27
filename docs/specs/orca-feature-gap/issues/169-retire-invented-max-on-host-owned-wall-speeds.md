# 169 — Retire the invented 300 mm/s max on the host-owned wall speeds

Type: bug
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Found while verifying [164](./164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md).

`classic-perimeters.toml` declares `max = 300.0` on `outer_wall_speed` and
`inner_wall_speed`. Both keys are host-owned (`ResolvedConfig` typed fields,
`denied_scopes` in the manifest) and the host bound table is `SPEED_BOUNDS`
(`crates/slicer-ir/src/feedrate.rs`), which declares `(0.0, None)` — no max —
for both. The module manifest's max still reaches the bounds index, so a value
canonical accepts is rejected:

```
$ pnp_cli slice ... --config '{"outer_wall_speed": 400.0}'
error: config resolution failed: config key 'outer_wall_speed': value 400 outside allowed range [0, 300]
```

Canonical declares both as `coFloats`, `min = 1`, no `max` (`PrintConfig.cpp`
`init_fff_params`). Ticket 113's ruling is that a maximum on a speed has no
canonical counterpart: it retired twelve invented maxima, and ticket 133
carried three more on module-owned speeds. These two rows survived because the
keys are host-owned rather than module-owned, which was outside 133's scope.

`overhang-classifier-default.toml` declares the same two keys without a max,
so `classic-perimeters` is the outlier.

## Resolve

Remove the invented `max = 300.0` from both rows, or record a deliberate
divergence with a measured reason. The map's standing ruling favours removing
an invented bound: canonical's `min`/`max` are GUI hints that
`ConfigBase::set_deserialize` never enforces, and this port's bounds are its
own divergence.

If removing: prove that `outer_wall_speed = 400` resolves and emits `F24000`
through the real slice path, that the `0.0` volumetric AUTO sentinel on these
keys still works (ADR-0072), and that no module-side read reintroduces the
bound. Do not touch `SPEED_BOUNDS` — it already has no max for these keys.

## Resolved when

The bound is either gone (with the two-run evidence above) or recorded as an
intended divergence, and `docs/15_config_keys_reference.md` still regenerates
cleanly.
