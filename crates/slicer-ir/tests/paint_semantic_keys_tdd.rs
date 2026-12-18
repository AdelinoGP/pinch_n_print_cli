//! TDD tests for the canonical `PaintSemantic` key registry in
//! `slicer_ir::paint_wire` (packet 14, paint-semantic-ssot).
//!
//! The oracle for every expected spelling is the hand-written
//! `EXPECTED_BUILTIN_KEYS` table below — never `PaintSemantic::key()` itself —
//! so a drift in the registry rows, in `key()`, or in `from_builtin_key()`
//! each fails a different assertion (packet AC-1, AC-N1, AC-N3). The table is
//! a documented count pin: AC-1 fixes the registry at exactly four rows in
//! declaration order, so an added or reordered row must fail here.

use slicer_ir::paint_wire::BUILTIN_PAINT_SEMANTIC_KEYS;
use slicer_ir::PaintSemantic;

/// Hand-written oracle table (packet AC-1 / AC-2): the four built-in keys in
/// declaration order. Expected strings never come from `key()`.
const EXPECTED_BUILTIN_KEYS: [(&str, PaintSemantic); 4] = [
    ("material", PaintSemantic::Material),
    ("fuzzy_skin", PaintSemantic::FuzzySkin),
    ("support_enforcer", PaintSemantic::SupportEnforcer),
    ("support_blocker", PaintSemantic::SupportBlocker),
];

#[test]
fn builtin_key_registry_round_trips() {
    // AC-1: exactly four rows, in declaration order, with these spellings.
    assert_eq!(
        BUILTIN_PAINT_SEMANTIC_KEYS,
        EXPECTED_BUILTIN_KEYS.as_slice(),
        "registry rows must match the hand-written table exactly (count, order, spelling)"
    );

    // AC-1: for each row, `key()` returns the row string and
    // `from_builtin_key(row string)` returns the row variant.
    for (key, variant) in EXPECTED_BUILTIN_KEYS {
        assert_eq!(
            variant.key(),
            key,
            "key() must return the registry spelling for {variant:?}"
        );
        assert_eq!(
            PaintSemantic::from_builtin_key(key),
            Some(variant),
            "from_builtin_key({key:?}) must return the registry variant"
        );
    }
}

#[test]
fn custom_rejects_a_builtin_key() {
    // AC-N1: each built-in key is rejected; the error echoes the input name
    // and names the registry key it collides with.
    for (key, _) in EXPECTED_BUILTIN_KEYS {
        let err = PaintSemantic::custom(key)
            .expect_err("a built-in key must be rejected as a Custom name");
        assert_eq!(err.name, key, "error must echo the rejected input");
        assert_eq!(
            err.collides_with, key,
            "collides_with must name the built-in registry key"
        );
        assert!(
            err.to_string().contains(key),
            "Display must name the collision for {key:?}: {err}"
        );
    }

    // AC-N1: community names are accepted unchanged.
    for name in ["seam_enforcer", "seam_blocker", "ironing"] {
        assert_eq!(
            PaintSemantic::custom(name),
            Ok(PaintSemantic::Custom(name.to_string())),
            "community name {name:?} must be accepted"
        );
    }
}

#[test]
fn from_builtin_key_accepts_only_the_registry_spelling() {
    // AC-N3 positive: the four canonical spellings resolve to their variants.
    for (key, variant) in EXPECTED_BUILTIN_KEYS {
        assert_eq!(
            PaintSemantic::from_builtin_key(key),
            Some(variant),
            "canonical spelling {key:?} must resolve"
        );
        assert!(
            PaintSemantic::is_builtin_key(key),
            "is_builtin_key must accept the registry spelling {key:?}"
        );
    }

    // AC-N3 negative: hyphenated, PascalCase and upper-case spellings are
    // community names, never aliases of a built-in.
    for spelling in [
        "fuzzy-skin",
        "support-enforcer",
        "support-blocker",
        "SupportEnforcer",
        "SupportBlocker",
        "Material",
        "FuzzySkin",
        "MATERIAL",
    ] {
        assert_eq!(
            PaintSemantic::from_builtin_key(spelling),
            None,
            "non-canonical spelling {spelling:?} must not resolve to a built-in"
        );
        assert!(
            !PaintSemantic::is_builtin_key(spelling),
            "is_builtin_key must reject the non-canonical spelling {spelling:?}"
        );
    }
}

#[test]
fn serde_decode_rejects_a_builtin_key_collision() {
    // AC-N2: a colliding `Custom` name fails to decode instead of aliasing
    // the built-in, for every built-in registry key.
    for (key, _) in EXPECTED_BUILTIN_KEYS {
        let json = format!(r#"{{"Custom":"{key}"}}"#);
        let err = serde_json::from_str::<PaintSemantic>(&json)
            .expect_err("a colliding Custom name must not decode");
        assert!(
            err.to_string().contains(key),
            "decode error for {json} must name the collision: {err}"
        );
    }

    // AC-N2: a community name still decodes to `Custom` verbatim.
    let decoded = serde_json::from_str::<PaintSemantic>(r#"{"Custom":"seam_enforcer"}"#)
        .expect("a community name must decode");
    assert_eq!(decoded, PaintSemantic::Custom("seam_enforcer".to_string()));

    // AC-N2: serialize-then-decode of a hand-built colliding `Custom`
    // round-trips to Err, not to the built-in it aliases. `Serialize` is
    // unchanged, and the hand-built value is never formatted through `key()`.
    let serialized = serde_json::to_value(PaintSemantic::Custom("material".to_string()))
        .expect("Serialize still emits the derived shape");
    let err = serde_json::from_value::<PaintSemantic>(serialized)
        .expect_err("re-decoding a colliding Custom must fail, not alias Material");
    assert!(
        err.to_string().contains("material"),
        "round-trip decode error must name the collision: {err}"
    );

    // The manual `Deserialize` must not disturb the built-in unit variants:
    // each still decodes from its derived wire spelling.
    for (json, variant) in [
        (r#""Material""#, PaintSemantic::Material),
        (r#""FuzzySkin""#, PaintSemantic::FuzzySkin),
        (r#""SupportEnforcer""#, PaintSemantic::SupportEnforcer),
        (r#""SupportBlocker""#, PaintSemantic::SupportBlocker),
    ] {
        let decoded = serde_json::from_str::<PaintSemantic>(json)
            .unwrap_or_else(|e| panic!("built-in {json} must still decode: {e}"));
        assert_eq!(
            decoded, variant,
            "built-in decode must be unchanged for {json}"
        );
    }
}
