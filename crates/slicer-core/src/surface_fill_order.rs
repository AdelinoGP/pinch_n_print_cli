// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/PrintConfig.hpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Forced print order for center-based surface fills.
//!
//! Ports the `SurfaceFillOrder` enum from `PrintConfig.hpp`
//! (`top_surface_fill_order` / `bottom_surface_fill_order` in
//! `PrintConfig.cpp` `PrintConfigDef::init_fff_params`). Deliberately un-gated:
//! guest WASM modules parse the key through [`SurfaceFillOrder::from_key`].

/// Print order of surface fill loops/fragments for center-based fill patterns
/// (canonical `Fill::group_fills` `SurfaceFillParams::fill_order`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceFillOrder {
    /// Canonical shortest-path order (`chain_points` / `chain_polylines`).
    #[default]
    Default,
    /// Innermost-to-outermost order along the generated source path.
    Outward,
    /// Outermost-to-innermost order, the reverse of [`Outward`](Self::Outward).
    Inward,
}

impl SurfaceFillOrder {
    /// Parse a manifest string: `"default"`, `"outward"` or `"inward"`.
    ///
    /// Returns `None` for any other string; callers map that to a fatal
    /// module error naming the key and the offending value, never to the
    /// default.
    #[must_use]
    pub fn from_key(value: &str) -> Option<Self> {
        match value {
            "default" => Some(Self::Default),
            "outward" => Some(Self::Outward),
            "inward" => Some(Self::Inward),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_fill_order_from_key_accepts_exactly_the_manifest_values() {
        assert_eq!(
            SurfaceFillOrder::from_key("default"),
            Some(SurfaceFillOrder::Default)
        );
        assert_eq!(
            SurfaceFillOrder::from_key("outward"),
            Some(SurfaceFillOrder::Outward)
        );
        assert_eq!(
            SurfaceFillOrder::from_key("inward"),
            Some(SurfaceFillOrder::Inward)
        );
        assert_eq!(SurfaceFillOrder::from_key("centre-out"), None);
        assert_eq!(SurfaceFillOrder::from_key(""), None);
        assert_eq!(SurfaceFillOrder::default(), SurfaceFillOrder::Default);
    }
}
