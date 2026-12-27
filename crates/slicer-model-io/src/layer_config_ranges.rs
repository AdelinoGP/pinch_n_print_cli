//! Parser for the optional `Metadata/layer_config_ranges.xml` member of a 3MF
//! archive (packet `config-scope-resolution_09_layer-range-scope`).
//!
//! The member carries per-object world-Z intervals with raw string option
//! values, written by OrcaSlicer/Bambu Studio. This module is a pure data
//! producer: it returns raw ordinal/bound/string records and maps one-based
//! ordinals onto loaded object ids. It never types values, mutates IR, or
//! resolves configuration precedence.
//!
//! Canonical shape:
//!
//! ```xml
//! <objects>
//!  <object id="1">
//!   <range min_z="0.4" max_z="0.8">
//!    <option opt_key="layer_height">0.1</option>
//!   </range>
//!  </object>
//! </objects>
//! ```
//!
//! The `<object id>` is a **one-based ordinal** over the loaded object list,
//! not a 3MF model XML id. A missing member is an empty successful result;
//! malformed XML or invalid structure fails the whole read atomically.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::Reader;
use slicer_ir::ObjectId;

use crate::limits::{read_zip_member_capped, MemberLimit, MemberReadError, ModelLoadLimits};
use crate::normalization::{normalize_string_map, ImportNormalization, NoopImportNormalization};

/// ZIP member carrying the canonical layer-range declarations.
const RANGES_MEMBER: &str = "Metadata/layer_config_ranges.xml";

/// Failure loading `Metadata/layer_config_ranges.xml` from a 3MF archive.
///
/// Every variant aborts the whole read: no partial record vector is ever
/// exposed alongside an error.
#[derive(Debug, Clone, PartialEq)]
pub enum LayerRangeParseError {
    /// The 3MF file or the range member could not be opened or read.
    ArchiveRead {
        /// Underlying I/O or ZIP error text.
        detail: String,
    },
    /// The range member is not well-formed XML, or its root is not `<objects>`.
    MalformedXml {
        /// Parser or shape diagnostic text.
        detail: String,
    },
    /// A required attribute (`id`, `min_z`, `max_z`, `opt_key`) is missing,
    /// empty, or cannot be decoded/parsed.
    InvalidAttribute {
        /// Name of the offending attribute.
        attribute: &'static str,
        /// Why the attribute value was rejected.
        detail: String,
    },
    /// Two `<object>` elements declare the same one-based ordinal.
    DuplicateObjectOrdinal {
        /// The repeated ordinal.
        object_ordinal: u32,
    },
    /// A range bound is non-finite, negative, or non-ascending.
    InvalidBounds {
        /// Parsed lower bound (millimetres).
        min_z: f64,
        /// Parsed upper bound (millimetres).
        max_z: f64,
    },
    /// An object ordinal is zero, or exceeds the loaded object list during
    /// mapping.
    InvalidObjectOrdinal {
        /// The offending ordinal.
        object_ordinal: u32,
    },
}

impl fmt::Display for LayerRangeParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ArchiveRead { detail } => {
                write!(f, "layer range archive read failed: {detail}")
            }
            Self::MalformedXml { detail } => {
                write!(f, "layer range XML is malformed: {detail}")
            }
            Self::InvalidAttribute { attribute, detail } => {
                write!(
                    f,
                    "layer range attribute '{attribute}' is invalid: {detail}"
                )
            }
            Self::DuplicateObjectOrdinal { object_ordinal } => {
                write!(f, "duplicate layer range object ordinal {object_ordinal}")
            }
            Self::InvalidBounds { min_z, max_z } => {
                write!(
                    f,
                    "layer range bounds are invalid: min_z={min_z}, max_z={max_z}"
                )
            }
            Self::InvalidObjectOrdinal { object_ordinal } => {
                write!(
                    f,
                    "layer range object ordinal {object_ordinal} has no loaded object"
                )
            }
        }
    }
}

impl std::error::Error for LayerRangeParseError {}

/// One raw range record read from `Metadata/layer_config_ranges.xml`.
///
/// Bounds are authored millimetres; option values are the element text of
/// `<option>` children, typed only later by registry-aware ingestion.
#[derive(Debug, Clone, PartialEq)]
pub struct RawLayerConfigRange {
    /// One-based position of the owning `<object>` element among the loaded
    /// object list.
    pub object_ordinal: u32,
    /// Zero-based document-order position of this `<range>` element within the
    /// parsed part (counting only `<range>` elements, globally across all
    /// objects). Used as the final ordering tie-break.
    pub source_index: u32,
    /// Lower bound of the world-Z interval, in millimetres.
    pub min_z: f64,
    /// Upper bound of the world-Z interval, in millimetres.
    pub max_z: f64,
    /// Raw `opt_key -> option text` pairs declared by `<option>` children.
    pub values: BTreeMap<String, String>,
}

/// A [`RawLayerConfigRange`] whose ordinal has been mapped to a loaded
/// [`ObjectId`].
#[derive(Debug, Clone, PartialEq)]
pub struct MappedLayerConfigRange {
    /// The loaded object this range applies to.
    pub object_id: ObjectId,
    /// Zero-based document-order position of this `<range>` element within the
    /// parsed part (counting only `<range>` elements, globally across all
    /// objects). Used as the final ordering tie-break.
    pub source_index: u32,
    /// Lower bound of the world-Z interval, in millimetres.
    pub min_z: f64,
    /// Upper bound of the world-Z interval, in millimetres.
    pub max_z: f64,
    /// Raw `opt_key -> option text` pairs declared by `<option>` children.
    pub values: BTreeMap<String, String>,
}

/// Read `Metadata/layer_config_ranges.xml` from a 3MF archive.
///
/// Returns the raw range records in document order. An absent member is an
/// empty successful result; malformed XML, duplicate object ordinals, zero or
/// invalid ordinals, and invalid bounds return a [`LayerRangeParseError`] with
/// no partial output.
pub fn read_3mf_layer_config_ranges(
    path: &Path,
) -> Result<Vec<RawLayerConfigRange>, LayerRangeParseError> {
    read_3mf_layer_config_ranges_with_limits(path, &ModelLoadLimits::default())
}

/// Crate-private seam taking explicit limits, so the member cap is testable
/// at kilobyte scale without a 512 MiB fixture. This function opens its own
/// archive, so the whole total budget is available and there is no running
/// total to thread. Unlike the silent-default seams, over-cap here is an
/// `Err`: the function already has an error channel and an all-or-nothing
/// contract, and the failure maps onto the existing
/// [`LayerRangeParseError::ArchiveRead`] variant — no new variant, and never
/// through `ModelLoadError`, because this read is not on the `load_model`
/// path.
pub(crate) fn read_3mf_layer_config_ranges_with_limits(
    path: &Path,
    limits: &ModelLoadLimits,
) -> Result<Vec<RawLayerConfigRange>, LayerRangeParseError> {
    let file = std::fs::File::open(path).map_err(|err| LayerRangeParseError::ArchiveRead {
        detail: format!("cannot open {}: {err}", path.display()),
    })?;
    read_3mf_layer_config_ranges_from_reader(
        std::io::BufReader::new(file),
        limits,
        &NoopImportNormalization,
        &path.to_string_lossy(),
    )
}

/// Read layer configuration ranges from an in-memory 3MF archive.
///
/// # Errors
///
/// Returns [`LayerRangeParseError`] for invalid archives, XML, ordinals, or bounds.
pub fn read_3mf_layer_config_ranges_from_bytes(
    bytes: &[u8],
) -> Result<Vec<RawLayerConfigRange>, LayerRangeParseError> {
    read_3mf_layer_config_ranges_from_bytes_with_normalizer(bytes, &NoopImportNormalization)
}

/// Read layer ranges from bytes with a pure key/enum normalization hook.
///
/// # Errors
///
/// Returns [`LayerRangeParseError`] for invalid archives, XML, ordinals, or bounds.
pub fn read_3mf_layer_config_ranges_from_bytes_with_normalizer(
    bytes: &[u8],
    normalizer: &dyn ImportNormalization,
) -> Result<Vec<RawLayerConfigRange>, LayerRangeParseError> {
    read_3mf_layer_config_ranges_from_reader(
        std::io::Cursor::new(bytes),
        &ModelLoadLimits::default(),
        normalizer,
        "<in-memory 3MF>",
    )
}

fn read_3mf_layer_config_ranges_from_reader(
    reader: impl std::io::Read + std::io::Seek,
    limits: &ModelLoadLimits,
    normalizer: &dyn ImportNormalization,
    source_label: &str,
) -> Result<Vec<RawLayerConfigRange>, LayerRangeParseError> {
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|err| LayerRangeParseError::ArchiveRead {
            detail: format!("cannot read 3MF archive {source_label}: {err}"),
        })?;
    // Presence check BEFORE the capped reader: an absent member is an empty
    // success, and the cap must not start rejecting archives that
    // legitimately omit the member.
    if archive.index_for_name(RANGES_MEMBER).is_none() {
        return Ok(Vec::new());
    }
    let bytes = read_zip_member_capped(
        &mut archive,
        RANGES_MEMBER,
        limits.max_3mf_total_bytes,
        limits,
    )
    .map_err(|err| match err {
        MemberReadError::TooLarge(m) => {
            let detail = match m.kind {
                MemberLimit::Member => format!(
                    "{RANGES_MEMBER} is {} bytes, over the {}-byte per-member limit",
                    m.byte_len, m.limit
                ),
                MemberLimit::Total => format!(
                    "{RANGES_MEMBER} would bring the running total to {} bytes, over the {}-byte total limit",
                    m.byte_len, m.limit
                ),
            };
            LayerRangeParseError::ArchiveRead { detail }
        }
        MemberReadError::Unreadable(msg) => LayerRangeParseError::ArchiveRead { detail: msg },
    })?;
    let mut ranges = parse_ranges_xml(&bytes)?;
    for range in &mut ranges {
        range.values = normalize_string_map(&range.values, normalizer);
    }
    Ok(ranges)
}

/// Map one-based raw ordinals onto the loaded object list, preserving `raw`
/// order.
///
/// A zero ordinal or an ordinal past the end of `object_ids` returns
/// [`LayerRangeParseError::InvalidObjectOrdinal`] with no partial output.
pub fn map_layer_config_ranges(
    raw: &[RawLayerConfigRange],
    object_ids: &[ObjectId],
) -> Result<Vec<MappedLayerConfigRange>, LayerRangeParseError> {
    let mut mapped = Vec::with_capacity(raw.len());
    for record in raw {
        let ordinal = record.object_ordinal;
        if ordinal == 0 || ordinal as usize > object_ids.len() {
            return Err(LayerRangeParseError::InvalidObjectOrdinal {
                object_ordinal: ordinal,
            });
        }
        mapped.push(MappedLayerConfigRange {
            object_id: object_ids[ordinal as usize - 1].clone(),
            source_index: record.source_index,
            min_z: record.min_z,
            max_z: record.max_z,
            values: record.values.clone(),
        });
    }
    Ok(mapped)
}

/// Structural frame tracked while streaming the range document.
enum Frame {
    /// The `<objects>` root element.
    Objects,
    /// An `<object>` element directly below the root.
    Object { ordinal: u32 },
    /// A `<range>` element directly below an `<object>`.
    Range {
        object_ordinal: u32,
        source_index: u32,
        min_z: f64,
        max_z: f64,
        values: BTreeMap<String, String>,
    },
    /// An `<option>` element directly below a `<range>`.
    Option { opt_key: String, text: String },
    /// Any element in an unrecognized position; its subtree is skipped.
    Unknown,
}

fn parse_ranges_xml(bytes: &[u8]) -> Result<Vec<RawLayerConfigRange>, LayerRangeParseError> {
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(false);

    let mut stack: Vec<Frame> = Vec::new();
    let mut records: Vec<RawLayerConfigRange> = Vec::new();
    let mut seen_ordinals: BTreeSet<u32> = BTreeSet::new();
    let mut next_source_index: u32 = 0;
    let mut root_seen = false;

    let mut buf = Vec::new();
    loop {
        let event =
            reader
                .read_event_into(&mut buf)
                .map_err(|err| LayerRangeParseError::MalformedXml {
                    detail: err.to_string(),
                })?;
        match event {
            Event::Start(ref element) => {
                open_element(
                    &mut stack,
                    &mut seen_ordinals,
                    &mut next_source_index,
                    &mut root_seen,
                    element,
                )?;
            }
            Event::Empty(ref element) => {
                open_element(
                    &mut stack,
                    &mut seen_ordinals,
                    &mut next_source_index,
                    &mut root_seen,
                    element,
                )?;
                close_top(&mut stack, &mut records);
            }
            Event::End(_) => close_top(&mut stack, &mut records),
            Event::Text(ref text) => {
                let decoded = text
                    .decode()
                    .map_err(|err| LayerRangeParseError::MalformedXml {
                        detail: format!("option text is not valid UTF-8: {err}"),
                    })?;
                append_option_text(&mut stack, &decoded);
            }
            Event::CData(ref text) => {
                let decoded = text
                    .decode()
                    .map_err(|err| LayerRangeParseError::MalformedXml {
                        detail: format!("option CDATA is not valid UTF-8: {err}"),
                    })?;
                append_option_text(&mut stack, &decoded);
            }
            Event::GeneralRef(ref reference) => {
                if matches!(stack.last(), Some(Frame::Option { .. })) {
                    let resolved = resolve_reference(reference)?;
                    append_option_text(&mut stack, &resolved);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    if !root_seen {
        return Err(LayerRangeParseError::MalformedXml {
            detail: "missing <objects> root element".to_string(),
        });
    }
    if !stack.is_empty() {
        return Err(LayerRangeParseError::MalformedXml {
            detail: format!(
                "{} element(s) left unclosed at end of document",
                stack.len()
            ),
        });
    }
    Ok(records)
}

/// Open an element, pushing the structural frame it enters. Errors immediately
/// on invalid attributes or shape violations.
fn open_element(
    stack: &mut Vec<Frame>,
    seen_ordinals: &mut BTreeSet<u32>,
    next_source_index: &mut u32,
    root_seen: &mut bool,
    element: &BytesStart<'_>,
) -> Result<(), LayerRangeParseError> {
    let name = element.name();
    let local = local_name(name.as_ref());
    let frame = match stack.last() {
        None => {
            if *root_seen {
                return Err(LayerRangeParseError::MalformedXml {
                    detail: "multiple root elements".to_string(),
                });
            }
            if local != b"objects" {
                return Err(LayerRangeParseError::MalformedXml {
                    detail: format!(
                        "root element is <{}>, expected <objects>",
                        String::from_utf8_lossy(local)
                    ),
                });
            }
            *root_seen = true;
            Frame::Objects
        }
        Some(Frame::Objects) => {
            if local != b"object" {
                Frame::Unknown
            } else {
                let id_text = require_attribute(element, "id")?;
                let ordinal = id_text.trim().parse::<u32>().map_err(|err| {
                    LayerRangeParseError::InvalidAttribute {
                        attribute: "id",
                        detail: format!("'{id_text}' is not a positive integer: {err}"),
                    }
                })?;
                if ordinal == 0 {
                    return Err(LayerRangeParseError::InvalidObjectOrdinal { object_ordinal: 0 });
                }
                if !seen_ordinals.insert(ordinal) {
                    return Err(LayerRangeParseError::DuplicateObjectOrdinal {
                        object_ordinal: ordinal,
                    });
                }
                Frame::Object { ordinal }
            }
        }
        Some(Frame::Object { ordinal }) => {
            if local != b"range" {
                Frame::Unknown
            } else {
                let min_z_text = require_attribute(element, "min_z")?;
                let max_z_text = require_attribute(element, "max_z")?;
                let min_z = parse_bound(&min_z_text, "min_z")?;
                let max_z = parse_bound(&max_z_text, "max_z")?;
                if !min_z.is_finite() || !max_z.is_finite() || min_z < 0.0 || min_z >= max_z {
                    return Err(LayerRangeParseError::InvalidBounds { min_z, max_z });
                }
                let source_index = *next_source_index;
                *next_source_index += 1;
                Frame::Range {
                    object_ordinal: *ordinal,
                    source_index,
                    min_z,
                    max_z,
                    values: BTreeMap::new(),
                }
            }
        }
        Some(Frame::Range { .. }) => {
            if local != b"option" {
                Frame::Unknown
            } else {
                let opt_key = require_attribute(element, "opt_key")?;
                let opt_key = opt_key.trim().to_string();
                if opt_key.is_empty() {
                    return Err(LayerRangeParseError::InvalidAttribute {
                        attribute: "opt_key",
                        detail: "must not be empty".to_string(),
                    });
                }
                Frame::Option {
                    opt_key,
                    text: String::new(),
                }
            }
        }
        Some(Frame::Option { .. }) | Some(Frame::Unknown) => Frame::Unknown,
    };
    stack.push(frame);
    Ok(())
}

/// Pop the top frame and apply its effects: a closed `<range>` emits a record,
/// a closed `<option>` commits its text into the enclosing range.
fn close_top(stack: &mut Vec<Frame>, records: &mut Vec<RawLayerConfigRange>) {
    match stack.pop() {
        Some(Frame::Range {
            object_ordinal,
            source_index,
            min_z,
            max_z,
            values,
        }) => records.push(RawLayerConfigRange {
            object_ordinal,
            source_index,
            min_z,
            max_z,
            values,
        }),
        Some(Frame::Option { opt_key, text }) => {
            if let Some(Frame::Range { values, .. }) = stack.last_mut() {
                values.insert(opt_key, text.trim().to_string());
            }
        }
        _ => {}
    }
}

/// Append decoded character data to the option currently being read, if any.
fn append_option_text(stack: &mut [Frame], text: &str) {
    if let Some(Frame::Option { text: value, .. }) = stack.last_mut() {
        value.push_str(text);
    }
}

/// Resolve a `&entity;` or `&#nn;` reference to its replacement text.
fn resolve_reference(reference: &BytesRef<'_>) -> Result<String, LayerRangeParseError> {
    if let Some(ch) =
        reference
            .resolve_char_ref()
            .map_err(|err| LayerRangeParseError::MalformedXml {
                detail: err.to_string(),
            })?
    {
        return Ok(ch.to_string());
    }
    let name = reference
        .decode()
        .map_err(|err| LayerRangeParseError::MalformedXml {
            detail: err.to_string(),
        })?;
    match quick_xml::escape::resolve_predefined_entity(&name) {
        Some(replacement) => Ok(replacement.to_string()),
        None => Err(LayerRangeParseError::MalformedXml {
            detail: format!("unknown entity reference &{name};"),
        }),
    }
}

/// Fetch and XML-unescape a required attribute by local name.
fn require_attribute(
    element: &BytesStart<'_>,
    name: &'static str,
) -> Result<String, LayerRangeParseError> {
    let mut found: Option<String> = None;
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|err| LayerRangeParseError::InvalidAttribute {
            attribute: name,
            detail: format!("malformed attribute list: {err}"),
        })?;
        if local_name(attribute.key.as_ref()) == name.as_bytes() {
            let value = attribute.unescape_value().map_err(|err| {
                LayerRangeParseError::InvalidAttribute {
                    attribute: name,
                    detail: format!("value cannot be decoded: {err}"),
                }
            })?;
            found = Some(value.into_owned());
        }
    }
    found.ok_or_else(|| LayerRangeParseError::InvalidAttribute {
        attribute: name,
        detail: "missing required attribute".to_string(),
    })
}

/// Parse one bound attribute; finiteness and ordering are validated by the
/// caller so the error can name both endpoints.
fn parse_bound(value: &str, attribute: &'static str) -> Result<f64, LayerRangeParseError> {
    value
        .trim()
        .parse::<f64>()
        .map_err(|err| LayerRangeParseError::InvalidAttribute {
            attribute,
            detail: format!("'{value}' is not a number: {err}"),
        })
}

/// Strip any namespace prefix from an element or attribute name.
fn local_name(name: &[u8]) -> &[u8] {
    name.iter()
        .rposition(|&b| b == b':')
        .map(|i| &name[i + 1..])
        .unwrap_or(name)
}

// ---------------------------------------------------------------------------
// AC-N8 (packet 07 step 8): the layer-range member cap at kilobyte scale,
// through the crate-private `read_3mf_layer_config_ranges_with_limits` seam.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::ModelLoadLimits;
    use std::io::Cursor;
    use std::io::Write;

    /// Valid canonical ranges document (one object, one range, one option),
    /// single-line `concat!` pieces so the byte length is independent of the
    /// source file's line endings.
    const RANGES_XML: &str = concat!(
        r#"<objects>"#,
        r#"<object id="1">"#,
        r#"<range min_z="0.4" max_z="0.8">"#,
        r#"<option opt_key="layer_height">0.1</option>"#,
        r#"</range>"#,
        r#"</object>"#,
        r#"</objects>"#,
    );

    /// Pad `xml` with a trailing XML comment to exactly `target` bytes. The
    /// parser's event loop ignores comment events, so the padded document
    /// parses exactly like the unpadded one.
    fn pad_xml_to_size(xml: &str, target: usize) -> Vec<u8> {
        assert!(
            xml.len() + 7 <= target,
            "target {target} too small to pad a {}-byte document",
            xml.len()
        );
        let mut padded = String::with_capacity(target);
        padded.push_str(xml);
        padded.push_str("<!--");
        padded.push_str(&" ".repeat(target - xml.len() - 7));
        padded.push_str("-->");
        assert_eq!(padded.len(), target);
        padded.into_bytes()
    }

    /// Build an in-memory 3MF archive carrying `members` and return its bytes.
    fn build_3mf_bytes(members: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let cursor = Cursor::new(&mut buf);
            let mut writer = zip::ZipWriter::new(cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, bytes) in members {
                writer.start_file(name, options).unwrap();
                writer.write_all(bytes).unwrap();
            }
            writer.finish().unwrap();
        }
        buf
    }

    /// Write `bytes` to a temp `.3mf` file (the seam takes a path).
    fn temp_3mf_file(bytes: &[u8]) -> tempfile::NamedTempFile {
        let mut f = tempfile::Builder::new().suffix(".3mf").tempfile().unwrap();
        f.write_all(bytes).unwrap();
        f.flush().unwrap();
        f
    }

    /// Limits with the given member cap and a 1 MiB total cap, so only the
    /// member cap can fire in these kilobyte-scale fixtures.
    fn kilobyte_limits(member_cap: usize) -> ModelLoadLimits {
        ModelLoadLimits {
            max_3mf_member_bytes: member_cap,
            max_3mf_total_bytes: 1024 * 1024,
        }
    }

    /// AC-N8 arm 4: the layer-range cap. A 2048-byte
    /// `Metadata/layer_config_ranges.xml` member yields
    /// `Err(LayerRangeParseError::ArchiveRead)` whose detail names the member,
    /// the byte length and the limit at a 1024-byte cap; at 4096 the same
    /// bytes parse identically to the default limits; and a 3MF with no range
    /// member still returns `Ok(Vec::new())` at the 1024-byte cap.
    #[test]
    fn layer_range_member_cap_is_enforced_at_kilobyte_scale() {
        let bytes = build_3mf_bytes(&[
            ("3D/3dmodel.model", b"<model unit=\"millimeter\"/>".to_vec()),
            (RANGES_MEMBER, pad_xml_to_size(RANGES_XML, 2048)),
        ]);
        let f = temp_3mf_file(&bytes);
        let tight = kilobyte_limits(1024);
        let loose = kilobyte_limits(4096);

        let err = read_3mf_layer_config_ranges_with_limits(f.path(), &tight)
            .expect_err("a 2048-byte range member must be rejected at a 1024-byte cap");
        match &err {
            LayerRangeParseError::ArchiveRead { detail } => {
                assert!(
                    detail.contains(RANGES_MEMBER),
                    "detail must name the member: {detail}"
                );
                assert!(
                    detail.contains("2048"),
                    "detail must name the byte length: {detail}"
                );
                assert!(
                    detail.contains("1024"),
                    "detail must name the limit: {detail}"
                );
            }
            other => panic!("expected ArchiveRead, got {other:?}"),
        }

        let at_loose = read_3mf_layer_config_ranges_with_limits(f.path(), &loose)
            .expect("the 4096 cap reads the 2048-byte member");
        let at_default = read_3mf_layer_config_ranges(f.path())
            .expect("default limits read the 2048-byte member");
        assert_eq!(
            at_loose, at_default,
            "the 4096 cap returns what the default limits return"
        );
        assert_eq!(at_default.len(), 1);
        assert_eq!(at_default[0].object_ordinal, 1);
        assert_eq!(at_default[0].min_z, 0.4);
        assert_eq!(at_default[0].max_z, 0.8);

        // A 3MF with no range member still returns Ok(Vec::new()) at the
        // tight cap: the cap must not reject archives that legitimately omit
        // the member.
        let no_member = temp_3mf_file(&build_3mf_bytes(&[(
            "3D/3dmodel.model",
            b"<model unit=\"millimeter\"/>".to_vec(),
        )]));
        let empty = read_3mf_layer_config_ranges_with_limits(no_member.path(), &tight)
            .expect("an absent range member is an empty success even at the tight cap");
        assert!(empty.is_empty());
    }
}
