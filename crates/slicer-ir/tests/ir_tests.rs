//! TDD tests for all IR structs
//! These tests will FAIL initially, then we implement structs to make them pass

use slicer_ir::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn modifier_region_namespace_is_disjoint_from_regular_ids() {
        let sub_id = modifier_sub_region_id(7, "object", &[]);

        assert!(is_modifier_namespace_id(sub_id));
        assert_eq!(modifier_base_region_id(sub_id), Some(7));
        for ordinary_id in [0, 1, 7, MODIFIER_VARIANT_REGION_ID_STRIDE, 1_000_000] {
            assert!(!is_modifier_namespace_id(ordinary_id));
            assert_eq!(modifier_base_region_id(ordinary_id), None);
        }
        assert!(!is_modifier_namespace_id(MODIFIER_FOOTPRINT_REGION_ID));
        assert_eq!(modifier_base_region_id(MODIFIER_FOOTPRINT_REGION_ID), None);
    }

    #[test]
    fn modifier_region_namespace_hash_includes_footprint_holes() {
        let contour = Polygon {
            points: vec![
                Point2 { x: 0, y: 0 },
                Point2 { x: 10_000, y: 0 },
                Point2 {
                    x: 10_000,
                    y: 10_000,
                },
                Point2 { x: 0, y: 10_000 },
            ],
        };
        let hole = Polygon {
            points: vec![
                Point2 { x: 2_000, y: 2_000 },
                Point2 { x: 8_000, y: 2_000 },
                Point2 { x: 8_000, y: 8_000 },
                Point2 { x: 2_000, y: 8_000 },
            ],
        };
        let solid = vec![ExPolygon {
            contour: contour.clone(),
            holes: Vec::new(),
        }];
        let holed = vec![ExPolygon {
            contour,
            holes: vec![hole],
        }];

        assert_ne!(
            modifier_sub_region_id(0, "object", &solid),
            modifier_sub_region_id(0, "object", &holed),
            "modifier footprints with different holes must not share an id"
        );
    }

    // Helper macro to test serde round-trip
    macro_rules! test_serde_roundtrip {
        ($value:expr) => {
            let serialized = postcard::to_allocvec(&$value).unwrap();
            let deserialized = postcard::from_bytes(&serialized).unwrap();
            assert_eq!($value, deserialized);
        };
    }

    #[test]
    fn test_point2_coordinate_system() {
        // Point2 uses scaled integers: 1 unit = 100 nm = 10^-4 mm
        // 1 mm = 10,000 units
        let point = Point2::from_mm(1.0, 1.0);
        assert_eq!(point.x, 10_000);
        assert_eq!(point.y, 10_000);

        let point2 = Point2::from_mm(0.4, 0.4); // nozzle diameter
        assert_eq!(point2.x, 4_000);
        assert_eq!(point2.y, 4_000);

        // Round-trip
        let (mm_x, mm_y) = point.to_mm();
        assert!((mm_x - 1.0).abs() < 0.0001);
        assert!((mm_y - 1.0).abs() < 0.0001);
    }

    #[test]
    fn test_point3_types() {
        // Point3 uses f32 in millimeters
        let point = Point3 {
            x: 1.5,
            y: 2.5,
            z: 3.5,
        };
        assert!((point.x - 1.5).abs() < 0.0001);

        test_serde_roundtrip!(point);
    }

    #[test]
    fn test_bounding_box3() {
        let bbox = BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 100.0,
                y: 100.0,
                z: 100.0,
            },
        };

        test_serde_roundtrip!(bbox);
    }

    #[test]
    fn test_transform3d() {
        // Column-major 4x4 matrix
        let transform = Transform3d {
            matrix: [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
        };

        test_serde_roundtrip!(transform);
    }

    // Packet rust-audit-remediation_10 step 1 (AC-2 reader half). Asserts
    // nothing about `Default` — that is step 3's `transform3d_default_is_the_identity`.
    #[test]
    fn identity_readers_distinguish_zero_identity_and_translation() {
        let zero = [0.0; 16];

        assert!(Transform3d::is_all_zero_matrix(&zero));
        assert!(!Transform3d::is_all_zero_matrix(
            &Transform3d::IDENTITY.matrix
        ));

        // The legacy `[0.0; 16]` fixture convention decodes as identity too.
        assert!(Transform3d::is_identity_matrix(&zero));
        assert!(Transform3d::is_identity_matrix(
            &Transform3d::IDENTITY.matrix
        ));

        let zero_transform = Transform3d { matrix: zero };
        assert_eq!(
            zero_transform.effective_matrix(),
            Transform3d::IDENTITY.matrix
        );

        // A real translation: identity diagonal, `m[12] = 5.0`, `m[15] = 1.0`.
        let mut translation = Transform3d::IDENTITY.matrix;
        translation[12] = 5.0;
        translation[15] = 1.0;
        let translation_transform = Transform3d {
            matrix: translation,
        };
        assert_eq!(translation_transform.effective_matrix(), translation);
        assert!(!Transform3d::is_all_zero_matrix(&translation));
        assert!(!Transform3d::is_identity_matrix(&translation));
    }

    // AC-1 (packet rust-audit-remediation_10 step 3). The only test in the
    // packet that asserts anything about `Default`: a regression that
    // restores the derived all-zeros `Default` fails exactly this test.
    #[test]
    fn transform3d_default_is_the_identity() {
        assert_eq!(Transform3d::default(), Transform3d::IDENTITY);

        let m = Transform3d::IDENTITY.matrix;
        assert_eq!(m[0], 1.0);
        assert_eq!(m[5], 1.0);
        assert_eq!(m[10], 1.0);
        assert_eq!(m[15], 1.0);
        for (i, v) in m.iter().enumerate() {
            if i != 0 && i != 5 && i != 10 && i != 15 {
                assert_eq!(*v, 0.0, "IDENTITY.matrix[{i}] must be 0.0");
            }
        }
    }

    #[test]
    fn test_indexed_triangle_set() {
        let triangles = IndexedTriangleSet {
            vertices: vec![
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
            ],
            indices: vec![0, 1, 2],
        };

        test_serde_roundtrip!(triangles);
    }

    #[test]
    fn test_version_semver() {
        let version = SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        };

        assert_eq!(version.to_string(), "1.0.0");
        test_serde_roundtrip!(version);
    }

    #[test]
    fn test_mesh_ir() {
        let mesh_ir = MeshIR {
            schema_version: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            objects: vec![],
            build_volume: BoundingBox3 {
                min: Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                max: Point3 {
                    x: 200.0,
                    y: 200.0,
                    z: 200.0,
                },
            },
        };

        test_serde_roundtrip!(mesh_ir);
    }

    #[test]
    fn test_object_mesh() {
        let obj_mesh = ObjectMesh {
            id: "test-uuid-1234".to_string(),
            mesh: IndexedTriangleSet {
                vertices: vec![Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                }],
                indices: vec![0, 1, 2],
            },
            transform: Transform3d { matrix: [1.0; 16] },
            config: ObjectConfig {
                data: HashMap::new(),
            },
            ..Default::default()
        };

        test_serde_roundtrip!(obj_mesh);
    }

    #[test]
    fn test_facet_paint_data() {
        let paint_data = FacetPaintData {
            layers: vec![PaintLayer {
                semantic: PaintSemantic::Material,
                facet_values: vec![Some(PaintValue::ToolIndex(1))],
                strokes: vec![],
            }],
        };

        test_serde_roundtrip!(paint_data);
    }

    #[test]
    fn test_paint_semantic() {
        let material = PaintSemantic::Material;
        let fuzzy = PaintSemantic::FuzzySkin;
        let enforcer = PaintSemantic::SupportEnforcer;
        let blocker = PaintSemantic::SupportBlocker;
        let custom = PaintSemantic::Custom("com.example/test@1".to_string());

        test_serde_roundtrip!(material);
        test_serde_roundtrip!(fuzzy);
        test_serde_roundtrip!(enforcer);
        test_serde_roundtrip!(blocker);
        test_serde_roundtrip!(custom);
    }

    /// D6 priority precedence: the derived `Ord` must rank the built-in
    /// semantics Material > FuzzySkin > SupportEnforcer > SupportBlocker >
    /// Custom, because `RegionKey.variant_chain` normalization sorts by it and
    /// the cross-product expansion in `execute_region_mapping_with_cap`
    /// depends on the canonical order for deterministic region hashing.
    #[test]
    fn paint_semantic_derived_ordering_ranks_material_first() {
        let mut sorted = vec![
            PaintSemantic::Custom("custom1".to_string()),
            PaintSemantic::SupportBlocker,
            PaintSemantic::SupportEnforcer,
            PaintSemantic::FuzzySkin,
            PaintSemantic::Material,
        ];
        sorted.sort();
        assert_eq!(
            sorted,
            vec![
                PaintSemantic::Material,
                PaintSemantic::FuzzySkin,
                PaintSemantic::SupportEnforcer,
                PaintSemantic::SupportBlocker,
                PaintSemantic::Custom("custom1".to_string()),
            ],
            "PaintSemantic's derived Ord must rank built-ins in the documented D6 order"
        );
    }

    #[test]
    fn test_paint_value() {
        let flag = PaintValue::Flag(true);
        let scalar = PaintValue::Scalar(0.5);
        let tool = PaintValue::ToolIndex(2);

        test_serde_roundtrip!(flag);
        test_serde_roundtrip!(scalar);
        test_serde_roundtrip!(tool);
    }

    #[test]
    fn test_paint_stroke() {
        let stroke = PaintStroke {
            triangles: vec![[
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
            ]],
            semantic: PaintSemantic::Material,
            value: PaintValue::ToolIndex(1),
        };

        test_serde_roundtrip!(stroke);
    }

    #[test]
    fn test_modifier_volume() {
        let modifier = ModifierVolume::new(
            "mod-123".to_string(),
            IndexedTriangleSet::default(),
            ConfigDelta::default(),
            10,
            ModifierKind::SupportEnforcer,
        );

        test_serde_roundtrip!(modifier);
    }

    #[test]
    fn test_surface_classification_ir() {
        let surf_ir = SurfaceClassificationIR {
            schema_version: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            ..SurfaceClassificationIR::default()
        };

        test_serde_roundtrip!(surf_ir);
    }

    #[test]
    fn test_facet_class() {
        test_serde_roundtrip!(FacetClass::Normal);
        test_serde_roundtrip!(FacetClass::NearHorizontal {
            slope_angle_deg: 5.0
        });
        test_serde_roundtrip!(FacetClass::Overhang { angle_deg: 45.0 });
        test_serde_roundtrip!(FacetClass::Bridge);
        test_serde_roundtrip!(FacetClass::TopSurface);
        test_serde_roundtrip!(FacetClass::BottomSurface);
    }

    #[test]
    fn test_surface_group() {
        // exhaustive: carrier/roundtrip test asserts every field travels
        let group = SurfaceGroup {
            id: 42,
            facet_indices: vec![0, 1, 2],
            z_min: 10.0,
            z_max: 20.0,
            area_mm2: 100.0,
            printable: true,
            shell_count: 3,
        };

        test_serde_roundtrip!(group);
    }

    #[test]
    fn test_bridge_region() {
        let region = BridgeRegion {
            id: 100,
            facet_indices: vec![0, 1, 2],
            bridge_direction_deg: 90.0,
            ..Default::default()
        };

        test_serde_roundtrip!(region);
    }

    #[test]
    fn test_overhang_region() {
        let region = OverhangRegion {
            id: 200,
            facet_indices: vec![0, 1, 2],
            max_angle_deg: 60.0,
            needs_support: true,
            ..Default::default()
        };

        test_serde_roundtrip!(region);
    }

    #[test]
    fn test_layer_plan_ir() {
        let plan = LayerPlanIR {
            schema_version: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            global_layers: vec![],
            object_participation: std::collections::HashMap::new(),
        };

        test_serde_roundtrip!(plan);
    }

    #[test]
    fn test_global_layer() {
        let layer = GlobalLayer {
            index: 0,
            z: 0.2,
            ..Default::default()
        };

        test_serde_roundtrip!(layer);
    }

    #[test]
    fn test_active_region() {
        let region = ActiveRegion {
            object_id: "obj-1".to_string(),
            region_id: 1,
            resolved_config: ResolvedConfig::default(),
            effective_layer_height: 0.2,
            ..Default::default()
        };

        test_serde_roundtrip!(region);
    }

    // test_paint_region_ir + test_semantic_region: deleted in packet 95 sub-step 16
    // along with the PaintRegionIR / SemanticRegion / LayerPaintMap types they covered.
    // There is no v2 equivalent — per-variant polygons inline into SliceIR.regions[*]
    // via D8; per-region segment_annotations carry modifier-volume routing via D14.

    #[test]
    fn test_region_map_ir() {
        let map = RegionMapIR {
            schema_version: SemVer {
                major: 2,
                minor: 0,
                patch: 0,
            },
            entries: std::collections::HashMap::new(),
            configs: Vec::new(),
        };

        test_serde_roundtrip!(map);
    }

    #[test]
    fn test_region_key() {
        let key = RegionKey {
            global_layer_index: 0,
            object_id: "obj-1".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
        };

        test_serde_roundtrip!(key);
    }

    #[test]
    fn test_slice_ir() {
        let slice = SliceIR {
            schema_version: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            global_layer_index: 0,
            z: 0.2,
            regions: vec![],
        };

        test_serde_roundtrip!(slice);
    }

    #[test]
    fn test_sliced_region() {
        let region = SlicedRegion {
            object_id: "obj-1".to_string(),
            region_id: 1,
            polygons: vec![],
            infill_areas: vec![],
            effective_layer_height: 0.2,
            ..Default::default()
        };

        test_serde_roundtrip!(region);
    }

    /// Packet bridge: schema 2.0.0 introduces `segment_annotations` (renamed
    /// from `segment_annotations`) and `variant_chain` on `SlicedRegion`. Round-trip
    /// the populated form to lock in serde stability.
    #[test]
    fn test_sliced_region_shell_classification_roundtrip() {
        let square = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(0.0, 0.0),
                    Point2::from_mm(1.0, 0.0),
                    Point2::from_mm(1.0, 1.0),
                    Point2::from_mm(0.0, 1.0),
                ],
            },
            holes: vec![],
        };
        let region = SlicedRegion {
            object_id: "obj-shell".to_string(),
            region_id: 2,
            polygons: vec![square.clone()],
            infill_areas: vec![square.clone()],
            effective_layer_height: 0.2,
            top_shell_index: Some(0),
            bottom_shell_index: Some(2),
            top_solid_fill: vec![square.clone()],
            bottom_solid_fill: vec![square],
            ..Default::default()
        };

        test_serde_roundtrip!(region);
    }

    #[test]
    fn test_expolygon() {
        let poly = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(0.0, 0.0),
                    Point2::from_mm(1.0, 0.0),
                    Point2::from_mm(1.0, 1.0),
                    Point2::from_mm(0.0, 1.0),
                ],
            },
            holes: vec![],
        };

        test_serde_roundtrip!(poly);
    }

    #[test]
    fn test_gcode_ir() {
        let gcode = GCodeIR {
            schema_version: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            commands: vec![],
            metadata: PrintMetadata {
                estimated_print_time_s: 3600,
                filament_used_mm: vec![1000.0],
                layer_count: 100,
                slicer_version: "0.1.0".to_string(),
            },
        };

        test_serde_roundtrip!(gcode);
    }

    #[test]
    fn test_gcode_command() {
        test_serde_roundtrip!(GCodeCommand::Move {
            x: Some(100.0),
            y: Some(200.0),
            z: Some(0.2),
            e: Some(1.0),
            f: Some(3000.0),
            role: ExtrusionRole::OuterWall,
        });

        test_serde_roundtrip!(GCodeCommand::Retract {
            length: 1.0,
            speed: 30.0,
            mode: RetractMode::Gcode,
        });
        test_serde_roundtrip!(GCodeCommand::FanSpeed { value: 255 });
        test_serde_roundtrip!(GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1
        });
        test_serde_roundtrip!(GCodeCommand::Comment {
            text: "test".to_string()
        });
    }

    #[test]
    fn test_extrusion_role() {
        test_serde_roundtrip!(ExtrusionRole::OuterWall);
        test_serde_roundtrip!(ExtrusionRole::InnerWall);
        test_serde_roundtrip!(ExtrusionRole::SupportMaterial);
        test_serde_roundtrip!(ExtrusionRole::Custom("custom_role".to_string()));
    }

    #[test]
    fn test_wall_feature_flags() {
        let flags = WallFeatureFlags {
            tool_index: Some(1),
            fuzzy_skin: true,
            ..Default::default()
        };

        test_serde_roundtrip!(flags);
    }

    #[test]
    fn test_wall_boundary_type() {
        test_serde_roundtrip!(WallBoundaryType::ExteriorSurface);
        test_serde_roundtrip!(WallBoundaryType::MaterialBoundary {
            segments: vec![MaterialBoundarySegment {
                point_range: 0..1,
                near_tool: None,
                far_tool: Some(1),
            }]
        });
        test_serde_roundtrip!(WallBoundaryType::Interior);
    }

    #[test]
    fn test_loop_type() {
        test_serde_roundtrip!(LoopType::Outer);
        test_serde_roundtrip!(LoopType::Inner);
        test_serde_roundtrip!(LoopType::ThinWall);
        test_serde_roundtrip!(LoopType::NonPlanarShell);
    }

    #[test]
    fn test_seam_reason() {
        test_serde_roundtrip!(SeamReason::Concave);
        test_serde_roundtrip!(SeamReason::Aligned);
        test_serde_roundtrip!(SeamReason::UserForced);
        test_serde_roundtrip!(SeamReason::Sharp);
    }

    // test-quality: compile witness — sole compile check of the slicer_ir::BridgeRegionId / slicer_ir::OverhangRegionId root re-exports and their u64 alias shape
    #[test]
    fn test_types_ids() {
        let _bridge_id: BridgeRegionId = 100_u64;
        let _overhang_id: OverhangRegionId = 200_u64;
    }

    #[test]
    fn test_wall_generator() {
        test_serde_roundtrip!(WallGenerator::Classic);
        test_serde_roundtrip!(WallGenerator::Arachne);
    }

    #[test]
    fn test_support_type() {
        test_serde_roundtrip!(SupportType::NormalAuto);
        test_serde_roundtrip!(SupportType::TreeAuto);
        test_serde_roundtrip!(SupportType::NormalManual);
        test_serde_roundtrip!(SupportType::TreeManual);
    }

    /// F-19: the serde wire tokens are the canonical `s_keys_map_SupportType`
    /// spellings, and the two axes agree with canonical's `is_auto` / `is_tree`
    /// free functions (`PrintConfig.hpp`).
    #[test]
    fn support_type_wire_tokens_are_canonical_spellings() {
        for (value, spelling, is_auto, is_tree) in [
            (SupportType::NormalAuto, "normal(auto)", true, false),
            (SupportType::TreeAuto, "tree(auto)", true, true),
            (SupportType::NormalManual, "normal(manual)", false, false),
            (SupportType::TreeManual, "tree(manual)", false, true),
        ] {
            assert_eq!(
                serde_json::to_string(&value).unwrap(),
                format!("\"{spelling}\"")
            );
            assert_eq!(SupportType::from_canonical_str(spelling), Some(value));
            assert_eq!(value.as_canonical_str(), spelling);
            assert_eq!(value.is_auto(), is_auto);
            assert_eq!(value.is_tree(), is_tree);
            assert_eq!(
                slicer_ir::canonical_support_family(Some(spelling)),
                if is_tree { "tree" } else { "traditional" }
            );
        }
        assert_eq!(SupportType::from_canonical_str("Tree"), None);
        assert_eq!(SupportType::from_canonical_str("normal"), None);
    }

    /// The pre-F-19 tokens must **not** deserialize — that breakage is what
    /// `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` 3.0.0 records.
    #[test]
    fn support_type_rejects_pre_f19_tokens() {
        assert!(serde_json::from_str::<SupportType>("\"Traditional\"").is_err());
        assert!(serde_json::from_str::<SupportType>("\"Tree\"").is_err());
    }
}

#[test]
fn typed_modifier_kind_mesh_ir_minor_contract() {
    let legacy_cases = [
        (
            ModifierKind::ParameterModifier,
            "modifier_part",
            "AllFeatures",
        ),
        (ModifierKind::NegativePart, "negative_part", "Infill"),
        (
            ModifierKind::SupportEnforcer,
            "support_enforcer",
            "Perimeters",
        ),
        (ModifierKind::SupportBlocker, "support_blocker", "Support"),
    ];

    for (kind, legacy_subtype, legacy_scope) in legacy_cases {
        let modifier = ModifierVolume::new(
            format!("modifier-{kind:?}"),
            IndexedTriangleSet::default(),
            ConfigDelta::default(),
            0,
            kind,
        );

        let serialized = serde_json::to_value(&modifier).unwrap();
        let serialized_fields = serialized
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            serialized_fields,
            ["id", "mesh", "config_delta", "priority", "kind"]
                .into_iter()
                .map(str::to_owned)
                .collect()
        );
        assert!(serialized.get("applies_to").is_none());

        let deserialized: ModifierVolume = serde_json::from_value(serialized).unwrap();
        assert_eq!(modifier.kind(), kind);
        assert_eq!(deserialized.kind(), kind);

        let mut legacy_payload = serde_json::to_value(&modifier).unwrap();
        let legacy_fields = legacy_payload.as_object_mut().unwrap();
        legacy_fields.remove("kind");
        legacy_fields.insert("applies_to".to_owned(), serde_json::json!(legacy_scope));
        legacy_fields
            .get_mut("config_delta")
            .unwrap()
            .get_mut("fields")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert(
                "subtype".to_owned(),
                serde_json::json!({ "String": legacy_subtype }),
            );

        let legacy_deserialized: ModifierVolume = serde_json::from_value(legacy_payload).unwrap();
        assert_eq!(legacy_deserialized.kind(), kind);

        let normalized = serde_json::to_value(legacy_deserialized).unwrap();
        assert!(normalized.get("applies_to").is_none());
        assert!(normalized["config_delta"]["fields"]
            .get("subtype")
            .is_none());
    }

    let mut unclassified_legacy_payload = serde_json::to_value(ModifierVolume::new(
        "unclassified-legacy".to_owned(),
        IndexedTriangleSet::default(),
        ConfigDelta::default(),
        0,
        ModifierKind::ParameterModifier,
    ))
    .unwrap();
    let unclassified_fields = unclassified_legacy_payload.as_object_mut().unwrap();
    unclassified_fields.remove("kind");
    unclassified_fields.insert("applies_to".to_owned(), serde_json::json!("AllFeatures"));
    assert!(serde_json::from_value::<ModifierVolume>(unclassified_legacy_payload).is_err());

    let pre_activation_mesh_version = SemVer {
        major: 1,
        minor: 2,
        patch: 0,
    };
    assert_eq!(
        CURRENT_MESH_IR_SCHEMA_VERSION.major,
        pre_activation_mesh_version.major
    );
    assert_eq!(
        CURRENT_MESH_IR_SCHEMA_VERSION.minor,
        pre_activation_mesh_version.minor + 1
    );
    assert_eq!(CURRENT_MESH_IR_SCHEMA_VERSION.patch, 0);
}

/// AC-10 (packet 36-rev1): bridge_detector_schema_versions_are_constant_sourced
///
/// Asserts that:
///   (a) CURRENT_SURFACE_CLASSIFICATION_SCHEMA_VERSION == SemVer { 2, 0, 0 }
///   (b) CURRENT_SLICE_IR_SCHEMA_VERSION == SemVer { 4, 12, 0 }
///   (c) SurfaceClassificationIR::default().schema_version == CURRENT_SURFACE_CLASSIFICATION_SCHEMA_VERSION
///   (d) SliceIR::default().schema_version == CURRENT_SLICE_IR_SCHEMA_VERSION
///
/// This is the crate's sole `CURRENT_SLICE_IR_SCHEMA_VERSION` literal pin; a schema bump edits only it.
#[test]
fn bridge_detector_schema_versions_are_constant_sourced() {
    // (a)
    assert_eq!(
        slicer_ir::CURRENT_SURFACE_CLASSIFICATION_SCHEMA_VERSION,
        slicer_ir::SemVer {
            major: 2,
            minor: 0,
            patch: 0
        },
        "CURRENT_SURFACE_CLASSIFICATION_SCHEMA_VERSION must be (2, 0, 0)"
    );

    // (b) — bumped to 4.0.0 by packet 91 (paint-pipeline-schema-scaffolding);
    //       minor bump to 4.1.0 by `docs/specs/infill-fill-partition-plan.md`
    //       added the additive `SlicedRegion.sparse_infill_area` field.
    //       minor bump to 4.2.0 by packet 102 step 2 — widened
    //       `WallBoundaryType::MaterialBoundary` from single `adjacent_tool: u32`
    //       to `segments: Vec<MaterialBoundarySegment>`.
    //       minor bump to 4.4.0 by packet 105 — additive `LoopType::GapFill` +
    //       `ExtrusionRole::GapFill` variants (this pin was left stale at 4.2.0
    //       by that change; corrected to track the constant).
    //       minor bump to 4.6.0 by packet 109 — removal of the dead
    //       `SlicedRegion.external_contour` field and its WIT `external-contour`
    //       accessor. Field removal is *major* by default per docs/02_ir_schemas.md
    //       §"IR Versioning Contract", but this removal ships COMPATIBLE as a minor:
    //       no live consumer, serde ignores the absent field, and every module
    //       declares `max_ir_schema = 5.0.0` so a 5.0.0 host would fail the
    //       scheduler `validate_ir_versions` gate for all modules. (4.5.0 was
    //       struck/reserved by P106; see the docs/02 Contract note.)
    //       minor bump to 4.7.0 by packet 112 (AC-5) — additive new
    //       ExtrusionLine/ExtrusionJunction IR for Arachne extrusion wireup.
    //       minor bump to 4.8.0 by packet 233 — additive InternalBridgeInfill role.
    //       minor bump to 4.9.0 by packet 240a — additive `GlobalLayer.is_raft`
    //       and `SlicedRegion.raft_fill` raft-substrate carriers.
    //       minor bump to 4.10.0 — additive
    //       `SlicedRegion.internal_bridge_angles_deg` carrier.
    //       minor bump to 4.11.0 (packet 60) — additive
    //       `SlicedRegion.uncompensated_polygons` carrier for canonical's
    //       `lslices_elfoot_uncompensated` footprint. `#[serde(default)]`
    //       keeps 4.10.0 documents decoding with `None`.
    //       minor bump to 4.12.0 — additive
    //       `SlicedRegion.top_surface_polygons` / `bottom_surface_polygons`
    //       carriers for canonical `stTop` / `stBottom` full-width exposed
    //       slice surfaces before wall-inset fill partitioning.
    assert_eq!(
        slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
        slicer_ir::SemVer {
            major: 4,
            minor: 13,
            patch: 0
        },
        "CURRENT_SLICE_IR_SCHEMA_VERSION must be (4, 12, 0)"
    );

    // (c)
    let surf_ir = SurfaceClassificationIR::default();
    assert_eq!(
        surf_ir.schema_version,
        slicer_ir::CURRENT_SURFACE_CLASSIFICATION_SCHEMA_VERSION,
        "SurfaceClassificationIR::default() schema_version must equal the constant"
    );

    // (d)
    let slice_ir = SliceIR::default();
    assert_eq!(
        slice_ir.schema_version,
        slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
        "SliceIR::default() schema_version must equal the constant"
    );
}

/// AC-N3 (packet 60): adding `SlicedRegion.uncompensated_polygons` is an
/// additive minor bump, so a document written before the field existed must
/// decode with `None` rather than failing or materialising an empty footprint.
///
/// The document below is hand-written JSON (the schema contract), not a frozen
/// binary fixture; `crates/slicer-ir/tests/fixtures/` holds no `SliceIR` or
/// `SlicedRegion` pin.
#[test]
fn sliced_region_without_uncompensated_polygons_decodes_as_none() {
    let decoded: SlicedRegion = serde_json::from_str(
        r#"{"object_id":"o","region_id":1,"polygons":[],"infill_areas":[],"nonplanar_surface":null,"effective_layer_height":0.2}"#,
    )
    .expect("a document predating the additive field must decode");
    assert_eq!(
        decoded.uncompensated_polygons, None,
        "the absent additive field must default to None, never to an empty footprint"
    );
    assert_eq!(
        decoded.sparse_infill_height_mm, None,
        "the absent infill-combination height must default to None (uncombined)"
    );
    assert!(decoded.combined_sparse_infill_areas.is_empty());
    assert!(decoded.sparse_infill_void_areas.is_empty());
}

/// TASK-200b: every schema-versioned IR's `Default` must pin
/// `schema_version` to the matching `CURRENT_*_IR_SCHEMA_VERSION` constant.
#[test]
fn chunk2_ir_schema_versions_are_default_sourced() {
    assert_eq!(
        MeshIR::default().schema_version,
        slicer_ir::CURRENT_MESH_IR_SCHEMA_VERSION,
        "MeshIR::default().schema_version must equal CURRENT_MESH_IR_SCHEMA_VERSION"
    );
    assert_eq!(
        LayerPlanIR::default().schema_version,
        slicer_ir::CURRENT_LAYER_PLAN_IR_SCHEMA_VERSION,
        "LayerPlanIR::default().schema_version must equal CURRENT_LAYER_PLAN_IR_SCHEMA_VERSION"
    );
    assert_eq!(
        SeamPlanIR::default().schema_version,
        slicer_ir::CURRENT_SEAM_PLAN_IR_SCHEMA_VERSION,
        "SeamPlanIR::default().schema_version must equal CURRENT_SEAM_PLAN_IR_SCHEMA_VERSION"
    );
    assert_eq!(
        SupportPlanIR::default().schema_version,
        slicer_ir::CURRENT_SUPPORT_PLAN_IR_SCHEMA_VERSION,
        "SupportPlanIR::default().schema_version must equal CURRENT_SUPPORT_PLAN_IR_SCHEMA_VERSION"
    );
    assert_eq!(
        SupportGeometryIR::default().schema_version,
        slicer_ir::CURRENT_SUPPORT_GEOMETRY_IR_SCHEMA_VERSION,
        "SupportGeometryIR::default().schema_version must equal CURRENT_SUPPORT_GEOMETRY_IR_SCHEMA_VERSION"
    );
    assert_eq!(
        slicer_ir::slice_ir::SupportAnalysisIR::default().schema_version,
        slicer_ir::slice_ir::CURRENT_SUPPORT_ANALYSIS_IR_SCHEMA_VERSION,
        "SupportAnalysisIR::default().schema_version must equal CURRENT_SUPPORT_ANALYSIS_IR_SCHEMA_VERSION"
    );
    assert_eq!(
        RegionMapIR::default().schema_version,
        slicer_ir::CURRENT_REGION_MAP_IR_SCHEMA_VERSION,
        "RegionMapIR::default().schema_version must equal CURRENT_REGION_MAP_IR_SCHEMA_VERSION"
    );
    assert_eq!(
        PerimeterIR::default().schema_version,
        slicer_ir::CURRENT_PERIMETER_IR_SCHEMA_VERSION,
        "PerimeterIR::default().schema_version must equal CURRENT_PERIMETER_IR_SCHEMA_VERSION"
    );
    assert_eq!(
        InfillIR::default().schema_version,
        slicer_ir::CURRENT_INFILL_IR_SCHEMA_VERSION,
        "InfillIR::default().schema_version must equal CURRENT_INFILL_IR_SCHEMA_VERSION"
    );
    assert_eq!(
        SupportIR::default().schema_version,
        slicer_ir::CURRENT_SUPPORT_IR_SCHEMA_VERSION,
        "SupportIR::default().schema_version must equal CURRENT_SUPPORT_IR_SCHEMA_VERSION"
    );
    assert_eq!(
        LayerCollectionIR::default().schema_version,
        slicer_ir::CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION,
        "LayerCollectionIR::default().schema_version must equal CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION"
    );
    assert_eq!(
        GCodeIR::default().schema_version,
        slicer_ir::CURRENT_GCODE_IR_SCHEMA_VERSION,
        "GCodeIR::default().schema_version must equal CURRENT_GCODE_IR_SCHEMA_VERSION"
    );
}

// Regression: packet 91 DEV-91-3. A freshly-defaulted RegionMapIR must seed
// configs[0] with a default ResolvedConfig so ConfigId::default() (= ConfigId(0))
// is always a valid interner index. Without the seed, config_for(&key) panics
// with `index out of bounds: the len is 0 but the index is 0` on any caller
// that constructs a RegionPlan with ConfigId::default() and indexes through it
// (caught originally by prepass_support_geometry_tdd::host_builtin_runs_before_guest).
#[test]
fn region_map_default_has_seeded_config_at_index_zero() {
    let rm = RegionMapIR::default();
    assert_eq!(
        rm.configs.len(),
        1,
        "RegionMapIR::default() must seed configs[0] with ResolvedConfig::default()"
    );
    assert_eq!(
        rm.configs[0],
        ResolvedConfig::default(),
        "configs[0] must equal ResolvedConfig::default() so ConfigId(0) resolves to defaults"
    );
}

#[test]
fn config_for_works_on_default_region_map_with_default_config_id() {
    use std::collections::{BTreeMap, HashMap};
    let mut rm = RegionMapIR::default();
    let key = RegionKey {
        global_layer_index: 0,
        object_id: "obj-test".to_string(),
        region_id: 1,
        variant_chain: Vec::new(),
    };
    let plan = RegionPlan {
        config: ConfigId::default(),
        stage_modules: HashMap::new(),
        paint_overrides: BTreeMap::new(),
    };
    rm.entries.insert(key.clone(), plan);
    // Must not panic; must return a reference to the default-seeded config.
    let resolved = rm.config_for(&key);
    assert_eq!(
        resolved,
        &ResolvedConfig::default(),
        "config_for(&key) on a default RegionMapIR with ConfigId::default() must return ResolvedConfig::default()"
    );
}

/// AC-10 (packet 09, step 13): one region-id rule, with the canonical
/// spelling as the only accepted form. `slicer_ir::parse_canonical_region_id`
/// accepts exactly the decimal `u64` spelling that round-trips through
/// `to_string` — leading zeros, signs, whitespace, hex and floats all fail —
/// and every rejection's `Display` quotes the offending input with the host's
/// established wording, so no operator-visible text moves when the host
/// delegates to this parser (AC-N6).
///
/// RED (pre-fix): the parser does not exist yet, so this test fails to
/// compile until step 13 adds it — an add-then-fill RED, the same shape
/// `config_bounds_enforcement_tdd.rs` uses for capacity-rejecting builders.
#[test]
fn canonical_region_id_accepts_only_the_canonical_spelling() {
    assert_eq!(parse_canonical_region_id("0"), Ok(0));
    assert_eq!(
        parse_canonical_region_id("18446744073709551615"),
        Ok(u64::MAX),
        "the largest decimal u64 is canonical — the namespace range check is a separate rule"
    );
    for rejected in [
        "",
        "00",
        "007",
        "+7",
        " 7",
        "7 ",
        "-1",
        "0x7",
        "7.0",
        "18446744073709551616",
    ] {
        let error = parse_canonical_region_id(rejected)
            .expect_err("a non-canonical spelling must be rejected");
        assert_eq!(
            error.to_string(),
            format!(
                "expected canonical decimal u64 string with no leading zeros, got '{rejected}'"
            ),
            "the error Display must quote the rejected input {rejected:?} with the host's wording"
        );
    }
}
