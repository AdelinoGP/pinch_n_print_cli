//! Belt kinematics unit tests.
//!
//! Expected machine coordinates are derived from the physical belt model, not
//! from inverting this module's own matrices: a bed-frame point `(x, y, z)` —
//! belt surface at `z = 0`, Y along the belt — sits `z / sin a` up the tilted
//! gantry and `y + z·cot a` along the belt, at `X = bed_max_x − x` under
//! `rev_x`. Angles other than 45° are used on purpose: at 45° sin = cos and
//! tan = cot, which upstream notes once hid a swapped term.

use super::*;
use crate::{ExtrusionRole, IndexedTriangleSet, ObjectMesh};

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

fn config_at(angle: f32) -> BeltConfig {
    BeltConfig {
        rotation_angle: angle,
        tilt: angle,
        ..fixture_config()
    }
}

/// Physical expectation for the canonical X-tilt profile remap
/// (`rev_x`/`pos_z`/`pos_y`).
fn expected_machine(bed: [f64; 3], angle_deg: f64, bed_max_x: f64) -> [f64; 3] {
    let a = angle_deg.to_radians();
    [
        bed_max_x - bed[0],
        bed[2] / a.sin(),
        bed[1] + bed[2] * a.cos() / a.sin(),
    ]
}

fn box_object(id: &str, min: [f32; 3], size: [f32; 3]) -> ObjectMesh {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = [x0 + size[0], y0 + size[1], z0 + size[2]];
    let vertices = [
        (x0, y0, z0),
        (x1, y0, z0),
        (x1, y1, z0),
        (x0, y1, z0),
        (x0, y0, z1),
        (x1, y0, z1),
        (x1, y1, z1),
        (x0, y1, z1),
    ]
    .into_iter()
    .map(|(x, y, z)| Point3 { x, y, z })
    .collect();
    ObjectMesh {
        id: id.to_string(),
        mesh: IndexedTriangleSet {
            vertices,
            indices: vec![
                0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0,
                7, 3, 1, 2, 6, 1, 6, 5,
            ],
        },
        transform: Transform3d { matrix: IDENTITY },
        config: Default::default(),
        modifier_volumes: Vec::new(),
        paint_data: None,
        world_z_extent: None,
        ..Default::default()
    }
}

fn move_to(x: Option<f32>, y: Option<f32>, z: Option<f32>) -> GCodeCommand {
    GCodeCommand::Move {
        x,
        y,
        z,
        e: Some(0.5),
        f: Some(1200.0),
        role: ExtrusionRole::OuterWall,
    }
}

fn xyz(command: &GCodeCommand) -> [f32; 3] {
    match command {
        GCodeCommand::Move {
            x: Some(x),
            y: Some(y),
            z: Some(z),
            ..
        } => [*x, *y, *z],
        other => panic!("expected a full-XYZ move, got {other:?}"),
    }
}

#[test]
fn disabled_belt_is_identity_throughout() {
    let config = BeltConfig {
        belt_printer: false,
        ..fixture_config()
    };
    let mut mesh = MeshIR::default();
    mesh.objects
        .push(box_object("a", [100.0, 100.0, 0.0], [20.0, 20.0, 20.0]));
    let before = mesh.clone();
    assert_eq!(apply_forward_transform(&mut mesh, &config), 0.0);
    assert_eq!(mesh, before, "belt_printer=0 must not touch the mesh");

    let mut gcode = GCodeIR::default();
    gcode.commands.push(move_to(Some(1.0), None, Some(3.0)));
    apply_to_gcode(&mut gcode, &config, [256.0, 256.0, 260.0]).expect("identity never fails");
    assert_eq!(
        gcode.commands[0],
        move_to(Some(1.0), None, Some(3.0)),
        "partial moves stay partial"
    );
}

#[test]
fn bed_points_land_where_the_belt_geometry_puts_them() {
    for angle in [45.0_f32, 30.0, 60.0] {
        for z_shift in [0.0_f32, 37.5] {
            let config = BeltConfig {
                z_shift,
                ..config_at(angle)
            };
            let forward = build_forward_transform(&config).matrix;
            let lift = translation_z(f64::from(z_shift));
            let to_slicing = mul(&lift, &forward);
            let m = to_machine_matrix(&config, [256.0, 256.0, 260.0]);
            for bed in [[10.0, 20.0, 30.0], [128.0, 0.0, 0.0], [5.0, 250.0, 12.5]] {
                let machine = apply(&m, apply(&to_slicing, bed));
                let want = expected_machine(bed, f64::from(angle), 256.0);
                for axis in 0..3 {
                    assert!(
                        close(machine[axis], want[axis], 1e-6),
                        "angle {angle} shift {z_shift}: bed {bed:?} -> {machine:?}, want {want:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_slicing_layer_is_one_machine_z() {
    // Every point of one horizontal slicing plane prints at the same belt
    // position: the layer is a single belt step, the gantry sweeps X/Y.
    for angle in [45.0_f32, 30.0] {
        let config = BeltConfig {
            z_shift: 12.0,
            ..config_at(angle)
        };
        let m = to_machine_matrix(&config, [256.0, 256.0, 260.0]);
        let layer_z = 57.3;
        let zs: Vec<f64> = [[0.0, -40.0], [100.0, 3.0], [55.0, 80.0]]
            .into_iter()
            .map(|[x, y]| apply(&m, [x, y, layer_z])[2])
            .collect();
        assert!(
            zs.iter().all(|z| close(*z, zs[0], 1e-9)),
            "angle {angle}: one layer spans machine Z {zs:?}"
        );
    }
}

#[test]
fn canonical_45_degree_frame_matches_upstream_comment() {
    // Upstream MachineFrameTransform: "(x,y,z) -> (x, y/sin, y + z)" at 45°/X.
    let frame = machine_frame_matrix(&fixture_config());
    let p = apply(&frame, [5.0, 20.0, 30.0]);
    let s = 45.0_f64.to_radians().sin();
    assert!(
        close(p[0], 5.0, 1e-9) && close(p[1], 20.0 / s, 1e-9) && close(p[2], 50.0, 1e-9),
        "{p:?}"
    );
}

#[test]
fn decoupled_frame_tilt_drives_the_machine_frame_only() {
    // Rotation stays 45 (the slicing planes); the machine frame follows the
    // expert angle, so machine Y = z / sin(30) and Z = y + z * cot(30).
    let config = BeltConfig {
        frame_tilt_decouple: true,
        frame_tilt_angle: 30.0,
        ..fixture_config()
    };
    let a = 30.0_f64.to_radians();
    let p = apply(&machine_frame_matrix(&config), [5.0, 20.0, 30.0]);
    assert!(
        close(p[1], 20.0 / a.sin(), 1e-9) && close(p[2], 30.0 + 20.0 * a.cos() / a.sin(), 1e-9),
        "{p:?}"
    );
    // The forward rotation is untouched by the decouple.
    assert_eq!(
        build_forward_transform(&config).matrix,
        build_forward_transform(&fixture_config()).matrix
    );
}

#[test]
fn y_axis_tilt_uses_negated_shear_on_x() {
    let config = BeltConfig {
        rotation_axis: "y".to_string(),
        ..config_at(30.0)
    };
    let frame = machine_frame_matrix(&config);
    let a = 30.0_f64.to_radians();
    let p = apply(&frame, [10.0, 4.0, 7.0]);
    assert!(close(p[0], 10.0 / a.sin(), 1e-9));
    assert!(close(p[1], 4.0, 1e-9));
    assert!(close(p[2], 7.0 - 10.0 * a.cos() / a.sin(), 1e-9), "{p:?}");
}

#[test]
fn rev_offsets_read_the_full_bed_polygon() {
    // The GUI wire form: a flattened, non-square polygon. Reading pair 1 as
    // (x_max, y_max) would give y_max = 0 here.
    let bed = [0.0, 0.0, 300.0, 0.0, 300.0, 250.0, 0.0, 250.0];
    assert_eq!(bed_max_xy(&bed), [300.0, 250.0]);
    assert_eq!(
        bed_max_xy(&[-110.0, -110.0, 110.0, -110.0, 110.0, 110.0, -110.0, 110.0]),
        [110.0, 110.0]
    );

    let config = BeltConfig {
        belt_printer: true,
        rotation_axis: "none".to_string(),
        remap_x: "rev_x".to_string(),
        remap_y: "rev_y".to_string(),
        remap_z: "rev_z".to_string(),
        ..fixture_config()
    };
    let [bx, by] = bed_max_xy(&bed);
    let p = apply(&remap_matrix(&config, [bx, by, 260.0]), [10.0, 20.0, 30.0]);
    assert_eq!(p, [290.0, 230.0, 230.0]);
}

#[test]
fn neg_and_pos_remaps_select_and_sign_axes() {
    let config = BeltConfig {
        remap_x: "neg_y".to_string(),
        remap_y: "pos_x".to_string(),
        remap_z: "neg_z".to_string(),
        ..fixture_config()
    };
    let p = apply(
        &remap_matrix(&config, [256.0, 256.0, 260.0]),
        [1.0, 2.0, 3.0],
    );
    assert_eq!(p, [-2.0, 1.0, -3.0]);
}

#[test]
fn forward_transform_lifts_the_scene_to_the_belt_floor() {
    // A cube placed mid-plate, as the GUI places parts. Rotated about the
    // world origin it floats ~80 mm up; the lift must bring the lowest floor
    // point under it (minus the frame margin) to slicing Z = 0.
    let config = fixture_config();
    let mut mesh = MeshIR::default();
    mesh.objects
        .push(box_object("cube", [118.0, 118.0, 0.0], [20.0, 20.0, 20.0]));
    // A second object stored with the host's all-zero "identity" matrix.
    let mut zero = box_object("zero", [60.0, 150.0, 0.0], [10.0, 10.0, 10.0]);
    zero.transform = Transform3d { matrix: [0.0; 16] };
    mesh.objects.push(zero);

    let z_shift = f64::from(apply_forward_transform(&mut mesh, &config));
    let floor = BeltFloor::from_config(&config).expect("45°/X tilts the belt");
    let margin = floor.frame_margin();

    let mut lowest_floor = f64::INFINITY;
    for object in &mesh.objects {
        let (z_min, z_max) = object.world_z_extent.expect("extent recomputed");
        assert_eq!(
            z_min, 0.0,
            "{}: the slicing frame starts at the belt floor",
            object.id
        );
        let mut top = f64::NEG_INFINITY;
        for v in &object.mesh.vertices {
            let w = apply(
                &object.transform.matrix,
                [f64::from(v.x), f64::from(v.y), f64::from(v.z)],
            );
            let unlifted = [w[0], w[1], w[2] - z_shift];
            lowest_floor = lowest_floor.min(floor.z_at(unlifted).min(unlifted[2]) + z_shift);
            top = top.max(w[2]);
        }
        assert!(
            close(f64::from(z_max), top, 1e-3),
            "{}: z_max {z_max} vs {top}",
            object.id
        );
        // The zero-matrix object was rotated, not left flat: its height grew
        // from 10 to 10·(sin + cos).
        if object.id == "zero" {
            let span = top - lowest_floor.max(0.0);
            assert!(
                span > 10.0,
                "zero-matrix object kept its rotation (span {span})"
            );
        }
    }
    assert!(
        close(lowest_floor, margin, 1e-3),
        "lowest floor {lowest_floor} must sit at the {margin} mm margin"
    );

    // Bed-frame vertices survive the full forward → machine chain.
    let lifted = BeltConfig {
        z_shift: z_shift as f32,
        ..config
    };
    let m = to_machine_matrix(&lifted, [256.0, 256.0, 260.0]);
    let cube = &mesh.objects[0];
    let w = apply(&cube.transform.matrix, [118.0, 118.0, 20.0]);
    let machine = apply(&m, w);
    let want = expected_machine([118.0, 118.0, 20.0], 45.0, 256.0);
    for axis in 0..3 {
        assert!(
            close(machine[axis], want[axis], 1e-3),
            "{machine:?} vs {want:?}"
        );
    }
}

#[test]
fn gcode_rewrite_tracks_position_and_emits_every_axis() {
    let config = config_at(30.0);
    let vmax = [256.0, 256.0, 260.0];
    let m = to_machine_matrix(&config, vmax);
    let mut gcode = GCodeIR::default();
    gcode
        .commands
        .push(move_to(Some(10.0), Some(20.0), Some(5.0)));
    // Same layer, Z omitted: machine Y and Z still change with slicing Y.
    gcode.commands.push(move_to(Some(15.0), Some(40.0), None));
    gcode.commands.push(GCodeCommand::Comment {
        text: "unchanged".into(),
    });
    // E-only move: no position change, left alone.
    gcode.commands.push(GCodeCommand::Move {
        x: None,
        y: None,
        z: None,
        e: Some(-0.8),
        f: Some(2400.0),
        role: ExtrusionRole::OuterWall,
    });
    apply_to_gcode(&mut gcode, &config, vmax).expect("position is known from the first move");

    let want1 = apply(&m, [15.0, 40.0, 5.0]);
    let got1 = xyz(&gcode.commands[1]);
    for axis in 0..3 {
        assert!(
            close(f64::from(got1[axis]), want1[axis], 1e-3),
            "{got1:?} vs {want1:?}"
        );
    }
    match &gcode.commands[1] {
        GCodeCommand::Move { e, f, .. } => {
            assert_eq!((*e, *f), (Some(0.5), Some(1200.0)), "E/F untouched")
        }
        _ => unreachable!(),
    }
    assert_eq!(
        gcode.commands[2],
        GCodeCommand::Comment {
            text: "unchanged".into()
        }
    );
    assert!(matches!(
        gcode.commands[3],
        GCodeCommand::Move {
            x: None,
            y: None,
            z: None,
            ..
        }
    ));
}

#[test]
fn a_move_before_the_position_is_known_is_refused() {
    let mut gcode = GCodeIR::default();
    gcode.commands.push(move_to(Some(10.0), Some(20.0), None));
    let err = apply_to_gcode(&mut gcode, &fixture_config(), [256.0, 256.0, 260.0])
        .expect_err("Z unknown: the machine position cannot be computed");
    assert!(err.contains("#0"), "{err}");
}

#[test]
fn belt_floor_context_matches_bed_plane_and_support_offset() {
    let mut cfg = fixture_config();
    cfg.z_shift = 12.0;
    cfg.support_floor_offset = -2.0;
    let ctx = BeltFloorContext::from_config(&cfg).expect("45 deg X belt has floor");
    // At 45 deg X rotation, shear = tan(45) = 1.0, from_axis = 1 (Y).
    // z_floor(y) = 1.0 * y + 12.0 - 2.0 = y + 10.0.
    assert!(close(ctx.z_floor_at_xy(50.0, 5.0), 15.0, 1e-6));
    assert!(ctx.is_above_floor(50.0, 5.0, 15.0));
    assert!(ctx.is_above_floor(50.0, 5.0, 20.0));
    assert!(!ctx.is_above_floor(50.0, 5.0, 14.5));
    // u_floor_at_z(20.0) = (20.0 - 10.0) / 1.0 = 10.0
    assert!(close(ctx.u_floor_at_z(20.0), 10.0, 1e-6));
    assert_eq!(
        ctx.half_plane_span(20.0, 0.0, 8.0, 10.0),
        FloorHalfPlane::AllAbove
    );
    assert_eq!(
        ctx.half_plane_span(20.0, 12.0, 20.0, 10.0),
        FloorHalfPlane::AllBelow
    );
    assert_eq!(
        ctx.half_plane_span(20.0, 0.0, 20.0, 10.0),
        FloorHalfPlane::Clipped(-10.0, 10.0)
    );
    let (u0, u1) = ctx.contact_band_u(20.0, 0.2);
    assert!(close(u0, 9.8, 1e-6) && close(u1, 10.0, 1e-6), "{u0}..{u1}");

    // Negative shear (Y rotation at +45 deg => shear = -1.0, from_axis = 0).
    let mut ycfg = fixture_config();
    ycfg.rotation_axis = "y".into();
    ycfg.z_shift = 10.0;
    let yctx = BeltFloorContext::from_config(&ycfg).expect("Y belt has floor");
    // z_floor(x) = -x + 10.0; at z = 15.0, u_cut = -5.0, valid is x >= -5.0.
    assert!(close(yctx.u_floor_at_z(15.0), -5.0, 1e-6));
    assert_eq!(
        yctx.half_plane_span(15.0, -4.0, 10.0, 10.0),
        FloorHalfPlane::AllAbove
    );
    assert_eq!(
        yctx.half_plane_span(15.0, -20.0, -6.0, 10.0),
        FloorHalfPlane::AllBelow
    );
    assert_eq!(
        yctx.half_plane_span(15.0, -20.0, 10.0, 10.0),
        FloorHalfPlane::Clipped(-5.0, 20.0)
    );
}

#[test]
fn belt_purge_prism_places_beside_parts_and_scales_height_with_width() {
    let bed = [0.0, 0.0, 256.0, 0.0, 256.0, 256.0, 0.0, 256.0];
    let make_mesh = || {
        let mut m = MeshIR::default();
        m.objects.push(ObjectMesh {
            id: "part".into(),
            mesh: IndexedTriangleSet {
                vertices: vec![
                    Point3 {
                        x: 100.0,
                        y: 80.0,
                        z: 0.0,
                    },
                    Point3 {
                        x: 120.0,
                        y: 120.0,
                        z: 20.0,
                    },
                ],
                indices: Vec::new(),
            },
            transform: Transform3d { matrix: IDENTITY },
            ..Default::default()
        });
        m
    };

    let mut narrow_cfg = fixture_config();
    narrow_cfg.purge_tower_enabled = true;
    narrow_cfg.purge_tower_width = 15.0;
    let mut m_narrow = make_mesh();
    let (n_min, n_max) = inject_belt_purge_prism(&mut m_narrow, &narrow_cfg, &bed, 100.0, 0.2)
        .expect("narrow prism injected");
    assert_eq!(m_narrow.objects.len(), 2);
    assert_eq!(m_narrow.objects[1].id, BELT_PURGE_TOWER_OBJECT_ID);
    assert!(n_min[0] >= 124.9 && close(f64::from(n_max[0] - n_min[0]), 15.0, 1e-4));
    assert!(close(f64::from(n_min[2]), 0.0, 1e-6));

    let mut wide_cfg = fixture_config();
    wide_cfg.purge_tower_enabled = true;
    wide_cfg.purge_tower_width = 30.0;
    let mut m_wide = make_mesh();
    let (_, w_max) = inject_belt_purge_prism(&mut m_wide, &wide_cfg, &bed, 100.0, 0.2)
        .expect("wide prism injected");
    assert!(
        w_max[2] < n_max[2],
        "wider prism ({:.2} mm) must be shorter than narrow prism ({:.2} mm)",
        w_max[2],
        n_max[2]
    );
}
