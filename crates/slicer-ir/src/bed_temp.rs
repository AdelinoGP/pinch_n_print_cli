// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/PrintConfig.hpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Canonical bed-plate type and bed-temperature selection model.
//!
//! Ported from canonical `enum BedType`, `bed_type_to_gcode_string`,
//! `get_bed_temp_key` and `get_bed_temp_1st_layer_key` (`PrintConfig.hpp`),
//! plus the selection rules in `GCode::get_bed_temperature` and
//! `GCode::get_highest_bed_temperature` (`GCode.cpp`). This module is pure: the
//! host emitter, the pre-slice validator and the machine-g-code module all
//! share one mapping table instead of keeping three copies.

/// The six selectable bed plate types (`enum BedType` minus `btDefault`).
///
/// The enum domain mirrors `def->enum_values` in `init_fff_params`
/// (`PrintConfig.cpp`) verbatim; `Default Plate` is deliberately omitted
/// because `get_bed_temp_key` / `get_bed_temp_1st_layer_key` return an empty
/// key for `btDefault`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BedType {
    /// Cool Plate (`btPC`).
    CoolPlate,
    /// Engineering Plate (`btEP`).
    EngineeringPlate,
    /// High Temp Plate (`btPEI`).
    HighTempPlate,
    /// Textured PEI Plate (`btPTE`).
    TexturedPeiPlate,
    /// Textured Cool Plate (`btPCT`).
    TexturedCoolPlate,
    /// Supertack Plate (`btSuperTack`).
    SupertackPlate,
}

impl BedType {
    /// Every selectable plate in canonical enum order.
    pub const ALL: &'static [BedType] = &[
        BedType::CoolPlate,
        BedType::EngineeringPlate,
        BedType::HighTempPlate,
        BedType::TexturedPeiPlate,
        BedType::TexturedCoolPlate,
        BedType::SupertackPlate,
    ];

    /// Canonical `curr_bed_type` enum domain (`def->enum_values` verbatim).
    pub const CONFIG_VALUES: &'static [&'static str] = &[
        "Cool Plate",
        "Engineering Plate",
        "High Temp Plate",
        "Textured PEI Plate",
        "Textured Cool Plate",
        "Supertack Plate",
    ];

    /// Parse a canonical `curr_bed_type` config string.
    #[must_use]
    pub fn parse_config_str(value: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|bed_type| bed_type.as_config_str() == value)
    }

    /// Canonical config-string spelling for this plate.
    #[must_use]
    pub fn as_config_str(&self) -> &'static str {
        match self {
            Self::CoolPlate => "Cool Plate",
            Self::EngineeringPlate => "Engineering Plate",
            Self::HighTempPlate => "High Temp Plate",
            Self::TexturedPeiPlate => "Textured PEI Plate",
            Self::TexturedCoolPlate => "Textured Cool Plate",
            Self::SupertackPlate => "Supertack Plate",
        }
    }

    /// Canonical `bed_type_to_gcode_string` G-code spelling (`PrintConfig.hpp`).
    #[must_use]
    pub fn gcode_string(&self) -> &'static str {
        match self {
            Self::CoolPlate => "cool_plate",
            Self::EngineeringPlate => "eng_plate",
            Self::HighTempPlate => "hot_plate",
            Self::TexturedPeiPlate => "textured_plate",
            Self::TexturedCoolPlate => "textured_cool_plate",
            Self::SupertackPlate => "supertack_plate",
        }
    }

    /// Canonical `get_bed_temp_key` other-layers plate vector key.
    #[must_use]
    pub fn temp_key(&self) -> &'static str {
        match self {
            Self::CoolPlate => "cool_plate_temp",
            Self::EngineeringPlate => "eng_plate_temp",
            Self::HighTempPlate => "hot_plate_temp",
            Self::TexturedPeiPlate => "textured_plate_temp",
            Self::TexturedCoolPlate => "textured_cool_plate_temp",
            Self::SupertackPlate => "supertack_plate_temp",
        }
    }

    /// Canonical `get_bed_temp_1st_layer_key` initial-layer plate vector key.
    #[must_use]
    pub fn initial_layer_temp_key(&self) -> &'static str {
        match self {
            Self::CoolPlate => "cool_plate_temp_initial_layer",
            Self::EngineeringPlate => "eng_plate_temp_initial_layer",
            Self::HighTempPlate => "hot_plate_temp_initial_layer",
            Self::TexturedPeiPlate => "textured_plate_temp_initial_layer",
            Self::TexturedCoolPlate => "textured_cool_plate_temp_initial_layer",
            Self::SupertackPlate => "supertack_plate_temp_initial_layer",
        }
    }
}

/// Canonical `bed_type_to_gcode_string` (`PrintConfig.hpp`).
#[must_use]
pub fn bed_type_to_gcode_string(bed_type: BedType) -> &'static str {
    bed_type.gcode_string()
}

/// The plate's `(other_layers_key, initial_layer_key)` pair, mirroring
/// `get_bed_temp_key` / `get_bed_temp_1st_layer_key` (`PrintConfig.hpp`).
#[must_use]
pub fn bed_temp_keys_for_plate(bed_type: BedType) -> (&'static str, &'static str) {
    (bed_type.temp_key(), bed_type.initial_layer_temp_key())
}

/// Canonical `enum BedTempFormula` selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BedTempFormula {
    /// `btfFirstFilament`: use the first printing extruder's plate entry.
    FirstFilament,
    /// `btfHighestTemp`: maximum over the used filaments (canonical default).
    #[default]
    HighestTemp,
}

impl BedTempFormula {
    /// Canonical `bed_temperature_formula` enum domain (declaration order).
    pub const CONFIG_VALUES: &'static [&'static str] = &["by_first_filament", "by_highest_temp"];

    /// Parse a canonical `bed_temperature_formula` config string.
    #[must_use]
    pub fn parse_config_str(value: &str) -> Option<Self> {
        match value {
            "by_first_filament" => Some(Self::FirstFilament),
            "by_highest_temp" => Some(Self::HighestTemp),
            _ => None,
        }
    }

    /// Canonical config-string spelling for this formula.
    #[must_use]
    pub fn as_config_str(&self) -> &'static str {
        match self {
            Self::FirstFilament => "by_first_filament",
            Self::HighestTemp => "by_highest_temp",
        }
    }
}

/// Canonical bed-temperature selector shared by host emitter, runtime
/// validator and unit tests.
///
/// Mirrors `GCode::get_highest_bed_temperature` (`GCode.cpp`, integer max
/// starting at `0` over the used filaments) and `GCode::get_bed_temperature`
/// (`GCode.cpp`, the first printing extruder's plate entry).
pub fn select_bed_temperature<F>(
    formula: BedTempFormula,
    used_tools: impl IntoIterator<Item = u32>,
    first_extruder_id: u32,
    temp_for_tool: F,
) -> Option<i64>
where
    F: Fn(u32) -> Option<i64>,
{
    match formula {
        BedTempFormula::HighestTemp => used_tools
            .into_iter()
            .filter_map(temp_for_tool)
            .max()
            .or(Some(0)),
        BedTempFormula::FirstFilament => temp_for_tool(first_extruder_id),
    }
}

/// Alias of [`select_bed_temperature`] using the packet's canonical selector
/// name.
pub fn resolve_bed_temperature<F>(
    formula: BedTempFormula,
    used_tools: impl IntoIterator<Item = u32>,
    first_extruder_id: u32,
    temp_for_tool: F,
) -> Option<i64>
where
    F: Fn(u32) -> Option<i64>,
{
    select_bed_temperature(formula, used_tools, first_extruder_id, temp_for_tool)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// AC-2: all six `BedType` variants map bijectively onto their canonical
    /// key pair and G-code string (`PrintConfig.hpp` `get_bed_temp_key`,
    /// `get_bed_temp_1st_layer_key`, `bed_type_to_gcode_string`).
    #[test]
    fn bed_types_map_bijectively_to_canonical_keys_and_gcode_strings() {
        let expected: [(BedType, &str, &str, &str, &str); 6] = [
            (
                BedType::CoolPlate,
                "Cool Plate",
                "cool_plate",
                "cool_plate_temp",
                "cool_plate_temp_initial_layer",
            ),
            (
                BedType::EngineeringPlate,
                "Engineering Plate",
                "eng_plate",
                "eng_plate_temp",
                "eng_plate_temp_initial_layer",
            ),
            (
                BedType::HighTempPlate,
                "High Temp Plate",
                "hot_plate",
                "hot_plate_temp",
                "hot_plate_temp_initial_layer",
            ),
            (
                BedType::TexturedPeiPlate,
                "Textured PEI Plate",
                "textured_plate",
                "textured_plate_temp",
                "textured_plate_temp_initial_layer",
            ),
            (
                BedType::TexturedCoolPlate,
                "Textured Cool Plate",
                "textured_cool_plate",
                "textured_cool_plate_temp",
                "textured_cool_plate_temp_initial_layer",
            ),
            (
                BedType::SupertackPlate,
                "Supertack Plate",
                "supertack_plate",
                "supertack_plate_temp",
                "supertack_plate_temp_initial_layer",
            ),
        ];
        assert_eq!(BedType::ALL.len(), expected.len());
        let mut keys = HashSet::new();
        let mut initial_keys = HashSet::new();
        let mut gcode_strings = HashSet::new();
        for (bed_type, config_str, gcode, temp_key, initial_key) in expected {
            assert_eq!(bed_type.as_config_str(), config_str);
            assert_eq!(BedType::parse_config_str(config_str), Some(bed_type));
            assert_eq!(bed_type.gcode_string(), gcode);
            assert_eq!(bed_type_to_gcode_string(bed_type), gcode);
            assert_eq!(bed_type.temp_key(), temp_key);
            assert_eq!(bed_type.initial_layer_temp_key(), initial_key);
            assert_eq!(bed_temp_keys_for_plate(bed_type), (temp_key, initial_key));
            assert_eq!(bed_temp_keys_for_plate(bed_type).0, temp_key);
            keys.insert(temp_key);
            initial_keys.insert(initial_key);
            gcode_strings.insert(gcode);
        }
        assert_eq!(keys.len(), 6, "temp keys must be bijective");
        assert_eq!(
            initial_keys.len(),
            6,
            "initial-layer keys must be bijective"
        );
        assert_eq!(gcode_strings.len(), 6, "G-code strings must be bijective");
        assert_eq!(BedType::CONFIG_VALUES.len(), 6);
        for (variant, value) in BedType::ALL.iter().zip(BedType::CONFIG_VALUES) {
            assert_eq!(variant.as_config_str(), *value);
        }
        assert_eq!(BedType::parse_config_str("Default Plate"), None);
    }

    /// AC-2: formula domain mirrors canonical `s_keys_map_BedTempFormula`.
    #[test]
    fn bed_temp_formula_domain_round_trips() {
        assert_eq!(
            BedTempFormula::CONFIG_VALUES,
            &["by_first_filament", "by_highest_temp"]
        );
        for formula in [BedTempFormula::FirstFilament, BedTempFormula::HighestTemp] {
            assert_eq!(
                BedTempFormula::parse_config_str(formula.as_config_str()),
                Some(formula)
            );
        }
        assert_eq!(BedTempFormula::parse_config_str("average"), None);
        assert_eq!(BedTempFormula::default(), BedTempFormula::HighestTemp);
    }

    /// AC-2: `HighestTemp` takes the integer max over used tools and yields
    /// `0` for an empty set (canonical `int bed_temp = 0;`); `FirstFilament`
    /// reads the first printing extruder; unused tool slots are ignored.
    #[test]
    fn select_bed_temperature_matches_canonical_selection() {
        let temps = |tool: u32| match tool {
            0 => Some(55),
            1 => Some(75),
            2 => Some(100),
            _ => None,
        };
        assert_eq!(
            select_bed_temperature(BedTempFormula::HighestTemp, [0, 1], 0, temps),
            Some(75),
            "highest temp over used tools 0 and 1; unused tool 2 (100) must be ignored"
        );
        assert_eq!(
            select_bed_temperature(BedTempFormula::FirstFilament, [0, 1], 1, temps),
            Some(75),
            "first-filament formula reads first_extruder_id, not the max"
        );
        assert_eq!(
            select_bed_temperature(BedTempFormula::FirstFilament, [0, 1], 0, temps),
            Some(55)
        );
        assert_eq!(
            select_bed_temperature(BedTempFormula::HighestTemp, [] as [u32; 0], 0, temps),
            Some(0),
            "canonical get_highest_bed_temperature initializes bed_temp to 0"
        );
        assert_eq!(
            select_bed_temperature(BedTempFormula::FirstFilament, [0], 9, temps),
            None,
            "first-filament with a tool that has no plate value yields None"
        );
        assert_eq!(
            resolve_bed_temperature(BedTempFormula::HighestTemp, [0, 1], 0, temps),
            Some(75),
            "resolve_bed_temperature must share select_bed_temperature's answer"
        );
    }
}
