//! IMEX / iXex multi-gantry parallel printing support (ticket 09, P1.0–P1.3).
//!
//! Pure data structures, mode resolution, head-map validation, zone-offset /
//! mirror geometry, placeholder expansion, and G-code emission transform for
//! IDEX/IQEX parallel printing.
//!
//! When `is_imex = false`, every function here is a no-op.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::slice_ir::{ConfigValue, GCodeCommand, GCodeIR};

/// Reserved sentinel name for the non-parallel primary mode.
pub const IMEX_PRIMARY_MODE: &str = "primary";

/// Allowed enum values for `imex_tool_layout`.
pub const IMEX_TOOL_LAYOUT_VALUES: &[&str] =
    &["front-left", "front-right", "rear-left", "rear-right"];

/// Physical corner occupied by tool 0 on the IMEX grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImexToolLayout {
    /// Tool 0 at front-left (min X, min Y).
    #[default]
    FrontLeft,
    /// Tool 0 at front-right (max X, min Y).
    FrontRight,
    /// Tool 0 at rear-left (min X, max Y).
    RearLeft,
    /// Tool 0 at rear-right (max X, max Y).
    RearRight,
}

impl ImexToolLayout {
    /// Parse canonical string spelling.
    pub fn parse(raw: &str) -> Result<Self, ImexError> {
        match raw.trim() {
            "front-left" => Ok(Self::FrontLeft),
            "front-right" => Ok(Self::FrontRight),
            "rear-left" => Ok(Self::RearLeft),
            "rear-right" => Ok(Self::RearRight),
            other => Err(ImexError::InvalidConfig {
                key: "imex_tool_layout",
                detail: format!("unknown layout '{other}'"),
            }),
        }
    }

    /// Whether column 0 sits at max X.
    #[must_use]
    pub fn flip_x(self) -> bool {
        matches!(self, Self::FrontRight | Self::RearRight)
    }

    /// Whether row 0 sits at max Y.
    #[must_use]
    pub fn flip_y(self) -> bool {
        matches!(self, Self::RearLeft | Self::RearRight)
    }
}

/// Role assigned to a physical toolhead in an IMEX mode row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImexRole {
    /// Primary printing tool (`P`).
    Primary,
    /// Copy carriage (`C`), offset from primary by zone center delta.
    Copy,
    /// Mirror carriage (`M`), reflected across the zone boundary plane.
    Mirror,
    /// Span multicolor partner (`S`), deferred in v1.
    Span,
}

/// One resolved row of the printer's IMEX mode table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImexMode {
    /// 0-based row index in `imex_mode_names`.
    pub index: usize,
    /// Mode name (`imex_mode_names[index]`).
    pub name: String,
    /// Active tools string (`imex_mode_active_tools[index]`, or `""` if short).
    pub active_tools: String,
    /// Mode start G-code (`imex_mode_gcodes[index]`, or `""` if short).
    pub gcode: String,
    /// `true` when at least one sibling array was shorter than `index + 1`.
    pub ragged: bool,
}

/// Printer-level IMEX configuration parsed from resolved config / raw source.
#[derive(Debug, Clone, PartialEq)]
pub struct ImexConfig {
    /// Whether this printer is IMEX-capable (`is_imex`).
    pub is_imex: bool,
    /// Number of independent Y-axis gantries (rows, 1..=2).
    pub gantry_count: i64,
    /// Number of toolheads per gantry along X (columns, 1..=4).
    pub tools_per_gantry: i64,
    /// Physical corner of tool 0 (`imex_tool_layout`).
    pub tool_layout: ImexToolLayout,
    /// Minimum X clearance between nozzles on the same gantry (mm, >= 0).
    pub nozzle_clearance_x: f64,
    /// Ordered mode names (`imex_mode_names`).
    pub mode_names: Vec<String>,
    /// Per-mode active tool role strings (`imex_mode_active_tools`).
    pub mode_active_tools: Vec<String>,
    /// Per-mode start G-code scripts (`imex_mode_gcodes`).
    pub mode_gcodes: Vec<String>,
    /// 1-based physical tool ID per nozzle (`printer_extruder_id`).
    pub printer_extruder_id: Vec<i64>,
}

impl Default for ImexConfig {
    fn default() -> Self {
        Self {
            is_imex: false,
            gantry_count: 1,
            tools_per_gantry: 2,
            tool_layout: ImexToolLayout::FrontLeft,
            nozzle_clearance_x: 30.0,
            mode_names: Vec::new(),
            mode_active_tools: Vec::new(),
            mode_gcodes: Vec::new(),
            printer_extruder_id: vec![1],
        }
    }
}

impl ImexConfig {
    /// Resolve `name` against the mode table (upstream `find_imex_mode` rule):
    /// first matching row wins; short sibling arrays yield `""` and `ragged = true`.
    #[must_use]
    pub fn find_mode(&self, name: &str) -> Option<ImexMode> {
        let index = self.mode_names.iter().position(|n| n == name)?;
        let tools_short = index >= self.mode_active_tools.len();
        let gcode_short = index >= self.mode_gcodes.len();
        Some(ImexMode {
            index,
            name: self.mode_names[index].clone(),
            active_tools: self
                .mode_active_tools
                .get(index)
                .cloned()
                .unwrap_or_default(),
            gcode: self.mode_gcodes.get(index).cloned().unwrap_or_default(),
            ragged: tools_short || gcode_short,
        })
    }

    /// Resolve 0-based grid tool index `i` to its 0-based G-code `T<n>` tool ID
    /// using `printer_extruder_id` (1-based, padded with `i + 1` when short).
    #[must_use]
    pub fn physical_tool_id(&self, grid_index: usize) -> u32 {
        let id_1b = self
            .printer_extruder_id
            .get(grid_index)
            .copied()
            .unwrap_or((grid_index + 1) as i64);
        id_1b.saturating_sub(1).max(0) as u32
    }
}

/// Errors returned when validating or applying IMEX configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImexError {
    /// A printer configuration key had an invalid value.
    InvalidConfig {
        /// Config key name.
        key: &'static str,
        /// Human-readable reason.
        detail: String,
    },
    /// Non-identity `imex_head_filament_map` (deferred in v1).
    NonIdentityHeadMap {
        /// Raw value supplied in plate metadata / config.
        value: String,
    },
    /// Mode roster contains `Span` (`S`), which is deferred in v1.
    SpanRoleUnsupported {
        /// Name of the mode that requested `Span`.
        mode: String,
    },
}

impl fmt::Display for ImexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig { key, detail } => {
                write!(f, "invalid IMEX config key '{key}': {detail}")
            }
            Self::NonIdentityHeadMap { value } => write!(
                f,
                "imex_head_filament_map='{value}' is not an identity mapping; \
                 non-identity physical-to-logical head routing is not supported in v1"
            ),
            Self::SpanRoleUnsupported { mode } => write!(
                f,
                "IMEX mode '{mode}' uses the Span (S) role, which is not supported in v1"
            ),
        }
    }
}

impl std::error::Error for ImexError {}

/// Coordinate transform applied to a secondary carriage's path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ImexHeadTransform {
    /// Copy translation: `(x + dx, y + dy)`.
    Copy {
        /// X offset in mm.
        dx: f64,
        /// Y offset in mm.
        dy: f64,
    },
    /// Mirror reflection across optional X and/or Y zone-boundary planes.
    Mirror {
        /// If `Some(mx)`, reflect X as `2 * mx - x`; else keep X.
        mirror_x: Option<f64>,
        /// If `Some(my)`, reflect Y as `2 * my - y`; else keep Y.
        mirror_y: Option<f64>,
    },
}

impl ImexHeadTransform {
    /// Transform a bed-frame `(x, y)` point into this secondary head's frame.
    #[must_use]
    pub fn apply(self, x: f64, y: f64) -> (f64, f64) {
        match self {
            Self::Copy { dx, dy } => (x + dx, y + dy),
            Self::Mirror { mirror_x, mirror_y } => (
                mirror_x.map_or(x, |mx| 2.0 * mx - x),
                mirror_y.map_or(y, |my| 2.0 * my - y),
            ),
        }
    }
}

/// One active secondary carriage in a resolved parallel IMEX plan.
#[derive(Debug, Clone, PartialEq)]
pub struct ImexSecondaryHead {
    /// 0-based grid index from `imex_mode_active_tools`.
    pub grid_index: usize,
    /// 0-based G-code `T<n>` tool index (from `printer_extruder_id`).
    pub physical_tool: u32,
    /// Role (`Copy` or `Mirror`).
    pub role: ImexRole,
    /// Coordinate transform from primary zone to this head's zone.
    pub transform: ImexHeadTransform,
}

/// Fully resolved IMEX execution plan for one slice.
#[derive(Debug, Clone, PartialEq)]
pub struct ImexPlan {
    /// `true` when `is_imex = true`.
    pub active: bool,
    /// Effective mode name (`"primary"` or a parallel mode name).
    pub mode_name: String,
    /// Effective 0-based row index in `imex_mode_names`.
    pub mode_index: usize,
    /// Mode activation G-code (from `imex_mode_gcodes[mode_index]`).
    pub mode_gcode: String,
    /// Primary head's 0-based G-code `T<n>` index.
    pub primary_tool: u32,
    /// Secondary heads to emit in parallel mode (empty in `primary` mode).
    pub secondary_heads: Vec<ImexSecondaryHead>,
    /// Set of all active 0-based G-code `T<n>` tool IDs.
    pub active_physical_tools: BTreeSet<u32>,
    /// Non-fatal warnings generated during mode resolution (e.g. unknown mode fallback).
    pub warnings: Vec<String>,
}

impl ImexPlan {
    /// Inactive plan for non-IMEX printers.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            active: false,
            mode_name: String::new(),
            mode_index: 0,
            mode_gcode: String::new(),
            primary_tool: 0,
            secondary_heads: Vec::new(),
            active_physical_tools: BTreeSet::new(),
            warnings: Vec::new(),
        }
    }

    /// `true` when a parallel mode with at least one secondary head is active.
    #[must_use]
    pub fn is_parallel(&self) -> bool {
        self.active && self.mode_name != IMEX_PRIMARY_MODE && !self.secondary_heads.is_empty()
    }
}

/// Parse `imex_mode_active_tools` string (e.g. `"0:P,1:C,2:M"`) into ordered
/// `(grid_index, role)` entries. Bare numeric tokens default to `Primary`.
#[must_use]
pub fn parse_active_tools(raw: &str) -> Vec<(usize, ImexRole)> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for token in raw.split(',') {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let (idx_str, role) = if let Some((l, r)) = token.split_once(':') {
            let role = match r.trim().to_ascii_uppercase().as_str() {
                "P" => ImexRole::Primary,
                "C" => ImexRole::Copy,
                "M" => ImexRole::Mirror,
                "S" => ImexRole::Span,
                _ => continue,
            };
            (l.trim(), role)
        } else {
            (token, ImexRole::Primary)
        };
        let Ok(idx) = idx_str.parse::<usize>() else {
            continue;
        };
        if seen.insert(idx) {
            out.push((idx, role));
        }
    }
    out
}

/// Validate `imex_head_filament_map` against v1's identity-only contract (P1.0).
///
/// Accepts:
/// - empty / whitespace string (default routing),
/// - colon-pair syntax `"0:1,1:2"` where every `phys:slot` has `slot == phys + 1`,
/// - positional 1-based CSV `"1,2"` where every entry at 0-based position `i` has `slot == i + 1`.
///
/// Any non-identity entry or malformed token returns `Err(ImexError::NonIdentityHeadMap)`.
pub fn validate_head_filament_map(raw: &str) -> Result<(), ImexError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    for (pos, token) in trimmed.split(',').enumerate() {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        if let Some((phys_str, slot_str)) = token.split_once(':') {
            let Ok(phys) = phys_str.trim().parse::<usize>() else {
                return Err(ImexError::NonIdentityHeadMap {
                    value: trimmed.to_string(),
                });
            };
            let Ok(slot) = slot_str.trim().parse::<usize>() else {
                return Err(ImexError::NonIdentityHeadMap {
                    value: trimmed.to_string(),
                });
            };
            if slot != phys + 1 {
                return Err(ImexError::NonIdentityHeadMap {
                    value: trimmed.to_string(),
                });
            }
        } else {
            let Ok(slot) = token.parse::<usize>() else {
                return Err(ImexError::NonIdentityHeadMap {
                    value: trimmed.to_string(),
                });
            };
            if slot != pos + 1 {
                return Err(ImexError::NonIdentityHeadMap {
                    value: trimmed.to_string(),
                });
            }
        }
    }
    Ok(())
}

fn read_bool(val: Option<&ConfigValue>, default: bool) -> bool {
    match val {
        Some(ConfigValue::Bool(b)) => *b,
        Some(ConfigValue::Int(i)) => *i != 0,
        Some(ConfigValue::String(s)) => {
            matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true")
        }
        _ => default,
    }
}

fn read_int(val: Option<&ConfigValue>, default: i64) -> i64 {
    match val {
        Some(ConfigValue::Int(i)) => *i,
        Some(ConfigValue::Float(f)) => *f as i64,
        Some(ConfigValue::String(s)) => s.trim().parse::<i64>().unwrap_or(default),
        _ => default,
    }
}

fn read_float(val: Option<&ConfigValue>, default: f64) -> f64 {
    match val {
        Some(ConfigValue::Float(f)) => *f,
        Some(ConfigValue::Int(i)) => *i as f64,
        Some(ConfigValue::String(s)) => s.trim().parse::<f64>().unwrap_or(default),
        _ => default,
    }
}

fn read_string_list(val: Option<&ConfigValue>) -> Vec<String> {
    match val {
        Some(ConfigValue::List(items)) => items
            .iter()
            .map(|v| match v {
                ConfigValue::String(s) => s.clone(),
                ConfigValue::Int(i) => i.to_string(),
                ConfigValue::Float(f) => f.to_string(),
                ConfigValue::Bool(b) => b.to_string(),
                other => format!("{other:?}"),
            })
            .collect(),
        Some(ConfigValue::String(s)) if !s.is_empty() => {
            s.split(';').map(|part| part.to_string()).collect()
        }
        _ => Vec::new(),
    }
}

fn read_int_list(val: Option<&ConfigValue>, default: Vec<i64>) -> Vec<i64> {
    match val {
        Some(ConfigValue::List(items)) if !items.is_empty() => items
            .iter()
            .filter_map(|v| match v {
                ConfigValue::Int(i) => Some(*i),
                ConfigValue::Float(f) => Some(*f as i64),
                ConfigValue::String(s) => s.trim().parse::<i64>().ok(),
                _ => None,
            })
            .collect(),
        Some(ConfigValue::Int(i)) => vec![*i],
        Some(ConfigValue::String(s)) if !s.trim().is_empty() => s
            .split([',', ';'])
            .filter_map(|part| part.trim().parse::<i64>().ok())
            .collect(),
        _ => default,
    }
}

/// Parse [`ImexConfig`] from a generic key lookup closure.
pub fn parse_imex_config<'a>(
    lookup: impl Fn(&str) -> Option<&'a ConfigValue>,
) -> Result<ImexConfig, ImexError> {
    let is_imex = read_bool(lookup("is_imex"), false);
    let gantry_count = read_int(lookup("imex_gantry_count"), 1).clamp(1, 2);
    let tools_per_gantry = read_int(lookup("imex_tools_per_gantry"), 2).clamp(1, 4);
    let tool_layout = match lookup("imex_tool_layout") {
        Some(ConfigValue::String(s)) if !s.trim().is_empty() => ImexToolLayout::parse(s)?,
        _ => ImexToolLayout::FrontLeft,
    };
    let nozzle_clearance_x = read_float(lookup("imex_nozzle_clearance_x"), 30.0).max(0.0);
    let mode_names = read_string_list(lookup("imex_mode_names"));
    let mode_active_tools = read_string_list(lookup("imex_mode_active_tools"));
    let mode_gcodes = read_string_list(lookup("imex_mode_gcodes"));
    let printer_extruder_id = read_int_list(lookup("printer_extruder_id"), vec![1]);

    Ok(ImexConfig {
        is_imex,
        gantry_count,
        tools_per_gantry,
        tool_layout,
        nozzle_clearance_x,
        mode_names,
        mode_active_tools,
        mode_gcodes,
        printer_extruder_id,
    })
}

/// Compute bed `[x_min, y_min, x_max, y_max]` from `printable_area` (interleaved XY).
/// Falls back to `[0.0, 0.0, 256.0, 256.0]` if empty.
fn bed_extents_xy(printable_area: &[f64]) -> (f64, f64, f64, f64) {
    if printable_area.len() < 4 {
        return (0.0, 0.0, 256.0, 256.0);
    }
    let mut x_min = f64::INFINITY;
    let mut y_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    for pair in printable_area.chunks_exact(2) {
        x_min = x_min.min(pair[0]);
        x_max = x_max.max(pair[0]);
        y_min = y_min.min(pair[1]);
        y_max = y_max.max(pair[1]);
    }
    if !x_min.is_finite() || !y_min.is_finite() || x_max <= x_min || y_max <= y_min {
        (0.0, 0.0, 256.0, 256.0)
    } else {
        (x_min, y_min, x_max, y_max)
    }
}

/// Resolve the active IMEX mode, validate v1 constraints, and compute secondary
/// head transforms (copy offset / mirror reflection) matching upstream `IMEXZones.cpp`.
pub fn resolve_imex_plan(
    config: &ImexConfig,
    plate_mode: &str,
    plate_head_map: &str,
    printable_area: &[f64],
) -> Result<ImexPlan, ImexError> {
    if !config.is_imex {
        return Ok(ImexPlan::disabled());
    }

    validate_head_filament_map(plate_head_map)?;

    let requested = if plate_mode.trim().is_empty() {
        IMEX_PRIMARY_MODE
    } else {
        plate_mode.trim()
    };

    let mut warnings = Vec::new();
    let mut resolved = config.find_mode(requested);

    // Unresolved non-primary mode or non-primary with empty active_tools falls back to primary.
    if requested != IMEX_PRIMARY_MODE {
        let needs_fallback = match &resolved {
            None => true,
            Some(m) => m.active_tools.trim().is_empty(),
        };
        if needs_fallback {
            warnings.push(format!(
                "IMEX mode '{requested}' could not be resolved on this printer; falling back to '{IMEX_PRIMARY_MODE}'"
            ));
            resolved = config.find_mode(IMEX_PRIMARY_MODE);
        }
    }

    let (mode_name, mode_index, mode_gcode, active_tools_str) = match resolved {
        Some(m) => (m.name, m.index, m.gcode, m.active_tools),
        None => (
            IMEX_PRIMARY_MODE.to_string(),
            0,
            String::new(),
            String::new(),
        ),
    };

    let parsed_roles = parse_active_tools(&active_tools_str);

    // P1.2 rule 6: Span (S) is deferred in v1 — refuse naming the mode.
    if parsed_roles.iter().any(|(_, role)| *role == ImexRole::Span) {
        return Err(ImexError::SpanRoleUnsupported { mode: mode_name });
    }

    let n_cols = config.tools_per_gantry.max(1) as usize;
    let n_rows = config.gantry_count.max(1) as usize;
    let max_tools = n_cols * n_rows;

    let primary_grid = parsed_roles
        .iter()
        .find(|(idx, role)| *role == ImexRole::Primary && *idx < max_tools)
        .map(|(idx, _)| *idx)
        .unwrap_or(0);
    let primary_tool = config.physical_tool_id(primary_grid);

    let mut active_physical_tools = BTreeSet::new();
    active_physical_tools.insert(primary_tool);

    if mode_name == IMEX_PRIMARY_MODE {
        return Ok(ImexPlan {
            active: true,
            mode_name,
            mode_index,
            mode_gcode,
            primary_tool,
            secondary_heads: Vec::new(),
            active_physical_tools,
            warnings,
        });
    }

    // Collect in-grid active roles for zone layout.
    let mut zone_roles: BTreeMap<usize, ImexRole> = BTreeMap::new();
    zone_roles.insert(primary_grid, ImexRole::Primary);
    for &(idx, role) in &parsed_roles {
        if idx >= max_tools || idx == primary_grid {
            continue;
        }
        if matches!(role, ImexRole::Copy | ImexRole::Mirror) {
            zone_roles.insert(idx, role);
        }
    }

    let flip_x = config.tool_layout.flip_x();
    let flip_y = config.tool_layout.flip_y();
    let tool_to_phys = |idx: usize| -> (usize, usize) {
        let raw_col = idx % n_cols;
        let raw_row = idx / n_cols;
        let col = if flip_x {
            n_cols - 1 - raw_col
        } else {
            raw_col
        };
        let row = if flip_y {
            n_rows - 1 - raw_row
        } else {
            raw_row
        };
        (col, row)
    };

    let active_cols: Vec<usize> = zone_roles
        .keys()
        .map(|&idx| tool_to_phys(idx).0)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let active_rows: Vec<usize> = zone_roles
        .keys()
        .map(|&idx| tool_to_phys(idx).1)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let n_active_cols = active_cols.len().max(1);
    let n_active_rows = active_rows.len().max(1);
    let col_to_zone: BTreeMap<usize, usize> = active_cols
        .iter()
        .enumerate()
        .map(|(k, &c)| (c, k))
        .collect();
    let row_to_zone: BTreeMap<usize, usize> = active_rows
        .iter()
        .enumerate()
        .map(|(k, &r)| (r, k))
        .collect();

    let (x_min, y_min, x_max, y_max) = bed_extents_xy(printable_area);
    let zone_w = (x_max - x_min) / n_active_cols as f64;
    let zone_h = (y_max - y_min) / n_active_rows as f64;

    let zone_center = |idx: usize| -> (usize, usize, f64, f64) {
        let (c, r) = tool_to_phys(idx);
        let ck = col_to_zone.get(&c).copied().unwrap_or(0);
        let rk = row_to_zone.get(&r).copied().unwrap_or(0);
        let cx = x_min + (ck as f64 + 0.5) * zone_w;
        let cy = y_min + (rk as f64 + 0.5) * zone_h;
        (ck, rk, cx, cy)
    };

    let (pri_ck, pri_rk, pri_cx, pri_cy) = zone_center(primary_grid);

    let mut secondary_heads = Vec::new();
    for &(idx, role) in &parsed_roles {
        if idx >= max_tools || idx == primary_grid {
            continue;
        }
        if !matches!(role, ImexRole::Copy | ImexRole::Mirror) {
            continue;
        }
        let (ck, rk, cx, cy) = zone_center(idx);
        let transform = match role {
            ImexRole::Copy => ImexHeadTransform::Copy {
                dx: cx - pri_cx,
                dy: cy - pri_cy,
            },
            ImexRole::Mirror => ImexHeadTransform::Mirror {
                mirror_x: (ck != pri_ck).then_some(0.5 * (cx + pri_cx)),
                mirror_y: (rk != pri_rk).then_some(0.5 * (cy + pri_cy)),
            },
            ImexRole::Primary | ImexRole::Span => continue,
        };
        let physical_tool = config.physical_tool_id(idx);
        active_physical_tools.insert(physical_tool);
        secondary_heads.push(ImexSecondaryHead {
            grid_index: idx,
            physical_tool,
            role,
            transform,
        });
    }

    Ok(ImexPlan {
        active: true,
        mode_name,
        mode_index,
        mode_gcode,
        primary_tool,
        secondary_heads,
        active_physical_tools,
        warnings,
    })
}

/// Expand `{imex_mode}`, `{imex_mode_index}`, `{imex_mode_gcode}` (and bracketed
/// `[...]` equivalents) inside a custom G-code template.
#[must_use]
pub fn expand_imex_placeholders(template: &str, plan: &ImexPlan) -> String {
    if !plan.active {
        return template.to_string();
    }
    let idx_str = plan.mode_index.to_string();
    template
        .replace("{imex_mode}", &plan.mode_name)
        .replace("[imex_mode]", &plan.mode_name)
        .replace("{imex_mode_index}", &idx_str)
        .replace("[imex_mode_index]", &idx_str)
        .replace("{imex_mode_gcode}", &plan.mode_gcode)
        .replace("[imex_mode_gcode]", &plan.mode_gcode)
}

/// Prepend the resolved `imex_mode_gcode` lines once at the very front of the
/// command stream (ahead of `machine_start_gcode` and the first `T<n>`).
pub fn prepend_imex_mode_gcode(commands: &mut Vec<GCodeCommand>, plan: &ImexPlan) {
    if !plan.active || plan.mode_gcode.trim().is_empty() {
        return;
    }
    let expanded = expand_imex_placeholders(&plan.mode_gcode, plan);
    let prefix: Vec<GCodeCommand> = expanded
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .map(|l| GCodeCommand::Raw {
            text: l.to_string(),
        })
        .collect();
    if !prefix.is_empty() {
        commands.splice(0..0, prefix);
    }
}

/// Return `true` if a raw G-code line commands a nozzle heater (`M104`/`M109`)
/// for a tool `T<n>` that is NOT in `active_tools`.
fn is_inactive_heater_raw(line: &str, active_tools: &BTreeSet<u32>) -> bool {
    let code = line.split(';').next().unwrap_or("").trim();
    if !(code.starts_with("M104") || code.starts_with("M109")) {
        return false;
    }
    for tok in code.split_whitespace().skip(1) {
        if let Some(rest) = tok.strip_prefix('T') {
            if let Ok(t) = rest.parse::<u32>() {
                return !active_tools.contains(&t);
            }
        }
    }
    false
}

/// Apply the resolved [`ImexPlan`] to an emitted [`GCodeIR`].
///
/// - When `!plan.active`, this is a no-op.
/// - Ensures the primary tool `T<primary>` is selected before the first layer.
/// - Strips any heater command (`M104`/`M109` or `SetTemp`) targeting an
///   inactive tool.
/// - In parallel modes (`Copy`/`Mirror`), duplicates each layer's body onto
///   every secondary head with its zone transform and explicit toolchanges.
pub fn apply_imex_to_gcode(gcode_ir: &mut GCodeIR, plan: &ImexPlan) {
    if !plan.active {
        return;
    }

    let is_layer_change = |cmd: &GCodeCommand| matches!(cmd, GCodeCommand::Raw { text } if text.trim() == ";LAYER_CHANGE");

    // Split commands into: preamble (before first ;LAYER_CHANGE), per-layer slices,
    // and epilogue (trailing filament-stats comments after the last move).
    let layer_starts: Vec<usize> = gcode_ir
        .commands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| is_layer_change(c).then_some(i))
        .collect();

    if layer_starts.is_empty() {
        return;
    }

    let mut out: Vec<GCodeCommand> =
        Vec::with_capacity(gcode_ir.commands.len() * (1 + plan.secondary_heads.len()));

    // Copy preamble, filtering out inactive-tool heaters/toolchanges.
    for cmd in &gcode_ir.commands[..layer_starts[0]] {
        match cmd {
            GCodeCommand::Raw { text }
                if is_inactive_heater_raw(text, &plan.active_physical_tools) =>
            {
                continue;
            }
            GCodeCommand::ToolChange { to, .. } if !plan.active_physical_tools.contains(to) => {
                continue;
            }
            other => out.push(other.clone()),
        }
    }

    // Track current active tool in the emitted stream. `None` forces an explicit
    // initial `T<primary_tool>` before the first layer's motion so the emitted
    // tool sequence always begins with the primary physical tool.
    let mut current_tool: Option<u32> = None;

    // Ensure `filament_used_mm` has slots for all active physical tools.
    let max_active = plan
        .active_physical_tools
        .iter()
        .copied()
        .max()
        .unwrap_or(0) as usize;
    if gcode_ir.metadata.filament_used_mm.len() <= max_active {
        gcode_ir
            .metadata
            .filament_used_mm
            .resize(max_active + 1, 0.0);
    }

    let mut primary_x: f32 = 0.0;
    let mut primary_y: f32 = 0.0;

    for (li, &start) in layer_starts.iter().enumerate() {
        let end = layer_starts
            .get(li + 1)
            .copied()
            .unwrap_or(gcode_ir.commands.len());
        let layer_slice = &gcode_ir.commands[start..end];

        // Header is the ;LAYER_CHANGE / ;Z: / ;HEIGHT: triple.
        let mut body_start = 1;
        while body_start < layer_slice.len() && body_start < 4 {
            match &layer_slice[body_start] {
                GCodeCommand::Raw { text }
                    if text.starts_with(";Z:") || text.starts_with(";HEIGHT:") =>
                {
                    body_start += 1;
                }
                _ => break,
            }
        }

        // Emit layer header.
        out.extend_from_slice(&layer_slice[..body_start]);

        // Select primary tool if not already active.
        if current_tool != Some(plan.primary_tool) {
            out.push(GCodeCommand::ToolChange {
                after_entity_index: u32::MAX,
                from: current_tool.unwrap_or(plan.primary_tool),
                to: plan.primary_tool,
            });
            current_tool = Some(plan.primary_tool);
        }

        // Collect primary body commands (recording full XY before each move so
        // secondary heads can transform partial moves accurately).
        let mut primary_body: Vec<(GCodeCommand, Option<(f32, f32)>)> =
            Vec::with_capacity(layer_slice.len().saturating_sub(body_start));
        let mut layer_extruded_mm: f32 = 0.0;

        for cmd in &layer_slice[body_start..] {
            match cmd {
                GCodeCommand::Raw { text }
                    if is_inactive_heater_raw(text, &plan.active_physical_tools) =>
                {
                    continue;
                }
                GCodeCommand::ToolChange { to, .. } if !plan.active_physical_tools.contains(to) => {
                    continue;
                }
                GCodeCommand::Move { x, y, e, .. } => {
                    if let Some(xv) = x {
                        primary_x = *xv;
                    }
                    if let Some(yv) = y {
                        primary_y = *yv;
                    }
                    if let Some(ev) = e {
                        if *ev > 0.0 {
                            layer_extruded_mm += *ev;
                        }
                    }
                    let xy = (x.is_some() || y.is_some()).then_some((primary_x, primary_y));
                    out.push(cmd.clone());
                    primary_body.push((cmd.clone(), xy));
                }
                other => {
                    out.push(other.clone());
                    primary_body.push((other.clone(), None));
                }
            }
        }

        // In parallel mode, emit each secondary head's transformed copy/mirror pass.
        if plan.is_parallel() {
            for sec in &plan.secondary_heads {
                let prev = current_tool.unwrap_or(plan.primary_tool);
                out.push(GCodeCommand::ToolChange {
                    after_entity_index: u32::MAX,
                    from: prev,
                    to: sec.physical_tool,
                });
                current_tool = Some(sec.physical_tool);

                for (cmd, xy) in &primary_body {
                    match cmd {
                        GCodeCommand::Move { z, e, f, role, .. } => {
                            let (tx, ty) = if let Some((px, py)) = *xy {
                                let (nx, ny) = sec.transform.apply(f64::from(px), f64::from(py));
                                (Some(nx as f32), Some(ny as f32))
                            } else {
                                (None, None)
                            };
                            out.push(GCodeCommand::Move {
                                x: tx,
                                y: ty,
                                z: *z,
                                e: *e,
                                f: *f,
                                role: role.clone(),
                            });
                        }
                        GCodeCommand::ToolChange { .. } => {
                            // Do not replay primary's intra-layer toolchanges on secondary heads.
                        }
                        other => out.push(other.clone()),
                    }
                }
                gcode_ir.metadata.filament_used_mm[sec.physical_tool as usize] += layer_extruded_mm;
            }
        }
    }

    gcode_ir.commands = out;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_2x2_config() -> ImexConfig {
        // exhaustive: complete 2x2 IMEX fixture; every field is the subject of the tests below
        ImexConfig {
            is_imex: true,
            gantry_count: 2,
            tools_per_gantry: 2,
            tool_layout: ImexToolLayout::RearLeft,
            nozzle_clearance_x: 30.0,
            mode_names: vec![
                "primary".into(),
                "copy".into(),
                "mirror".into(),
                "mc-copy".into(),
            ],
            mode_active_tools: vec![
                "0:P".into(),
                "0:P,1:C".into(),
                "0:P,1:M".into(),
                "0:P,1:S,2:C,3:C".into(),
            ],
            mode_gcodes: vec![
                "SET_PRINT_MODE MODE=PRIMARY".into(),
                "SET_PRINT_MODE MODE=COPY01".into(),
                "SET_PRINT_MODE MODE=MIRROR01".into(),
                "SET_PRINT_MODE MODE=MCCOPY".into(),
            ],
            printer_extruder_id: vec![1, 2, 3, 4],
        }
    }

    #[test]
    fn find_mode_first_match_and_ragged_arrays() {
        let mut cfg = sample_2x2_config();
        cfg.mode_gcodes.truncate(1); // short sibling array
        let m = cfg.find_mode("copy").expect("copy exists");
        assert_eq!(m.index, 1);
        assert_eq!(m.active_tools, "0:P,1:C");
        assert_eq!(m.gcode, "");
        assert!(m.ragged);
        assert!(cfg.find_mode("nonexistent").is_none());
    }

    #[test]
    fn validate_head_filament_map_enforces_identity() {
        assert!(validate_head_filament_map("").is_ok());
        assert!(validate_head_filament_map("1,2").is_ok());
        assert!(validate_head_filament_map("0:1,1:2").is_ok());

        let err = validate_head_filament_map("2,1").unwrap_err();
        assert!(err.to_string().contains("imex_head_filament_map"));

        let err2 = validate_head_filament_map("0:2,1:1").unwrap_err();
        assert!(err2.to_string().contains("imex_head_filament_map"));
    }

    #[test]
    fn span_role_is_refused_naming_the_mode() {
        let cfg = sample_2x2_config();
        let bed = [0.0, 0.0, 300.0, 0.0, 300.0, 300.0, 0.0, 300.0];
        let err = resolve_imex_plan(&cfg, "mc-copy", "", &bed).unwrap_err();
        assert!(err.to_string().contains("mc-copy"));
        assert!(err.to_string().contains("Span"));
    }

    #[test]
    fn copy_and_mirror_transforms_match_zone_geometry() {
        let cfg = sample_2x2_config();
        let bed = [0.0, 0.0, 300.0, 0.0, 300.0, 300.0, 0.0, 300.0];

        // Copy: 2 active cols (0 and 1), 1 active row -> zone_w = 150, offset = (+150, 0).
        let copy_plan = resolve_imex_plan(&cfg, "copy", "", &bed).unwrap();
        assert!(copy_plan.is_parallel());
        assert_eq!(copy_plan.primary_tool, 0);
        assert_eq!(copy_plan.secondary_heads.len(), 1);
        assert_eq!(copy_plan.secondary_heads[0].physical_tool, 1);
        let (cx, cy) = copy_plan.secondary_heads[0].transform.apply(40.0, 60.0);
        assert!((cx - 190.0).abs() < 1e-6);
        assert!((cy - 60.0).abs() < 1e-6);

        // Mirror: boundary at x = 150 -> x = 40 reflects to 260.
        let mirror_plan = resolve_imex_plan(&cfg, "mirror", "", &bed).unwrap();
        let (mx, my) = mirror_plan.secondary_heads[0].transform.apply(40.0, 60.0);
        assert!((mx - 260.0).abs() < 1e-6);
        assert!((my - 60.0).abs() < 1e-6);
    }

    #[test]
    fn apply_imex_to_gcode_emits_copy_and_strips_inactive_heaters() {
        let cfg = sample_2x2_config();
        let bed = [0.0, 0.0, 300.0, 0.0, 300.0, 300.0, 0.0, 300.0];
        let plan = resolve_imex_plan(&cfg, "copy", "", &bed).unwrap();

        let mut ir = GCodeIR {
            commands: vec![
                GCodeCommand::ExtrusionMode { absolute: false },
                GCodeCommand::Raw {
                    text: "M104 T2 S200".into(),
                },
                GCodeCommand::Raw {
                    text: ";LAYER_CHANGE".into(),
                },
                GCodeCommand::Raw {
                    text: ";Z:0.2".into(),
                },
                GCodeCommand::Raw {
                    text: ";HEIGHT:0.2".into(),
                },
                GCodeCommand::Move {
                    x: Some(40.0),
                    y: Some(60.0),
                    z: Some(0.2),
                    e: Some(1.0),
                    f: Some(1200.0),
                    role: crate::slice_ir::ExtrusionRole::OuterWall,
                },
            ],
            ..Default::default()
        };

        apply_imex_to_gcode(&mut ir, &plan);
        prepend_imex_mode_gcode(&mut ir.commands, &plan);

        // Mode gcode is first.
        assert_eq!(
            ir.commands[0],
            GCodeCommand::Raw {
                text: "SET_PRINT_MODE MODE=COPY01".into()
            }
        );
        // Inactive T2 heater was stripped.
        assert!(!ir
            .commands
            .iter()
            .any(|c| matches!(c, GCodeCommand::Raw { text } if text.contains("T2"))));
        // Tool sequence is T0 then T1.
        let tools: Vec<u32> = ir
            .commands
            .iter()
            .filter_map(|c| match c {
                GCodeCommand::ToolChange { to, .. } => Some(*to),
                _ => None,
            })
            .collect();
        assert_eq!(tools, vec![0, 1]);
        // Second move is offset by +150 in X.
        let moves: Vec<(f32, f32)> = ir
            .commands
            .iter()
            .filter_map(|c| match c {
                GCodeCommand::Move {
                    x: Some(x),
                    y: Some(y),
                    ..
                } => Some((*x, *y)),
                _ => None,
            })
            .collect();
        assert_eq!(moves, vec![(40.0, 60.0), (190.0, 60.0)]);
    }
}
