//! TDD test slice for packet 173 — thumbnail multi-format parsing.

use slicer_gcode::{
    decode_base64, encode_base64, encode_btt_tft, encode_colpic, encode_colpic_with_capped_dims,
    parse_thumbnails_key, render_thumbnail_entries, serialize_thumbnail_block, RenderedThumbnail,
    ThumbnailBody, ThumbnailFormat, ThumbnailSpec,
};

/// Build a solid `width x height` RGBA image with the given fill color (per pixel
/// a constant color keeps ColPic runs long and deterministic).
fn solid_rgba(width: u32, height: u32, r: u8, g: u8, b: u8) -> image::RgbaImage {
    image::RgbaImage::from_pixel(width, height, image::Rgba([r, g, b, 255]))
}

/// Build a small PNG byte buffer from an `RgbaImage` (used as `source_png`).
fn png_bytes(img: &image::RgbaImage) -> Vec<u8> {
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    buf
}

#[test]
fn parse_thumbnails_key_accepts_multi_entry_png() {
    let specs = parse_thumbnails_key("48x48/PNG,300x300/PNG").unwrap();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].width, 48);
    assert_eq!(specs[0].height, 48);
    assert!(matches!(specs[0].format, ThumbnailFormat::Png));
    assert_eq!(specs[1].width, 300);
    assert_eq!(specs[1].height, 300);
    assert!(matches!(specs[1].format, ThumbnailFormat::Png));
}

#[test]
fn parse_thumbnails_key_case_insensitive_ext() {
    let specs =
        parse_thumbnails_key("32x32/jpg,32x32/JpeG,32x32/BTT_TFT,32x32/COLPIC,32x32/QOI").unwrap();
    assert_eq!(specs.len(), 5);
    assert!(matches!(specs[0].format, ThumbnailFormat::Jpg));
    assert!(matches!(specs[1].format, ThumbnailFormat::Jpg));
    assert!(matches!(specs[2].format, ThumbnailFormat::BttTft));
    assert!(matches!(specs[3].format, ThumbnailFormat::ColPic));
    assert!(matches!(specs[4].format, ThumbnailFormat::Qoi));
}

#[test]
fn parse_thumbnails_key_rejects_malformed_wxh_no_h() {
    let err = parse_thumbnails_key("48x/PNG").unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("48x/PNG"),
        "error Display missing token: {msg}"
    );
}

#[test]
fn parse_thumbnails_key_rejects_missing_ext() {
    let err = parse_thumbnails_key("48x48").unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("48x48"), "error Display missing token: {msg}");
}

#[test]
fn parse_thumbnails_key_rejects_unknown_ext() {
    let err = parse_thumbnails_key("48x48/BMP").unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("48x48/BMP"),
        "error Display missing token: {msg}"
    );
}

#[test]
fn parse_thumbnails_key_accepts_single_entry() {
    let specs = parse_thumbnails_key("16x16/PNG").unwrap();
    assert_eq!(specs.len(), 1);
    assert_eq!(specs[0].width, 16);
    assert_eq!(specs[0].height, 16);
    assert!(matches!(specs[0].format, ThumbnailFormat::Png));
}

#[test]
fn thumbnail_format_tag_strings() {
    assert_eq!(ThumbnailFormat::Png.tag(), "thumbnail");
    assert_eq!(ThumbnailFormat::Jpg.tag(), "thumbnail_JPG");
    assert_eq!(ThumbnailFormat::Qoi.tag(), "thumbnail_QOI");
    assert_eq!(ThumbnailFormat::BttTft.tag(), "thumbnail_BIQU");
    assert_eq!(ThumbnailFormat::ColPic.tag(), "thumbnail_QIDI");
}

#[test]
fn parse_thumbnails_key_empty_string_yields_empty() {
    let specs = parse_thumbnails_key("").unwrap();
    assert!(specs.is_empty());
}

#[test]
fn parse_thumbnails_key_trims_whitespace() {
    // note: design.md lists whitespace handling as FWD. We trim around each
    // comma-separated entry and its components so surrounding spaces are tolerated.
    let specs = parse_thumbnails_key(" 16x16/PNG , 32x32/PNG ").unwrap();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].width, 16);
    assert_eq!(specs[0].height, 16);
    assert!(matches!(specs[0].format, ThumbnailFormat::Png));
    assert_eq!(specs[1].width, 32);
    assert_eq!(specs[1].height, 32);
    assert!(matches!(specs[1].format, ThumbnailFormat::Png));
}

// ---- packet 173 Step 2: Orca-parseable per-entry wire framing ----

/// Pins the base64 encoder behind the framed bodies, then the framing itself.
#[test]
fn serialize_thumbnail_block_single_png_entry_framing() {
    // RFC 4648 §10 vectors through the public re-export that produces the
    // framed bodies: unpadded, two-pad and one-pad.
    assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    assert_eq!(encode_base64(b"foob"), "Zm9vYg==");
    assert_eq!(encode_base64(b"fooba"), "Zm9vYmE=");

    let body = "A".repeat(78);
    let len = body.len();
    let entry = RenderedThumbnail {
        format: ThumbnailFormat::Png,
        width: 48,
        height: 48,
        body: ThumbnailBody::Base64(body),
    };
    let out = serialize_thumbnail_block(&[entry]);
    assert!(
        out.starts_with("; THUMBNAIL_BLOCK_START\n"),
        "must start with sentinel: {out:?}"
    );
    assert!(
        out.contains(&format!("; thumbnail begin 48x48 {len}\n")),
        "missing begin line: {out:?}"
    );
    assert!(
        out.contains("; thumbnail end\n"),
        "missing end line: {out:?}"
    );
    let b64_lines: Vec<&str> = out
        .lines()
        .filter(|l| {
            l.starts_with("; ")
                && !l.contains("begin")
                && !l.contains("end")
                && !l.starts_with("; THUMBNAIL")
        })
        .map(|l| &l[2..])
        .collect();
    assert_eq!(b64_lines.len(), 1, "expected exactly one base64 line");
    assert_eq!(b64_lines[0].len(), 78, "base64 line must be 78 chars");
    assert!(
        out.ends_with("; THUMBNAIL_BLOCK_END\n"),
        "must end with sentinel: {out:?}"
    );
}

#[test]
fn serialize_thumbnail_block_78_col_wrap() {
    let body = "A".repeat(200);
    let entry = RenderedThumbnail {
        format: ThumbnailFormat::Png,
        width: 10,
        height: 10,
        body: ThumbnailBody::Base64(body),
    };
    let out = serialize_thumbnail_block(&[entry]);
    let b64_lines: Vec<&str> = out
        .lines()
        .filter(|l| {
            l.starts_with("; ")
                && !l.contains("begin")
                && !l.contains("end")
                && !l.starts_with("; THUMBNAIL")
        })
        .map(|l| &l[2..])
        .collect();
    // 200 = 78 + 78 + 44
    assert_eq!(
        b64_lines,
        vec!["A".repeat(78), "A".repeat(78), "A".repeat(44)]
    );
}

#[test]
fn serialize_thumbnail_block_multi_entry_ordering() {
    let e1 = RenderedThumbnail {
        format: ThumbnailFormat::Png,
        width: 48,
        height: 48,
        body: ThumbnailBody::Base64("AAAA".to_string()),
    };
    let e2 = RenderedThumbnail {
        format: ThumbnailFormat::Jpg,
        width: 32,
        height: 32,
        body: ThumbnailBody::Base64("BBBB".to_string()),
    };
    let out = serialize_thumbnail_block(&[e1, e2]);
    let begin_png = out.find("; thumbnail begin 48x48 4\n").expect("png begin");
    let end_png = out.find("; thumbnail end\n").expect("png end");
    let begin_jpg = out
        .find("; thumbnail_JPG begin 32x32 4\n")
        .expect("jpg begin");
    let end_jpg = out.rfind("; thumbnail_JPG end\n").expect("jpg end");
    assert!(begin_png < end_png, "png begin before png end");
    assert!(end_png < begin_jpg, "png before jpg");
    assert!(begin_jpg < end_jpg, "jpg begin before jpg end");
}

#[test]
fn serialize_thumbnail_block_raw_body_spliced_verbatim() {
    let entry = RenderedThumbnail {
        format: ThumbnailFormat::ColPic,
        width: 0,
        height: 0,
        body: ThumbnailBody::Raw("foo\nbar\n".to_string()),
    };
    let out = serialize_thumbnail_block(&[entry]);
    let start = out.find("; THUMBNAIL_BLOCK_START\n").unwrap();
    let end = out.find("; THUMBNAIL_BLOCK_END\n").unwrap();
    let middle = &out[start + "; THUMBNAIL_BLOCK_START\n".len()..end];
    assert!(
        middle.contains("foo\nbar\n"),
        "raw body not spliced: {middle:?}"
    );
}

#[test]
fn serialize_thumbnail_block_empty_entries_emits_just_sentinels() {
    let out = serialize_thumbnail_block(&[]);
    assert_eq!(
        out, "; THUMBNAIL_BLOCK_START\n; THUMBNAIL_BLOCK_END\n",
        "empty block must be exactly the two sentinels: {out:?}"
    );
}

// ---- packet 173 Step 3: multi-format renderer + ColPic codec ----

#[test]
fn colpic_magic_prefix_gimage() {
    // 4x4 image, below the 512 cap so a single ;gimage: chunk is emitted.
    let img = solid_rgba(4, 4, 200, 100, 50);
    let s = encode_colpic(&img).unwrap();
    assert!(
        s.starts_with("\n\n;gimage:") && s.ends_with("\n\n"),
        "canonical ColPic framing, got: {s:?}"
    );
}

#[test]
fn colpic_512_cap_aspect_preserved() {
    // 1024x256 wide image: cap scales the longer dim to 512, shorter
    // aspect-preserved -> 128. Use the capped-dims helper to prove the cap
    // actually fired and the aspect ratio was preserved.
    let wide = solid_rgba(1024, 256, 10, 20, 30);
    let (capped, w, h) = encode_colpic_with_capped_dims(&wide).unwrap();
    assert_eq!(
        (w, h),
        (512, 128),
        "1024x256 must cap to 512x128 (aspect ratio preserved)"
    );
    assert!(
        capped.starts_with("\n\n;gimage:"),
        "capped colpic must still start with ;gimage:"
    );

    let small = solid_rgba(256, 64, 10, 20, 30);
    let (small_enc, sw, sh) = encode_colpic_with_capped_dims(&small).unwrap();
    assert_eq!(
        (sw, sh),
        (256, 64),
        "256x64 is below the cap and must stay unchanged"
    );
    assert_ne!(
        capped, small_enc,
        "512-capped wide image should encode differently from a 256x64 image"
    );

    // Canonical `compress_thumbnail_colpic` (`Thumbnails.cpp`) truncates the
    // shorter side: 512 / (600 / 301) = 256.85.
    let (_, w, h) = encode_colpic_with_capped_dims(&solid_rgba(600, 301, 1, 2, 3)).unwrap();
    assert_eq!((w, h), (512, 256));
    let (_, w, h) = encode_colpic_with_capped_dims(&solid_rgba(301, 600, 1, 2, 3)).unwrap();
    assert_eq!((w, h), (256, 512));
}

/// Payload bytes of one ColPic comment: the inverse of canonical
/// `ColPic_EncodeStr` (`Thumbnails.cpp`: each char is a 6-bit group offset by
/// 48, with `\` written as `~`). Zero padding is kept.
fn colpic_payload_bytes(encoded: &str) -> Vec<u8> {
    let payloads: Vec<&str> = encoded
        .lines()
        .filter_map(|line| {
            line.strip_prefix(";gimage:")
                .or_else(|| line.strip_prefix(";simage:"))
        })
        .collect();
    assert_eq!(payloads.len(), 1, "one image is one comment line");
    let sextets: Vec<u32> = payloads[0]
        .bytes()
        .map(|c| u32::from(if c == b'~' { b'\\' } else { c } - 48))
        .collect();
    let (groups, rest) = sextets.as_chunks::<4>();
    assert!(rest.is_empty(), "ColPic payload must be 4-char groups");
    groups
        .iter()
        .flat_map(|group| {
            let word = group.iter().fold(0_u32, |acc, &s| (acc << 6) | s);
            [(word >> 16) as u8, (word >> 8) as u8, word as u8]
        })
        .collect()
}

struct DecodedColPic {
    width: u32,
    height: u32,
    /// RGB565 colours, most frequent first.
    palette: Vec<u16>,
    /// Palette index of every pixel, row-major.
    indices: Vec<usize>,
}

impl DecodedColPic {
    fn colors(&self) -> Vec<u16> {
        self.indices.iter().map(|&i| self.palette[i]).collect()
    }
}

/// Decodes the layout canonical `ColPicEncode` and `Byte8bitEncode`
/// (`Thumbnails.cpp`) write: a 32-byte little-endian `ColPicHead3`, the u16
/// palette, then the runs. A run of up to 6 is `(len << 5) | tid`, a longer one
/// is `tid, len`, and `(7 << 5) | sid` switches the 32-colour palette page.
fn decode_colpic(encoded: &str) -> DecodedColPic {
    let bytes = colpic_payload_bytes(encoded);
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!(bytes[..4], [3, 0, 0, 0], "encodever 3, no once-list");
    assert_eq!(word(12), 0x05DD_C33C, "header mark");
    assert_eq!((word(24), word(28)), (0, 0), "reserved words");
    let list_end = 32 + word(16) as usize;
    let data_end = list_end + word(20) as usize;
    let padding = &bytes[data_end..];
    assert!(
        (1..=3).contains(&padding.len()) && padding.iter().all(|&b| b == 0),
        "canonical pads with 1 to 3 zeros, got {padding:?}"
    );
    let palette: Vec<u16> = bytes[32..list_end]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let mut indices = Vec::new();
    let mut page = 0;
    let mut runs = bytes[list_end..data_end].iter();
    while let Some(&byte) = runs.next() {
        let (high, low) = (byte >> 5, usize::from(byte & 31));
        if high == 7 {
            page = low;
            continue;
        }
        let len = match high {
            0 => *runs.next().expect("long run carries its length"),
            n => n,
        };
        indices.extend(std::iter::repeat_n(page * 32 + low, usize::from(len)));
    }
    DecodedColPic {
        width: word(4),
        height: word(8),
        palette,
        indices,
    }
}

fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    (u16::from(r >> 3) << 11) | (u16::from(g >> 2) << 5) | u16::from(b >> 3)
}

/// AC-4 pure-output proof: a 1024x256 image and a 512x128 image with the same
/// uniform color must produce byte-identical ColPic output, because the cap
/// resizes the 1024x256 source down to 512x128 before encoding.
#[test]
fn colpic_512_cap_dims() {
    let wide = solid_rgba(1024, 256, 10, 20, 30);
    let (wide_enc, w, h) = encode_colpic_with_capped_dims(&wide).unwrap();
    assert_eq!((w, h), (512, 128), "cap must yield 512x128 for 1024x256");

    let capped_src = solid_rgba(512, 128, 10, 20, 30);
    let capped_enc = encode_colpic(&capped_src).unwrap();

    assert_eq!(
        wide_enc, capped_enc,
        "1024x256 (capped) and 512x128 (same color) must encode identically"
    );

    let decoded = decode_colpic(&wide_enc);
    assert_eq!((decoded.width, decoded.height), (512, 128));
    assert_eq!(decoded.palette, [rgb565(10, 20, 30)]);
    assert_eq!(decoded.indices.len(), 512 * 128);
}

/// Every byte of a two-pixel image, derived by hand from canonical
/// `ColPicEncode`: equal counts put the later colour first, and the run stream
/// opens without a page marker.
#[test]
fn colpic_payload_matches_canonical_layout() {
    let img = image::RgbaImage::from_fn(2, 1, |x, _| {
        image::Rgba(if x == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 255]
        })
    });
    #[rustfmt::skip]
    let expected: &[u8] = &[
        3, 0, 0, 0,             // encodever, res0, oncelistqty
        2, 0, 0, 0,             // PicW
        1, 0, 0, 0,             // PicH
        0x3C, 0xC3, 0xDD, 0x05, // mark
        4, 0, 0, 0,             // ListDataSize
        2, 0, 0, 0,             // ColorDataSize
        0, 0, 0, 0, 0, 0, 0, 0, // res1, res2
        0xE0, 0x07, 0x00, 0xF8, // palette: green, red
        0x21, 0x20,             // one red, one green
        0,                      // padding
    ];
    assert_eq!(
        colpic_payload_bytes(&encode_colpic(&img).unwrap()),
        expected
    );
}

/// An already 3-aligned stream gets three padding zeros, not none.
#[test]
fn colpic_aligned_stream_pads_three_zeros() {
    // 32 header + 2 palette + 2 run bytes = 36.
    let encoded = encode_colpic(&solid_rgba(8, 1, 10, 20, 30)).unwrap();
    assert_eq!(colpic_payload_bytes(&encoded).len(), 39);
}

/// Forty colours span two palette pages; every pixel must decode back.
#[test]
fn colpic_round_trips_pixels_across_palette_pages() {
    // Column `x` appears `40 - x` times, so palette order equals column order.
    let color = |x: u32| [((x % 32) * 8) as u8, ((x / 32) * 4) as u8, 0, 255];
    let img = image::RgbaImage::from_fn(40, 40, |x, y| {
        image::Rgba(if y < 40 - x { color(x) } else { color(0) })
    });
    let decoded = decode_colpic(&encode_colpic(&img).unwrap());
    let expected: Vec<u16> = img.pixels().map(|p| rgb565(p[0], p[1], p[2])).collect();
    assert_eq!(decoded.colors(), expected);
    assert!(
        decoded.palette.len() > 32 && decoded.indices.iter().any(|&i| i >= 32),
        "fixture must reach the second palette page"
    );
}

/// Canonical `ADList0` stops at 1024 colours and `Byte8bitEncode` writes any
/// colour outside the palette as index 0.
#[test]
fn colpic_palette_is_capped_at_1024_colours() {
    let img = image::RgbaImage::from_fn(40, 30, |x, y| {
        let n = y * 40 + x;
        image::Rgba([((n >> 6) << 3) as u8, ((n & 63) << 2) as u8, 0, 255])
    });
    let decoded = decode_colpic(&encode_colpic(&img).unwrap());
    assert_eq!(decoded.palette.len(), 1024);
    assert_eq!(decoded.indices.len(), 1200);
    assert!(decoded.indices[1024..].iter().all(|&i| i == 0));
}

/// Canonical `compress_thumbnail_colpic` paints alpha-0 pixels (46, 51, 72).
#[test]
fn colpic_transparent_pixels_take_the_background_colour() {
    let img = image::RgbaImage::from_pixel(3, 1, image::Rgba([255, 255, 255, 0]));
    let decoded = decode_colpic(&encode_colpic(&img).unwrap());
    assert_eq!(decoded.colors(), [rgb565(46, 51, 72); 3]);
}

/// Canonical `export_thumbnails_to_file` (`Thumbnails.hpp`) writes each image on
/// one line, `;gimage:` for the first ColPic thumbnail and `;simage:` after it.
#[test]
fn colpic_later_thumbnails_use_simage() {
    // Neighbouring pixels differ, so the run stream cannot collapse.
    let noisy = image::RgbaImage::from_fn(64, 64, |x, y| {
        image::Rgba([((x ^ y) * 8) as u8, (y * 4) as u8, (x * 8) as u8, 255])
    });
    let source = png_bytes(&noisy);
    let entries = render_thumbnail_entries(
        &source,
        &[
            ThumbnailSpec::new(64, 64, ThumbnailFormat::ColPic),
            ThumbnailSpec::new(16, 16, ThumbnailFormat::Png),
            ThumbnailSpec::new(64, 64, ThumbnailFormat::ColPic),
            ThumbnailSpec::new(32, 32, ThumbnailFormat::ColPic),
        ],
    )
    .unwrap();
    let comments: Vec<(&str, usize)> = entries
        .iter()
        .filter_map(|entry| match &entry.body {
            ThumbnailBody::Raw(text) => Some(text),
            ThumbnailBody::Base64(_) => None,
        })
        .map(|text| {
            let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
            assert_eq!(lines.len(), 1, "one line per image: {text:?}");
            let (tag, payload) = lines[0].split_once(':').unwrap();
            (tag, payload.len())
        })
        .collect();
    let tags: Vec<&str> = comments.iter().map(|c| c.0).collect();
    assert_eq!(tags, [";gimage", ";simage", ";simage"]);
    assert!(
        comments[0].1 > 256,
        "fixture must exceed the old 256-char chunk"
    );
}

#[test]
fn no_reflip_top_down_gradient() {
    // Vertical gradient: top row red, bottom row blue. After a 16x16 Png
    // render the decoded top row must stay red-ish and bottom row blue-ish
    // (no vertical flip introduced, AC-6).
    let w = 16u32;
    let h = 16u32;
    let mut img = image::RgbaImage::new(w, h);
    for y in 0..h {
        let t = y as f32 / (h - 1) as f32;
        let r = (255.0 * (1.0 - t)) as u8;
        let b = (255.0 * t) as u8;
        for x in 0..w {
            img.put_pixel(x, y, image::Rgba([r, 0, b, 255]));
        }
    }
    let source = png_bytes(&img);
    let entries =
        render_thumbnail_entries(&source, &[ThumbnailSpec::new(16, 16, ThumbnailFormat::Png)])
            .unwrap();
    let body = match &entries[0].body {
        ThumbnailBody::Base64(b) => b.clone(),
        _ => panic!("expected base64 body"),
    };
    let decoded = decode_base64(&body).unwrap();
    let reloaded = image::load_from_memory(&decoded).unwrap().to_rgba8();
    let top = reloaded.get_pixel(0, 0);
    let bottom = reloaded.get_pixel(0, h - 1);
    assert!(top[0] > top[2], "top row should be red-ish: {top:?}");
    assert!(
        bottom[2] > bottom[0],
        "bottom row should be blue-ish: {bottom:?}"
    );
}

/// Build a vertical gradient image: top row = red, bottom row = blue. Used to
/// prove that no vertical flip is introduced by the multi-format renderer.
fn gradient_rgba(w: u32, h: u32) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(w, h);
    for y in 0..h {
        let t = y as f32 / (h - 1) as f32;
        let r = (255.0 * (1.0 - t)) as u8;
        let b = (255.0 * t) as u8;
        for x in 0..w {
            img.put_pixel(x, y, image::Rgba([r, 0, b, 255]));
        }
    }
    img
}

/// AC-6: JPG render must not vertically flip a top-down gradient.
#[test]
fn no_reflip_jpg() {
    let w = 32u32;
    let h = 32u32;
    let source = png_bytes(&gradient_rgba(w, h));
    let entries =
        render_thumbnail_entries(&source, &[ThumbnailSpec::new(w, h, ThumbnailFormat::Jpg)])
            .unwrap();
    let body = match &entries[0].body {
        ThumbnailBody::Base64(b) => decode_base64(b).unwrap(),
        _ => panic!("expected base64 body"),
    };
    let reloaded = image::load_from_memory(&body).unwrap().to_rgba8();
    let top = reloaded.get_pixel(0, 0);
    let bottom = reloaded.get_pixel(0, h - 1);
    assert!(top[0] > top[2], "top row should be red-ish: {top:?}");
    assert!(
        bottom[2] > bottom[0],
        "bottom row should be blue-ish: {bottom:?}"
    );
}

/// AC-6: QOI render must not vertically flip a top-down gradient.
#[test]
fn no_reflip_qoi() {
    let w = 32u32;
    let h = 32u32;
    let source = png_bytes(&gradient_rgba(w, h));
    let entries =
        render_thumbnail_entries(&source, &[ThumbnailSpec::new(w, h, ThumbnailFormat::Qoi)])
            .unwrap();
    let body = match &entries[0].body {
        ThumbnailBody::Base64(b) => decode_base64(b).unwrap(),
        _ => panic!("expected base64 body"),
    };
    let reloaded = image::load_from_memory(&body).unwrap().to_rgba8();
    let top = reloaded.get_pixel(0, 0);
    let bottom = reloaded.get_pixel(0, h - 1);
    assert!(top[0] > top[2], "top row should be red-ish: {top:?}");
    assert!(
        bottom[2] > bottom[0],
        "bottom row should be blue-ish: {bottom:?}"
    );
}

/// AC-6: ColPic must not vertically flip: the decoded pixels run row-major from
/// the first source row.
// test-quality: determinism pin — the repeated `encode_colpic(&top_down)` claims
// stability only; orientation is checked against the source pixels.
#[test]
fn no_reflip_colpic() {
    const R: [u8; 4] = [255, 0, 0, 255];
    const G: [u8; 4] = [0, 255, 0, 255];
    const B: [u8; 4] = [0, 0, 255, 255];
    let rows_top_down: [[[u8; 4]; 8]; 3] =
        [[R; 8], [R, R, R, R, G, G, G, G], [G, G, G, G, B, B, B, B]];
    let image_of = |rows: &[[[u8; 4]; 8]; 3]| {
        image::RgbaImage::from_fn(8, 3, |x, y| image::Rgba(rows[y as usize][x as usize]))
    };
    let top_down = image_of(&rows_top_down);
    let mut rows_bottom_up = rows_top_down;
    rows_bottom_up.reverse();

    let td_enc = encode_colpic(&top_down).unwrap();
    for img in [&top_down, &image_of(&rows_bottom_up)] {
        let expected: Vec<u16> = img.pixels().map(|p| rgb565(p[0], p[1], p[2])).collect();
        let decoded = decode_colpic(&encode_colpic(img).unwrap());
        assert_eq!(decoded.colors(), expected);
    }

    assert_eq!(
        td_enc,
        encode_colpic(&top_down).unwrap(),
        "ColPic encoding must be deterministic"
    );
}

#[test]
fn jpg_entry_starts_with_soi_marker() {
    let source = png_bytes(&solid_rgba(32, 32, 123, 45, 200));
    let entries =
        render_thumbnail_entries(&source, &[ThumbnailSpec::new(32, 32, ThumbnailFormat::Jpg)])
            .unwrap();
    let body = match &entries[0].body {
        ThumbnailBody::Base64(b) => b.clone(),
        _ => panic!("expected base64 body"),
    };
    let decoded = decode_base64(&body).unwrap();
    assert_eq!(
        &decoded[0..2],
        &[0xFF, 0xD8],
        "JPEG must start with SOI marker"
    );
}

#[test]
fn qoi_entry_starts_with_qoif_magic() {
    let source = png_bytes(&solid_rgba(32, 32, 12, 34, 56));
    let entries =
        render_thumbnail_entries(&source, &[ThumbnailSpec::new(32, 32, ThumbnailFormat::Qoi)])
            .unwrap();
    let body = match &entries[0].body {
        ThumbnailBody::Base64(b) => b.clone(),
        _ => panic!("expected base64 body"),
    };
    let decoded = decode_base64(&body).unwrap();
    assert_eq!(&decoded[0..4], b"qoif", "QOI must start with qoif magic");
}

// ---- packet 173 Step 4: BTT_TFT (BIQU) RGB565 codec ----

/// Build a `width x height` RGBA image from a row-major list of RGBA pixels.
fn rgba_from_rows(width: u32, height: u32, pixels: &[(u8, u8, u8, u8)]) -> image::RgbaImage {
    assert_eq!(
        (width as usize) * (height as usize),
        pixels.len(),
        "pixel count must match dims"
    );
    let mut img = image::RgbaImage::new(width, height);
    for (i, &(r, g, b, a)) in pixels.iter().enumerate() {
        let x = (i % width as usize) as u32;
        let y = (i / width as usize) as u32;
        img.put_pixel(x, y, image::Rgba([r, g, b, a]));
    }
    img
}

#[test]
fn btt_tft_header_8_hex_with_crlf() {
    let mut img = image::RgbaImage::new(2, 2);
    for y in 0..2u32 {
        for x in 0..2u32 {
            img.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
        }
    }
    let out = encode_btt_tft(&img);
    assert_eq!(
        out, ";00020002\r\n;F800F800\r\n;F800F800\r\n",
        "2x2 all-red BTT_TFT frame mismatch: {out:?}"
    );
}

#[test]
fn btt_tft_rgb565_packing_known_pixels() {
    // row-major, width=2: (255,0,0) (0,255,0) / (0,0,255) (255,255,255)
    let pixels = [
        (255, 0, 0, 255),
        (0, 255, 0, 255),
        (0, 0, 255, 255),
        (255, 255, 255, 255),
    ];
    let img = rgba_from_rows(2, 2, &pixels);
    let out = encode_btt_tft(&img);
    assert_eq!(
        out, ";00020002\r\n;F80007E0\r\n;001FFFFF\r\n",
        "known-pixel BTT_TFT frame mismatch: {out:?}"
    );
}

#[test]
fn btt_tft_every_line_ends_with_crlf() {
    let mut img = image::RgbaImage::new(3, 3);
    for y in 0..3u32 {
        for x in 0..3u32 {
            img.put_pixel(x, y, image::Rgba([(x * 40) as u8, (y * 40) as u8, 10, 255]));
        }
    }
    let out = encode_btt_tft(&img);
    // Split on \n; each segment (except a possible trailing empty one) must end
    // with \r (i.e. the \r\n pair). No bare \n anywhere.
    assert!(!out.contains("\n\r"), "no CRLF reversal allowed: {out:?}");
    let segments: Vec<&str> = out.split('\n').collect();
    // 3 data rows + 1 header = 4 lines, each \r\n => 4 splits with trailing "".
    for seg in &segments[..segments.len() - 1] {
        assert!(
            seg.ends_with('\r'),
            "every line must end with CRLF; got segment: {seg:?}"
        );
    }
    assert!(out.ends_with("\r\n"), "output must end with CRLF: {out:?}");
}

#[test]
fn btt_tft_no_vertical_flip() {
    // Row 0 (top): red, red. Row 1 (bottom): blue, blue.
    let pixels = [
        (255, 0, 0, 255),
        (255, 0, 0, 255),
        (0, 0, 255, 255),
        (0, 0, 255, 255),
    ];
    let img = rgba_from_rows(2, 2, &pixels);
    let out = encode_btt_tft(&img);
    assert_eq!(
        out, ";00020002\r\n;F800F800\r\n;001F001F\r\n",
        "no-flip BTT_TFT frame mismatch: {out:?}"
    );
}
