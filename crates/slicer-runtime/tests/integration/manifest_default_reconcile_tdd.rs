//! AC-6 reconcile: each manifest `[config.schema.<key>].default` must equal the
//! module's *code fallback* — the value the module uses when no config override
//! is present. This is the "single source of truth" guard: if a manifest default
//! and its code fallback ever diverge, manifest validation being bypassed would
//! silently change behavior.
//!
//! To avoid a vacuous literal-against-literal assertion, this test reads BOTH
//! sides from their real sources. The manifest side is parsed from the committed
//! `*.toml` at compile time; the behavior side is observed by driving
//! `run_perimeters` and reading the values back out of the emitted wall loops.
//!
//! Two layers of guard:
//!
//! 1. **Behavioral** (`classic_perimeters_defaults_match_manifest`): seeds the
//!    observed keys at their manifest defaults (mirroring production's
//!    `seed_registry_defaults`), drives `run_perimeters`, and reads
//!    `wall_loops` back out of the emitted walls — so a module that read the
//!    wrong key, or mis-plumbed a value, fails even though both sides cite the
//!    same manifest. The same run proves the wall-speed keys stay host-owned:
//!    the emitted `speed_factor` is neutral, not a second scaling of the
//!    configured speed (wayfinder ticket 134). Its converse
//!    (`classic_perimeters_absent_required_key_is_a_config_defect`) pins the
//!    fail-closed half: with a required key absent, `from_config` aborts naming
//!    the key instead of substituting a literal.
//!
//!    The original form of this leg omitted the keys and observed the module's
//!    in-code fallbacks. That premise was retired by the packet-06 fail-closed
//!    migration — `wall_loops`, `perimeter_arc_tolerance` and `resolution` are
//!    `require_*` reads in `from_config` now, so absence aborts and there is no
//!    fallback left to observe. The wall-speed keys were `require_*` reads too
//!    until ticket 134 made them host-owned; they are classified `Unread` in
//!    the exhaustive table below. Divergence between manifest and behavior is
//!    correspondingly impossible for the remaining read keys: the manifest
//!    default is the only value that can reach the reader.
//!
//! 2. **Exhaustive by enumeration** (`*_manifest_defaults_are_the_code_fallbacks`):
//!    every `[config.schema.*]` key in the classic + arachne manifests must
//!    appear in a per-module table pinning its code fallback (transcribed from
//!    the read site, cited per entry), and the manifest default must equal it.
//!    Set-equality runs both ways, so adding a manifest key without
//!    classifying it here fails, as does listing a key the manifest dropped.
//!    Declared-but-never-read keys are classified `Unread` explicitly — there
//!    is no opt-out that skips a key silently.
//!
//! The table is still a transcription (the code side is quoted, not consumed
//! by the module at runtime). The by-construction version — a per-module
//! DEFAULTS table that the read sites themselves consume, making drift
//! impossible rather than detectable — is split out as a follow-up packet;
//! see D-160's reconcile follow-up in docs/DEVIATION_LOG.md. It is blocked on
//! a real design question this test surfaced: several classic fallbacks are
//! *derived* (`nozzle_diameter` falls back to the canonical 0.4 mm machine
//! default when `line_width` is absent/zero, which since packet 185 resolves
//! through the auto-0 sentinel), so a constants table cannot represent every
//! key.
//!
//! Exit condition: `cargo test -p slicer-runtime --test integration manifest_default_reconcile_tdd`

use classic_perimeters::ClassicPerimeters;
use slicer_ir::{ExPolygon, Point2, Polygon};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

const CLASSIC_MANIFEST: &str =
    include_str!("../../../../modules/core-modules/classic-perimeters/classic-perimeters.toml");

/// Read a numeric `[config.schema.<key>].default` value from a manifest TOML.
/// Panics (failing the test) if the key or its default is absent / non-numeric.
fn manifest_default(manifest: &str, key: &str) -> f64 {
    let parsed: toml::Value = toml::from_str(manifest).expect("manifest parses as TOML");
    let default = &parsed["config"]["schema"][key]["default"];
    default
        .as_float()
        .or_else(|| default.as_integer().map(|i| i as f64))
        .unwrap_or_else(|| panic!("default for `{key}` is missing or non-numeric in manifest"))
}

fn square_region(z: f32) -> SliceRegionView {
    let mut region = SliceRegionView::default();
    region.set_z(z);
    region.set_polygons(vec![ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(10.0, 0.0),
                Point2::from_mm(10.0, 10.0),
                Point2::from_mm(0.0, 10.0),
            ],
        },
        holes: vec![],
    }]);
    region
}

/// Drive `run_perimeters` for `ClassicPerimeters` with the observed keys
/// seeded at their manifest defaults (mirroring production's
/// `seed_registry_defaults`), then read them back out of the emitted wall
/// loops. Returns `(wall_loops, outer_speed_factor, inner_speed_factor)`.
///
/// The baseline supplies every other contract-required key at its
/// manifest-default value, and `line_width` supplies the already-expanded base
/// width so the D-162 spacing gate passes. A 10mm square at the 0.4mm line
/// width fits 3 walls, so the emitted loop count equals the seeded
/// `wall_loops`.
///
/// The wall-speed keys are declared in the manifest but the module no longer
/// reads them: they drive the host `FeedrateConfig` directly and classic paths
/// carry the neutral speed factor (wayfinder ticket 134). The observed factors
/// therefore prove the module does not re-scale the host's speed decision.
fn observed_seeded_defaults() -> (usize, f32, f32) {
    // Bound-view baseline (packet 06 5c-prime): contract-required `require_*`
    // reads need the full classic surface; `wall_loops` is seeded here at the
    // manifest default the host injects.
    let config = crate::common::classic_perimeters_baseline()
        .float("line_width", 0.4)
        .int(
            "wall_loops",
            manifest_default(CLASSIC_MANIFEST, "wall_loops") as i64,
        )
        .build();
    let module = ClassicPerimeters::from_config(&config).expect("from_config should succeed");
    let region = square_region(0.2);
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(
            0,
            &[region],
            &PaintRegionLayerView::new(0),
            &mut output,
            &config,
        )
        .expect("run_perimeters with the seeded config should succeed");

    let walls = output.wall_loops();
    let outer = walls
        .iter()
        .find(|w| w.perimeter_index == 0)
        .expect("an outer wall (perimeter_index 0) should be emitted");
    let inner = walls
        .iter()
        .find(|w| w.perimeter_index >= 1)
        .expect("an inner wall (perimeter_index >= 1) should be emitted");
    (
        walls.len(),
        outer.path.speed_factor,
        inner.path.speed_factor,
    )
}

fn assert_reconciled(manifest: &str, wall_loops: usize, outer_factor: f32, inner_factor: f32) {
    assert_eq!(
        wall_loops as f64,
        manifest_default(manifest, "wall_loops"),
        "wall_loops code fallback must equal the manifest default"
    );
    // The speed keys are host-owned: the manifest declares them for the config
    // surface, but the module must not turn the host's absolute speed into a
    // factor again (wayfinder ticket 134).
    assert_eq!(
        outer_factor, 1.0,
        "outer_wall_speed is host-owned; the module must carry the neutral factor"
    );
    assert_eq!(
        inner_factor, 1.0,
        "inner_wall_speed is host-owned; the module must carry the neutral factor"
    );
}

#[test]
fn classic_perimeters_defaults_match_manifest() {
    let (wall_loops, outer_factor, inner_factor) = observed_seeded_defaults();
    assert_reconciled(CLASSIC_MANIFEST, wall_loops, outer_factor, inner_factor);
}

/// The converse half of the behavioral guard: with a required key absent from
/// an otherwise-complete bound view, `from_config` must abort naming the key
/// rather than substitute a literal. This is what makes the reconcile
/// non-vacuous after the fail-closed migration — divergence between the
/// manifest default and behavior is impossible because there is no fallback.
#[test]
fn classic_perimeters_absent_required_key_is_a_config_defect() {
    let config = crate::common::classic_perimeters_baseline()
        .float("line_width", 0.4)
        .build();
    let error = match ClassicPerimeters::from_config(&config) {
        Ok(_) => panic!("an absent required key must abort, not fall back to a literal"),
        Err(error) => error,
    };
    assert!(
        error.message.contains("wall_loops"),
        "the abort must name the missing key, got: {error:?}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// Exhaustive manifest-key reconcile (D-160 follow-through)
// ═══════════════════════════════════════════════════════════════════════════

const ARACHNE_MANIFEST: &str =
    include_str!("../../../../modules/core-modules/arachne-perimeters/arachne-perimeters.toml");

/// The module's code fallback for one manifest key, expressed in the
/// MANIFEST's own domain (so `Float(4000.0)` for a `unit = "units"` key whose
/// code fallback is `0.4mm`). Each table entry cites the read site it was
/// transcribed from; auditing that citation is what keeps this table honest
/// until the by-construction DEFAULTS refactor lands.
enum CodeFallback {
    Float(f64),
    FloatOrPercent {
        value: f64,
        is_percent: bool,
    },
    Int(i64),
    Bool(bool),
    Str(&'static str),
    /// Declared in the manifest (schema/UI surface) but never read by the
    /// module's code — there is no code fallback to reconcile. Presence-only.
    Unread,
    /// Host-owned `HOST_RUNTIME_KEYS` key co-declared without a manifest
    /// default (S9); the read falls back to the host default at the consumer.
    HostOwned,
}
use CodeFallback::*;

/// Transcribed from `classic-perimeters/src/lib.rs` — `from_config` and
/// the R2 per-invocation block at the top of `run_perimeters`.
const CLASSIC_FALLBACKS: &[(&str, CodeFallback)] = &[
    // Slicing-time contour simplification (t81 port): the module requires the
    // key, and the manifest declares the canonical 0.01 mm default.
    ("resolution", Float(0.01)),
    ("wall_loops", Int(2)), // from_config `_ => 2` (Orca default; user ruling, ticket 102)
    ("extra_perimeters", Int(0)), // unwrap_or(0)
    ("extra_perimeters_on_overhangs", Bool(false)),
    // The two safety conjuncts of the `alternate_extra_wall` gate in
    // `run_perimeters`. Registered here so the reads are live rather than
    // dropped by `ConfigView::from_declared`; both mirror the arachne module's
    // own registration and read-site fallbacks.
    // Host-owned co-declared keys without a module default (S9). The
    // overhang fan keys are declared for the cooling surface but read by the
    // host; `overhang_flow_ratio` / `set_other_flow_ratios` are host flow-ratio
    // keys declared by packet 33; `top_shell_layers` / `top_surface_expansion`
    // are host typed/extension keys declared for the P94 read gate.
    ("enable_overhang_bridge_fan", Unread),
    ("overhang_fan_threshold", Unread),
    ("overhang_flow_ratio", HostOwned),
    ("set_other_flow_ratios", HostOwned),
    ("top_shell_layers", HostOwned),
    ("top_surface_expansion", HostOwned),
    ("spiral_mode", HostOwned), // host key (S9): no manifest default; get_bool(..).unwrap_or(false)
    ("enable_arc_fitting", HostOwned), // host key (S9): no manifest default; get_bool(..).unwrap_or(false)
    ("sparse_infill_density", Float(20.0)), // get_float(..).unwrap_or(20.0)
    // Packet 185 (AC-5): the defaults moved to the canonical auto-0 sentinel.
    // `legacy_line_width` (run_perimeters) routes an absent/zero `line_width`
    // through `resolve_role_width`, which resolves to `1.125 * nozzle_diameter`.
    ("line_width", Float(0.0)),
    // Packet 185: `float_or_percent` resolved via `get_abs_value` against
    // `nozzle_diameter`; absent/zero is the auto sentinel (`0`).
    ("outer_wall_line_width", Float(0.0)),
    ("inner_wall_line_width", Float(0.0)),
    // Packet 185: `float_or_percent`; zero falls back to the resolved role
    // width — the empty-config fallback value is the auto sentinel `0`.
    (
        "initial_layer_line_width",
        FloatOrPercent {
            value: 0.0,
            is_percent: false,
        },
    ),
    ("bridge_line_width", Float(0.0)),
    // Packet 185: `percent` keys. The manifest default (canonical 15%/25%,
    // PrintConfig.cpp) is effective on live slices through schema-default
    // injection (185 AC-6, `crates/slicer-scheduler/src/config_resolution.rs`).
    // The direct-invocation code fallback (`get_abs_value(..).unwrap_or(0.0)`)
    // is exercised only by tests that bypass the scheduler, so the manifest
    // value is the reconciled behavior.
    ("infill_wall_overlap", Str("15%")),
    ("top_bottom_infill_wall_overlap", Str("25%")),
    ("precise_outer_wall", Bool(false)),
    ("wall_sequence", Str("InnerOuter")),
    ("detect_thin_wall", Bool(false)), // ticket 100: Orca coBool = 0
    ("seam_candidate_angle_threshold_deg", Float(30.0)),
    // Host-owned speed keys: the module no longer reads them (wayfinder ticket
    // 134); the emitter resolves the absolute feedrate from FeedrateConfig.
    ("gap_infill_speed", Unread),
    ("filter_out_gap_fill", Float(0.5)),
    ("gap_fill_medial_axis_on_painted", Bool(false)),
    ("slice_has_paint", Bool(false)),
    ("outer_wall_speed", Unread),
    ("inner_wall_speed", Unread),
    ("perimeter_arc_tolerance", Float(0.0125)),
    ("only_one_wall_top", Bool(false)),
    ("only_one_wall_first_layer", Bool(false)),
    // PnP's name for canonical `raft_layers`; the first PRINTED layer.
    ("support_raft_layers", Int(0)), // get_int(..).unwrap_or(0)
    ("smaller_perimeter_line_width", Float(0.25)),
    ("small_perimeter_threshold", Float(0.0)),
    ("narrow_loop_length_threshold_mm", Float(10.0)),
    ("detect_overhang_wall", Unread), // declared; classic never reads it
    ("overhang_reverse", Unread),
    ("overhang_reverse_internal_only", Unread),
    // t20 consume-only-when-read gate: run_perimeters reads the same
    // liveness predicate as overhang-classifier-default through
    // slicer_sdk::config_predicates. The producer-side helper reports
    // inactive when a key is missing, so the composite code fallback is
    // "(true, all bands 0) => inactive"; the manifest defaults below are
    // the per-key values that compose it.
    ("enable_overhang_speed", Bool(true)),
    ("overhang_1_4_speed", Float(0.0)),
    ("overhang_2_4_speed", Float(0.0)),
    ("overhang_3_4_speed", Float(0.0)),
    ("overhang_4_4_speed", Float(0.0)),
    ("min_width_top_surface", Str("0.0")),
    ("alternate_extra_wall", Unread),
    ("bridge_flow", Float(1.0)),
    ("thick_bridges", Bool(false)),
    // Derived: nozzle_diameter falls back to 0.4 mm (the canonical machine
    // default) when `line_width` is absent or zero; manifest default 0.4.
    ("nozzle_diameter", Float(0.4)),
    ("layer_height", Float(0.2)),
];

/// Transcribed from `arachne-perimeters/src/lib.rs::arachne_params_from_config`
/// and `run_perimeters`. Fallbacks routed through `ArachneParams::default()`
/// (mm domain) are stated here in the manifest's domain — e.g.
/// `wall_transition_filter_deviation` is read via
/// `units_to_mm(v).unwrap_or(defaults.transition_filter_dist = 0.1mm)`, so its
/// `unit = "units"` manifest default must be `mm_to_units(0.1) = 1000`.
const ARACHNE_FALLBACKS: &[(&str, CodeFallback)] = &[
    // Slicing-time contour simplification (t81 port): the module requires the
    // key, and the manifest declares the canonical 0.01 mm default.
    ("resolution", Float(0.01)),
    ("layer_height", Float(0.2)),
    ("nozzle_diameter", Float(0.4)),
    // percent key resolved via get_abs_value against nozzle_diameter; code
    // fallback defaults.min_feature_size = 0.1mm = 25% of the 0.4mm nozzle.
    ("min_feature_size", Str("25%")),
    // percent; code fallback defaults.min_bead_width = 0.34mm = 85% of nozzle.
    ("min_bead_width", Str("85%")),
    ("wall_transition_filter_deviation", Float(1000.0)), // units; defaults.transition_filter_dist 0.1mm
    // percent; code fallback defaults.wall_transition_length = 0.4mm = 100% of nozzle.
    ("wall_transition_length", Str("100%")),
    // degrees in the manifest; the read maps .to_radians() and its fallback is
    // defaults.wall_transition_angle = 10deg-as-radians.
    ("wall_transition_angle", Float(10.0)),
    ("wall_distribution_count", Int(1)), // defaults.distribution_count
    ("min_length_factor", Float(0.5)),
    ("initial_layer_min_bead_width", Float(3400.0)), // units; defaults 0.34mm
    ("outer_wall_offset", Float(0.0)),               // units; defaults 0.0
    ("min_central_distance", Float(0.0)),            // units; defaults 0.0
    ("min_width", Float(4000.0)),                    // units; defaults 0.4mm
    // 0 is the "auto: 2 * wall_loops" sentinel; an absent key takes the same
    // branch, so 0 IS the code fallback.
    ("max_bead_count", Int(0)),
    ("wall_loops", Int(2)),
    ("extra_perimeters", Int(0)), // get_int(..).unwrap_or(0).max(0)
    ("wall_direction", Str("counter_clockwise")),
    // Packet 185: `inner_wall_line_width` resolved via `get_abs_value` against
    // `nozzle_diameter`; absent/zero is the auto sentinel (`0`).
    ("inner_wall_line_width", Float(0.0)),
    ("detect_thin_wall", Bool(false)), // defaults.print_thin_walls
    // D-160 Bug A: bead_width_0, plain mm; fallback
    // defaults.preferred_bead_width_outer = 0.4mm.
    // Packet 185 (AC-5): defaults moved to the canonical auto-0 sentinel;
    // absent/zero resolves through `resolve_role_width` to
    // `1.125 * nozzle_diameter`.
    ("outer_wall_line_width", Float(0.0)),
    // Packet 185: absent `line_width` is the auto-0 sentinel (resolve_role_width
    // falls back to 1.125 × nozzle). Pre-185 the code fallback was
    // `defaults.optimal_width` (0.4 mm), diverging from classic on the
    // absent-key path — corrected 2026-08-03.
    ("line_width", Float(0.0)),
    // Packet 185: `float_or_percent` keys; zero falls back to the resolved role width —
    // the empty-config fallback value is the auto sentinel `0`.
    (
        "initial_layer_line_width",
        FloatOrPercent {
            value: 0.0,
            is_percent: false,
        },
    ),
    ("bridge_line_width", Float(0.0)),
    ("precise_outer_wall", Bool(false)),
    ("wall_sequence", Str("InnerOuter")),
    ("seam_candidate_angle_threshold_deg", Float(30.0)),
    ("detect_overhang_wall", Bool(true)),
    ("overhang_reverse", Bool(false)),
    ("overhang_reverse_internal_only", Bool(false)),
    // `overhang_reverse_threshold` was removed from the manifest and the read
    // by wayfinder ticket 185 (declaration-only key); ticket 186 owns
    // re-adding it together with canonical `detect_steep_overhang`.
    // t20 consume-only-when-read gate: run_perimeters reads the same
    // liveness predicate as overhang-classifier-default through
    // slicer_sdk::config_predicates. The producer-side helper reports
    // inactive when a key is missing, so the composite code fallback is
    // "(true, all bands 0) => inactive"; the manifest defaults below are
    // the per-key values that compose it.
    ("enable_overhang_speed", Bool(true)),
    ("overhang_1_4_speed", Float(0.0)),
    ("overhang_2_4_speed", Float(0.0)),
    ("overhang_3_4_speed", Float(0.0)),
    ("overhang_4_4_speed", Float(0.0)),
    ("extra_perimeters_on_overhangs", Unread), // declared; arachne never reads it
    // float_or_percent; code fallback is 0.0 = "filter disabled"
    // (get_abs_value(..).unwrap_or(0.0)). Upstream's default is 300%, but the
    // manifest states the CODE fallback because manifest defaults are never
    // injected; this row was a "300%" lie until the exhaustive guard landed.
    ("min_width_top_surface", Str("0.0")),
    ("alternate_extra_wall", Bool(false)),
    ("bridge_flow", Float(1.0)),
    ("thick_bridges", Bool(false)),
    // Host-owned co-declared keys without a module default (S9). The
    // overhang fan keys are declared for the cooling surface but read by the
    // host; `overhang_flow_ratio` / `set_other_flow_ratios` are host flow-ratio
    // keys declared by packet 33; `top_shell_layers` / `top_surface_expansion`
    // are host typed/extension keys declared for the P94 read gate.
    ("enable_overhang_bridge_fan", Unread),
    ("overhang_fan_threshold", Unread),
    ("overhang_flow_ratio", HostOwned),
    ("set_other_flow_ratios", HostOwned),
    ("top_shell_layers", HostOwned),
    ("top_surface_expansion", HostOwned),
    ("spiral_mode", HostOwned), // host key (S9): no manifest default; get_bool(..).unwrap_or(false)
    ("enable_arc_fitting", HostOwned), // host key (S9): no manifest default; get_bool(..).unwrap_or(false)
    ("sparse_infill_density", Float(20.0)),
    ("only_one_wall_top", Bool(false)),
    ("only_one_wall_first_layer", Bool(false)),
    // PnP's name for canonical `raft_layers`; the first PRINTED layer.
    ("support_raft_layers", Int(0)), // get_int(..).unwrap_or(0)
    // mm; squared at the read site; fallback defaults.smallest_line_segment_squared
    // = 0.0025 mm^2 = (0.05mm)^2. Was a 0.5 (10x) lie until this guard landed.
    ("wall_maximum_resolution", Float(0.05)),
    // mm; squared at the read site; fallback defaults.allowed_error_distance_squared
    // = 0.000025 mm^2 = (0.005mm)^2. Was a 0.025 (5x) lie until this guard landed.
    ("wall_maximum_deviation", Float(0.005)),
];

fn schema_table(manifest: &str) -> toml::value::Table {
    let parsed: toml::Value = toml::from_str(manifest).expect("manifest parses as TOML");
    parsed["config"]["schema"]
        .as_table()
        .expect("[config.schema] is a table")
        .clone()
}

fn assert_exhaustive_reconcile(module: &str, manifest: &str, table: &[(&str, CodeFallback)]) {
    let schema = schema_table(manifest);

    // Set equality, both directions: no manifest key may be unclassified, and
    // no table row may outlive its manifest key.
    let manifest_keys: std::collections::BTreeSet<&str> =
        schema.keys().map(String::as_str).collect();
    let table_keys: std::collections::BTreeSet<&str> = table.iter().map(|(k, _)| *k).collect();
    let unclassified: Vec<&&str> = manifest_keys.difference(&table_keys).collect();
    assert!(
        unclassified.is_empty(),
        "{module}: manifest keys with no code-fallback classification (add them \
         to the table with their read-site fallback, or `Unread` if the module \
         never reads them): {unclassified:?}"
    );
    let stale: Vec<&&str> = table_keys.difference(&manifest_keys).collect();
    assert!(
        stale.is_empty(),
        "{module}: table rows whose manifest key no longer exists: {stale:?}"
    );
    assert_eq!(
        table.len(),
        table_keys.len(),
        "{module}: duplicate table rows"
    );

    // Value equality per key.
    for (key, expected) in table {
        let field = &schema[*key];
        let default = field.get("default");
        match expected {
            Float(v) => {
                let got = default
                    .and_then(|value| {
                        value
                            .as_float()
                            .or_else(|| value.as_integer().map(|i| i as f64))
                    })
                    .unwrap_or_else(|| panic!("{module}: `{key}` default is not numeric"));
                assert!(
                    (got - v).abs() < 1e-9,
                    "{module}: `{key}` manifest default {got} != code fallback {v}"
                );
            }
            FloatOrPercent { value, is_percent } => {
                assert!(
                    !is_percent,
                    "{module}: `{key}` expected an absolute default"
                );
                let got = default
                    .and_then(|value| {
                        value
                            .as_float()
                            .or_else(|| value.as_integer().map(|i| i as f64))
                    })
                    .unwrap_or_else(|| panic!("{module}: `{key}` default is not numeric"));
                assert!(
                    (got - value).abs() < 1e-9,
                    "{module}: `{key}` manifest default {got} != code fallback {value}"
                );
            }
            Int(v) => assert_eq!(
                default.and_then(toml::Value::as_integer),
                Some(*v),
                "{module}: `{key}` manifest default != code fallback {v}"
            ),
            Bool(v) => assert_eq!(
                default.and_then(toml::Value::as_bool),
                Some(*v),
                "{module}: `{key}` manifest default != code fallback {v}"
            ),
            Str(v) => assert_eq!(
                default.and_then(toml::Value::as_str),
                Some(*v),
                "{module}: `{key}` manifest default != code fallback {v:?}"
            ),
            Unread => {} // presence already proven by set-equality above
            HostOwned => assert!(
                default.is_none(),
                "{module}: host-owned key `{key}` must carry no module default (S9)"
            ),
        }
    }
}

#[test]
fn classic_manifest_defaults_are_the_code_fallbacks() {
    assert_exhaustive_reconcile("classic-perimeters", CLASSIC_MANIFEST, CLASSIC_FALLBACKS);
}

#[test]
fn arachne_manifest_defaults_are_the_code_fallbacks() {
    assert_exhaustive_reconcile("arachne-perimeters", ARACHNE_MANIFEST, ARACHNE_FALLBACKS);
}
