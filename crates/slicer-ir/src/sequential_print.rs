//! Sequential-print (`print_sequence = "by object"`) configuration.
//!
//! Canonical reads `print_sequence` and the four toolhead-clearance keys in one
//! function guarding one mode, `Print::sequential_print_clearance_valid`
//! (`src/libslic3r/Print.cpp`). This port carries the five keys as
//! [`crate::resolved_config::HOST_RUNTIME_KEYS`] rows — `ResolvedConfig`'s
//! Postcard layout is frozen at 3.0.0, so a new typed field is not available —
//! and this module is the typed view of the values the resolver seeds into
//! [`crate::ResolvedConfig::extensions`].
//!
//! `printable_height_mm` is deliberately **not** read from `extensions`: the
//! typed [`crate::ResolvedConfig::printable_height`] field is the value the
//! existing `validate_printable_height` gate uses, and the vertical clearance
//! pass must read the same number.

use std::fmt;

use crate::resolved_config::{variant_name, ResolvedConfig};
use crate::slice_ir::ConfigValue;

/// Canonical `nozzle_height` default in mm (`PrintConfig.cpp` declares
/// `coFloat` with default 2.5).
const DEFAULT_NOZZLE_HEIGHT_MM: f32 = 2.5;
/// Canonical `extruder_clearance_radius` default in mm.
const DEFAULT_EXTRUDER_CLEARANCE_RADIUS_MM: f32 = 40.0;
/// Canonical `extruder_clearance_height_to_rod` default in mm.
const DEFAULT_EXTRUDER_CLEARANCE_HEIGHT_TO_ROD_MM: f32 = 40.0;
/// Canonical `extruder_clearance_height_to_lid` default in mm.
const DEFAULT_EXTRUDER_CLEARANCE_HEIGHT_TO_LID_MM: f32 = 120.0;
/// This port's typed `ResolvedConfig::printable_height` default in mm.
///
/// Canonical defaults to 100; the port's typed field defaults to 250 (a
/// pre-existing deviation recorded as divergence 6 of packet 57) and this
/// value mirrors it so a pre-resolution caller sees the same number a resolved
/// one would.
const DEFAULT_PRINTABLE_HEIGHT_MM: f32 = 250.0;

/// Print order: canonical `print_sequence` (`PrintSequence`).
///
/// Only the two canonical wire spellings are accepted — [`Self::ByLayer`]
/// (`"by layer"`) and [`Self::ByObject`] (`"by object"`). Canonical's reader
/// silently resets a rejected enum value under its forward-compatibility rule;
/// this port rejects the slice instead (packet 57 divergence 8: fail closed).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PrintSequence {
    /// Layer-major printing (`"by layer"`, the default).
    #[default]
    ByLayer,
    /// Object-major printing (`"by object"`); clearance validation only in v1.
    ByObject,
}

impl PrintSequence {
    /// Parse the canonical wire spelling.
    ///
    /// Matches exactly: a trailing space or an underscore spelling is rejected,
    /// not trimmed or normalized, so a source that mis-spells the mode cannot
    /// silently select a different print order.
    pub fn from_wire(raw: &str) -> Result<Self, SequentialPrintConfigError> {
        match raw {
            "by layer" => Ok(Self::ByLayer),
            "by object" => Ok(Self::ByObject),
            other => Err(SequentialPrintConfigError::UnknownPrintSequence {
                value: other.to_string(),
            }),
        }
    }

    /// The canonical wire spelling for this mode.
    #[must_use]
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::ByLayer => "by layer",
            Self::ByObject => "by object",
        }
    }
}

/// Sequential-print clearance configuration resolved for one slice.
///
/// Defaults are the canonical `PrintConfig.cpp` values (and this port's typed
/// `printable_height` default); see [`ResolvedConfig::sequential_print_config`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SequentialPrintConfig {
    /// `print_sequence`: layer-major or object-major.
    pub print_sequence: PrintSequence,
    /// `nozzle_height`: the height below which an object counts as short (mm).
    pub nozzle_height_mm: f32,
    /// `extruder_clearance_radius`: per-hull inflation radius (mm).
    pub extruder_clearance_radius_mm: f32,
    /// `extruder_clearance_height_to_rod`: vertical limit when a later instance
    /// overlaps the current one in Y (mm).
    pub extruder_clearance_height_to_rod_mm: f32,
    /// `extruder_clearance_height_to_lid`: vertical limit when no later instance
    /// overlaps in Y (mm).
    pub extruder_clearance_height_to_lid_mm: f32,
    /// `printable_height`: usable Z, sourced from the typed
    /// [`ResolvedConfig::printable_height`] field (mm).
    pub printable_height_mm: f32,
}

impl Default for SequentialPrintConfig {
    fn default() -> Self {
        Self {
            print_sequence: PrintSequence::ByLayer,
            nozzle_height_mm: DEFAULT_NOZZLE_HEIGHT_MM,
            extruder_clearance_radius_mm: DEFAULT_EXTRUDER_CLEARANCE_RADIUS_MM,
            extruder_clearance_height_to_rod_mm: DEFAULT_EXTRUDER_CLEARANCE_HEIGHT_TO_ROD_MM,
            extruder_clearance_height_to_lid_mm: DEFAULT_EXTRUDER_CLEARANCE_HEIGHT_TO_LID_MM,
            printable_height_mm: DEFAULT_PRINTABLE_HEIGHT_MM,
        }
    }
}

/// Sequential-print configuration errors naming the offending key.
#[derive(Debug, Clone, PartialEq)]
pub enum SequentialPrintConfigError {
    /// A value arrived in the wrong variant.
    TypeMismatch {
        /// The config key.
        key: String,
        /// Expected variant name.
        expected: &'static str,
        /// Supplied variant name.
        actual: String,
    },
    /// `print_sequence` carries a value outside the canonical two-value set.
    UnknownPrintSequence {
        /// The rejected value.
        value: String,
    },
    /// A clearance float is not strictly positive, which canonical's
    /// `Slic3r::validate` rejects even though the `ConfigOptionDef` `min` is 0.
    OutOfRange {
        /// The config key.
        key: String,
        /// The rejected value.
        value: f32,
    },
}

impl fmt::Display for SequentialPrintConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TypeMismatch {
                key,
                expected,
                actual,
            } => write!(f, "config key '{key}': expected {expected}, got {actual}"),
            Self::UnknownPrintSequence { value } => write!(
                f,
                "config key 'print_sequence': unknown value {value:?}; expected \"by layer\" or \
                 \"by object\""
            ),
            Self::OutOfRange { key, value } => write!(
                f,
                "config key '{key}': value {value} must be greater than 0 (canonical \
                 Slic3r::validate rejects <= 0)"
            ),
        }
    }
}

impl std::error::Error for SequentialPrintConfigError {}

impl ResolvedConfig {
    /// Effective sequential-print configuration, read from the
    /// [`ResolvedConfig::extensions`] carrier (packet 57).
    ///
    /// The five keys are [`crate::resolved_config::HOST_RUNTIME_KEYS`] rows, not
    /// `cli` DSL rows, because `RegionMapIR` interns `ResolvedConfig` and a new
    /// typed field would change the Postcard layout (the frozen 3.0.0
    /// constraint). Registry defaults are seeded into `extensions` at
    /// resolution time, so an absent key here means the caller bypassed the
    /// resolver; the defaults still apply.
    ///
    /// `printable_height_mm` reads the typed
    /// [`ResolvedConfig::printable_height`] field, never `extensions`, so the
    /// clearance pass agrees with `validate_printable_height` even when a stale
    /// extension shadow exists.
    ///
    /// # Errors
    ///
    /// A value in the wrong variant ([`SequentialPrintConfigError::TypeMismatch`]),
    /// a `print_sequence` outside the canonical set
    /// ([`SequentialPrintConfigError::UnknownPrintSequence`]), or one of the four
    /// clearance floats at a non-positive value
    /// ([`SequentialPrintConfigError::OutOfRange`]).
    pub fn sequential_print_config(
        &self,
    ) -> Result<SequentialPrintConfig, SequentialPrintConfigError> {
        parse_sequential_print_config(&|key| self.extensions.get(key), self.printable_height)
    }

    /// Build a [`SequentialPrintConfig`] from a pre-resolution config source
    /// map (packet 57).
    ///
    /// Same keys and defaults as [`ResolvedConfig::sequential_print_config`],
    /// for callers that need the mode before the resolver has run. A
    /// pre-resolution source map has no typed `printable_height`, so
    /// `printable_height_mm` is [`SequentialPrintConfig::default`]'s (this
    /// port's 250 mm typed-field default), never a source value.
    ///
    /// # Errors
    ///
    /// Same as [`ResolvedConfig::sequential_print_config`].
    pub fn sequential_print_config_from_source(
        source: &std::collections::HashMap<String, ConfigValue>,
    ) -> Result<SequentialPrintConfig, SequentialPrintConfigError> {
        parse_sequential_print_config(&|key| source.get(key), DEFAULT_PRINTABLE_HEIGHT_MM)
    }
}

/// Parse the five packet-57 keys from a key lookup.
///
/// Shared by [`ResolvedConfig::sequential_print_config`] (post-resolution
/// extensions) and [`ResolvedConfig::sequential_print_config_from_source`]
/// (pre-resolution source map) so the two paths cannot disagree on defaults or
/// validation. Shape follows `parse_belt_config` in this crate: a non-list
/// carrier unwraps a one-element `List` (canonical per-filament wire), a missing
/// key reads the canonical default, and a malformed value is a named error
/// rather than a silent default.
fn parse_sequential_print_config<'a>(
    get: &dyn Fn(&str) -> Option<&'a ConfigValue>,
    printable_height_mm: f32,
) -> Result<SequentialPrintConfig, SequentialPrintConfigError> {
    fn carrier(value: &ConfigValue) -> Option<ConfigValue> {
        match value {
            ConfigValue::List(items) => items.first().cloned(),
            _ => Some(value.clone()),
        }
    }
    let float_of =
        |key: &str, default: f32| -> Result<f32, SequentialPrintConfigError> {
            match get(key).and_then(carrier) {
                None => Ok(default),
                Some(value) => match &value {
                    ConfigValue::Float(f) => Ok(*f as f32),
                    ConfigValue::Int(i) => Ok(*i as f32),
                    ConfigValue::String(s) => s.trim().parse::<f32>().map_err(|_| {
                        SequentialPrintConfigError::TypeMismatch {
                            key: key.to_string(),
                            expected: "Float",
                            actual: "String".to_string(),
                        }
                    }),
                    other => Err(SequentialPrintConfigError::TypeMismatch {
                        key: key.to_string(),
                        expected: "Float",
                        actual: variant_name(other),
                    }),
                },
            }
        };
    let string_of = |key: &str, default: &str| -> Result<String, SequentialPrintConfigError> {
        match get(key).and_then(carrier) {
            None => Ok(default.to_string()),
            Some(value) => match &value {
                ConfigValue::String(s) => Ok(s.clone()),
                other => Err(SequentialPrintConfigError::TypeMismatch {
                    key: key.to_string(),
                    expected: "String",
                    actual: variant_name(other),
                }),
            },
        }
    };

    let defaults = SequentialPrintConfig::default();
    let print_sequence = PrintSequence::from_wire(&string_of(
        "print_sequence",
        defaults.print_sequence.as_wire(),
    )?)?;

    // Canonical `Slic3r::validate` (`PrintConfig.cpp`) rejects the four
    // clearance floats at `<= 0` ("invalid value"), even though each
    // `ConfigOptionDef` declares `min = 0`; the registry row keeps `min = 0` so
    // the declaration matches the oracle, and the range check lives here.
    // `printable_height` is deliberately not checked: canonical's `validate()`
    // does not reject a non-positive build height.
    fn positive(key: &str, value: f32) -> Result<f32, SequentialPrintConfigError> {
        // Accept only a strictly positive value (rather than rejecting `<= 0`
        // alone) so a NaN also fails closed instead of reaching the hull offset.
        if value > 0.0 {
            Ok(value)
        } else {
            Err(SequentialPrintConfigError::OutOfRange {
                key: key.to_string(),
                value,
            })
        }
    }

    Ok(SequentialPrintConfig {
        print_sequence,
        nozzle_height_mm: positive(
            "nozzle_height",
            float_of("nozzle_height", defaults.nozzle_height_mm)?,
        )?,
        extruder_clearance_radius_mm: positive(
            "extruder_clearance_radius",
            float_of(
                "extruder_clearance_radius",
                defaults.extruder_clearance_radius_mm,
            )?,
        )?,
        extruder_clearance_height_to_rod_mm: positive(
            "extruder_clearance_height_to_rod",
            float_of(
                "extruder_clearance_height_to_rod",
                defaults.extruder_clearance_height_to_rod_mm,
            )?,
        )?,
        extruder_clearance_height_to_lid_mm: positive(
            "extruder_clearance_height_to_lid",
            float_of(
                "extruder_clearance_height_to_lid",
                defaults.extruder_clearance_height_to_lid_mm,
            )?,
        )?,
        printable_height_mm,
    })
}
