//! TASK-109 closure: `#[slicer_module]` must emit real typed
//! `wit_bindgen`-backed export glue for every supported world — not a
//! placeholder `-> i32 { 0 }` shim. Source-level guards sit alongside
//! the end-to-end round-trip witnesses in
//! `crates/slicer-runtime/tests/contract/macro_all_worlds_roundtrip_tdd.rs`.

#![allow(missing_docs)]

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn macro_src() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs");
    fs::read_to_string(path).expect("read slicer-macros src/lib.rs")
}

struct DeliveredWorld {
    stage_id: &'static str,
    glue_kind: &'static str,
    builder: &'static str,
    package: &'static str,
    interface: &'static str,
    world: &'static str,
    component: &'static str,
}

const DELIVERED_WORLDS: &[DeliveredWorld] = &[
    DeliveredWorld {
        stage_id: "PostPass::GCodePostProcess",
        glue_kind: "Postpass",
        builder: "build_postpass_gcode_glue",
        package: "postpass-gcode-postprocess",
        interface: "gcode-postprocess",
        world: "gcode-postprocess-module",
        component: "__SlicerPostpassGcodeComponent",
    },
    DeliveredWorld {
        stage_id: "PostPass::TextPostProcess",
        glue_kind: "Postpass",
        builder: "build_postpass_text_glue",
        package: "postpass-text-postprocess",
        interface: "text-postprocess",
        world: "text-postprocess-module",
        component: "__SlicerPostpassTextComponent",
    },
    DeliveredWorld {
        stage_id: "PostPass::LayerFinalization",
        glue_kind: "Finalization",
        builder: "build_finalization_world_glue",
        package: "finalization-layer-finalization",
        interface: "layer-finalization",
        world: "layer-finalization-module",
        component: "__SlicerFinalizationComponent",
    },
    DeliveredWorld {
        stage_id: "Layer::Perimeters",
        glue_kind: "LayerPerimeters",
        builder: "build_layer_perimeters_glue",
        package: "layer-perimeters",
        interface: "perimeters",
        world: "perimeters-module",
        component: "__SlicerLayerPerimetersComponent",
    },
    DeliveredWorld {
        stage_id: "Layer::PerimetersPostProcess",
        glue_kind: "LayerPerimetersPostprocess",
        builder: "build_layer_perimeters_postprocess_glue",
        package: "layer-perimeters-postprocess",
        interface: "perimeters-postprocess",
        world: "perimeters-postprocess-module",
        component: "__SlicerLayerPerimetersPostprocessComponent",
    },
    DeliveredWorld {
        stage_id: "Layer::Infill",
        glue_kind: "LayerInfill",
        builder: "build_layer_infill_glue",
        package: "layer-infill",
        interface: "infill",
        world: "infill-module",
        component: "__SlicerLayerInfillComponent",
    },
    DeliveredWorld {
        stage_id: "Layer::InfillPostProcess",
        glue_kind: "LayerInfillPostprocess",
        builder: "build_layer_infill_postprocess_glue",
        package: "layer-infill-postprocess",
        interface: "infill-postprocess",
        world: "infill-postprocess-module",
        component: "__SlicerLayerInfillPostprocessComponent",
    },
    DeliveredWorld {
        stage_id: "Layer::Support",
        glue_kind: "LayerSupport",
        builder: "build_layer_support_glue",
        package: "layer-support",
        interface: "support",
        world: "support-module",
        component: "__SlicerLayerSupportComponent",
    },
    DeliveredWorld {
        stage_id: "Layer::SupportPostProcess",
        glue_kind: "LayerSupportPostprocess",
        builder: "build_layer_support_postprocess_glue",
        package: "layer-support-postprocess",
        interface: "support-postprocess",
        world: "support-postprocess-module",
        component: "__SlicerLayerSupportPostprocessComponent",
    },
    DeliveredWorld {
        stage_id: "Layer::PathOptimization",
        glue_kind: "LayerPathOptimization",
        builder: "build_layer_path_optimization_glue",
        package: "layer-path-optimization",
        interface: "path-optimization",
        world: "path-optimization-module",
        component: "__SlicerLayerPathOptimizationComponent",
    },
    DeliveredWorld {
        stage_id: "PrePass::MeshAnalysis",
        glue_kind: "PrepassMeshAnalysis",
        builder: "build_prepass_mesh_analysis_glue",
        package: "prepass-mesh-analysis",
        interface: "mesh-analysis",
        world: "mesh-analysis-module",
        component: "__SlicerPrepassMeshAnalysisComponent",
    },
    DeliveredWorld {
        stage_id: "PrePass::LayerPlanning",
        glue_kind: "PrepassLayerPlanning",
        builder: "build_prepass_layer_planning_glue",
        package: "prepass-layer-planning",
        interface: "layer-planning",
        world: "layer-planning-module",
        component: "__SlicerPrepassLayerPlanningComponent",
    },
    DeliveredWorld {
        stage_id: "PrePass::SeamPlanning",
        glue_kind: "PrepassSeamPlanning",
        builder: "build_prepass_seam_planning_glue",
        package: "prepass-seam-planning",
        interface: "seam-planning",
        world: "seam-planning-module",
        component: "__SlicerPrepassSeamPlanningComponent",
    },
    // Both slice-mutator stages share one package, world and component; the
    // builder picks the SDK method from the detected stage (packet 60, D6).
    DeliveredWorld {
        stage_id: "PrePass::SliceTransform",
        glue_kind: "PrepassSlicePostprocess",
        builder: "build_prepass_slice_postprocess_glue",
        package: "prepass-slice-postprocess",
        interface: "slice-postprocess",
        world: "slice-postprocess-module",
        component: "__SlicerPrepassSlicePostprocessComponent",
    },
    DeliveredWorld {
        stage_id: "PrePass::SlicePostProcess",
        glue_kind: "PrepassSlicePostprocess",
        builder: "build_prepass_slice_postprocess_glue",
        package: "prepass-slice-postprocess",
        interface: "slice-postprocess",
        world: "slice-postprocess-module",
        component: "__SlicerPrepassSlicePostprocessComponent",
    },
    DeliveredWorld {
        stage_id: "PrePass::SupportGeometry",
        glue_kind: "PrepassSupportGeometry",
        builder: "build_prepass_support_geometry_glue",
        package: "prepass-support-geometry",
        interface: "support-geometry",
        world: "support-geometry-module",
        component: "__SlicerPrepassSupportGeometryComponent",
    },
    DeliveredWorld {
        stage_id: "Layer::AnchoredEvents",
        glue_kind: "LayerAnchoredEvents",
        builder: "build_layer_anchored_events_glue",
        package: "layer-anchored-events",
        interface: "anchored-events",
        world: "anchored-events-module",
        component: "__SlicerLayerAnchoredEventsComponent",
    },
];

fn snake_case(value: &str) -> String {
    value.replace('-', "_")
}

/// The text of one top-level item of the macro source: from `header` through the
/// first closing brace in column zero.
fn top_level_fn<'a>(src: &'a str, header: &str) -> &'a str {
    let start = src
        .find(&format!("\n{header}"))
        .unwrap_or_else(|| panic!("missing top-level item: {header}"));
    let rest = &src[start..];
    let end = rest
        .find("\n}")
        .unwrap_or_else(|| panic!("unterminated item: {header}"));
    &rest[..end]
}

/// The extracted native arm selectors and the `__slicer_native_*` adapter
/// templates inside `generate_slicer_module_impl`, excluding all wasm glue.
fn native_adapters(src: &str) -> &str {
    let start = src
        .find("fn native_layer_entry_body")
        .expect("native adapter selection is present");
    let end = src
        .find("let schema_json = format!")
        .expect("native adapter selection is terminated");
    &src[start..end]
}

fn guest_impl<'a>(src: &'a str, world: &DeliveredWorld) -> &'a str {
    let marker = format!(
        "impl exports::slicer::{}::{}::Guest for {}",
        snake_case(world.package),
        snake_case(world.interface),
        world.component
    );
    let start = src
        .find(&marker)
        .unwrap_or_else(|| panic!("missing qualified Guest impl: {marker}"));
    let rest = &src[start..];
    let end_marker = format!("export!({})", world.component);
    let end = rest
        .find(&end_marker)
        .unwrap_or_else(|| panic!("missing export registration: {end_marker}"));
    &rest[..end + end_marker.len()]
}

#[test]
fn delivered_worlds_match_wit_backed_stage_table() {
    let wit_backed: BTreeSet<&str> = slicer_schema::STAGES
        .iter()
        .filter(|stage| !stage.wit_package.is_empty())
        .map(|stage| stage.stage_id)
        .collect();
    assert!(!wit_backed.is_empty(), "no WIT-backed stage in STAGES");
    let delivered: BTreeSet<&str> = DELIVERED_WORLDS
        .iter()
        .map(|world| world.stage_id)
        .collect();
    assert_eq!(
        delivered, wit_backed,
        "DELIVERED_WORLDS (left) must list exactly the WIT-backed STAGES rows (right)"
    );

    for world in DELIVERED_WORLDS {
        let id = world.stage_id;
        let stage = slicer_schema::stage_by_id(id)
            .unwrap_or_else(|| panic!("{id}: no StageSpec in STAGES"));
        assert_eq!(world.package, stage.wit_dir, "{id}: package");
        assert_eq!(world.interface, stage.wit_interface, "{id}: interface");
        assert_eq!(world.world, stage.wit_world, "{id}: world");
    }
}

// KEEP-review (macros): a stage mapped to the wrong `StageGlueKind` in `resolve_stage_glue`, or a tier-trait fallback reintroduced
#[test]
fn macro_has_stage_dispatch_for_all_delivered_worlds() {
    let src = macro_src();
    assert!(
        src.contains("enum StageGlueKind"),
        "stage dispatch type is present"
    );
    let resolver = src
        .split("fn resolve_stage_glue")
        .nth(1)
        .and_then(|tail| tail.split("/// The statement every macro-generated").next())
        .expect("resolve_stage_glue body is present");

    for world in DELIVERED_WORLDS {
        let matching_line = resolver
            .lines()
            .find(|line| line.contains(world.stage_id))
            .unwrap_or_else(|| panic!("missing stage dispatch for {}", world.stage_id));
        assert!(
            matching_line.contains(&format!("StageGlueKind::{}", world.glue_kind)),
            "{} must dispatch to StageGlueKind::{}",
            world.stage_id,
            world.glue_kind
        );
    }
    assert!(!resolver.contains("Some(\"LayerModule\")"));
    assert!(!resolver.contains("Some(\"PrepassModule\")"));
}

// KEEP-review (macros): a per-stage builder deleted, or retired tier-world glue (`build_layer_world_glue`, `build_prepass_world_glue`) reintroduced (migration-absence guard)
#[test]
fn macro_emits_world_builder_for_each_supported_world() {
    let src = macro_src();
    for world in DELIVERED_WORLDS {
        assert!(
            src.contains(&format!("fn {}(", world.builder)),
            "missing per-stage glue builder: {}",
            world.builder
        );
    }
    assert!(!src.contains("fn build_layer_world_glue("));
    assert!(!src.contains("fn build_prepass_world_glue("));
    assert!(!src.contains("StageGlueKind::Layer)"));
    assert!(!src.contains("StageGlueKind::Prepass)"));
    let active_glue = src
        .split("let world_glue: TokenStream2 = match real_glue_world")
        .nth(1)
        .and_then(|tail| tail.split("let wasm_export_shims").next())
        .expect("active stage glue selection is present");
    // `retired_layer_glue` / `retired_prepass_glue` were 1,847 lines of
    // `#[cfg(any())]` code that never compiled and could not be re-enabled
    // (one `include_str!`d a deleted .wit, the other named an undefined
    // const). Deleted in packet 164; git holds the history.
    for retired in [
        "build_layer_world_glue",
        "build_prepass_world_glue",
        "world_layer",
        "world_prepass",
    ] {
        assert!(
            !active_glue.contains(retired),
            "active glue selection must not generate retired tier-world glue: {retired}"
        );
    }
}

// KEEP-review (macros): a world loading a non-canonical WIT path or an unqualified `Guest` path
#[test]
fn macro_emits_wit_bindgen_generate_for_all_world_names() {
    let src = macro_src();
    assert!(src.contains("::wit_bindgen::generate!"));
    for world in DELIVERED_WORLDS {
        let package_path = format!("../../slicer-schema/wit/deps/{0}/{0}.wit", world.package);
        let qualified_guest = format!(
            "exports::slicer::{}::{}::Guest",
            snake_case(world.package),
            snake_case(world.interface)
        );
        assert!(
            src.contains(&format!("\"{}\"", world.world)),
            "macro must target world {}",
            world.world
        );
        assert!(
            src.contains(&package_path),
            "macro must load package {}",
            package_path
        );
        assert!(
            src.contains(&qualified_guest),
            "macro must use qualified package/interface {}",
            qualified_guest
        );
    }
}

// KEEP-review (macros): a missing `export!`, or a second `fn run(` in a `Guest` impl
#[test]
fn macro_emits_export_registration_for_every_world_component() {
    let src = macro_src();
    for world in DELIVERED_WORLDS {
        let body = guest_impl(&src, world);
        assert!(
            src.contains(&format!("export!({})", world.component)),
            "macro must register {} via export!",
            world.component
        );
        assert_eq!(
            body.matches("fn run(").count(),
            1,
            "{} must expose exactly one run export",
            world.component
        );
    }
}

// Each delegation is emitted twice, by the native adapter and by the stage's wasm
// glue, so each leg is searched on its own; a whole-file match cannot see one lost.
#[test]
fn macro_routes_supported_stages_into_trait_methods() {
    let src = macro_src();
    let native = native_adapters(&src);
    let mut checked = 0usize;
    for stage in slicer_schema::STAGES
        .iter()
        .filter(|stage| !stage.wit_package.is_empty())
    {
        // Each stage lists every trait method whose presence satisfies delegation.
        //
        // `PrePass::SupportGeometry` accepts two spellings. The glue calls
        // `PrepassModule::run_support_geometry_with_analysis`, which is a *trait*
        // method on `PrepassModule` whose SDK default impl (see
        // `run_support_geometry_with_analysis` in `crates/slicer-sdk/src/traits.rs`)
        // forwards to `run_support_geometry`. Delegation still lands on the trait —
        // one hop later — so accepting either spelling is not a weakened assertion;
        // requiring the bare name would demand the glue skip the analysis argument.
        // Every other stage must match its method directly.
        let mut accepted = vec![stage.method];
        if stage.stage_id == "PrePass::SupportGeometry" {
            accepted.push("run_support_geometry_with_analysis");
        }
        let world = DELIVERED_WORLDS
            .iter()
            .find(|world| world.stage_id == stage.stage_id)
            .unwrap_or_else(|| panic!("{}: no delivered world", stage.stage_id));
        let wasm = top_level_fn(&src, &format!("fn {}(", world.builder));
        for (leg, body) in [("wasm glue", wasm), ("native adapter", native)] {
            assert!(
                accepted.iter().any(|method| body.contains(&format!(
                    "<#self_ty as ::slicer_sdk::traits::{}>::{method}(",
                    stage.trait_name
                ))),
                "{}: {leg} must delegate to {}::{} (accepted spellings: {accepted:?})",
                stage.stage_id,
                stage.trait_name,
                stage.method
            );
        }
        checked += 1;
    }
    assert!(checked > 0, "no WIT-backed stage in STAGES");
}

// KEEP-review (macros): the `real_glue_world.is_some()` placeholder gate removed
#[test]
fn macro_no_longer_emits_placeholder_shim_for_supported_worlds() {
    let src = macro_src();
    // The placeholder-skip predicate is `real_glue_world.is_some()`;
    // worlds without real glue are the only ones that still emit shims.
    assert!(
        src.contains("real_glue_world.is_some()"),
        "macro must gate the placeholder shim path behind the real-glue detector"
    );
}

// KEEP-review (macros): the degenerate per-point triangle mapping reintroduced (migration-absence guard)
#[test]
fn macro_groups_flat_paint_stroke_vertices_into_triangle_triplets() {
    let src = macro_src();
    assert!(
        src.contains("chunks_exact(3)"),
        "paint stroke bridge must regroup the flat WIT point stream into triangle triplets"
    );
    assert!(
        !src.contains(".map(|point| [[point.x, point.y, point.z]; 3])"),
        "paint stroke bridge must not duplicate each point into a degenerate triangle"
    );
}

// KEEP-review (macros): the finalization `Guest` impl not routing to `run_finalization`
#[test]
fn macro_finalization_covers_run_finalization() {
    let src = macro_src();
    let finalization = DELIVERED_WORLDS
        .iter()
        .find(|world| world.stage_id == "PostPass::LayerFinalization")
        .expect("finalization world is in the delivered-world table");
    let body = guest_impl(&src, finalization);
    assert!(body.contains(">::run_finalization("));
    assert_eq!(body.matches("fn run(").count(), 1);
}

// KEEP-review (macros): per-world copies of `__slicer_adapt_config` replacing the shared preamble
// test-quality: source guard — protects `emit_world_preamble` as the single owner of the WIT-to-IR config adapter
#[test]
fn macro_config_adapter_is_shared_across_worlds() {
    let src = macro_src();
    let preamble = top_level_fn(&src, "fn emit_world_preamble(");
    // A per-world copy under any name still has to match the WIT config variant
    // and build an IR view, so each of these must stay unique. The definition
    // marker carries its argument list so it matches the hydrating adapter only:
    // `fn __slicer_adapt_config_flat(` is a distinct helper and is asserted on
    // its own below.
    for marker in [
        "fn __slicer_adapt_config(",
        "__SlicerWitConfigValue::BoolVal(",
        "::slicer_ir::ConfigView::from_map(",
    ] {
        assert_eq!(
            src.matches(marker).count(),
            1,
            "`{marker}` must appear once, not once per world"
        );
        assert!(
            preamble.contains(marker),
            "`{marker}` must belong to emit_world_preamble"
        );
    }
    // The hydrating adapter delegates the flat single-view adaptation to exactly
    // one helper, so a per-world copy of the helper is caught the same way.
    let flat = "fn __slicer_adapt_config_flat(";
    assert_eq!(
        src.matches(flat).count(),
        1,
        "`{flat}` must appear once, not once per world"
    );
    assert!(
        preamble.contains(flat),
        "`{flat}` must belong to emit_world_preamble"
    );
}

// ── Guest-to-host `PaintValue` guards ───────────────────────────────────
//
// `PaintValue::Custom` on a guest output is a fatal error; the rule lives in
// `slicer_sdk::paint_wire`. The behavioural witness, on both legs, is
// `crates/slicer-wasm-host/tests/contract/custom_paint_guest_output_fatal_tdd.rs`.
// These guards cover what it cannot: every call site at once, including the
// specialist support query (its keys come from host views, which never carry
// `Custom`).

/// What follows the parenthesised group that opens at `open`.
fn after_parens(src: &str, open: usize) -> &str {
    let mut depth = 0usize;
    for (offset, ch) in src[open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return &src[open + offset + 1..];
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced parentheses after byte {open}");
}

/// The brace-delimited block that opens `src`, whitespace removed.
fn compact_block(src: &str) -> String {
    let src = src.trim_start();
    assert!(src.starts_with('{'), "expected a block, found `{src:.20}`");
    let mut depth = 0usize;
    for (offset, ch) in src.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return src[..=offset].split_whitespace().collect();
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced braces in `{src:.40}`");
}

/// `(text before, text after the argument list)` for every call of `name`,
/// skipping its definition.
fn calls<'a>(src: &'a str, name: &str) -> Vec<(&'a str, &'a str)> {
    let needle = format!("{name}(");
    src.match_indices(&needle)
        .map(|(at, _)| (&src[..at], after_parens(src, at + name.len())))
        .filter(|(before, _)| !before.ends_with("fn "))
        .collect()
}

// test-quality: source guard — the glue is wasm32-only; protects the single-owner rule of `slicer_sdk::paint_wire`
#[test]
fn macro_has_no_local_ir_paint_value_to_wit_mapping() {
    let src = macro_src();
    // An `::slicer_ir::PaintValue::X(..) =>` arm is an IR-to-wire match; the
    // opposite direction names the IR variant after the `=>`.
    let local_arms: Vec<&str> = ["Flag", "Scalar", "ToolIndex", "Custom"]
        .iter()
        .flat_map(|variant| {
            let name = format!("::slicer_ir::PaintValue::{variant}");
            calls(&src, &name)
                .into_iter()
                .filter(|(_, after)| after.trim_start().starts_with("=>"))
                .map(move |_| *variant)
        })
        .collect();
    assert_eq!(
        local_arms,
        Vec::<&str>::new(),
        "convert through slicer_sdk::paint_wire, not a local match"
    );
}

// test-quality: source guard — the glue is wasm32-only; protects error propagation at every IR-to-WIT paint conversion
#[test]
fn macro_propagates_every_paint_conversion_error() {
    let src = macro_src();
    for name in [
        "__slicer_ir_variant_chain_to_wit",
        "__slicer_ir_wallloop_to_wit",
        "__slicer_support_plan_from_view",
        "::slicer_sdk::paint_wire::wire_variant_chain",
        "::slicer_sdk::paint_wire::wire_wall_feature_flags_custom",
    ] {
        let calls = calls(&src, name);
        assert!(!calls.is_empty(), "{name} is no longer called");
        for (before, after) in calls {
            if after.starts_with('?') {
                continue;
            }
            assert!(
                before.ends_with("match "),
                "{name} must be `?`-ed or matched; found `{name}(..){}`",
                after.chars().take(20).collect::<String>()
            );
            // A match must hand the error to the host; no other arm may absorb it.
            assert_eq!(
                compact_block(after),
                "{Ok(chain)=>chain,Err(e)=>returnErr(__slicer_error_out(e)),}",
                "a match on {name} must return its error to the host"
            );
        }
    }

    // `__slicer_adapt_paint_layer` is fallible only in the form that takes the
    // support queries; the one-argument form returns a plain view.
    let name = "__slicer_adapt_paint_layer";
    let fallible: Vec<_> = calls(&src, name)
        .into_iter()
        .filter(|(before, after)| {
            src[before.len()..src.len() - after.len()].contains("support_queries")
        })
        .collect();
    assert!(
        !fallible.is_empty(),
        "{name} no longer takes support queries"
    );
    for (before, after) in fallible {
        if after.starts_with('?') {
            continue;
        }
        assert!(
            before.ends_with("match "),
            "{name} must be `?`-ed or matched"
        );
        assert_eq!(
            compact_block(after),
            "{Ok(view)=>view,Err(e)=>returnErr(__slicer_error_out(e)),}",
            "a match on {name} must return its error to the host"
        );
    }
}

// test-quality: source guard — the glue is wasm32-only; protects the drain-to-`module-error` path of the layer worlds that drain
#[test]
fn macro_returns_every_layer_drain_error_to_the_host() {
    let src = macro_src();
    for name in [
        "__slicer_drain_perimeter",
        "__slicer_drain_infill",
        "__slicer_drain_support",
    ] {
        let calls = calls(&src, name);
        assert!(!calls.is_empty(), "{name} is no longer called");
        for (before, after) in calls {
            let body: String = after.split_whitespace().take(5).collect();
            assert!(
                before.ends_with("if let Err(e) = ")
                    && body.starts_with("{returnErr(__slicer_error_out(e));}"),
                "{name} must return its error to the host; found `{body}`"
            );
        }
    }
}

// test-quality: source guard — the native adapter templates are cfg(not(test)); protects native/WASM agreement for every output builder
#[test]
fn macro_native_adapters_check_every_paint_bearing_output() {
    let src = macro_src();
    let adapters = native_adapters(&src);
    for (builder, check) in [
        ("InfillOutputBuilder", "check_infill_output"),
        ("PerimeterOutputBuilder", "check_perimeter_output"),
        ("SupportOutputBuilder", "check_support_output"),
        ("SeamPlanningOutput", "check_seam_planning_output"),
        ("SupportGeometryOutput", "check_support_geometry_output"),
        (
            "SlicePostProcessOutput",
            "check_prepass_slice_postprocess_output",
        ),
    ] {
        let constructor = format!("{builder}::new();");
        let arms: Vec<&str> = adapters
            .match_indices(&constructor)
            .map(|(at, _)| {
                let arm = &adapters[at..];
                &arm[..arm.find("Ok(::slicer_sdk::native::").expect("arm returns")]
            })
            .collect();
        assert!(!arms.is_empty(), "no native adapter builds {builder}");
        let call = format!("::slicer_sdk::paint_wire::{check}(&output)?;");
        for arm in arms {
            assert!(
                arm.contains(&call),
                "native adapter building {builder} must call `{call}`"
            );
        }
    }
}

// test-quality: source guard — the glue is wasm32-only; protects the single region-id rule across all six layer-world parse sites
/// AC-11 (packet 09, step 13): the guest glue no longer aliases a malformed
/// region id to region 0, at all six of its region-id parse sites.
///
/// A source guard is the correct form here because the glue is emitted inside
/// `#[cfg(target_arch = "wasm32")] mod __slicer_<stage>_world_export`, which a
/// host test cannot compile or reach — this file exists precisely to witness
/// the wasm32-only glue from the host side. The waiver above is required:
/// `docs/22_test_quality.md` §2.5 names the source-grep assertion as a
/// false-green pattern whose legitimate use must be waived by name, and §5's
/// `cargo xtask check-test-quality` fails an unwaived finding. The guard also
/// fits §2.5's legitimate form (a): it pins the absence of the retired
/// `parse().unwrap_or(0)` spelling until the wasm32 glue has a behavioural
/// witness, which is what `closure_api_is_fully_removed` is cited for.
///
/// RED (pre-fix, recorded in target/test-output.step13-red.log): the six
/// `parse().unwrap_or(..)` falls are live, `__slicer_parse_region_id` is
/// emitted only inside `build_finalization_world_glue`, and none of the four
/// containing items routes through it.
#[test]
fn region_id_parse_has_no_zero_alias() {
    let src = macro_src();

    // (a) No region-id parse falls back anywhere in the file. The six live
    // sites were every `.parse()` there was, so a survivor of any spelling
    // fails here.
    for retired in [
        "parse().unwrap_or(0)",
        "parse().unwrap_or(*region_id)",
        ".parse()",
    ] {
        assert!(
            !src.contains(retired),
            "the retired region-id fallback `{retired}` must not survive in the glue"
        );
    }

    // (b) `__slicer_parse_region_id` is emitted in the shared layer
    // stage-helper stream as well as in the finalization world glue, and
    // each copy's body delegates to the one canonical parser owned by
    // slicer-ir.
    for (item, header) in [
        ("layer stage-helper stream", "fn layer_stage_helpers("),
        (
            "finalization world glue",
            "fn build_finalization_world_glue(",
        ),
    ] {
        let text = top_level_fn(&src, header);
        assert!(
            text.contains("fn __slicer_parse_region_id"),
            "{item} must emit `__slicer_parse_region_id`"
        );
        assert!(
            !calls(text, "::slicer_ir::parse_canonical_region_id").is_empty(),
            "{item}'s `__slicer_parse_region_id` body must delegate to \
             `slicer_ir::parse_canonical_region_id`"
        );
    }

    // (c) Each of the six containing items routes through the helper, counted
    // with the file's existing `calls` helper over `top_level_fn` extracts:
    // a deleted call fails here, a seventh fallback fails on (a).
    for (header, expected) in [
        ("fn layer_light_helpers(", 2usize),
        ("fn layer_glue_helpers(", 2usize),
        ("fn layer_stage_helpers(", 1usize),
        ("fn build_layer_infill_postprocess_glue(", 1usize),
    ] {
        let text = top_level_fn(&src, header);
        let routed = calls(text, "__slicer_parse_region_id").len();
        assert_eq!(
            routed, expected,
            "{header} must route exactly {expected} region-id parse site(s) through \
             `__slicer_parse_region_id`, found {routed}"
        );
    }

    // The two `__slicer_adapt_*_regions` helpers are fallible: a malformed id
    // propagates as a `ModuleError` instead of aliasing to region 0.
    for (header, definition) in [
        ("fn layer_light_helpers(", "fn __slicer_adapt_slice_regions"),
        (
            "fn layer_glue_helpers(",
            "fn __slicer_adapt_perimeter_regions",
        ),
    ] {
        let text = top_level_fn(&src, header);
        let start = text
            .find(definition)
            .unwrap_or_else(|| panic!("missing {definition} in {header}"));
        let signature = &text[start..start + 400];
        assert!(
            signature.contains("::std::result::Result<")
                && signature.contains("::slicer_sdk::error::ModuleError"),
            "{definition} must return `Result<Vec<_>, ModuleError>` so a malformed \
             region id is fatal, not aliased"
        );
    }
}

// test-quality: source guard — the glue is wasm32-only; protects the registry-owner rule for WIT→IR paint-semantic conversion (packet 14 AC-N6)
#[test]
fn macro_generated_paint_semantic_converters_reject_a_builtin_key() {
    let src = macro_src();
    let constructions = calls(&src, "::slicer_ir::PaintSemantic::Custom");
    assert!(
        constructions.is_empty(),
        "no generated converter may construct ::slicer_ir::PaintSemantic::Custom( directly; found {} occurrence(s)",
        constructions.len()
    );
    let custom_calls = calls(&src, "::slicer_ir::PaintSemantic::custom");
    assert_eq!(
        custom_calls.len(),
        3,
        "exactly the three generated WIT→IR converters must route Custom through ::slicer_ir::PaintSemantic::custom(; found {} occurrence(s)",
        custom_calls.len()
    );
}

// test-quality: source guard — proc-macro output is wasm32-only; protects the exhaustive role emitters and every frozen helper name
#[test]
fn macro_role_tables_have_no_outer_wall_fallback() {
    let src = macro_src();
    let fallbacks: Vec<_> = src
        .lines()
        .filter(|line| line.contains("_ =>") && line.contains("OuterWall"))
        .collect();
    assert!(
        fallbacks.is_empty(),
        "role conversion wildcard fallbacks survive: {fallbacks:?}"
    );
    assert_eq!(
        src.matches("::OuterWall =>").count(),
        2,
        "only the two shared emitter arms may remain"
    );

    for name in [
        "__slicer_wit_role_to_sdk",
        "__slicer_sdk_role_to_wit",
        "__slicer_role_wit_to_ir",
        "__slicer_role_ir_to_wit",
        "__slicer_wit_role_to_ir",
        "__slicer_ir_role_to_wit",
        "__slicer_ir_anchored_role_to_wit",
    ] {
        assert!(
            src.contains(&format!("format_ident!(\"{name}\")")),
            "{name} is not registered with a shared role emitter"
        );
    }
    let stage_helpers = top_level_fn(&src, "fn layer_stage_helpers(");
    let path_optimization = stage_helpers
        .split("\"layer_path_optimization\" =>")
        .nth(1)
        .expect("path-optimization stage arm exists");
    assert!(
        path_optimization.contains("#ir_role_and_path_helpers"),
        "path optimization must interpolate the shared IR-role/path helpers"
    );
}
