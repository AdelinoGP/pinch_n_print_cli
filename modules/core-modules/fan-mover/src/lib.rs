// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/FanMover.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Canonical `FanMover` text post-pass (`PostPass::TextPostProcess`).
//!
//! Port of `GCode/FanMover.cpp`: moves part-cooling fan increases earlier by
//! elapsed feedrate time (`fan_speedup_time`), optionally only inside
//! `;TYPE:Overhang wall`, and emits a full-speed kickstart
//! (`fan_kickstart`). Rewritten fan commands go through the
//! `part_cooling_fan_min_pwm` floor and `trunc(255.5 * p / 100)`.
//!
//! The text is split into chunks at `;LAYER_CHANGE` lines; each chunk is
//! processed with `flush = true` so moved commands never cross a layer.

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::collections::VecDeque;

use slicer_ir::ConfigView;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::PostpassModule;

/// Canonical `EPSILON` used by the flush comparison.
const EPSILON: f64 = 1e-4;

/// One buffered G-code line with its elapsed-time weight and fan metadata.
///
/// Port of `BufferData` (`GCode/FanMover.hpp`). `raw` never carries a trailing
/// newline, so every emission appends exactly one.
#[derive(Debug, Clone)]
struct BufferData {
    raw: String,
    time: f32,
    fan_speed: i32,
    is_kickstart: bool,
    x: f32,
    y: f32,
    z: f32,
    e: f32,
    dx: f32,
    dy: f32,
    dz: f32,
    de: f32,
}

impl BufferData {
    fn new(raw: String, time: f32, fan_speed: i32, is_kickstart: bool) -> Self {
        // Canonical constructor intent: avoid double '\n'.
        let raw = if raw.ends_with('\n') {
            raw[..raw.len() - 1].to_string()
        } else {
            raw
        };
        Self {
            raw,
            time,
            fan_speed,
            is_kickstart,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            e: 0.0,
            dx: 0.0,
            dy: 0.0,
            dz: 0.0,
            de: 0.0,
        }
    }

    fn kickstart_only(raw: String, fan_speed: i32) -> Self {
        Self::new(raw, 0.0, fan_speed, true)
    }
}

fn is_whitespace(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

fn is_end_of_gcode_line(byte: u8) -> bool {
    byte == b';' || byte == b'\r' || byte == b'\n' || byte == 0
}

fn is_end_of_word(byte: u8) -> bool {
    is_whitespace(byte) || is_end_of_gcode_line(byte)
}

fn skip_whitespaces(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && is_whitespace(bytes[i]) {
        i += 1;
    }
    i
}

fn skip_word(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && !is_end_of_word(bytes[i]) {
        i += 1;
    }
    i
}

/// `fast_float::from_chars`-style leading number parse: returns the value and
/// the number of consumed bytes.
fn parse_number(text: &str) -> Option<(f64, usize)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    if i < len && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut digits_before = 0;
    while i < len && bytes[i].is_ascii_digit() {
        i += 1;
        digits_before += 1;
    }
    let mut digits_after = 0;
    if i < len && bytes[i] == b'.' {
        i += 1;
        while i < len && bytes[i].is_ascii_digit() {
            i += 1;
            digits_after += 1;
        }
    }
    if digits_before == 0 && digits_after == 0 {
        return None;
    }
    let mut end = i;
    if i < len && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < len && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        let mut exp_digits = 0;
        while j < len && bytes[j].is_ascii_digit() {
            j += 1;
            exp_digits += 1;
        }
        if exp_digits > 0 {
            end = j;
        }
    }
    text[..end].parse::<f64>().ok().map(|value| (value, end))
}

/// `strtod`-style leading number parse (skips leading whitespace).
fn parse_strtod(text: &str) -> Option<f32> {
    let trimmed = text.trim_start_matches([' ', '\t']);
    parse_number(trimmed).map(|(value, _)| value as f32)
}

/// One parsed G-code line (`GCodeReader::GCodeLine`).
struct ParsedLine {
    raw: String,
    command: String,
    has_x: bool,
    has_y: bool,
    has_z: bool,
    has_e: bool,
    has_f: bool,
    x: f32,
    y: f32,
    z: f32,
    e: f32,
    f: f32,
}

fn parse_gcode_line(line: &str) -> ParsedLine {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let cmd_start = skip_whitespaces(bytes, 0);
    let cmd_end = skip_word(bytes, cmd_start);
    let command = line[cmd_start..cmd_end].to_string();
    let mut parsed = ParsedLine {
        raw: line.to_string(),
        command,
        has_x: false,
        has_y: false,
        has_z: false,
        has_e: false,
        has_f: false,
        x: 0.0,
        y: 0.0,
        z: 0.0,
        e: 0.0,
        f: 0.0,
    };
    let mut i = cmd_end;
    while i < len && !is_end_of_gcode_line(bytes[i]) {
        i = skip_whitespaces(bytes, i);
        if i >= len || is_end_of_gcode_line(bytes[i]) {
            break;
        }
        let axis = bytes[i] as char;
        let recognized = matches!(axis, 'X' | 'Y' | 'Z' | 'F' | 'I' | 'J' | 'E' | 'P');
        let unknown_upper = axis.is_ascii_uppercase();
        if recognized || unknown_upper {
            let num_start = i + 1;
            let parsed_number = parse_number(&line[num_start..]);
            if let Some((value, consumed)) = parsed_number {
                let word_end = num_start + consumed;
                if word_end >= len || is_end_of_word(bytes[word_end]) {
                    if recognized {
                        let v = value as f32;
                        match axis {
                            'X' => {
                                parsed.has_x = true;
                                parsed.x = v;
                            }
                            'Y' => {
                                parsed.has_y = true;
                                parsed.y = v;
                            }
                            'Z' => {
                                parsed.has_z = true;
                                parsed.z = v;
                            }
                            'E' => {
                                parsed.has_e = true;
                                parsed.e = v;
                            }
                            'F' => {
                                parsed.has_f = true;
                                parsed.f = v;
                            }
                            _ => {}
                        }
                    }
                    i = word_end;
                    continue;
                }
            }
            i = skip_word(bytes, i);
        } else {
            i = skip_word(bytes, i);
        }
    }
    parsed
}

/// Canonical `get_axis_value`: find `" <axis>"` anywhere in the line and parse
/// the leading number after it (`strtod`).
fn get_axis_value(line: &str, axis: char) -> Option<f32> {
    let pattern = format!(" {axis}");
    let found = line.find(&pattern)?;
    parse_strtod(&line[found + 2..])
}

/// Canonical `get_fan_speed`: `M106` with no `P` or `P1` returns its `S` value;
/// `M107`/`M127` return 0; everything else returns -1 (ignored).
fn get_fan_speed(line: &str) -> i32 {
    if line.starts_with("M106") {
        if let Some(p) = get_axis_value(line, 'P') {
            if (p as f64) != 1.0 {
                return -1;
            }
        }
        match get_axis_value(line, 'S') {
            Some(s) => s.trunc() as i32,
            // Canonical casts NaN to int16 -> negative on x86, i.e. ignored.
            None => -1,
        }
    } else if line.starts_with("M107") || line.starts_with("M127") {
        0
    } else {
        -1
    }
}

/// Canonical `change_axis_value`: replace the `<axis>` token's value with
/// `new_value` formatted with fixed `decimal_digits` precision.
fn change_axis_value(line: &mut String, axis: char, new_value: f32, decimal_digits: usize) {
    let pattern = format!(" {axis}");
    let Some(found) = line.find(&pattern) else {
        return;
    };
    let pos = found + 2;
    if pos > line.len() {
        return;
    }
    let start_search = (pos + 1).min(line.len());
    let space = line[start_search..].find(' ').map(|i| start_search + i);
    let semi = line[start_search..].find(';').map(|i| start_search + i);
    let end = match (space, semi) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => line.len(),
    };
    let rendered = format!("{:.*}", decimal_digits, f64::from(new_value));
    line.replace_range(pos..end, &rendered);
}

fn append_line_with_newline(output: &mut String, text: &str) {
    output.push_str(text);
    if !text.ends_with('\n') {
        output.push('\n');
    }
}

/// The FanMover module.
pub struct FanMover {
    nb_seconds_delay: f32,
    relative_e: bool,
    only_overhangs: bool,
    kickstart: f32,
    min_pwm: i32,
    // GCodeReader state (persists across chunks).
    pos_x: f32,
    pos_y: f32,
    pos_z: f32,
    pos_e: f32,
    // FanMover state.
    current_role_overhang: bool,
    current_speed: f64,
    is_custom_gcode: bool,
    front_buffer_fan_speed: i32,
    back_buffer_fan_speed: i32,
    current_kickstart: BufferData,
    buffer: VecDeque<BufferData>,
    buffer_time_size: f64,
    output: String,
}

impl FanMover {
    /// Canonical `GCodeWriter::set_fan` for the default flavor, with the
    /// `part_cooling_fan_min_pwm` percent floor. Returns the command with a
    /// trailing newline (matching `GCodeWriter::set_fan`).
    fn set_fan(&self, speed: i32) -> String {
        let mut speed = speed;
        if speed > 0 && self.min_pwm > 0 && speed < self.min_pwm {
            speed = self.min_pwm;
        }
        if speed == 0 {
            "M106 S0\n".to_string()
        } else {
            let s = (255.5 * f64::from(speed) / 100.0) as u32;
            format!("M106 S{s}\n")
        }
    }

    fn put_in_buffer(&mut self, data: BufferData) -> usize {
        self.buffer_time_size += f64::from(data.time);
        self.buffer.push_back(data);
        self.buffer.len() - 1
    }

    fn remove_from_buffer(&mut self, index: usize) -> BufferData {
        let removed = self.buffer.remove(index).expect("buffer index in range");
        self.buffer_time_size -= f64::from(removed.time);
        removed
    }

    /// Canonical `FanMover::_remove_slow_fan`.
    fn remove_slow_fan(&mut self, min_speed: i32, past_sec: f32) {
        let mut past = past_sec;
        let mut index = 0;
        while index < self.buffer.len() && past > 0.0 {
            past -= self.buffer[index].time;
            if self.buffer[index].fan_speed >= 0 && self.buffer[index].fan_speed < min_speed {
                self.remove_from_buffer(index);
            } else {
                index += 1;
            }
        }
    }

    /// Canonical `FanMover::_put_in_middle_G1`.
    fn put_in_middle_g1(&mut self, index: usize, nb_sec: f32, line_to_write: BufferData) {
        let item_time = self.buffer[index].time;
        if nb_sec > item_time * 0.9 {
            self.buffer.insert(index + 1, line_to_write);
        } else if nb_sec < item_time * 0.1 {
            self.buffer.insert(index, line_to_write);
        } else {
            let raw = self.buffer[index].raw.clone();
            if raw.len() > 2
                && raw.as_bytes()[0] == b'G'
                && raw.as_bytes()[1] == b'1'
                && raw.as_bytes()[2] == b' '
            {
                let item = self.buffer[index].clone();
                let percent = nb_sec / item.time;
                let mut before = item.clone();
                before.time *= percent;
                let mut item = item;
                item.time *= 1.0 - percent;
                if item.dx != 0.0 {
                    before.dx = item.dx * percent;
                    item.x += before.dx;
                    item.dx *= 1.0 - percent;
                    change_axis_value(&mut before.raw, 'X', before.x + before.dx, 3);
                }
                if item.dy != 0.0 {
                    before.dy = item.dy * percent;
                    item.y += before.dy;
                    item.dy *= 1.0 - percent;
                    change_axis_value(&mut before.raw, 'Y', before.y + before.dy, 3);
                }
                if item.dz != 0.0 {
                    before.dz = item.dz * percent;
                    item.z += before.dz;
                    item.dz *= 1.0 - percent;
                    change_axis_value(&mut before.raw, 'Z', before.z + before.dz, 3);
                }
                if item.de != 0.0 {
                    if self.relative_e {
                        before.de = item.de * percent;
                        change_axis_value(&mut before.raw, 'E', before.de, 5);
                        item.de *= 1.0 - percent;
                        change_axis_value(&mut item.raw, 'E', item.de, 5);
                    } else {
                        before.de = item.de * percent;
                        item.e += before.de;
                        item.de *= 1.0 - percent;
                        change_axis_value(&mut before.raw, 'E', before.e + before.de, 5);
                    }
                }
                self.buffer[index] = item;
                self.buffer.insert(index, before);
                self.buffer.insert(index + 1, line_to_write);
            } else {
                self.buffer.insert(index, line_to_write);
            }
        }
    }

    /// Canonical `FanMover::_print_in_middle_G1`.
    fn print_in_middle_g1(&mut self, front_index: usize, nb_sec: f32, line_to_write: &str) {
        let item_time = self.buffer[front_index].time;
        if nb_sec < item_time * 0.1 {
            append_line_with_newline(&mut self.output, line_to_write);
            self.output.push_str(&self.buffer[front_index].raw);
            self.output.push('\n');
        } else if nb_sec > item_time * 0.9 {
            self.output.push_str(&self.buffer[front_index].raw);
            self.output.push('\n');
            append_line_with_newline(&mut self.output, line_to_write);
        } else {
            let raw = self.buffer[front_index].raw.clone();
            if raw.len() > 2
                && raw.as_bytes()[0] == b'G'
                && raw.as_bytes()[1] == b'1'
                && raw.as_bytes()[2] == b' '
            {
                let item = self.buffer[front_index].clone();
                let percent = nb_sec / item.time;
                let mut before = item.raw.clone();
                let mut after = item.raw.clone();
                if item.dx != 0.0 {
                    change_axis_value(&mut before, 'X', item.x + item.dx * percent, 3);
                }
                if item.dy != 0.0 {
                    change_axis_value(&mut before, 'Y', item.y + item.dy * percent, 3);
                }
                if item.dz != 0.0 {
                    change_axis_value(&mut before, 'Z', item.z + item.dz * percent, 3);
                }
                if item.de != 0.0 {
                    if self.relative_e {
                        change_axis_value(&mut before, 'E', item.de * percent, 5);
                        change_axis_value(&mut after, 'E', item.de * (1.0 - percent), 5);
                    } else {
                        change_axis_value(&mut before, 'E', item.e + item.de * percent, 5);
                    }
                }
                self.output.push_str(&before);
                self.output.push('\n');
                append_line_with_newline(&mut self.output, line_to_write);
                self.output.push_str(&after);
                self.output.push('\n');
            } else {
                append_line_with_newline(&mut self.output, line_to_write);
                self.output.push_str(&raw);
                self.output.push('\n');
            }
        }
    }

    /// Process one parsed line (canonical `FanMover::_process_gcode_line`).
    fn process_gcode_line(&mut self, line: &ParsedLine) {
        let mut need_flush = false;
        let mut time: f64 = 0.0;
        let mut fan_speed: i32 = -1;
        let raw = &line.raw;
        let cmd = &line.command;

        if cmd.len() > 1 {
            if line.has_f {
                self.current_speed = f64::from(line.f / 60.0_f32);
            }
            match cmd.as_bytes()[0].to_ascii_uppercase() {
                b'G' => {
                    let command_number =
                        parse_number(&cmd[1..]).map(|(v, _)| v as i64).unwrap_or(0);
                    if command_number == 1 || command_number == 0 {
                        let distx = if line.has_x { line.x - self.pos_x } else { 0.0 };
                        let disty = if line.has_y { line.y - self.pos_y } else { 0.0 };
                        let distz = if line.has_z { line.z - self.pos_z } else { 0.0 };
                        let mut dist = f64::from(distx) * f64::from(distx)
                            + f64::from(disty) * f64::from(disty)
                            + f64::from(distz) * f64::from(distz);
                        if dist > 0.0 {
                            dist = dist.sqrt();
                            time = dist / self.current_speed;
                        }
                    }
                }
                b'M' => {
                    if cmd == "M82" {
                        self.relative_e = false;
                    } else if cmd == "M83" {
                        self.relative_e = true;
                    }
                    fan_speed = get_fan_speed(raw);
                    if fan_speed >= 0 {
                        let fan_baseline = 255.0_f64;
                        // Canonical `fan_speed = 100 * fan_speed / fan_baseline;`
                        // assigns the double to int16, truncating toward zero.
                        fan_speed = (100.0 * f64::from(fan_speed) / fan_baseline) as i32;
                        // Speed change: stop kickstart reverting if any.
                        self.current_kickstart.time = -1.0;
                        if !self.is_custom_gcode {
                            if self.back_buffer_fan_speed < fan_speed {
                                if self.nb_seconds_delay > 0.0
                                    && (!self.only_overhangs || self.current_role_overhang)
                                {
                                    // Don't put this command in the queue.
                                    time = -1.0;
                                    if self.kickstart > 0.0
                                        && fan_speed > self.front_buffer_fan_speed
                                    {
                                        if self.current_kickstart.time > 0.0 {
                                            self.current_kickstart.time = -1.0;
                                        }
                                        self.remove_slow_fan(
                                            fan_speed,
                                            (self.buffer_time_size + 1.0) as f32,
                                        );
                                        self.remove_slow_fan(255, self.kickstart);
                                        let print_at_front = !self.buffer.is_empty()
                                            && (self.buffer_time_size
                                                - f64::from(self.buffer[0].time) * 0.1)
                                                > f64::from(self.nb_seconds_delay);
                                        if print_at_front {
                                            let kb = self.set_fan(100);
                                            let nb_sec = (self.buffer_time_size
                                                - f64::from(self.nb_seconds_delay))
                                                as f32;
                                            self.print_in_middle_g1(0, nb_sec, &kb);
                                            self.remove_from_buffer(0);
                                        } else {
                                            let kb = self.set_fan(100);
                                            self.output.push_str(&kb);
                                        }
                                        let kickstart_duration = self.kickstart
                                            * (fan_speed - self.front_buffer_fan_speed) as f32
                                            / 100.0;
                                        let mut time_count = kickstart_duration;
                                        let mut placed = false;
                                        let mut idx = 0;
                                        while idx < self.buffer.len() && time_count > 0.0 {
                                            time_count -= self.buffer[idx].time;
                                            if time_count < 0.0 {
                                                let nb_sec = self.buffer[idx].time + time_count;
                                                // Canonical copies the original
                                                // target line verbatim into the
                                                // buffer; only a decreasing
                                                // kickstart is rewritten at flush.
                                                let data = BufferData::new(
                                                    line.raw.clone(),
                                                    0.0,
                                                    fan_speed,
                                                    true,
                                                );
                                                self.put_in_middle_g1(idx, nb_sec, data);
                                                placed = true;
                                                break;
                                            }
                                            idx += 1;
                                        }
                                        if !placed && time_count > 0.0 {
                                            self.current_kickstart.fan_speed = fan_speed;
                                            self.current_kickstart.time = time_count;
                                            self.current_kickstart.raw = line.raw.clone();
                                        }
                                        self.front_buffer_fan_speed = fan_speed;
                                    } else {
                                        self.remove_slow_fan(
                                            fan_speed,
                                            (self.buffer_time_size + 1.0) as f32,
                                        );
                                        let print_at_front = !self.buffer.is_empty()
                                            && (self.buffer_time_size
                                                - f64::from(self.buffer[0].time) * 0.1)
                                                > f64::from(self.nb_seconds_delay);
                                        if print_at_front {
                                            let nb_sec = (self.buffer_time_size
                                                - f64::from(self.nb_seconds_delay))
                                                as f32;
                                            self.print_in_middle_g1(0, nb_sec, raw);
                                            self.remove_from_buffer(0);
                                        } else {
                                            self.output.push_str(raw);
                                            self.output.push('\n');
                                        }
                                        self.front_buffer_fan_speed = fan_speed;
                                    }
                                } else if self.kickstart <= 0.0 {
                                    // Nothing to do; printed through the buffer.
                                } else if self.current_kickstart.time > 0.0 {
                                    if self.back_buffer_fan_speed >= fan_speed {
                                        self.current_kickstart.time = -1.0;
                                    } else {
                                        let kickstart_duration = self.kickstart
                                            * (fan_speed - self.back_buffer_fan_speed) as f32
                                            / 100.0;
                                        self.current_kickstart.fan_speed = fan_speed;
                                        self.current_kickstart.time += kickstart_duration;
                                        self.current_kickstart.raw = line.raw.clone();
                                        time = -1.0;
                                    }
                                } else if self.back_buffer_fan_speed < fan_speed - 10 {
                                    time = -1.0;
                                    let kickstart_duration = self.kickstart
                                        * (fan_speed - self.back_buffer_fan_speed) as f32
                                        / 100.0;
                                    let kick = self.set_fan(100);
                                    self.put_in_buffer(BufferData::kickstart_only(kick, fan_speed));
                                    self.current_kickstart.fan_speed = fan_speed;
                                    self.current_kickstart.time = kickstart_duration;
                                    self.current_kickstart.raw = line.raw.clone();
                                }
                            }
                            self.back_buffer_fan_speed = fan_speed;
                        } else {
                            need_flush = true;
                        }
                    }
                }
                _ => {}
            }
            // `_process_T` only tracks the current extruder, which no fan
            // decision in this port reads.
        } else if !raw.is_empty() && raw.as_bytes()[0] == b';' {
            if raw.len() > 10 && raw.starts_with(";TYPE:") {
                let extrusion_string = &raw[6..];
                self.current_role_overhang = matches!(
                    extrusion_string.trim(),
                    "Overhang wall" | "Overhang perimeter"
                );
            }
            if raw.starts_with("; custom gcode") {
                self.is_custom_gcode = !raw.starts_with("; custom gcode end");
            }
        }

        if time >= 0.0 {
            let e_before = if self.relative_e { 0.0 } else { self.pos_e };
            let data = BufferData::new(raw.clone(), time as f32, fan_speed, false);
            self.put_in_buffer(data);
            // Position/delta capture matches canonical callback-before-update
            // `reader.x()/dist_X(reader)` ordering.
            let idx = self.buffer.len() - 1;
            if line.has_x {
                self.buffer[idx].x = self.pos_x;
                self.buffer[idx].dx = line.x - self.pos_x;
            }
            if line.has_y {
                self.buffer[idx].y = self.pos_y;
                self.buffer[idx].dy = line.y - self.pos_y;
            }
            if line.has_z {
                self.buffer[idx].z = self.pos_z;
                self.buffer[idx].dz = line.z - self.pos_z;
            }
            if line.has_e {
                self.buffer[idx].e = e_before;
                if self.relative_e {
                    self.buffer[idx].de = line.e;
                } else {
                    self.buffer[idx].de = line.e - self.pos_e;
                }
            }

            if self.current_kickstart.time > 0.0 && time > 0.0 {
                self.current_kickstart.time -= time as f32;
                if self.current_kickstart.time < 0.0 {
                    let nb_sec = (time + f64::from(self.current_kickstart.time)) as f32;
                    let raw_kick = self.current_kickstart.raw.clone();
                    let fan_kick = self.current_kickstart.fan_speed;
                    let data = BufferData::new(raw_kick, 0.0, fan_kick, true);
                    let last_index = self.buffer.len() - 1;
                    self.put_in_middle_g1(last_index, nb_sec, data);
                }
            }
        }

        if time >= 0.0 {
            while !self.buffer.is_empty()
                && (need_flush
                    || self.buffer_time_size - f64::from(self.buffer[0].time)
                        > f64::from(self.nb_seconds_delay) - EPSILON)
            {
                let front = self.buffer[0].clone();
                if front.fan_speed < 0
                    || front.fan_speed != self.front_buffer_fan_speed
                    || front.is_kickstart
                {
                    if front.is_kickstart && front.fan_speed < self.front_buffer_fan_speed {
                        let cmd = self.set_fan(front.fan_speed);
                        self.output.push_str(&cmd);
                        self.front_buffer_fan_speed = front.fan_speed;
                    } else {
                        self.output.push_str(&front.raw);
                        self.output.push('\n');
                        if front.fan_speed >= 0 {
                            self.front_buffer_fan_speed = front.fan_speed;
                        }
                    }
                }
                self.remove_from_buffer(0);
            }
        }

        // Parser coordinate update (canonical `GCodeReader::update_coordinates`).
        if matches!(cmd.as_str(), "G0" | "G1" | "G2" | "G3" | "G92") {
            if line.has_x {
                self.pos_x = line.x;
            }
            if line.has_y {
                self.pos_y = line.y;
            }
            if line.has_z {
                self.pos_z = line.z;
            }
            if line.has_e {
                self.pos_e = line.e;
            }
        }
    }

    /// A fresh mutable mover carrying this configuration's validated state.
    fn fresh_state(&self) -> Self {
        Self {
            nb_seconds_delay: self.nb_seconds_delay,
            relative_e: false,
            only_overhangs: self.only_overhangs,
            kickstart: self.kickstart,
            min_pwm: self.min_pwm,
            pos_x: 0.0,
            pos_y: 0.0,
            pos_z: 0.0,
            pos_e: 0.0,
            current_role_overhang: false,
            current_speed: 1000.0 / 60.0,
            is_custom_gcode: false,
            front_buffer_fan_speed: 0,
            back_buffer_fan_speed: 0,
            current_kickstart: BufferData::new(String::new(), -1.0, 0, false),
            buffer: VecDeque::new(),
            buffer_time_size: 0.0,
            output: String::new(),
        }
    }

    /// Canonical `FanMover::process_gcode` on one chunk with `flush = true`.
    fn process_chunk(&mut self, chunk: &str) -> String {
        self.output.clear();
        self.buffer_time_size = 0.0;
        for data in &self.buffer {
            self.buffer_time_size += f64::from(data.time);
        }
        for line_text in chunk.lines() {
            let parsed = parse_gcode_line(line_text);
            self.process_gcode_line(&parsed);
        }
        if !chunk.is_empty() && !chunk.ends_with('\n') {
            // `lines()` already yields the final unterminated line.
        }
        // flush = true
        while let Some(front) = self.buffer.pop_front() {
            self.output.push_str(&front.raw);
            self.output.push('\n');
            if front.fan_speed >= 0 {
                self.front_buffer_fan_speed = front.fan_speed;
            }
            self.buffer_time_size -= f64::from(front.time);
        }
        std::mem::take(&mut self.output)
    }
}

/// Split text into canonical chunks: the prefix before the first
/// `;LAYER_CHANGE` line, then each `;LAYER_CHANGE`-started block.
fn split_chunks(gcode_text: &str) -> Vec<&str> {
    let mut chunks = Vec::new();
    let mut chunk_start = 0usize;
    let mut search_from = 0usize;
    while let Some(rel) = gcode_text[search_from..].find(";LAYER_CHANGE") {
        let pos = search_from + rel;
        let at_line_start = pos == 0 || gcode_text.as_bytes()[pos - 1] == b'\n';
        if at_line_start {
            if pos > chunk_start {
                chunks.push(&gcode_text[chunk_start..pos]);
            } else if chunks.is_empty() && pos == chunk_start {
                // A leading ;LAYER_CHANGE starts the first layer chunk.
            }
            chunk_start = pos;
        }
        search_from = pos + 1;
    }
    if chunk_start < gcode_text.len() {
        chunks.push(&gcode_text[chunk_start..]);
    }
    chunks
}

// Note: `#[slicer_module]` expands to export glue on wasm32 + native entry.
#[slicer_module]
impl PostpassModule for FanMover {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let fan_speedup_time = config.require_float("fan_speedup_time")? as f32;
        let fan_speedup_overhangs = config.require_bool("fan_speedup_overhangs")?;
        let fan_kickstart = config.require_float("fan_kickstart")? as f32;
        let part_cooling_fan_min_pwm = config.require_int("part_cooling_fan_min_pwm")? as i32;
        let raw_delay = fan_speedup_time.abs();
        let nb_seconds_delay = if raw_delay > 0.0 {
            raw_delay.max(0.01)
        } else {
            0.0
        };
        Ok(Self {
            nb_seconds_delay,
            relative_e: false,
            only_overhangs: fan_speedup_overhangs,
            kickstart: fan_kickstart,
            min_pwm: if part_cooling_fan_min_pwm > 0 {
                part_cooling_fan_min_pwm
            } else {
                0
            },
            pos_x: 0.0,
            pos_y: 0.0,
            pos_z: 0.0,
            pos_e: 0.0,
            current_role_overhang: false,
            current_speed: 1000.0 / 60.0,
            is_custom_gcode: false,
            front_buffer_fan_speed: 0,
            back_buffer_fan_speed: 0,
            current_kickstart: BufferData::new(String::new(), -1.0, 0, false),
            buffer: VecDeque::new(),
            buffer_time_size: 0.0,
            output: String::new(),
        })
    }

    fn run_text_postprocess(
        &self,
        gcode_text: &str,
        _config: &ConfigView,
    ) -> Result<String, ModuleError> {
        if self.nb_seconds_delay == 0.0 && self.kickstart <= 0.0 {
            return Ok(gcode_text.to_string());
        }
        let mut mover = self.fresh_state();
        let mut result = String::new();
        for chunk in split_chunks(gcode_text) {
            result.push_str(&mover.process_chunk(chunk));
        }
        Ok(result)
    }
}
