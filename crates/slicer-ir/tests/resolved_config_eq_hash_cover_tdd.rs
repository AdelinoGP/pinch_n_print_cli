//! TDD tests for packet 18 step 1 (BUG-02): `ResolvedConfig`'s `PartialEq` /
//! `Eq` / `Hash` and the declared-field roster `ResolvedConfig::FIELD_NAMES`
//! are generated from the single `declare_resolved_config!` declaration list,
//! so no declared field can be omitted from config identity.
//!
//! The roster test iterates `ResolvedConfig::FIELD_NAMES` — the generated
//! roster, never a hand-maintained list — so a newly declared field that is
//! missing from `==`, from `Hash`, or from this file's `mutate` table fails
//! here instead of drifting silently (docs/22_test_quality.md §2.4).

use std::collections::{HashMap, HashSet};

use slicer_ir::{
    ConfigId, ConfigValue, InfillType, RegionMapIR, ResolvedConfig, SupportType, WallGenerator,
};

/// Test-local mutation oracle: change exactly one declared field of `cfg`.
///
/// Returns `false` when `field` names no declaration this file knows how to
/// mutate — the roster test asserts `true` for every `FIELD_NAMES` entry, so a
/// newly declared field without a `mutate` arm fails the test rather than
/// passing silently. CLI-bound fields are mutated through
/// `ResolvedConfig::apply_cli_key` (the production write path); the four
/// non-CLI declarations and `extensions` are mutated by direct assignment.
///
/// `support_enabled` is the one declaration whose CLI key (`enable_support`)
/// differs from its field ident; the roster carries the ident.
fn mutate(cfg: &mut ResolvedConfig, field: &str) -> bool {
    // Non-CLI declarations: direct field assignment, each flipping to a value
    // that differs from the current one so a default change cannot turn the
    // mutation into a no-op.
    match field {
        "wall_generator" => {
            cfg.wall_generator = match cfg.wall_generator {
                WallGenerator::Classic => WallGenerator::Arachne,
                WallGenerator::Arachne => WallGenerator::Classic,
            };
            return true;
        }
        "infill_type" => {
            cfg.infill_type = if cfg.infill_type == InfillType::Grid {
                InfillType::Gyroid
            } else {
                InfillType::Grid
            };
            return true;
        }
        "support_type" => {
            cfg.support_type = if cfg.support_type == SupportType::NormalAuto {
                SupportType::TreeAuto
            } else {
                SupportType::NormalAuto
            };
            return true;
        }
        "flat_bridge_closing_join" => {
            cfg.flat_bridge_closing_join = if cfg.flat_bridge_closing_join == "miter" {
                "round".to_string()
            } else {
                "miter".to_string()
            };
            return true;
        }
        "extensions" => {
            cfg.extensions
                .insert("mutate_probe".to_string(), ConfigValue::Int(1));
            return true;
        }
        _ => {}
    }

    // CLI-bound declarations: the CLI key equals the field ident except for
    // `support_enabled` (`enable_support`).
    let key = if field == "support_enabled" {
        "enable_support"
    } else {
        field
    };

    let value: ConfigValue = match field {
        // f64 / f32 scalar floats (extract_f64, extract_float,
        // extract_percent_float, extract_float_or_first): 123.5 differs from
        // every default in this group.
        "layer_height"
        | "line_width"
        | "initial_layer_print_height"
        | "filament_density"
        | "filament_diameter"
        | "outer_wall_speed"
        | "inner_wall_speed"
        | "arachne_min_feature_size"
        | "sparse_infill_density"
        | "infill_direction"
        | "minimum_sparse_infill_area"
        | "sparse_infill_speed"
        | "solid_infill_speed"
        | "gcode_resolution"
        | "infill_resolution"
        | "infill_overlap"
        | "support_resolution"
        | "min_segment_length"
        | "perimeter_arc_tolerance"
        | "slice_closing_radius"
        | "support_threshold_angle"
        | "support_layer_height_mm"
        | "support_expansion"
        | "support_top_z_distance"
        | "support_bottom_z_distance"
        | "support_object_first_layer_gap"
        | "nonplanar_max_angle_deg"
        | "nonplanar_amplitude"
        | "smoothificator_target_height"
        | "printable_height"
        | "retract_length"
        | "pressure_advance"
        | "filament_flush_volumetric_speed"
        | "mmu_segmented_region_max_width"
        | "mmu_segmented_region_interlocking_depth" => ConfigValue::Float(123.5),
        // u32 fields (extract_int_as_u32, extract_u32_or_first): 7 differs
        // from every default in this group.
        "wall_loops"
        | "top_shell_layers"
        | "bottom_shell_layers"
        | "gcode_xy_decimals"
        | "enforce_support_layers"
        | "nonplanar_shell_count"
        | "filament_flush_temp" => ConfigValue::Int(7),
        // bool fields: the negation of each field's default
        // (`support_remove_small_overhang` is the one that defaults to true).
        "support_enabled"
        | "disable_m73"
        | "bridge_no_support"
        | "support_critical_regions_only"
        | "manual_filament_change"
        | "enable_prime_tower"
        | "interlocking_beam"
        | "silent_mode"
        | "enable_pressure_advance"
        | "smoothificator_adaptive" => ConfigValue::Bool(true),
        "support_remove_small_overhang" => ConfigValue::Bool(false),
        // String holders (extract_string): all default to "rectilinear-infill".
        "top_fill_holder" | "bottom_fill_holder" | "bridge_fill_holder" | "sparse_fill_holder" => {
            ConfigValue::String("mutated-holder".to_string())
        }
        // ResolvedFloatOrPercent fields (extract_float_or_percent).
        "initial_layer_line_width" | "support_threshold_overlap" | "support_line_width" => {
            ConfigValue::FloatOrPercent {
                value: 77.0,
                is_percent: true,
            }
        }
        // Vec<String> (extract_string_list): the default is empty.
        "fill_authored_coloring" => {
            ConfigValue::List(vec![ConfigValue::String("claim:mutated".to_string())])
        }
        // Vec<f64> (extract_float_list): the default is the eight-element bed.
        "printable_area" => {
            ConfigValue::List(vec![ConfigValue::Float(1.0), ConfigValue::Float(2.0)])
        }
        // Option<MachineLimitPair> (extract_machine_limit_pair): default None.
        "machine_max_acceleration_extruding"
        | "machine_max_acceleration_travel"
        | "machine_max_speed_x"
        | "machine_max_speed_y"
        | "machine_max_speed_z"
        | "machine_max_speed_e"
        | "machine_max_jerk_x"
        | "machine_max_jerk_y"
        | "machine_max_jerk_z"
        | "machine_max_jerk_e" => {
            ConfigValue::List(vec![ConfigValue::Float(9.0), ConfigValue::Float(5.0)])
        }
        // Option<f32> printer timing/cost keys (extract_float_or_first):
        // default None, so 123.5 differs from every default in this group.
        "machine_load_filament_time"
        | "machine_unload_filament_time"
        | "machine_tool_change_time"
        | "time_cost" => ConfigValue::Float(123.5),
        // No arm: the roster test fails on this field until the table is
        // extended, which is the intended fail-closed behaviour.
        _ => return false,
    };

    matches!(cfg.apply_cli_key(key, &value), Ok(true))
}

/// Deterministic within-run hash observation (mirrors
/// `property_oracles::hash_of`): equal configs must hash equal; unequal
/// configs are never required to hash differently.
fn hash_of(rc: &ResolvedConfig) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    rc.hash(&mut h);
    h.finish()
}

#[test]
fn resolved_config_field_roster_participates_in_equality_and_hash() {
    let roster = ResolvedConfig::FIELD_NAMES;

    // The roster is duplicate-free ...
    let mut seen = HashSet::new();
    for &name in roster {
        assert!(seen.insert(name), "duplicate FIELD_NAMES entry: {name}");
    }
    // ... and names the fields the hand-written impls used to omit, plus the
    // extensions bucket.
    for required in [
        "minimum_sparse_infill_area",
        "disable_m73",
        "printable_height",
        "extensions",
    ] {
        assert!(
            roster.contains(&required),
            "FIELD_NAMES is missing declared field {required:?}"
        );
    }

    // Reverse direction, from a production-derived authority rather than a
    // hand-maintained list (docs/22_test_quality.md §2.4): the `Serialize`
    // derive emits one key per struct field from the macro's `fields`
    // accumulator, while `FIELD_NAMES` comes from the separate `roster`
    // accumulator. The two sets must be equal, so a declaration whose roster
    // append was dropped while its struct field survived fails here instead
    // of staying invisible to the forward iteration below.
    let serialized = serde_json::to_value(ResolvedConfig::default())
        .expect("ResolvedConfig::default() must serialize");
    let serialized_keys: HashSet<&str> = serialized
        .as_object()
        .expect("ResolvedConfig serializes as a JSON object")
        .keys()
        .map(|k| k.as_str())
        .collect();
    let roster_set: HashSet<&str> = roster.iter().copied().collect();
    assert_eq!(
        serialized_keys, roster_set,
        "FIELD_NAMES must name every declared field plus extensions, exactly the serialized field set"
    );

    let default = ResolvedConfig::default();
    for &name in roster {
        let mut mutated = default.clone();
        assert!(
            mutate(&mut mutated, name),
            "mutate() has no arm for roster field {name:?} — extend the table when declaring a field"
        );
        assert_ne!(
            mutated, default,
            "mutating {name:?} left the config == default: {name:?} is missing from PartialEq"
        );
        // The interner dedupes by ==, so a field missing from the identity
        // collides with the seeded default at ConfigId(0).
        let mut map = RegionMapIR::default();
        let default_id = map.intern_config(default.clone());
        let mutated_id = map.intern_config(mutated.clone());
        assert_eq!(
            default_id,
            ConfigId(0),
            "the seeded default must intern at ConfigId(0)"
        );
        assert_ne!(
            mutated_id, default_id,
            "mutating {name:?} interned at the default's ConfigId: {name:?} is missing from the config identity"
        );
        // The generated Hash impl must agree with == on this pair: two unequal
        // configs coexist as distinct HashMap keys and each reads back its own
        // value. This executes the generated `config_hash` for the mutated
        // field; an eq/hash disagreement in the equal direction would make the
        // `get` miss.
        let mut by_config: HashMap<ResolvedConfig, &str> = HashMap::new();
        by_config.insert(default.clone(), "default");
        by_config.insert(mutated.clone(), "mutated");
        assert_eq!(
            by_config.len(),
            2,
            "hash/eq disagreement for field {name:?}"
        );
        assert_eq!(by_config.get(&default), Some(&"default"));
        assert_eq!(by_config.get(&mutated), Some(&"mutated"));
    }
}

#[test]
fn previously_omitted_field_participates_in_equality_and_interning() {
    let default = ResolvedConfig::default();

    let mut sparse = default.clone();
    sparse.minimum_sparse_infill_area = 7.5;
    let mut m73 = default.clone();
    m73.disable_m73 = true;
    let mut height = default.clone();
    height.printable_height = 300.0;

    for (name, cfg) in [
        ("minimum_sparse_infill_area", &sparse),
        ("disable_m73", &m73),
        ("printable_height", &height),
    ] {
        assert_ne!(
            *cfg, default,
            "{name} must participate in PartialEq (it was omitted from the hand-written impl)"
        );
    }

    let mut map = RegionMapIR::default();
    let default_id = map.intern_config(default.clone());
    assert_eq!(default_id, ConfigId(0));
    let sparse_id = map.intern_config(sparse);
    let m73_id = map.intern_config(m73);
    let height_id = map.intern_config(height);

    assert_ne!(sparse_id, default_id);
    assert_ne!(m73_id, default_id);
    assert_ne!(height_id, default_id);
    assert_ne!(sparse_id, m73_id);
    assert_ne!(sparse_id, height_id);
    assert_ne!(m73_id, height_id);
}

#[test]
fn equal_configs_intern_once_and_extensions_still_participate() {
    // One key per type family, including the -0.0 and NaN bit-pattern
    // witnesses: a value-based float equality would call the NaN pair unequal
    // (over-separation, and a violation of Eq reflexivity), so the equal
    // assertion below is falsifiable rather than decorative.
    let keys: [(&str, ConfigValue); 12] = [
        ("layer_height", ConfigValue::Float(0.35)),
        ("outer_wall_speed", ConfigValue::Float(-0.0)),
        ("minimum_sparse_infill_area", ConfigValue::Float(f64::NAN)),
        ("printable_height", ConfigValue::Float(300.0)),
        ("wall_loops", ConfigValue::Int(5)),
        ("disable_m73", ConfigValue::Bool(true)),
        (
            "top_fill_holder",
            ConfigValue::String("mutated-holder".to_string()),
        ),
        (
            "support_threshold_overlap",
            ConfigValue::FloatOrPercent {
                value: 12.5,
                is_percent: false,
            },
        ),
        (
            "machine_max_jerk_x",
            ConfigValue::List(vec![ConfigValue::Float(9.0), ConfigValue::Float(5.0)]),
        ),
        ("filament_density", ConfigValue::Float(1.24)),
        (
            "fill_authored_coloring",
            ConfigValue::List(vec![ConfigValue::String("claim:x".to_string())]),
        ),
        (
            "printable_area",
            ConfigValue::List(vec![
                ConfigValue::Float(0.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(100.0),
                ConfigValue::Float(0.0),
            ]),
        ),
    ];

    let default = ResolvedConfig::default();
    let mut forward = default.clone();
    for (key, value) in &keys {
        assert!(
            matches!(forward.apply_cli_key(key, value), Ok(true)),
            "key {key} must bind to a declared field"
        );
    }
    let mut reverse = default.clone();
    for (key, value) in keys.iter().rev() {
        assert!(
            matches!(reverse.apply_cli_key(key, value), Ok(true)),
            "key {key} must bind to a declared field"
        );
    }

    // Same representation, built in opposite orders: equal, and — the eq⇒hash
    // implication — hashing equal.
    assert_eq!(
        forward, reverse,
        "independently built equal configs must compare equal"
    );
    assert_eq!(
        hash_of(&forward),
        hash_of(&reverse),
        "equal configs must hash equal"
    );

    let mut map = RegionMapIR::default();
    let id_forward = map.intern_config(forward.clone());
    let id_reverse = map.intern_config(reverse.clone());
    assert_eq!(
        id_forward, id_reverse,
        "equal configs must intern to one ConfigId"
    );
    let id_again = map.intern_config(forward.clone());
    assert_eq!(id_forward, id_again, "re-interning must be idempotent");

    // The extensions bucket stays part of the identity.
    let mut extended = forward.clone();
    extended
        .extensions
        .insert("probe".to_string(), ConfigValue::Int(1));
    assert_ne!(
        extended, forward,
        "an extensions difference must compare unequal"
    );
    let id_extended = map.intern_config(extended);
    assert_ne!(
        id_extended, id_forward,
        "an extensions difference must intern separately"
    );
}
