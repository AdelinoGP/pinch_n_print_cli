//! Load-time byte limits for model ingestion.
//!
//! [`ModelLoadLimits`] bounds the uncompressed bytes read out of a 3MF archive
//! — per member and accumulated across one load — and [`ModelLoadOptions`]
//! carries them into [`crate::loader::load_model_with_options`]. This module is
//! a sibling of `loader` (not part of it) so `sidecar.rs` and
//! `layer_config_ranges.rs` can share the limit type without importing
//! `loader`.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::io::Seek;

/// Byte limits applied while reading a model file.
///
/// Both fields are uncompressed byte counts. `0` and `usize::MAX` are **not**
/// "unlimited" — see [`ModelLoadLimits::first_violation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelLoadLimits {
    /// Maximum uncompressed size of a single 3MF archive member, in bytes.
    ///
    /// Default: 512 MiB — about four times the XML text of a 2,000,000-triangle
    /// model, and far past any model this pipeline accepts (the SCAD ingress
    /// budgets exactly that facet count via `ScadLimits::max_triangles`).
    pub max_3mf_member_bytes: usize,
    /// Maximum accumulated uncompressed bytes across every 3MF member read in
    /// one load, in bytes.
    ///
    /// Default: 1 GiB — two times the member cap, so one large `3dmodel.model`
    /// plus the sub-model member set of a multi-plate project still loads.
    pub max_3mf_total_bytes: usize,
}

impl Default for ModelLoadLimits {
    fn default() -> Self {
        Self {
            max_3mf_member_bytes: 512 * 1024 * 1024,
            max_3mf_total_bytes: 1024 * 1024 * 1024,
        }
    }
}

impl ModelLoadLimits {
    /// Return the first offending field, if any.
    ///
    /// Follows `ScadLimits::first_violation`'s rule and wording
    /// (`crates/slicer-scad/src/lib.rs`): `0` and `usize::MAX` are not
    /// "unlimited". This is the single place limits are validated;
    /// [`crate::loader::load_model_with_options`] always calls it before doing
    /// any work, so deserialising options cannot bypass it.
    pub(crate) fn first_violation(&self) -> Option<&'static str> {
        if self.max_3mf_member_bytes == 0 {
            return Some("max_3mf_member_bytes must be non-zero (0 is not 'unlimited')");
        }
        if self.max_3mf_member_bytes == usize::MAX {
            return Some("max_3mf_member_bytes must be finite (usize::MAX is not 'unlimited')");
        }
        if self.max_3mf_total_bytes == 0 {
            return Some("max_3mf_total_bytes must be non-zero (0 is not 'unlimited')");
        }
        if self.max_3mf_total_bytes == usize::MAX {
            return Some("max_3mf_total_bytes must be finite (usize::MAX is not 'unlimited')");
        }
        None
    }
}

/// Options accepted by [`crate::loader::load_model_with_options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModelLoadOptions {
    /// The byte limits applied while reading the model.
    pub limits: ModelLoadLimits,
}

/// Which byte cap a capped ZIP member read violated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MemberLimit {
    /// The per-member cap ([`ModelLoadLimits::max_3mf_member_bytes`]) fired.
    Member,
    /// The accumulated total cap ([`ModelLoadLimits::max_3mf_total_bytes`])
    /// fired.
    Total,
}

/// A capped member read that exceeded a byte limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MemberTooLarge {
    /// The offending byte count: the member's declared or actual size for
    /// [`MemberLimit::Member`], or the projected running total including this
    /// member for [`MemberLimit::Total`].
    pub(crate) byte_len: u64,
    /// The cap that fired, in bytes.
    pub(crate) limit: usize,
    /// Which cap fired.
    pub(crate) kind: MemberLimit,
}

/// Why a capped member read failed.
///
/// The cap violation carries the structured [`MemberTooLarge`]; an open or
/// read failure carries the diagnostic text, because the caps say nothing
/// about a member that cannot be opened or inflated at all.
#[derive(Debug)]
pub(crate) enum MemberReadError {
    /// A byte cap fired.
    TooLarge(MemberTooLarge),
    /// The member could not be opened or read; carries the diagnostic text.
    Unreadable(String),
}

/// Read one ZIP member with both byte caps enforced.
///
/// The declared uncompressed size (`ZipFile::size`) is rejected against the
/// per-member cap and the remaining total budget BEFORE any bytes are read,
/// and at most `min(declared, cap)` bytes are pre-allocated. The read then
/// goes through `Read::take(cap + 1)` and the actual byte count is rejected
/// again, so a central-directory header that lies about the size cannot
/// smuggle an over-cap member through — the take is what makes the bound
/// real.
///
/// Callers verify the member's presence before calling (via
/// `ZipArchive::index_for_name` or name enumeration); an absent member
/// surfaces as [`MemberReadError::Unreadable`], never as a cap violation.
pub(crate) fn read_zip_member_capped<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    remaining_total: usize,
    limits: &ModelLoadLimits,
) -> Result<Vec<u8>, MemberReadError> {
    let file = archive
        .by_name(name)
        .map_err(|e| MemberReadError::Unreadable(format!("cannot open member {name}: {e}")))?;
    let declared = file.size();
    let member_cap = limits.max_3mf_member_bytes as u64;
    if declared > member_cap {
        return Err(MemberReadError::TooLarge(MemberTooLarge {
            byte_len: declared,
            limit: limits.max_3mf_member_bytes,
            kind: MemberLimit::Member,
        }));
    }
    // Bytes already consumed out of the total budget before this member.
    let consumed = limits.max_3mf_total_bytes.saturating_sub(remaining_total) as u64;
    if declared > remaining_total as u64 {
        return Err(MemberReadError::TooLarge(MemberTooLarge {
            byte_len: consumed.saturating_add(declared),
            limit: limits.max_3mf_total_bytes,
            kind: MemberLimit::Total,
        }));
    }
    // The binding read cap: the actual bytes may exceed neither cap.
    let cap = member_cap.min(remaining_total as u64);
    let mut buf = Vec::with_capacity(declared.min(cap) as usize);
    file.take(cap + 1)
        .read_to_end(&mut buf)
        .map_err(|e| MemberReadError::Unreadable(format!("cannot read member {name}: {e}")))?;
    let actual = buf.len() as u64;
    if actual > member_cap {
        return Err(MemberReadError::TooLarge(MemberTooLarge {
            byte_len: actual,
            limit: limits.max_3mf_member_bytes,
            kind: MemberLimit::Member,
        }));
    }
    if actual > remaining_total as u64 {
        return Err(MemberReadError::TooLarge(MemberTooLarge {
            byte_len: consumed.saturating_add(actual),
            limit: limits.max_3mf_total_bytes,
            kind: MemberLimit::Total,
        }));
    }
    Ok(buf)
}
