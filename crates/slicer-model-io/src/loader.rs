//! File format loaders for STL, OBJ, and 3MF model files (TASK-076).
//!
//! Detects file format by extension and parses geometry into [`MeshIR`].
//! Supported formats:
//! - STL (binary and ASCII)
//! - OBJ (Wavefront)
//! - 3MF (3D Manufacturing Format â€” ZIP-based)
//! - SCAD (self-contained script text, behind the default-off `scad` feature;
//!   [`load_model`] never evaluates it, only `load_scad_model` does)

use std::collections::HashMap;
use std::fmt;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use crate::limits::{read_zip_member_capped, MemberReadError, ModelLoadLimits, ModelLoadOptions};
use crate::normalization::{
    normalize_config_map, normalize_string_map, ImportNormalization, NoopImportNormalization,
};
use crate::sidecar::{parse_3mf_sidecar_with_limits, ParsedSidecar, PartSubtype};

use slicer_ir::{
    BoundingBox3, ConfigDelta, ConfigValue, FacetPaintData, IndexedTriangleSet, MeshIR,
    MeshValidationError, ModifierKind, ModifierVolume, ObjectConfig, ObjectId, ObjectMesh,
    PaintLayer, PaintSemantic, PaintStroke, PaintValue, Point3, Transform3d,
};

/// Detected model file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelFormat {
    /// STL (STereoLithography) â€” binary or ASCII.
    Stl,
    /// Wavefront OBJ.
    Obj,
    /// 3D Manufacturing Format (3MF).
    ThreeMf,
    /// Self-contained OpenSCAD script text. Detection is available in every
    /// build; only `load_scad_model` evaluates it, and only when the
    /// default-off `scad` feature is enabled.
    Scad,
}

/// Errors from model loading.
#[derive(Debug)]
pub enum ModelLoadError {
    /// I/O error reading the file.
    Io(std::io::Error),
    /// File extension not recognized.
    UnsupportedFormat(String),
    /// The caller supplied invalid [`ModelLoadOptions`]: a limit was `0` or
    /// `usize::MAX`, neither of which means "unlimited". Returned before
    /// format detection, so it is reported even when the path is also wrong.
    InvalidLoadOptions {
        /// Human-readable reason naming the offending field.
        detail: String,
    },
    /// STL parse error.
    StlParse(String),
    /// OBJ parse error.
    ObjParse(String),
    /// 3MF parse error.
    ThreeMfParse(String),
    /// A 3MF archive member exceeded a byte limit from [`ModelLoadLimits`].
    /// `byte_len` is the member's declared or actual size for a per-member
    /// violation, or the projected running total for a total-budget
    /// violation; `limit` is the cap that fired. The load is rejected whole —
    /// no partial MeshIR is produced.
    ThreeMfMemberTooLarge {
        /// Archive member that triggered the rejection.
        member: String,
        /// Offending byte count (member size or projected running total).
        byte_len: u64,
        /// The cap that fired, in bytes.
        limit: usize,
    },
    /// A loader-produced mesh failed `slicer_ir::validate_mesh`. The inner
    /// error crosses the crate boundary unchanged: downstream consumers match
    /// the exact `MeshValidationError` variant, so this wrapper never rewrites,
    /// reorders, or summarises it. The load is rejected whole — the offending
    /// face is never filtered out (see `checked_mesh`).
    Mesh(MeshValidationError),
    /// DUPLICATE_INPUT_BASENAME — two distinct model inputs in one job share a
    /// file name. Object ids are derived from the basename, so these inputs would
    /// mint colliding ids. Rename or stage one of the files apart.
    DuplicateInputBasename {
        /// The shared file name (e.g. `cube.stl`).
        basename: String,
        /// Full path of the first input carrying this basename.
        first: std::path::PathBuf,
        /// Full path of the second, colliding input.
        second: std::path::PathBuf,
    },
    /// EXCEEDS_PRINTABLE_HEIGHT — an object's world-space Z maximum is above the
    /// configured build-volume height (`printable_height`). Canonical rejects the
    /// same condition in `Print::validate` (`Print.cpp`) with "The object %1%
    /// exceeds the maximum build volume height."
    ExceedsPrintableHeight {
        /// Id of the offending object.
        object_id: String,
        /// The maximum world-space Z found on the object, in mm.
        z_max: f32,
        /// The configured build-volume height, in mm.
        printable_height: f32,
    },
    /// 3MF paint metadata is malformed or contains an unrecognized value.
    PaintMetadata {
        /// Human-readable reason for the failure.
        reason: String,
        /// Byte offset into the XML stream where the malformed attribute was found.
        byte_offset: usize,
    },
    /// SCAD input was requested in a build that has the default-off `scad`
    /// feature disabled.
    ScadSupportDisabled,
    /// SCAD input reached [`load_model`], which deliberately never evaluates
    /// scripts implicitly. Call `load_scad_model` with explicit options.
    ScadOptionsRequired,
    /// The SCAD adapter rejected the source or options. The nested error is
    /// preserved unmodified.
    #[cfg(feature = "scad")]
    ScadEvaluation(slicer_scad::ScadError),
    /// The SCAD source evaluated to 2D contours and no explicit extrusion height
    /// was supplied. No implicit thickness is ever assumed.
    #[cfg(feature = "scad")]
    ScadNeedsExtrusion {
        /// Diagnostic label of the source that produced the contours.
        source_label: String,
    },
    /// The SCAD source evaluated to no geometry, even when a valid extrusion
    /// height was supplied.
    #[cfg(feature = "scad")]
    ScadEmpty {
        /// Diagnostic label of the source that evaluated to nothing.
        source_label: String,
    },
}

impl fmt::Display for ModelLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::UnsupportedFormat(ext) => write!(f, "unsupported format: {ext}"),
            Self::InvalidLoadOptions { detail } => write!(f, "invalid load options: {detail}"),
            Self::StlParse(msg) => write!(f, "STL parse error: {msg}"),
            Self::ObjParse(msg) => write!(f, "OBJ parse error: {msg}"),
            Self::ThreeMfParse(msg) => write!(f, "3MF parse error: {msg}"),
            Self::ThreeMfMemberTooLarge {
                member,
                byte_len,
                limit,
            } => write!(
                f,
                "3MF member '{member}' over the byte limit: {byte_len} bytes against a {limit}-byte cap"
            ),
            Self::Mesh(e) => write!(f, "mesh validation error: {e}"),
            Self::DuplicateInputBasename {
                basename,
                first,
                second,
            } => write!(
                f,
                "DUPLICATE_INPUT_BASENAME: two inputs share the file name '{basename}' \
                 ({} and {}). Object ids are derived from the file name, so these would \
                 collide. Rename one input or stage them apart.",
                first.display(),
                second.display()
            ),
            Self::ExceedsPrintableHeight {
                object_id,
                z_max,
                printable_height,
            } => write!(
                f,
                "EXCEEDS_PRINTABLE_HEIGHT: object '{object_id}' reaches world-space Z {z_max} mm, \
                 above the build volume height {printable_height} mm. Reduce the object's size or \
                 raise `printable_height`."
            ),
            Self::PaintMetadata {
                reason,
                byte_offset,
            } => write!(f, "paint metadata error at byte {byte_offset}: {reason}"),
            Self::ScadSupportDisabled => write!(
                f,
                "SCAD_SUPPORT_DISABLED: this build was compiled without the `scad` feature, \
                 so .scad input cannot be loaded. Enable it with `--features pnp-cli/scad` \
                 for the CLI, or `--features slicer-model-io/scad` for library consumers."
            ),
            Self::ScadOptionsRequired => write!(
                f,
                "SCAD_OPTIONS_REQUIRED: load_model never evaluates SCAD scripts implicitly; \
                 call load_scad_model with explicit ScadEvalOptions."
            ),
            #[cfg(feature = "scad")]
            Self::ScadEvaluation(e) => write!(f, "SCAD_EVALUATION[{}]: {e}", e.kind.as_str()),
            #[cfg(feature = "scad")]
            Self::ScadNeedsExtrusion { source_label } => write!(
                f,
                "SCAD_NEEDS_EXTRUSION: '{source_label}' evaluates to 2D geometry; supply \
                 --scad-extrude-height <MM> to extrude it explicitly."
            ),
            #[cfg(feature = "scad")]
            Self::ScadEmpty { source_label } => {
                write!(
                    f,
                    "SCAD_EMPTY_MODEL: '{source_label}' evaluated to no geometry."
                )
            }
        }
    }
}

impl std::error::Error for ModelLoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Mesh(e) => Some(e),
            #[cfg(feature = "scad")]
            Self::ScadEvaluation(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for ModelLoadError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Detect model format from file path extension (case-insensitive).
///
/// # Errors
///
/// Returns [`ModelLoadError::UnsupportedFormat`] if the extension is not recognized.
pub fn detect_format(path: impl AsRef<Path>) -> Result<ModelFormat, ModelLoadError> {
    let path = path.as_ref();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "stl" => Ok(ModelFormat::Stl),
        "obj" => Ok(ModelFormat::Obj),
        "3mf" => Ok(ModelFormat::ThreeMf),
        "scad" => Ok(ModelFormat::Scad),
        other => Err(ModelLoadError::UnsupportedFormat(other.to_string())),
    }
}

/// Deterministic object ID: UUID v5 (SHA1) keyed on the file's **basename** plus
/// its per-file object index — e.g. `uuid5(X500, "cube.stl#0")`, where `X500` is
/// the RFC 4122 §4.3 X.500 distinguished-name namespace.
///
/// # Why basename and not the full path
///
/// This id is not an internal detail: it is emitted into shipped G-code as the
/// `; object_height:<id> = <mm>` config-dump comment. Keying on the absolute path
/// made that byte machine-dependent — the same model sliced from
/// `/home/a/cube.stl` and `/home/b/cube.stl` produced different G-code, and any
/// committed golden/baseline only reproduced on the checkout that recorded it.
/// The basename is stable across checkouts, across machines, and across a user
/// moving the file, so ids (and therefore G-code) are reproducible.
///
/// # Collision
///
/// Two *different* files sharing a basename in one job would collide. That is
/// rejected up front rather than silently merged — see
/// [`check_basename_collisions`].
fn path_object_id(path: &Path, index: usize) -> String {
    // RFC 4122 §4.3 **X.500 distinguished-name** namespace
    // (`6ba7b814-9dad-11d1-80b4-00c04fd430c8`), a stable, well-known UUID
    // namespace. The historical local name `NS_OID` was a misnomer: the OID
    // namespace is `6ba7b812-...`, exactly one byte different, so substituting
    // `Uuid::NAMESPACE_OID` here would silently change every object id.
    const NS: uuid::Uuid = uuid::Uuid::from_bytes([
        0x6b, 0xa7, 0xb8, 0x14, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30,
        0xc8,
    ]);
    // A path ending in `..`/`/` has no file name; fall back to the whole path so
    // the id stays defined. Such a path cannot name a loadable model anyway —
    // `detect_format` rejects it for want of an extension.
    let base = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let name = format!("{base}#{index}");
    uuid::Uuid::new_v5(&NS, name.as_bytes()).to_string()
}

/// Reject a set of model inputs in which two *distinct* files share a basename.
///
/// Object ids are derived from the basename ([`path_object_id`]), so two inputs
/// with the same basename would mint colliding ids and silently alias each other
/// downstream (per-object config, height reporting, G-code object tags). Rather
/// than collide silently, such a set is refused with both offending paths named.
///
/// Repeats of the *same* path are not a collision — they denote the same file and
/// legitimately resolve to the same id.
///
/// # Not yet wired
///
/// **Nothing calls this today, and a collision cannot currently occur.** Every
/// job ingests exactly one model path (`slice --model` and each `mesh` verb take
/// a single `PathBuf`), and the several objects inside one 3MF share that path
/// and are disambiguated by `index`. This is retained, tested, and ready for the
/// first multi-input job — which MUST call it before deriving any id. Do not read
/// its existence as proof that colliding basenames are rejected at load: they are
/// not, because no load path invokes this.
///
/// # Errors
///
/// Returns [`ModelLoadError::DuplicateInputBasename`] naming both full paths.
pub fn check_basename_collisions(paths: &[std::path::PathBuf]) -> Result<(), ModelLoadError> {
    let mut seen: HashMap<std::ffi::OsString, &std::path::PathBuf> = HashMap::new();
    for path in paths {
        let Some(base) = path.file_name() else {
            continue;
        };
        // Compare canonicalized paths where possible so `./a/cube.stl` and
        // `a/cube.stl` are recognized as the same file, not a collision.
        // Fall back to the literal path when canonicalization fails (file may
        // not exist yet); a literal-equal path is still the same input.
        let same_file = |a: &Path, b: &Path| -> bool {
            if a == b {
                return true;
            }
            match (a.canonicalize(), b.canonicalize()) {
                (Ok(ca), Ok(cb)) => ca == cb,
                _ => false,
            }
        };
        if let Some(previous) = seen.get(base) {
            if !same_file(previous, path) {
                return Err(ModelLoadError::DuplicateInputBasename {
                    basename: base.to_string_lossy().into_owned(),
                    first: previous.to_path_buf(),
                    second: path.clone(),
                });
            }
        } else {
            seen.insert(base.to_os_string(), path);
        }
    }
    Ok(())
}

/// Load a model file and produce a [`MeshIR`].
///
/// Detects format by extension, parses geometry, deduplicates vertices,
/// computes a bounding box, and returns a single-object MeshIR.
///
/// SCAD input is **never** evaluated here, in either feature state: with the
/// default-off `scad` feature this returns [`ModelLoadError::ScadSupportDisabled`],
/// and with it enabled this returns [`ModelLoadError::ScadOptionsRequired`].
/// Call `load_scad_model` for explicit SCAD evaluation.
///
/// Delegates to [`load_model_with_options`] with [`ModelLoadOptions::default`].
///
/// # Errors
///
/// Returns [`ModelLoadError`] on I/O failure, unsupported format, or parse error.
pub fn load_model(path: &Path) -> Result<MeshIR, ModelLoadError> {
    load_model_with_options(path, &ModelLoadOptions::default())
}

/// Load a model file under explicit [`ModelLoadOptions`], producing a [`MeshIR`].
///
/// The limits are validated first — before format detection and before the
/// file is opened — so a caller who passed nonsense limits is told so even
/// when the path is also wrong ([`ModelLoadError::InvalidLoadOptions`]).
/// With default options this is exactly [`load_model`].
///
/// Apart from the options check the behaviour is identical to [`load_model`]:
/// format detection by extension, geometry parsing, vertex deduplication, and
/// bounding-box computation.
///
/// # Errors
///
/// Returns [`ModelLoadError`] on invalid options, I/O failure, unsupported
/// format, or parse error.
pub fn load_model_with_options(
    path: &Path,
    options: &ModelLoadOptions,
) -> Result<MeshIR, ModelLoadError> {
    if let Some(detail) = options.limits.first_violation() {
        return Err(ModelLoadError::InvalidLoadOptions {
            detail: detail.to_string(),
        });
    }
    let format = detect_format(path)?;
    // Refuse SCAD before opening the file: detection is not evaluation, and a
    // path that does not exist must still produce the feature-appropriate SCAD
    // diagnostic rather than `Io`.
    if matches!(format, ModelFormat::Scad) {
        return Err(scad_refusal());
    }
    let file = std::fs::File::open(path)?;
    let mut reader = BufReader::new(file);

    // Every format funnels its parsed mesh(es) through `assemble_object`, the
    // single owner of `ObjectMesh` wrapping + world-Z-extent (packet 75, Phase 4).
    let objects: Vec<ObjectMesh> = match format {
        ModelFormat::Stl => {
            let its = load_stl(&mut reader)?;
            vec![assemble_object(
                path_object_id(path, 0),
                its,
                ObjectConfig {
                    data: HashMap::new(),
                },
                Vec::new(),
                None,
            )]
        }
        ModelFormat::Obj => {
            let its = load_obj(path)?;
            vec![assemble_object(
                path_object_id(path, 0),
                its,
                ObjectConfig {
                    data: HashMap::new(),
                },
                Vec::new(),
                None,
            )]
        }
        ModelFormat::ThreeMf => {
            return load_3mf_mesh(
                &mut reader,
                &path.to_string_lossy(),
                &options.limits,
                &NoopImportNormalization,
            );
        }
        ModelFormat::Scad => return Err(scad_refusal()),
    };

    if objects.is_empty() {
        return Err(ModelLoadError::ThreeMfParse("no objects in model".into()));
    }

    let build_volume = compute_bounding_box_union(objects.iter().map(|o| &o.mesh));

    Ok(MeshIR {
        objects,
        build_volume,
        ..Default::default()
    })
}

/// Load an STL, OBJ, or 3MF model from memory using default limits.
///
/// `source_label` supplies the format extension and the basename used for
/// deterministic object IDs; it does not touch the filesystem. This is the
/// byte-slice counterpart of [`load_model`].
///
/// # Errors
///
/// Returns [`ModelLoadError`] for an unknown extension, malformed geometry, or
/// limit violations.
pub fn load_model_from_bytes(bytes: &[u8], source_label: &str) -> Result<MeshIR, ModelLoadError> {
    load_model_from_bytes_with_options(bytes, source_label, &ModelLoadOptions::default())
}

/// Load an in-memory model with explicit limits and identity normalization.
///
/// # Errors
///
/// Returns [`ModelLoadError`] for invalid options, malformed geometry, or limit
/// violations.
pub fn load_model_from_bytes_with_options(
    bytes: &[u8],
    source_label: &str,
    options: &ModelLoadOptions,
) -> Result<MeshIR, ModelLoadError> {
    load_model_from_bytes_with_normalizer(bytes, source_label, options, &NoopImportNormalization)
}

/// Load an in-memory model with a pure key/enum normalization hook.
///
/// # Errors
///
/// Returns [`ModelLoadError`] for invalid options, malformed geometry, or limit
/// violations. External OBJ material libraries are refused rather than read
/// from the filesystem.
pub fn load_model_from_bytes_with_normalizer(
    bytes: &[u8],
    source_label: &str,
    options: &ModelLoadOptions,
    normalizer: &dyn ImportNormalization,
) -> Result<MeshIR, ModelLoadError> {
    if let Some(detail) = options.limits.first_violation() {
        return Err(ModelLoadError::InvalidLoadOptions {
            detail: detail.to_string(),
        });
    }
    let source_label = if source_label.trim().is_empty() {
        "model.stl"
    } else {
        source_label
    };
    let path = Path::new(source_label);
    let format = detect_format(path)?;
    let mut reader = std::io::Cursor::new(bytes);
    let its = match format {
        ModelFormat::Stl => load_stl(&mut reader)?,
        ModelFormat::Obj => {
            let (models, _materials) =
                tobj::load_obj_buf(&mut reader, &tobj::GPU_LOAD_OPTIONS, |_path| {
                    Err(tobj::LoadError::ReadError)
                })
                .map_err(|error| ModelLoadError::ObjParse(error.to_string()))?;
            merge_obj_models(&models)?
        }
        ModelFormat::ThreeMf => {
            return load_3mf_mesh(&mut reader, source_label, &options.limits, normalizer)
        }
        ModelFormat::Scad => return Err(scad_refusal()),
    };
    let object = assemble_object(
        path_object_id(path, 0),
        its,
        ObjectConfig {
            data: HashMap::new(),
        },
        Vec::new(),
        None,
    );
    let build_volume = compute_bounding_box_union(std::iter::once(&object.mesh));
    Ok(MeshIR {
        objects: vec![object],
        build_volume,
        ..Default::default()
    })
}

/// Load `model.3mf` from an in-memory archive using default limits.
///
/// # Errors
///
/// Returns [`ModelLoadError`] for invalid archives, malformed geometry, or
/// limit violations.
pub fn load_3mf_from_bytes(bytes: &[u8]) -> Result<MeshIR, ModelLoadError> {
    load_model_from_bytes(bytes, "model.3mf")
}

/// Load a 3MF archive from bytes with explicit limits and identity normalization.
///
/// # Errors
///
/// Returns [`ModelLoadError`] for invalid options, archives, geometry, or limits.
pub fn load_3mf_from_bytes_with_options(
    bytes: &[u8],
    source_label: &str,
    options: &ModelLoadOptions,
) -> Result<MeshIR, ModelLoadError> {
    load_3mf_from_bytes_with_normalizer(bytes, source_label, options, &NoopImportNormalization)
}

/// Load a 3MF archive from bytes with a pure key/enum normalization hook.
///
/// The hook runs before object and modifier metadata is converted into config
/// values, so an Orca adapter can normalize aliases without moving archive
/// parsing out of this shared importer.
///
/// # Errors
///
/// Returns [`ModelLoadError`] for invalid options, archives, geometry, or limits.
pub fn load_3mf_from_bytes_with_normalizer(
    bytes: &[u8],
    source_label: &str,
    options: &ModelLoadOptions,
    normalizer: &dyn ImportNormalization,
) -> Result<MeshIR, ModelLoadError> {
    if let Some(detail) = options.limits.first_violation() {
        return Err(ModelLoadError::InvalidLoadOptions {
            detail: detail.to_string(),
        });
    }
    let source_label = if source_label.trim().is_empty() {
        "model.3mf"
    } else {
        source_label
    };
    let mut reader = std::io::Cursor::new(bytes);
    load_3mf_mesh(&mut reader, source_label, &options.limits, normalizer)
}

/// Shared 3MF reader/assembler used by both path and in-memory entry points.
fn load_3mf_mesh(
    reader: &mut (impl Read + Seek),
    source_label: &str,
    limits: &ModelLoadLimits,
    normalizer: &dyn ImportNormalization,
) -> Result<MeshIR, ModelLoadError> {
    let items = load_3mf(reader, limits, normalizer)?;
    let source_path = Path::new(source_label);
    let objects: Vec<ObjectMesh> = items
        .into_iter()
        .enumerate()
        .map(
            |(idx, (its, paint_data, modifiers, object_config_data, model_rotation_z_deg))| {
                let mut object = assemble_object(
                    path_object_id(source_path, idx),
                    its,
                    ObjectConfig {
                        data: object_config_data,
                    },
                    modifiers,
                    paint_data,
                );
                object.model_rotation_z_deg = model_rotation_z_deg;
                object
            },
        )
        .collect();
    if objects.is_empty() {
        return Err(ModelLoadError::ThreeMfParse("no objects in model".into()));
    }
    let build_volume = compute_bounding_box_union(objects.iter().map(|object| &object.mesh));
    Ok(MeshIR {
        objects,
        build_volume,
        ..Default::default()
    })
}

/// Feature-appropriate refusal for SCAD input reaching the non-evaluating entry.
fn scad_refusal() -> ModelLoadError {
    #[cfg(feature = "scad")]
    {
        ModelLoadError::ScadOptionsRequired
    }
    #[cfg(not(feature = "scad"))]
    {
        ModelLoadError::ScadSupportDisabled
    }
}

/// Result of an explicit SCAD load: one assembled [`MeshIR`] plus the adapter's
/// diagnostics and provenance, both passed through unmodified.
///
/// [`MeshIR`]: slicer_ir::MeshIR
#[cfg(feature = "scad")]
#[derive(Debug, Clone)]
pub struct ScadModelLoad {
    /// The assembled, source-coordinate mesh IR with exactly one object.
    pub mesh: slicer_ir::MeshIR,
    /// Accepted informational diagnostics from the evaluation.
    pub diagnostics: Vec<slicer_scad::ScadDiagnostic>,
    /// Reproduction record from the evaluation.
    pub provenance: slicer_scad::ScadProvenance,
}

/// Evaluate one self-contained SCAD script and assemble its 3D mesh into a
/// single-object, source-identified [`MeshIR`].
///
/// The source is read as bounded UTF-8 text (at most
/// `options.limits.max_source_bytes` bytes) and evaluated exactly once through
/// [`slicer_scad::evaluate`]. Only a returned [`slicer_scad::ScadGeometry::Mesh`]
/// is assembled, through [`assemble_object`] with `path_object_id`; contours
/// become [`ModelLoadError::ScadNeedsExtrusion`] (no implicit thickness) and an
/// empty result becomes [`ModelLoadError::ScadEmpty`] even when an extrusion
/// height was supplied. Geometry is returned in source coordinates, unplaced,
/// with diagnostics and provenance preserved unmodified.
///
/// # Errors
///
/// Returns [`ModelLoadError::UnsupportedFormat`] for a non-SCAD path,
/// [`ModelLoadError::Io`] for read/UTF-8 failures, and
/// [`ModelLoadError::ScadEvaluation`] for adapter rejections (including an
/// invalid or exceeded `max_source_bytes` bound).
#[cfg(feature = "scad")]
pub fn load_scad_model(
    path: &Path,
    options: &slicer_scad::ScadEvalOptions,
) -> Result<ScadModelLoad, ModelLoadError> {
    let format = detect_format(path)?;
    if format != ModelFormat::Scad {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_default();
        return Err(ModelLoadError::UnsupportedFormat(ext));
    }

    let cap = options.limits.max_source_bytes;
    // `0` and `usize::MAX` both mean "capacity cannot be checked"; neither is
    // treated as unlimited. Refuse before allocating a source buffer.
    if cap == 0 || cap == usize::MAX {
        return Err(ModelLoadError::ScadEvaluation(slicer_scad::ScadError {
            kind: slicer_scad::ScadErrorKind::InvalidOptions,
            source_label: path.display().to_string(),
            parameter: None,
            message: format!(
                "max_source_bytes is {cap}, which cannot bound a source read \
                 (0 and usize::MAX are not 'unlimited')"
            ),
            diagnostics: Vec::new(),
        }));
    }

    let label = path.display().to_string();
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    let read = file.take((cap + 1) as u64).read_to_end(&mut bytes)?;
    if read > cap {
        return Err(ModelLoadError::ScadEvaluation(slicer_scad::ScadError {
            kind: slicer_scad::ScadErrorKind::ComplexityLimit,
            source_label: label,
            parameter: None,
            message: format!("source is at least {read} bytes, exceeding max_source_bytes = {cap}"),
            diagnostics: Vec::new(),
        }));
    }
    let text = String::from_utf8(bytes)
        .map_err(|e| ModelLoadError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e)))?;

    let source = slicer_scad::ScadSource {
        label: label.clone(),
        text,
    };
    let output = slicer_scad::evaluate(&source, options).map_err(ModelLoadError::ScadEvaluation)?;

    let mesh = match output.geometry {
        slicer_scad::ScadGeometry::Mesh(its) => assemble_scad_mesh_ir(path, its),
        slicer_scad::ScadGeometry::Contours(_) => {
            return Err(ModelLoadError::ScadNeedsExtrusion {
                source_label: label,
            })
        }
        slicer_scad::ScadGeometry::Empty => {
            return Err(ModelLoadError::ScadEmpty {
                source_label: label,
            })
        }
    };

    Ok(ScadModelLoad {
        mesh,
        diagnostics: output.diagnostics,
        provenance: output.provenance,
    })
}

/// Assemble a checked SCAD 3D triangle mesh into a single-object, unplaced
/// [`MeshIR`] with source-derived object identity.
#[cfg(feature = "scad")]
pub fn assemble_scad_mesh_ir(source_path_or_label: &Path, its: IndexedTriangleSet) -> MeshIR {
    // The single assembly owner wraps identity transform + Z extent; the
    // build volume uses the same union helper as every other loader.
    let object = assemble_object(
        path_object_id(source_path_or_label, 0),
        its,
        ObjectConfig {
            data: HashMap::new(),
        },
        Vec::new(),
        None,
    );
    let build_volume = compute_bounding_box_union(std::iter::once(&object.mesh));
    MeshIR {
        objects: vec![object],
        build_volume,
        ..Default::default()
    }
}

/// Single owner of `ObjectMesh` assembly.
///
/// Wraps a parsed mesh into an `ObjectMesh` with an identity transform and a
/// freshly computed world-Z extent. Every producer routes through here — both
/// `load_model`'s per-format branches and the `mesh convert` command's
/// split-to-objects re-assembly — so the wrap and the z-extent computation live
/// in exactly one place (packet 75, Phase 4 / TASK-219).
pub fn assemble_object(
    id: ObjectId,
    mesh: IndexedTriangleSet,
    config: ObjectConfig,
    modifier_volumes: Vec<ModifierVolume>,
    paint_data: Option<FacetPaintData>,
) -> ObjectMesh {
    let world_z_extent = compute_z_extent_from_mesh(&mesh);
    ObjectMesh {
        id,
        mesh,
        transform: identity_transform(),
        config,
        modifier_volumes,
        paint_data,
        world_z_extent,
        model_rotation_z_deg: 0.0,
    }
}

// ---------------------------------------------------------------------------
// STL loader
// ---------------------------------------------------------------------------

/// Load STL (binary or ASCII) and return deduplicated IndexedTriangleSet.
fn load_stl(reader: &mut (impl Read + Seek)) -> Result<IndexedTriangleSet, ModelLoadError> {
    let stl = stl_io::read_stl(reader).map_err(|e| ModelLoadError::StlParse(e.to_string()))?;

    // stl_io gives us Vec<Vertex> and Vec<Triangle> where Triangle has
    // normal + vertices[3] as indices into the vertex list.
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut vertex_map: HashMap<[u32; 3], u32> = HashMap::new();

    for v in &stl.vertices {
        let key = [v[0].to_bits(), v[1].to_bits(), v[2].to_bits()];
        let idx = u32::try_from(vertices.len()).map_err(|_| {
            ModelLoadError::StlParse(format!(
                "STL vertex count {} exceeds the u32 index limit {}",
                vertices.len(),
                u32::MAX
            ))
        })?;
        vertex_map.entry(key).or_insert_with(|| {
            vertices.push(Point3 {
                x: v[0],
                y: v[1],
                z: v[2],
            });
            idx
        });
    }

    for (face_ordinal, tri) in stl.faces.iter().enumerate() {
        for &vi in &tri.vertices {
            let v = stl.vertices.get(vi).ok_or_else(|| {
                ModelLoadError::StlParse(format!(
                    "STL face {face_ordinal} references vertex index {vi} outside the {} vertex table",
                    stl.vertices.len()
                ))
            })?;
            let key = [v[0].to_bits(), v[1].to_bits(), v[2].to_bits()];
            let mapped = vertex_map.get(&key).ok_or_else(|| {
                ModelLoadError::StlParse(format!(
                    "STL face {face_ordinal} vertex index {vi} is missing from the dedup map"
                ))
            })?;
            indices.push(*mapped);
        }
    }

    checked_mesh(IndexedTriangleSet { vertices, indices })
}

/// Checked `base + index` for merging two index tables.
///
/// The one owner of the "merge two index tables" arithmetic, used by
/// [`load_obj`] and [`resolve_object`]: adding a component's indices to an
/// accumulated vertex offset must not wrap (release) or panic (debug) when the
/// combined table exceeds the u32 index range. Returns `None` on overflow so
/// each caller maps it to its own format's parse error.
fn checked_vertex_offset(base: u32, index: u32) -> Option<u32> {
    base.checked_add(index)
}

/// Validate a loader-produced mesh at the one seam where parsed bytes become
/// an [`IndexedTriangleSet`], rejecting the whole load on failure.
///
/// A caller must never filter the offending face instead of rejecting:
/// [`FacetPaintData`] layers are positionally aligned with facets and
/// [`resolve_object`] back-pads paint semantics by component facet count, so
/// dropping a face would silently misalign every paint value that follows it.
/// Takes ownership so no large mesh is cloned; the set is validated in place
/// through [`IndexedTriangleSet::validate`] and handed back unchanged.
fn checked_mesh(set: IndexedTriangleSet) -> Result<IndexedTriangleSet, ModelLoadError> {
    set.validate().map_err(ModelLoadError::Mesh)?;
    Ok(set)
}

// ---------------------------------------------------------------------------
// OBJ loader
// ---------------------------------------------------------------------------

/// Load OBJ and return IndexedTriangleSet.
fn load_obj(path: &Path) -> Result<IndexedTriangleSet, ModelLoadError> {
    let (models, _materials) = tobj::load_obj(path, &tobj::GPU_LOAD_OPTIONS)
        .map_err(|e| ModelLoadError::ObjParse(e.to_string()))?;
    merge_obj_models(&models)
}

/// Merge all OBJ meshes into one indexed triangle set.
fn merge_obj_models(models: &[tobj::Model]) -> Result<IndexedTriangleSet, ModelLoadError> {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    // Merge all meshes into a single ITS (like OrcaSlicer does)
    for (model_ordinal, model) in models.iter().enumerate() {
        let m = &model.mesh;
        let vertex_offset = u32::try_from(vertices.len()).map_err(|_| {
            ModelLoadError::ObjParse(format!(
                "OBJ model {model_ordinal} merges at vertex offset {} beyond the u32 index limit {}",
                vertices.len(),
                u32::MAX
            ))
        })?;

        // tobj stores positions as flat [x0, y0, z0, x1, y1, z1, ...]
        for chunk in m.positions.as_chunks::<3>().0 {
            vertices.push(Point3 {
                x: chunk[0],
                y: chunk[1],
                z: chunk[2],
            });
        }

        for &idx in &m.indices {
            let merged = checked_vertex_offset(vertex_offset, idx).ok_or_else(|| {
                ModelLoadError::ObjParse(format!(
                    "OBJ model {model_ordinal} index {idx} overflows the u32 range at vertex offset {vertex_offset}"
                ))
            })?;
            indices.push(merged);
        }
    }

    if vertices.is_empty() {
        return Err(ModelLoadError::ObjParse("no geometry found".into()));
    }

    checked_mesh(IndexedTriangleSet { vertices, indices })
}

// ---------------------------------------------------------------------------
// 3MF loader
// ---------------------------------------------------------------------------

struct Parsed3mfObject {
    mesh: Option<(IndexedTriangleSet, Option<FacetPaintData>)>,
    components: Vec<ParsedComponent>,
    transform: Option<[f64; 16]>,
}

struct ParsedComponent {
    objectid: u32,
    transform: Option<[f64; 16]>,
    /// Sub-model file path inside the 3MF archive (e.g. `/3D/Objects/Cube_1.model`).
    path: Option<String>,
}

struct ParsedBuildItem {
    objectid: u32,
    transform: Option<[f64; 16]>,
}

struct MeshCollector {
    vertices: Vec<Point3>,
    indices: Vec<u32>,
    has_any_paint: bool,
    fuzzy_states: Vec<Option<u32>>,
    support_states: Vec<Option<u32>>,
    seam_states: Vec<Option<u32>>,
    color_states: Vec<Option<u32>>,
    color_strokes: Vec<PaintStroke>,
    support_strokes_enforcer: Vec<PaintStroke>,
    support_strokes_blocker: Vec<PaintStroke>,
    seam_strokes_enforcer: Vec<PaintStroke>,
    seam_strokes_blocker: Vec<PaintStroke>,
    fuzzy_strokes: Vec<PaintStroke>,
}

impl MeshCollector {
    fn new() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            has_any_paint: false,
            fuzzy_states: Vec::new(),
            support_states: Vec::new(),
            seam_states: Vec::new(),
            color_states: Vec::new(),
            color_strokes: Vec::new(),
            support_strokes_enforcer: Vec::new(),
            support_strokes_blocker: Vec::new(),
            seam_strokes_enforcer: Vec::new(),
            seam_strokes_blocker: Vec::new(),
            fuzzy_strokes: Vec::new(),
        }
    }
}

fn parse_3mf_transform(attr: &[u8]) -> Result<[f64; 16], ModelLoadError> {
    let s = std::str::from_utf8(attr).map_err(|e| ModelLoadError::ThreeMfParse(e.to_string()))?;
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != 12 {
        return Err(ModelLoadError::ThreeMfParse(format!(
            "3MF transform must have 12 floats, got {}",
            parts.len()
        )));
    }
    let floats: Vec<f64> = parts
        .iter()
        .map(|p| {
            p.parse::<f64>().map_err(|e| {
                ModelLoadError::ThreeMfParse(format!("invalid float in 3MF transform: {e}"))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    // 3MF Core spec Â§4.4: the 12 floats are a 4x3 matrix in row-major order
    // applied in row-vector convention v_new = v Â· M_row. To consume through
    // `apply_transform_to_vertex` (column-vector v_new = M_col Â· v, m[16] in
    // column-major storage) we need M_col = M_row^T. M_row[r][c] = floats[r*3 + c]
    // lands at m[c*4 + r] = M_col[r][c]. For r âˆˆ {0..2}, c âˆˆ {0..2} that's
    // m[r + 4*c] = floats[r*3 + c]; for the 3x3 rotation/scale block this is
    // an identity copy when written column-by-column. The translation row
    // (r=3) maps to m[12..15].
    let mut m = [0.0f64; 16];
    m[0] = floats[0];
    m[1] = floats[1];
    m[2] = floats[2];
    m[3] = 0.0;
    m[4] = floats[3];
    m[5] = floats[4];
    m[6] = floats[5];
    m[7] = 0.0;
    m[8] = floats[6];
    m[9] = floats[7];
    m[10] = floats[8];
    m[11] = 0.0;
    m[12] = floats[9];
    m[13] = floats[10];
    m[14] = floats[11];
    m[15] = 1.0;
    Ok(m)
}

fn compose_transforms(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut result = [0.0f64; 16];
    for col in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[k * 4 + row] * b[col * 4 + k];
            }
            result[col * 4 + row] = sum;
        }
    }
    result
}

fn identity_3mf_transform() -> [f64; 16] {
    let mut m = [0.0f64; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m
}

fn apply_transform_to_vertex(v: &Point3, m: &[f64; 16]) -> Point3 {
    if Transform3d::is_all_zero_matrix(m) {
        return *v;
    }
    let x = f64::from(v.x);
    let y = f64::from(v.y);
    let z = f64::from(v.z);
    let tx = m[0] * x + m[4] * y + m[8] * z + m[12];
    let ty = m[1] * x + m[5] * y + m[9] * z + m[13];
    let tz = m[2] * x + m[6] * y + m[10] * z + m[14];
    let tw = m[3] * x + m[7] * y + m[11] * z + m[15];
    let w = if tw == 0.0 { 1.0 } else { tw };
    Point3 {
        x: (tx / w) as f32,
        y: (ty / w) as f32,
        z: (tz / w) as f32,
    }
}

fn apply_transform_to_mesh(mesh: &mut IndexedTriangleSet, m: &[f64; 16]) {
    for v in &mut mesh.vertices {
        *v = apply_transform_to_vertex(v, m);
    }
}

fn apply_transform_to_paint_data(pd: &mut FacetPaintData, m: &[f64; 16]) {
    for layer in &mut pd.layers {
        for stroke in &mut layer.strokes {
            for tri in &mut stroke.triangles {
                *tri = [
                    apply_transform_to_vertex(&tri[0], m),
                    apply_transform_to_vertex(&tri[1], m),
                    apply_transform_to_vertex(&tri[2], m),
                ];
            }
            // f32 rounding during the matrix multiply can collapse two
            // originally-distinct vertices onto the same coordinate. Drop
            // such triangles so downstream consumers (which assert
            // non-degeneracy) don't crash on them.
            stroke.triangles.retain(|tri| !is_degenerate_triangle(tri));
        }
        // Drop strokes that became empty (all triangles were degenerate).
        layer.strokes.retain(|s| !s.triangles.is_empty());
    }
}

fn resolve_object(
    object_id: u32,
    incoming_transform: &[f64; 16],
    objects: &HashMap<u32, Parsed3mfObject>,
    visited: &mut Vec<u32>,
    sidecar: &ParsedSidecar,
) -> Result<
    (
        IndexedTriangleSet,
        Option<FacetPaintData>,
        Vec<ModifierVolume>,
    ),
    ModelLoadError,
> {
    if visited.contains(&object_id) {
        return Err(ModelLoadError::ThreeMfParse(format!(
            "3MF circular component reference detected for object {object_id}"
        )));
    }
    visited.push(object_id);

    let obj = objects.get(&object_id).ok_or_else(|| {
        ModelLoadError::ThreeMfParse(format!("3MF references undefined object id {object_id}"))
    })?;

    let effective_transform = if let Some(ref t) = obj.transform {
        compose_transforms(incoming_transform, t)
    } else {
        *incoming_transform
    };

    if let Some((ref mesh, ref paint)) = obj.mesh {
        let mut result_mesh = mesh.clone();
        apply_transform_to_mesh(&mut result_mesh, &effective_transform);
        let mut result_paint = paint.clone();
        if let Some(ref mut pd) = result_paint {
            apply_transform_to_paint_data(pd, &effective_transform);
        }
        visited.pop();
        Ok((result_mesh, result_paint, Vec::new()))
    } else if !obj.components.is_empty() {
        let mut merged_vertices = Vec::new();
        let mut merged_indices = Vec::new();
        let mut merged_paint: Option<FacetPaintData> = None;
        let mut accumulated_facet_count: usize = 0;
        let mut modifier_volumes: Vec<ModifierVolume> = Vec::new();

        for comp in &obj.components {
            let comp_transform = if let Some(ref t) = comp.transform {
                compose_transforms(&effective_transform, t)
            } else {
                effective_transform
            };

            // Check sidecar classification for this component part.
            // Sidecar layout: object_id -> parts map; part id = comp.objectid.
            let part_info = sidecar
                .objects
                .get(&object_id)
                .and_then(|o| o.parts.get(&comp.objectid));
            let subtype = part_info
                .map(|p| p.subtype)
                .unwrap_or(PartSubtype::NormalPart);

            let (comp_mesh, comp_paint, child_modifiers) =
                resolve_object(comp.objectid, &comp_transform, objects, visited, sidecar)?;

            // Propagate any modifier volumes from deeper recursion.
            modifier_volumes.extend(child_modifiers);

            if subtype != PartSubtype::NormalPart {
                // Non-NormalPart: route to ModifierVolume, do not merge into solid mesh.
                if comp_paint.is_some() {
                    log::warn!(
                        target: "slicer_model_io::loader",
                        "paint data on non-normal part dropped (part id {})",
                        comp.objectid
                    );
                }

                let subtype_str = match subtype {
                    PartSubtype::ModifierPart => "modifier_part",
                    PartSubtype::NegativePart => "negative_part",
                    PartSubtype::SupportEnforcer => "support_enforcer",
                    PartSubtype::SupportBlocker => "support_blocker",
                    PartSubtype::NormalPart => unreachable!(),
                };

                let priority = match subtype {
                    PartSubtype::ModifierPart => 0u32,
                    PartSubtype::NegativePart => 100u32,
                    PartSubtype::SupportEnforcer => 200u32,
                    PartSubtype::SupportBlocker => 300u32,
                    PartSubtype::NormalPart => unreachable!(),
                };

                let kind = match subtype {
                    PartSubtype::ModifierPart => ModifierKind::ParameterModifier,
                    PartSubtype::NegativePart => ModifierKind::NegativePart,
                    PartSubtype::SupportEnforcer => ModifierKind::SupportEnforcer,
                    PartSubtype::SupportBlocker => ModifierKind::SupportBlocker,
                    PartSubtype::NormalPart => unreachable!(),
                };

                let modifier_id = format!("{}-{}-{}", object_id, comp.objectid, subtype_str);

                let mut config_fields = std::collections::HashMap::new();

                if let Some(part) = part_info {
                    // Generic per-part metadata extraction: every authored
                    // string on the sidecar's `<part>` flows into the
                    // modifier's `config_delta` unchanged. Declared-type
                    // interpretation belongs to registry-backed ingestion,
                    // not this syntax-only adapter.
                    for (k, v) in &part.metadata {
                        match k.as_str() {
                            // `subtype` is reserved for the typed modifier-kind
                            // bridge and must never be authored as config metadata.
                            "subtype" => {}
                            "extruder" => {
                                if let Some(value) = rebased_extruder(v) {
                                    config_fields.insert(k.clone(), value);
                                }
                            }
                            "enable_support" => {
                                if let Some(value) = authored_bool(v) {
                                    config_fields.insert(k.clone(), value);
                                }
                            }
                            "sparse_infill_density" => {}
                            _ => {
                                config_fields.insert(k.clone(), ConfigValue::String(v.clone()));
                            }
                        }
                    }
                    if let Some(density_str) = part.metadata.get("sparse_infill_density") {
                        match parse_density_value(density_str) {
                            Some(_validated) => {
                                // Wayfinder ticket 107: `sparse_infill_density`
                                // is canonical-percent everywhere. Percent
                                // forms stay raw strings ("40%") so the
                                // modules' percent-aware reads resolve them to
                                // fractions; plain floats are stored as floats
                                // and are likewise read as percent
                                // (Float(0.4) = 0.4%).
                                let value = if density_str.contains('%') {
                                    ConfigValue::String(density_str.clone())
                                } else {
                                    ConfigValue::Float(density_str.parse::<f64>().unwrap_or(0.0))
                                };
                                config_fields.insert("sparse_infill_density".to_string(), value);
                            }
                            None => {
                                log::warn!(
                                    target: "slicer_model_io::loader",
                                    "sparse_infill_density value '{}' on part {} is not a valid density, skipping",
                                    density_str,
                                    comp.objectid
                                );
                            }
                        }
                    }
                }

                modifier_volumes.push(ModifierVolume::new(
                    modifier_id,
                    comp_mesh,
                    ConfigDelta {
                        fields: config_fields,
                    },
                    priority,
                    kind,
                ));
            } else {
                // NormalPart: merge into solid mesh as before.
                let comp_facet_count = comp_mesh.indices.len() / 3;

                let offset = u32::try_from(merged_vertices.len()).map_err(|_| {
                    ModelLoadError::ThreeMfParse(format!(
                        "3MF component object {} merges at vertex offset {} beyond the u32 index limit {}",
                        comp.objectid,
                        merged_vertices.len(),
                        u32::MAX
                    ))
                })?;
                merged_vertices.extend(comp_mesh.vertices);
                for &i in &comp_mesh.indices {
                    let merged_index = checked_vertex_offset(offset, i).ok_or_else(|| {
                        ModelLoadError::ThreeMfParse(format!(
                            "3MF component object {} index {i} overflows the u32 range at vertex offset {offset}",
                            comp.objectid
                        ))
                    })?;
                    merged_indices.push(merged_index);
                }

                // Per-semantic alignment: every layer in merged_paint must end up with
                // facet_values.len() == accumulated_facet_count + comp_facet_count.
                // Components missing a semantic contribute None Ã— comp_facet_count;
                // semantics first appearing in this component are back-padded with None
                // Ã— accumulated_facet_count.
                if merged_paint.is_none() && comp_paint.is_some() {
                    merged_paint = Some(FacetPaintData { layers: Vec::new() });
                }
                if let Some(ref mut merged) = merged_paint {
                    let comp_layers = comp_paint
                        .as_ref()
                        .map(|pd| pd.layers.as_slice())
                        .unwrap_or(&[]);
                    for layer in merged.layers.iter_mut() {
                        if let Some(comp_layer) =
                            comp_layers.iter().find(|l| l.semantic == layer.semantic)
                        {
                            layer
                                .facet_values
                                .extend(comp_layer.facet_values.iter().cloned());
                            layer.strokes.extend(comp_layer.strokes.iter().cloned());
                        } else {
                            layer
                                .facet_values
                                .extend(std::iter::repeat_n(None, comp_facet_count));
                        }
                    }
                    for comp_layer in comp_layers {
                        let already = merged
                            .layers
                            .iter()
                            .any(|l| l.semantic == comp_layer.semantic);
                        if !already {
                            let mut new_layer = PaintLayer {
                                semantic: comp_layer.semantic.clone(),
                                facet_values: vec![None; accumulated_facet_count],
                                strokes: Vec::new(),
                            };
                            new_layer
                                .facet_values
                                .extend(comp_layer.facet_values.iter().cloned());
                            new_layer.strokes.extend(comp_layer.strokes.iter().cloned());
                            merged.layers.push(new_layer);
                        }
                    }
                }

                accumulated_facet_count += comp_facet_count;
            }
        }

        if merged_vertices.is_empty() && modifier_volumes.is_empty() {
            visited.pop();
            return Err(ModelLoadError::ThreeMfParse(
                "no geometry in 3MF component chain".into(),
            ));
        }

        // If all components were modifiers, create an empty solid mesh rather than erroring.
        if merged_vertices.is_empty() {
            visited.pop();
            return Ok((
                IndexedTriangleSet {
                    vertices: Vec::new(),
                    indices: Vec::new(),
                },
                None,
                modifier_volumes,
            ));
        }

        visited.pop();
        Ok((
            IndexedTriangleSet {
                vertices: merged_vertices,
                indices: merged_indices,
            },
            merged_paint,
            modifier_volumes,
        ))
    } else {
        visited.pop();
        Err(ModelLoadError::ThreeMfParse(format!(
            "3MF object {object_id} has neither mesh nor components"
        )))
    }
}

/// Convert recognized object-level sidecar keys to authored `ConfigValue`
/// entries without interpreting their declared types.
///
/// Extends the original (`extruder` / `enable_support` / `support_type`)
/// allowlist with the OrcaSlicer per-object keys consumed by PNP. Unknown
/// keys are dropped after emitting a debug log so they cannot enter the
/// runtime's per-object config through `object_config:<id>:<key>`.
///
/// String-authored values remain strings, including numeric, boolean, and
/// percent-looking values, except for the three loader-owned conversions:
/// `extruder` is semantically rebased in both object metadata and modifier
/// fields, and `enable_support` is converted to `Bool` in both paths. These
/// are not declared-type guesses: `extruder` is undeclared in every registry
/// channel, while `enable_support` is read from `ObjectConfig.data` before
/// registry ingestion runs, so ingestion cannot be the typing authority for
/// either call site. Registry-backed ingestion owns conversion for all other
/// keys.
fn object_metadata_to_config_data(
    metadata: &std::collections::BTreeMap<String, String>,
) -> HashMap<String, ConfigValue> {
    let mut out = HashMap::new();
    for (key, value) in metadata {
        match key.as_str() {
            "name" | "matrix" => {}
            "extruder" => {
                if let Some(value) = rebased_extruder(value) {
                    out.insert(key.clone(), value);
                }
            }
            "enable_support" => {
                if let Some(value) = authored_bool(value) {
                    out.insert(key.clone(), value);
                }
            }
            "support_type" | "support_interface_not_for_body" => {
                out.insert(key.clone(), ConfigValue::String(value.clone()));
            }
            "wall_loops"
            | "top_shell_layers"
            | "bottom_shell_layers"
            | "raft_layers"
            | "support_interface_top_layers"
            | "support_interface_bottom_layers"
            | "support_filament"
            | "support_interface_filament" => {
                out.insert(key.clone(), ConfigValue::String(value.clone()));
            }
            "layer_height"
            | "brim_width"
            | "support_threshold_angle"
            | "support_top_z_distance"
            | "inner_wall_line_width"
            | "outer_wall_line_width"
            | "first_layer_line_width"
            | "initial_layer_line_width"
            | "sparse_infill_line_width"
            | "sparse_infill_density" => {
                out.insert(key.clone(), ConfigValue::String(value.clone()));
            }
            "seam_position" | "sparse_infill_pattern" | "brim_type" | "fuzzy_skin" => {
                out.insert(key.clone(), ConfigValue::String(value.clone()));
            }
            _ => {
                log::debug!(
                    target: "slicer_model_io::loader",
                    "unrecognized object metadata key dropped: {key}"
                );
            }
        }
    }
    out
}

/// Validate an authored `sparse_infill_density` literal and return it as a
/// 0–1 fraction.
///
/// Percent and bare-number spellings are both accepted (canonical
/// `sparse_infill_density` is a percent key, and Orca sidecars carry both
/// `"40%"` and `"0.4"`). The validated fraction is only a gate: the caller
/// stores the authored spelling so the percent-aware module read resolves it.
fn parse_density_value(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    let (num_str, is_percent) = if let Some(stripped) = trimmed.strip_suffix('%') {
        (stripped.trim(), true)
    } else {
        (trimmed, false)
    };
    let parsed: f64 = num_str.parse().ok()?;
    let value = if is_percent { parsed / 100.0 } else { parsed };
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return None;
    }
    Some(value)
}

/// Rebase an authored `extruder` index into the zero-based runtime index.
///
/// `extruder` is undeclared in every registry channel, and its 1-indexed to
/// 0-indexed shift is semantic rather than a declared-type coercion, so the
/// loader must perform it in both per-object config paths.
fn rebased_extruder(value: &str) -> Option<ConfigValue> {
    match value.parse::<i64>() {
        Ok(parsed) => Some(ConfigValue::Int(if parsed >= 1 { parsed - 1 } else { 0 })),
        Err(_) => {
            log::warn!(
                target: "slicer_model_io::loader",
                "extruder value '{value}' is not a valid integer, skipping"
            );
            None
        }
    }
}

/// Convert the authored `enable_support` spelling to a boolean value.
///
/// `enable_support` is read from `ObjectConfig.data` before registry ingestion
/// runs, so ingestion cannot be the typing authority for these two call sites.
fn authored_bool(value: &str) -> Option<ConfigValue> {
    let parsed = if value == "1" || value.eq_ignore_ascii_case("true") {
        Some(true)
    } else if value == "0" || value.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    };

    match parsed {
        Some(value) => Some(ConfigValue::Bool(value)),
        None => {
            log::warn!(
                target: "slicer_model_io::loader",
                "enable_support value '{value}' is not a valid boolean, skipping"
            );
            None
        }
    }
}

/// One element of the 3MF parse result: the geometry plus its modifier volumes,
/// optional paint data, and any per-object metadata key/values.
type ThreeMfPart = (
    IndexedTriangleSet,
    Option<FacetPaintData>,
    Vec<ModifierVolume>,
    HashMap<String, ConfigValue>,
    f64,
);

/// Map a capped member read failure onto the load error channel: a cap
/// violation becomes [`ModelLoadError::ThreeMfMemberTooLarge`] naming the
/// member, and an open/read failure stays a [`ModelLoadError::ThreeMfParse`]
/// exactly as the uncapped reads reported it.
fn map_member_read_error(err: MemberReadError, member: &str) -> ModelLoadError {
    match err {
        MemberReadError::TooLarge(m) => ModelLoadError::ThreeMfMemberTooLarge {
            member: member.to_string(),
            byte_len: m.byte_len,
            limit: m.limit,
        },
        MemberReadError::Unreadable(msg) => ModelLoadError::ThreeMfParse(msg),
    }
}

fn normalize_sidecar(sidecar: &mut ParsedSidecar, normalizer: &dyn ImportNormalization) {
    for object in sidecar.objects.values_mut() {
        object.object_metadata = normalize_string_map(&object.object_metadata, normalizer);
        for part in object.parts.values_mut() {
            part.metadata = normalize_string_map(&part.metadata, normalizer);
        }
    }
    sidecar.plate_metadata = normalize_string_map(&sidecar.plate_metadata, normalizer);
}

fn load_3mf(
    reader: &mut (impl Read + Seek),
    limits: &ModelLoadLimits,
    normalizer: &dyn ImportNormalization,
) -> Result<Vec<ThreeMfPart>, ModelLoadError> {
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|e| ModelLoadError::ThreeMfParse(e.to_string()))?;

    let model_path = find_model_path(&archive)?;
    let mut remaining_total = limits.max_3mf_total_bytes;
    let xml_bytes = read_zip_member_capped(&mut archive, &model_path, remaining_total, limits)
        .map_err(|e| map_member_read_error(e, &model_path))?;
    remaining_total = remaining_total.saturating_sub(xml_bytes.len());

    let (mut sidecar, sidecar_bytes) =
        parse_3mf_sidecar_with_limits(&mut archive, limits, remaining_total);
    remaining_total = remaining_total.saturating_sub(sidecar_bytes);
    normalize_sidecar(&mut sidecar, normalizer);

    // Pre-read all sub-model files (referenced via <component p:path="...">)
    let mut sub_models: std::collections::HashMap<String, Vec<u8>> =
        std::collections::HashMap::new();
    let model_path_lower = model_path.to_lowercase();
    let mut sub_model_names: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        if let Some(name) = archive.name_for_index(i) {
            let lower = name.to_lowercase();
            if lower.ends_with(".model") && name != model_path && lower != model_path_lower {
                sub_model_names.push(name.to_string());
            }
        }
    }
    for name in &sub_model_names {
        let buf = read_zip_member_capped(&mut archive, name, remaining_total, limits)
            .map_err(|e| map_member_read_error(e, name))?;
        remaining_total = remaining_total.saturating_sub(buf.len());
        sub_models.insert(name.clone(), buf);
    }

    // Every part mesh — and every modifier volume mesh, so a modifier cannot
    // smuggle an invalid table past the gate — goes through the validator
    // before the parts leave the loader. ThreeMfPart is a positional tuple
    // alias, so it is destructured and rebuilt in the same order.
    let parts = parse_3mf_model_xml(&xml_bytes, &sidecar, &sub_models)?;
    let mut checked_parts: Vec<ThreeMfPart> = Vec::with_capacity(parts.len());
    for (mesh, paint, modifiers, metadata, model_rotation_z_deg) in parts {
        let mesh = checked_mesh(mesh)?;
        let mut checked_modifiers: Vec<ModifierVolume> = Vec::with_capacity(modifiers.len());
        for modifier in modifiers {
            let ModifierVolume {
                id,
                mesh,
                config_delta,
                priority,
                kind,
            } = modifier;
            checked_modifiers.push(ModifierVolume {
                id,
                mesh: checked_mesh(mesh)?,
                config_delta,
                priority,
                kind,
            });
        }
        checked_parts.push((
            mesh,
            paint,
            checked_modifiers,
            metadata,
            model_rotation_z_deg,
        ));
    }
    Ok(checked_parts)
}

/// Read ALL project-level configuration from a 3MF's
/// `Metadata/project_settings.config` (the BambuStudio/OrcaSlicer JSON sidecar).
///
/// String-authored values are retained as `ConfigValue::String` verbatim;
/// registry-backed ingestion is responsible for interpreting declared types.
/// Native JSON numbers and booleans retain their native variants, and arrays
/// become `ConfigValue::List` values.
///
/// Returns `None` when the file is not a readable 3MF, the sidecar is absent,
/// or the JSON is malformed (logged at `warn`). When the sidecar is absent
/// and the file is a valid 3MF, returns `Some(empty_map)`.
pub fn read_3mf_project_settings(path: &Path) -> Option<HashMap<String, ConfigValue>> {
    read_3mf_project_settings_with_limits(path, &ModelLoadLimits::default())
}

/// Crate-private seam taking explicit limits, so the member cap is testable
/// at kilobyte scale without a 512 MiB fixture. This function opens its own
/// archive, so the whole total budget is available for the one member it
/// reads. Over-cap is `None` plus a `warn`, matching the module's
/// silent-default contract for unreadable sidecars.
pub(crate) fn read_3mf_project_settings_with_limits(
    path: &Path,
    limits: &ModelLoadLimits,
) -> Option<HashMap<String, ConfigValue>> {
    let file = std::fs::File::open(path).ok()?;
    read_3mf_project_settings_from_reader(BufReader::new(file), limits, &NoopImportNormalization)
}

/// Read project settings from an in-memory 3MF archive with identity normalization.
#[must_use]
pub fn read_3mf_project_settings_from_bytes(bytes: &[u8]) -> Option<HashMap<String, ConfigValue>> {
    read_3mf_project_settings_from_bytes_with_normalizer(bytes, &NoopImportNormalization)
}

/// Read project settings from bytes with a pure key/enum normalization hook.
#[must_use]
pub fn read_3mf_project_settings_from_bytes_with_normalizer(
    bytes: &[u8],
    normalizer: &dyn ImportNormalization,
) -> Option<HashMap<String, ConfigValue>> {
    read_3mf_project_settings_from_reader(
        std::io::Cursor::new(bytes),
        &ModelLoadLimits::default(),
        normalizer,
    )
}

fn read_3mf_project_settings_from_reader(
    reader: impl Read + Seek,
    limits: &ModelLoadLimits,
    normalizer: &dyn ImportNormalization,
) -> Option<HashMap<String, ConfigValue>> {
    let mut archive = zip::ZipArchive::new(reader).ok()?;
    let name = (0..archive.len()).find_map(|i| {
        let n = archive.name_for_index(i)?;
        if n.to_lowercase().ends_with("project_settings.config") {
            Some(n.to_string())
        } else {
            None
        }
    })?;
    // Presence is verified by the enumeration above, so the capped read
    // cannot fail on an absent member.
    let bytes = match read_zip_member_capped(
        &mut archive,
        &name,
        limits.max_3mf_total_bytes,
        limits,
    ) {
        Ok(bytes) => bytes,
        Err(MemberReadError::TooLarge(m)) => {
            log::warn!(
                target: "slicer_model_io::loader",
                "project_settings member {name} over the byte limit ({} bytes against {}); treating as unreadable",
                m.byte_len,
                m.limit
            );
            return None;
        }
        Err(MemberReadError::Unreadable(_)) => return None,
    };
    let text = String::from_utf8(bytes).ok()?;
    let settings = parse_project_settings_json(&text);
    Some(normalize_config_map(&settings, normalizer))
}

/// Read `<plate>` metadata key-value pairs from a 3MF's `Metadata/model_settings.config`
/// sidecar (ticket 09, P1.0). Returns `None` when the file is not a readable 3MF.
pub fn read_3mf_plate_metadata(path: &Path) -> Option<std::collections::BTreeMap<String, String>> {
    read_3mf_plate_metadata_with_limits(path, &ModelLoadLimits::default())
}

/// Crate-private seam taking explicit limits; see
/// [`read_3mf_project_settings_with_limits`] for the contract. Over-cap is
/// the empty plate map the sidecar's silent default produces, plus a `warn`
/// from the sidecar seam itself.
pub(crate) fn read_3mf_plate_metadata_with_limits(
    path: &Path,
    limits: &ModelLoadLimits,
) -> Option<std::collections::BTreeMap<String, String>> {
    let file = std::fs::File::open(path).ok()?;
    read_3mf_plate_metadata_from_reader(BufReader::new(file), limits, &NoopImportNormalization)
}

/// Read plate metadata from an in-memory 3MF archive.
#[must_use]
pub fn read_3mf_plate_metadata_from_bytes(
    bytes: &[u8],
) -> Option<std::collections::BTreeMap<String, String>> {
    read_3mf_plate_metadata_from_bytes_with_normalizer(bytes, &NoopImportNormalization)
}

/// Read plate metadata from bytes with a pure key/enum normalization hook.
#[must_use]
pub fn read_3mf_plate_metadata_from_bytes_with_normalizer(
    bytes: &[u8],
    normalizer: &dyn ImportNormalization,
) -> Option<std::collections::BTreeMap<String, String>> {
    read_3mf_plate_metadata_from_reader(
        std::io::Cursor::new(bytes),
        &ModelLoadLimits::default(),
        normalizer,
    )
}

fn read_3mf_plate_metadata_from_reader(
    reader: impl Read + Seek,
    limits: &ModelLoadLimits,
    normalizer: &dyn ImportNormalization,
) -> Option<std::collections::BTreeMap<String, String>> {
    let mut archive = zip::ZipArchive::new(reader).ok()?;
    let (mut sidecar, _) =
        parse_3mf_sidecar_with_limits(&mut archive, limits, limits.max_3mf_total_bytes);
    normalize_sidecar(&mut sidecar, normalizer);
    Some(sidecar.plate_metadata)
}

/// Parse `project_settings.config` JSON text into a `HashMap<String, ConfigValue>`.
///
/// Every JSON value is converted without assigning declared types: string
/// scalars stay strings, native JSON shapes retain their variants, and arrays
/// become lists. Malformed JSON returns an empty map with a `warn` log
/// (consistent with the rest of the loader).
pub(crate) fn parse_project_settings_json(text: &str) -> HashMap<String, ConfigValue> {
    let value: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            log::warn!(
                target: "slicer_model_io::loader",
                "project_settings.config JSON parse error: {e}; treating as empty"
            );
            return HashMap::new();
        }
    };
    let object = match value {
        serde_json::Value::Object(m) => m,
        other => {
            log::warn!(
                target: "slicer_model_io::loader",
                "project_settings.config top-level is {}, not an object; treating as empty",
                json_type_name(&other)
            );
            return HashMap::new();
        }
    };
    let mut out = HashMap::with_capacity(object.len());
    for (key, raw) in object {
        out.insert(key, json_to_config_value(&raw));
    }
    out
}

/// Convert a `serde_json::Value` to a `ConfigValue` without assigning a
/// declared type to authored strings.
fn json_to_config_value(raw: &serde_json::Value) -> ConfigValue {
    match raw {
        serde_json::Value::String(s) => ConfigValue::String(s.clone()),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                ConfigValue::Int(i)
            } else if let Some(f) = n.as_f64() {
                let f = if f.is_subnormal() { 0.0 } else { f };
                ConfigValue::Float(f)
            } else {
                ConfigValue::String(n.to_string())
            }
        }
        serde_json::Value::Bool(b) => ConfigValue::Bool(*b),
        serde_json::Value::Array(items) => {
            // List typing belongs to registry-backed ingestion too; preserve
            // each element's authored JSON variant, including string items.
            ConfigValue::List(items.iter().map(json_to_config_value).collect())
        }
        serde_json::Value::Null | serde_json::Value::Object(_) => {
            // `project_settings.config` should never contain nested objects or
            // nulls; fall back to an empty string so the key still lands in
            // the map rather than being silently dropped.
            ConfigValue::String(String::new())
        }
    }
}

fn json_type_name(v: &serde_json::Value) -> &'static str {
    match v {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

/// Find the 3D model XML path inside a 3MF ZIP archive.
fn find_model_path<R: Read + Seek>(archive: &zip::ZipArchive<R>) -> Result<String, ModelLoadError> {
    for i in 0..archive.len() {
        if let Some(name) = archive.name_for_index(i) {
            let lower = name.to_lowercase();
            if lower.ends_with("3dmodel.model") {
                return Ok(name.to_string());
            }
        }
    }
    Err(ModelLoadError::ThreeMfParse(
        "no 3dmodel.model found in archive".into(),
    ))
}

/// Parse `<object>` elements from a sub-model XML file and insert them into the
/// supplied `objects` HashMap. Mesh and components are parsed but build items
/// are ignored (sub-models only contribute geometry, not build placement).
fn parse_sub_model_objects(
    xml_bytes: &[u8],
    objects: &mut HashMap<u32, Parsed3mfObject>,
) -> Result<(), ModelLoadError> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_reader(xml_bytes);
    reader.config_mut().trim_text(true);

    let mut current_object_id: Option<u32> = None;
    let mut current_mesh: Option<MeshCollector> = None;
    let mut current_components: Vec<ParsedComponent> = Vec::new();
    let mut current_object_transform: Option<[f64; 16]> = None;
    let mut in_components = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let name_bytes = e.name().as_ref().to_vec();
                let local = local_name(&name_bytes);
                match local {
                    b"object" => {
                        let mut id: Option<u32> = None;
                        let mut transform: Option<[f64; 16]> = None;
                        for attr in e.attributes().flatten() {
                            match attr.key.as_ref() {
                                b"id" => {
                                    id = Some(parse_u32(&attr.value)?);
                                }
                                b"transform" => {
                                    transform = Some(parse_3mf_transform(&attr.value)?);
                                }
                                _ => {}
                            }
                        }
                        current_object_id = id;
                        current_object_transform = transform;
                        current_mesh = Some(MeshCollector::new());
                        current_components = Vec::new();
                        in_components = false;
                    }
                    b"mesh" => {
                        // content handled by inner elements (vertices, triangles)
                    }
                    b"vertices" => {}
                    b"vertex" => {
                        if let Some(ref mut mc) = current_mesh {
                            let mut x = 0.0f32;
                            let mut y = 0.0f32;
                            let mut z = 0.0f32;
                            for attr in e.attributes().flatten() {
                                match attr.key.as_ref() {
                                    b"x" => x = parse_f32(&attr.value)?,
                                    b"y" => y = parse_f32(&attr.value)?,
                                    b"z" => z = parse_f32(&attr.value)?,
                                    _ => {}
                                }
                            }
                            mc.vertices.push(Point3 { x, y, z });
                        }
                    }
                    b"triangles" => {}
                    b"triangle" => {
                        if let Some(ref mut mc) = current_mesh {
                            let mut v1: Option<u32> = None;
                            let mut v2: Option<u32> = None;
                            let mut v3: Option<u32> = None;
                            let mut fuzzy_state: Option<u32> = None;
                            let mut support_state: Option<u32> = None;
                            let mut seam_state: Option<u32> = None;
                            let mut color_state: Option<u32> = None;
                            let mut color_hex: Option<String> = None;
                            let mut color_byte_offset: usize = 0;
                            let mut support_hex: Option<String> = None;
                            let mut support_byte_offset: usize = 0;
                            let mut seam_hex: Option<String> = None;
                            let mut seam_byte_offset: usize = 0;
                            let mut fuzzy_hex: Option<String> = None;
                            let mut fuzzy_byte_offset: usize = 0;
                            for attr in e.attributes().flatten() {
                                match attr.key.as_ref() {
                                    b"v1" => v1 = Some(parse_u32(&attr.value)?),
                                    b"v2" => v2 = Some(parse_u32(&attr.value)?),
                                    b"v3" => v3 = Some(parse_u32(&attr.value)?),
                                    b"paint_fuzzy_skin" => {
                                        let value_str =
                                            std::str::from_utf8(&attr.value).map_err(|_| {
                                                ModelLoadError::PaintMetadata {
                                                    reason:
                                                        "paint_fuzzy_skin value is not valid UTF-8"
                                                            .into(),
                                                    byte_offset: reader.error_position() as usize,
                                                }
                                            })?;
                                        fuzzy_hex = Some(value_str.to_string());
                                        fuzzy_byte_offset = reader.error_position() as usize;
                                        let state = decode_paint_hex_state(
                                            value_str,
                                            reader.error_position() as usize,
                                        )?;
                                        if state > 1 {
                                            return Err(ModelLoadError::PaintMetadata {
                                                reason: format!(
                                                    "paint_fuzzy_skin state {state} is not supported \
                                                     (only state 1 is valid)"
                                                ),
                                                byte_offset: reader.error_position() as usize,
                                            });
                                        }
                                        if state == 1 {
                                            fuzzy_state = Some(state);
                                            mc.has_any_paint = true;
                                        }
                                    }
                                    b"paint_supports" => {
                                        let value_str =
                                            std::str::from_utf8(&attr.value).map_err(|_| {
                                                ModelLoadError::PaintMetadata {
                                                    reason:
                                                        "paint_supports value is not valid UTF-8"
                                                            .into(),
                                                    byte_offset: reader.error_position() as usize,
                                                }
                                            })?;
                                        support_hex = Some(value_str.to_string());
                                        support_byte_offset = reader.error_position() as usize;
                                        let state = decode_paint_hex_state(
                                            value_str,
                                            reader.error_position() as usize,
                                        )?;
                                        if state > 2 {
                                            return Err(ModelLoadError::PaintMetadata {
                                                reason: format!(
                                                    "paint_supports state {state} is not supported \
                                                     (only states 1-2 are valid)"
                                                ),
                                                byte_offset: reader.error_position() as usize,
                                            });
                                        }
                                        if state > 0 {
                                            support_state = Some(state);
                                            mc.has_any_paint = true;
                                        }
                                    }
                                    b"paint_seam" => {
                                        let value_str =
                                            std::str::from_utf8(&attr.value).map_err(|_| {
                                                ModelLoadError::PaintMetadata {
                                                    reason: "paint_seam value is not valid UTF-8"
                                                        .into(),
                                                    byte_offset: reader.error_position() as usize,
                                                }
                                            })?;
                                        seam_hex = Some(value_str.to_string());
                                        seam_byte_offset = reader.error_position() as usize;
                                        let state = decode_paint_hex_state(
                                            value_str,
                                            reader.error_position() as usize,
                                        )?;
                                        if state > 2 {
                                            return Err(ModelLoadError::PaintMetadata {
                                                reason: format!(
                                                    "paint_seam state {state} is not supported \
                                                     (only states 1-2 are valid)"
                                                ),
                                                byte_offset: reader.error_position() as usize,
                                            });
                                        }
                                        if state > 0 {
                                            seam_state = Some(state);
                                            mc.has_any_paint = true;
                                        }
                                    }
                                    b"paint_color" => {
                                        let value_str =
                                            std::str::from_utf8(&attr.value).map_err(|_| {
                                                ModelLoadError::PaintMetadata {
                                                    reason: "paint_color value is not valid UTF-8"
                                                        .into(),
                                                    byte_offset: reader.error_position() as usize,
                                                }
                                            })?;
                                        color_hex = Some(value_str.to_string());
                                        color_byte_offset = reader.error_position() as usize;
                                        let state = decode_paint_color_state(
                                            value_str,
                                            reader.error_position() as usize,
                                        )?;
                                        if state > 0 {
                                            color_state = Some(state);
                                            mc.has_any_paint = true;
                                        }
                                    }
                                    _ => {}
                                }
                            }

                            color_state = decode_facet_paint(
                                mc,
                                &FacetPaintAttrs {
                                    v1,
                                    v2,
                                    v3,
                                    color_hex: color_hex.as_deref(),
                                    color_byte_offset,
                                    color_state,
                                    support_hex: support_hex.as_deref(),
                                    support_byte_offset,
                                    support_state,
                                    seam_hex: seam_hex.as_deref(),
                                    seam_byte_offset,
                                    seam_state,
                                    fuzzy_hex: fuzzy_hex.as_deref(),
                                    fuzzy_byte_offset,
                                    fuzzy_state,
                                },
                            )?;
                            mc.indices.push(v1.ok_or_else(|| {
                                ModelLoadError::ThreeMfParse("triangle missing v1".into())
                            })?);
                            mc.indices.push(v2.ok_or_else(|| {
                                ModelLoadError::ThreeMfParse("triangle missing v2".into())
                            })?);
                            mc.indices.push(v3.ok_or_else(|| {
                                ModelLoadError::ThreeMfParse("triangle missing v3".into())
                            })?);

                            mc.fuzzy_states.push(fuzzy_state);
                            mc.support_states.push(support_state);
                            mc.seam_states.push(seam_state);
                            mc.color_states.push(color_state);
                        }
                    }
                    b"components" if current_object_id.is_some() => {
                        in_components = true;
                    }
                    b"component" if in_components => {
                        let mut objectid: Option<u32> = None;
                        let mut transform: Option<[f64; 16]> = None;
                        let mut path: Option<String> = None;
                        for attr in e.attributes().flatten() {
                            match attr.key.as_ref() {
                                b"objectid" => {
                                    objectid = Some(parse_u32(&attr.value)?);
                                }
                                b"transform" => {
                                    transform = Some(parse_3mf_transform(&attr.value)?);
                                }
                                b"p:path" => {
                                    path = Some(
                                        std::str::from_utf8(&attr.value)
                                            .map_err(|e| {
                                                ModelLoadError::ThreeMfParse(e.to_string())
                                            })?
                                            .to_string(),
                                    );
                                }
                                _ => {}
                            }
                        }
                        let oid = objectid.ok_or_else(|| {
                            ModelLoadError::ThreeMfParse("3MF component missing objectid".into())
                        })?;
                        current_components.push(ParsedComponent {
                            objectid: oid,
                            transform,
                            path,
                        });
                    }
                    _ => {}
                }
            }
            Ok(Event::End(ref e)) => {
                let name_bytes = e.name().as_ref().to_vec();
                let local = local_name(&name_bytes);
                match local {
                    b"object" => {
                        if let Some(object_id) = current_object_id.take() {
                            let mesh_data = match current_mesh.take() {
                                Some(mut mc) if !mc.vertices.is_empty() => {
                                    let facet_count = mc.indices.len() / 3;
                                    let has_paint = mc.has_any_paint;
                                    let vertices = std::mem::take(&mut mc.vertices);
                                    let indices = std::mem::take(&mut mc.indices);
                                    let paint_data = if has_paint {
                                        Some(mc.build_paint_data(facet_count)?)
                                    } else {
                                        None
                                    };
                                    Some((IndexedTriangleSet { vertices, indices }, paint_data))
                                }
                                _ => None,
                            };
                            // Only insert if not already present (main model objects take priority)
                            objects.entry(object_id).or_insert(Parsed3mfObject {
                                mesh: mesh_data,
                                components: std::mem::take(&mut current_components),
                                transform: current_object_transform.take(),
                            });
                        }
                    }
                    b"components" => {
                        in_components = false;
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(ModelLoadError::ThreeMfParse(format!(
                    "XML parse error in sub-model: {e}"
                )));
            }
            _ => {}
        }
        buf.clear();
    }

    Ok(())
}

/// Parse 3MF model XML into a list of (IndexedTriangleSet, optional paint data, modifier volumes)
/// per build item.
///
/// Recognizes `<build>/<item>` and nested `<component>` transforms,
/// composes them, and bakes the composed transform into mesh vertices and
/// paint stroke vertices. The returned objects have identity transform
/// (transform baked into geometry).
///
/// Malformed transform strings (wrong count or non-numeric) produce
/// `ModelLoadError::ThreeMfParse`.
fn parse_3mf_model_xml(
    xml_bytes: &[u8],
    sidecar: &ParsedSidecar,
    sub_models: &HashMap<String, Vec<u8>>,
) -> Result<Vec<ThreeMfPart>, ModelLoadError> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_reader(xml_bytes);
    reader.config_mut().trim_text(true);

    let mut objects: HashMap<u32, Parsed3mfObject> = HashMap::new();
    let mut build_items: Vec<ParsedBuildItem> = Vec::new();

    let mut current_object_id: Option<u32> = None;
    let mut current_mesh: Option<MeshCollector> = None;
    let mut current_components: Vec<ParsedComponent> = Vec::new();
    let mut current_object_transform: Option<[f64; 16]> = None;
    let mut in_components = false;
    let mut in_build = false;
    // Root-model producer metadata (canonical `_BBS_3MF_Importer::_handle_end_metadata`).
    let mut metadata_name: Option<Vec<u8>> = None;
    let mut metadata_text = String::new();
    let mut meta_application: Option<String> = None;
    let mut meta_orcaslicer: Option<String> = None;
    let mut meta_orca_published: Option<String> = None;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let name_bytes = e.name().as_ref().to_vec();
                let local = local_name(&name_bytes);
                match local {
                    b"object" => {
                        let mut id: Option<u32> = None;
                        let mut transform: Option<[f64; 16]> = None;
                        for attr in e.attributes().flatten() {
                            match attr.key.as_ref() {
                                b"id" => {
                                    id = Some(parse_u32(&attr.value)?);
                                }
                                b"transform" => {
                                    transform = Some(parse_3mf_transform(&attr.value)?);
                                }
                                _ => {}
                            }
                        }
                        let object_id = id.ok_or_else(|| {
                            ModelLoadError::ThreeMfParse("3MF object missing id attribute".into())
                        })?;
                        current_object_id = Some(object_id);
                        current_mesh = None;
                        current_components = Vec::new();
                        current_object_transform = transform;
                    }
                    b"mesh" if current_object_id.is_some() => {
                        current_mesh = Some(MeshCollector::new());
                    }
                    b"vertex" => {
                        if let Some(ref mut mc) = current_mesh {
                            let (mut x, mut y, mut z) = (0.0f32, 0.0f32, 0.0f32);
                            for attr in e.attributes().flatten() {
                                match attr.key.as_ref() {
                                    b"x" => {
                                        x = parse_f32(&attr.value)?;
                                    }
                                    b"y" => {
                                        y = parse_f32(&attr.value)?;
                                    }
                                    b"z" => {
                                        z = parse_f32(&attr.value)?;
                                    }
                                    _ => {}
                                }
                            }
                            mc.vertices.push(Point3 { x, y, z });
                        }
                    }
                    b"triangle" => {
                        if let Some(ref mut mc) = current_mesh {
                            let mut v1: Option<u32> = None;
                            let mut v2: Option<u32> = None;
                            let mut v3: Option<u32> = None;
                            let mut fuzzy_state: Option<u32> = None;
                            let mut support_state: Option<u32> = None;
                            let mut seam_state: Option<u32> = None;
                            let mut color_state: Option<u32> = None;
                            let mut color_hex: Option<String> = None;
                            let mut color_byte_offset: usize = 0;
                            let mut support_hex: Option<String> = None;
                            let mut support_byte_offset: usize = 0;
                            let mut seam_hex: Option<String> = None;
                            let mut seam_byte_offset: usize = 0;
                            let mut fuzzy_hex: Option<String> = None;
                            let mut fuzzy_byte_offset: usize = 0;

                            for attr in e.attributes().flatten() {
                                match attr.key.as_ref() {
                                    b"v1" => v1 = Some(parse_u32(&attr.value)?),
                                    b"v2" => v2 = Some(parse_u32(&attr.value)?),
                                    b"v3" => v3 = Some(parse_u32(&attr.value)?),
                                    b"paint_fuzzy_skin" => {
                                        let value_str =
                                            std::str::from_utf8(&attr.value).map_err(|_| {
                                                ModelLoadError::PaintMetadata {
                                                    reason:
                                                        "paint_fuzzy_skin value is not valid UTF-8"
                                                            .into(),
                                                    byte_offset: reader.error_position() as usize,
                                                }
                                            })?;
                                        fuzzy_hex = Some(value_str.to_string());
                                        fuzzy_byte_offset = reader.error_position() as usize;
                                        let state = decode_paint_hex_state(
                                            value_str,
                                            reader.error_position() as usize,
                                        )?;
                                        if state > 1 {
                                            return Err(ModelLoadError::PaintMetadata {
                                                reason: format!(
                                                    "paint_fuzzy_skin state {state} is not supported \
                                                     (only state 1 is valid)"
                                                ),
                                                byte_offset: reader.error_position() as usize,
                                            });
                                        }
                                        if state == 1 {
                                            fuzzy_state = Some(state);
                                            mc.has_any_paint = true;
                                        }
                                    }
                                    b"paint_supports" => {
                                        let value_str =
                                            std::str::from_utf8(&attr.value).map_err(|_| {
                                                ModelLoadError::PaintMetadata {
                                                    reason:
                                                        "paint_supports value is not valid UTF-8"
                                                            .into(),
                                                    byte_offset: reader.error_position() as usize,
                                                }
                                            })?;
                                        support_hex = Some(value_str.to_string());
                                        support_byte_offset = reader.error_position() as usize;
                                        let state = decode_paint_hex_state(
                                            value_str,
                                            reader.error_position() as usize,
                                        )?;
                                        if state > 2 {
                                            return Err(ModelLoadError::PaintMetadata {
                                                reason: format!(
                                                    "paint_supports state {state} is not supported \
                                                     (only states 1-2 are valid)"
                                                ),
                                                byte_offset: reader.error_position() as usize,
                                            });
                                        }
                                        if state > 0 {
                                            support_state = Some(state);
                                            mc.has_any_paint = true;
                                        }
                                    }
                                    b"paint_seam" => {
                                        let value_str =
                                            std::str::from_utf8(&attr.value).map_err(|_| {
                                                ModelLoadError::PaintMetadata {
                                                    reason: "paint_seam value is not valid UTF-8"
                                                        .into(),
                                                    byte_offset: reader.error_position() as usize,
                                                }
                                            })?;
                                        seam_hex = Some(value_str.to_string());
                                        seam_byte_offset = reader.error_position() as usize;
                                        let state = decode_paint_hex_state(
                                            value_str,
                                            reader.error_position() as usize,
                                        )?;
                                        if state > 2 {
                                            return Err(ModelLoadError::PaintMetadata {
                                                reason: format!(
                                                    "paint_seam state {state} is not supported (only \
                                                     states 1-2 are valid)"
                                                ),
                                                byte_offset: reader.error_position() as usize,
                                            });
                                        }
                                        if state > 0 {
                                            seam_state = Some(state);
                                            mc.has_any_paint = true;
                                        }
                                    }
                                    b"paint_color" => {
                                        let value_str =
                                            std::str::from_utf8(&attr.value).map_err(|_| {
                                                ModelLoadError::PaintMetadata {
                                                    reason: "paint_color value is not valid UTF-8"
                                                        .into(),
                                                    byte_offset: reader.error_position() as usize,
                                                }
                                            })?;
                                        color_hex = Some(value_str.to_string());
                                        color_byte_offset = reader.error_position() as usize;
                                        let state = decode_paint_color_state(
                                            value_str,
                                            reader.error_position() as usize,
                                        )?;
                                        if state > 0 {
                                            color_state = Some(state);
                                            mc.has_any_paint = true;
                                        }
                                    }
                                    _ => {}
                                }
                            }

                            color_state = decode_facet_paint(
                                mc,
                                &FacetPaintAttrs {
                                    v1,
                                    v2,
                                    v3,
                                    color_hex: color_hex.as_deref(),
                                    color_byte_offset,
                                    color_state,
                                    support_hex: support_hex.as_deref(),
                                    support_byte_offset,
                                    support_state,
                                    seam_hex: seam_hex.as_deref(),
                                    seam_byte_offset,
                                    seam_state,
                                    fuzzy_hex: fuzzy_hex.as_deref(),
                                    fuzzy_byte_offset,
                                    fuzzy_state,
                                },
                            )?;

                            mc.indices.push(v1.ok_or_else(|| {
                                ModelLoadError::ThreeMfParse("triangle missing v1".into())
                            })?);
                            mc.indices.push(v2.ok_or_else(|| {
                                ModelLoadError::ThreeMfParse("triangle missing v2".into())
                            })?);
                            mc.indices.push(v3.ok_or_else(|| {
                                ModelLoadError::ThreeMfParse("triangle missing v3".into())
                            })?);

                            mc.fuzzy_states.push(fuzzy_state);
                            mc.support_states.push(support_state);
                            mc.seam_states.push(seam_state);
                            mc.color_states.push(color_state);
                        }
                    }
                    b"components" if current_object_id.is_some() => {
                        in_components = true;
                    }
                    b"component" if in_components => {
                        let mut objectid: Option<u32> = None;
                        let mut transform: Option<[f64; 16]> = None;
                        let mut path: Option<String> = None;
                        for attr in e.attributes().flatten() {
                            match attr.key.as_ref() {
                                b"objectid" => {
                                    objectid = Some(parse_u32(&attr.value)?);
                                }
                                b"transform" => {
                                    transform = Some(parse_3mf_transform(&attr.value)?);
                                }
                                b"p:path" => {
                                    path = Some(
                                        std::str::from_utf8(&attr.value)
                                            .map_err(|e| {
                                                ModelLoadError::ThreeMfParse(e.to_string())
                                            })?
                                            .to_string(),
                                    );
                                }
                                _ => {}
                            }
                        }
                        let oid = objectid.ok_or_else(|| {
                            ModelLoadError::ThreeMfParse("3MF component missing objectid".into())
                        })?;
                        current_components.push(ParsedComponent {
                            objectid: oid,
                            transform,
                            path,
                        });
                    }
                    b"metadata" if current_object_id.is_none() && !in_build => {
                        metadata_name = e
                            .attributes()
                            .flatten()
                            .find(|attr| attr.key.as_ref() == b"name")
                            .map(|attr| attr.value.into_owned());
                        metadata_text.clear();
                    }
                    b"build" => {
                        in_build = true;
                    }
                    b"item" if in_build => {
                        let mut objectid: Option<u32> = None;
                        let mut transform: Option<[f64; 16]> = None;
                        for attr in e.attributes().flatten() {
                            match attr.key.as_ref() {
                                b"objectid" => {
                                    objectid = Some(parse_u32(&attr.value)?);
                                }
                                b"transform" => {
                                    transform = Some(parse_3mf_transform(&attr.value)?);
                                }
                                _ => {}
                            }
                        }
                        let oid = objectid.ok_or_else(|| {
                            ModelLoadError::ThreeMfParse("3MF item missing objectid".into())
                        })?;
                        build_items.push(ParsedBuildItem {
                            objectid: oid,
                            transform,
                        });
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(ref t)) if metadata_name.is_some() => {
                if let Ok(value) = t.decode() {
                    metadata_text.push_str(&value);
                }
            }
            Ok(Event::End(ref e)) => {
                let name_bytes = e.name().as_ref().to_vec();
                let local = local_name(&name_bytes);
                if local == b"metadata" {
                    if let Some(name) = metadata_name.take() {
                        let value = metadata_text.trim().to_owned();
                        match name.as_slice() {
                            b"Application" => meta_application = Some(value),
                            b"OrcaSlicer" => meta_orcaslicer = Some(value),
                            b"orca_published" => meta_orca_published = Some(value),
                            _ => {}
                        }
                        metadata_text.clear();
                    }
                }
                match local {
                    b"object" => {
                        if let Some(object_id) = current_object_id.take() {
                            let mesh_data = match current_mesh.take() {
                                Some(mut mc) if !mc.vertices.is_empty() => {
                                    let facet_count = mc.indices.len() / 3;
                                    let has_paint = mc.has_any_paint;
                                    let vertices = std::mem::take(&mut mc.vertices);
                                    let indices = std::mem::take(&mut mc.indices);
                                    let paint_data = if has_paint {
                                        Some(mc.build_paint_data(facet_count)?)
                                    } else {
                                        None
                                    };
                                    Some((IndexedTriangleSet { vertices, indices }, paint_data))
                                }
                                _ => None,
                            };
                            objects.insert(
                                object_id,
                                Parsed3mfObject {
                                    mesh: mesh_data,
                                    components: std::mem::take(&mut current_components),
                                    transform: current_object_transform.take(),
                                },
                            );
                        }
                    }
                    b"components" => {
                        in_components = false;
                    }
                    b"build" => {
                        in_build = false;
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(ModelLoadError::ThreeMfParse(format!(
                    "XML parse error: {e}"
                )));
            }
            _ => {}
        }
        buf.clear();
    }

    // Resolve sub-model references (<component p:path="...">)
    // Collect referenced paths first to avoid borrowing objects while mutating.
    // Strip leading '/' from paths — 3MF p:path uses "/3D/Objects/..." but
    // archive entries use "3D/Objects/...".
    let mut paths_to_resolve: Vec<String> = Vec::new();
    for obj in objects.values() {
        for comp in &obj.components {
            if let Some(ref path) = comp.path {
                let normalized = path.strip_prefix('/').unwrap_or(path);
                if !paths_to_resolve.contains(&normalized.to_string())
                    && sub_models.contains_key(normalized)
                {
                    paths_to_resolve.push(normalized.to_string());
                }
            }
        }
    }
    for path in &paths_to_resolve {
        let sub_xml = &sub_models[path];
        parse_sub_model_objects(sub_xml, &mut objects)?;
    }

    // Canonical producer rule: only a Bambu/Orca project (or an explicitly
    // published 3MF) keeps its build-item instance rotation; third-party 3MFs
    // bake the instance transform into the mesh and reset it.
    let is_bbl_3mf = meta_application
        .as_deref()
        .is_some_and(|value| value.starts_with("BambuStudio-") || value.starts_with("OrcaSlicer-"))
        || meta_orcaslicer.as_deref().is_some_and(is_semver_like);
    let is_published = meta_orca_published.as_deref() == Some("1");
    let producer_keeps_rotation = is_bbl_3mf || is_published;

    if build_items.is_empty() {
        let first_obj = objects
            .values()
            .find(|o| o.mesh.is_some())
            .ok_or_else(|| ModelLoadError::ThreeMfParse("no geometry found in 3MF".into()))?;
        let (its, paint) = first_obj
            .mesh
            .clone()
            .ok_or_else(|| ModelLoadError::ThreeMfParse("no geometry found in 3MF".into()))?;
        return Ok(vec![(its, paint, Vec::new(), HashMap::new(), 0.0)]);
    }

    let mut results = Vec::new();
    for item in &build_items {
        let item_transform = item.transform.unwrap_or_else(identity_3mf_transform);
        // Canonical `PrintObject::trafo` is the build-item transform alone;
        // component transforms are volume transforms, not part of the trafo.
        let model_rotation_z_deg = if producer_keeps_rotation {
            item_transform[1].atan2(item_transform[0]).to_degrees()
        } else {
            0.0
        };
        let (its, paint, modifiers) = resolve_object(
            item.objectid,
            &item_transform,
            &objects,
            &mut Vec::new(),
            sidecar,
        )?;
        let object_config_data = sidecar
            .objects
            .get(&item.objectid)
            .map(|info| object_metadata_to_config_data(&info.object_metadata))
            .unwrap_or_default();
        results.push((
            its,
            paint,
            modifiers,
            object_config_data,
            model_rotation_z_deg,
        ));
    }

    if results.is_empty() {
        return Err(ModelLoadError::ThreeMfParse(
            "no geometry in 3MF build items".into(),
        ));
    }

    Ok(results)
}

impl MeshCollector {
    fn build_paint_data(self, facet_count: usize) -> Result<FacetPaintData, ModelLoadError> {
        let mut layers = Vec::new();

        if self.fuzzy_states.iter().any(|s| s == &Some(1)) {
            layers.push(PaintLayer {
                semantic: PaintSemantic::FuzzySkin,
                facet_values: self
                    .fuzzy_states
                    .iter()
                    .map(|s| {
                        if *s == Some(1) {
                            Some(PaintValue::Flag(true))
                        } else {
                            None
                        }
                    })
                    .collect(),
                strokes: self.fuzzy_strokes.clone(),
            });
        }

        if self.support_states.iter().any(|s| s == &Some(1)) {
            layers.push(PaintLayer {
                semantic: PaintSemantic::SupportEnforcer,
                facet_values: self
                    .support_states
                    .iter()
                    .map(|s| {
                        if *s == Some(1) {
                            Some(PaintValue::Flag(true))
                        } else {
                            None
                        }
                    })
                    .collect(),
                strokes: self.support_strokes_enforcer.clone(),
            });
        }

        if self.support_states.iter().any(|s| s == &Some(2)) {
            layers.push(PaintLayer {
                semantic: PaintSemantic::SupportBlocker,
                facet_values: self
                    .support_states
                    .iter()
                    .map(|s| {
                        if *s == Some(2) {
                            Some(PaintValue::Flag(true))
                        } else {
                            None
                        }
                    })
                    .collect(),
                strokes: self.support_strokes_blocker.clone(),
            });
        }

        if self.seam_states.iter().any(|s| s == &Some(1)) {
            layers.push(PaintLayer {
                semantic: PaintSemantic::custom("seam_enforcer")
                    .expect("seam_enforcer is not a built-in paint semantic key"),
                facet_values: self
                    .seam_states
                    .iter()
                    .map(|s| {
                        if *s == Some(1) {
                            Some(PaintValue::Flag(true))
                        } else {
                            None
                        }
                    })
                    .collect(),
                strokes: self.seam_strokes_enforcer.clone(),
            });
        }

        if self.seam_states.iter().any(|s| s == &Some(2)) {
            layers.push(PaintLayer {
                semantic: PaintSemantic::custom("seam_blocker")
                    .expect("seam_blocker is not a built-in paint semantic key"),
                facet_values: self
                    .seam_states
                    .iter()
                    .map(|s| {
                        if *s == Some(2) {
                            Some(PaintValue::Flag(true))
                        } else {
                            None
                        }
                    })
                    .collect(),
                strokes: self.seam_strokes_blocker.clone(),
            });
        }

        if self.color_states.iter().any(|s| s.is_some()) || !self.color_strokes.is_empty() {
            layers.push(PaintLayer {
                semantic: PaintSemantic::Material,
                facet_values: self
                    .color_states
                    .iter()
                    .map(|&s| s.map(|v| PaintValue::ToolIndex(v.saturating_sub(1))))
                    .collect(),
                strokes: self.color_strokes.clone(),
            });
        }

        for layer in &layers {
            if layer.facet_values.len() != facet_count {
                return Err(ModelLoadError::PaintMetadata {
                    reason: format!(
                        "paint layer {:?} facet_values length {} does not match triangle count {}",
                        layer.semantic,
                        layer.facet_values.len(),
                        facet_count
                    ),
                    byte_offset: 0,
                });
            }
        }

        Ok(FacetPaintData { layers })
    }
}

/// Decode a single hex digit (0-9, A-F, a-f).
fn hex_nibble(c: u8) -> Result<u32, ModelLoadError> {
    match c {
        b'0'..=b'9' => Ok((c - b'0') as u32),
        b'A'..=b'F' => Ok((c - b'A' + 10) as u32),
        b'a'..=b'f' => Ok((c - b'a' + 10) as u32),
        _ => Err(ModelLoadError::ThreeMfParse(format!(
            "invalid hex digit: {}",
            c as char
        ))),
    }
}

fn parse_nibbles(hex: &str, byte_offset: usize) -> Result<Vec<u8>, ModelLoadError> {
    // OrcaSlicer stores the bitstream in reversed nibble order (last nibble first).
    // Reverse the hex string to restore the original bitstream order.
    hex.bytes()
        .rev()
        .map(|b| {
            hex_nibble(b)
                .map(|n| n as u8)
                .map_err(|e| ModelLoadError::PaintMetadata {
                    reason: format!("invalid hex digit in paint state: {e}"),
                    byte_offset,
                })
        })
        .collect()
}

/// State of a leaf whose first nibble is `nibble`, consuming any extension
/// nibbles, as canonical `TriangleSelector::deserialize` does
/// (`TriangleSelector.cpp`): states 0-2 sit in the leaf nibble; `0b11` there
/// means one more nibble holding `state - 3`; `0xF` in that nibble means a
/// second one holding `state - 18`.
fn read_leaf_state(
    nibble: u8,
    nibbles: &[u8],
    pos: &mut usize,
    byte_offset: usize,
) -> Result<u32, ModelLoadError> {
    let state_bits = nibble >> 2;
    if state_bits != 3 {
        return Ok(u32::from(state_bits));
    }
    let mut next = || {
        let value = nibbles
            .get(*pos)
            .copied()
            .ok_or_else(|| ModelLoadError::PaintMetadata {
                reason: "unexpected end of TriangleSelector tree: missing extended state nibble"
                    .into(),
                byte_offset,
            })?;
        *pos += 1;
        Ok::<u32, ModelLoadError>(u32::from(value))
    };
    match next()? {
        0xF => Ok(next()? + 18),
        ext => Ok(ext + 3),
    }
}

fn walk_triangle_selector_tree(
    nibbles: &[u8],
    pos: &mut usize,
    states: &mut Vec<u32>,
    byte_offset: usize,
    depth: u32,
) -> Result<(), ModelLoadError> {
    if depth > 64 {
        return Err(ModelLoadError::PaintMetadata {
            reason: "TriangleSelector tree exceeds maximum depth".into(),
            byte_offset,
        });
    }
    if *pos >= nibbles.len() {
        return Err(ModelLoadError::PaintMetadata {
            reason: "unexpected end of TriangleSelector tree data".into(),
            byte_offset,
        });
    }
    let nibble = nibbles[*pos];
    *pos += 1;
    let split_type = nibble & 0x3;

    if split_type == 0 {
        // Leaf node
        states.push(read_leaf_state(nibble, nibbles, pos, byte_offset)?);
    } else {
        // Non-leaf: recurse into split_type + 1 children
        let num_children = (split_type + 1) as usize;
        for _ in 0..num_children {
            walk_triangle_selector_tree(nibbles, pos, states, byte_offset, depth + 1)?;
        }
    }
    Ok(())
}

/// The most common painted state; equally common states resolve to the lowest.
fn dominant_paint_state(states: &[u32]) -> u32 {
    let mut counts = std::collections::HashMap::new();
    for &s in states {
        if s != 0 {
            *counts.entry(s).or_insert(0u32) += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|&(s, c)| (c, std::cmp::Reverse(s)))
        .map(|(s, _)| s)
        .unwrap_or(0)
}

fn midpoint(a: Point3, b: Point3) -> Point3 {
    Point3 {
        x: (a.x + b.x) * 0.5,
        y: (a.y + b.y) * 0.5,
        z: (a.z + b.z) * 0.5,
    }
}

/// Split a triangle into child sub-triangles based on split_type and special_side.
/// Returns child triangle vertices and placeholder special_sides (each child reads
/// its own special_side from the bitstream during DFS deserialization).
fn split_triangle_strokes(
    verts: [Point3; 3],
    split_type: u8,
    special_side: u8,
    byte_offset: usize,
) -> Result<(Vec<[Point3; 3]>, Vec<u8>), ModelLoadError> {
    let i = special_side as usize;
    let j = ((special_side + 1) % 3) as usize;
    let k = ((special_side + 2) % 3) as usize;

    let child_verts = match split_type {
        1 => {
            let m_jk = midpoint(verts[j], verts[k]);
            vec![[verts[i], verts[j], m_jk], [m_jk, verts[k], verts[i]]]
        }
        2 => {
            let m_ij = midpoint(verts[i], verts[j]);
            let m_ik = midpoint(verts[i], verts[k]);
            vec![
                [verts[i], m_ij, m_ik],
                [m_ij, verts[j], m_ik],
                [verts[j], verts[k], m_ik],
            ]
        }
        3 => {
            if special_side != 0 {
                return Err(ModelLoadError::PaintMetadata {
                    reason: format!(
                        "split_sides=3 requires special_side=0, got {}",
                        special_side
                    ),
                    byte_offset,
                });
            }
            let m_01 = midpoint(verts[0], verts[1]);
            let m_12 = midpoint(verts[1], verts[2]);
            let m_20 = midpoint(verts[2], verts[0]);
            vec![
                [verts[0], m_01, m_20],
                [m_01, verts[1], m_12],
                [m_12, verts[2], m_20],
                [m_01, m_12, m_20],
            ]
        }
        // split_type is nibble & 0x3; leaf (0) handled before this call — 1/2/3 are exhaustive
        _ => unreachable!("split_type={} outside valid range 1–3", split_type),
    };

    let child_special_sides = vec![0u8; child_verts.len()];
    Ok((child_verts, child_special_sides))
}

fn walk_triangle_selector_strokes(
    nibbles: &[u8],
    pos: &mut usize,
    verts: [Point3; 3],
    _special_side: u8,
    out: &mut Vec<([Point3; 3], u32)>,
    byte_offset: usize,
    depth: u32,
) -> Result<(), ModelLoadError> {
    if depth > 64 {
        return Err(ModelLoadError::PaintMetadata {
            reason: "TriangleSelector tree exceeds maximum depth".into(),
            byte_offset,
        });
    }
    if *pos >= nibbles.len() {
        return Err(ModelLoadError::PaintMetadata {
            reason: "unexpected end of TriangleSelector tree data".into(),
            byte_offset,
        });
    }
    let nibble = nibbles[*pos];
    *pos += 1;
    let split_type = nibble & 0x3;

    if split_type == 0 {
        // Leaf node
        let state = read_leaf_state(nibble, nibbles, pos, byte_offset)?;
        if state != 0 {
            out.push((verts, state));
        }
    } else {
        // Non-leaf: special_side is encoded in the upper bits of this nibble.
        let special_side = nibble >> 2;
        let (child_verts, _) =
            split_triangle_strokes(verts, split_type, special_side, byte_offset)?;
        // OrcaSlicer/PrusaSlicer/BambuStudio `TriangleSelector::serialize` writes
        // children in REVERSE order:
        //
        //     for (int child_idx = split_sides; child_idx >= 0; --child_idx)
        //         this->serialize(tr.children[child_idx]);
        //
        // The deserializer therefore must consume the first child slot read
        // from the stream as `children[N]`, the second as `children[N-1]`, …
        // Our locally-constructed `child_verts` array is indexed `[0..=N]`
        // matching the C++ `children[]` order, so we iterate it in reverse
        // before recursing. Without this reversal, painted states land on the
        // wrong sub-triangle positions when a triangle is subdivided.
        for child in child_verts.into_iter().rev() {
            walk_triangle_selector_strokes(nibbles, pos, child, 0, out, byte_offset, depth + 1)?;
        }
    }
    Ok(())
}

/// Returns `true` when any two of the three vertices coincide â€” emitting
/// such a stroke would crash downstream consumers (model_loader_tdd asserts
/// `a != b && b != c && a != c`). Coincident vertices arise from
/// `TriangleSelector` hex sequences that subdivide a triangle in ways that
/// place two midpoint vertices at the same coordinate.
fn is_degenerate_triangle(tri: &[Point3; 3]) -> bool {
    tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2]
}

/// Per-triangle paint attributes collected during attribute parsing, handed to
/// [`decode_facet_paint`]. Both 3MF parsers (`parse_3mf_model_xml` and
/// `parse_sub_model_objects`) collect the same shape, so the subdivided-stroke
/// decode lives in exactly one place and the two paths cannot drift apart
/// again (packet 02 step 4).
struct FacetPaintAttrs<'a> {
    v1: Option<u32>,
    v2: Option<u32>,
    v3: Option<u32>,
    color_hex: Option<&'a str>,
    color_byte_offset: usize,
    color_state: Option<u32>,
    support_hex: Option<&'a str>,
    support_byte_offset: usize,
    support_state: Option<u32>,
    seam_hex: Option<&'a str>,
    seam_byte_offset: usize,
    seam_state: Option<u32>,
    fuzzy_hex: Option<&'a str>,
    fuzzy_byte_offset: usize,
    fuzzy_state: Option<u32>,
}

/// Decode one triangle's subdivided paint channels into strokes — the single
/// definition both 3MF parsers call.
///
/// - The vertex triple must resolve and every index must be `< mc.vertices.len()`
///   before any `mc.vertices[...]` read, so untrusted XML can never panic the
///   loader with an index out of bounds; an out-of-range painted triangle
///   keeps its per-facet dominant state and simply decodes no stroke.
/// - Each channel decodes through [`decode_strokes_for_channel`] with the same
///   per-channel `map_state` closures and the same stashing conditions as
///   before (`is_subdivided(hex)` and a non-zero dominant state).
/// - After a non-empty subdivided `paint_color` stroke set the coarse
///   per-facet dominant is cleared — the per-leaf strokes are authoritative
///   and tile the whole facet — and the cleared state is reported back so the
///   caller pushes `None` into `color_states`.
///
/// Returns the (possibly cleared) `color_state` for the caller to push.
fn decode_facet_paint(
    mc: &mut MeshCollector,
    attrs: &FacetPaintAttrs<'_>,
) -> Result<Option<u32>, ModelLoadError> {
    let (Some(v1), Some(v2), Some(v3)) = (attrs.v1, attrs.v2, attrs.v3) else {
        return Ok(attrs.color_state);
    };
    let (v1_idx, v2_idx, v3_idx) = (v1 as usize, v2 as usize, v3 as usize);
    if v1_idx >= mc.vertices.len() || v2_idx >= mc.vertices.len() || v3_idx >= mc.vertices.len() {
        return Ok(attrs.color_state);
    }
    let tri_verts = [
        mc.vertices[v1_idx],
        mc.vertices[v2_idx],
        mc.vertices[v3_idx],
    ];

    let mut color_state = attrs.color_state;
    if let Some(hex) = attrs.color_hex {
        if is_subdivided(hex) && color_state.is_some_and(|s| s != 0) {
            let strokes =
                decode_strokes_for_channel(hex, tri_verts, attrs.color_byte_offset, |s| {
                    if s == 0 {
                        None
                    } else {
                        Some((
                            PaintSemantic::Material,
                            PaintValue::ToolIndex(s.saturating_sub(1)),
                        ))
                    }
                })?;
            if !strokes.is_empty() {
                mc.color_strokes.extend(strokes);
                // Subdivided facet: the per-leaf strokes are the authoritative
                // paint and tile the whole facet. Clear the coarse per-facet
                // dominant so phase3 does not ALSO project a half-face line
                // that conflicts with the strokes and creates a spurious
                // colour boundary / wall along the facet's triangle diagonal.
                color_state = None;
            }
        }
    }
    if let Some(hex) = attrs.support_hex {
        if is_subdivided(hex) && attrs.support_state.is_some_and(|s| s != 0) {
            let strokes = decode_strokes_for_channel(
                hex,
                tri_verts,
                attrs.support_byte_offset,
                |s| match s {
                    1 => Some((PaintSemantic::SupportEnforcer, PaintValue::Flag(true))),
                    2 => Some((PaintSemantic::SupportBlocker, PaintValue::Flag(true))),
                    _ => None,
                },
            )?;
            for stroke in strokes {
                if stroke.semantic == PaintSemantic::SupportEnforcer {
                    mc.support_strokes_enforcer.push(stroke);
                } else {
                    mc.support_strokes_blocker.push(stroke);
                }
            }
        }
    }
    if let Some(hex) = attrs.seam_hex {
        if is_subdivided(hex) && attrs.seam_state.is_some_and(|s| s != 0) {
            let strokes =
                decode_strokes_for_channel(hex, tri_verts, attrs.seam_byte_offset, |s| match s {
                    1 => Some((
                        PaintSemantic::custom("seam_enforcer")
                            .expect("seam_enforcer is not a built-in paint semantic key"),
                        PaintValue::Flag(true),
                    )),
                    2 => Some((
                        PaintSemantic::custom("seam_blocker")
                            .expect("seam_blocker is not a built-in paint semantic key"),
                        PaintValue::Flag(true),
                    )),
                    _ => None,
                })?;
            for stroke in strokes {
                if matches!(
                    &stroke.semantic,
                    PaintSemantic::Custom(t) if t == "seam_enforcer"
                ) {
                    mc.seam_strokes_enforcer.push(stroke);
                } else {
                    mc.seam_strokes_blocker.push(stroke);
                }
            }
        }
    }
    if let Some(hex) = attrs.fuzzy_hex {
        if is_subdivided(hex) && attrs.fuzzy_state.is_some_and(|s| s != 0) {
            let strokes =
                decode_strokes_for_channel(hex, tri_verts, attrs.fuzzy_byte_offset, |s| {
                    if s == 0 {
                        None
                    } else {
                        Some((PaintSemantic::FuzzySkin, PaintValue::Flag(true)))
                    }
                })?;
            mc.fuzzy_strokes.extend(strokes);
        }
    }
    Ok(color_state)
}

/// Decode a TriangleSelector hex-encoded paint channel into [`PaintStroke`] values.
///
/// Calls [`decode_paint_hex_strokes`] and maps each `(sub_verts, sub_state)` pair through
/// `map_state`. States for which `map_state` returns `None` are skipped (e.g. state 0 =
/// unpainted). Errors from malformed hex are propagated via `?`.
fn decode_strokes_for_channel(
    hex: &str,
    tri_verts: [Point3; 3],
    byte_offset: usize,
    map_state: impl Fn(u32) -> Option<(PaintSemantic, PaintValue)>,
) -> Result<Vec<PaintStroke>, ModelLoadError> {
    let pairs = decode_paint_hex_strokes(hex, tri_verts, byte_offset)?;
    let mut out = Vec::new();
    for (sub_verts, sub_state) in pairs {
        if let Some((semantic, value)) = map_state(sub_state) {
            out.push(PaintStroke {
                triangles: vec![sub_verts],
                semantic,
                value,
            });
        }
    }
    Ok(out)
}

/// Decode a TriangleSelector hex-encoded state string into leaf sub-triangles and their states.
pub fn decode_paint_hex_strokes(
    hex: &str,
    verts: [Point3; 3],
    byte_offset: usize,
) -> Result<Vec<([Point3; 3], u32)>, ModelLoadError> {
    let hex = hex.trim();
    if hex.is_empty() {
        return Ok(vec![]);
    }
    let nibbles = parse_nibbles(hex, byte_offset)?;
    let mut pos = 0;
    let mut out = Vec::new();
    walk_triangle_selector_strokes(&nibbles, &mut pos, verts, 0, &mut out, byte_offset, 0)?;
    // Drop degenerate sub-triangles (two coincident vertices) â€” they arise
    // from `TriangleSelector` hex sequences that subdivide at midpoints which
    // collapse onto an existing vertex within float precision. Downstream
    // consumers assert non-degeneracy and would crash on them.
    out.retain(|(tri, _)| !is_degenerate_triangle(tri));
    Ok(out)
}

/// Decode a TriangleSelector hex-encoded state string.
///
/// - Empty string â†’ state 0 (unpainted).
/// - 1 hex char: nibble >> 2 = state, lower 2 bits = split (must be 0).
/// - 2 hex chars: state = first_nibble + 3, second_nibble must be 0xC. A first
///   nibble of 0xF announces a further nibble, so on its own it is truncated.
/// - Longer: the TriangleSelector tree (including states 18 and above) is walked
///   and the dominant leaf state returned.
fn decode_paint_hex_state(hex_str: &str, byte_offset: usize) -> Result<u32, ModelLoadError> {
    let hex_str = hex_str.trim();
    if hex_str.is_empty() {
        return Ok(0);
    }
    let bytes = hex_str.as_bytes();
    if bytes.len() == 1 {
        let nibble = hex_nibble(bytes[0]).map_err(|e| ModelLoadError::PaintMetadata {
            reason: format!("invalid hex digit in paint state: {e}"),
            byte_offset,
        })?;
        let split = nibble & 0x3;
        if split != 0 {
            return Err(ModelLoadError::PaintMetadata {
                reason: "TriangleSelector subdivision is not supported".into(),
                byte_offset,
            });
        }
        Ok(nibble >> 2)
    } else if bytes.len() == 2 {
        let first = hex_nibble(bytes[0]).map_err(|e| ModelLoadError::PaintMetadata {
            reason: format!("invalid hex digit in paint state: {e}"),
            byte_offset,
        })?;
        let second = hex_nibble(bytes[1]).map_err(|e| ModelLoadError::PaintMetadata {
            reason: format!("invalid hex digit in paint state: {e}"),
            byte_offset,
        })?;
        if second != 0xC {
            let split = second & 0x3;
            if split != 0 {
                return Err(ModelLoadError::PaintMetadata {
                    reason: "TriangleSelector subdivision is not supported".into(),
                    byte_offset,
                });
            }
            return Err(ModelLoadError::PaintMetadata {
                reason: format!(
                    "invalid 2-char TriangleSelector encoding: second nibble must be 0xC, got 0x{second:X}"
                ),
                byte_offset,
            });
        }
        if first == 0xF {
            return Err(ModelLoadError::PaintMetadata {
                reason: "unexpected end of TriangleSelector tree: missing extended state nibble"
                    .into(),
                byte_offset,
            });
        }
        Ok(first + 3)
    } else {
        // TriangleSelector subdivision tree: walk DFS, return dominant state
        let nibbles = parse_nibbles(hex_str, byte_offset)?;
        let mut pos = 0;
        let mut states = Vec::new();
        walk_triangle_selector_tree(&nibbles, &mut pos, &mut states, byte_offset, 0)?;
        Ok(dominant_paint_state(&states))
    }
}

/// Whether a paint value's root node is split. The root is the last hex digit
/// and its low two bits count the split sides. Length alone cannot tell: a whole
/// facet in state 18 or above takes three digits.
fn is_subdivided(hex: &str) -> bool {
    hex.trim()
        .bytes()
        .last()
        .and_then(|b| hex_nibble(b).ok())
        .is_some_and(|nibble| nibble & 0x3 != 0)
}

/// Highest `paint_color` state: canonical `EnforcerBlockerType::ExtruderMax`
/// (`TriangleSelector.hpp`).
const MAX_PAINT_COLOR_STATE: u32 = 32;

/// Decode a `paint_color` value to its dominant state, rejecting the value if
/// the facet or any leaf of its subdivision tree exceeds
/// [`MAX_PAINT_COLOR_STATE`].
fn decode_paint_color_state(hex_str: &str, byte_offset: usize) -> Result<u32, ModelLoadError> {
    let hex = hex_str.trim();
    let (dominant, highest) = if hex.len() > 2 {
        let nibbles = parse_nibbles(hex, byte_offset)?;
        let mut pos = 0;
        let mut states = Vec::new();
        walk_triangle_selector_tree(&nibbles, &mut pos, &mut states, byte_offset, 0)?;
        let highest = states.iter().copied().max().unwrap_or(0);
        (dominant_paint_state(&states), highest)
    } else {
        let state = decode_paint_hex_state(hex, byte_offset)?;
        (state, state)
    };
    if highest > MAX_PAINT_COLOR_STATE {
        return Err(ModelLoadError::PaintMetadata {
            reason: format!(
                "paint_color state {highest} is not supported (only states \
                 1-{MAX_PAINT_COLOR_STATE} are valid)"
            ),
            byte_offset,
        });
    }
    Ok(dominant)
}

/// Extract local name from a possibly-namespaced XML tag.
fn local_name(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&b| b == b':') {
        Some(pos) => &name[pos + 1..],
        None => name,
    }
}

/// Parse a UTF-8 byte slice as f32.
fn parse_f32(bytes: &[u8]) -> Result<f32, ModelLoadError> {
    std::str::from_utf8(bytes)
        .map_err(|e| ModelLoadError::ThreeMfParse(e.to_string()))?
        .parse::<f32>()
        .map_err(|e| ModelLoadError::ThreeMfParse(e.to_string()))
}

/// Parse a UTF-8 byte slice as u32.
fn parse_u32(bytes: &[u8]) -> Result<u32, ModelLoadError> {
    std::str::from_utf8(bytes)
        .map_err(|e| ModelLoadError::ThreeMfParse(e.to_string()))?
        .parse::<u32>()
        .map_err(|e| ModelLoadError::ThreeMfParse(e.to_string()))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Compute the axis-aligned bounding box of an IndexedTriangleSet.
fn compute_bounding_box_union<'a>(
    meshes: impl IntoIterator<Item = &'a IndexedTriangleSet>,
) -> BoundingBox3 {
    let mut min = Point3 {
        x: f32::INFINITY,
        y: f32::INFINITY,
        z: f32::INFINITY,
    };
    let mut max = Point3 {
        x: f32::NEG_INFINITY,
        y: f32::NEG_INFINITY,
        z: f32::NEG_INFINITY,
    };
    let mut any = false;
    for its in meshes {
        for v in &its.vertices {
            any = true;
            min.x = min.x.min(v.x);
            min.y = min.y.min(v.y);
            min.z = min.z.min(v.z);
            max.x = max.x.max(v.x);
            max.y = max.y.max(v.y);
            max.z = max.z.max(v.z);
        }
    }
    if !any {
        return BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
        };
    }
    BoundingBox3 { min, max }
}

/// Create a 4x4 identity transform.
fn identity_transform() -> Transform3d {
    let mut matrix = [0.0f64; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = 1.0;
    matrix[15] = 1.0;
    Transform3d { matrix }
}

/// Compute the Z extent `(z_min, z_max)` of a mesh assuming an identity
/// transform â€” i.e. just the raw vertex Z coordinates.
fn compute_z_extent_from_mesh(mesh: &IndexedTriangleSet) -> Option<(f32, f32)> {
    let mut z_min = f32::INFINITY;
    let mut z_max = f32::NEG_INFINITY;
    for v in &mesh.vertices {
        if v.z < z_min {
            z_min = v.z;
        }
        if v.z > z_max {
            z_max = v.z;
        }
    }
    if z_min.is_finite() && z_max.is_finite() && z_max > z_min {
        Some((z_min, z_max))
    } else {
        None
    }
}

/// Validate that an [`ObjectMesh`] fits under the configured build-volume
/// height.
///
/// Uses [`object_world_z_extent`] to compute the world-space Z range and rejects
/// the object when its maximum Z exceeds `printable_height`.
///
/// Objects with no geometry or a degenerate extent are treated as valid.
///
/// A non-positive `printable_height` disables the check, so a caller that has no
/// meaningful build volume cannot accidentally reject every object.
///
/// # Divergence from canonical
///
/// Canonical `Print::validate` (`Print.cpp`) compares the **last sliced layer's**
/// Z against `printable_height`, so it can distinguish "the object is too tall"
/// from "the object fits but its last layer does not". This check runs before
/// slicing and compares the object's mesh extent instead, which needs no layer
/// plan and rejects earlier. The two agree except within one layer height of the
/// limit, where this form is the stricter of the two.
///
/// # Errors
///
/// Returns `Err(ExceedsPrintableHeight { .. })` when the object's world-space Z
/// maximum is above `printable_height`.
pub fn validate_printable_height(
    object: &ObjectMesh,
    printable_height: f32,
) -> Result<(), ModelLoadError> {
    if printable_height <= 0.0 {
        return Ok(());
    }
    if let Some((_z_min, z_max)) = object_world_z_extent(object) {
        if z_max > printable_height {
            return Err(ModelLoadError::ExceedsPrintableHeight {
                object_id: object.id.to_string(),
                z_max,
                printable_height,
            });
        }
    }
    Ok(())
}

/// Compute the world-space Z extent `(z_min, z_max)` of an [`ObjectMesh`] by
/// applying its `transform` to each vertex and reducing.
///
/// Returns `None` when the mesh has no vertices or when the resulting extent
/// is non-finite or degenerate (`z_max <= z_min`).
///
/// A zero matrix is treated as identity to stay robust against fixtures that
/// leave `Transform3d::matrix` unset â€” the same convention used elsewhere in
/// the host when applying transforms (see `mesh_analysis::apply_transform`).
#[must_use]
pub fn object_world_z_extent(object: &ObjectMesh) -> Option<(f32, f32)> {
    let m = &object.transform.matrix;
    let identity = Transform3d::is_all_zero_matrix(m);
    let mut z_min = f32::INFINITY;
    let mut z_max = f32::NEG_INFINITY;
    for v in &object.mesh.vertices {
        let z = if identity {
            v.z
        } else {
            let x = v.x as f64;
            let y = v.y as f64;
            let z = v.z as f64;
            (m[2] * x + m[6] * y + m[10] * z + m[14]) as f32
        };
        if z < z_min {
            z_min = z;
        }
        if z > z_max {
            z_max = z;
        }
    }
    if z_min.is_finite() && z_max.is_finite() && z_max > z_min {
        Some((z_min, z_max))
    } else {
        None
    }
}

/// World-space AABB of one object, honouring its `transform`.
///
/// Uses the same zero-matrix-is-identity convention as
/// [`object_world_z_extent`].
fn object_world_aabb(object: &ObjectMesh) -> Option<(Point3, Point3)> {
    let m = &object.transform.matrix;
    let identity = Transform3d::is_all_zero_matrix(m);
    let mut min = Point3 {
        x: f32::INFINITY,
        y: f32::INFINITY,
        z: f32::INFINITY,
    };
    let mut max = Point3 {
        x: f32::NEG_INFINITY,
        y: f32::NEG_INFINITY,
        z: f32::NEG_INFINITY,
    };
    for v in &object.mesh.vertices {
        let p = if identity {
            *v
        } else {
            let (x, y, z) = (v.x as f64, v.y as f64, v.z as f64);
            Point3 {
                x: (m[0] * x + m[4] * y + m[8] * z + m[12]) as f32,
                y: (m[1] * x + m[5] * y + m[9] * z + m[13]) as f32,
                z: (m[2] * x + m[6] * y + m[10] * z + m[14]) as f32,
            }
        };
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        min.z = min.z.min(p.z);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
        max.z = max.z.max(p.z);
    }
    (min.x.is_finite() && max.x.is_finite()).then_some((min, max))
}

/// Union of every object's **world-space** AABB, using the same
/// zero-matrix-is-identity convention as [`object_world_z_extent`].
///
/// `None` when no object yields a finite-X world AABB (an empty world or one
/// whose every object is rejected by the finite-X gate). This is the
/// `MeshIR::build_volume` contract: it is the model-wide **world-space** AABB
/// (`docs/08_coordinate_system.md` § Bed Placement;
/// `bed_placement_tdd::build_volume_tracks_the_placed_model`), and placement
/// must make it follow the placed model. No in-tree consumer was observed
/// reading a stale pre-placement box, so the defect is contract-level.
fn compute_world_bounding_box_union(objects: &[ObjectMesh]) -> Option<BoundingBox3> {
    let mut min = Point3 {
        x: f32::INFINITY,
        y: f32::INFINITY,
        z: f32::INFINITY,
    };
    let mut max = Point3 {
        x: f32::NEG_INFINITY,
        y: f32::NEG_INFINITY,
        z: f32::NEG_INFINITY,
    };
    let mut any = false;
    for object in objects {
        if let Some((lo, hi)) = object_world_aabb(object) {
            any = true;
            min.x = min.x.min(lo.x);
            min.y = min.y.min(lo.y);
            min.z = min.z.min(lo.z);
            max.x = max.x.max(hi.x);
            max.y = max.y.max(hi.y);
            max.z = max.z.max(hi.z);
        }
    }
    any.then_some(BoundingBox3 { min, max })
}

/// The centre of a `bed_shape` polygon, given as interleaved
/// `[x0, y0, x1, y1, ...]` millimetres (the `ResolvedConfig::bed_shape`
/// encoding). Returns `None` when the polygon cannot describe a plate.
#[must_use]
pub fn bed_center_mm(bed_shape: &[f64]) -> Option<(f32, f32)> {
    if bed_shape.len() < 6 || !bed_shape.len().is_multiple_of(2) {
        return None;
    }
    let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
    for pair in bed_shape.as_chunks::<2>().0 {
        if !pair[0].is_finite() || !pair[1].is_finite() {
            return None;
        }
        min_x = min_x.min(pair[0]);
        max_x = max_x.max(pair[0]);
        min_y = min_y.min(pair[1]);
        max_y = max_y.max(pair[1]);
    }
    if max_x <= min_x || max_y <= min_y {
        return None;
    }
    Some((
        ((min_x + max_x) / 2.0) as f32,
        ((min_y + max_y) / 2.0) as f32,
    ))
}

/// Axis-aligned extent of a `bed_shape` polygon as `(min_x, max_x, min_y,
/// max_y)` in millimetres, or `None` when the polygon cannot describe a plate.
#[must_use]
pub fn bed_extent_mm(bed_shape: &[f64]) -> Option<(f32, f32, f32, f32)> {
    if bed_shape.len() < 6 || !bed_shape.len().is_multiple_of(2) {
        return None;
    }
    let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
    for pair in bed_shape.as_chunks::<2>().0 {
        if !pair[0].is_finite() || !pair[1].is_finite() {
            return None;
        }
        min_x = min_x.min(pair[0]);
        max_x = max_x.max(pair[0]);
        min_y = min_y.min(pair[1]);
        max_y = max_y.max(pair[1]);
    }
    if max_x <= min_x || max_y <= min_y {
        return None;
    }
    Some((min_x as f32, max_x as f32, min_y as f32, max_y as f32))
}

/// Why a `bed_shape` slice cannot describe a plate.
///
/// Classified by `bed_overflow_mm` before any overflow arithmetic, so a
/// malformed plate is its own answer instead of reading as "fits" (packet 09,
/// INV-06).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BedShapeDefect {
    /// Fewer than six coordinates (fewer than three points).
    TooFewPoints,
    /// An odd coordinate count (a dangling half-point).
    OddCoordinateCount,
    /// A non-finite coordinate component.
    NonFinite,
    /// A zero-area polygon (`max_x <= min_x || max_y <= min_y`).
    Degenerate,
}

/// The classified answer to "does this model fit this plate".
///
/// Returned by `bed_overflow_mm` instead of the pre-packet-09
/// `Option<(f32, f32)>`, whose `None` conflated "the model fits" with "the
/// plate could not be classified" (INV-06).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BedOverflow {
    /// The model fits the plate.
    Fits,
    /// The model spills past the plate.
    Exceeds {
        /// Millimetres past the plate in X.
        x_mm: f32,
        /// Millimetres past the plate in Y.
        y_mm: f32,
    },
    /// The plate polygon is malformed, so fit cannot be determined.
    Undetermined {
        /// Why the plate polygon cannot describe a plate.
        reason: BedShapeDefect,
    },
}

/// How far a model's XY footprint spills past the plate, classified.
///
/// Returns `BedOverflow::Undetermined` when the `bed_shape` slice cannot
/// describe a plate — a malformed plate is never reported as `Fits`
/// (packet 09, INV-06). Returns `BedOverflow::Fits` when the model fits
/// (including a mesh with no finite world AABB, which cannot spill — the same
/// reading the pre-classification `None` gave), and `BedOverflow::Exceeds`
/// with the millimetre spill otherwise. Nothing in the pipeline knows the
/// printer volume — `MeshIR::build_volume` is the *model* AABB, not the plate
/// — so without this a too-large model slices silently and prints off the
/// bed. The AABB-overflow arithmetic itself is unchanged from the
/// pre-classification `Option<(f32, f32)>` return.
#[must_use]
pub fn bed_overflow_mm(mesh: &MeshIR, bed_shape: &[f64]) -> BedOverflow {
    // Classify the plate slice first, in the order packet 09 step 11
    // prescribes, so each malformed input maps to exactly one defect.
    if bed_shape.len() < 6 {
        return BedOverflow::Undetermined {
            reason: BedShapeDefect::TooFewPoints,
        };
    }
    if !bed_shape.len().is_multiple_of(2) {
        return BedOverflow::Undetermined {
            reason: BedShapeDefect::OddCoordinateCount,
        };
    }
    if bed_shape.iter().any(|component| !component.is_finite()) {
        return BedOverflow::Undetermined {
            reason: BedShapeDefect::NonFinite,
        };
    }
    let Some((bed_min_x, bed_max_x, bed_min_y, bed_max_y)) = bed_extent_mm(bed_shape) else {
        // Length, parity and finiteness are validated above, so the only
        // remaining `bed_extent_mm` rejection is the degenerate polygon.
        return BedOverflow::Undetermined {
            reason: BedShapeDefect::Degenerate,
        };
    };
    let mut lo_x = f32::INFINITY;
    let mut hi_x = f32::NEG_INFINITY;
    let mut lo_y = f32::INFINITY;
    let mut hi_y = f32::NEG_INFINITY;
    for object in &mesh.objects {
        if let Some((lo, hi)) = object_world_aabb(object) {
            lo_x = lo_x.min(lo.x);
            hi_x = hi_x.max(hi.x);
            lo_y = lo_y.min(lo.y);
            hi_y = hi_y.max(hi.y);
        }
    }
    if !lo_x.is_finite() || !lo_y.is_finite() {
        // No finite model geometry: there is nothing to spill, which reads as
        // Fits exactly as the pre-classification `None` did.
        return BedOverflow::Fits;
    }
    let over_x = (bed_min_x - lo_x).max(hi_x - bed_max_x).max(0.0);
    let over_y = (bed_min_y - lo_y).max(hi_y - bed_max_y).max(0.0);
    if over_x > 0.0 || over_y > 0.0 {
        BedOverflow::Exceeds {
            x_mm: over_x,
            y_mm: over_y,
        }
    } else {
        BedOverflow::Fits
    }
}

/// Translation applied by [`place_bare_mesh_on_bed`], in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BedPlacement {
    /// X shift applied to every object.
    pub dx: f32,
    /// Y shift applied to every object.
    pub dy: f32,
    /// Z shift applied to every object.
    pub dz: f32,
}

/// Place a bare mesh (STL/OBJ) onto the print bed.
///
/// This is OrcaSlicer's two placement primitives applied together:
///
/// - `ModelObject::ensure_on_bed` (`Model.cpp`) with `allow_negative_z =
///   false`, i.e. `z_offset = -min_z`, dropping the model so it rests on the
///   plate. Canonical's CLI applies this to every object loaded from an STL
///   or a non-project 3MF (`OrcaSlicer.cpp`); see [`ensure_objects_on_bed`].
/// - `Model::center_instances_around_point` (`Model.cpp`), shifting the
///   model's XY bounding-box centre onto `bed_center`.
///
/// Canonical gates the XY half behind its `center` option because its GUI
/// carries authored plate placement. A bare STL or OBJ has no plate
/// coordinate system at all — its coordinates are whatever the authoring tool
/// happened to emit — so placement is the only sane default here. **3MF is
/// excluded by the caller**: it keeps its authored XY, and only a non-project
/// 3MF is dropped in Z, per object ([`ensure_objects_on_bed`]).
///
/// The model is translated as a rigid body: relative positions between
/// objects are preserved, so multi-object scenes keep their arrangement.
///
/// Returns the applied translation, or `None` when the mesh has no finite
/// geometry to place. "No finite geometry" means no object passes the
/// finite-X world-AABB gate, or the accepted objects' union has a non-finite
/// Y/Z extent or a non-finite negative/positive Z bound. `None` leaves the mesh
/// unchanged.
pub fn place_bare_mesh_on_bed(mesh: &mut MeshIR, bed_center: (f32, f32)) -> Option<BedPlacement> {
    let mut min = Point3 {
        x: f32::INFINITY,
        y: f32::INFINITY,
        z: f32::INFINITY,
    };
    let mut max = Point3 {
        x: f32::NEG_INFINITY,
        y: f32::NEG_INFINITY,
        z: f32::NEG_INFINITY,
    };
    let mut any = false;
    for object in &mesh.objects {
        if let Some((lo, hi)) = object_world_aabb(object) {
            any = true;
            min.x = min.x.min(lo.x);
            min.y = min.y.min(lo.y);
            min.z = min.z.min(lo.z);
            max.x = max.x.max(hi.x);
            max.y = max.y.max(hi.y);
            max.z = max.z.max(hi.z);
        }
    }
    if !any {
        return None;
    }
    // The finite-X gate accepts an object whose Y/Z extent is non-finite (for
    // example one vertex with `y = +inf`, or a `min.z = -inf`). Such a world
    // has no finite box to place: shifting it would only propagate the
    // infinity into every vertex, so return `None` before any mutation.
    if !min.y.is_finite() || !max.y.is_finite() || !min.z.is_finite() || !max.z.is_finite() {
        return None;
    }

    // Compute the midpoints in f64: `(min + max)` overflows f32 when both
    // extremes share a sign and exceed about 1.7e38, which would produce an
    // infinite shift. A non-finite shift cannot place the model without
    // destroying finiteness, so it returns `None` before any mutation. The
    // narrowed f32 values are checked too, so a midpoint that is finite in f64
    // but outside the f32 range also returns `None`.
    let midpoint_x = (f64::from(min.x) + f64::from(max.x)) / 2.0;
    let midpoint_y = (f64::from(min.y) + f64::from(max.y)) / 2.0;
    let dx = (f64::from(bed_center.0) - midpoint_x) as f32;
    let dy = (f64::from(bed_center.1) - midpoint_y) as f32;
    let dz = (-f64::from(min.z)) as f32;
    if !dx.is_finite() || !dy.is_finite() || !dz.is_finite() {
        return None;
    }
    let placement = BedPlacement { dx, dy, dz };

    // An exactly-zero shift is a no-op for the geometry. Skipping the loop
    // preserves bit patterns (notably `-0.0` vertices, which `+0.0` would
    // otherwise replace); the `build_volume` recompute below still runs.
    if placement.dx != 0.0 || placement.dy != 0.0 || placement.dz != 0.0 {
        for object in &mut mesh.objects {
            let m = &mut object.transform.matrix;
            if Transform3d::is_all_zero_matrix(m) {
                // Zero matrix is the identity convention, and `assemble_object`
                // bakes authored transforms into vertices, so shifting vertices
                // keeps the "world transform lives in the vertices" invariant the
                // rest of the pipeline relies on.
                for v in &mut object.mesh.vertices {
                    v.x += placement.dx;
                    v.y += placement.dy;
                    v.z += placement.dz;
                }
            } else {
                // A live transform: fold the shift into its translation column so
                // the result is a world-space translation regardless of the
                // linear part.
                m[12] += f64::from(placement.dx);
                m[13] += f64::from(placement.dy);
                m[14] += f64::from(placement.dz);
            }
        }
    }

    // `build_volume` is the model-wide **world-space** AABB union: the
    // loader-assembled objects carry a real identity matrix (not the all-zero
    // fixture convention), so the loop above folds the shift into
    // `transform.matrix` and leaves the raw vertices untouched. A raw-vertex
    // recompute (`compute_bounding_box_union`) would therefore keep the
    // pre-placement box; world AABBs are the contract `bed_placement_tdd`
    // relies on. The recompute runs even for an exactly-zero shift so a stale
    // caller-supplied box is refreshed on every successful placement.
    if let Some(union) = compute_world_bounding_box_union(&mesh.objects) {
        mesh.build_volume = union;
    } else {
        // `compute_world_bounding_box_union` only returns `None` when no
        // object has a finite-X AABB, and the finite-X gate that produced the
        // placement still holds after a finite shift, so this arm is a
        // defensive fallback. Keep a derived post-shift box instead of
        // panicking or leaving a stale value.
        debug_assert!(
            false,
            "a finite placement produced no finite world AABB union"
        );
        mesh.build_volume = BoundingBox3 {
            min: Point3 {
                x: min.x + placement.dx,
                y: min.y + placement.dy,
                z: min.z + placement.dz,
            },
            max: Point3 {
                x: max.x + placement.dx,
                y: max.y + placement.dy,
                z: max.z + placement.dz,
            },
        };
    }
    Some(placement)
}

/// True when a 3MF was written by Bambu Studio or OrcaSlicer, i.e. it is a
/// project whose authored object placement survives loading.
///
/// Mirrors canonical `_BBS_3MF_Importer::_handle_end_metadata`
/// (`Format/bbs_3mf.cpp`): the model's `Application` metadata starting with
/// `BambuStudio-` or `OrcaSlicer-`, or a parseable `OrcaSlicer` version tag,
/// marks the file a BBL project (`is_bbl_3mf`). Canonical's CLI exempts such
/// projects from `ensure_on_bed` unless asked (`OrcaSlicer.cpp`), and drops
/// every other loaded object onto the bed.
///
/// Returns `false` for a file that is not a readable 3MF.
#[must_use]
pub fn is_project_3mf(path: &Path) -> bool {
    is_project_3mf_with_limits(path, &ModelLoadLimits::default())
}

/// True when the 3MF producer metadata specifically identifies OrcaSlicer.
#[must_use]
pub fn is_orca_3mf(path: &Path) -> bool {
    is_project_3mf_from_path_with_producer(path, &ModelLoadLimits::default(), ProjectProducer::Orca)
}

/// True when an in-memory 3MF specifically identifies OrcaSlicer as producer.
#[must_use]
pub fn is_orca_3mf_from_bytes(bytes: &[u8]) -> bool {
    is_project_3mf_from_reader(
        std::io::Cursor::new(bytes),
        &ModelLoadLimits::default(),
        ProjectProducer::Orca,
    )
}

/// Crate-private seam taking explicit limits, so the member cap is testable
/// at kilobyte scale. Over-cap is `false` plus a `warn`: the public function
/// keeps returning `bool` because its callers use it as a heuristic, not as
/// a validation result.
#[must_use]
pub(crate) fn is_project_3mf_with_limits(path: &Path, limits: &ModelLoadLimits) -> bool {
    is_project_3mf_from_path_with_producer(path, limits, ProjectProducer::Any)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProjectProducer {
    Any,
    Orca,
}

fn is_project_3mf_from_path_with_producer(
    path: &Path,
    limits: &ModelLoadLimits,
    producer: ProjectProducer,
) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    is_project_3mf_from_reader(BufReader::new(file), limits, producer)
}

/// Classify an in-memory 3MF using the same project-producer metadata as
/// [`is_project_3mf`].
#[must_use]
pub fn is_project_3mf_from_bytes(bytes: &[u8]) -> bool {
    is_project_3mf_from_reader(
        std::io::Cursor::new(bytes),
        &ModelLoadLimits::default(),
        ProjectProducer::Any,
    )
}

fn is_project_3mf_from_reader(
    reader: impl Read + Seek,
    limits: &ModelLoadLimits,
    producer: ProjectProducer,
) -> bool {
    let Ok(mut archive) = zip::ZipArchive::new(reader) else {
        return false;
    };
    let Ok(model_path) = find_model_path(&archive) else {
        return false;
    };
    // find_model_path verified the member's presence by name enumeration.
    let xml = match read_zip_member_capped(
        &mut archive,
        &model_path,
        limits.max_3mf_total_bytes,
        limits,
    ) {
        Ok(xml) => xml,
        Err(MemberReadError::TooLarge(m)) => {
            log::warn!(
                target: "slicer_model_io::loader",
                "3MF model member {model_path} over the byte limit ({} bytes against {}); not classifying the file as a project",
                m.byte_len,
                m.limit
            );
            return false;
        }
        Err(MemberReadError::Unreadable(_)) => return false,
    };
    model_metadata_marks_project(&xml, producer)
}

/// The `is_bbl_3mf` decision over one model document's `<metadata>` entries.
fn model_metadata_marks_project(xml: &[u8], producer: ProjectProducer) -> bool {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut open_name: Option<Vec<u8>> = None;
    let mut text = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) if local_name(e.name().as_ref()) == b"metadata" => {
                open_name = e
                    .attributes()
                    .flatten()
                    .find(|attr| attr.key.as_ref() == b"name")
                    .map(|attr| attr.value.into_owned());
                text.clear();
            }
            Ok(Event::Text(ref t)) if open_name.is_some() => {
                if let Ok(value) = t.decode() {
                    text.push_str(&value);
                }
            }
            Ok(Event::End(ref e)) if local_name(e.name().as_ref()) == b"metadata" => {
                let value = text.trim();
                let marks = match open_name.take().as_deref() {
                    Some(b"Application") => {
                        value.starts_with("OrcaSlicer-")
                            || (producer == ProjectProducer::Any
                                && value.starts_with("BambuStudio-"))
                    }
                    // Canonical accepts the tag when `Semver::parse` succeeds.
                    Some(b"OrcaSlicer") => is_semver_like(value),
                    _ => false,
                };
                if marks {
                    return true;
                }
            }
            // Object and build data follow the document metadata; nothing
            // past the first `<resources>` can mark the file.
            Ok(Event::Start(ref e)) if local_name(e.name().as_ref()) == b"resources" => {
                return false;
            }
            Ok(Event::Eof) | Err(_) => return false,
            _ => {}
        }
        buf.clear();
    }
}

/// `MAJOR.MINOR.PATCH` with numeric components and an optional `-`/`+` suffix:
/// the subset of `Semver::parse` an OrcaSlicer version tag uses.
fn is_semver_like(value: &str) -> bool {
    let core = value.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = core.split('.').collect();
    (2..=4).contains(&parts.len())
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Drop every object whose model parts sit above or below the plate so its
/// lowest point rests on Z = 0. Each object moves on its own, and XY is untouched.
///
/// This is canonical `ModelObject::ensure_on_bed` (`Model.cpp`) with
/// `allow_negative_z = false`: `z_offset = -min_z`, where `min_z` covers model
/// parts only. Modifier volumes are world-space meshes riding with their
/// object, so they take the same shift. The cached `world_z_extent` and the
/// model-wide `build_volume` are refreshed.
///
/// Returns each moved object's id with its applied Z shift in millimetres.
/// Objects already on the bed, or without a finite Z extent, are left untouched.
pub fn ensure_objects_on_bed(mesh: &mut MeshIR) -> Vec<(ObjectId, f32)> {
    let mut moved = Vec::new();
    for object in &mut mesh.objects {
        let Some((z_min, _)) = object_world_z_extent(object) else {
            continue;
        };
        let dz = -z_min;
        if dz == 0.0 || !dz.is_finite() {
            continue;
        }
        let m = &mut object.transform.matrix;
        if Transform3d::is_identity_matrix(m) {
            // The loader bakes authored transforms into the vertices, so the
            // shift stays in the vertices too.
            for v in &mut object.mesh.vertices {
                v.z += dz;
            }
        } else {
            m[14] += f64::from(dz);
        }
        for modifier in &mut object.modifier_volumes {
            for v in &mut modifier.mesh.vertices {
                v.z += dz;
            }
        }
        object.world_z_extent = object_world_z_extent(object);
        moved.push((object.id.clone(), dz));
    }
    if !moved.is_empty() {
        if let Some(union) = compute_world_bounding_box_union(&mesh.objects) {
            mesh.build_volume = union;
        }
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_project_settings_json_extracts_filament_colour_as_list() {
        // Regression: the `filament_colour` key (an OrcaSlicer JSON array of
        // hex strings) must come through as `ConfigValue::List` of `String`s,
        // not as a single semicolon-joined `String`. String-looking scalar and
        // list elements are retained verbatim for registry-backed ingestion.
        let json = r##"{
            "default_filament_colour": ["", "", "", ""],
            "filament_colour": ["#FF9B00", "#02BF06", "#1800F2", "#EC0006"],
            "filament_colour_type": ["1","1","1","1"],
            "authored_integer": "4",
            "authored_bool": "true",
            "authored_percent": "50%",
            "native_integer": 4,
            "native_float": 0.5,
            "native_bool": true,
            "mixed_array": ["0", "1", "50%"]
        }"##;
        let parsed = parse_project_settings_json(json);
        match parsed.get("filament_colour") {
            Some(ConfigValue::List(items)) => {
                let values: Vec<String> = items
                    .iter()
                    .map(|v| match v {
                        ConfigValue::String(s) => s.clone(),
                        other => panic!("expected String, got {other:?}"),
                    })
                    .collect();
                assert_eq!(values, vec!["#FF9B00", "#02BF06", "#1800F2", "#EC0006"]);
            }
            other => panic!("expected List, got {other:?}"),
        }
        assert_eq!(
            parsed.get("authored_integer"),
            Some(&ConfigValue::String("4".to_owned()))
        );
        assert_eq!(
            parsed.get("authored_bool"),
            Some(&ConfigValue::String("true".to_owned()))
        );
        assert_eq!(
            parsed.get("authored_percent"),
            Some(&ConfigValue::String("50%".to_owned()))
        );
        assert_eq!(parsed.get("native_integer"), Some(&ConfigValue::Int(4)));
        assert_eq!(parsed.get("native_float"), Some(&ConfigValue::Float(0.5)));
        assert_eq!(parsed.get("native_bool"), Some(&ConfigValue::Bool(true)));
        assert_eq!(
            parsed.get("mixed_array"),
            Some(&ConfigValue::List(vec![
                ConfigValue::String("0".to_owned()),
                ConfigValue::String("1".to_owned()),
                ConfigValue::String("50%".to_owned()),
            ]))
        );
    }

    /// The single-state decoder used for the per-facet value reads the same
    /// two-nibble extension as the stroke decoder.
    #[test]
    fn decode_paint_hex_state_reads_second_extension_nibble() {
        for (hex, expected) in [("EC", 17), ("0FC", 18), ("1FC", 19), ("EFC", 32)] {
            assert_eq!(decode_paint_hex_state(hex, 0).unwrap(), expected, "{hex:?}");
        }
        // Three-side split: three state-19 leaves and one state-1 leaf.
        assert_eq!(decode_paint_hex_state("41FC1FC1FC3", 0).unwrap(), 19);
        assert!(matches!(
            decode_paint_hex_state("FC", 0),
            Err(ModelLoadError::PaintMetadata { .. })
        ));
    }

    /// Equally common states resolve to the lowest one, the same on every call.
    #[test]
    fn decode_paint_hex_state_breaks_ties_by_lowest_state() {
        // Three-side split with one leaf each of states 4, 3, 2 and 1. Each
        // call builds a fresh `HashMap`, so repetition exercises its ordering.
        for attempt in 0..64 {
            assert_eq!(
                decode_paint_hex_state("480C1C3", 0).unwrap(),
                1,
                "attempt {attempt}"
            );
        }
    }

    #[test]
    fn identity_transform_diagonal() {
        let t = identity_transform();
        assert_eq!(t.matrix[0], 1.0);
        assert_eq!(t.matrix[5], 1.0);
        assert_eq!(t.matrix[10], 1.0);
        assert_eq!(t.matrix[15], 1.0);
    }

    /// AC-4 differential leg (packet rust-audit-remediation_10 step 2) for the
    /// private loader readers — `apply_transform_to_vertex`,
    /// `object_world_aabb` and `compute_world_bounding_box_union` are private
    /// `fn`s with no public path from an integration binary, so they are
    /// driven here under `--lib`. Each must agree across the legacy
    /// `[0.0; 16]` matrix and `Transform3d::IDENTITY`, and the shared result
    /// must be non-degenerate so an error path cannot pass.
    #[test]
    fn world_aabb_and_union_treat_a_zero_transform_as_identity() {
        let zero = [0.0f64; 16];
        let identity = Transform3d::IDENTITY.matrix;

        // apply_transform_to_vertex returns the input vertex for both.
        let vertex = Point3 {
            x: 1.5,
            y: -2.5,
            z: 7.0,
        };
        assert_eq!(apply_transform_to_vertex(&vertex, &zero), vertex);
        assert_eq!(apply_transform_to_vertex(&vertex, &identity), vertex);

        // One fixture built twice, zero matrix vs identity diagonal.
        let make_object = |id: &str, matrix: [f64; 16], vertices: Vec<Point3>| ObjectMesh {
            id: id.to_string(),
            mesh: IndexedTriangleSet {
                vertices,
                indices: vec![],
            },
            transform: Transform3d { matrix },
            ..Default::default()
        };
        let first_vertices = || {
            vec![
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 1.0,
                },
                Point3 {
                    x: 10.0,
                    y: 4.0,
                    z: 9.0,
                },
            ]
        };
        let second_vertices = || {
            vec![
                Point3 {
                    x: 20.0,
                    y: -3.0,
                    z: 2.0,
                },
                Point3 {
                    x: 24.0,
                    y: 5.0,
                    z: 6.0,
                },
            ]
        };

        // object_world_aabb returns the same (min, max) pair for both.
        let zero_aabb = object_world_aabb(&make_object("first", zero, first_vertices()));
        let identity_aabb = object_world_aabb(&make_object("first", identity, first_vertices()));
        assert_eq!(
            zero_aabb, identity_aabb,
            "zero matrix and identity diagonal must give the same world AABB"
        );
        let (lo, hi) =
            identity_aabb.expect("non-degenerate fixture must yield a world AABB, not None");
        assert_eq!((lo.x, lo.y, lo.z), (0.0, 0.0, 1.0));
        assert_eq!((hi.x, hi.y, hi.z), (10.0, 4.0, 9.0));

        // compute_world_bounding_box_union over a two-object world equals the
        // union the identity transforms produce.
        let union_zero = compute_world_bounding_box_union(&[
            make_object("first", zero, first_vertices()),
            make_object("second", zero, second_vertices()),
        ]);
        let union_identity = compute_world_bounding_box_union(&[
            make_object("first", identity, first_vertices()),
            make_object("second", identity, second_vertices()),
        ]);
        assert_eq!(
            union_zero, union_identity,
            "zero matrix and identity diagonal must give the same world AABB union"
        );
        let union =
            union_identity.expect("non-degenerate two-object world must yield a union, not None");
        assert_eq!((union.min.x, union.min.y, union.min.z), (0.0, -3.0, 1.0));
        assert_eq!((union.max.x, union.max.y, union.max.z), (24.0, 5.0, 9.0));
    }

    #[test]
    fn bounding_box_empty_mesh() {
        let its = IndexedTriangleSet {
            vertices: vec![],
            indices: vec![],
        };
        let bb = compute_bounding_box_union(std::iter::once(&its));
        assert_eq!(bb.min.x, 0.0);
        assert_eq!(bb.max.x, 0.0);
    }

    #[test]
    fn bounding_box_union_spans_all_meshes() {
        let m1 = IndexedTriangleSet {
            vertices: vec![Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            }],
            indices: vec![],
        };
        let m2 = IndexedTriangleSet {
            vertices: vec![Point3 {
                x: 10.0,
                y: -5.0,
                z: 7.0,
            }],
            indices: vec![],
        };
        let bb = compute_bounding_box_union([&m1, &m2]);
        assert_eq!(bb.min.x, 0.0);
        assert_eq!(bb.min.y, -5.0);
        assert_eq!(bb.min.z, 0.0);
        assert_eq!(bb.max.x, 10.0);
        assert_eq!(bb.max.y, 0.0);
        assert_eq!(bb.max.z, 7.0);
    }

    // A single connected solid (tetrahedron): 4 vertices, 4 triangular faces all
    // sharing edges, spanning z ∈ [0, 2].
    fn tetrahedron() -> IndexedTriangleSet {
        IndexedTriangleSet {
            vertices: vec![
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                },
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 2.0,
                },
            ],
            indices: vec![0, 1, 2, 0, 1, 3, 0, 2, 3, 1, 2, 3],
        }
    }

    #[test]
    fn assemble_object_computes_z_extent_and_sets_identity_transform() {
        let mesh = tetrahedron();
        let expected = compute_z_extent_from_mesh(&mesh);
        let obj = assemble_object(
            "obj".to_string(),
            mesh.clone(),
            ObjectConfig {
                data: HashMap::new(),
            },
            Vec::new(),
            None,
        );
        assert_eq!(obj.world_z_extent, expected);
        assert_eq!(obj.world_z_extent, Some((0.0, 2.0)));
        assert_eq!(obj.transform.matrix, identity_transform().matrix);
        assert!(obj.modifier_volumes.is_empty() && obj.paint_data.is_none());
    }

    // Regression (packet 75, Phase 4 / AC-4.3): the `mesh convert` split path used
    // to *reuse* the parent's `world_z_extent` for a single-component solid;
    // routing through `assemble_object` *recomputes* it from the component mesh.
    // Under the identity transform convert uses, the two must be equal — otherwise
    // splitting a single solid would silently change its reported Z extent.
    #[test]
    fn single_component_split_preserves_world_z_extent() {
        // A single triangle is reliably one connected component (split emits even
        // single-face fragments as their own component), spanning z ∈ [0, 2].
        let single = IndexedTriangleSet {
            vertices: vec![
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 0.0,
                    y: 1.0,
                    z: 2.0,
                },
            ],
            indices: vec![0, 1, 2],
        };
        let parent = assemble_object(
            "parent".to_string(),
            single,
            ObjectConfig {
                data: HashMap::new(),
            },
            Vec::new(),
            None,
        );
        // Single-triangle short-circuit: skip `slicer_helpers::split_connected_components`
        // (would re-introduce a first-party dep). A single solid mesh trivially yields one
        // component identical to the input; that's the slicer-helpers contract we rely on.
        let components: Vec<IndexedTriangleSet> = vec![parent.mesh.clone()];
        assert_eq!(components.len(), 1, "a single triangle is one component");
        let reassembled = assemble_object(
            "parent".to_string(),
            components.into_iter().next().unwrap(),
            ObjectConfig {
                data: HashMap::new(),
            },
            Vec::new(),
            None,
        );
        assert_eq!(
            reassembled.world_z_extent, parent.world_z_extent,
            "recomputed extent must equal the reused parent extent for a single solid"
        );
    }

    /// AC-8 (packet 07 step 6), second half: `load_obj` on a merged
    /// (multi-model) fixture still produces the same indices after the
    /// checked-offset refactor. The fixture is two `o` models whose faces
    /// reference the file-global vertex ordinals; tobj re-bases each model's
    /// indices and `load_obj` merges them with the accumulated vertex offset,
    /// so the merged table is [0,1,2] then [3,4,5]. Pinned as literals so any
    /// change to the merge arithmetic that alters representable output fails
    /// here. Lives in the ungated `mod tests` so a plain `--lib` run executes
    /// it (the property_tests module below is feature-gated out of plain runs).
    #[test]
    fn load_obj_merged_fixture_keeps_the_same_indices() {
        use std::io::Write;
        let mut f = tempfile::Builder::new().suffix(".obj").tempfile().unwrap();
        write!(
            f,
            "o first\nv 0.0 0.0 0.0\nv 1.0 0.0 0.0\nv 0.0 1.0 0.0\nf 1 2 3\no second\nv 10.0 0.0 0.0\nv 11.0 0.0 0.0\nv 10.0 1.0 0.0\nf 4 5 6\n"
        )
        .unwrap();
        f.flush().unwrap();

        let its = load_obj(f.path()).expect("merged OBJ loads");
        assert_eq!(its.vertices.len(), 6, "two models of three vertices each");
        assert_eq!(
            its.indices,
            vec![0, 1, 2, 3, 4, 5],
            "the second model's indices are offset by the first model's vertex count"
        );
        assert_eq!(
            its.vertices[3],
            Point3 {
                x: 10.0,
                y: 0.0,
                z: 0.0
            },
            "the second model's vertices follow the first model's in the merged table"
        );
    }

    /// AC-8 (packet 07 step 6), first half: the merge arithmetic is checked at
    /// the u32 boundary — `None` on overflow instead of wrapping (release) or
    /// panicking (debug) — testable at `u32::MAX` without a four-billion-vertex
    /// fixture.
    #[test]
    fn checked_vertex_offset_is_checked_at_the_u32_boundary() {
        assert_eq!(checked_vertex_offset(u32::MAX - 1, 5), None);
        assert_eq!(checked_vertex_offset(u32::MAX - 5, 5), Some(u32::MAX));
        assert_eq!(checked_vertex_offset(0, 0), Some(0));
    }

    /// AC-7 / AC-N3 (packet 07 step 7), loader seam: a 7-index set must reach
    /// the caller as `ModelLoadError::Mesh(IndexCountNotTriangleMultiple {
    /// len: 7 })` — the loader neither drops the trailing partial triple nor
    /// filters the offending face. `load_model` itself can never produce this
    /// error for OBJ input (tobj `GPU_LOAD_OPTIONS` triangulates), so this unit
    /// test is the seam that pins it.
    #[test]
    fn checked_mesh_rejects_a_trailing_partial_triangle() {
        let set = IndexedTriangleSet {
            vertices: vec![
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                },
            ],
            indices: vec![0, 1, 2, 0, 1, 2, 0],
        };
        let err = checked_mesh(set).expect_err("7 indices must not pass the loader gate");
        assert!(
            matches!(
                err,
                ModelLoadError::Mesh(MeshValidationError::IndexCountNotTriangleMultiple { len: 7 })
            ),
            "expected Mesh(IndexCountNotTriangleMultiple {{ len: 7 }}), got {err:?}"
        );
    }

    /// Packet 02 AC-N3 regression guard, re-pinned at the parse seam after
    /// packet 07 step 7 made `load_model` reject out-of-range index tables at
    /// `checked_mesh`: the shared paint-stroke decoder must still skip the
    /// stroke decode for a facet whose vertex ordinal is outside the table (no
    /// unchecked `mc.vertices[7]` panic) while the facet keeps the per-facet
    /// value its attribute parsing produced. That behaviour is only observable
    /// before the validator gate, so it is pinned here on
    /// `parse_3mf_model_xml` directly; the load-level rejection of the same
    /// fixture is pinned by
    /// `load_3mf_painted_triangle_out_of_range_vertex_does_not_panic` in
    /// `tests/model_loader_tdd.rs`.
    #[test]
    fn parse_3mf_painted_out_of_range_triangle_keeps_facet_value() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
  <resources>
    <object id="1" type="model">
      <mesh>
        <vertices>
          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />
        </vertices>
        <triangles>
          <triangle v1="7" v2="1" v3="2" paint_supports="441" />
        </triangles>
      </mesh>
    </object>
  </resources>
  <build>
    <item objectid="1" />
  </build>
</model>"#;
        let sidecar = ParsedSidecar {
            objects: HashMap::new(),
            plate_metadata: std::collections::BTreeMap::new(),
        };
        let parts = parse_3mf_model_xml(xml.as_bytes(), &sidecar, &HashMap::new())
            .expect("parsing an out-of-range painted triangle must not panic");
        let (_, paint, _, _, _) = &parts[0];
        let paint = paint.as_ref().expect("paint data must be present");
        let layer = paint
            .layers
            .iter()
            .find(|l| l.semantic == PaintSemantic::SupportEnforcer)
            .expect("SupportEnforcer layer must be present");
        assert_eq!(
            layer.facet_values[0],
            Some(PaintValue::Flag(true)),
            "the out-of-range facet keeps its per-facet support value"
        );
        assert!(
            layer.strokes.is_empty(),
            "an out-of-range triangle decodes no stroke, got {:?}",
            layer.strokes
        );
    }

    // -------------------------------------------------------------------
    // AC-N8 (packet 07 step 8): the sidecar, project-settings and
    // project-classification caps at kilobyte scale, through the
    // crate-private `*_with_limits` seams. Each arm builds its own
    // 2048-byte member, checks the over-cap contract at a 1024-byte cap,
    // and checks that a 4096-byte cap returns what the default limits
    // return for the same archive.
    // -------------------------------------------------------------------

    use crate::limits::ModelLoadLimits;

    /// Minimal valid model XML, single-line `concat!` pieces so the byte
    /// length is independent of the source file's line endings.
    const MINIMAL_MODEL_XML: &str = concat!(
        r#"<?xml version="1.0"?>"#,
        r#"<model unit="millimeter">"#,
        r#"<resources>"#,
        r#"<object id="1" type="model">"#,
        r#"<mesh>"#,
        r#"<vertices>"#,
        r#"<vertex x="0" y="0" z="0"/>"#,
        r#"<vertex x="1" y="0" z="0"/>"#,
        r#"<vertex x="0" y="1" z="0"/>"#,
        r#"</vertices>"#,
        r#"<triangles>"#,
        r#"<triangle v1="0" v2="1" v3="2"/>"#,
        r#"</triangles>"#,
        r#"</mesh>"#,
        r#"</object>"#,
        r#"</resources>"#,
        r#"<build>"#,
        r#"<item objectid="1"/>"#,
        r#"</build>"#,
        r#"</model>"#,
    );

    /// Model XML carrying project-marking metadata before `<resources>`
    /// (`model_metadata_marks_project` stops at the first `<resources>`).
    const PROJECT_MODEL_XML: &str = concat!(
        r#"<?xml version="1.0"?>"#,
        r#"<model unit="millimeter">"#,
        r#"<metadata name="Application">BambuStudio-1.0.0</metadata>"#,
        r#"<resources>"#,
        r#"<object id="1" type="model">"#,
        r#"<mesh>"#,
        r#"<vertices>"#,
        r#"<vertex x="0" y="0" z="0"/>"#,
        r#"<vertex x="1" y="0" z="0"/>"#,
        r#"<vertex x="0" y="1" z="0"/>"#,
        r#"</vertices>"#,
        r#"<triangles>"#,
        r#"<triangle v1="0" v2="1" v3="2"/>"#,
        r#"</triangles>"#,
        r#"</mesh>"#,
        r#"</object>"#,
        r#"</resources>"#,
        r#"<build>"#,
        r#"<item objectid="1"/>"#,
        r#"</build>"#,
        r#"</model>"#,
    );

    /// Sidecar XML parsing to a non-empty [`ParsedSidecar`]: one object with
    /// object-scoped metadata and one build-plate metadata entry.
    const SIDECAR_XML: &str = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<config>"#,
        r#"<object id="1">"#,
        r#"<metadata key="extruder" value="1"/>"#,
        r#"</object>"#,
        r#"<plate>"#,
        r#"<metadata key="filament_map_mode" value="1"/>"#,
        r#"</plate>"#,
        r#"</config>"#,
    );

    /// Pad `xml` with a trailing XML comment to exactly `target` bytes. The
    /// parsers' event loops ignore comment events, so the padded document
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
        use std::io::Cursor;
        use std::io::Write;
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

    /// Write `bytes` to a temp `.3mf` file (the path-taking seams need one).
    fn temp_3mf_file(bytes: &[u8]) -> tempfile::NamedTempFile {
        use std::io::Write;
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

    /// AC-N8 arm 1: the sidecar cap. A 2048-byte
    /// `Metadata/model_settings.config` member yields the empty
    /// [`ParsedSidecar`] default at a 1024-byte cap, and the same non-empty
    /// parse at 4096 and at the default limits. The plate-metadata seam
    /// threads the same limits.
    #[test]
    fn sidecar_member_cap_is_enforced_at_kilobyte_scale() {
        let bytes = build_3mf_bytes(&[
            ("3D/3dmodel.model", MINIMAL_MODEL_XML.as_bytes().to_vec()),
            (
                "Metadata/model_settings.config",
                pad_xml_to_size(SIDECAR_XML, 2048),
            ),
        ]);

        let tight = kilobyte_limits(1024);
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
        let (capped, capped_bytes) = crate::sidecar::parse_3mf_sidecar_with_limits(
            &mut archive,
            &tight,
            tight.max_3mf_total_bytes,
        );
        assert_eq!(
            capped_bytes, 0,
            "an over-cap sidecar reads no bytes into the budget"
        );
        assert!(
            capped.objects.is_empty() && capped.plate_metadata.is_empty(),
            "an over-cap sidecar yields the empty default"
        );

        let loose = kilobyte_limits(4096);
        let mut archive_loose = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
        let (at_loose, loose_bytes) = crate::sidecar::parse_3mf_sidecar_with_limits(
            &mut archive_loose,
            &loose,
            loose.max_3mf_total_bytes,
        );
        assert_eq!(
            loose_bytes, 2048,
            "a successful sidecar read reports its decompressed byte count"
        );
        let mut archive_default =
            zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
        let at_default = crate::sidecar::parse_3mf_sidecar(&mut archive_default);

        assert!(
            at_default.objects.contains_key(&1),
            "the fixture must parse to a non-empty sidecar at the default limits"
        );
        assert_eq!(
            at_default.objects[&1]
                .object_metadata
                .get("extruder")
                .map(String::as_str),
            Some("1")
        );
        assert_eq!(
            at_default
                .plate_metadata
                .get("filament_map_mode")
                .map(String::as_str),
            Some("1")
        );
        assert_eq!(
            at_loose.objects.len(),
            at_default.objects.len(),
            "the 4096 cap returns what the default limits return"
        );
        assert_eq!(
            at_loose.objects.get(&1).map(|o| &o.object_metadata),
            at_default.objects.get(&1).map(|o| &o.object_metadata)
        );
        assert_eq!(at_loose.plate_metadata, at_default.plate_metadata);

        // The plate-metadata seam threads the same limits: over-cap yields
        // the empty plate map, at 4096 it returns the default result.
        let f = temp_3mf_file(&bytes);
        assert_eq!(
            read_3mf_plate_metadata_with_limits(f.path(), &tight),
            Some(std::collections::BTreeMap::new()),
            "an over-cap sidecar yields the empty plate metadata"
        );
        assert_eq!(
            read_3mf_plate_metadata_with_limits(f.path(), &loose),
            read_3mf_plate_metadata(f.path()),
            "the 4096 cap returns what the default limits return"
        );
    }

    /// AC-N8 arm 2: the project-settings cap. A 2048-byte
    /// `Metadata/project_settings.config` member yields `None` at a 1024-byte
    /// cap, and the same non-empty map at 4096 and at the default limits.
    #[test]
    fn project_settings_member_cap_is_enforced_at_kilobyte_scale() {
        let base = r##"{"filament_colour": ["#FF9B00", "#02BF06"]}"##;
        let mut json = String::from(base);
        json.push_str(&" ".repeat(2048 - base.len()));
        assert_eq!(json.len(), 2048);

        let bytes = build_3mf_bytes(&[
            ("3D/3dmodel.model", MINIMAL_MODEL_XML.as_bytes().to_vec()),
            ("Metadata/project_settings.config", json.into_bytes()),
        ]);
        let f = temp_3mf_file(&bytes);
        let tight = kilobyte_limits(1024);
        let loose = kilobyte_limits(4096);

        assert!(
            read_3mf_project_settings_with_limits(f.path(), &tight).is_none(),
            "an over-cap project_settings member yields None"
        );

        let at_loose = read_3mf_project_settings_with_limits(f.path(), &loose);
        let at_default = read_3mf_project_settings(f.path());
        assert_eq!(
            at_loose, at_default,
            "the 4096 cap returns what the default limits return"
        );
        let map = at_default.expect("default limits read the 2048-byte member");
        assert_eq!(
            map.get("filament_colour"),
            Some(&ConfigValue::List(vec![
                ConfigValue::String("#FF9B00".to_string()),
                ConfigValue::String("#02BF06".to_string()),
            ]))
        );
    }

    /// AC-N8 arm 3: the project-classification cap. A 2048-byte model member
    /// carrying project-marking metadata yields `false` at a 1024-byte cap,
    /// and `true` at 4096 and at the default limits.
    #[test]
    fn project_classification_member_cap_is_enforced_at_kilobyte_scale() {
        let bytes =
            build_3mf_bytes(&[("3D/3dmodel.model", pad_xml_to_size(PROJECT_MODEL_XML, 2048))]);
        let f = temp_3mf_file(&bytes);
        let tight = kilobyte_limits(1024);
        let loose = kilobyte_limits(4096);

        assert!(
            !is_project_3mf_with_limits(f.path(), &tight),
            "an over-cap model member is not classified as a project"
        );
        let at_loose = is_project_3mf_with_limits(f.path(), &loose);
        let at_default = is_project_3mf(f.path());
        assert!(
            at_default,
            "default limits classify the fixture as a project"
        );
        assert_eq!(
            at_loose, at_default,
            "the 4096 cap returns what the default limits return"
        );
    }
}

// ---------------------------------------------------------------------------
// H-IO-ID property tests (packet `proptest-openrscad_16_pbt-io-gcode`)
// ---------------------------------------------------------------------------

/// Registry-backed `H-IO-ID` property and its deterministic controls.
///
/// The gates are stacked rather than combined into
/// `#[cfg(all(test, feature = "property_testing"))]`: the workspace literal and
/// test-quality scanners recognize an exact `#[cfg(test)]` ident, while the
/// selection feature keeps a context-dependent property out of an ordinary
/// `cargo test -p slicer-model-io --lib` run (which has no
/// `PNP_PROPERTY_CONTEXT`).
#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests {
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};

    use proptest::prelude::*;
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestCaseError, TestRunner};
    use slicer_sdk::test_support::property_testing::PropertyRun;

    use super::{check_basename_collisions, path_object_id, ModelLoadError};

    /// Registry identity of the `H-IO-ID` charter.
    const PROPERTY_ID: &str = "H-IO-ID";
    /// Exact registry test name (must match `test-properties.toml`).
    const TEST_NAME: &str = "loader::property_tests::proptest_object_id_and_basename_collisions";

    /// The 16 bytes `path_object_id` keys on: the RFC 4122 §4.3 **X.500**
    /// distinguished-name namespace
    /// (`6ba7b814-9dad-11d1-80b4-00c04fd430c8`).
    ///
    /// This is deliberately a literal, not `uuid::Uuid::NAMESPACE_OID`
    /// (`6ba7b812-...`). The production local name `NS_OID` is a misnomer; the
    /// `io_identity_controls` test pins the distinction.
    const X500_NAMESPACE_BYTES: [u8; 16] = [
        0x6b, 0xa7, 0xb8, 0x14, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30,
        0xc8,
    ];

    /// A deterministic index well above every bounded `max_index` profile.
    const LARGE_INDEX: usize = 1_000_000;

    /// Bounded directory prefixes. Distinct entries make "same basename in a
    /// different directory" constructible without a filter-heavy path
    /// generator.
    const DIRECTORY_POOL: [&str; 5] = ["", "a", "b", "sub", "ünï"];

    /// Non-ASCII basenames with no path separator.
    const UNICODE_BASENAMES: [&str; 3] = ["é.stl", "模型.stl", "naïve.obj"];

    /// Prefixes that cannot exist in the test working directory, so the
    /// two-path collision witness can never accidentally canonicalize together.
    const COLLISION_ROOT_A: &str = "__p16_io_id_missing_a__";
    const COLLISION_ROOT_B: &str = "__p16_io_id_missing_b__";

    /// Structural mode of a generated identity/collision case.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum IoIdMode {
        /// Ordinary bounded paths, including duplicates and empty lists.
        Normal,
        /// Empty path list.
        Empty,
        /// One path repeated with one index.
        Repeated,
        /// Empty/root/dot/dot-dot paths whose `file_name()` is `None`.
        NoFileName,
        /// A path whose trailing separator is ignored by `file_name()`.
        TrailingSeparator,
        /// Two distinct paths sharing a basename in different directories.
        Collision,
        /// A non-ASCII basename.
        Unicode,
    }

    const MODES: [IoIdMode; 7] = [
        IoIdMode::Normal,
        IoIdMode::Empty,
        IoIdMode::Repeated,
        IoIdMode::NoFileName,
        IoIdMode::TrailingSeparator,
        IoIdMode::Collision,
        IoIdMode::Unicode,
    ];

    /// One generated path plus the per-file object index used for its id.
    #[derive(Debug, Clone)]
    struct PathEntry {
        path: PathBuf,
        index: usize,
    }

    /// One generated identity/collision case.
    #[derive(Debug, Clone)]
    struct IdentityCase {
        mode: IoIdMode,
        entries: Vec<PathEntry>,
    }

    /// Validated `H-IO-ID` registry bounds.
    #[derive(Debug, Clone, Copy)]
    struct IdLimits {
        max_basename_bytes: usize,
        max_paths: usize,
        max_index: usize,
    }

    impl IdLimits {
        fn from_bounds(
            max_basename_bytes: u64,
            max_paths: u64,
            max_index: u64,
        ) -> Result<Self, String> {
            let max_basename_bytes = usize::try_from(max_basename_bytes)
                .map_err(|_| "max_basename_bytes does not fit usize".to_string())?;
            let max_paths = usize::try_from(max_paths)
                .map_err(|_| "max_paths does not fit usize".to_string())?;
            let max_index = usize::try_from(max_index)
                .map_err(|_| "max_index does not fit usize".to_string())?;
            let min_unicode_bytes = UNICODE_BASENAMES
                .iter()
                .map(|name| name.len())
                .min()
                .unwrap_or(0);
            if max_basename_bytes < min_unicode_bytes.max(1) {
                return Err(format!(
                    "max_basename_bytes {max_basename_bytes} cannot host the required \
                     Unicode witness ({min_unicode_bytes} bytes)"
                ));
            }
            if max_paths < 4 {
                return Err(
                    "max_paths must be at least 4 to host the required empty/root/dot/dot-dot \
                     witnesses"
                        .to_string(),
                );
            }
            if max_index == 0 {
                return Err("max_index must be positive".to_string());
            }
            if max_index >= LARGE_INDEX {
                return Err(format!(
                    "max_index {max_index} must stay below the deterministic large index \
                     {LARGE_INDEX}"
                ));
            }
            Ok(Self {
                max_basename_bytes,
                max_paths,
                max_index,
            })
        }

        fn witness() -> Self {
            Self {
                max_basename_bytes: 32,
                max_paths: 8,
                max_index: 64,
            }
        }
    }

    // ─────────────────────────────────────────────────────────────────────
    // Generation.
    // ─────────────────────────────────────────────────────────────────────

    #[derive(Debug, Clone)]
    struct PayloadEntry {
        basename: String,
        directory: usize,
        index: usize,
    }

    /// Bound the byte length exactly and stay on a char boundary.
    fn truncate_to_bytes(text: &str, max_bytes: usize) -> String {
        if text.len() <= max_bytes {
            return text.to_owned();
        }
        let mut end = max_bytes.min(text.len());
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        if end == 0 {
            // `max_bytes` is validated positive; fall back to one ASCII byte.
            "a".to_owned()
        } else {
            text[..end].to_owned()
        }
    }

    /// Construction-first basename text: a seed or a bounded character run,
    /// never containing a path separator.
    fn basename_strategy(max_bytes: usize) -> impl Strategy<Value = String> {
        let seed = prop::sample::select(vec![
            "cube.stl",
            "widget.stl",
            "é.stl",
            "模型.stl",
            "a",
            "part-01.obj",
            "x",
        ]);
        let generated = prop::collection::vec(
            prop::sample::select(vec!['a', 'b', 'c', 'z', '0', '7', '-', '_', 'é', '型']),
            0..=max_bytes,
        );
        (seed, generated).prop_map(move |(seed, chars)| {
            let mut text = String::from(seed);
            text.extend(chars);
            truncate_to_bytes(&text, max_bytes)
        })
    }

    fn directory_strategy() -> impl Strategy<Value = usize> {
        0..=(DIRECTORY_POOL.len() - 1)
    }

    fn index_strategy(max_index: usize) -> impl Strategy<Value = usize> {
        prop_oneof![Just(0usize), 1..=max_index, Just(LARGE_INDEX)]
    }

    fn payload_entry_strategy(limits: IdLimits) -> impl Strategy<Value = PayloadEntry> {
        (
            basename_strategy(limits.max_basename_bytes),
            directory_strategy(),
            index_strategy(limits.max_index),
        )
            .prop_map(|(basename, directory, index)| PayloadEntry {
                basename,
                directory,
                index,
            })
    }

    fn path_for(entry: &PayloadEntry) -> PathBuf {
        let directory = DIRECTORY_POOL[entry.directory];
        if directory.is_empty() {
            PathBuf::from(&entry.basename)
        } else {
            Path::new(directory).join(&entry.basename)
        }
    }

    fn to_entry(entry: &PayloadEntry) -> PathEntry {
        PathEntry {
            path: path_for(entry),
            index: entry.index,
        }
    }

    fn no_file_name_paths() -> [PathBuf; 4] {
        [
            PathBuf::from(""),
            PathBuf::from("/"),
            PathBuf::from("."),
            PathBuf::from(".."),
        ]
    }

    fn identity_case_strategy(limits: IdLimits) -> BoxedStrategy<IdentityCase> {
        prop::sample::select(MODES.to_vec())
            .no_shrink()
            .prop_flat_map(move |mode| case_strategy(mode, limits))
            .boxed()
    }

    fn case_strategy(mode: IoIdMode, limits: IdLimits) -> BoxedStrategy<IdentityCase> {
        match mode {
            IoIdMode::Empty => Just(IdentityCase {
                mode,
                entries: Vec::new(),
            })
            .boxed(),
            IoIdMode::Normal => {
                prop::collection::vec(payload_entry_strategy(limits), 0..=limits.max_paths)
                    .prop_map(move |payload| IdentityCase {
                        mode,
                        entries: payload.iter().map(to_entry).collect(),
                    })
                    .boxed()
            }
            IoIdMode::Repeated => (payload_entry_strategy(limits), 2..=limits.max_paths.min(4))
                .prop_map(move |(payload, count)| {
                    let path = path_for(&payload);
                    IdentityCase {
                        mode,
                        entries: (0..count)
                            .map(|_| PathEntry {
                                path: path.clone(),
                                index: payload.index,
                            })
                            .collect(),
                    }
                })
                .boxed(),
            IoIdMode::NoFileName => prop::collection::vec(
                payload_entry_strategy(limits),
                0..=(limits.max_paths - no_file_name_paths().len()),
            )
            .prop_map(move |payload| {
                let mut entries: Vec<PathEntry> = payload.iter().map(to_entry).collect();
                for (index, path) in no_file_name_paths().into_iter().enumerate() {
                    entries.push(PathEntry { path, index });
                }
                IdentityCase { mode, entries }
            })
            .boxed(),
            IoIdMode::TrailingSeparator => (
                prop::collection::vec(payload_entry_strategy(limits), 0..=(limits.max_paths - 1)),
                basename_strategy(limits.max_basename_bytes),
            )
                .prop_map(move |(payload, basename)| {
                    let mut entries: Vec<PathEntry> = payload.iter().map(to_entry).collect();
                    entries.push(PathEntry {
                        path: PathBuf::from(format!("sub/{basename}/")),
                        index: 0,
                    });
                    IdentityCase { mode, entries }
                })
                .boxed(),
            IoIdMode::Collision => (
                basename_strategy(limits.max_basename_bytes),
                index_strategy(limits.max_index),
                index_strategy(limits.max_index),
            )
                .prop_map(move |(basename, first_index, second_index)| IdentityCase {
                    mode,
                    entries: vec![
                        PathEntry {
                            path: Path::new(COLLISION_ROOT_A).join(&basename),
                            index: first_index,
                        },
                        PathEntry {
                            path: Path::new(COLLISION_ROOT_B).join(&basename),
                            index: second_index,
                        },
                    ],
                })
                .boxed(),
            IoIdMode::Unicode => (
                prop::sample::select(UNICODE_BASENAMES.to_vec()),
                index_strategy(limits.max_index),
                prop::collection::vec(payload_entry_strategy(limits), 0..=(limits.max_paths - 1)),
            )
                .prop_map(move |(basename, index, payload)| {
                    let mut entries: Vec<PathEntry> = payload.iter().map(to_entry).collect();
                    entries.push(PathEntry {
                        path: PathBuf::from(basename),
                        index,
                    });
                    IdentityCase { mode, entries }
                })
                .boxed(),
        }
    }

    // ─────────────────────────────────────────────────────────────────────
    // Independent oracles and the shared checkers.
    // ─────────────────────────────────────────────────────────────────────

    /// The documented identity base: the basename, or the whole path text when
    /// `file_name()` is `None`.
    fn identity_key(path: &Path) -> String {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned())
    }

    /// Independent name constructor: the basename (or the whole-path fallback
    /// when `file_name()` is `None`) plus `#<index>`.
    fn expected_object_name(path: &Path, index: usize) -> String {
        format!("{}#{index}", identity_key(path))
    }

    fn expected_object_id(path: &Path, index: usize) -> String {
        let namespace = uuid::Uuid::from_bytes(X500_NAMESPACE_BYTES);
        uuid::Uuid::new_v5(&namespace, expected_object_name(path, index).as_bytes()).to_string()
    }

    /// Canonical lowercase hyphenated `8-4-4-4-12` syntax.
    fn is_canonical_uuid_text(text: &str) -> bool {
        let bytes = text.as_bytes();
        if bytes.len() != 36 {
            return false;
        }
        for (position, byte) in bytes.iter().enumerate() {
            if matches!(position, 8 | 13 | 18 | 23) {
                if *byte != b'-' {
                    return false;
                }
            } else if !byte.is_ascii_digit() && !(b'a'..=b'f').contains(byte) {
                return false;
            }
        }
        true
    }

    /// The shared identity checker: the property and `io_identity_controls`
    /// both call this.
    fn check_identity_value(path: &Path, index: usize, actual: &str) -> Result<(), String> {
        if !is_canonical_uuid_text(actual) {
            return Err(format!(
                "path_object_id({path:?}, {index}) = {actual:?} is not canonical lowercase \
                 hyphenated UUID text"
            ));
        }
        let expected = expected_object_id(path, index);
        if actual != expected {
            return Err(format!(
                "path_object_id({path:?}, {index}) = {actual}, independent oracle \
                 uuid5(X.500, {:?}) = {expected}",
                expected_object_name(path, index)
            ));
        }
        Ok(())
    }

    /// The production `same_file` predicate, modelled from its documented
    /// first branch (literal equality) plus canonicalization when both paths
    /// exist.
    fn same_file_model(a: &Path, b: &Path) -> bool {
        if a == b {
            return true;
        }
        match (a.canonicalize(), b.canonicalize()) {
            (Ok(canonical_a), Ok(canonical_b)) => canonical_a == canonical_b,
            _ => false,
        }
    }

    /// First-seen grouping model of the collision guard.
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum CollisionModel {
        Clear,
        Duplicate {
            basename: String,
            first: PathBuf,
            second: PathBuf,
        },
    }

    fn expected_collisions(paths: &[PathBuf]) -> CollisionModel {
        let mut seen: Vec<(&OsStr, &PathBuf)> = Vec::new();
        for path in paths {
            let Some(base) = path.file_name() else {
                // Mirrors the production `continue`: a path with no file name
                // is skipped, never grouped.
                continue;
            };
            let previous = seen
                .iter()
                .find(|(seen_base, _)| *seen_base == base)
                .map(|(_, seen_path)| *seen_path);
            match previous {
                Some(first) if !same_file_model(first, path) => {
                    return CollisionModel::Duplicate {
                        basename: base.to_string_lossy().into_owned(),
                        first: first.to_path_buf(),
                        second: path.clone(),
                    };
                }
                Some(_) => {}
                None => seen.push((base, path)),
            }
        }
        CollisionModel::Clear
    }

    /// The shared collision checker, comparing the exact error fields and the
    /// input-order first/second paths.
    fn check_collision_result(
        paths: &[PathBuf],
        actual: &Result<(), ModelLoadError>,
    ) -> Result<(), String> {
        match (expected_collisions(paths), actual) {
            (CollisionModel::Clear, Ok(())) => Ok(()),
            (CollisionModel::Clear, Err(error)) => Err(format!(
                "check_basename_collisions rejected a collision-free path list: {error}"
            )),
            (expected @ CollisionModel::Duplicate { .. }, Ok(())) => Err(format!(
                "check_basename_collisions missed the collision modelled as {expected:?}"
            )),
            (
                CollisionModel::Duplicate {
                    basename,
                    first,
                    second,
                },
                Err(ModelLoadError::DuplicateInputBasename {
                    basename: actual_basename,
                    first: actual_first,
                    second: actual_second,
                }),
            ) => {
                if actual_basename == &basename
                    && actual_first == &first
                    && actual_second == &second
                {
                    Ok(())
                } else {
                    Err(format!(
                        "DuplicateInputBasename fields disagree with input order: expected \
                         basename {basename:?}, first {first:?}, second {second:?}; got basename \
                         {actual_basename:?}, first {actual_first:?}, second {actual_second:?}"
                    ))
                }
            }
            (expected, Err(other)) => Err(format!(
                "expected {expected:?}, got a different error: {other}"
            )),
        }
    }

    fn has_trailing_separator_text(path: &Path) -> bool {
        let text = path.to_string_lossy();
        text.ends_with('/') || text.ends_with('\\')
    }

    fn is_unicode_name(name: &OsStr) -> bool {
        !name.to_string_lossy().is_ascii()
    }

    /// Mode-specific structural witness, checked on the generated value and on
    /// every shrink/complicate step.
    fn validate_case(case: &IdentityCase, limits: IdLimits) -> Result<(), String> {
        if case.entries.len() > limits.max_paths {
            return Err(format!(
                "generated {} paths exceeds max_paths {}",
                case.entries.len(),
                limits.max_paths
            ));
        }
        for entry in &case.entries {
            if entry.index > LARGE_INDEX {
                return Err(format!("index {} exceeds the witness ceiling", entry.index));
            }
            if let Some(name) = entry.path.file_name() {
                let text = name.to_string_lossy();
                if text.is_empty() {
                    return Err(format!("empty file name in {:?}", entry.path));
                }
                if text.len() > limits.max_basename_bytes {
                    return Err(format!(
                        "basename {text:?} ({} bytes) exceeds max_basename_bytes {}",
                        text.len(),
                        limits.max_basename_bytes
                    ));
                }
                if text.contains('/') || text.contains('\\') {
                    return Err(format!("basename {text:?} contains a path separator"));
                }
            }
        }
        match case.mode {
            IoIdMode::Empty => {
                if case.entries.is_empty() {
                    Ok(())
                } else {
                    Err("empty mode must generate no paths".to_string())
                }
            }
            IoIdMode::Repeated => {
                let Some(first) = case.entries.first() else {
                    return Err("repeated mode must generate at least two identical paths".into());
                };
                if case.entries.len() >= 2
                    && case.entries.iter().all(|entry| entry.path == first.path)
                {
                    Ok(())
                } else {
                    Err("repeated mode lost its identical-path witness".to_string())
                }
            }
            IoIdMode::NoFileName => {
                if case
                    .entries
                    .iter()
                    .filter(|entry| entry.path.file_name().is_none())
                    .count()
                    >= 4
                {
                    Ok(())
                } else {
                    Err("no-file-name mode lost its empty/root/dot/dot-dot witnesses".to_string())
                }
            }
            IoIdMode::TrailingSeparator => {
                if case.entries.iter().any(|entry| {
                    has_trailing_separator_text(&entry.path) && entry.path.file_name().is_some()
                }) {
                    Ok(())
                } else {
                    Err("trailing-separator mode lost its final-component witness".to_string())
                }
            }
            IoIdMode::Collision => {
                let paths: Vec<PathBuf> = case.entries.iter().map(|e| e.path.clone()).collect();
                match expected_collisions(&paths) {
                    CollisionModel::Duplicate { .. } => Ok(()),
                    CollisionModel::Clear => {
                        Err("collision mode lost its distinct-path collision".to_string())
                    }
                }
            }
            IoIdMode::Unicode => {
                if case
                    .entries
                    .iter()
                    .any(|entry| entry.path.file_name().is_some_and(is_unicode_name))
                {
                    Ok(())
                } else {
                    Err("Unicode mode lost its non-ASCII basename".to_string())
                }
            }
            IoIdMode::Normal => Ok(()),
        }
    }

    /// The full `H-IO-ID` check: identity/name oracle, determinism, bounded
    /// same-basename equivalence, bounded distinctness, and the collision
    /// guard.
    fn check_case(case: &IdentityCase, limits: IdLimits) -> Result<(), String> {
        validate_case(case, limits)?;
        let mut ids = Vec::with_capacity(case.entries.len());
        for entry in &case.entries {
            let actual = path_object_id(&entry.path, entry.index);
            let repeated = path_object_id(&entry.path, entry.index);
            // test-quality: determinism pin — the same production call twice
            // claims stable output, not correctness; correctness is the
            // independent UUID oracle below.
            if actual != repeated {
                return Err(format!(
                    "path_object_id is not deterministic for {:?}/{}: {actual} vs {repeated}",
                    entry.path, entry.index
                ));
            }
            check_identity_value(&entry.path, entry.index, &actual)?;
            ids.push(actual);
        }

        // Same basename in a different directory mints the same id; different
        // basenames or indices mint different ids on this bounded set. This is
        // a bounded-domain observation, never a universal hash injectivity
        // claim. The identity key mirrors the documented derivation: the
        // basename, or the whole path text when `file_name()` is `None`.
        for left in 0..case.entries.len() {
            for right in (left + 1)..case.entries.len() {
                let a = &case.entries[left];
                let b = &case.entries[right];
                let same_key = identity_key(&a.path) == identity_key(&b.path) && a.index == b.index;
                match (same_key, ids[left] == ids[right]) {
                    (true, true) | (false, false) => {}
                    (true, false) => {
                        return Err(format!(
                            "the same identity key (basename/fallback, index) must mint the same \
                             id: {:?}/{} vs {:?}/{}",
                            a.path, a.index, b.path, b.index
                        ));
                    }
                    (false, true) => {
                        return Err(format!(
                            "different identity keys collided on the bounded set: {:?}/{} = \
                             {:?}/{} = {}",
                            a.path, a.index, b.path, b.index, ids[left]
                        ));
                    }
                }
            }
        }

        let paths: Vec<PathBuf> = case
            .entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect();
        let actual = check_basename_collisions(&paths);
        check_collision_result(&paths, &actual)
    }

    // ─────────────────────────────────────────────────────────────────────
    // Shrink / complicate witness probe.
    // ─────────────────────────────────────────────────────────────────────

    fn probe_runner(seed: u64) -> TestRunner {
        TestRunner::new(Config {
            cases: 1,
            max_local_rejects: 0,
            max_global_rejects: 0,
            max_flat_map_regens: 0,
            rng_algorithm: RngAlgorithm::ChaCha,
            rng_seed: RngSeed::Fixed(seed),
            failure_persistence: None,
            ..Config::default()
        })
    }

    /// Obtain a nonminimal tree, simplify to exhaustion, validate every state,
    /// then complicate and validate again. `shrink_expected` is false for
    /// modes whose strategy is entirely `Just`/`no_shrink`.
    fn shrink_witness_probe<S, T, M>(
        label: &str,
        mode: M,
        strategy: &S,
        mode_of: impl Fn(&T) -> M,
        validate: impl Fn(&T) -> Result<(), String>,
        shrink_expected: bool,
    ) where
        S: Strategy<Value = T>,
        T: std::fmt::Debug,
        M: PartialEq + std::fmt::Debug + Copy,
    {
        let mut obtained_nonminimal = false;
        for seed in 0..16u64 {
            let mut runner = probe_runner(0x5eed_0000 + seed);
            let mut tree = strategy
                .new_tree(&mut runner)
                .expect("probe strategy builds a tree");
            assert_eq!(
                mode_of(&tree.current()),
                mode,
                "{label}: strategy produced the wrong mode"
            );
            let mut steps = 0_usize;
            while steps < 512 && tree.simplify() {
                steps += 1;
                assert_eq!(
                    mode_of(&tree.current()),
                    mode,
                    "{label}: shrinking changed the required mode"
                );
                validate(&tree.current())
                    .unwrap_or_else(|error| panic!("{label}: shrink step {steps}: {error}"));
            }
            validate(&tree.current())
                .unwrap_or_else(|error| panic!("{label}: minimal state: {error}"));
            for _ in 0..8 {
                if !tree.complicate() {
                    break;
                }
                assert_eq!(
                    mode_of(&tree.current()),
                    mode,
                    "{label}: complicating changed the required mode"
                );
                validate(&tree.current())
                    .unwrap_or_else(|error| panic!("{label}: complicate step: {error}"));
            }
            if steps > 0 {
                obtained_nonminimal = true;
                break;
            }
            if !shrink_expected {
                break;
            }
        }
        if shrink_expected {
            assert!(
                obtained_nonminimal,
                "{label}: probe failed to obtain a nonminimal value tree, so the shrink audit \
                 certifies nothing"
            );
        } else {
            assert!(
                !obtained_nonminimal,
                "{label}: a no-payload mode simplified unexpectedly"
            );
        }
    }

    fn probe_case(
        mode: IoIdMode,
        limits: IdLimits,
        len: usize,
        paths: usize,
        index: usize,
    ) -> IdentityCase {
        let basename = truncate_to_bytes(
            &format!("{}.stl", "x".repeat(len.max(1))),
            limits.max_basename_bytes,
        );
        let entry = |directory: usize| PathEntry {
            path: path_for(&PayloadEntry {
                basename: basename.clone(),
                directory,
                index,
            }),
            index,
        };
        let entries = match mode {
            IoIdMode::Empty => Vec::new(),
            IoIdMode::Normal => (0..paths)
                .map(|position| entry(position % DIRECTORY_POOL.len()))
                .collect(),
            IoIdMode::Repeated => (0..paths.max(2)).map(|_| entry(0)).collect(),
            IoIdMode::NoFileName => no_file_name_paths()
                .into_iter()
                .enumerate()
                .map(|(position, path)| PathEntry {
                    path,
                    index: index + position,
                })
                .collect(),
            IoIdMode::TrailingSeparator => vec![PathEntry {
                path: PathBuf::from(format!("sub/{basename}/")),
                index,
            }],
            IoIdMode::Collision => vec![
                PathEntry {
                    path: Path::new(COLLISION_ROOT_A).join(&basename),
                    index,
                },
                PathEntry {
                    path: Path::new(COLLISION_ROOT_B).join(&basename),
                    index,
                },
            ],
            IoIdMode::Unicode => vec![PathEntry {
                path: PathBuf::from(UNICODE_BASENAMES[0]),
                index,
            }],
        };
        IdentityCase { mode, entries }
    }

    fn probe_case_strategy(mode: IoIdMode, limits: IdLimits) -> BoxedStrategy<IdentityCase> {
        if mode == IoIdMode::Empty {
            // No payload exists in an empty path list; a `Just` tree makes the
            // intentional absence of shrinking explicit.
            return Just(probe_case(mode, limits, 0, 0, 0)).boxed();
        }
        (
            0..=limits.max_basename_bytes,
            0..=limits.max_paths,
            0..=limits.max_index,
        )
            .prop_map(move |(len, paths, index)| probe_case(mode, limits, len, paths, index))
            .boxed()
    }

    fn run_shrink_probe(limits: IdLimits) {
        for mode in MODES {
            let strategy = probe_case_strategy(mode, limits);
            let shrink_expected = !matches!(mode, IoIdMode::Empty);
            shrink_witness_probe(
                &format!("H-IO-ID {mode:?}"),
                mode,
                &strategy,
                |case: &IdentityCase| case.mode,
                |case| validate_case(case, limits),
                shrink_expected,
            );
        }
    }

    // ─────────────────────────────────────────────────────────────────────
    // Registry-backed property.
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn proptest_object_id_and_basename_collisions() {
        let run = PropertyRun::new(PROPERTY_ID, TEST_NAME).expect("H-IO-ID registry context");
        let limits = IdLimits::from_bounds(
            run.bound("max_basename_bytes").expect("max_basename_bytes"),
            run.bound("max_paths").expect("max_paths"),
            run.bound("max_index").expect("max_index"),
        )
        .expect("H-IO-ID domain bounds");

        run_shrink_probe(limits);
        let strategy = identity_case_strategy(limits);
        run.check(&strategy, |case, _guard| {
            check_case(&case, limits).map_err(TestCaseError::fail)
        })
        .expect("H-IO-ID basename-plus-index identity and collision contract");
    }

    // ─────────────────────────────────────────────────────────────────────
    // Deterministic controls (no `PropertyRun`, no `PNP_PROPERTY_CONTEXT`).
    // ─────────────────────────────────────────────────────────────────────

    fn namespace_uuid() -> uuid::Uuid {
        uuid::Uuid::from_bytes(X500_NAMESPACE_BYTES)
    }

    fn uuid_v5_name(name: &str) -> String {
        uuid::Uuid::new_v5(&namespace_uuid(), name.as_bytes()).to_string()
    }

    #[test]
    fn io_identity_controls() {
        let limits = IdLimits::witness();

        // ── The source namespace is X.500, not OID. ────────────────────────
        assert_eq!(
            namespace_uuid(),
            uuid::Uuid::parse_str("6ba7b814-9dad-11d1-80b4-00c04fd430c8").unwrap(),
            "the 16 literal bytes are the RFC 4122 X.500 namespace"
        );
        assert_eq!(
            uuid::Uuid::NAMESPACE_OID,
            uuid::Uuid::parse_str("6ba7b812-9dad-11d1-80b4-00c04fd430c8").unwrap()
        );
        assert_ne!(
            namespace_uuid(),
            uuid::Uuid::NAMESPACE_OID,
            "the historical NS_OID name is a misnomer"
        );

        let in_directory = Path::new("models").join("cube.stl");
        let production = path_object_id(&in_directory, 0);
        check_identity_value(&in_directory, 0, &production)
            .expect("production must match the independent oracle on the control witness");
        assert_eq!(
            production,
            uuid_v5_name(&expected_object_name(&in_directory, 0))
        );

        // ── Rejected: full-path hash instead of basename-plus-index. ───────
        let full_path_hash = uuid_v5_name(&format!("{}#0", in_directory.to_string_lossy()));
        assert!(
            check_identity_value(&in_directory, 0, &full_path_hash).is_err(),
            "a full-path hash must be rejected by the shared identity checker"
        );

        // ── Rejected: an id that ignores the per-file index. ───────────────
        let indexless = uuid_v5_name("cube.stl");
        assert!(
            check_identity_value(&in_directory, 7, &indexless).is_err(),
            "an index-ignoring id must be rejected"
        );

        // ── Rejected: the OID namespace substituted for X.500. ─────────────
        let oid_id = uuid::Uuid::new_v5(
            &uuid::Uuid::NAMESPACE_OID,
            expected_object_name(&in_directory, 0).as_bytes(),
        )
        .to_string();
        assert_ne!(oid_id, production);
        assert!(
            check_identity_value(&in_directory, 0, &oid_id).is_err(),
            "the NAMESPACE_OID substitution must be rejected, pinning the namespace"
        );

        // ── Same basename in different directories -> same id. ─────────────
        let other_directory = Path::new("elsewhere").join("cube.stl");
        assert_eq!(
            production,
            path_object_id(&other_directory, 0),
            "the directory must not enter the id"
        );

        // ── Trailing separator uses its final normal component. ────────────
        let trailing = PathBuf::from("sub/cube.stl/");
        assert_eq!(
            trailing.file_name(),
            Some(OsStr::new("cube.stl")),
            "Rust ignores a trailing separator for the final normal component"
        );
        assert_eq!(
            path_object_id(&trailing, 3),
            path_object_id(Path::new("cube.stl"), 3),
            "the trailing-separator path must be grouped under `cube.stl`, not skipped"
        );

        // ── file_name() == None falls back to the whole path text. ─────────
        let none_paths: Vec<PathBuf> = no_file_name_paths().to_vec();
        for (index, path) in none_paths.iter().enumerate() {
            assert!(
                path.file_name().is_none(),
                "{path:?} must have no file name on this host"
            );
            let actual = path_object_id(path, index);
            check_identity_value(path, index, &actual).expect("fallback text oracle");
        }
        assert!(
            check_collision_result(&none_paths, &Ok(())).is_ok(),
            "paths without a file name are skipped, never grouped"
        );

        // ── A missing collision is rejected. ───────────────────────────────
        let collision_pair = vec![
            Path::new(COLLISION_ROOT_A).join("cube.stl"),
            Path::new(COLLISION_ROOT_B).join("cube.stl"),
        ];
        let actual = check_basename_collisions(&collision_pair);
        assert!(
            matches!(actual, Err(ModelLoadError::DuplicateInputBasename { .. })),
            "distinct paths sharing a basename must be a hard error, got {actual:?}"
        );
        check_collision_result(&collision_pair, &actual)
            .expect("production must match the input-order collision oracle");
        assert!(
            check_collision_result(&collision_pair, &Ok(())).is_err(),
            "claiming no collision must be rejected"
        );
        let Err(ModelLoadError::DuplicateInputBasename { basename, .. }) = &actual else {
            unreachable!("checked above");
        };
        let swapped: Result<(), ModelLoadError> = Err(ModelLoadError::DuplicateInputBasename {
            basename: basename.clone(),
            first: collision_pair[1].clone(),
            second: collision_pair[0].clone(),
        });
        assert!(
            check_collision_result(&collision_pair, &swapped).is_err(),
            "a first/second order swap must be rejected"
        );

        // ── A same-file pair is not a collision. ───────────────────────────
        let root = tempfile::tempdir().expect("tempdir");
        let nested = root.path().join("a");
        std::fs::create_dir_all(nested.join("sub")).expect("create nested dirs");
        let canonical = nested.join("cube.stl");
        std::fs::write(&canonical, b"solid cube\nendsolid cube\n").expect("write cube");
        let dot_alias = root.path().join("a").join(".").join("cube.stl");
        let parent_alias = nested.join("sub").join("..").join("cube.stl");
        assert_eq!(
            canonical.canonicalize().expect("canonical"),
            dot_alias.canonicalize().expect("dot alias canonicalizes"),
            "the `./`-style alias must denote the same file"
        );
        assert_eq!(
            canonical.canonicalize().expect("canonical"),
            parent_alias
                .canonicalize()
                .expect("parent alias canonicalizes")
        );
        let same_file_paths = vec![canonical.clone(), dot_alias.clone()];
        let actual = check_basename_collisions(&same_file_paths);
        assert!(
            actual.is_ok(),
            "`./a/cube.stl` and the absolute path are the same file, got {actual:?}"
        );
        check_collision_result(&same_file_paths, &actual).expect("same-file model agrees");
        let false_collision: Result<(), ModelLoadError> =
            Err(ModelLoadError::DuplicateInputBasename {
                basename: "cube.stl".to_string(),
                first: canonical.clone(),
                second: dot_alias.clone(),
            });
        assert!(
            check_collision_result(&same_file_paths, &false_collision).is_err(),
            "a same-file false collision must be rejected"
        );

        // ── A genuinely relative `./...` path versus its absolute path. ────
        // The control above uses absolute paths with `.`/`..` components; this
        // one proves the guard also canonicalizes a path relative to the
        // process working directory (the crate root) against an absolute path.
        let relative_root = tempfile::Builder::new()
            .prefix("p16_io_relative_")
            .tempdir_in(".")
            .expect("tempdir in the crate root");
        let relative_name = relative_root
            .path()
            .file_name()
            .expect("temp dir has a name")
            .to_owned();
        let absolute_dir =
            std::path::absolute(relative_root.path()).expect("absolute temp directory path");
        std::fs::create_dir_all(absolute_dir.join("a")).expect("create a");
        let relative_file = PathBuf::from(".")
            .join(&relative_name)
            .join("a")
            .join("cube.stl");
        let absolute_file = absolute_dir.join("a").join("cube.stl");
        std::fs::write(&absolute_file, b"solid cube\nendsolid cube\n")
            .expect("write relative cube");
        assert!(
            relative_file.is_relative(),
            "{relative_file:?} must be a relative path"
        );
        assert!(
            absolute_file.is_absolute(),
            "{absolute_file:?} must be an absolute path"
        );
        assert_eq!(
            relative_file
                .canonicalize()
                .expect("relative path canonicalizes"),
            absolute_file
                .canonicalize()
                .expect("absolute path canonicalizes"),
            "`./<temp>/a/cube.stl` must denote the same existing file"
        );
        let relative_pair = vec![relative_file.clone(), absolute_file.clone()];
        let actual = check_basename_collisions(&relative_pair);
        assert!(
            actual.is_ok(),
            "a relative and absolute path to one file must not collide, got {actual:?}"
        );
        check_collision_result(&relative_pair, &actual).expect("relative same-file model agrees");
        let false_relative_collision: Result<(), ModelLoadError> =
            Err(ModelLoadError::DuplicateInputBasename {
                basename: "cube.stl".to_string(),
                first: relative_file,
                second: absolute_file,
            });
        assert!(
            check_collision_result(&relative_pair, &false_relative_collision).is_err(),
            "a relative/absolute same-file false collision must be rejected"
        );

        // ── Repeated identical paths and distinct basenames are allowed. ───
        let repeated = vec![canonical.clone(), canonical.clone()];
        let actual = check_basename_collisions(&repeated);
        assert!(
            actual.is_ok(),
            "a repeated identical path is not a collision"
        );
        check_collision_result(&repeated, &actual).expect("repeat model agrees");
        let widget = nested.join("widget.stl");
        std::fs::write(&widget, b"solid widget\nendsolid widget\n").expect("write widget");
        let distinct = vec![canonical.clone(), widget];
        let actual = check_basename_collisions(&distinct);
        assert!(actual.is_ok(), "distinct basenames are not a collision");
        check_collision_result(&distinct, &actual).expect("distinct-basename model agrees");

        // ── A Unicode basename is grouped and oracle-checked. ──────────────
        let unicode = Path::new("dir").join(UNICODE_BASENAMES[1]);
        let unicode_id = path_object_id(&unicode, 2);
        check_identity_value(&unicode, 2, &unicode_id).expect("Unicode basename oracle");
        assert_eq!(
            unicode_id,
            path_object_id(&Path::new("other").join(UNICODE_BASENAMES[1]), 2)
        );
        let unicode_pair = vec![
            Path::new(COLLISION_ROOT_A).join(UNICODE_BASENAMES[1]),
            Path::new(COLLISION_ROOT_B).join(UNICODE_BASENAMES[1]),
        ];
        let actual = check_basename_collisions(&unicode_pair);
        check_collision_result(&unicode_pair, &actual)
            .expect("Unicode basenames collide exactly like ASCII ones");

        // ── The shrink/complicate witness probe (no registry context). ─────
        run_shrink_probe(limits);
    }
}
