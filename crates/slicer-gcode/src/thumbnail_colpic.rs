// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/Thumbnails.cpp
// (compress_thumbnail_colpic, ADList0, Byte8bitEncode, ColPicEncode,
// ColPic_EncodeStr) and src/libslic3r/GCode/Thumbnails.hpp
// (export_thumbnails_to_file, ColPic framing)
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

//! QIDI "ColPic" thumbnail codec.
//!
//! The payload is a `ColPicHead3` header, an RGB565 palette and a run-length
//! stream, packed into printable characters and written on one comment line:
//! `;gimage:` for the first ColPic thumbnail of a file, `;simage:` for each
//! later one.
//!
//! Deviations from canonical `compress_thumbnail_colpic`:
//!
//! - No vertical flip (AC-6). Canonical flips a bottom-up GL buffer; the source
//!   here is a top-down decoded PNG.
//! - An image over the 512px cap is resampled to the capped size. Canonical
//!   re-reads the unscaled buffer with the capped row width.

use crate::thumbnail::ThumbnailError;

/// Maximum pixel dimension for a ColPic thumbnail (canonical 512px cap).
const MAX_DIM: u32 = 512;

/// Maximum palette size (canonical `ColPicEncode`).
const MAX_COLORS: usize = 1024;

/// `ColPicHead3::mark`.
const HEADER_MARK: u32 = 0x05DD_C33C;

/// RGB565 of the (46, 51, 72) background canonical paints under alpha-0 pixels.
const TRANSPARENT_COLOR: u16 = to_rgb565(46, 51, 72);

/// Encode an RGBA image as the ColPic G-code comment of a file's first ColPic
/// thumbnail (`;gimage:`).
///
/// Applies the 512px aspect-preserved cap. Does not flip vertically (AC-6).
pub fn encode_colpic(rgba: &image::RgbaImage) -> Result<String, ThumbnailError> {
    encode_colpic_framed(rgba, true)
}

/// [`encode_colpic`] with the tag chosen by position: `;gimage:` when `first`,
/// `;simage:` otherwise (canonical `export_thumbnails_to_file`).
pub(crate) fn encode_colpic_framed(
    rgba: &image::RgbaImage,
    first: bool,
) -> Result<String, ThumbnailError> {
    let (used_w, used_h) = capped_dims(rgba.width(), rgba.height());
    let data = if (used_w, used_h) == rgba.dimensions() {
        colpic_encode_str(colpic_encode(rgba))
    } else {
        colpic_encode_str(colpic_encode(&image::imageops::resize(
            rgba,
            used_w,
            used_h,
            image::imageops::FilterType::CatmullRom,
        )))
    };
    let tag = if first { "gimage" } else { "simage" };
    Ok(format!("\n\n;{tag}:{data}\n\n"))
}

/// Compute the aspect-preserved dimensions after the 512px cap.
///
/// Port of the cap logic in `compress_thumbnail_colpic`: the longer side is
/// clamped to `MAX_DIM` and the other is truncated. The shorter side is kept at
/// 1 or more so the resample stays valid.
fn capped_dims(w: u32, h: u32) -> (u32, u32) {
    if w <= MAX_DIM && h <= MAX_DIM {
        return (w, h);
    }
    let aspect = f64::from(w) / f64::from(h);
    if aspect > 1.0 {
        (MAX_DIM, ((f64::from(MAX_DIM) / aspect) as u32).max(1))
    } else {
        (((f64::from(MAX_DIM) * aspect) as u32).max(1), MAX_DIM)
    }
}

/// Encode an RGBA image into the full ColPic G-code comment string, also
/// returning the dimensions actually used after the 512px cap (pure-output proof
/// of the resize, used by tests).
pub fn encode_colpic_with_capped_dims(
    rgba: &image::RgbaImage,
) -> Result<(String, u32, u32), ThumbnailError> {
    let (w, h) = capped_dims(rgba.width(), rgba.height());
    Ok((encode_colpic(rgba)?, w, h))
}

/// Convert an RGB pixel to a 16-bit RGB565 color value.
#[inline]
const fn to_rgb565(r: u8, g: u8, b: u8) -> u16 {
    (((r >> 3) as u16) << 11) | (((g >> 2) as u16) << 5) | ((b >> 3) as u16)
}

/// Palette entry mirroring canonical `U16HEAD`: a 16-bit color and its
/// occurrence count.
#[derive(Clone, Copy)]
struct PaletteEntry {
    color: u16,
    qty: usize,
}

/// Port of `ADList0` over the whole image, followed by the insertion sort in
/// `ColPicEncode`: most frequent first, and among equal counts the color seen
/// later comes first. Counting stops once the list is full.
///
/// Canonical's nearest-color merge after the sort cannot run, because
/// `ADList0` never grows the list past `MAX_COLORS`.
fn build_palette(pixels: &[u16]) -> Vec<PaletteEntry> {
    let mut list: Vec<PaletteEntry> = Vec::new();
    for &c in pixels {
        if list.len() >= MAX_COLORS {
            break;
        }
        if let Some(e) = list.iter_mut().find(|e| e.color == c) {
            e.qty += 1;
        } else {
            list.push(PaletteEntry { color: c, qty: 1 });
        }
    }
    list.reverse();
    list.sort_by_key(|e| std::cmp::Reverse(e.qty));
    list
}

/// Port of `Byte8bitEncode`: runs of one color, capped at 255, as palette
/// indices. A color missing from the palette is written as index 0.
fn byte8bit_encode(pixels: &[u16], palette: &[PaletteEntry], out: &mut Vec<u8>) {
    let mut i = 0usize;
    let mut last_sid = 0u8;
    while i < pixels.len() {
        let c = pixels[i];
        let run = pixels[i..]
            .iter()
            .take(255)
            .take_while(|&&p| p == c)
            .count();
        let idx = palette.iter().position(|e| e.color == c).unwrap_or(0);
        let tid = (idx % 32) as u8;
        let sid = (idx / 32) as u8;
        if sid != last_sid {
            out.push((7u8 << 5) | sid);
            last_sid = sid;
        }
        if run <= 6 {
            out.push(((run as u8) << 5) | tid);
        } else {
            out.push(tid);
            out.push(run as u8);
        }
        i += run;
    }
}

/// Port of `ColPicEncode` and the pixel conversion of
/// `compress_thumbnail_colpic`: header, palette, then runs.
fn colpic_encode(rgba: &image::RgbaImage) -> Vec<u8> {
    // Row-major, no flip (AC-6).
    let pixels: Vec<u16> = rgba
        .pixels()
        .map(|p| match p[3] {
            0 => TRANSPARENT_COLOR,
            _ => to_rgb565(p[0], p[1], p[2]),
        })
        .collect();
    let palette = build_palette(&pixels);
    let mut runs = Vec::new();
    byte8bit_encode(&pixels, &palette, &mut runs);

    // `ColPicHead3`: encodever 3, res0, oncelistqty, PicW, PicH, mark,
    // ListDataSize, ColorDataSize, res1, res2.
    let mut out = vec![3u8, 0, 0, 0];
    for word in [
        rgba.width(),
        rgba.height(),
        HEADER_MARK,
        (palette.len() * 2) as u32,
        runs.len() as u32,
        0,
        0,
    ] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    for entry in &palette {
        out.extend_from_slice(&entry.color.to_le_bytes());
    }
    out.extend(runs);
    out
}

/// Port of `ColPic_EncodeStr`: zero-pad by 1 to 3 bytes to a multiple of 3 (an
/// aligned stream gets 3), then write every 3 bytes as 4 characters holding 6
/// bits each, offset by 48, with `\` replaced by `~`.
fn colpic_encode_str(mut data: Vec<u8>) -> String {
    let padding = 3 - data.len() % 3;
    data.resize(data.len() + padding, 0);
    let mut out = String::with_capacity(data.len() / 3 * 4);
    for chunk in data.chunks(3) {
        let combined =
            (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        for k in (0..4).rev() {
            let mut ch = ((combined >> (k * 6)) & 0x3F) as u8 + 48;
            if ch == b'\\' {
                ch = b'~';
            }
            out.push(ch as char);
        }
    }
    out
}
