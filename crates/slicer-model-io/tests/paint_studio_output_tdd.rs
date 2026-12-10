//! AC4 (studio packet 60_phase4-triangle-selector-storage) — backend acceptance:
//! the backend `TriangleSelector` hex decoder must decode per-facet paint hex
//! strings, as emitted by the studio's paint encoder, to the exact leaf strokes
//! and states they encode.

use slicer_ir::Point3;
use slicer_model_io::loader::{decode_paint_hex_strokes, ModelLoadError};

/// Real subdivided `paint_supports` run, short.
const SUBDIVIDED_SHORT: &str = "040446400A2006040446400A6044244AA20446400AA";

/// Real subdivided `paint_supports` run, long.
const SUBDIVIDED_LONG: &str = "00044434443404140943000304404304010003330034440410440534300049030049444300401033444094434433000304440944300000490330004443000450334041004903443300033";

/// Leaf positions on the unit triangle are `[x0, y0, x1, y1, x2, y2]` in units
/// of 1/64, in stream order. They come from a walk of canonical
/// `TriangleSelector::deserialize` and `perform_split` (`TriangleSelector.cpp`),
/// not from the backend decoder.
const GRID: f32 = 64.0;

/// Leaves of `SUBDIVIDED_SHORT`.
const SHORT_LEAVES: [[u8; 6]; 15] = [
    [32, 32, 16, 16, 48, 16],
    [32, 32, 0, 32, 0, 16],
    [16, 16, 32, 32, 0, 16],
    [0, 32, 32, 32, 28, 36],
    [12, 36, 0, 32, 28, 36],
    [12, 36, 28, 36, 26, 38],
    [18, 38, 12, 36, 26, 38],
    [4, 36, 14, 38, 6, 38],
    [4, 36, 12, 36, 18, 38],
    [14, 38, 4, 36, 18, 38],
    [0, 32, 12, 36, 4, 36],
    [0, 36, 4, 38, 0, 38],
    [0, 36, 4, 36, 6, 38],
    [4, 38, 0, 36, 6, 38],
    [0, 32, 4, 36, 0, 36],
];

/// Leaves of `SUBDIVIDED_LONG`.
const LONG_LEAVES: [[u8; 6]; 49] = [
    [28, 12, 24, 12, 28, 8],
    [24, 12, 24, 8, 28, 8],
    [24, 13, 24, 12, 26, 12],
    [26, 13, 26, 12, 28, 12],
    [32, 8, 28, 12, 28, 8],
    [22, 13, 22, 12, 24, 12],
    [22, 10, 24, 10, 22, 12],
    [24, 10, 24, 12, 22, 12],
    [22, 10, 24, 8, 24, 10],
    [28, 13, 28, 12, 30, 12],
    [32, 10, 30, 12, 30, 10],
    [30, 12, 28, 12, 30, 10],
    [30, 12, 32, 10, 32, 11],
    [32, 8, 32, 10, 30, 10],
    [32, 0, 32, 8, 24, 8],
    [40, 4, 36, 8, 36, 4],
    [36, 8, 32, 8, 36, 4],
    [40, 6, 38, 8, 38, 6],
    [38, 8, 36, 8, 38, 6],
    [38, 8, 40, 6, 40, 7],
    [40, 4, 40, 6, 38, 6],
    [40, 0, 40, 4, 36, 4],
    [34, 10, 36, 8, 36, 9],
    [32, 10, 34, 8, 34, 10],
    [34, 8, 36, 8, 34, 10],
    [32, 10, 32, 8, 34, 8],
    [32, 11, 32, 10, 34, 10],
    [36, 9, 36, 8, 38, 8],
    [44, 0, 44, 4, 40, 4],
    [40, 6, 42, 4, 42, 5],
    [40, 6, 40, 4, 42, 4],
    [42, 5, 42, 4, 44, 4],
    [44, 0, 48, 0, 44, 4],
    [40, 0, 44, 0, 40, 4],
    [32, 0, 40, 0, 32, 8],
    [24, 4, 22, 6, 22, 5],
    [24, 6, 22, 8, 22, 6],
    [24, 6, 24, 8, 22, 8],
    [24, 4, 24, 6, 22, 6],
    [22, 10, 20, 10, 22, 8],
    [22, 8, 20, 10, 20, 9],
    [20, 11, 20, 10, 22, 10],
    [24, 8, 22, 10, 22, 8],
    [28, 0, 28, 4, 24, 4],
    [28, 4, 24, 8, 24, 4],
    [28, 0, 32, 0, 28, 4],
    [26, 0, 26, 2, 24, 2],
    [26, 2, 24, 4, 24, 2],
    [26, 0, 28, 0, 26, 2],
];

fn tri_on_grid(c: [u8; 6], grid: f32) -> [Point3; 3] {
    let point = |x: u8, y: u8| Point3 {
        x: f32::from(x) / grid,
        y: f32::from(y) / grid,
        z: 0.0,
    };
    [point(c[0], c[1]), point(c[2], c[3]), point(c[4], c[5])]
}

fn unit_triangle() -> [Point3; 3] {
    [
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 1.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        },
    ]
}

/// Studio-emitted paint hex strings for the golden fixture (leaf encodings and
/// real subdivided `paint_supports` runs) decode to exact strokes and states.
#[test]
fn paint_string_accepts_studio_output() {
    let verts = unit_triangle();

    // Expected values are derived from the TriangleSelector nibble-tree format,
    // walked independently of the backend decoder: the hex string is reversed
    // into nibbles; a nibble with `nibble & 3 == 0` is a leaf of state
    // `nibble >> 2`, or `next_nibble + 3` when that value is 3; any other nibble
    // has `(nibble & 3) + 1` children. State-0 leaves are not emitted.
    // (label, hex, expected state of every stroke, expected leaf positions)
    // A leaf encoding paints the whole parent triangle.
    let whole: &[[u8; 6]] = &[[0, 0, 64, 0, 0, 64]];
    let rows: [(&str, &str, u32, &[[u8; 6]]); 6] = [
        ("leaf state 1", "4", 1, whole),
        ("leaf state 2", "8", 2, whole),
        ("leaf state 3 (extended)", "0C", 3, whole),
        ("leaf state 4 (extended)", "1C", 4, whole),
        ("subdivided short run", SUBDIVIDED_SHORT, 1, &SHORT_LEAVES),
        ("subdivided long run", SUBDIVIDED_LONG, 1, &LONG_LEAVES),
    ];

    for (label, hex, expected_state, leaves) in rows {
        let strokes = decode_paint_hex_strokes(hex, verts, 0).unwrap_or_else(|e| {
            panic!("{label}: backend decoder rejected studio-emitted hex {hex:?}: {e:?}")
        });

        assert_eq!(
            strokes.len(),
            leaves.len(),
            "{label}: stroke count for {hex:?}"
        );
        for (i, ((tri, state), leaf)) in strokes.iter().zip(leaves).enumerate() {
            assert_eq!(*state, expected_state, "{label}: state of stroke[{i}]");
            assert_eq!(
                *tri,
                tri_on_grid(*leaf, GRID),
                "{label}: position of stroke[{i}]"
            );
        }
    }
}

/// Each split shape places its children as canonical
/// `TriangleSelector::perform_split` does, and reads them from the stream in the
/// reverse order `TriangleSelector::serialize` writes them. Every child has its
/// own state, so a swapped or rotated child changes the result.
#[test]
fn paint_split_children_follow_canonical_layout() {
    let verts = unit_triangle();

    // Leaf positions here are in units of 1/4, in stream order.
    // (label, hex, expected (state, leaf) pairs)
    type Row = (&'static str, &'static str, &'static [(u32, [u8; 6])]);
    let rows: [Row; 8] = [
        (
            "one side, special 0",
            "481",
            &[(2, [2, 2, 0, 4, 0, 0]), (1, [0, 0, 4, 0, 2, 2])],
        ),
        (
            "one side, special 1",
            "485",
            &[(2, [0, 2, 0, 0, 4, 0]), (1, [4, 0, 0, 4, 0, 2])],
        ),
        (
            "one side, special 2",
            "489",
            &[(2, [2, 0, 4, 0, 0, 4]), (1, [0, 4, 0, 0, 2, 0])],
        ),
        (
            "two sides, special 0",
            "480C2",
            &[
                (3, [4, 0, 0, 4, 0, 2]),
                (2, [2, 0, 4, 0, 0, 2]),
                (1, [0, 0, 2, 0, 0, 2]),
            ],
        ),
        (
            "two sides, special 1",
            "480C6",
            &[
                (3, [0, 4, 0, 0, 2, 0]),
                (2, [2, 2, 0, 4, 2, 0]),
                (1, [4, 0, 2, 2, 2, 0]),
            ],
        ),
        (
            "two sides, special 2",
            "480CA",
            &[
                (3, [0, 0, 4, 0, 2, 2]),
                (2, [0, 2, 0, 0, 2, 2]),
                (1, [0, 4, 0, 2, 2, 2]),
            ],
        ),
        (
            "three sides",
            "480C1C3",
            &[
                (4, [2, 0, 2, 2, 0, 2]),
                (3, [2, 2, 0, 4, 0, 2]),
                (2, [2, 0, 4, 0, 2, 2]),
                (1, [0, 0, 2, 0, 0, 2]),
            ],
        ),
        // The second child of a three-side split is split again, and the first
        // child is an unpainted (state 0) leaf that emits no stroke.
        (
            "nested split under an unpainted sibling",
            "04850C1C3",
            &[
                (4, [2, 0, 2, 2, 0, 2]),
                (3, [2, 2, 0, 4, 0, 2]),
                (2, [2, 1, 2, 0, 4, 0]),
                (1, [4, 0, 2, 2, 2, 1]),
            ],
        ),
    ];

    for (label, hex, expected) in rows {
        let strokes = decode_paint_hex_strokes(hex, verts, 0)
            .unwrap_or_else(|e| panic!("{label}: decode of {hex:?} failed: {e:?}"));
        let want: Vec<([Point3; 3], u32)> = expected
            .iter()
            .map(|&(state, leaf)| (tri_on_grid(leaf, 4.0), state))
            .collect();
        assert_eq!(strokes, want, "{label}: strokes for {hex:?}");
    }
}

/// States 18 and above take a second extension nibble, as in canonical
/// `TriangleSelector::deserialize`: a `0xF` extension nibble means the state is
/// the following nibble plus 18.
#[test]
fn paint_extended_states_read_the_second_nibble() {
    let verts = unit_triangle();

    for (hex, expected) in [("EC", 17), ("0FC", 18), ("1FC", 19), ("EFC", 32)] {
        let strokes = decode_paint_hex_strokes(hex, verts, 0)
            .unwrap_or_else(|e| panic!("decode of {hex:?} failed: {e:?}"));
        assert_eq!(strokes, vec![(verts, expected)], "strokes for {hex:?}");
    }

    // One-side split: the state-19 leaf is read first, so an unread nibble
    // would shift into the sibling that follows it.
    let strokes = decode_paint_hex_strokes("41FC1", verts, 0).expect("subdivided decode");
    assert_eq!(
        strokes,
        vec![
            (tri_on_grid([2, 2, 0, 4, 0, 0], 4.0), 19),
            (tri_on_grid([0, 0, 4, 0, 2, 2], 4.0), 1),
        ]
    );

    // `FC` announces the second nibble and then ends.
    let result = decode_paint_hex_strokes("FC", verts, 0);
    assert!(
        matches!(result, Err(ModelLoadError::PaintMetadata { .. })),
        "expected PaintMetadata error, got {result:?}"
    );
}

/// Corrupted studio output is a typed paint-metadata error, not a partial
/// decode.
#[test]
fn paint_string_rejects_corrupted_studio_output() {
    let verts = unit_triangle();

    // The first hex char is the last nibble of the reversed stream, so removing
    // it truncates the tree. `G` is not a hex digit.
    let rows: [(&str, &str); 3] = [
        ("truncated short run", &SUBDIVIDED_SHORT[1..]),
        ("truncated long run", &SUBDIVIDED_LONG[1..]),
        ("non-hex digit", "4G"),
    ];

    for (label, hex) in rows {
        let result = decode_paint_hex_strokes(hex, verts, 0);
        assert!(
            matches!(result, Err(ModelLoadError::PaintMetadata { .. })),
            "{label}: expected PaintMetadata error for {hex:?}, got {result:?}"
        );
    }
}
