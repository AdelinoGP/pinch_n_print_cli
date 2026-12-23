//! Library-validator membership contract plus the bounded coordinate and ID
//! charters, not a printable-geometry claim.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use proptest::prelude::*;
use proptest::strategy::BoxedStrategy;
use slicer_ir::region_id::map_space_region_id;
use slicer_ir::region_split_registry::enumerate_canonical_chains;
use slicer_ir::{
    is_modifier_namespace_id, mm_to_units, modifier_base_region_id, modifier_sub_region_id,
    modifier_sub_region_id_fits, paint_variant_base_region_id, try_paint_variant_region_id,
    validate_travel_anchors, ConfigId, ConfigValue, EntitySpeedProfile, ExPolygon, ExtrusionRole,
    InfillType, LayerCollectionIR, LayerEntityIdGen, PaintValue, Point2, Point3WithWidth,
    PrintEntity, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig, SupportEntityIdentity,
    SupportType, Transform3d, TravelMove, WallGenerator, MODIFIER_FOOTPRINT_REGION_ID,
    MODIFIER_VARIANT_REGION_ID_STRIDE, UNITS_PER_MM,
};
use slicer_sdk::coords::SCALING_FACTOR;
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};
use slicer_sdk::test_support::property_testing::domains::{
    anchor_cases, entity_layers, finite_f32, finite_f64, id_text, nonfinite_f64,
    rounding_boundary_mm, scalar_config_values, AnchorDomain, DomainError, EntityDomain,
    IdTextKind, ScalarConfigDomain,
};
use slicer_sdk::test_support::property_testing::oracles::first_missing_anchor;
use slicer_sdk::test_support::property_testing::{
    check_travel_anchors_charter, travel_anchor_oracle, PropertyRun,
};

#[path = "common/property_oracles.rs"]
#[allow(dead_code)]
mod property_oracles;

fn layer(entity_ids: &[u64], anchors: &[u64]) -> LayerCollectionIR {
    LayerCollectionIR {
        ordered_entities: entity_ids
            .iter()
            .map(|&entity_id| PrintEntity {
                entity_id,
                ..print_entity_base(ExtrusionRole::OuterWall)
            })
            .collect(),
        travel_moves: anchors
            .iter()
            .map(|&entity_id| TravelMove {
                entity_id,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

fn witness(entity_ids: &[u64], anchors: &[u64], first_missing: Option<u64>) {
    let layer = layer(entity_ids, anchors);
    // Hand-computed answers test the oracle as well as the real validator.
    assert_eq!(
        first_missing_anchor(&layer),
        first_missing,
        "oracle witness: entities={entity_ids:?}, anchors={anchors:?}"
    );
    check_travel_anchors_charter(&layer, validate_travel_anchors)
        .expect("real validator must satisfy the hand-computed membership witness");
}

/// Deliberately wrong reference: unions `ordered_entities` with every unrelated
/// side table that carries an `entity_id`. This is the exact defect the real
/// validator must not have, so the side-table witness asserts that it answers
/// `None` where the production validator and the independent oracle both
/// report a dangling anchor.
fn side_table_union_first_missing(layer: &LayerCollectionIR) -> Option<u64> {
    let mut ids: BTreeSet<u64> = layer
        .ordered_entities
        .iter()
        .map(|entity| entity.entity_id)
        .collect();
    ids.extend(layer.speed_profiles.iter().map(|profile| profile.entity_id));
    ids.extend(
        layer
            .support_entity_identities
            .iter()
            .map(|identity| identity.entity_id),
    );
    layer
        .travel_moves
        .iter()
        .map(|travel| travel.entity_id)
        .find(|id| !ids.contains(id))
}

/// Whether `id` appears in `message` as a standalone decimal token, rather than
/// as a digit sequence embedded in a longer number.
fn names_standalone_decimal(message: &str, id: u64) -> bool {
    let text = id.to_string();
    message
        .split(|c: char| !c.is_ascii_digit())
        .any(|token| token == text)
}

/// A travel anchor that exists only in an unrelated side table is still
/// dangling: `validate_travel_anchors` reads `layer.ordered_entities` alone.
fn side_table_only_anchor_witness() {
    let travel_id = 9_u64;
    // `property_oracles::layer_with_side_table_only_anchor` puts the travel id
    // in `travel_moves` and `speed_profiles` only, never in `ordered_entities`.
    let layer = property_oracles::layer_with_side_table_only_anchor(&[7], travel_id);
    assert!(
        layer
            .ordered_entities
            .iter()
            .all(|entity| entity.entity_id != travel_id),
        "the side-table witness must keep the anchor out of layer.ordered_entities"
    );
    assert_eq!(first_missing_anchor(&layer), Some(travel_id));
    let error = validate_travel_anchors(&layer)
        .expect_err("a travel anchor present only in a side table must not be accepted");
    assert!(
        names_standalone_decimal(&error, travel_id),
        "error must name the missing travel id {travel_id} as a standalone decimal token: {error}"
    );
    assert!(
        error.contains("layer.ordered_entities"),
        "error must name the membership source: {error}"
    );
    // The controlled mutation accepts the anchor because `speed_profiles`
    // mentions it; both the real validator and the oracle disagree, so the
    // mutation is caught.
    assert_eq!(
        side_table_union_first_missing(&layer),
        None,
        "the side-table-union mutation must wrongly accept the anchor"
    );
    assert_ne!(
        side_table_union_first_missing(&layer),
        first_missing_anchor(&layer),
        "the mutation must be distinguishable from the real answer"
    );
}

#[test]
fn proptest_ir_travel_anchors_membership() {
    // Mandatory structural witnesses run on EVERY registry execution, before
    // random sampling. No probabilistic coverage assertion stands in for them.
    witness(&[], &[], None);
    witness(&[7], &[], None);
    witness(&[7], &[7], None);
    witness(&[], &[9], Some(9));
    witness(&[11], &[11, 1], Some(1));
    witness(&[7], &[7, 99, 2], Some(99)); // travel order, not sorted ID order
    witness(&[7], &[7, 7, 7], None);
    witness(&[7], &[9, 9], Some(9));
    witness(&[9, 2, 7], &[7, 9, 2], None);
    witness(&[2, 7, 9], &[7, 9, 2], None);
    witness(&[7, 7], &[7, 7], None);
    // Membership is not allocation/sentinel validation: both extremes can
    // belong, and both must also be rejected when absent.
    witness(&[0, u64::MAX], &[u64::MAX, 0, u64::MAX], None);
    witness(&[u64::MAX], &[0], Some(0));
    witness(&[0], &[u64::MAX], Some(u64::MAX));
    // A missing id that exists only in an unrelated side table is still
    // missing; the diagnostic must not be satisfiable from that table.
    side_table_only_anchor_witness();

    let run = PropertyRun::new("H-IR-ANCHORS", "proptest_ir_travel_anchors_membership")
        .expect("use the registry-backed property command");
    let max_entities = usize::try_from(run.bound("max_entities").expect("entity bound"))
        .expect("entity bound must fit usize");
    let max_travels = usize::try_from(run.bound("max_travels").expect("travel bound"))
        .expect("travel bound must fit usize");
    let cases = prop_oneof![
        anchor_cases(AnchorDomain::Valid, max_entities, max_travels).expect("valid bounds"),
        anchor_cases(AnchorDomain::Dangling, max_entities, max_travels).expect("dangling bounds"),
    ];
    run.check(&cases, |case, guard| {
        prop_assert_eq!(guard.entity_ids().next(), 1, "fresh per-case allocator");
        prop_assert_eq!(
            first_missing_anchor(&case.layer),
            travel_anchor_oracle(&case.layer)
                .err()
                .map(|error| error.entity_id)
        );
        check_travel_anchors_charter(&case.layer, validate_travel_anchors)
    })
    .expect("travel-anchor membership charter");
}

// ============================================================================
// H-COORD: bounded conversion envelopes, not fictional exact inverses
// ============================================================================

/// One generated coordinate case. The variant tag is structural, so shrinking
/// cannot turn a millimetre case into a unit case or into an unordered pair.
#[derive(Debug, Clone)]
enum CoordCase {
    /// A bounded millimetre input for `slicer_ir::mm_to_units`.
    Millimetres(f32),
    /// A bounded integer-unit input for `slicer_ir::units_to_mm`.
    Units(i64),
    /// An ordered (`left <= right`) millimetre pair for monotonicity.
    OrderedMillimetres(f32, f32),
}

/// Largest f32 at or below the profile's `max_abs_mm`, so narrowing the f64
/// profile bound to f32 can never widen the declared domain.
fn mm_bound_f32(max_abs_mm: f64) -> f32 {
    let narrowed = max_abs_mm as f32;
    if f64::from(narrowed) > max_abs_mm {
        narrowed.next_down()
    } else {
        narrowed
    }
}

fn coord_case_tag(case: &CoordCase) -> u8 {
    match case {
        CoordCase::Millimetres(_) => 0,
        CoordCase::Units(_) => 1,
        CoordCase::OrderedMillimetres(..) => 2,
    }
}

fn id_case_tag(case: &IdCase) -> u8 {
    match case {
        IdCase::Allocations(_) => 0,
        IdCase::SupportedModifier { .. } => 1,
        IdCase::UnsupportedParent { .. } => 2,
    }
}

fn config_seed_tag(seed: &ConfigSeed) -> u8 {
    match seed {
        ConfigSeed::Finite { .. } => 0,
        ConfigSeed::Raw { .. } => 1,
        ConfigSeed::Repeat => 2,
        ConfigSeed::Scalar(_) => 3,
        ConfigSeed::Holder(_) => 4,
        ConfigSeed::Declared { .. } => 5,
    }
}

fn coord_cases(
    profile: &property_oracles::CoordProfile,
    boundary_units: i64,
) -> BoxedStrategy<CoordCase> {
    let max_abs_mm = mm_bound_f32(profile.max_abs_mm);
    let millimetres =
        finite_f32(-max_abs_mm..=max_abs_mm).expect("bounded finite f32 millimetre domain");
    let boundaries = rounding_boundary_mm(boundary_units)
        .expect("shared rounding-boundary domain inside the charter bound");
    let units = (-profile.max_abs_units..=profile.max_abs_units).prop_map(CoordCase::Units);
    let ordered_pairs = (millimetres.clone(), millimetres.clone()).prop_map(|(left, right)| {
        if left <= right {
            CoordCase::OrderedMillimetres(left, right)
        } else {
            CoordCase::OrderedMillimetres(right, left)
        }
    });
    // The variant is pinned per case (`mode_locked`): a `prop_oneof!` union can
    // shrink into an earlier alternative, which would let a unit case become a
    // millimetre case mid-shrink.
    property_oracles::mode_locked(vec![0_u8, 1, 2, 3], move |mode| match mode {
        0 | 1 => {
            let source = if mode == 0 {
                millimetres.clone()
            } else {
                boundaries.clone()
            };
            source.prop_map(CoordCase::Millimetres).boxed()
        }
        2 => units.clone().boxed(),
        _ => ordered_pairs.clone().boxed(),
    })
}

#[test]
fn proptest_coord_conversion_envelopes() {
    let run = PropertyRun::new("H-COORD", "proptest_coord_conversion_envelopes")
        .expect("use the registry-backed property command");
    let max_abs_mm = run.bound("max_abs_mm").expect("millimetre bound") as f64;
    let max_abs_units = i64::try_from(run.bound("max_abs_units").expect("unit bound"))
        .expect("the unit bound must fit i64");
    // Unsafe profiles are rejected, never clamped: a rejection is a property
    // failure naming the violated inequality.
    let profile = match property_oracles::CoordProfile::new(max_abs_mm, max_abs_units) {
        Ok(profile) => profile,
        Err(error) => panic!("H-COORD bounds do not form a safe profile: {error}"),
    };
    // The shared `rounding_boundary_mm` strategy accepts at most 1_000_000
    // units, and `CoordProfile::new` already guarantees that this `min(...)`
    // stays inside that cap.
    let boundary_units = (10_000.0 * max_abs_mm) as i64;
    let boundary_units = boundary_units.min(max_abs_units);
    assert!(
        boundary_units >= 1,
        "the shared rounding-boundary strategy needs a positive unit bound, got {boundary_units}"
    );

    // --- mandatory witnesses, on every execution ---------------------------
    // 1/32 mm is exactly 312.5 units, so half-away rounding must produce 313
    // and its negative mirror -313; the derivation in `expected_half_away` must
    // predict the same pair.
    let half = 1.0f32 / 32.0;
    assert_eq!(
        mm_to_units(half),
        313,
        "the exact half-unit input must round away from zero"
    );
    assert_eq!(
        mm_to_units(-half),
        -313,
        "the negative mirror must round away from zero"
    );
    assert_eq!(property_oracles::expected_half_away(half), 313);
    assert_eq!(property_oracles::expected_half_away(-half), -313);

    // Neighbour floats pin the tie direction through the same envelope-plus-tie
    // checker the sampled cases use.
    for neighbour in [
        half.next_down(),
        half,
        half.next_up(),
        (-half).next_down(),
        -half,
        (-half).next_up(),
    ] {
        if let Err(error) = property_oracles::check_mm_case_with(&profile, neighbour, mm_to_units) {
            panic!(
                "half-case neighbour {neighbour:?} left the derived envelope or tie rule: {error}"
            );
        }
    }

    // Both zero signs map to integer zero.
    assert_eq!(mm_to_units(0.0), 0);
    assert_eq!(mm_to_units(-0.0), 0);

    // Subnormals and the interval ends, through the full consistency checker.
    let interval_end = mm_bound_f32(profile.max_abs_mm);
    for candidate in [
        f32::from_bits(1),
        f32::from_bits(0x8000_0001),
        interval_end,
        -interval_end,
    ] {
        if let Err(error) = property_oracles::check_mm_case(&profile, candidate) {
            panic!("mm witness {candidate:?} failed the derived envelope: {error}");
        }
    }

    // Derived unit envelope at both signs, the sentinels and the interval ends.
    for units in [-profile.max_abs_units, -1, 0, 1, profile.max_abs_units] {
        if let Err(error) = property_oracles::check_units_case(&profile, units) {
            panic!("unit witness {units} failed the derived envelope: {error}");
        }
    }

    // Monotonicity across the whole domain.
    if let Err(error) =
        property_oracles::check_monotonic_pair(&profile, -interval_end, interval_end)
    {
        panic!("monotonicity failed at the interval ends: {error}");
    }

    // The scaling factor is the single documented constant on both sides.
    assert_eq!(UNITS_PER_MM, 10_000.0);
    assert_eq!(SCALING_FACTOR, 10_000);

    // Exact integer `Point2` identity, never through a float round trip.
    let extreme = Point2 {
        x: i64::MIN,
        y: i64::MAX,
    };
    let bytes = postcard::to_allocvec(&extreme).expect("Point2 is Postcard-serializable");
    let decoded: Point2 = postcard::from_bytes(&bytes).expect("Point2 integer bytes decode");
    assert_eq!(
        decoded, extreme,
        "Point2 integer identity must survive Postcard exactly"
    );

    // --- sampled cases -----------------------------------------------------
    // The charters deliberately do not assert an inverse. Composing the
    // `0.5 + 2^-24*|10_000*m|` unit budget with the `2^-24*|n|/10_000` mm budget
    // leaves a non-empty interval, and 1/32 mm -> 313 units -> 0.0313 mm shows
    // the composition is not the identity.
    let cases = coord_cases(&profile, boundary_units);
    property_oracles::assert_mode_preserved(&cases, "H-COORD", coord_case_tag);
    run.check(&cases, |case, _guard| {
        let checked = match case {
            CoordCase::Millimetres(millimetres) => {
                property_oracles::check_mm_case(&profile, millimetres)
            }
            CoordCase::Units(units) => property_oracles::check_units_case(&profile, units),
            CoordCase::OrderedMillimetres(left, right) => {
                property_oracles::check_monotonic_pair(&profile, left, right)
            }
        };
        if let Err(error) = checked {
            prop_assert!(false, "{}", error);
        }
        Ok(())
    })
    .expect("coordinate conversion charter");
}

// ============================================================================
// H-IDS: bounded allocation and representable modifier parents
// ============================================================================

/// One generated ID case. The variant tag is structural, so shrinking cannot
/// move a supported parent into the unsupported arm, nor an allocation length
/// into a modifier case.
#[derive(Debug, Clone)]
enum IdCase {
    /// A bounded number of allocations from a fresh generator.
    Allocations(u64),
    /// A parent inside the representable range, with bounded text and
    /// integer-grid footprint inputs.
    SupportedModifier {
        parent: u64,
        object_id: String,
        footprint: Vec<ExPolygon>,
    },
    /// A parent outside the representable range: `modifier_sub_region_id_fits`
    /// must refuse it. Minting it anyway is an assertion, observed once by the
    /// deterministic contract target rather than per generated case.
    UnsupportedParent {
        /// Parent identifier rejected by the public representability predicate.
        parent: u64,
    },
}

/// Integer-grid footprints with at most `max_points` total points.
///
/// The empty case (no points at all) and a holed shape arise from the same
/// split: the first `contour_len` points form the contour and every remaining
/// point joins one hole ring, so the total never exceeds the bound. No float is
/// involved, so the geometry is exactly reproducible and shrinking stays inside
/// the bound.
fn footprint_cases(max_points: usize) -> BoxedStrategy<Vec<ExPolygon>> {
    let grid = 0_i64..=64;
    (
        0_usize..=max_points,
        proptest::collection::vec((grid.clone(), grid), 0..=max_points),
    )
        .prop_map(move |(contour_len, points)| {
            let contour_len = contour_len.min(points.len());
            let (contour, rest) = points.split_at(contour_len);
            let holes = if rest.is_empty() {
                Vec::new()
            } else {
                vec![rest.to_vec()]
            };
            property_oracles::footprint(contour, &holes)
        })
        .boxed()
}

fn id_cases(
    max_allocations: u64,
    max_id_bytes: usize,
    max_footprint_points: usize,
    parent_limit: u64,
) -> BoxedStrategy<IdCase> {
    // `id_text`'s UUID family needs 36 bytes; the complement family covers
    // narrower future bounds without weakening the current ones.
    let text_kind = if max_id_bytes >= 36 {
        IdTextKind::UuidSyntax
    } else {
        IdTextKind::OtherText
    };
    // The variant is pinned per case (`mode_locked`): a `prop_oneof!` union can
    // shrink a supported parent into the allocation arm or into the unsupported
    // arm, which would silently drop the mode a case was generated for.
    property_oracles::mode_locked(vec![0_u8, 1, 2], move |mode| match mode {
        0 => (0..=max_allocations).prop_map(IdCase::Allocations).boxed(),
        1 => (
            0..=parent_limit,
            id_text(text_kind, max_id_bytes).expect("bounded identifier-text domain"),
            footprint_cases(max_footprint_points),
        )
            .prop_map(|(parent, object_id, footprint)| IdCase::SupportedModifier {
                parent,
                object_id,
                footprint,
            })
            .boxed(),
        _ => proptest::sample::select(vec![parent_limit + 1, u64::MAX])
            .prop_map(|parent| IdCase::UnsupportedParent { parent })
            .boxed(),
    })
}

#[test]
fn proptest_entity_and_modifier_ids() {
    let run = PropertyRun::new("H-IDS", "proptest_entity_and_modifier_ids")
        .expect("use the registry-backed property command");
    let max_allocations = run.bound("max_allocations").expect("allocation bound");
    let max_id_bytes = usize::try_from(run.bound("max_id_bytes").expect("identifier byte bound"))
        .expect("the identifier byte bound must fit usize");
    let max_footprint_points =
        usize::try_from(run.bound("max_footprint_points").expect("footprint bound"))
            .expect("the footprint bound must fit usize");

    let stride = MODIFIER_VARIANT_REGION_ID_STRIDE;
    let parent_limit = property_oracles::representable_parent_limit();

    // --- mandatory allocation witnesses, on every execution ----------------
    let allocate = |count: u64| -> Vec<u64> {
        let generator = LayerEntityIdGen::new();
        (0..count).map(|_| generator.next()).collect()
    };
    assert_eq!(
        allocate(0),
        Vec::<u64>::new(),
        "a fresh generator allocates nothing for zero requests"
    );
    assert_eq!(allocate(1), vec![1], "the first fresh identifier is 1");
    for count in 1..=64_u64 {
        let actual = allocate(count);
        assert_eq!(
            actual,
            property_oracles::allocation_model(count),
            "{count} fresh allocations must equal the mathematical sequence 1..={count}"
        );
        assert!(
            !actual.contains(&0),
            "the reserved zero sentinel is never allocated"
        );
    }
    // test-quality: determinism pin — the protected contract is that two fresh
    // `LayerEntityIdGen`s issue the identical sequence; the self-comparison is the
    // assertion, and the 1..=64 loop above independently pins the values.
    assert_eq!(
        allocate(16),
        allocate(16),
        "two fresh generators must produce the same sequence"
    );

    // --- derived representable-parent boundary -----------------------------
    assert!(
        modifier_sub_region_id_fits(parent_limit),
        "the derived limit P must be representable"
    );
    assert!(
        !modifier_sub_region_id_fits(parent_limit + 1),
        "P + 1 must not be representable"
    );
    assert!(
        !modifier_sub_region_id_fits(u64::MAX),
        "u64::MAX must not be representable"
    );
    for parent in [
        0,
        1,
        2,
        stride - 1,
        stride,
        stride + 1,
        parent_limit - 1,
        parent_limit,
    ] {
        assert_eq!(
            property_oracles::payload_fits_model(parent),
            modifier_sub_region_id_fits(parent),
            "the independent payload model must agree with the production predicate at {parent}"
        );
    }
    assert_eq!(
        property_oracles::payload_fits_model(parent_limit + 1),
        modifier_sub_region_id_fits(parent_limit + 1),
        "the model must agree with the production predicate just past P"
    );

    // --- supported-parent namespace, payload and decode --------------------
    let footprints = [
        property_oracles::footprint(&[], &[]),
        property_oracles::footprint(
            &[(0, 0), (20, 0), (20, 20), (0, 20)],
            &[vec![(5, 5), (6, 5), (5, 6)]],
        ),
    ];
    let objects = ["obj", "modifier-alpha"];
    for parent in [0_u64, 1, 2, stride, parent_limit] {
        assert!(modifier_sub_region_id_fits(parent));
        for (index, footprint) in footprints.iter().enumerate() {
            let object_id = objects[index];
            let id = modifier_sub_region_id(parent, object_id, footprint);
            assert_eq!(id >> 63, 1, "minted ids carry the namespace marker");
            assert_ne!(id, MODIFIER_FOOTPRINT_REGION_ID);
            assert!(is_modifier_namespace_id(id));
            assert_eq!(modifier_base_region_id(id), Some(parent));
            let (quotient, remainder) =
                property_oracles::decode_model(id).expect("a minted id decodes");
            assert_eq!(quotient, parent);
            assert!(
                (1..stride).contains(&remainder),
                "payload remainder {remainder} must lie in 1..{stride}"
            );
            // test-quality: determinism pin on `modifier_sub_region_id`; the
            // namespace/payload/decode assertions above are the independent checks.
            assert_eq!(
                id,
                modifier_sub_region_id(parent, object_id, footprint),
                "identical inputs must mint identical ids"
            );
        }
    }

    // Distinct parents cannot share an id for identical object/footprint
    // inputs. Different object/footprint inputs CAN collide inside the bounded
    // stride, so no universal injectivity (or unequal-hash) claim is made.
    let shared = &footprints[1];
    let shared_ids: Vec<u64> = [0_u64, 1, 2, stride, parent_limit]
        .iter()
        .map(|&parent| modifier_sub_region_id(parent, objects[0], shared))
        .collect();
    for (index, left) in shared_ids.iter().enumerate() {
        for right in &shared_ids[index + 1..] {
            assert_ne!(left, right, "distinct parents must not share a minted id");
        }
    }

    // --- sentinel and namespace membership --------------------------------
    assert_eq!(modifier_base_region_id(MODIFIER_FOOTPRINT_REGION_ID), None);
    assert_eq!(
        property_oracles::decode_model(MODIFIER_FOOTPRINT_REGION_ID),
        None
    );
    for ordinary in [0_u64, 1, 12_345, u64::MAX >> 1] {
        assert_eq!(modifier_base_region_id(ordinary), None);
        assert_eq!(property_oracles::decode_model(ordinary), None);
    }
    // Namespace membership is not provenance validation: an arbitrary
    // bit-marked value decodes even though it was never minted.
    let never_minted = (1_u64 << 63) | (7 * stride + 3);
    assert!(is_modifier_namespace_id(never_minted));
    assert_eq!(modifier_base_region_id(never_minted), Some(7));
    assert_eq!(property_oracles::decode_model(never_minted), Some((7, 3)));

    // --- sampled cases -----------------------------------------------------
    let cases = id_cases(
        max_allocations,
        max_id_bytes,
        max_footprint_points,
        parent_limit,
    );
    property_oracles::assert_mode_preserved(&cases, "H-IDS", id_case_tag);
    run.check(&cases, |case, guard| {
        match case {
            IdCase::Allocations(count) => {
                let actual: Vec<u64> = (0..count).map(|_| guard.entity_ids().next()).collect();
                prop_assert_eq!(
                    actual,
                    property_oracles::allocation_model(count),
                    "{} fresh allocations must equal the mathematical sequence 1..=n",
                    count
                );
            }
            IdCase::SupportedModifier {
                parent,
                object_id,
                footprint,
            } => {
                prop_assert!(
                    modifier_sub_region_id_fits(parent),
                    "generated parent {} must be representable",
                    parent
                );
                let id = modifier_sub_region_id(parent, &object_id, &footprint);
                prop_assert_eq!(id >> 63, 1, "minted ids carry the namespace marker");
                prop_assert_ne!(id, MODIFIER_FOOTPRINT_REGION_ID);
                prop_assert!(is_modifier_namespace_id(id));
                prop_assert_eq!(modifier_base_region_id(id), Some(parent));
                let decoded = property_oracles::decode_model(id);
                prop_assert!(decoded.is_some(), "a minted id must land in the namespace");
                if let Some((quotient, remainder)) = decoded {
                    prop_assert_eq!(quotient, parent);
                    prop_assert!(
                        (1..MODIFIER_VARIANT_REGION_ID_STRIDE).contains(&remainder),
                        "payload remainder {} must lie in 1..{}",
                        remainder,
                        MODIFIER_VARIANT_REGION_ID_STRIDE
                    );
                }
                prop_assert_eq!(
                    id,
                    modifier_sub_region_id(parent, &object_id, &footprint),
                    "identical inputs must mint identical ids"
                );
            }
            IdCase::UnsupportedParent { parent } => {
                // The public predicate is the rejection seam: an unsupported
                // parent is refused here. Minting it anyway aborts the process
                // through `assert!`, so the documented assertion text is
                // observed once, deterministically, by
                // `ir_id_parent_and_sentinel_rejections`
                // (`crates/slicer-ir/tests/property_ir_contracts.rs`) instead
                // of being re-triggered for every generated case. That keeps
                // this property's runner log free of panic output while still
                // exercising the boundary across the whole sampled domain.
                prop_assert!(
                    !modifier_sub_region_id_fits(parent),
                    "generated parent {} must be outside the representable range",
                    parent
                );
            }
        }
        Ok(())
    })
    .expect("entity and modifier id charter");
}

// ============================================================================
// H-IR-SERDE: bounded finite serialization, not a whole-IR validator
// ============================================================================

/// Field-level observation of one entity, captured before encoding.
///
/// Integer identity, enum identity, optional presence and selected float bit
/// patterns are recorded separately from the encoding, so the round-trip
/// assertions do not reuse the encoder as their own oracle.
#[derive(Debug, Clone, PartialEq)]
struct EntityObservation {
    entity_id: u64,
    role: ExtrusionRole,
    region_key: RegionKey,
    topo_order: u32,
    tool_index: u32,
    path_role: ExtrusionRole,
    speed_factor_bits: u32,
    path_tool_index: Option<u32>,
    order_lock: Option<u64>,
    point_count: usize,
    first_point_bits: [u32; 5],
}

/// Field-level observation of one layer's selected serializable slice.
#[derive(Debug, Clone, PartialEq)]
struct LayerObservation {
    global_layer_index: u32,
    z_bits: u32,
    entities: Vec<EntityObservation>,
    travels: Vec<(u64, [Option<u32>; 4])>,
    speed_profiles: Vec<(u64, Vec<u32>)>,
    support_rows: Vec<(u64, String, String, Vec<String>)>,
}

fn option_bits(value: Option<f32>) -> Option<u32> {
    value.map(f32::to_bits)
}

fn observe_layers(layers: &[LayerCollectionIR]) -> Vec<LayerObservation> {
    layers
        .iter()
        .map(|layer| LayerObservation {
            global_layer_index: layer.global_layer_index,
            z_bits: layer.z.to_bits(),
            entities: layer
                .ordered_entities
                .iter()
                .map(|entity| {
                    let first = entity.path.points.first().copied().unwrap_or_default();
                    EntityObservation {
                        entity_id: entity.entity_id,
                        role: entity.role.clone(),
                        region_key: entity.region_key.clone(),
                        topo_order: entity.topo_order,
                        tool_index: entity.tool_index,
                        path_role: entity.path.role.clone(),
                        speed_factor_bits: entity.path.speed_factor.to_bits(),
                        path_tool_index: entity.path.tool_index,
                        order_lock: entity.path.order_lock,
                        point_count: entity.path.points.len(),
                        first_point_bits: [
                            first.x.to_bits(),
                            first.y.to_bits(),
                            first.z.to_bits(),
                            first.width.to_bits(),
                            first.flow_factor.to_bits(),
                        ],
                    }
                })
                .collect(),
            travels: layer
                .travel_moves
                .iter()
                .map(|travel| {
                    (
                        travel.entity_id,
                        [
                            option_bits(travel.x),
                            option_bits(travel.y),
                            option_bits(travel.z),
                            option_bits(travel.f),
                        ],
                    )
                })
                .collect(),
            speed_profiles: layer
                .speed_profiles
                .iter()
                .map(|profile| {
                    (
                        profile.entity_id,
                        profile
                            .factors
                            .iter()
                            .map(|factor| factor.to_bits())
                            .collect(),
                    )
                })
                .collect(),
            support_rows: layer
                .support_entity_identities
                .iter()
                .map(|identity| {
                    (
                        identity.entity_id,
                        identity.family_id.clone(),
                        identity.body_id.clone(),
                        identity.demand_ids.clone(),
                    )
                })
                .collect(),
        })
        .collect()
}

fn serde_cases(
    domain: EntityDomain,
    max_travels: usize,
) -> Result<BoxedStrategy<(Vec<LayerCollectionIR>, Vec<ExPolygon>)>, DomainError> {
    let entity_count = domain.max_entities;
    let layer_count = domain.max_layers;
    let choices = proptest::collection::vec(
        (
            proptest::collection::vec(any::<u8>(), 0..=entity_count),
            proptest::collection::vec(any::<u64>(), 0..=entity_count),
            proptest::collection::vec(any::<u8>(), 0..=max_travels),
        ),
        0..=layer_count,
    );
    // Integer-grid geometry is the exact-`Point2` half of the selected slice:
    // no float ever participates in its identity.
    let geometry = (
        proptest::collection::vec((-64_i64..=64, -64_i64..=64), 0..=8),
        proptest::collection::vec(
            proptest::collection::vec((-64_i64..=64, -64_i64..=64), 0..=4),
            0..=2,
        ),
    )
        .prop_map(|(contour, holes)| property_oracles::footprint(&contour, &holes));
    Ok((entity_layers(domain)?, choices, geometry)
        .prop_map(move |(layers, choices, footprint)| {
            let mut layers = layers;
            for (index, layer) in layers.iter_mut().enumerate() {
                let (tools, locks, travels) = choices.get(index).cloned().unwrap_or_default();
                augment_layer(layer, &tools, &locks, &travels);
            }
            (layers, footprint)
        })
        .boxed())
}

/// Attach the generated tool selectors, ordering locks, travels and side tables
/// to one layer.
///
/// Extracted so the sampled cases and the deterministic non-empty witness share
/// exactly the same augmentation: the witness would otherwise certify a shape
/// the generator never produces.
fn augment_layer(layer: &mut LayerCollectionIR, tools: &[u8], locks: &[u64], travels: &[u8]) {
    for (entity_index, entity) in layer.ordered_entities.iter_mut().enumerate() {
        let selector = tools.get(entity_index).copied().unwrap_or(0);
        entity.path.tool_index = (selector % 2 == 1).then_some(u32::from(selector));
        entity.path.order_lock = locks
            .get(entity_index)
            .filter(|lock| *lock % 2 == 0)
            .copied();
        entity.tool_index = u32::try_from(entity_index % 3).expect("small selector");
    }
    let anchor_ids: Vec<u64> = layer
        .ordered_entities
        .iter()
        .map(|entity| entity.entity_id)
        .collect();
    if !anchor_ids.is_empty() {
        layer.travel_moves = travels
            .iter()
            .enumerate()
            .map(|(travel_index, seed)| {
                let dyadic =
                    |offset: u8| f32::from(i16::from(seed.wrapping_add(offset)) % 64) / 8.0;
                // exhaustive: pins every travel field for the round trip
                TravelMove {
                    entity_id: anchor_ids[(travel_index * 7) % anchor_ids.len()],
                    x: (seed % 2 == 0).then(|| dyadic(1)),
                    y: (seed % 3 == 0).then(|| dyadic(5)),
                    z: (seed % 5 == 0).then(|| dyadic(9)),
                    f: (seed % 7 == 0).then(|| dyadic(13)),
                }
            })
            .collect();
    }
    // Side tables stay keyed to real entity ids and bounded by the entity's own
    // point count, so a shrink cannot strand a row.
    layer.speed_profiles = layer
        .ordered_entities
        .iter()
        .enumerate()
        .filter(|(entity_index, entity)| entity_index % 2 == 0 && !entity.path.points.is_empty())
        .map(|(_, entity)| EntitySpeedProfile {
            entity_id: entity.entity_id,
            factors: entity.path.points.iter().map(|point| point.width).collect(),
        })
        .collect();
    layer.support_entity_identities = layer
        .ordered_entities
        .iter()
        .enumerate()
        .filter(|(entity_index, _)| entity_index % 2 == 1)
        .map(|(entity_index, entity)| SupportEntityIdentity {
            entity_id: entity.entity_id,
            family_id: format!("family-{entity_index}"),
            body_id: format!("body-{entity_index}"),
            demand_ids: vec![format!("demand-{entity_index}")],
        })
        .collect();
}

#[test]
fn proptest_ir_serialization_and_defaults() {
    let run = PropertyRun::new("H-IR-SERDE", "proptest_ir_serialization_and_defaults")
        .expect("use the registry-backed property command");
    let max_entities = usize::try_from(run.bound("max_entities").expect("entity bound"))
        .expect("entity bound must fit usize");
    let max_travels = usize::try_from(run.bound("max_travels").expect("travel bound"))
        .expect("travel bound must fit usize");
    let max_points = usize::try_from(run.bound("max_points").expect("point bound"))
        .expect("point bound must fit usize");
    let max_layers = usize::try_from(run.bound("max_layers").expect("layer bound"))
        .expect("layer bound must fit usize");
    let domain = EntityDomain {
        roles: vec![
            ExtrusionRole::OuterWall,
            ExtrusionRole::InnerWall,
            ExtrusionRole::SparseInfill,
            ExtrusionRole::SupportMaterial,
        ],
        max_entities,
        max_points,
        max_layers,
    };
    // A substantive (non-empty, multi-entity, travelling, side-tabled) layer is
    // round-tripped deterministically on every execution, so an all-empty
    // sampled population could never be mistaken for coverage of this charter.
    let mut substantive = LayerCollectionIR {
        ordered_entities: vec![
            PrintEntity {
                entity_id: 1,
                path: extrusion_path3d_base(ExtrusionRole::OuterWall),
                ..print_entity_base(ExtrusionRole::OuterWall)
            },
            PrintEntity {
                entity_id: 2,
                path: extrusion_path3d_base(ExtrusionRole::InnerWall),
                ..print_entity_base(ExtrusionRole::InnerWall)
            },
        ],
        ..Default::default()
    };
    for entity in &mut substantive.ordered_entities {
        entity.path.points = vec![
            Point3WithWidth {
                x: 0.125,
                y: -0.25,
                width: 0.5,
                flow_factor: 1.0,
                ..Default::default()
            },
            Point3WithWidth {
                x: 1.5,
                y: 2.25,
                width: 0.375,
                flow_factor: 0.875,
                ..Default::default()
            },
        ];
    }
    augment_layer(&mut substantive, &[1, 3], &[0, 7], &[0, 1, 2]);
    assert!(
        !substantive.travel_moves.is_empty() && !substantive.speed_profiles.is_empty(),
        "the deterministic witness must carry travels and side-table rows"
    );
    let witness_layers = std::slice::from_ref(&substantive);
    let before = observe_layers(witness_layers);
    let bytes = postcard::to_allocvec(&substantive).expect("witness is Postcard-encodable");
    let decoded: LayerCollectionIR = postcard::from_bytes(&bytes).expect("witness decodes");
    assert_eq!(
        observe_layers(std::slice::from_ref(&decoded)),
        before,
        "the substantive witness must survive Postcard unchanged"
    );
    let json = serde_json::to_string(&substantive).expect("witness is JSON-encodable");
    let decoded: LayerCollectionIR = serde_json::from_str(&json).expect("witness JSON decodes");
    assert_eq!(
        observe_layers(std::slice::from_ref(&decoded)),
        before,
        "the substantive witness must survive JSON unchanged"
    );

    let cases = serde_cases(domain, max_travels).expect("bounded finite layer domain");
    run.check(&cases, |(layers, footprints), _guard| {
        let before = observe_layers(&layers);

        // test-quality: the encoder/decoder pair (postcard::to_allocvec /
        // postcard::from_bytes and serde_json::to_string / from_str) is the
        // surface under test; correctness of the round trip is judged against
        // `observe_layers`, which reads fields directly and never calls either
        // codec.
        let postcard_bytes = postcard::to_allocvec(&layers).expect("layers are Postcard-encodable");
        let from_postcard: Vec<LayerCollectionIR> =
            postcard::from_bytes(&postcard_bytes).expect("Postcard bytes decode");
        prop_assert_eq!(
            &from_postcard,
            &layers,
            "Postcard round trip must preserve the generated finite layers"
        );
        prop_assert_eq!(
            observe_layers(&from_postcard),
            before.clone(),
            "Postcard must preserve ids, roles, keys, float bits and side tables"
        );

        let json = serde_json::to_string(&layers).expect("layers are JSON-encodable");
        let from_json: Vec<LayerCollectionIR> =
            serde_json::from_str(&json).expect("finite JSON decodes");
        prop_assert_eq!(
            &from_json,
            &layers,
            "JSON round trip must preserve the generated finite layers"
        );
        prop_assert_eq!(
            observe_layers(&from_json),
            before,
            "JSON must preserve ids, roles, keys, float bits and side tables"
        );

        // Exact `Point2` integer identity, both codecs, including extrema that
        // a float round trip would destroy.
        let mut exact = footprints.clone();
        exact.push(ExPolygon {
            contour: slicer_ir::Polygon {
                points: vec![
                    Point2 {
                        x: i64::MIN,
                        y: i64::MAX,
                    },
                    Point2 { x: 0, y: 0 },
                ],
            },
            holes: Vec::new(),
        });
        let bytes = postcard::to_allocvec(&exact).expect("integer geometry is Postcard-encodable");
        let decoded: Vec<ExPolygon> = postcard::from_bytes(&bytes).expect("integer bytes decode");
        prop_assert_eq!(
            &decoded,
            &exact,
            "Postcard must keep integer coordinates exact"
        );
        let json = serde_json::to_string(&exact).expect("integer geometry is JSON-encodable");
        let decoded: Vec<ExPolygon> = serde_json::from_str(&json).expect("integer JSON decodes");
        prop_assert_eq!(&decoded, &exact, "JSON must keep integer coordinates exact");
        Ok(())
    })
    .expect("IR serialization and defaults charter");
}

// ============================================================================
// H-CONFIG-INTERN: independent equality/hash and interner model
// ============================================================================

/// One generated configuration seed. The variant tag keeps the two labelled
/// modes apart: `Finite` builds compatible structural fixtures from a bounded
/// magnitude, `Raw` builds representation-contract fixtures that may carry
/// signed zeros, infinities or NaN payloads and are never claimed valid.
#[derive(Debug, Clone)]
enum ConfigSeed {
    /// Compatible structural fixture inside the checked magnitude bound.
    Finite {
        layer_height: u8,
        line_height: u8,
        speed: u8,
        percent: Option<(u8, bool)>,
        option: u8,
        sequence: usize,
        text: usize,
        depth: usize,
        breadth: usize,
    },
    /// Raw representation fixture: exceptional bits are deliberate.
    Raw {
        layer_height_bits: u64,
        speed_bits: u32,
        option_bits: Option<u32>,
        sequence: usize,
        depth: usize,
        breadth: usize,
    },
    /// A bounded scalar pushed through the real `apply_cli_key` seam, so the
    /// shared `ScalarConfigDomain` helpers feed an actual config field.
    Scalar(ConfigValue),
    /// A bounded holder string pushed through `apply_cli_key`.
    Holder(String),
    /// The declared-field roster axis (packet 18 step 3): `arm` seeds the
    /// deterministic draw of `max_declared_mutations` distinct
    /// `ResolvedConfig::FIELD_NAMES` indices, each applied to a fresh default
    /// config with cleared sequences via the same mutate-style change the
    /// roster test uses.
    Declared {
        /// Seed byte for the deterministic distinct-index draw (no `rand`).
        arm: u8,
    },
    /// The previous configuration rebuilt from its canonical Postcard bytes,
    /// so equality comes from an independent construction path rather than a
    /// clone of the same value.
    Repeat,
}

fn bounded_magnitude(bound: f64, index: u8) -> f64 {
    // Strictly positive quarter-steps, never above the declared magnitude.
    let steps = f64::from(index % 32) + 1.0;
    (bound * steps / 32.0).min(bound)
}

/// Clamp the extension shape so its **total** list-element count fits the
/// budget.
///
/// Delegates to `property_oracles::clamped_extension_shape`, which counts
/// `b + b^2 + ... + b^d` rather than only the innermost leaves: a depth-2,
/// breadth-2 tree allocates six list elements, not four.
fn bounded_extension_shape(depth: usize, breadth: usize, budget: usize) -> (usize, usize) {
    property_oracles::clamped_extension_shape(depth, breadth, budget)
}

/// Deterministic draw of `count` distinct `ResolvedConfig::FIELD_NAMES`
/// indices from the seed byte.
///
/// A partial Fisher-Yates shuffle driven by a xorshift64 stream seeded from
/// `arm` — no `rand`: the same arm always draws the same distinct indices in
/// the same order, so the declared-roster axis is reproducible under
/// proptest's seeded runner and shrinks inside its pinned mode. `count` is
/// clamped to the roster length.
fn declared_roster_indices(arm: u8, count: usize) -> Vec<usize> {
    let roster_len = ResolvedConfig::FIELD_NAMES.len();
    let count = count.min(roster_len);
    let mut order: Vec<usize> = (0..roster_len).collect();
    // The high bits of the constant keep the state nonzero for every arm.
    let mut state = u64::from(arm) ^ 0x9E37_79B9_7F4A_7C15;
    for index in 0..count {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let swap = index + (state as usize % (roster_len - index));
        order.swap(index, swap);
    }
    order[..count].to_vec()
}

/// Declared-field mutation oracle: change exactly one declared field of
/// `config`, the same mutate-style change the roster test
/// (`resolved_config_eq_hash_cover_tdd.rs`) uses.
///
/// Returns `false` when `field` names no declaration this table knows how to
/// mutate — every caller iterates `ResolvedConfig::FIELD_NAMES` and asserts
/// `true`, so a newly declared field without an arm fails loudly instead of
/// passing silently. CLI-bound fields go through the production
/// `ResolvedConfig::apply_cli_key` seam; the four non-CLI declarations and
/// `extensions` are mutated by direct assignment. `support_enabled` is the one
/// declaration whose CLI key (`enable_support`) differs from its field ident.
///
/// List-valued mutations stay small (two `printable_area` elements, one
/// `fill_authored_coloring` element, a scalar `extensions` entry) so a config
/// carrying every list-valued mutation at once still fits the routine
/// `max_list_len = 4` total-list budget from the cleared base.
fn mutate_declared_field(config: &mut ResolvedConfig, field: &str) -> bool {
    // Non-CLI declarations: direct field assignment, each flipping to a value
    // that differs from the current one so a default change cannot turn the
    // mutation into a no-op.
    match field {
        "wall_generator" => {
            config.wall_generator = match config.wall_generator {
                WallGenerator::Classic => WallGenerator::Arachne,
                WallGenerator::Arachne => WallGenerator::Classic,
            };
            return true;
        }
        "infill_type" => {
            config.infill_type = if config.infill_type == InfillType::Grid {
                InfillType::Gyroid
            } else {
                InfillType::Grid
            };
            return true;
        }
        "support_type" => {
            config.support_type = if config.support_type == SupportType::NormalAuto {
                SupportType::TreeAuto
            } else {
                SupportType::NormalAuto
            };
            return true;
        }
        "flat_bridge_closing_join" => {
            config.flat_bridge_closing_join = if config.flat_bridge_closing_join == "miter" {
                "round".to_string()
            } else {
                "miter".to_string()
            };
            return true;
        }
        "extensions" => {
            config
                .extensions
                .insert("mutate_probe".to_string(), ConfigValue::Int(1));
            return true;
        }
        _ => {}
    }

    // CLI-bound declarations: the CLI key equals the field ident except for
    // `support_enabled` (`enable_support`).
    let key = if field == "support_enabled" {
        "enable_support"
    } else {
        field
    };

    let value: ConfigValue = match field {
        // f64 / f32 scalar floats (extract_f64, extract_float,
        // extract_percent_float, extract_float_or_first): 123.5 differs from
        // every default in this group.
        "layer_height"
        | "line_width"
        | "initial_layer_print_height"
        | "filament_density"
        | "filament_diameter"
        | "outer_wall_speed"
        | "inner_wall_speed"
        | "arachne_min_feature_size"
        | "sparse_infill_density"
        | "infill_direction"
        | "minimum_sparse_infill_area"
        | "sparse_infill_speed"
        | "solid_infill_speed"
        | "gcode_resolution"
        | "infill_resolution"
        | "infill_overlap"
        | "support_resolution"
        | "min_segment_length"
        | "perimeter_arc_tolerance"
        | "slice_closing_radius"
        | "support_threshold_angle"
        | "support_layer_height_mm"
        | "support_expansion"
        | "support_top_z_distance"
        | "support_bottom_z_distance"
        | "support_object_first_layer_gap"
        | "nonplanar_max_angle_deg"
        | "nonplanar_amplitude"
        | "smoothificator_target_height"
        | "printable_height"
        | "retract_length"
        | "pressure_advance"
        | "filament_flush_volumetric_speed"
        | "mmu_segmented_region_max_width"
        | "mmu_segmented_region_interlocking_depth" => ConfigValue::Float(123.5),
        // u32 fields (extract_int_as_u32, extract_u32_or_first): 7 differs
        // from every default in this group.
        "wall_loops"
        | "top_shell_layers"
        | "bottom_shell_layers"
        | "gcode_xy_decimals"
        | "enforce_support_layers"
        | "nonplanar_shell_count"
        | "filament_flush_temp" => ConfigValue::Int(7),
        // bool fields: the negation of each field's default
        // (`support_remove_small_overhang` is the one that defaults to true).
        "support_enabled"
        | "disable_m73"
        | "bridge_no_support"
        | "support_critical_regions_only"
        | "manual_filament_change"
        | "enable_prime_tower"
        | "mmu_segmented_region_interlocking_beam"
        | "silent_mode"
        | "enable_pressure_advance"
        | "smoothificator_adaptive" => ConfigValue::Bool(true),
        "support_remove_small_overhang" => ConfigValue::Bool(false),
        // String holders (extract_string): all default to "rectilinear-infill".
        "top_fill_holder" | "bottom_fill_holder" | "bridge_fill_holder" | "sparse_fill_holder" => {
            ConfigValue::String("mutated-holder".to_string())
        }
        // ResolvedFloatOrPercent fields (extract_float_or_percent).
        "initial_layer_line_width" | "support_threshold_overlap" | "support_line_width" => {
            ConfigValue::FloatOrPercent {
                value: 77.0,
                is_percent: true,
            }
        }
        // Vec<String> (extract_string_list): the default is empty.
        "fill_authored_coloring" => {
            ConfigValue::List(vec![ConfigValue::String("claim:mutated".to_string())])
        }
        // Vec<f64> (extract_float_list): two elements, inside the routine budget.
        "printable_area" => {
            ConfigValue::List(vec![ConfigValue::Float(1.0), ConfigValue::Float(2.0)])
        }
        // Option<MachineLimitPair> (extract_machine_limit_pair): default None.
        "machine_max_acceleration_extruding"
        | "machine_max_acceleration_travel"
        | "machine_max_speed_x"
        | "machine_max_speed_y"
        | "machine_max_speed_z"
        | "machine_max_speed_e"
        | "machine_max_jerk_x"
        | "machine_max_jerk_y"
        | "machine_max_jerk_z"
        | "machine_max_jerk_e" => {
            ConfigValue::List(vec![ConfigValue::Float(9.0), ConfigValue::Float(5.0)])
        }
        // No arm: callers iterate the generated roster and assert `true`, so an
        // uncovered declaration fails loudly.
        _ => return false,
    };

    matches!(config.apply_cli_key(key, &value), Ok(true))
}

fn config_from_seed(
    seed: &ConfigSeed,
    previous: Option<&ResolvedConfig>,
    max_abs_value: f64,
    max_list_len: usize,
    max_list_depth: usize,
    max_declared_mutations: usize,
) -> ResolvedConfig {
    let config = match seed {
        ConfigSeed::Finite {
            layer_height,
            line_height,
            speed,
            percent,
            option,
            sequence,
            text,
            depth,
            breadth,
        } => {
            let depth = (*depth).min(max_list_depth);
            let (depth, breadth) = bounded_extension_shape(depth, *breadth, max_list_len);
            let mut config = ResolvedConfig {
                layer_height: bounded_magnitude(max_abs_value, *layer_height),
                initial_layer_print_height: bounded_magnitude(
                    max_abs_value,
                    line_height.wrapping_add(7),
                ),
                line_width: bounded_magnitude(max_abs_value, line_height.wrapping_add(3)),
                outer_wall_speed: bounded_magnitude(max_abs_value, *speed) as f32,
                ..Default::default()
            };
            if let Some((value, is_percent)) = percent {
                config = property_oracles::with_float_or_percent(
                    &config,
                    bounded_magnitude(max_abs_value, *value),
                    *is_percent,
                );
            }
            config = property_oracles::with_option(
                &config,
                (*option % 2 == 1).then(|| bounded_magnitude(max_abs_value, *option) as f32),
            );
            let nodes = property_oracles::extension_node_count(depth, breadth)
                .expect("a clamped extension shape cannot overflow");
            let budget = max_list_len.saturating_sub(nodes);
            let seq = sequence % (budget / 2 + 1);
            let txt = text % (budget - seq + 1);
            config = property_oracles::with_sequence(&config, seq);
            config = property_oracles::with_text_sequence(&config, txt);
            property_oracles::with_extension(&config, depth, breadth)
        }
        ConfigSeed::Raw {
            layer_height_bits,
            speed_bits,
            option_bits,
            sequence,
            depth,
            breadth,
        } => {
            let depth = (*depth).min(max_list_depth);
            let (depth, breadth) = bounded_extension_shape(depth, *breadth, max_list_len);
            let mut config = ResolvedConfig {
                layer_height: f64::from_bits(*layer_height_bits),
                outer_wall_speed: f32::from_bits(*speed_bits),
                ..Default::default()
            };
            config = property_oracles::with_option(&config, option_bits.map(f32::from_bits));
            let nodes = property_oracles::extension_node_count(depth, breadth)
                .expect("a clamped extension shape cannot overflow");
            let budget = max_list_len.saturating_sub(nodes);
            config = property_oracles::with_sequence(&config, sequence % (budget + 1));
            property_oracles::with_extension(&config, depth, breadth)
        }
        ConfigSeed::Scalar(value) => {
            // The default `bed_shape` alone is eight list elements, which already
            // exceeds the routine total budget; every arm that is not the finite
            // or raw grid must start from an empty-sequence base.
            let mut config = ResolvedConfig {
                layer_height: bounded_magnitude(max_abs_value, 3),
                ..Default::default()
            };
            config = property_oracles::with_sequence(&config, 0);
            config = property_oracles::with_text_sequence(&config, 0);
            let applied = config
                .apply_cli_key("wall_loops", value)
                .expect("the bounded scalar domain keeps wall_loops inside u32");
            assert!(applied, "wall_loops must be a bound CLI key");
            config
        }
        ConfigSeed::Holder(text) => {
            let mut config = ResolvedConfig {
                layer_height: bounded_magnitude(max_abs_value, 5),
                ..Default::default()
            };
            config = property_oracles::with_sequence(&config, 0);
            config = property_oracles::with_text_sequence(&config, 0);
            let applied = config
                .apply_cli_key("top_fill_holder", &ConfigValue::String(text.clone()))
                .expect("a bounded holder string is accepted");
            assert!(applied, "top_fill_holder must be a bound CLI key");
            config
        }
        ConfigSeed::Declared { arm } => {
            // The declared-roster axis (packet 18 step 3, AC-4): draw
            // `max_declared_mutations` distinct `ResolvedConfig::FIELD_NAMES`
            // indices deterministically from the arm byte and apply each
            // mutation in order to a fresh default whose sequences are
            // cleared — the default's eight-element `printable_area` bed
            // already exceeds the routine total-list budget, so the axis
            // composes with `max_list_len` only from an empty-sequence base.
            let base = ResolvedConfig::default();
            let base = property_oracles::with_sequence(&base, 0);
            let base = property_oracles::with_text_sequence(&base, 0);
            let mut config = base;
            for index in declared_roster_indices(*arm, max_declared_mutations) {
                let name = ResolvedConfig::FIELD_NAMES[index];
                assert!(
                    mutate_declared_field(&mut config, name),
                    "the declared-field mutation oracle must cover roster field {name}"
                );
            }
            config
        }
        ConfigSeed::Repeat => {
            // The first element of a case has no predecessor; its base must also
            // respect the total list budget, so the sequences start empty rather
            // than at the default eight-element bed.
            let previous = previous.cloned().unwrap_or_else(|| {
                let base = ResolvedConfig::default();
                let base = property_oracles::with_sequence(&base, 0);
                property_oracles::with_text_sequence(&base, 0)
            });
            let bytes = property_oracles::representation_key(&previous);
            postcard::from_bytes(&bytes).expect("canonical config bytes decode")
        }
    };
    // The packet's `max_list_len` bounds the **total** generated list elements
    // across sequences and extension trees. Checking it inside the generator
    // covers every seed arm, including the non-grid ones that start from a
    // default config and the `Repeat` arm that inherits a predecessor.
    let elements = property_oracles::config_list_elements(&config);
    assert!(
        elements <= max_list_len,
        "generated config carries {elements} list elements, exceeding the total budget {max_list_len}"
    );
    config
}

/// The per-configuration seed strategy, mode-locked per element.
fn config_seed_cases(
    max_abs_value: f64,
    max_list_len: usize,
    max_list_depth: usize,
    max_text_bytes: usize,
) -> BoxedStrategy<ConfigSeed> {
    let finite = (
        any::<u8>(),
        any::<u8>(),
        any::<u8>(),
        proptest::option::of((any::<u8>(), any::<bool>())),
        any::<u8>(),
        0_usize..=max_list_len,
        0_usize..=max_list_len,
        0_usize..=max_list_depth.max(1),
        1_usize..=4,
    )
        .prop_map(
            |(
                layer_height,
                line_height,
                speed,
                percent,
                option,
                sequence,
                text,
                depth,
                breadth,
            )| {
                ConfigSeed::Finite {
                    layer_height,
                    line_height,
                    speed,
                    percent,
                    option,
                    sequence,
                    text,
                    depth,
                    breadth,
                }
            },
        );
    let raw = (
        any::<u64>(),
        any::<u32>(),
        proptest::option::of(any::<u32>()),
        0_usize..=max_list_len,
        0_usize..=max_list_depth.max(1),
        1_usize..=4,
    )
        .prop_map(
            |(layer_height_bits, speed_bits, option_bits, sequence, depth, breadth)| {
                ConfigSeed::Raw {
                    layer_height_bits,
                    speed_bits,
                    option_bits,
                    sequence,
                    depth,
                    breadth,
                }
            },
        );
    let _ = max_abs_value;
    // The declared-roster axis: the arm byte seeds the deterministic
    // distinct-index draw applied in `config_from_seed`.
    let declared = any::<u8>().prop_map(|arm| ConfigSeed::Declared { arm });
    // Each configuration's input mode is pinned per element (`mode_locked`), so a
    // raw-bit fixture cannot shrink into a finite structural fixture or a
    // repeated equal pair into a different family. The vector grows with the
    // declared-roster mode (index 6); the existing modes keep their indices and
    // behaviour, and index 5 remains the non-finite fallback arm — the mode
    // distribution change is why the registry record bumps `generator_version`.
    property_oracles::mode_locked(vec![0_u8, 1, 2, 3, 4, 5, 6], move |mode| match mode {
        0 => finite.clone().boxed(),
        1 => raw.clone().boxed(),
        2 => Just(ConfigSeed::Repeat).boxed(),
        3 => scalar_config_values(ScalarConfigDomain::Int { min: 1, max: 8 })
            .expect("bounded integer scalar domain")
            .prop_map(ConfigSeed::Scalar)
            .boxed(),
        4 => id_text(IdTextKind::OtherText, max_text_bytes)
            .expect("bounded identifier-text domain for the holder field")
            .prop_map(ConfigSeed::Holder)
            .boxed(),
        6 => declared.clone().boxed(),
        _ => nonfinite_f64()
            .prop_map(|value| ConfigSeed::Raw {
                layer_height_bits: value.to_bits(),
                speed_bits: 0x7fc0_0001,
                option_bits: Some(0x7f80_0001),
                sequence: 0,
                depth: 0,
                breadth: 1,
            })
            .boxed(),
    })
}

fn config_cases(
    max_configs: usize,
    max_abs_value: f64,
    max_list_len: usize,
    max_list_depth: usize,
    max_text_bytes: usize,
    max_declared_mutations: usize,
) -> BoxedStrategy<Vec<ResolvedConfig>> {
    proptest::collection::vec(
        config_seed_cases(max_abs_value, max_list_len, max_list_depth, max_text_bytes),
        0..=max_configs,
    )
    .prop_map(move |seeds| {
        let mut configs: Vec<ResolvedConfig> = Vec::with_capacity(seeds.len());
        for seed in &seeds {
            let config = config_from_seed(
                seed,
                configs.last(),
                max_abs_value,
                max_list_len,
                max_list_depth,
                max_declared_mutations,
            );
            configs.push(config);
        }
        configs
    })
    .boxed()
}

#[test]
fn proptest_config_equality_hash_and_interning() {
    let run = PropertyRun::new(
        "H-CONFIG-INTERN",
        "proptest_config_equality_hash_and_interning",
    )
    .expect("use the registry-backed property command");
    let max_configs = usize::try_from(run.bound("max_configs").expect("config bound"))
        .expect("config bound must fit usize");
    let max_list_len = usize::try_from(run.bound("max_list_len").expect("list bound"))
        .expect("list bound must fit usize");
    let max_list_depth = usize::try_from(run.bound("max_list_depth").expect("depth bound"))
        .expect("depth bound must fit usize");
    let max_text_bytes = usize::try_from(run.bound("max_text_bytes").expect("text bound"))
        .expect("text bound must fit usize");
    let max_abs_value = run.bound("max_abs_config_value").expect("magnitude bound") as f64;
    let max_declared_mutations = usize::try_from(
        run.bound("max_declared_mutations")
            .expect("declared-mutations bound"),
    )
    .expect("declared-mutations bound must fit usize");
    assert!(
        max_declared_mutations >= 1,
        "max_declared_mutations must be positive so the declared-roster axis is not vacuous"
    );
    assert!(
        max_abs_value > 0.0 && max_abs_value <= 16_777_216.0,
        "max_abs_config_value must be positive and at most 2^24, got {max_abs_value}"
    );

    // --- mandatory representation witnesses --------------------------------
    let default = ResolvedConfig::default();
    let positive_zero = property_oracles::with_f64_field(&default, 0.0);
    let negative_zero = property_oracles::with_f64_field(&default, -0.0);
    assert!(
        !property_oracles::struct_eq(&positive_zero, &negative_zero),
        "bitwise config equality keeps the zero sign distinct"
    );
    assert_ne!(
        property_oracles::representation_key(&positive_zero),
        property_oracles::representation_key(&negative_zero),
        "Postcard must keep the zero sign distinct"
    );
    let nan_one = property_oracles::with_f64_field(&default, f64::from_bits(0x7ff8_0000_0000_0001));
    let nan_two = property_oracles::with_f64_field(&default, f64::from_bits(0x7ff8_0000_0000_0002));
    assert!(!property_oracles::struct_eq(&nan_one, &nan_two));
    assert_ne!(
        property_oracles::representation_key(&nan_one),
        property_oracles::representation_key(&nan_two),
        "distinct NaN payloads must stay distinct in the representation"
    );
    // Equal values, independently constructed, agree on equality and hash.
    let rebuilt: ResolvedConfig =
        postcard::from_bytes(&property_oracles::representation_key(&nan_one))
            .expect("canonical config bytes decode");
    assert!(property_oracles::struct_eq(&nan_one, &rebuilt));
    assert_eq!(
        property_oracles::hash_of(&nan_one),
        property_oracles::hash_of(&rebuilt),
        "equal values must hash equally"
    );
    // A float/percent variant change is a real equality change, not a
    // magnitude change.
    let percent = property_oracles::with_float_or_percent(&default, 50.0, true);
    let absolute = property_oracles::with_float_or_percent(&default, 50.0, false);
    assert!(!property_oracles::struct_eq(&percent, &absolute));
    // A bounded nested extension tree participates in equality, hashing and the
    // canonical representation, so extension-only changes are not invisible.
    let shallow = property_oracles::with_extension(&default, 1, 2);
    let deep = property_oracles::with_extension(&default, 2, 2);
    assert!(
        !property_oracles::struct_eq(&shallow, &deep),
        "extension nesting depth must participate in equality"
    );
    assert_ne!(
        property_oracles::representation_key(&shallow),
        property_oracles::representation_key(&deep),
        "extension nesting depth must participate in the representation"
    );
    let rebuilt_deep: ResolvedConfig =
        postcard::from_bytes(&property_oracles::representation_key(&deep))
            .expect("canonical extension bytes decode");
    assert!(
        property_oracles::struct_eq(&deep, &rebuilt_deep),
        "a nested extension tree must survive its canonical representation"
    );
    assert_eq!(
        property_oracles::hash_of(&deep),
        property_oracles::hash_of(&rebuilt_deep),
        "equal extension-bearing values must hash equally"
    );
    // Real interner behaviour, including the default seed.
    let mut map = RegionMapIR::default();
    assert_eq!(map.intern_config(ResolvedConfig::default()), ConfigId(0));
    let nondefault = property_oracles::with_f32_field(&default, 37.5);
    let id = map.intern_config(nondefault.clone());
    assert_eq!(
        id,
        ConfigId(1),
        "a nondefault config joins the pool at rank 1"
    );
    assert_eq!(
        map.intern_config(nondefault.clone()),
        id,
        "interning is idempotent"
    );
    assert_eq!(map.configs.len(), 2, "no duplicate pool entry");
    let key = RegionKey {
        global_layer_index: 0,
        object_id: "config-intern-witness".to_string(),
        region_id: 1,
        variant_chain: Vec::new(),
    };
    map.entries.insert(
        key.clone(),
        RegionPlan {
            config: id,
            ..Default::default()
        },
    );
    assert_eq!(
        property_oracles::representation_key(map.config_for(&key)),
        property_oracles::representation_key(&nondefault),
        "a keyed plan must read its nondefault config, not index zero"
    );

    // --- declared-roster mutation control (AC-N2) --------------------------
    // Every declared field, mutated alone on a cleared default, must compare
    // unequal to its base and differ in the canonical representation: an Eq
    // that ignored any declared field — or returned true unconditionally —
    // fails here, which is what keeps BUG-02 from recurring behind a green
    // property. The cleared base matches the Declared arm's starting point.
    let cleared = property_oracles::with_text_sequence(
        &property_oracles::with_sequence(&ResolvedConfig::default(), 0),
        0,
    );
    for &name in ResolvedConfig::FIELD_NAMES {
        let mut mutated = cleared.clone();
        assert!(
            mutate_declared_field(&mut mutated, name),
            "the declared-field mutation oracle must cover roster field {name}"
        );
        assert!(
            !property_oracles::struct_eq(&cleared, &mutated),
            "mutating declared field {name} alone must change equality"
        );
        assert_ne!(
            property_oracles::representation_key(&cleared),
            property_oracles::representation_key(&mutated),
            "mutating declared field {name} alone must change the canonical representation"
        );
    }
    // The widened axis actually reaches the previously-omitted fields: across
    // every arm byte the deterministic draw covers them, so the axis is not
    // vacuous for the fields BUG-02 omitted.
    let mut covered = std::collections::BTreeSet::new();
    for arm in 0..=u8::MAX {
        for index in declared_roster_indices(arm, max_declared_mutations) {
            covered.insert(ResolvedConfig::FIELD_NAMES[index]);
        }
    }
    for required in [
        "minimum_sparse_infill_area",
        "disable_m73",
        "printable_height",
    ] {
        assert!(
            covered.contains(required),
            "the declared-roster axis must be able to vary {required}"
        );
    }

    // --- sampled cases -----------------------------------------------------
    let seeds = config_seed_cases(max_abs_value, max_list_len, max_list_depth, max_text_bytes);
    property_oracles::assert_mode_preserved(&seeds, "H-CONFIG-INTERN", config_seed_tag);
    let cases = config_cases(
        max_configs,
        max_abs_value,
        max_list_len,
        max_list_depth,
        max_text_bytes,
        max_declared_mutations,
    );
    run.check(&cases, |configs, _guard| {
        let mut map = RegionMapIR::default();
        let ids: Vec<ConfigId> = configs
            .iter()
            .map(|config| map.intern_config(config.clone()))
            .collect();
        let (expected_ids, expected_pool) = property_oracles::pool_model(&default, &configs);

        prop_assert_eq!(
            &ids,
            &expected_ids,
            "interned ids must equal the first-occurrence representation model"
        );
        prop_assert_eq!(
            map.configs.len(),
            expected_pool.len(),
            "pool growth must match the model"
        );
        for (index, config) in configs.iter().enumerate() {
            prop_assert_eq!(
                property_oracles::representation_key(map.config_for_raw(ids[index])),
                property_oracles::representation_key(config),
                "config_for_raw must return the interned input at rank {}",
                index
            );
        }
        // Equality oracle and the hash implication, over every pair.
        for left in 0..configs.len() {
            for right in 0..configs.len() {
                let actual = property_oracles::struct_eq(&configs[left], &configs[right]);
                let by_representation = property_oracles::representation_key(&configs[left])
                    == property_oracles::representation_key(&configs[right]);
                prop_assert_eq!(
                    actual,
                    by_representation,
                    "equality must agree with canonical representation at ({}, {})",
                    left,
                    right
                );
                if actual {
                    prop_assert_eq!(
                        property_oracles::hash_of(&configs[left]),
                        property_oracles::hash_of(&configs[right]),
                        "equal values must hash equally at ({}, {})",
                        left,
                        right
                    );
                }
            }
        }
        // A keyed plan reads the intended nondefault config, never index zero.
        let default_key = property_oracles::representation_key(&ResolvedConfig::default());
        if let Some((index, config)) = configs
            .iter()
            .enumerate()
            .find(|(_, config)| property_oracles::representation_key(config) != default_key)
        {
            let key = RegionKey {
                global_layer_index: u32::try_from(index).expect("bounded index"),
                object_id: format!("plan-{index}"),
                region_id: 1,
                variant_chain: Vec::new(),
            };
            map.entries.insert(
                key.clone(),
                RegionPlan {
                    config: ids[index],
                    ..Default::default()
                },
            );
            prop_assert_eq!(
                property_oracles::representation_key(map.config_for(&key)),
                property_oracles::representation_key(config),
                "config_for must return the intended nondefault config"
            );
        }
        Ok(())
    })
    .expect("config equality, hash and interning charter");
}

// ============================================================================
// H-CHAINS: independent bounded Cartesian model
// ============================================================================

fn paint_value_cases() -> impl Strategy<Value = PaintValue> {
    prop_oneof![
        any::<bool>().prop_map(PaintValue::Flag),
        (0_u32..=3).prop_map(PaintValue::ToolIndex),
        "[a-z]{1,4}".prop_map(PaintValue::Custom),
    ]
}

fn chain_cases(
    max_semantics: usize,
    max_values: usize,
    max_text_bytes: usize,
) -> BoxedStrategy<(HashMap<String, Vec<PaintValue>>, Vec<String>)> {
    let name_width = max_text_bytes.clamp(2, 8);
    proptest::collection::vec(
        (
            0_u8..=2,
            proptest::collection::vec(paint_value_cases(), 0..=max_values),
        ),
        0..=max_semantics,
    )
    .prop_map(move |specs| {
        let mut variants: HashMap<String, Vec<PaintValue>> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for (index, (mode, values)) in specs.into_iter().enumerate() {
            // Unique, bounded axis names, so the canonical order is a real
            // ordering rather than an artefact of map iteration.
            let name: String = format!("s{index}").chars().take(name_width).collect();
            order.push(name.clone());
            match mode {
                0 => {}
                1 => {
                    variants.insert(name, Vec::new());
                }
                _ => {
                    variants.insert(name, values);
                }
            }
        }
        // Unrelated keys are never enumerated.
        variants.insert(
            "unrelated".chars().take(name_width).collect(),
            vec![PaintValue::Flag(true)],
        );
        (variants, order)
    })
    .boxed()
}

#[test]
fn proptest_canonical_chain_product() {
    let run = PropertyRun::new("H-CHAINS", "proptest_canonical_chain_product")
        .expect("use the registry-backed property command");
    let max_semantics = usize::try_from(run.bound("max_semantics").expect("semantic bound"))
        .expect("semantic bound must fit usize");
    let max_values = usize::try_from(run.bound("max_values_per_semantic").expect("value bound"))
        .expect("value bound must fit usize");
    let max_chains = run.bound("max_chains").expect("chain bound") as u128;
    let max_text_bytes = usize::try_from(run.bound("max_text_bytes").expect("text bound"))
        .expect("text bound must fit usize");

    // --- mandatory witnesses ----------------------------------------------
    let empty: HashMap<String, Vec<PaintValue>> = HashMap::new();
    assert_eq!(
        enumerate_canonical_chains(&empty, &[]),
        vec![Vec::new()],
        "no axes must still yield exactly the empty chain"
    );
    let unsorted = vec![
        PaintValue::ToolIndex(2),
        PaintValue::Flag(false),
        PaintValue::ToolIndex(0),
    ];
    let mut single: HashMap<String, Vec<PaintValue>> = HashMap::new();
    single.insert("a".to_string(), unsorted.clone());
    assert_eq!(
        enumerate_canonical_chains(&single, &["a".to_string()]),
        vec![
            Vec::new(),
            vec![("a".to_string(), PaintValue::ToolIndex(2))],
            vec![("a".to_string(), PaintValue::Flag(false))],
            vec![("a".to_string(), PaintValue::ToolIndex(0))],
        ],
        "the empty chain comes first and caller value order is preserved verbatim"
    );
    // Absent and empty axes contribute a factor of one.
    let mut degenerates: HashMap<String, Vec<PaintValue>> = HashMap::new();
    degenerates.insert("empty".to_string(), Vec::new());
    degenerates.insert("unrelated".to_string(), vec![PaintValue::Flag(true)]);
    assert_eq!(
        enumerate_canonical_chains(&degenerates, &["absent".to_string(), "empty".to_string()]),
        vec![Vec::new()],
        "absent and empty axes must both behave as radix one, and extra keys are ignored"
    );
    // Duplicate values keep their multiplicity instead of being deduplicated.
    let mut duplicated: HashMap<String, Vec<PaintValue>> = HashMap::new();
    duplicated.insert(
        "a".to_string(),
        vec![PaintValue::Flag(true), PaintValue::Flag(true)],
    );
    let duplicate_output = enumerate_canonical_chains(&duplicated, &["a".to_string()]);
    assert_eq!(duplicate_output.len(), 3);
    assert_eq!(
        duplicate_output
            .iter()
            .filter(|chain| chain.len() == 1)
            .count(),
        2,
        "two identical values must produce two chains, not one"
    );
    // Impossible Cartesian requests are refused before allocation.
    let wide: BTreeMap<String, Vec<PaintValue>> = (0..64)
        .map(|index| (format!("a{index}"), vec![PaintValue::Flag(true)]))
        .collect();
    let wide_order: Vec<String> = wide.keys().cloned().collect();
    assert!(
        property_oracles::chain_product_size(&wide, &wide_order, max_chains).is_err(),
        "2^64 chains must be refused against a bounded max_chains"
    );

    // --- sampled cases -----------------------------------------------------
    let cases = chain_cases(max_semantics, max_values, max_text_bytes);
    run.check(&cases, |(variants, order), _guard| {
        let btree: BTreeMap<String, Vec<PaintValue>> = variants
            .iter()
            .map(|(name, values)| (name.clone(), values.clone()))
            .collect();
        let size = match property_oracles::chain_product_size(&btree, &order, max_chains) {
            Ok(size) => size,
            Err(error) => {
                prop_assert!(false, "generator exceeded max_chains: {}", error);
                unreachable!("prop_assert returns on failure")
            }
        };
        let actual = enumerate_canonical_chains(&variants, &order);
        prop_assert_eq!(
            actual.len() as u128,
            size,
            "cardinality must equal the checked mixed-radix product"
        );
        let expected = property_oracles::chain_product_model(&btree, &order);
        prop_assert_eq!(
            &actual,
            &expected,
            "the ordered Cartesian model must match the helper exactly"
        );
        if let Some(first) = actual.first() {
            prop_assert!(
                first.is_empty(),
                "the empty chain must be the first enumerated element"
            );
        }
        for chain in &actual {
            let mut previous: Option<&String> = None;
            for (axis, _) in chain {
                if let Some(previous) = previous {
                    prop_assert!(
                        order.iter().position(|name| name == previous)
                            < order.iter().position(|name| name == axis),
                        "each chain must follow the canonical axis order"
                    );
                }
                previous = Some(axis);
            }
        }
        Ok(())
    })
    .expect("canonical chain product charter");
}

// ============================================================================
// H-TRANSFORM: the shared reader classifies the three matrix shapes
// ============================================================================

/// One generated transform case. The variant tag is structural (`mode_locked`),
/// so shrinking cannot move an all-zero matrix into the arbitrary arm.
#[derive(Debug, Clone)]
enum TransformCase {
    /// Every element is a signed zero: all-zero by the predicate.
    AllZero([f64; 16]),
    /// The identity diagonal, built from a signed-zero payload.
    Identity([f64; 16]),
    /// Finite bounded elements, fixed up to stay non-all-zero.
    Arbitrary([f64; 16]),
}

fn transform_case_tag(case: &TransformCase) -> u8 {
    match case {
        TransformCase::AllZero(_) => 0,
        TransformCase::Identity(_) => 1,
        TransformCase::Arbitrary(_) => 2,
    }
}

fn transform_cases(max_matrix_magnitude: u64) -> BoxedStrategy<TransformCase> {
    let magnitude = max_matrix_magnitude as f64;
    let signed_zero = finite_f64(-0.0..=0.0).expect("signed-zero element domain");
    let element = finite_f64(-magnitude..=magnitude).expect("finite matrix element domain");
    property_oracles::mode_locked(vec![0_u8, 1, 2], move |mode| match mode {
        0 => proptest::collection::vec(signed_zero.clone(), 16..=16)
            .prop_map(|values| TransformCase::AllZero(values.try_into().expect("16 elements")))
            .boxed(),
        1 => proptest::collection::vec(signed_zero.clone(), 16..=16)
            .prop_map(|values| {
                let zeros: [f64; 16] = values.try_into().expect("16 elements");
                let mut matrix = [0.0; 16];
                for (index, zero) in zeros.iter().enumerate() {
                    // Column-major diagonal positions are 0, 5, 10, 15; adding a
                    // signed zero to 1.0 is exact, so the diagonal stays 1.0 and
                    // the off-diagonal keeps its generated sign.
                    matrix[index] = if index % 5 == 0 { 1.0 + *zero } else { *zero };
                }
                TransformCase::Identity(matrix)
            })
            .boxed(),
        _ => proptest::collection::vec(element.clone(), 16..=16)
            .prop_map(|values| {
                let mut matrix: [f64; 16] = values.try_into().expect("16 elements");
                // Total fix-up, not a filter: rejection budgets are zero, so the
                // arbitrary arm must never degenerate to the all-zero shape the
                // AllZero arm owns.
                if Transform3d::is_all_zero_matrix(&matrix) {
                    matrix[0] = 1.0;
                }
                TransformCase::Arbitrary(matrix)
            })
            .boxed(),
    })
}

#[test]
fn proptest_transform_identity_equivalence() {
    let run = PropertyRun::new("H-TRANSFORM", "proptest_transform_identity_equivalence")
        .expect("use the registry-backed property command");
    let max_matrix_magnitude = run
        .bound("max_matrix_magnitude")
        .expect("matrix magnitude bound");

    // --- mandatory witnesses, on every execution ---------------------------
    let zero = [0.0; 16];
    assert!(Transform3d::is_all_zero_matrix(&zero));
    assert!(Transform3d::is_identity_matrix(&zero));
    assert_eq!(
        Transform3d { matrix: zero }.effective_matrix(),
        Transform3d::IDENTITY.matrix,
        "the legacy all-zero matrix must decode to IDENTITY"
    );

    let identity = Transform3d::IDENTITY.matrix;
    assert!(!Transform3d::is_all_zero_matrix(&identity));
    assert!(Transform3d::is_identity_matrix(&identity));
    assert_eq!(
        Transform3d { matrix: identity }.effective_matrix(),
        identity,
        "IDENTITY must be effective unchanged"
    );

    let mut translation = Transform3d::IDENTITY.matrix;
    translation[12] = 5.0;
    translation[15] = 1.0;
    assert!(!Transform3d::is_all_zero_matrix(&translation));
    assert!(!Transform3d::is_identity_matrix(&translation));
    assert_eq!(
        Transform3d {
            matrix: translation
        }
        .effective_matrix(),
        translation,
        "a translation matrix must be effective unchanged"
    );

    // --- sampled cases -----------------------------------------------------
    let cases = transform_cases(max_matrix_magnitude);
    property_oracles::assert_mode_preserved(&cases, "H-TRANSFORM", transform_case_tag);
    run.check(&cases, |case, _guard| {
        let (matrix, arm) = match &case {
            TransformCase::AllZero(matrix) => (*matrix, 0_u8),
            TransformCase::Identity(matrix) => (*matrix, 1_u8),
            TransformCase::Arbitrary(matrix) => (*matrix, 2_u8),
        };
        let effective = Transform3d { matrix }.effective_matrix();
        let all_zero = Transform3d::is_all_zero_matrix(&matrix);
        let identity = Transform3d::is_identity_matrix(&matrix);
        // Cross-function equality, not a self-comparison: the predicate must
        // agree with the effective matrix standing at the IDENTITY constant.
        prop_assert_eq!(
            identity,
            effective == Transform3d::IDENTITY.matrix,
            "is_identity_matrix must agree with effective_matrix() == IDENTITY.matrix"
        );
        match arm {
            0 => {
                prop_assert!(all_zero, "the all-zero arm must classify as all-zero");
                prop_assert!(identity, "is_all_zero_matrix must imply is_identity_matrix");
                prop_assert_eq!(
                    effective,
                    Transform3d::IDENTITY.matrix,
                    "the all-zero matrix must decode to IDENTITY"
                );
            }
            1 => {
                prop_assert!(!all_zero, "the identity arm is not all-zero");
                prop_assert!(identity, "the identity diagonal must classify as identity");
                prop_assert_eq!(
                    effective,
                    Transform3d::IDENTITY.matrix,
                    "IDENTITY must be effective unchanged"
                );
            }
            _ => {
                prop_assert!(!all_zero, "the arbitrary arm never degenerates to all-zero");
                prop_assert_eq!(
                    effective,
                    matrix,
                    "any other matrix must be effective unchanged"
                );
            }
        }
        Ok(())
    })
    .expect("transform identity equivalence charter");
}

// ============================================================================
// H-REGION-IDS: encode/decode round-trips at the region-id owner
// ============================================================================

/// One generated region-id case. The variant tag is structural (`mode_locked`),
/// so shrinking cannot move a painted chain into the empty-chain arm.
#[derive(Debug, Clone)]
enum RegionIdCase {
    /// A non-empty variant chain minted through the paint encoder.
    Painted {
        base: u64,
        chain: Vec<(String, PaintValue)>,
    },
    /// The empty chain, which every encoder returns unchanged.
    EmptyChain { base: u64 },
    /// A modifier sub-region minted from the same bounded base.
    Modifier {
        base: u64,
        object_id: String,
        footprint: Vec<ExPolygon>,
    },
}

fn region_id_case_tag(case: &RegionIdCase) -> u8 {
    match case {
        RegionIdCase::Painted { .. } => 0,
        RegionIdCase::EmptyChain { .. } => 1,
        RegionIdCase::Modifier { .. } => 2,
    }
}

fn region_id_cases(
    max_chain_len: usize,
    max_footprint_points: usize,
    parent_limit: u64,
) -> BoxedStrategy<RegionIdCase> {
    property_oracles::mode_locked(vec![0_u8, 1, 2], move |mode| match mode {
        0 => (
            0..=parent_limit,
            proptest::collection::vec(("[a-z]{1,4}", paint_value_cases()), 1..=max_chain_len),
        )
            .prop_map(|(base, chain)| RegionIdCase::Painted { base, chain })
            .boxed(),
        1 => (0..=parent_limit)
            .prop_map(|base| RegionIdCase::EmptyChain { base })
            .boxed(),
        _ => (
            0..=parent_limit,
            "[a-z]{1,8}",
            footprint_cases(max_footprint_points),
        )
            .prop_map(|(base, object_id, footprint)| RegionIdCase::Modifier {
                base,
                object_id,
                footprint,
            })
            .boxed(),
    })
}

#[test]
fn proptest_region_id_namespace_round_trip() {
    let run = PropertyRun::new("H-REGION-IDS", "proptest_region_id_namespace_round_trip")
        .expect("use the registry-backed property command");
    let max_chain_len = usize::try_from(run.bound("max_chain_len").expect("chain length bound"))
        .expect("chain length bound must fit usize");
    let max_footprint_points =
        usize::try_from(run.bound("max_footprint_points").expect("footprint bound"))
            .expect("footprint bound must fit usize");
    let parent_limit = property_oracles::representable_parent_limit();

    // --- mandatory witnesses, on every execution ---------------------------
    // The largest representable parent still mints through both encoders.
    let boundary_chain = vec![("material".to_string(), PaintValue::ToolIndex(1))];
    assert!(
        try_paint_variant_region_id(parent_limit, &boundary_chain).is_ok(),
        "the representable parent limit must still mint a paint id"
    );
    let boundary_footprint =
        property_oracles::footprint(&[(0, 0), (20, 0), (20, 20), (0, 20)], &[]);
    assert_eq!(
        modifier_base_region_id(modifier_sub_region_id(
            parent_limit,
            "obj",
            &boundary_footprint
        )),
        Some(parent_limit),
        "the representable parent limit must round-trip through the modifier encoder"
    );
    // The empty chain returns the base unchanged through both paths.
    assert_eq!(try_paint_variant_region_id(7, &[]), Ok(7));
    assert_eq!(map_space_region_id(7, &[]), 7);

    // --- sampled cases -----------------------------------------------------
    let cases = region_id_cases(max_chain_len, max_footprint_points, parent_limit);
    property_oracles::assert_mode_preserved(&cases, "H-REGION-IDS", region_id_case_tag);
    run.check(&cases, |case, _guard| {
        match case {
            RegionIdCase::Painted { base, chain } => {
                // encode/decode round-trip pair (docs/22_test_quality.md R7's
                // legitimate form): try_paint_variant_region_id encodes;
                // paint_variant_base_region_id and map_space_region_id decode.
                let id = try_paint_variant_region_id(base, &chain)
                    .expect("a base within the representable limit always mints");
                prop_assert!(
                    !is_modifier_namespace_id(id),
                    "a paint id must be unmarked: {id}"
                );
                prop_assert_ne!(id, MODIFIER_FOOTPRINT_REGION_ID);
                prop_assert_eq!(paint_variant_base_region_id(id), Some(base));
                prop_assert_eq!(map_space_region_id(id, &chain), base);
            }
            RegionIdCase::EmptyChain { base } => {
                prop_assert_eq!(try_paint_variant_region_id(base, &[]), Ok(base));
                prop_assert_eq!(map_space_region_id(base, &[]), base);
            }
            RegionIdCase::Modifier {
                base,
                object_id,
                footprint,
            } => {
                let minted = modifier_sub_region_id(base, &object_id, &footprint);
                prop_assert_eq!(modifier_base_region_id(minted), Some(base));
            }
        }
        Ok(())
    })
    .expect("region id namespace round trip charter");
}
