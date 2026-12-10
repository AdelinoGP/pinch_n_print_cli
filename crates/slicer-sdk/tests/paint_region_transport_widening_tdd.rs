//! Anchoring tests for Packet 42 — paint-region transport widening (SDK side).
//!
//! Both modules compile and run unconditionally:
//!   - `doc_grep_tests` — file-string-grep tests.
//!   - `transport_round_trip_tests` — tests that use `ExPolygonView`,
//!     `PaintValueInput`, and the widened `push_paint_region` signature, all of
//!     which exist in `slicer_sdk::prepass_builders`.

// ── doc_grep_tests ────────────────────────────────────────────────────────────
mod doc_grep_tests {
    /// AC-3 (file-grep): the `contour_points` field and parameter must stay
    /// absent from `prepass_builders.rs`.
    // test-quality: migration guard — pins absence of the removed contour_points field/parameter in crates/slicer-sdk/src/prepass_builders.rs until a compile-fail harness exists (docs/22 §2.5 use (a))
    #[test]
    fn contour_points_api_is_fully_removed() {
        let manifest_dir = env!("CARGO_MANIFEST_DIR");
        let path = std::path::Path::new(manifest_dir).join("src/prepass_builders.rs");
        let src = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read prepass_builders.rs at {path:?}: {e}"));
        assert!(
            !src.contains("contour_points"),
            "prepass_builders.rs still contains 'contour_points'; Step 3 must remove the field \
             and the parameter"
        );
    }
}

// ── transport_round_trip_tests ─────────────────────────────────────────────────
//
// Compiles and runs unconditionally with the default features.
//
// These tests use types that exist in `slicer_sdk::prepass_builders`:
//   - `slicer_sdk::prepass_builders::ExPolygonView`
//   - `slicer_sdk::prepass_builders::PaintValueInput`
//   - the widened `PaintSegmentationOutput::push_paint_region` signature

mod transport_round_trip_tests {
    use slicer_sdk::prepass_builders::{ExPolygonView, PaintSegmentationOutput, PaintValueInput};

    // ── AC-1 ─────────────────────────────────────────────────────────────────
    /// `PaintRegionEntry` carries `polygons: Vec<ExPolygonView>` where
    /// `ExPolygonView` has `pub contour: Vec<[f64;2]>` and
    /// `pub holes: Vec<Vec<[f64;2]>>`.
    #[test]
    fn sdk_paint_region_entry_carries_expolygon_view() {
        let poly = ExPolygonView {
            contour: vec![[0.0, 0.0], [10.0, 0.0], [5.0, 10.0]],
            holes: vec![],
        };
        let mut builder = PaintSegmentationOutput::new();
        builder.push_paint_region(
            3,
            "material".to_string(),
            "o1".to_string(),
            7,
            PaintValueInput::ToolIndex(1),
            vec![poly.clone()],
        );
        let entry = &builder.regions()[0];
        assert_eq!(entry.layer_index, 3);
        assert_eq!(entry.semantic, "material");
        assert_eq!(entry.object_id, "o1");
        assert_eq!(entry.paint_order, 7);
        assert_eq!(entry.value, PaintValueInput::ToolIndex(1));
        assert_eq!(entry.polygons, vec![poly]);
    }

    // ── AC-2 ─────────────────────────────────────────────────────────────────
    /// `PaintSegmentationOutput::push_paint_region` accepts
    /// `polygons: Vec<ExPolygonView>` (including non-empty `holes`).
    #[test]
    fn sdk_push_paint_region_preserves_holes_and_typed_value() {
        let mut builder = PaintSegmentationOutput::new();
        let outer = vec![[0.0_f64, 0.0_f64], [10.0, 0.0], [5.0, 10.0]];
        let inner = vec![[3.0_f64, 3.0_f64], [6.0, 3.0], [4.5, 6.0]];
        let poly = ExPolygonView {
            contour: outer,
            holes: vec![inner],
        };
        builder.push_paint_region(
            0,
            "material".to_string(),
            "o1".to_string(),
            0,
            PaintValueInput::ToolIndex(2),
            vec![poly],
        );
        let regions = builder.regions();
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].polygons[0].holes.len(), 1);
        assert!(
            matches!(regions[0].value, PaintValueInput::ToolIndex(2)),
            "value must be ToolIndex(2), got {:?}",
            regions[0].value
        );
    }
}
