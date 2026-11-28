use super::*;

fn approx(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn disabled_belt_is_identity_throughout() {
    let config = BeltConfig {
        belt_printer: false,
        ..fixture_config()
    };
    let mesh = MeshIR::default();
    let mut mesh = mesh;
    apply_forward_transform(&mut mesh, &config);
    // Identity forward transform leaves a default mesh untouched.
    assert!(mesh.objects.is_empty());

    let mut gcode = GCodeIR::default();
    gcode.commands.push(GCodeCommand::Move {
        x: Some(1.0),
        y: Some(2.0),
        z: Some(3.0),
        e: None,
        f: None,
        role: crate::ExtrusionRole::OuterWall,
    });
    apply_to_gcode(&mut gcode, &config, [256.0, 256.0, 260.0]);
    match &gcode.commands[0] {
        GCodeCommand::Move { x, y, z, .. } => {
            assert_eq!(*x, Some(1.0));
            assert_eq!(*y, Some(2.0));
            assert_eq!(*z, Some(3.0));
        }
        other => panic!("expected Move, got {other:?}"),
    }
}

#[test]
fn invert_affine_round_trips_through_apply() {
    // Direct check of the inverse helper on the remap+frame product.
    let config = fixture_config();
    let vmax = [256.0, 256.0, 260.0];
    let m = to_machine_matrix(&config, vmax);
    let inv = to_slicing_matrix(&config, vmax);
    let p = Point3 { x: 10.0, y: 20.0, z: 30.0 };
    let q = apply_matrix(&m, &p);
    let r = apply_matrix(&inv, &q);
    assert!(
        approx(r.x, p.x, 0.05) && approx(r.y, p.y, 0.05) && approx(r.z, p.z, 0.05),
        "to_machine ∘ to_slicing failed: {p:?} -> {q:?} -> {r:?}"
    );
}

#[test]
fn forward_then_to_machine_round_trips() {
    // A known model vertex pushed through the emitted G-code's coordinates
    // and then through the inverse of the transform returns to its original
    // model position within 0.05 mm (P2.3's round-trip assertion).
    let config = fixture_config();
    let vmax = [256.0, 256.0, 260.0];
    let rotation = build_forward_transform(&config);

    // Full chain: model → forward rotation → slicing → to_machine → machine
    // → to_slicing → slicing → forward rotation inverse → model.
    let inverse_rotation = rotation_matrix(&config.rotation_axis, -config.rotation_angle);
    for vertex in [
        Point3 { x: 10.0, y: 20.0, z: 30.0 },
        Point3 { x: 0.0, y: 100.0, z: 0.0 },
        Point3 { x: 100.0, y: 0.0, z: 50.0 },
    ] {
        let sliced = apply_matrix(&rotation.matrix, &vertex);
        let machine = to_machine(&config, vmax, &sliced);
        let back_slicing = apply_matrix(&to_slicing_matrix(&config, vmax), &machine);
        let back = apply_matrix(&inverse_rotation, &back_slicing);
        assert!(
            approx(back.x, vertex.x, 0.05)
                && approx(back.y, vertex.y, 0.05)
                && approx(back.z, vertex.z, 0.05),
            "round-trip failed for {vertex:?}: got {back:?}"
        );
    }
}

#[test]
fn machine_frame_at_45_maps_canonical_example() {
    // Upstream documents the canonical 45°/X belt mapping as
    // (x,y,z) -> (x, y/sin, y + z) before the back-transform/remap.
    let angle = 45.0_f64;
    let a = deg2rad(angle);
    let sin_a = a.sin() as f32;
    let config = fixture_config();
    let frame = machine_frame_matrix(&config);
    let p = apply_matrix(&frame, &Point3 { x: 5.0, y: 20.0, z: 30.0 });
    assert!(approx(p.x, 5.0, 1e-4));
    assert!(approx(p.y, 20.0 / sin_a, 1e-4));
    assert!(approx(p.z, 20.0 + 30.0, 1e-4), "z={}", p.z);
}

#[test]
fn remap_rev_offset_uses_bed_frame_max() {
    // The rev_x offset is computed before the machine-frame shear: a point
    // at the slicing origin in X lands at vmax.x after the remap, then the
    // shear moves it — proving the offset is not sheared.
    let config = fixture_config();
    let vmax = [256.0, 256.0, 260.0];
    let remap = remap_matrix(&config, vmax);
    let p = apply_matrix(&remap, &Point3 { x: 0.0, y: 0.0, z: 0.0 });
    assert!(approx(p.x, 256.0, 1e-4), "rev_x at origin: x={}", p.x);
    assert!(approx(p.y, 0.0, 1e-4));
    assert!(approx(p.z, 0.0, 1e-4));
}

#[test]
fn to_machine_applies_back_then_remap_then_frame() {
    // A point on the slicing X axis after the forward rotation: forward
    // rotation leaves X unchanged; back-transform restores it; remap puts it
    // at rev_x; the frame's X row is identity for X-tilt so it stays.
    let config = fixture_config();
    let vmax = [256.0, 256.0, 260.0];
    let p = Point3 { x: 100.0, y: 0.0, z: 0.0 };
    let m = to_machine(&config, vmax, &p);
    // back: (100,0,0); remap rev_x: (256-100, 0, 0); frame X: unchanged.
    assert!(approx(m.x, 156.0, 1e-4), "x={}", m.x);
    assert!(approx(m.y, 0.0, 1e-4), "y={}", m.y);
    assert!(approx(m.z, 0.0, 1e-4), "z={}", m.z);
}

#[test]
fn apply_to_gcode_rewrites_only_move_coordinates() {
    let config = fixture_config();
    let mut gcode = GCodeIR::default();
    gcode.commands.push(GCodeCommand::Move {
        x: Some(100.0),
        y: None,
        z: Some(50.0),
        e: Some(1.5),
        f: Some(120.0),
        role: crate::ExtrusionRole::OuterWall,
    });
    gcode.commands.push(GCodeCommand::Comment {
        text: "unchanged".into(),
    });
    apply_to_gcode(&mut gcode, &config, [256.0, 256.0, 260.0]);
    match &gcode.commands[0] {
        GCodeCommand::Move { x, y, z, e, f, .. } => {
            assert!(x.is_some() && z.is_some());
            assert_eq!(*y, None, "absent axes stay absent");
            assert_eq!(*e, Some(1.5), "E is untouched");
            assert_eq!(*f, Some(120.0), "F is untouched");
        }
        other => panic!("expected Move, got {other:?}"),
    }
    match &gcode.commands[1] {
        GCodeCommand::Comment { text } => assert_eq!(text, "unchanged"),
        other => panic!("expected Comment, got {other:?}"),
    }
}
