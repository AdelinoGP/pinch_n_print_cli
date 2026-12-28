// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillBase.cpp +
// src/libslic3r/Fill/Fill.cpp + src/libslic3r/PrintConfig.hpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Surface classification for fill-side gap fill.
//!
//! Canonical `Fill::_create_gap_fill` (`FillBase.cpp`) returns early when
//! `gap_fill_target == gftNowhere`, and again for `surface_type ==
//! stInternalSolid` unless the target is `gftEverywhere`. The surface type is
//! assigned per fill group by `group_fills` (`Fill/Fill.cpp`): `stTop` for a
//! top surface, `stBottom` for a bottom surface, `stInternalSolid` for every
//! other solid surface.
//!
//! The port classifies each partitioned bucket of a `PerimeterRegionView`
//! exactly as the `claim:top-fill` holders do (`solid_fill_role` in
//! `rectilinear-infill` and `gyroid-infill`): shell index `None` or `Some(0)`
//! is the exposed top/bottom surface, `Some(n >= 1)` is `stInternalSolid`.

use slicer_ir::{ExPolygon, ExtrusionRole};
use slicer_sdk::views::PerimeterRegionView;

/// Canonical `enum GapFillTarget` (`PrintConfig.hpp`), as parsed from the
/// `gap_fill_target` enum key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapFillTarget {
    /// `gftEverywhere`: every solid group, exposed or not.
    Everywhere,
    /// `gftTopBottom`: exposed top and bottom surfaces only.
    TopBottom,
    /// `gftNowhere`: no fill-side gap fill at all (canonical default).
    Nowhere,
}

impl GapFillTarget {
    /// Parse the canonical enum keys. Anything else is fatal: the registry
    /// only checks that an `enum` value is a string, not that it is in the
    /// domain (`validate_extension` in `crates/slicer-config/src/resolution.rs`).
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "everywhere" => Some(Self::Everywhere),
            "topbottom" => Some(Self::TopBottom),
            "nowhere" => Some(Self::Nowhere),
            _ => None,
        }
    }
}

/// One solid group of a region: all buckets of the region that share a group
/// role, unioned into one fill domain.
///
/// All `InternalSolidInfill` buckets of a region form **one** group, because
/// canonical `group_fills` merges same-parameter `stInternalSolid` surfaces
/// before filling.
#[derive(Debug, Clone, PartialEq)]
pub struct SolidGroup {
    /// Group role, i.e. the role every path of this group carries.
    pub role: ExtrusionRole,
    /// The group's partitioned, no-overlap bucket polygons (canonical
    /// `no_overlap_expolygons`).
    pub polygons: Vec<ExPolygon>,
}

/// `solid_fill_role` (`rectilinear-infill`): shell index `None` or `Some(0)` is
/// the exposed role, `Some(n >= 1)` is canonical `stInternalSolid`.
fn solid_fill_role(shell_index: Option<u8>, exposed: ExtrusionRole) -> ExtrusionRole {
    match shell_index {
        Some(0) | None => exposed,
        Some(_) => ExtrusionRole::InternalSolidInfill,
    }
}

/// Classify a region's solid buckets into gap-fill groups for `target`.
///
/// Bridges and sparse areas are never groups: canonical `_create_gap_fill`
/// emits nothing for bridge roles, and an `stInternal` surface never reaches it
/// at density 100 % because `LayerRegion::prepare_fill_surfaces` converts it to
/// `stInternalSolid` first.
pub fn solid_groups(region: &PerimeterRegionView, target: GapFillTarget) -> Vec<SolidGroup> {
    if target == GapFillTarget::Nowhere {
        return Vec::new();
    }
    let mut groups: Vec<SolidGroup> = Vec::new();

    let mut push = |role: ExtrusionRole, polygons: Vec<ExPolygon>| {
        if polygons.is_empty() {
            return;
        }
        match groups.iter_mut().find(|group| group.role == role) {
            Some(group) => group.polygons.extend(polygons),
            None => groups.push(SolidGroup { role, polygons }),
        }
    };

    let top_role = solid_fill_role(region.top_shell_index(), ExtrusionRole::TopSolidInfill);
    if gated_in(&top_role, target) {
        push(top_role, region.top_solid_fill().to_vec());
    }
    let bottom_role = solid_fill_role(
        region.bottom_shell_index(),
        ExtrusionRole::BottomSolidInfill,
    );
    if gated_in(&bottom_role, target) {
        push(bottom_role, region.bottom_solid_fill().to_vec());
    }
    // Canonical: `stInternalSolid && gap_fill_target != gftEverywhere` returns
    // early. Only `everywhere` reaches the internal-solid bucket.
    if target == GapFillTarget::Everywhere {
        push(
            ExtrusionRole::InternalSolidInfill,
            region.internal_solid_fill().to_vec(),
        );
    }
    groups
}

/// Canonical `surface_type == stInternalSolid && gap_fill_target !=
/// gftEverywhere` early return, applied to a bucket role.
fn gated_in(role: &ExtrusionRole, target: GapFillTarget) -> bool {
    *role != ExtrusionRole::InternalSolidInfill || target == GapFillTarget::Everywhere
}

#[cfg(test)]
mod tests {
    use super::{solid_fill_role, GapFillTarget};
    use slicer_ir::ExtrusionRole;

    /// `solid_fill_role` mirrors the `claim:top-fill` holders: `None` and
    /// `Some(0)` are exposed, every deeper shell index is internal solid.
    #[test]
    fn solid_fill_role_matches_the_holder_rule() {
        assert_eq!(
            solid_fill_role(None, ExtrusionRole::TopSolidInfill),
            ExtrusionRole::TopSolidInfill
        );
        assert_eq!(
            solid_fill_role(Some(0), ExtrusionRole::BottomSolidInfill),
            ExtrusionRole::BottomSolidInfill
        );
        assert_eq!(
            solid_fill_role(Some(1), ExtrusionRole::TopSolidInfill),
            ExtrusionRole::InternalSolidInfill
        );
        assert_eq!(
            solid_fill_role(Some(2), ExtrusionRole::TopSolidInfill),
            ExtrusionRole::InternalSolidInfill
        );
    }

    /// The enum domain is exactly canonical `GapFillTarget`; anything else is
    /// rejected so the caller can raise a fatal naming the value.
    #[test]
    fn gap_fill_target_parses_only_the_canonical_keys() {
        assert_eq!(
            GapFillTarget::parse("everywhere"),
            Some(GapFillTarget::Everywhere)
        );
        assert_eq!(
            GapFillTarget::parse("topbottom"),
            Some(GapFillTarget::TopBottom)
        );
        assert_eq!(
            GapFillTarget::parse("nowhere"),
            Some(GapFillTarget::Nowhere)
        );
        assert_eq!(GapFillTarget::parse("sometimes"), None);
        assert_eq!(GapFillTarget::parse(""), None);
    }
}
