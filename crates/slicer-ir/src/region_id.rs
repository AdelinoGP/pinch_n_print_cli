//! Region-id namespace ownership (packet 10, transform-and-coord-ssot).
//!
//! Every region-id stride, encode, and decode lives in this module: the paint
//! variant stride with its checked encode, the modifier namespace stride with
//! its sub-region mint, and the map-space decode. No other crate restates a
//! namespace constant or a conversion; consumers call through `slicer_ir` or
//! re-export these items.
//!
//! Region ids are host-minted: guest modules must not mint them. The
//! paint-variant encode became visible to guest modules when it moved out from
//! behind `slicer-core`'s `host-algos` feature, but no module may call it —
//! Rust requires the name, so none gains the import by accident, and guests
//! only ever receive ids the host minted. `docs/02_ir_schemas.md` §Bounds and
//! overflow policy restates the rule.

use crate::slice_ir::{ExPolygon, PaintValue, RegionId};

/// Multiplier used to stride synthesized painted-chain `region_id`s above any
/// base region_id observed in production. Base region_ids are typically 0..a
/// few-hundred; striding by 1_000_000 keeps all painted-chain synthesized ids
/// well above that floor while leaving room for the per-variant hash.
///
/// Wired into `paint_variant_region_id`. See Fix 1 in
/// `docs/spec_packets/_OLD/95_paint-segmentation-orca-port.md`
/// (Step 19 dispatch wiring).
pub const PAINT_VARIANT_REGION_ID_STRIDE: u64 = 1_000_000;

/// Reserved `SlicedRegion.region_id` marking a **modifier footprint** — the raw
/// cross-section of a `modifier_part` volume, staged on `SliceIR` so the host
/// can intersect it with the base region after `Layer::Perimeters` has
/// partitioned the fill polygons.
///
/// A footprint is host-internal bookkeeping, NOT printable geometry. It is the
/// unclipped modifier volume, which for a modifier that pokes out of the object
/// extends beyond the object entirely. It must never be handed to a module:
/// `push_slice_regions` (`crates/slicer-wasm-host/src/dispatch.rs`) filters it
/// out of every guest view, and `sync_perimeter_infill_areas_into_slice`
/// (`crates/slicer-runtime/src/region_partition.rs`) skips it before consuming
/// it in `split_modifier_footprints`.
///
/// It lives in `slicer-ir` rather than `slicer-runtime` because the WIT
/// dispatch layer is what enforces the invariant and cannot depend on the
/// runtime crate.
pub const MODIFIER_FOOTPRINT_REGION_ID: RegionId = RegionId::MAX;

/// Modifier `region_id` payload stride (packet 132): beneath the namespace bit,
/// a minted modifier sub-region stores
/// `base_region_id * MODIFIER_VARIANT_REGION_ID_STRIDE + hash` (`hash != 0`).
/// The next prime above paint's stride (`PAINT_VARIANT_REGION_ID_STRIDE =
/// 1_000_000`) keeps payloads stable while the high bit makes namespace
/// membership unambiguous for every ordinary region id. `MAX` remains reserved
/// for the raw modifier-footprint staging marker and is not a sub-region id.
///
/// Lives here because both minting sites need it: the Tier-2 geometry split
/// (`slicer-runtime::region_partition::split_modifier_footprints`) and the
/// region-map kernel (`slicer-core::algos::region_mapping`, ticket 18), which
/// re-derives the same ids in prepass so RegionMapIR entries match the arena
/// `SlicedRegion`s byte-for-byte. `slicer-wasm-host` reads it for the
/// `is_modifier_namespace_id` predicate; it must never be restated per-crate.
pub const MODIFIER_VARIANT_REGION_ID_STRIDE: u64 = 1_000_003;
const MODIFIER_VARIANT_REGION_ID_FLAG: u64 = 1 << 63;

/// Deterministic content hash of a single `(semantic, value)` chain
/// entry, used to synthesize a deterministic `region_id` per painted variant chain in
/// `execute_paint_segmentation`.
///
/// The scheme is deliberately simple and stable (no `DefaultHasher` — its seed
/// is per-process random). For `Material/ToolIndex(N)` it returns `N + 1` so
/// the four-color cube fixture lands on tidy 1..=4 hashes (multiplied by the
/// stride to keep them comfortably above base-region floor). For other
/// variants it XOR-folds the semantic-name bytes with a value-discriminant
/// prime and the value payload bits. `paint_variant_region_id` bounds the
/// result to the stride payload so painted ids cannot enter the modifier
/// namespace.
fn paint_variant_hash(chain_key: &[(String, PaintValue)]) -> u64 {
    // BASE chain (no variants) hashes to 0 by definition.
    if chain_key.is_empty() {
        return 0;
    }

    // Per Option B′: cube_4color paints exactly one `Material/ToolIndex` entry
    // per chain. Fast-path the common case so it's trivially auditable: the
    // synthesized region_id is `base * STRIDE + (N + 1)` where N is the tool
    // index. Other variants fall through to the deterministic XOR-fold.
    if chain_key.len() == 1 {
        let (sem_name, value) = &chain_key[0];
        if sem_name == "material" {
            if let PaintValue::ToolIndex(n) = value {
                return (*n as u64) + 1;
            }
        }
    }

    // Deterministic XOR-fold for arbitrary chains. Primes per discriminant
    // keep distinct value variants from collapsing onto each other.
    let mut h: u64 = 0xCBF2_9CE4_8422_2325; // FNV-64 offset basis
    for (sem_name, value) in chain_key {
        for chunk in sem_name.as_bytes().chunks(8) {
            let mut buf = [0u8; 8];
            buf[..chunk.len()].copy_from_slice(chunk);
            h ^= u64::from_le_bytes(buf);
            h = h.wrapping_mul(0x100_0000_01B3); // FNV-64 prime
        }
        let (disc_prime, payload): (u64, u64) = match value {
            PaintValue::Flag(b) => (0x9E37_79B9_7F4A_7C15, *b as u64),
            PaintValue::Scalar(f) => (0xBF58_476D_1CE4_E5B9, (*f).to_bits() as u64),
            PaintValue::ToolIndex(n) => (0x94D0_49BB_1331_11EB, *n as u64),
            PaintValue::Custom(s) => {
                let mut fold: u64 = 0;
                for chunk in s.as_bytes().chunks(8) {
                    let mut buf = [0u8; 8];
                    buf[..chunk.len()].copy_from_slice(chunk);
                    fold ^= u64::from_le_bytes(buf);
                    fold = fold.wrapping_mul(0x100_0000_01B3);
                }
                (0x0A0B_0C0D_0E0F_0101, fold)
            }
        };
        h = h
            .wrapping_add(disc_prime)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= payload;
    }
    // Ensure non-zero (0 is reserved for BASE).
    if h == 0 {
        1
    } else {
        h
    }
}

/// Compute the synthesized `region_id` for a painted variant chain rooted at
/// `base_region_id`. For the BASE chain (`chain_key.is_empty()`) returns
/// `base_region_id` unchanged so D14 modifier-volume annotation routing and
/// downstream consumers that key off the source region's id keep working.
pub fn paint_variant_region_id(base_region_id: u64, chain_key: &[(String, PaintValue)]) -> u64 {
    try_paint_variant_region_id(base_region_id, chain_key)
        .expect("painted variant region id exceeds the non-modifier namespace")
}

/// The synthesized painted id would leave the non-modifier namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaintedRegionIdOutOfRange {
    /// Base region id the chain was minted from.
    pub base_region_id: u64,
}

impl std::fmt::Display for PaintedRegionIdOutOfRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "painted variant region id from base {} exceeds the non-modifier namespace",
            self.base_region_id
        )
    }
}

impl std::error::Error for PaintedRegionIdOutOfRange {}

/// Checked form of [`paint_variant_region_id`].
///
/// Paths that mint from input IR use this form. The panicking wrapper remains
/// for call sites where a preceding guard proves the base fits (the
/// region-mapping modifier guard) and for tests that pin historical values.
pub fn try_paint_variant_region_id(
    base_region_id: u64,
    chain_key: &[(String, PaintValue)],
) -> Result<u64, PaintedRegionIdOutOfRange> {
    if chain_key.is_empty() {
        return Ok(base_region_id);
    }
    // Keep the historical values for the common material fast path (for
    // example, ToolIndex(1) remains payload 2) while bounding arbitrary hash
    // values below the paint stride. The payload is deliberately finite, so
    // distinct chains *can* share an id: `ToolIndex(0)` and `ToolIndex(999_999)`
    // both yield payload 1. The two callers handle that differently and neither
    // gives hash injectivity. `RegionMapping` keys entries by the full chain, so
    // both chains coexist as distinct `RegionKey`s. `execute_paint_segmentation`
    // is the caller that rejects a same-object collision, through
    // `register_paint_variant_region_id`. Do not restate this as a region-map
    // rejection; `prepass_regionmap_rejection_controls` pins both behaviours.
    let hash = ((paint_variant_hash(chain_key) - 1) % (PAINT_VARIANT_REGION_ID_STRIDE - 1)) + 1;
    base_region_id
        .checked_mul(PAINT_VARIANT_REGION_ID_STRIDE)
        .and_then(|payload| payload.checked_add(hash))
        .filter(|id| *id < (1u64 << 63) && *id != u64::MAX)
        .ok_or(PaintedRegionIdOutOfRange { base_region_id })
}

/// Derive the stable modifier sub-region id from the parent region id and the
/// modifier footprint geometry. The returned id carries the high-bit namespace
/// marker over a `parent_region_id * STRIDE + hash` payload with `hash != 0`.
///
/// FNV-1a over the `object_id` bytes + footprint contour and hole points makes
/// the id stable for a given modifier cross-section at a layer and distinct
/// across modifiers within the same parent. The footprint polygons MUST be the
/// same slice output both sites use — `slicer_core::slice_mesh_ex` on the
/// modifier mesh at the layer Z, taking the first polygon batch — or the ids
/// diverge and the RegionMapIR entry stops matching the minted geometry.
pub fn modifier_sub_region_id(
    parent_region_id: u64,
    object_id: &str,
    footprint_geo: &[ExPolygon],
) -> u64 {
    // FNV-1a over object_id bytes + footprint contour and hole points.
    let mut h: u64 = 0xcbf29ce484222325;
    let mut mix = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    };
    for b in object_id.as_bytes() {
        mix(*b);
    }
    for ep in footprint_geo {
        for p in &ep.contour.points {
            for byte in (p.x as u64).to_le_bytes() {
                mix(byte);
            }
            for byte in (p.y as u64).to_le_bytes() {
                mix(byte);
            }
        }
        for hole in &ep.holes {
            // Keep hole boundaries distinct from the enclosing contour and
            // from each other without changing ids for hole-free footprints.
            mix(0xff);
            for p in &hole.points {
                for byte in (p.x as u64).to_le_bytes() {
                    mix(byte);
                }
                for byte in (p.y as u64).to_le_bytes() {
                    mix(byte);
                }
            }
        }
    }
    let hash = (h % (MODIFIER_VARIANT_REGION_ID_STRIDE - 1)) + 1;
    assert!(
        modifier_sub_region_id_fits(parent_region_id),
        "modifier sub-region id payload exceeds its namespace or reserved sentinel"
    );
    let payload = parent_region_id
        .checked_mul(MODIFIER_VARIANT_REGION_ID_STRIDE)
        .and_then(|base| base.checked_add(hash))
        .expect("modifier sub-region id payload overflow");
    debug_assert!(payload < MODIFIER_VARIANT_REGION_ID_FLAG - 1);
    MODIFIER_VARIANT_REGION_ID_FLAG | payload
}

/// Return whether `parent_region_id` can safely be used by
/// [`modifier_sub_region_id`] for every possible footprint hash.
pub fn modifier_sub_region_id_fits(parent_region_id: u64) -> bool {
    parent_region_id
        .checked_mul(MODIFIER_VARIANT_REGION_ID_STRIDE)
        .and_then(|payload| payload.checked_add(MODIFIER_VARIANT_REGION_ID_STRIDE - 1))
        .is_some_and(|payload| payload < MODIFIER_VARIANT_REGION_ID_FLAG - 1)
}

/// ADR-0030: identifies ids in the modifier namespace.
///
/// Modifier sub-region ids carry a dedicated high-bit namespace marker. This
/// is disjoint from base and paint region ids regardless of their numeric
/// value; the payload retains the stride/hash shape for deterministic inversion.
/// The all-bits-set value is excluded because it is the raw footprint marker.
pub fn is_modifier_namespace_id(id: u64) -> bool {
    id != MODIFIER_FOOTPRINT_REGION_ID && id & MODIFIER_VARIANT_REGION_ID_FLAG != 0
}

/// Recover the wall-owning parent region id from a modifier sub-region id.
pub fn modifier_base_region_id(id: u64) -> Option<u64> {
    is_modifier_namespace_id(id)
        .then_some((id & !MODIFIER_VARIANT_REGION_ID_FLAG) / MODIFIER_VARIANT_REGION_ID_STRIDE)
}

/// Invert the strided arm of [`paint_variant_region_id`]: recover the base
/// region id from a synthesized paint-variant id.
///
/// This cannot tell a base id from a paint-variant id — both are unmarked — so
/// the caller's `variant_chain` decides whether to call it; on an unmarked id
/// it returns the quotient `id / PAINT_VARIANT_REGION_ID_STRIDE`. The `None`
/// arm makes both a modifier-namespace id and the reserved
/// [`MODIFIER_FOOTPRINT_REGION_ID`] staging marker (`u64::MAX`, whose high bit
/// is set) un-invertible through this path — the marker is not a paint id and
/// must not decode to `u64::MAX / PAINT_VARIANT_REGION_ID_STRIDE`.
pub fn paint_variant_base_region_id(id: RegionId) -> Option<RegionId> {
    if id == MODIFIER_FOOTPRINT_REGION_ID || is_modifier_namespace_id(id) {
        None
    } else {
        Some(id / PAINT_VARIANT_REGION_ID_STRIDE)
    }
}

/// Invert `paint_variant_region_id` with `PAINT_VARIANT_REGION_ID_STRIDE` to
/// recover the base id used by `RegionMapIR`; modifier sub-ids,
/// [`MODIFIER_FOOTPRINT_REGION_ID`] and empty chains already occupy map space
/// and remain unchanged.
pub fn map_space_region_id(region_id: u64, variant_chain: &[(String, PaintValue)]) -> u64 {
    if region_id == MODIFIER_FOOTPRINT_REGION_ID
        || modifier_base_region_id(region_id).is_some()
        || variant_chain.is_empty()
    {
        region_id
    } else {
        region_id / PAINT_VARIANT_REGION_ID_STRIDE
    }
}

/// A guest-supplied region id that the boundary must reject.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GuestRegionIdError {
    /// The id is the host's modifier-footprint staging marker
    /// (`MODIFIER_FOOTPRINT_REGION_ID`), which must never arrive from a guest.
    HostStagingMarker,
}

impl std::fmt::Display for GuestRegionIdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GuestRegionIdError::HostStagingMarker => write!(
                f,
                "MODIFIER_FOOTPRINT_REGION_ID ({}) is the host's modifier-footprint staging marker and must never be guest-supplied",
                MODIFIER_FOOTPRINT_REGION_ID
            ),
        }
    }
}

impl std::error::Error for GuestRegionIdError {}

/// Reject a guest-supplied region id that no guest may mint.
///
/// One check is the whole rule: a mintable id is either unmarked and below
/// `2^63`, or marked with a payload below `2^63 - 1` — and `u64::MAX` (the
/// host's `MODIFIER_FOOTPRINT_REGION_ID` staging marker) is the only value
/// that is neither. Every other value, including marked modifier sub-region
/// ids, is a legitimate guest-supplied id.
pub fn validate_guest_region_id(id: RegionId) -> Result<(), GuestRegionIdError> {
    if id == MODIFIER_FOOTPRINT_REGION_ID {
        Err(GuestRegionIdError::HostStagingMarker)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_space_region_id_inverts_paint_but_preserves_modifiers_and_empty_chains() {
        let chain = vec![("material".into(), PaintValue::ToolIndex(2))];
        assert_eq!(map_space_region_id(3, &chain), 0);
        assert_eq!(map_space_region_id(11_000_003, &chain), 11);
        assert_eq!(map_space_region_id(11_000_003, &[]), 11_000_003);
        let child_id = modifier_sub_region_id(11_000_003, "model", &[]);
        assert_eq!(map_space_region_id(child_id, &chain), child_id);
        assert_eq!(map_space_region_id(child_id, &[]), child_id);
    }

    #[test]
    fn paint_variant_base_region_id_inverts_the_strided_encode() {
        let chain = vec![("material".into(), PaintValue::ToolIndex(2))];
        let painted = paint_variant_region_id(7, &chain);
        assert_eq!(paint_variant_base_region_id(painted), Some(7));
        // An unmarked base id is indistinguishable from a paint-variant id, so
        // the quotient is returned and the caller's variant_chain decides.
        assert_eq!(paint_variant_base_region_id(7), Some(0));
        // Modifier sub-region ids are not invertible through this path.
        let child_id = modifier_sub_region_id(11_000_003, "model", &[]);
        assert_eq!(paint_variant_base_region_id(child_id), None);
    }

    /// Packet 10: `MODIFIER_FOOTPRINT_REGION_ID` (`u64::MAX`, high bit set)
    /// is the host's reserved staging marker, not a paint id. It must not
    /// decode to `u64::MAX / PAINT_VARIANT_REGION_ID_STRIDE`, and both decode
    /// paths must return it unchanged.
    #[test]
    fn modifier_footprint_marker_is_not_paint_decodable() {
        let chain = vec![("material".into(), PaintValue::ToolIndex(2))];
        assert_eq!(MODIFIER_FOOTPRINT_REGION_ID, u64::MAX);
        assert_eq!(
            paint_variant_base_region_id(MODIFIER_FOOTPRINT_REGION_ID),
            None
        );
        assert_eq!(
            map_space_region_id(MODIFIER_FOOTPRINT_REGION_ID, &chain),
            MODIFIER_FOOTPRINT_REGION_ID
        );
        assert_eq!(
            map_space_region_id(MODIFIER_FOOTPRINT_REGION_ID, &[]),
            MODIFIER_FOOTPRINT_REGION_ID
        );
        // Control: an ordinary strided paint id still decodes.
        let painted = paint_variant_region_id(11, &chain);
        assert_eq!(paint_variant_base_region_id(painted), Some(11));
        assert_eq!(map_space_region_id(painted, &chain), 11);
    }

    /// AC-N4: the host's staging marker is the one value no guest may supply;
    /// every mintable id — unmarked, paint-strided, or a marked modifier
    /// sub-region — is accepted.
    #[test]
    fn validate_guest_region_id_rejects_the_host_staging_marker() {
        assert_eq!(MODIFIER_FOOTPRINT_REGION_ID, u64::MAX);
        assert_eq!(
            validate_guest_region_id(u64::MAX),
            Err(GuestRegionIdError::HostStagingMarker),
        );
        for accepted in [0u64, 7, PAINT_VARIANT_REGION_ID_STRIDE] {
            assert_eq!(validate_guest_region_id(accepted), Ok(()));
        }
        let minted = modifier_sub_region_id(11_000_003, "model", &[]);
        assert_eq!(validate_guest_region_id(minted), Ok(()));
        // The Display names the marker so the host boundary diagnostic can too.
        let message = GuestRegionIdError::HostStagingMarker.to_string();
        assert!(
            message.contains("MODIFIER_FOOTPRINT_REGION_ID"),
            "error Display must name the marker: {message}"
        );
    }
}
