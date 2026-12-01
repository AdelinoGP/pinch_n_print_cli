# 200 — Per-instance cooling and layer-time model under by-object

Type: task
Status: open
Assignee: —
Blocked by: — (after packets `orca-feature-gaps_58_by-object-emission` and `orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model` land; 58 supplies the per-instance emission split, 56 the layer-time model)
Map: ../map.md

## Question

Make `part-cooling`'s fan and slowdown decisions reflect the by-object print order.
Today it runs at `PostPass::LayerFinalization` over the whole plate's
`LayerCollectionIR`: its layer time sums **every** object's entities at that Z.
Canonical `GCode::_do_export` resets the cooling buffer per instance
(`m_cooling_buffer->set_current_extruder` + `reset(position)`), so a by-object
"layer" is one object's content and its time is that object's time.

Packet
[`orca-feature-gaps_58_by-object-emission`](../../../spec_packets/orca-feature-gaps_58_by-object-emission/packet.spec.md)
records this as divergence 4: the emitted fan duty and slowdown under by-object are
plate-time-based, not instance-time-based.

### Canonical references (re-derive at claim time; cite file + function)

- `GCode::_do_export` (`src/libslic3r/GCode.cpp`): the per-instance
  `m_cooling_buffer->reset(this->writer().get_position())` and
  `set_current_extruder`, and the `m_second_layer_things_done = false` reset.
- `GCode/CoolingBuffer.cpp`: `reset`, `process_layer`, `apply_layer_cooldown`.
- `Print.cpp`: `Print::process`'s per-object orderings (the per-instance boundary).

### In-tree anchors

- `modules/core-modules/part-cooling/src/lib.rs` — `estimate_layer_time`,
  `base_fan_percent`, `cooling_decision_for_event`, and the slowdown solver that
  packet 56 adds.
- `crates/slicer-sdk/src/traits.rs` `LayerCollectionView` — no object axis. The
  finalization ABI would need an object dimension (or the finalization stage would
  need to run per instance), which is the design question this ticket answers.
- `crates/slicer-runtime/src/layer_finalization.rs` —
  `execute_layer_finalization_owned` runs the stage once over the whole vector.

### Required outcome

- Decide and implement where the per-instance split happens: a per-instance
  finalization invocation, an object axis on `LayerCollectionView` (SDK/WIT change),
  or a post-finalization recomputation in the emitter. Name the choice and its cost.
- A by-object scene where the two objects have very different per-layer content must
  produce per-instance layer times, and the fan/slowdown must differ from the
  plate-time result.
- A default by-layer slice must be byte-identical to today.
- A live differential against the installed `orca-slicer.exe` on the same scene, with
  the fan commands compared per instance.

## Answer
