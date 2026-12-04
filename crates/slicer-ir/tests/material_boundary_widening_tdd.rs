//! TDD tests for the widened `WallBoundaryType::MaterialBoundary` (packet 102 step 2).
//!
//! Verifies:
//!  - New shape with `segments: Vec<MaterialBoundarySegment>` round-trips.
//!  - Old `{ adjacent_tool: u32 }` shape deserializes via the migration adapter.

use slicer_ir::{MaterialBoundarySegment, WallBoundaryType};

// test-quality: encode/decode roundtrip pair — postcard::to_allocvec / postcard::from_bytes preserve WallBoundaryType::MaterialBoundary segments.
#[test]
fn material_boundary_segments_roundtrip_postcard() {
    let segment = |start, end, near, far| MaterialBoundarySegment {
        point_range: start..end,
        near_tool: Some(near),
        far_tool: Some(far),
    };
    let rows = [
        ("0 segments", Vec::new()),
        (
            "2 segments",
            vec![segment(0, 5, 1, 2), segment(5, 10, 2, 1)],
        ),
        // AC-3: three transitions across tools 1 -> 2 -> 3 -> 1, one segment each.
        (
            "3 segments",
            vec![
                segment(1, 2, 1, 2),
                segment(3, 4, 2, 3),
                segment(5, 6, 3, 1),
            ],
        ),
    ];

    for (label, segments) in rows {
        let original = WallBoundaryType::MaterialBoundary { segments };
        let serialized = postcard::to_allocvec(&original).expect("serialize");
        let deserialized: WallBoundaryType =
            postcard::from_bytes(&serialized).expect("deserialize");
        assert_eq!(original, deserialized, "row: {label}");
    }
}

#[test]
fn old_single_tool_shape_deserializes_via_migration() {
    // Simulate the pre-4.2.0 shape: `{ adjacent_tool: 2 }`
    let old_json = serde_json::json!({
        "MaterialBoundary": {
            "adjacent_tool": 2
        }
    });
    let deserialized: WallBoundaryType =
        serde_json::from_value(old_json).expect("migrate old shape");
    assert_eq!(
        deserialized,
        WallBoundaryType::MaterialBoundary {
            segments: vec![MaterialBoundarySegment {
                point_range: 0..1,
                near_tool: None,
                far_tool: Some(2),
            }]
        }
    );

    // A payload carrying both shapes: per the precedence comment in
    // `From<WallBoundaryTypeWire> for WallBoundaryType`, a non-empty
    // `segments` list wins and `adjacent_tool` is dropped.
    let both_json = serde_json::json!({
        "MaterialBoundary": {
            "segments": [
                {"point_range": {"start": 0, "end": 4}, "near_tool": 1, "far_tool": 3}
            ],
            "adjacent_tool": 2
        }
    });
    let deserialized: WallBoundaryType =
        serde_json::from_value(both_json).expect("decode payload with both shapes");
    assert_eq!(
        deserialized,
        WallBoundaryType::MaterialBoundary {
            segments: vec![MaterialBoundarySegment {
                point_range: 0..4,
                near_tool: Some(1),
                far_tool: Some(3),
            }]
        }
    );
}
