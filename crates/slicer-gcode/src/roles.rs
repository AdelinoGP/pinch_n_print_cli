//! Frontend-neutral custom extrusion-role metadata shared by G-code and Preview IR.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use slicer_ir::{ExtrusionRole, GCodeCommand, GCodeIR, LayerCollectionIR};

/// Display and ownership metadata for one custom extrusion role.
///
/// The ID is the stable identity carried by `ExtrusionRole::Custom`. The label
/// and RGB value are presentation defaults; frontends may override them without
/// changing the toolpath identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomRoleDefinition {
    /// Stable custom-role identifier.
    pub id: String,
    /// Human-readable display label.
    pub label: String,
    /// Default red/green/blue channels.
    pub rgb: [u8; 3],
    /// Module that owns the role, or `unknown` when the IR does not retain one.
    pub owner_module: String,
}

impl CustomRoleDefinition {
    /// Construct the deterministic fallback definition for `id`.
    ///
    /// PnP's current extrusion IR retains custom IDs but not authorship or
    /// presentation metadata. The fallback is therefore deliberately honest:
    /// the ID is also the label and ownership is `unknown`. Producers with
    /// richer metadata can supply an explicit definition at the export seam.
    #[must_use]
    pub fn fallback(id: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            rgb: default_custom_role_color(&id),
            label: id.clone(),
            id,
            owner_module: "unknown".to_string(),
        }
    }
}

/// Fixed high-contrast palette used when a custom role has no authored color.
pub const CUSTOM_ROLE_PALETTE: [[u8; 3]; 6] = [
    [220, 50, 47],
    [38, 139, 210],
    [133, 153, 0],
    [203, 75, 22],
    [108, 113, 196],
    [42, 161, 152],
];

/// Return a stable default color for a custom-role ID using FNV-1a.
#[must_use]
pub fn default_custom_role_color(id: &str) -> [u8; 3] {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    CUSTOM_ROLE_PALETTE[(hash as usize) % CUSTOM_ROLE_PALETTE.len()]
}

/// Format an RGB triple as the Layer-1 `#RRGGBB` representation.
#[must_use]
pub fn format_rgb_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// Encode a custom ID for a single-line `;TYPE:Custom:<id>` comment.
///
/// Ordinary IDs remain byte-for-byte unchanged. Percent, CR, and LF are
/// percent-encoded so a third-party role cannot inject another G-code line;
/// the header role table retains the exact unescaped ID.
#[must_use]
pub fn encode_custom_role_id(id: &str) -> String {
    let mut encoded = String::with_capacity(id.len());
    for character in id.chars() {
        match character {
            '%' => encoded.push_str("%25"),
            '\r' => encoded.push_str("%0D"),
            '\n' => encoded.push_str("%0A"),
            other => encoded.push(other),
        }
    }
    encoded
}

/// Collect custom roles from emitted moves, merging explicit metadata by ID.
///
/// Explicit definitions win. Missing definitions use [`CustomRoleDefinition::fallback`],
/// and the returned order is sorted by ID for deterministic headers and JSON.
#[must_use]
pub fn custom_roles_for_gcode(
    ir: &GCodeIR,
    explicit: &[CustomRoleDefinition],
) -> Vec<CustomRoleDefinition> {
    let mut roles: BTreeMap<String, CustomRoleDefinition> = explicit
        .iter()
        .map(|role| (role.id.clone(), role.clone()))
        .collect();
    for command in &ir.commands {
        if let GCodeCommand::Move {
            role: ExtrusionRole::Custom(id),
            ..
        } = command
        {
            roles
                .entry(id.clone())
                .or_insert_with(|| CustomRoleDefinition::fallback(id.clone()));
        }
    }
    roles.into_values().collect()
}

/// Collect custom roles from structured layers, merging explicit metadata by ID.
#[must_use]
pub fn custom_roles_for_layers(
    layers: &[LayerCollectionIR],
    explicit: &[CustomRoleDefinition],
) -> Vec<CustomRoleDefinition> {
    let mut roles: BTreeMap<String, CustomRoleDefinition> = explicit
        .iter()
        .map(|role| (role.id.clone(), role.clone()))
        .collect();
    for layer in layers {
        for entity in &layer.ordered_entities {
            if let ExtrusionRole::Custom(id) = &entity.path.role {
                roles
                    .entry(id.clone())
                    .or_insert_with(|| CustomRoleDefinition::fallback(id.clone()));
            }
        }
    }
    roles.into_values().collect()
}

/// Serialize the compact Layer-1 header role table.
///
/// The JSON array follows the `; PNP_CUSTOM_ROLES ` prefix and declares each
/// color as `#RRGGBB`. JSON escaping keeps labels, ownership strings, and IDs
/// unambiguous without a second ad-hoc escaping grammar.
#[must_use]
pub fn serialize_custom_role_table(roles: &[CustomRoleDefinition]) -> Option<String> {
    #[derive(Serialize)]
    struct HeaderRole<'a> {
        id: &'a str,
        label: &'a str,
        rgb: String,
        owner_module: &'a str,
    }

    if roles.is_empty() {
        return None;
    }
    let rows: Vec<HeaderRole<'_>> = roles
        .iter()
        .map(|role| HeaderRole {
            id: &role.id,
            label: &role.label,
            rgb: format_rgb_hex(role.rgb),
            owner_module: &role.owner_module,
        })
        .collect();
    let json = serde_json::to_string(&rows).expect("custom role header rows always serialize");
    Some(format!("; PNP_CUSTOM_ROLES {json}\n"))
}
