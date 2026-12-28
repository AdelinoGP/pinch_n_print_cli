// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: GCodeWriter.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

/// Canonical Klipper `ACCEL_TO_DECEL` percentage (`GCodeWriter.cpp`
/// `set_acceleration_internal` / `set_accel_and_jerk`): unsigned integer
/// division `accel * factor / 100`.
fn accel_to_decel(accel: u32, factor: u32) -> u32 {
    u32::try_from(u64::from(accel) * u64::from(factor) / 100).unwrap_or(u32::MAX)
}

/// The G-code command dialect emitted by the writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GcodeFlavor {
    #[default]
    /// Stock Marlin firmware dialect.
    Marlin,
    /// Marlin 2.x dialect with extended kinematics (M204 P, M205 J, M900 K).
    Marlin2,
    /// Klipper input shaping dialect using `SET_VELOCITY_LIMIT` macros.
    Klipper,
    /// RepRapFirmware (RRF) dialect using `G10`/`M116` for temperature.
    RepRapFirmware,
    /// Repetier dialect using `M201`/`M202`/`M207`/`M233` command forms.
    Repetier,
}

impl GcodeFlavor {
    /// Parse a `GcodeFlavor` from its config-file string form.
    pub fn from_config_str(s: &str) -> Self {
        match s {
            "marlin" => Self::Marlin,
            "marlin2" => Self::Marlin2,
            "klipper" => Self::Klipper,
            "reprapfirmware" => Self::RepRapFirmware,
            "repetier" => Self::Repetier,
            unknown => {
                log::warn!("Unknown gcode_flavor {:?}; defaulting to marlin", unknown);
                Self::default()
            }
        }
    }

    /// Return the config-file string form of this flavor.
    pub fn config_str(&self) -> &'static str {
        match self {
            Self::Marlin => "marlin",
            Self::Marlin2 => "marlin2",
            Self::Klipper => "klipper",
            Self::RepRapFirmware => "reprapfirmware",
            Self::Repetier => "repetier",
        }
    }

    /// Mirrors `GCodeWriter.cpp::set_temperature`.
    pub fn set_temperature(&self, tool: u32, celsius: f32, wait: bool) -> String {
        match self {
            Self::RepRapFirmware => {
                let mut command = format!("G10 P{} S{}\n", tool, celsius);
                if wait {
                    command.push_str("M116\n");
                }
                command
            }
            _ => format!("M{} T{} S{}\n", if wait { 109 } else { 104 }, tool, celsius),
        }
    }

    /// Emit the bed-temperature command (`M140` or `M190` on wait).
    pub fn set_bed_temperature(&self, celsius: f32, wait: bool) -> String {
        format!("M{} S{}\n", if wait { 190 } else { 140 }, celsius)
    }

    /// Mirrors `GCodeWriter.cpp::set_acceleration_internal`.
    ///
    /// `accel_to_decel_factor` is the Klipper `ACCEL_TO_DECEL` percentage:
    /// `Some(factor)` when `accel_to_decel_enable` is true, `None` when the
    /// suffix is disabled. Other flavors ignore it. The percentage uses
    /// canonical integer division (`accel * factor / 100`).
    pub fn set_acceleration(&self, mm_s2: u32, accel_to_decel_factor: Option<u32>) -> String {
        match self {
            Self::Marlin => format!("M204 S{}\n", mm_s2),
            Self::Marlin2 | Self::RepRapFirmware => format!("M204 P{}\n", mm_s2),
            Self::Klipper => {
                let mut line = format!("SET_VELOCITY_LIMIT ACCEL={}", mm_s2);
                if let Some(factor) = accel_to_decel_factor {
                    line.push_str(&format!(
                        " ACCEL_TO_DECEL={}",
                        accel_to_decel(mm_s2, factor)
                    ));
                }
                line.push('\n');
                line
            }
            Self::Repetier => format!("M201 X{} Y{}\n", mm_s2, mm_s2),
        }
    }

    /// Mirrors `GCodeWriter.cpp::set_accel_and_jerk` (Klipper only).
    ///
    /// Emits one combined `SET_VELOCITY_LIMIT` line when acceleration and/or
    /// XY jerk changed, updating the caller-owned dedup state (`last_accel`,
    /// `last_jerk`) only for the values actually written. Returns `None` when
    /// neither changed or when called on a non-Klipper flavor (canonical throws
    /// for that misuse; no emitter path calls it off Klipper).
    ///
    /// Callers clamp `accel` / `jerk` against the machine limits first, matching
    /// `GCodeWriter::set_accel_and_jerk`'s own clamp before this branch.
    pub fn set_accel_and_jerk(
        &self,
        accel: u32,
        jerk: f32,
        accel_to_decel_factor: Option<u32>,
        last_accel: &mut u32,
        last_jerk: &mut f32,
    ) -> Option<String> {
        if !matches!(self, Self::Klipper) {
            return None;
        }
        let mut line = String::from("SET_VELOCITY_LIMIT");
        let mut is_empty = true;
        if accel != 0 && accel != *last_accel {
            line.push_str(&format!(" ACCEL={accel}"));
            if let Some(factor) = accel_to_decel_factor {
                line.push_str(&format!(
                    " ACCEL_TO_DECEL={}",
                    accel_to_decel(accel, factor)
                ));
            }
            *last_accel = accel;
            is_empty = false;
        }
        if jerk > 0.01 && (jerk - *last_jerk).abs() >= 1e-4 {
            line.push_str(&format!(" SQUARE_CORNER_VELOCITY={jerk}"));
            *last_jerk = jerk;
            is_empty = false;
        }
        if is_empty {
            return None;
        }
        line.push('\n');
        Some(line)
    }

    /// Emit the per-flavor travel-acceleration command, or `None` when the
    /// flavor does not support a separate travel acceleration.
    pub fn set_travel_acceleration(&self, mm_s2: u32) -> Option<String> {
        match self {
            Self::Marlin2 | Self::RepRapFirmware => Some(format!("M204 T{}\n", mm_s2)),
            Self::Repetier => Some(format!("M202 X{} Y{}\n", mm_s2, mm_s2)),
            Self::Marlin | Self::Klipper => None,
        }
    }

    /// Mirrors `GCodeWriter.cpp::supports_separate_travel_acceleration`.
    pub fn supports_separate_travel_acceleration(&self) -> bool {
        matches!(self, Self::Repetier | Self::Marlin2 | Self::RepRapFirmware)
    }

    /// Mirrors `GCodeWriter.cpp::set_jerk_xy`: skip values below `0.01` and
    /// near-duplicates of the shared writer state `last_jerk`, clamp the
    /// axis velocity against the positive `max_jerk_x` / `max_jerk_y` machine
    /// limits, and emit the floating-point value without integer rounding.
    pub fn set_jerk_xy(
        &self,
        jerk: f32,
        max_jerk_x: f32,
        max_jerk_y: f32,
        last_jerk: &mut f32,
    ) -> Option<String> {
        if jerk < 0.01 || (jerk - *last_jerk).abs() < 1e-4 {
            return None;
        }
        *last_jerk = jerk;

        // Canonical clamps sequentially against X then Y, so the result is the
        // smallest positive configured axis limit.
        let clamp_xy = |mut value: f32| {
            if max_jerk_x > 0.0 && value > max_jerk_x {
                value = max_jerk_x;
            }
            if max_jerk_y > 0.0 && value > max_jerk_y {
                value = max_jerk_y;
            }
            value
        };

        match self {
            Self::Klipper => Some(format!(
                "SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY={}\n",
                clamp_xy(jerk)
            )),
            Self::Repetier => Some(format!("M207 X{}\n", clamp_xy(jerk))),
            Self::Marlin | Self::Marlin2 | Self::RepRapFirmware => {
                let jerk_x = if max_jerk_x > 0.0 && jerk > max_jerk_x {
                    max_jerk_x
                } else {
                    jerk
                };
                let jerk_y = if max_jerk_y > 0.0 && jerk > max_jerk_y {
                    max_jerk_y
                } else {
                    jerk
                };
                Some(format!("M205 X{jerk_x} Y{jerk_y}\n"))
            }
        }
    }

    /// Mirrors `GCodeWriter.cpp::set_junction_deviation`: Marlin2 only, only
    /// when both the junction deviation and the writer's configured maximum
    /// are positive, clamped to the maximum and formatted with three decimals.
    pub fn set_junction_deviation(&self, jd: f32, max_jd: f32) -> Option<String> {
        if matches!(self, Self::Marlin2) && max_jd > 0.0 && jd > 0.0 {
            let clamped = if jd <= max_jd { jd } else { max_jd };
            Some(format!("M205 J{:.3}\n", clamped))
        } else {
            None
        }
    }

    /// Mirrors `GCodeWriter.cpp::set_input_shaping`.
    ///
    /// `type == "Disable"` normalizes to `axis = 'A'`, `freq = 0`,
    /// `damp = 0`, `type = "Default"` before validation, matching canonical.
    /// Invalid `freq < 0`, `damp < 0 || damp > 1`, or an axis outside
    /// `X`/`Y`/`Z`/`A` returns a named error; unsupported flavors (Marlin
    /// legacy, Repetier) return the canonical runtime error text.
    pub fn set_input_shaping(
        &self,
        axis: char,
        mut damp: f32,
        mut freq: f32,
        shaper_type: &str,
    ) -> Result<Option<String>, String> {
        let mut axis = axis;
        let mut shaper = shaper_type;
        let disable = shaper == "Disable";
        if disable {
            freq = 0.0;
            damp = 0.0;
            axis = 'A';
            shaper = "Default";
        } else if freq < 0.0
            || !(0.0..=1.0).contains(&damp)
            || !matches!(axis, 'X' | 'Y' | 'Z' | 'A')
        {
            return Err(format!(
                "Invalid input shaping parameters: axis={axis}, freq={freq}, damp={damp}"
            ));
        }

        let mut gcode = String::new();
        match self {
            Self::Klipper => {
                let mut params = String::new();
                if !shaper.is_empty() && shaper != "Default" {
                    params.push_str(&format!(" SHAPER_TYPE={shaper}"));
                }
                if axis != 'A' {
                    if freq > 0.0 {
                        params.push_str(&format!(" SHAPER_FREQ_{axis}={freq:.2}"));
                    }
                    if damp > 0.0 {
                        params.push_str(&format!(" DAMPING_RATIO_{axis}={damp:.3}"));
                    }
                } else {
                    if freq > 0.0 || disable {
                        params
                            .push_str(&format!(" SHAPER_FREQ_X={freq:.2} SHAPER_FREQ_Y={freq:.2}"));
                    }
                    if damp > 0.0 || disable {
                        params.push_str(&format!(
                            " DAMPING_RATIO_X={damp:.3} DAMPING_RATIO_Y={damp:.3}"
                        ));
                    }
                }
                if !params.is_empty() {
                    gcode = format!("SET_INPUT_SHAPER{params}");
                }
            }
            Self::RepRapFirmware => {
                let mut params = String::new();
                if !shaper.is_empty() && shaper != "Default" && shaper != "DAA" {
                    params.push_str(&format!(" P\"{shaper}\""));
                }
                if freq > 0.0 || disable {
                    params.push_str(&format!(" F{freq:.2}"));
                }
                if damp > 0.0 || disable {
                    params.push_str(&format!(" S{damp:.3}"));
                }
                if !params.is_empty() {
                    gcode = format!("M593{params}");
                }
            }
            Self::Marlin2 => {
                let mut params = String::new();
                if axis != 'A' {
                    params.push_str(&format!(" {axis}"));
                }
                if freq > 0.0 || disable {
                    params.push_str(&format!(" F{freq:.2}"));
                }
                if damp > 0.0 || disable {
                    params.push_str(&format!(" D{damp:.3}"));
                }
                if !params.is_empty() {
                    gcode = format!("M593{params}");
                }
            }
            Self::Marlin => {
                return Err(
                    "Input shaping is not supported by Marlin < 2.1.2.\nCheck your firmware \
                     version and update your G-code flavor to ´Marlin 2´."
                        .to_string(),
                )
            }
            Self::Repetier => {
                return Err(
                    "Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2."
                        .to_string(),
                )
            }
        }
        if gcode.is_empty() {
            Ok(None)
        } else {
            Ok(Some(format!("{gcode}\n")))
        }
    }

    /// Mirrors `GCodeWriter.cpp::enable_power_loss_recovery`: Marlin2 only
    /// (`M413 S1` / `M413 S0`); `PrinterConfiguration` emits nothing.
    pub fn enable_power_loss_recovery(
        &self,
        mode: slicer_ir::resolved_config::PowerLossRecoveryMode,
    ) -> Option<String> {
        let enable = match mode {
            slicer_ir::resolved_config::PowerLossRecoveryMode::PrinterConfiguration => return None,
            slicer_ir::resolved_config::PowerLossRecoveryMode::Enable => true,
            slicer_ir::resolved_config::PowerLossRecoveryMode::Disable => false,
        };
        match self {
            Self::Marlin2 => Some(format!("M413 S{}\n", if enable { 1 } else { 0 })),
            Self::Marlin | Self::Klipper | Self::RepRapFirmware | Self::Repetier => None,
        }
    }

    /// Mirrors `GCodeWriter.cpp::set_pressure_advance`.
    pub fn set_pressure_advance(&self, pa: f32) -> String {
        match self {
            Self::Klipper => format!("SET_PRESSURE_ADVANCE ADVANCE={:.4}\n", pa),
            Self::RepRapFirmware => format!("M572 D0 S{:.4}\n", pa),
            Self::Repetier => format!("M233 X{:.4} Y{:.4}\n", pa, pa),
            Self::Marlin | Self::Marlin2 => format!("M900 K{:.4}\n", pa),
        }
    }
}
