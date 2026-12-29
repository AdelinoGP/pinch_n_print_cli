//! Frontend compatibility profiles for G-code emission and serialization.
//!
//! Core emission is frontend-neutral. Orca-specific wire behavior lives only
//! in [`orca`], behind the default-on `orca-compat` feature.

use serde::{Deserialize, Serialize};
use slicer_ir::{ConfigValue, ExtrusionRole};

#[cfg(feature = "orca-compat")]
pub mod orca;

#[cfg(feature = "orca-compat")]
pub use orca::{ORCA_CONFIG_ALIAS_KEYS, ORCA_CONFIG_PADDING, ORCA_CONFIG_REJECTED_KEYS};
/// Empty alias table when Orca compatibility is compiled out.
#[cfg(not(feature = "orca-compat"))]
pub const ORCA_CONFIG_ALIAS_KEYS: &[(&str, &str)] = &[];
/// Empty padding table when Orca compatibility is compiled out.
#[cfg(not(feature = "orca-compat"))]
pub const ORCA_CONFIG_PADDING: &[(&str, &str)] = &[];
/// Empty rejected-key table when Orca compatibility is compiled out.
#[cfg(not(feature = "orca-compat"))]
pub const ORCA_CONFIG_REJECTED_KEYS: &[&str] = &[];

/// Selected frontend compatibility behavior.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompatProfile {
    /// Frontend-neutral G-code with no Orca-only producer, padding, spoofing,
    /// alias, or enum remapping.
    #[default]
    Neutral,
    /// OrcaSlicer-compatible output. Legacy host constructors select this
    /// explicitly to preserve their existing output contract.
    Orca,
}

/// Return the optional producer preamble for `profile`.
#[must_use]
pub fn producer_preamble(profile: CompatProfile) -> Option<&'static str> {
    match profile {
        CompatProfile::Neutral => None,
        CompatProfile::Orca => {
            #[cfg(feature = "orca-compat")]
            {
                Some(orca::PRODUCER_PREAMBLE)
            }
            #[cfg(not(feature = "orca-compat"))]
            {
                None
            }
        }
    }
}

/// Return the config-block padding rows for `profile`.
#[must_use]
pub fn config_block_padding_rows(
    profile: CompatProfile,
) -> &'static [(&'static str, &'static str)] {
    match profile {
        CompatProfile::Neutral => &[],
        CompatProfile::Orca => {
            #[cfg(feature = "orca-compat")]
            {
                orca::ORCA_CONFIG_PADDING
            }
            #[cfg(not(feature = "orca-compat"))]
            {
                &[]
            }
        }
    }
}

/// Return the Orca appendix alias rows for `profile`.
#[must_use]
pub fn config_block_alias_rows(profile: CompatProfile) -> &'static [(&'static str, &'static str)] {
    match profile {
        CompatProfile::Neutral => &[],
        CompatProfile::Orca => {
            #[cfg(feature = "orca-compat")]
            {
                orca::ORCA_CONFIG_ALIAS_KEYS
            }
            #[cfg(not(feature = "orca-compat"))]
            {
                &[]
            }
        }
    }
}

/// Return the accepted-pair target for `profile`.
///
/// Neutral mode has no minimum-key gate and therefore returns zero.
#[must_use]
pub const fn config_block_accepted_target(profile: CompatProfile) -> usize {
    match profile {
        CompatProfile::Neutral => 0,
        CompatProfile::Orca => {
            #[cfg(feature = "orca-compat")]
            {
                orca::CONFIG_BLOCK_ACCEPTED_TARGET
            }
            #[cfg(not(feature = "orca-compat"))]
            {
                0
            }
        }
    }
}

/// Return whether Orca's loader counts `key` toward its minimum-key gate.
#[must_use]
pub fn config_key_is_loadable(profile: CompatProfile, key: &str) -> bool {
    match profile {
        CompatProfile::Neutral => false,
        CompatProfile::Orca => {
            #[cfg(feature = "orca-compat")]
            {
                orca::orca_config_key_is_loadable(key)
            }
            #[cfg(not(feature = "orca-compat"))]
            {
                let _ = key;
                false
            }
        }
    }
}

/// Return the printer-model spoof for `profile`, if one is required.
#[must_use]
pub fn printer_model_spoof(profile: CompatProfile) -> Option<&'static str> {
    match profile {
        CompatProfile::Neutral => None,
        CompatProfile::Orca => {
            #[cfg(feature = "orca-compat")]
            {
                Some(orca::PRINTER_MODEL_SPOOF)
            }
            #[cfg(not(feature = "orca-compat"))]
            {
                None
            }
        }
    }
}

/// Translate an appendix enum value for `profile`.
#[must_use]
pub fn translate_appendix_enum<'a>(profile: CompatProfile, key: &str, value: &'a str) -> &'a str {
    match profile {
        CompatProfile::Neutral => value,
        CompatProfile::Orca => {
            #[cfg(feature = "orca-compat")]
            {
                orca::translate_appendix_enum(key, value)
            }
            #[cfg(not(feature = "orca-compat"))]
            {
                let _ = key;
                value
            }
        }
    }
}

/// Render an alias source value using the selected profile.
#[must_use]
pub fn render_appendix_alias_value(
    profile: CompatProfile,
    value: &ConfigValue,
    appendix_key: &str,
) -> Option<String> {
    if profile == CompatProfile::Neutral {
        return None;
    }
    match value {
        ConfigValue::Bool(value) => Some(u8::from(*value).to_string()),
        ConfigValue::Int(value) => Some(value.to_string()),
        ConfigValue::Float(value) => Some(format_config_float(*value)),
        ConfigValue::String(value) => {
            Some(translate_appendix_enum(profile, appendix_key, value).to_string())
        }
        ConfigValue::List(_) | ConfigValue::Percent(_) | ConfigValue::FloatOrPercent { .. } => None,
    }
}

/// Format a config float without exposing f32 widening noise.
fn format_config_float(value: f64) -> String {
    let narrow = f64::from(value as f32);
    if narrow == value {
        format!("{}", value as f32)
    } else {
        format!("{value}")
    }
}

/// Return a role marker for `profile`.
#[must_use]
pub fn type_label(profile: CompatProfile, role: &ExtrusionRole) -> String {
    if let ExtrusionRole::Custom(id) = role {
        return format!(";TYPE:Custom:{}", crate::roles::encode_custom_role_id(id));
    }
    match profile {
        CompatProfile::Neutral => neutral_type_label(role).to_string(),
        CompatProfile::Orca => {
            #[cfg(feature = "orca-compat")]
            {
                orca::orca_type_label(role)
            }
            #[cfg(not(feature = "orca-compat"))]
            {
                neutral_type_label(role).to_string()
            }
        }
    }
}

/// Canonical frontend-neutral role markers.
#[must_use]
pub fn neutral_type_label(role: &ExtrusionRole) -> &'static str {
    match role {
        ExtrusionRole::OuterWall => ";TYPE:OuterWall",
        ExtrusionRole::InnerWall => ";TYPE:InnerWall",
        ExtrusionRole::ThinWall => ";TYPE:ThinWall",
        ExtrusionRole::OverhangPerimeter => ";TYPE:OverhangPerimeter",
        ExtrusionRole::TopSolidInfill => ";TYPE:TopSolidInfill",
        ExtrusionRole::BottomSolidInfill => ";TYPE:BottomSolidInfill",
        ExtrusionRole::InternalSolidInfill => ";TYPE:InternalSolidInfill",
        ExtrusionRole::SparseInfill => ";TYPE:SparseInfill",
        ExtrusionRole::BridgeInfill => ";TYPE:BridgeInfill",
        ExtrusionRole::InternalBridgeInfill => ";TYPE:InternalBridgeInfill",
        ExtrusionRole::SupportMaterial => ";TYPE:SupportMaterial",
        ExtrusionRole::SupportInterface => ";TYPE:SupportInterface",
        ExtrusionRole::SupportBaseInterface => ";TYPE:SupportBaseInterface",
        ExtrusionRole::Skirt => ";TYPE:Skirt",
        ExtrusionRole::Brim => ";TYPE:Brim",
        ExtrusionRole::WipeTower => ";TYPE:WipeTower",
        ExtrusionRole::PrimeTower => ";TYPE:PrimeTower",
        ExtrusionRole::Ironing => ";TYPE:Ironing",
        ExtrusionRole::Custom(_) => unreachable!("custom roles are handled by type_label"),
        ExtrusionRole::GapFill => ";TYPE:GapFill",
        ExtrusionRole::RaftInfill => ";TYPE:RaftInfill",
    }
}
