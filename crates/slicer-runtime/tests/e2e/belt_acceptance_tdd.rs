//! Ticket 10 acceptance: belt-printer slicing checked against the belt
//! geometry on a sweep of shapes.
//!
//! Every assertion maps the *emitted G-code* back to the bed frame with the
//! physical belt model, written out here independently of
//! `slicer_ir::belt`:
//!
//! * machine X = `bed_max_x − x` (`rev_x`)
//! * machine Y = `z / sin a` — height above the belt, measured up the gantry
//! * machine Z = `y + z · cot a` — position along the belt
//!
//! Invariants, per shape:
//!
//! 1. the number of non-empty layers matches the rotated part's slicing-frame
//!    height (`(dy·sin a + dz·cos a) / layer_height`) — nothing dropped;
//! 2. every extrusion of one layer sits at one machine Z (a layer is one belt
//!    step);
//! 3. no move goes below the belt (machine Y ≥ 0);
//! 4. every extrusion maps back inside the part, and the mapped-back
//!    extrusions cover the part's bounding box.

use std::path::{Path, PathBuf};

use slicer_runtime::{run_slice, SliceRunOptions};

const ANGLE_DEG: f64 = 45.0;
const LAYER_H: f64 = 0.2;
const BED: f64 = 256.0;
/// Containment: an extrusion centreline may not leave the part outline.
const INSIDE_TOL: f64 = 0.3;
/// Coverage: the mapped-back extrusions reach every face of the bbox.
const COVER_TOL: f64 = 0.8;

fn workspace_root() -> PathBuf {
    let manifest_dir =
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by cargo test");
    PathBuf::from(manifest_dir)
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must be resolvable")
}

fn fixture_dir() -> PathBuf {
    workspace_root().join("crates/slicer-runtime/tests/fixtures/belt")
}

#[derive(Clone, Copy, Debug)]
struct Aabb {
    min: [f64; 3],
    max: [f64; 3],
}

impl Aabb {
    fn new(min: [f64; 3], size: [f64; 3]) -> Self {
        Self {
            min,
            max: [min[0] + size[0], min[1] + size[1], min[2] + size[2]],
        }
    }

    fn contains(&self, p: [f64; 3], tol: f64) -> bool {
        (0..3).all(|i| p[i] >= self.min[i] - tol && p[i] <= self.max[i] + tol)
    }
}

/// An ASCII STL of an axis-aligned box.
fn write_box_stl(path: &Path, b: Aabb) {
    let [x0, y0, z0] = b.min;
    let [x1, y1, z1] = b.max;
    let v = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    let tris = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];
    let mut s = String::from("solid box\n");
    for t in tris {
        s.push_str("facet normal 0 0 0\nouter loop\n");
        for i in t {
            s.push_str(&format!("vertex {} {} {}\n", v[i][0], v[i][1], v[i][2]));
        }
        s.push_str("endloop\nendfacet\n");
    }
    s.push_str("endsolid box\n");
    std::fs::write(path, s).expect("stl writes");
}

fn belt_config(extra: serde_json::Value) -> serde_json::Value {
    let mut config = serde_json::json!({
        "first_layer_height": LAYER_H,
        "layer_height": LAYER_H,
        // The GUI wire form: printable_area flattened polygon.
        "printable_area": [0, 0, BED, 0, BED, BED, 0, BED],
        "printable_height": 260,
        "belt_printer": true,
        "belt_printer_infinite_y": true,
        "belt_slice_rotation": "x",
        "belt_slice_rotation_angle": ANGLE_DEG,
        "build_plate_tilt_x": ANGLE_DEG,
        "gcode_remap_x": "rev_x",
        "gcode_remap_y": "pos_z",
        "gcode_remap_z": "pos_y",
        "brim_width": 0.0,
    });
    if let (Some(base), Some(extra)) = (config.as_object_mut(), extra.as_object()) {
        for (k, v) in extra {
            base.insert(k.clone(), v.clone());
        }
    }
    config
}

fn slice(model: &Path, config: &serde_json::Value, dir: &Path) -> Result<String, String> {
    let config_path = dir.join(format!(
        "config_{}.json",
        model.file_stem().unwrap().to_string_lossy()
    ));
    std::fs::write(&config_path, config.to_string()).expect("config writes");
    let mesh = std::sync::Arc::new(slicer_model_io::load_model(model).expect("model loads"));
    run_slice(SliceRunOptions {
        mesh,
        model_label: model.to_string_lossy().into_owned(),
        module_dirs: vec![workspace_root().join("modules").join("core-modules")],
        no_default_module_paths: true,
        config_path: Some(config_path),
        ..Default::default()
    })
    .map(|outcome| outcome.gcode_text)
    .map_err(|e| e.to_string())
}

/// One parsed G0/G1 line with the absolute machine position after it.
struct Move {
    layer: usize,
    pos: [f64; 3],
    extrudes: bool,
}

/// Parse G0/G1 moves, tracking position and the `;LAYER_CHANGE` index.
/// Relative E (pnp's default): a move extrudes when its E is positive.
fn parse_moves(gcode: &str) -> Vec<Move> {
    let mut pos = [f64::NAN; 3];
    let mut layer = 0usize;
    let mut out = Vec::new();
    for line in gcode.lines() {
        if line.starts_with(";LAYER_CHANGE") {
            layer += 1;
            continue;
        }
        if !(line.starts_with("G0 ") || line.starts_with("G1 ")) {
            continue;
        }
        let code = line.split(';').next().unwrap_or("");
        let mut touched = false;
        let mut e = 0.0;
        for token in code.split_whitespace().skip(1) {
            let (axis, value) = token.split_at(1);
            let Ok(value) = value.parse::<f64>() else {
                continue;
            };
            match axis {
                "X" => (pos[0], touched) = (value, true),
                "Y" => (pos[1], touched) = (value, true),
                "Z" => (pos[2], touched) = (value, true),
                "E" => e = value,
                _ => {}
            }
        }
        if touched {
            out.push(Move {
                layer,
                pos,
                extrudes: e > 0.0,
            });
        }
    }
    out
}

/// Machine → bed frame, from the physical belt model (module docs), for a
/// machine frame tilted at `frame_deg`.
fn machine_to_bed_at(m: [f64; 3], frame_deg: f64) -> [f64; 3] {
    let a = frame_deg.to_radians();
    let z = m[1] * a.sin();
    let y = m[2] - z * a.cos() / a.sin();
    [BED - m[0], y, z]
}

fn machine_to_bed(m: [f64; 3]) -> [f64; 3] {
    machine_to_bed_at(m, ANGLE_DEG)
}

/// Slicing-frame height of a box rotated about X by the belt angle.
fn rotated_height(b: Aabb) -> f64 {
    let a = ANGLE_DEG.to_radians();
    (b.max[1] - b.min[1]) * a.sin() + (b.max[2] - b.min[2]) * a.cos()
}

/// Assert invariants 1–4 for `gcode` printing exactly the parts `parts`.
fn assert_belt_invariants(label: &str, gcode: &str, parts: &[Aabb]) {
    let moves = parse_moves(gcode);
    assert!(
        moves.iter().any(|m| m.extrudes),
        "{label}: belt slice emitted no extrusion at all"
    );

    // 3. Nothing below the belt.
    let lowest = moves
        .iter()
        .filter(|m| m.pos[1].is_finite())
        .map(|m| m.pos[1])
        .fold(f64::INFINITY, f64::min);
    assert!(
        lowest >= -0.01,
        "{label}: a move reaches machine Y {lowest} (below the belt)"
    );

    // 2. One machine Z per layer.
    let mut per_layer: std::collections::BTreeMap<usize, (f64, f64)> = Default::default();
    for m in moves.iter().filter(|m| m.extrudes) {
        let e = per_layer
            .entry(m.layer)
            .or_insert((f64::INFINITY, f64::NEG_INFINITY));
        e.0 = e.0.min(m.pos[2]);
        e.1 = e.1.max(m.pos[2]);
    }
    for (layer, (lo, hi)) in &per_layer {
        assert!(
            hi - lo < 0.01,
            "{label}: layer {layer} spans machine Z {lo}..{hi}; a layer must be one belt step"
        );
    }

    // 1. Nothing dropped: one non-empty layer per layer height of the
    //    rotated part. (Multi-part plates are covered by invariant 4.)
    if parts.len() == 1 {
        let expected = rotated_height(parts[0]) / LAYER_H;
        let got = per_layer.len() as f64;
        assert!(
            (got - expected).abs() <= 3.0,
            "{label}: {got} non-empty layers, expected ≈{expected:.0} from the rotated height"
        );
    }

    // 4. Containment and coverage, per part.
    let mut cover: Vec<Aabb> = parts
        .iter()
        .map(|_| Aabb {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
        })
        .collect();
    for m in moves.iter().filter(|m| m.extrudes) {
        let bed = machine_to_bed(m.pos);
        let Some(i) = parts.iter().position(|p| p.contains(bed, INSIDE_TOL)) else {
            panic!(
                "{label}: extrusion at machine {:?} maps to bed {bed:?}, outside every part",
                m.pos
            );
        };
        for axis in 0..3 {
            cover[i].min[axis] = cover[i].min[axis].min(bed[axis]);
            cover[i].max[axis] = cover[i].max[axis].max(bed[axis]);
        }
    }
    for (part, got) in parts.iter().zip(&cover) {
        for axis in 0..3 {
            assert!(
                got.min[axis] <= part.min[axis] + COVER_TOL
                    && got.max[axis] >= part.max[axis] - COVER_TOL,
                "{label}: printed bed extent {got:?} does not cover part {part:?} on axis {axis}"
            );
        }
    }
}

#[test]
fn shape_sweep_prints_every_part_where_the_plate_shows_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Placed as the GUI places parts: on the plate, not at the origin.
    let shapes = [
        (
            "cube_20",
            Aabb::new([118.0, 118.0, 0.0], [20.0, 20.0, 20.0]),
        ),
        (
            "tall_20x20x100",
            Aabb::new([118.0, 118.0, 0.0], [20.0, 20.0, 100.0]),
        ),
        (
            "long_20x200x20",
            Aabb::new([118.0, 28.0, 0.0], [20.0, 200.0, 20.0]),
        ),
        (
            "wide_200x20x10",
            Aabb::new([28.0, 118.0, 0.0], [200.0, 20.0, 10.0]),
        ),
        (
            "flat_40x40x2",
            Aabb::new([10.0, 200.0, 0.0], [40.0, 40.0, 2.0]),
        ),
    ];
    for (name, part) in shapes {
        let stl = dir.path().join(format!("{name}.stl"));
        write_box_stl(&stl, part);
        let gcode = slice(&stl, &belt_config(serde_json::json!({})), dir.path())
            .unwrap_or_else(|e| panic!("{name}: belt slice failed: {e}"));
        assert_belt_invariants(name, &gcode, &[part]);
    }
}

#[test]
fn infinite_y_prints_a_part_longer_than_the_bed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let part = Aabb::new([118.0, 0.0, 0.0], [20.0, 320.0, 15.0]);
    assert!(part.max[1] > BED, "the part must be longer than the bed");
    let stl = dir.path().join("bar_320.stl");
    write_box_stl(&stl, part);
    let gcode = slice(&stl, &belt_config(serde_json::json!({})), dir.path()).expect("belt slice");
    assert_belt_invariants("bar_320", &gcode, &[part]);
    let along_belt = parse_moves(&gcode)
        .iter()
        .filter(|m| m.extrudes)
        .map(|m| m.pos[2])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        along_belt > BED,
        "machine Z (along the belt) {along_belt} must exceed the {BED} mm bed"
    );
}

#[test]
fn two_parts_along_the_belt_both_print_in_place() {
    let dir = tempfile::tempdir().expect("tempdir");
    let a = Aabb::new([40.0, 20.0, 0.0], [20.0, 20.0, 20.0]);
    let b = Aabb::new([180.0, 190.0, 0.0], [30.0, 15.0, 25.0]);
    // One model file with both boxes as separate shells.
    let stl_a = dir.path().join("a.stl");
    let stl_b = dir.path().join("b.stl");
    write_box_stl(&stl_a, a);
    write_box_stl(&stl_b, b);
    let joined = {
        let sa = std::fs::read_to_string(&stl_a).unwrap();
        let sb = std::fs::read_to_string(&stl_b).unwrap();
        sa.replace("endsolid box\n", "") + &sb.replacen("solid box\n", "", 1)
    };
    let stl = dir.path().join("pair.stl");
    std::fs::write(&stl, joined).unwrap();
    let gcode = slice(&stl, &belt_config(serde_json::json!({})), dir.path()).expect("belt slice");
    assert_belt_invariants("pair", &gcode, &[a, b]);
}

#[test]
fn fixture_matches_expected_bbox() {
    let fixture = fixture_dir();
    let config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(fixture.join("config.json")).unwrap())
            .unwrap();
    let dir = tempfile::tempdir().expect("tempdir");
    let gcode =
        slice(&fixture.join("belt_bar_200mm.3mf"), &config, dir.path()).expect("fixture slices");
    assert_belt_invariants(
        "belt_bar_200mm",
        &gcode,
        &[Aabb::new([118.0, 28.0, 0.0], [20.0, 200.0, 20.0])],
    );

    let expected = std::fs::read_to_string(fixture.join("belt_bar_200mm.expected_bbox")).unwrap();
    let mut tol = 0.0;
    let mut want = std::collections::HashMap::new();
    for line in expected
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
    {
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.as_slice() {
            ["tolerance", t] => tol = t.parse::<f64>().unwrap(),
            [axis, lo, hi] => {
                want.insert(
                    *axis,
                    (lo.parse::<f64>().unwrap(), hi.parse::<f64>().unwrap()),
                );
            }
            other => panic!("malformed expected_bbox line {other:?}"),
        }
    }
    assert!(
        tol > 0.0 && want.len() == 3,
        "expected_bbox must state a tolerance and X/Y/Z"
    );
    let moves = parse_moves(&gcode);
    for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
        let (lo, hi) = want[axis];
        let values = moves.iter().filter(|m| m.extrudes).map(|m| m.pos[i]);
        let (got_lo, got_hi) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
            (a.min(v), b.max(v))
        });
        assert!(
            (got_lo - lo).abs() <= tol && (got_hi - hi).abs() <= tol,
            "machine {axis} extent {got_lo}..{got_hi}, expected {lo}..{hi} ±{tol}"
        );
    }
}

#[test]
fn fixture_matches_expected_transform() {
    let text =
        std::fs::read_to_string(fixture_dir().join("belt_bar_200mm.expected_transform.json"))
            .unwrap();
    let t: serde_json::Value = serde_json::from_str(&text).unwrap();
    let config = slicer_ir::ResolvedConfig::belt_config_from_source(
        &[
            ("belt_printer", slicer_ir::ConfigValue::Bool(true)),
            (
                "belt_slice_rotation",
                slicer_ir::ConfigValue::String("x".into()),
            ),
            (
                "belt_slice_rotation_angle",
                slicer_ir::ConfigValue::Float(ANGLE_DEG),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect(),
    )
    .unwrap();
    let forward = slicer_ir::belt::build_forward_transform(&config).matrix;
    let want: Vec<f64> = t["forward"]["matrix_column_major"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    for (got, want) in forward.iter().zip(&want) {
        assert!(
            (got - want).abs() < 1e-12,
            "forward matrix {forward:?} vs {want:?}"
        );
    }
    let a = ANGLE_DEG.to_radians();
    assert!((t["machine_frame"]["shear_cot"].as_f64().unwrap() - a.cos() / a.sin()).abs() < 1e-12);
    assert!((t["machine_frame"]["scale_inv_sin"].as_f64().unwrap() - 1.0 / a.sin()).abs() < 1e-12);
}

#[test]
fn belt_off_reproduces_the_cartesian_toolpath() {
    // belt_printer=0 with every belt key set must emit the same motion as a
    // config that never mentions belts (P2.2.3: inert when disabled).
    let dir = tempfile::tempdir().expect("tempdir");
    let part = Aabb::new([118.0, 118.0, 0.0], [20.0, 30.0, 10.0]);
    let stl = dir.path().join("cart.stl");
    write_box_stl(&stl, part);
    let with_keys = belt_config(serde_json::json!({ "belt_printer": false }));
    let without = serde_json::json!({
        "first_layer_height": LAYER_H,
        "layer_height": LAYER_H,
        "printable_area": [0, 0, BED, 0, BED, BED, 0, BED],
        "printable_height": 260,
        "brim_width": 0.0,
    });
    let motion = |g: String| -> Vec<String> {
        g.lines()
            .filter(|l| l.starts_with("G0 ") || l.starts_with("G1 "))
            .map(str::to_string)
            .collect()
    };
    let a = motion(slice(&stl, &with_keys, dir.path()).expect("belt-off slice"));
    let b = motion(slice(&stl, &without, dir.path()).expect("plain slice"));
    assert!(!a.is_empty());
    assert_eq!(a, b, "belt_printer=0 changed the Cartesian toolpath");
}

#[test]
fn tilt_mismatch_is_refused_end_to_end() {
    // P2.4: build_plate_tilt_x=44 with belt_slice_rotation_angle=45 must fail
    // with an error naming both keys; it must not slice.
    let dir = tempfile::tempdir().expect("tempdir");
    let stl = dir.path().join("tilt.stl");
    write_box_stl(&stl, Aabb::new([118.0, 118.0, 0.0], [20.0, 20.0, 20.0]));
    let err = slice(
        &stl,
        &belt_config(serde_json::json!({ "build_plate_tilt_x": 44 })),
        dir.path(),
    )
    .expect_err("tilt mismatch must be refused");
    assert!(
        err.contains("build_plate_tilt_x") && err.contains("belt_slice_rotation_angle"),
        "the refusal must name both keys, got: {err}"
    );
}

#[test]
fn belt_header_leads_the_gcode_for_the_preview() {
    // The GUI enables its belt view from this comment, read outside the
    // config block and before any start-G-code G92.
    let dir = tempfile::tempdir().expect("tempdir");
    let stl = dir.path().join("hdr.stl");
    write_box_stl(&stl, Aabb::new([118.0, 118.0, 0.0], [20.0, 20.0, 20.0]));
    let gcode = slice(&stl, &belt_config(serde_json::json!({})), dir.path()).expect("belt slice");
    let header = gcode
        .find("; belt_slice_rotation_angle = 45.0")
        .expect("belt header present");
    let first_move = gcode
        .match_indices("G1 ")
        .map(|(i, _)| i)
        .find(|&i| i == 0 || gcode.as_bytes()[i - 1] == b'\n')
        .expect("moves present");
    assert!(
        header < first_move,
        "the belt header (at {header}) must precede the first move (at {first_move}): {}",
        &gcode[..gcode.len().min(first_move + 40)]
    );
    assert!(gcode.contains("; belt_frame_tilt_decouple = 0"));
    let cartesian = slice(
        &stl,
        &belt_config(serde_json::json!({ "belt_printer": false })),
        dir.path(),
    )
    .expect("cartesian slice");
    // The CONFIG_BLOCK lists belt_slice_rotation_angle for every printer; only
    // the belt header carries it outside the block.
    let outside_block = cartesian
        .split("; CONFIG_BLOCK_START")
        .next()
        .expect("text before the config block");
    assert!(
        !outside_block.contains("; belt_slice_rotation_angle ="),
        "no belt header off belt mode"
    );
    let belt_outside = gcode.split("; CONFIG_BLOCK_START").next().expect("text");
    assert!(belt_outside.contains("; belt_slice_rotation_angle = 45.0"));
}

#[test]
fn decoupled_machine_frame_maps_back_with_its_own_angle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let part = Aabb::new([118.0, 60.0, 0.0], [20.0, 60.0, 20.0]);
    let stl = dir.path().join("decouple.stl");
    write_box_stl(&stl, part);
    let config = belt_config(serde_json::json!({
        "belt_frame_tilt_decouple": true,
        "belt_frame_tilt_angle": 30.0,
    }));
    let gcode = slice(&stl, &config, dir.path()).expect("belt slice");
    for m in parse_moves(&gcode).iter().filter(|m| m.extrudes) {
        let bed = machine_to_bed_at(m.pos, 30.0);
        assert!(
            part.contains(bed, INSIDE_TOL),
            "extrusion at {:?} maps to {bed:?} with the 30-degree frame, outside the part",
            m.pos
        );
    }
}

#[test]
fn raft_is_refused_on_a_belt() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stl = dir.path().join("raft.stl");
    write_box_stl(&stl, Aabb::new([118.0, 118.0, 0.0], [20.0, 20.0, 20.0]));
    let err = slice(
        &stl,
        &belt_config(serde_json::json!({ "support_raft_layers": 2 })),
        dir.path(),
    )
    .expect_err("a raft cannot stand on a tilted belt");
    assert!(err.contains("support_raft_layers"), "{err}");
}

#[test]
fn belt_supports_emit_and_stop_at_the_belt_floor() {
    // A 20x20x10 box raised 10 mm above the belt needs support down to the
    // tilted belt plane. Both traditional and tree support must emit support
    // extrusions and never extrude below the belt (machine Y >= 0).
    let dir = tempfile::tempdir().expect("tempdir");
    let stl = dir.path().join("floating_box.stl");
    write_box_stl(&stl, Aabb::new([118.0, 100.0, 10.0], [20.0, 20.0, 10.0]));

    for (label, support_type) in [("traditional", "normal(auto)"), ("tree", "tree(auto)")] {
        let cfg = belt_config(serde_json::json!({
            "enable_support": true,
            "support_type": support_type,
        }));
        let gcode = slice(&stl, &cfg, dir.path())
            .unwrap_or_else(|e| panic!("{label} belt support slice failed: {e}"));
        let mut support_moves = 0usize;
        let mut min_machine_y = f64::INFINITY;
        // Count support extrusions and verify every extrusion stays on/above the belt.
        let mut cur_support = false;
        for line in gcode.lines() {
            if let Some(ty) = line.strip_prefix(";TYPE:") {
                cur_support = ty.starts_with("Support");
                continue;
            }
            if !line.starts_with("G1 ") {
                continue;
            }
            let mut y = None;
            let mut e = None;
            for tok in line.split_whitespace().skip(1) {
                if let Some(v) = tok.strip_prefix('Y') {
                    y = v.parse::<f64>().ok();
                } else if let Some(v) = tok.strip_prefix('E') {
                    e = v.parse::<f64>().ok();
                }
            }
            if e.is_some_and(|v| v > 0.0) {
                if let Some(yv) = y {
                    min_machine_y = min_machine_y.min(yv);
                }
                if cur_support {
                    support_moves += 1;
                }
            }
        }
        assert!(
            support_moves > 0,
            "{label}: expected support extrusions for a raised box on a belt, got 0"
        );
        assert!(
            min_machine_y >= -0.25,
            "{label}: extrusion went below the belt floor (min machine Y = {min_machine_y:.3})"
        );
    }
}

#[test]
fn belt_brim_lies_flat_on_the_belt_across_contact_layers() {
    let dir = tempfile::tempdir().expect("tempdir");
    let part = Aabb::new([118.0, 100.0, 0.0], [20.0, 20.0, 20.0]);
    let stl = dir.path().join("brim_cube.stl");
    write_box_stl(&stl, part);
    let cfg = belt_config(serde_json::json!({
        "skirt_brim_enabled": true,
        "brim_width": 5.0,
        "brim_object_gap": 0.1,
    }));
    let gcode = slice(&stl, &cfg, dir.path()).expect("belt brim slice");

    let mut cur_brim = false;
    let mut brim_moves = 0usize;
    let mut brim_layers = std::collections::BTreeSet::new();
    let mut cur_layer: Option<i64> = None;
    let mut min_bed_x = f64::INFINITY;
    let mut max_bed_x = f64::NEG_INFINITY;
    let mut last_pos: Option<[f64; 3]> = None;
    for line in gcode.lines() {
        if let Some(z_str) = line.strip_prefix(";Z:") {
            if let Ok(z) = z_str.trim().parse::<f64>() {
                cur_layer = Some((z * 100.0).round() as i64);
            }
            continue;
        }
        if let Some(ty) = line.strip_prefix(";TYPE:") {
            cur_brim = ty.trim() == "Brim";
            continue;
        }
        if !line.starts_with("G0 ") && !line.starts_with("G1 ") {
            continue;
        }
        let mut x = None;
        let mut y = None;
        let mut z = None;
        let mut e = None;
        for tok in line.split_whitespace().skip(1) {
            if let Some(v) = tok.strip_prefix('X') {
                x = v.parse::<f64>().ok();
            } else if let Some(v) = tok.strip_prefix('Y') {
                y = v.parse::<f64>().ok();
            } else if let Some(v) = tok.strip_prefix('Z') {
                z = v.parse::<f64>().ok();
            } else if let Some(v) = tok.strip_prefix('E') {
                e = v.parse::<f64>().ok();
            }
        }
        let pos = match (x, y, z) {
            (Some(xv), Some(yv), Some(zv)) => Some([xv, yv, zv]),
            _ => None,
        };
        // A stationary unretract also carries a positive E, and it follows the
        // brim-to-wall travel before the next `;TYPE:` label. Belt moves state
        // full XYZ, so every brim extrusion has a position.
        if cur_brim && pos.is_some() && e.is_some_and(|v| v > 0.0) {
            for p in [last_pos, pos].into_iter().flatten() {
                let bed = machine_to_bed_at(p, ANGLE_DEG);
                assert!(
                    bed[2].abs() <= 0.15,
                    "belt brim move must sit flat on the belt (bed_z ≈ 0), got {bed:?}"
                );
                min_bed_x = min_bed_x.min(bed[0]);
                max_bed_x = max_bed_x.max(bed[0]);
            }
            brim_moves += 1;
            if let Some(l) = cur_layer {
                brim_layers.insert(l);
            }
        }
        if pos.is_some() {
            last_pos = pos;
        }
    }
    assert!(
        brim_moves >= 20 && brim_layers.len() >= 10,
        "expected belt brim across contact layers, got {brim_moves} moves on {} layers",
        brim_layers.len()
    );
    assert!(
        min_bed_x <= part.min[0] - 3.0 && max_bed_x >= part.max[0] + 3.0,
        "expected brim flanking both sides of the cube ({}..{}), got {min_bed_x:.2}..{max_bed_x:.2}",
        part.min[0],
        part.max[0]
    );
}

#[test]
fn belt_purge_prism_slices_through_the_belt_pipeline() {
    let dir = tempfile::tempdir().expect("tempdir");
    let part = Aabb::new([100.0, 90.0, 0.0], [20.0, 30.0, 20.0]);
    let stl = dir.path().join("prism_part.stl");
    write_box_stl(&stl, part);
    let cfg = belt_config(serde_json::json!({
        "belt_purge_tower_enabled": true,
        "belt_purge_tower_width": 20.0,
        "wipe_tower_purge_volume": 40.0,
    }));
    let gcode = slice(&stl, &cfg, dir.path()).expect("belt purge prism slice");
    // The prism sits at X = 125..145 (5 mm to the right of the part at 100..120).
    let mut prism_moves = 0usize;
    let mut min_bed_z = f64::INFINITY;
    for m in parse_moves(&gcode).iter().filter(|m| m.extrudes) {
        let bed = machine_to_bed_at(m.pos, ANGLE_DEG);
        min_bed_z = min_bed_z.min(bed[2]);
        if bed[0] >= 124.5 && bed[0] <= 145.5 {
            prism_moves += 1;
        }
    }
    assert!(
        prism_moves >= 20,
        "expected extrusions in the belt purge prism region (X=125..145), got {prism_moves}"
    );
    assert!(
        min_bed_z >= -0.25,
        "no extrusion may drop below the belt (min bed Z = {min_bed_z:.3})"
    );
}
