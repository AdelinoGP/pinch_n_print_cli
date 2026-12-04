//! TDD tests for the `PaintValue` `Eq` / `Hash` consistency contract.
//!
//! `PaintValue::Scalar` wraps `f32`, so `PartialEq` and `Hash` are manual and
//! bitwise (`f32::to_bits`): values that compare equal must hash equal,
//! equality must be reflexive (including NaN, as `Eq` requires), and `0.0` and
//! `-0.0` are distinct values. These tests are the regression gate against
//! reverting `PartialEq` to float equality. The hash assertions compare
//! identically built values, so they check determinism for equal values only.
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use slicer_ir::slice_ir::PaintValue;

fn hash_of(v: &PaintValue) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

#[test]
fn paint_value_eq_is_bitwise_and_hash_agrees() {
    let scalar = PaintValue::Scalar(2.5);
    let equal_pairs = [
        (
            "Scalar(1.5)",
            PaintValue::Scalar(1.5),
            PaintValue::Scalar(1.5),
        ),
        ("Scalar(2.5) clone", scalar.clone(), scalar),
        (
            "Custom(x)",
            PaintValue::Custom("x".into()),
            PaintValue::Custom("x".into()),
        ),
        (
            "Scalar(NAN)",
            PaintValue::Scalar(f32::NAN),
            PaintValue::Scalar(f32::NAN),
        ),
    ];
    for (label, a, b) in equal_pairs {
        assert_eq!(a, b, "row {label}: values must be equal");
        // test-quality: determinism pin — identical inputs must hash alike.
        assert_eq!(
            hash_of(&a),
            hash_of(&b),
            "row {label}: equal values must hash equal"
        );
    }

    assert_ne!(
        PaintValue::Scalar(0.0),
        PaintValue::Scalar(-0.0),
        "equality is bitwise, so 0.0 and -0.0 are distinct"
    );
}

#[test]
fn paint_value_distinct_variants_are_unequal() {
    assert_ne!(PaintValue::Scalar(1.0), PaintValue::Flag(true));
    assert_ne!(PaintValue::Flag(true), PaintValue::ToolIndex(1));
    assert_ne!(PaintValue::ToolIndex(0), PaintValue::Custom("0".into()));
}
