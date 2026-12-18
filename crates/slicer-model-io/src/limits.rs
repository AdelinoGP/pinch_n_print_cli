//! Load-time byte limits for model ingestion.
//!
//! [`ModelLoadLimits`] bounds the uncompressed bytes read out of a 3MF archive
//! — per member and accumulated across one load — and [`ModelLoadOptions`]
//! carries them into [`crate::loader::load_model_with_options`]. This module is
//! a sibling of `loader` (not part of it) so `sidecar.rs` and
//! `layer_config_ranges.rs` can share the limit type without importing
//! `loader`.

use serde::{Deserialize, Serialize};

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
