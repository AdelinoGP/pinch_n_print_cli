//! Proc-macros for the Pinch 'n Print SDK.
//!
//! This crate provides:
//! - `#[slicer_module]` — promotes `impl LayerModule for T` / `impl PrepassModule for T`
//!   / `impl FinalizationModule for T` / `impl PostpassModule for T` into a
//!   binding-schema surface that matches the documented WIT worlds under
//!   `wit/deps/<pkg>/<pkg>.wit` (docs/03, docs/05).
//! - `#[module_test]` — test wrapper with mock host setup.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::{parse_macro_input, ItemFn, ItemImpl, ReturnType};

// Stage/world/export table is centralised in `slicer-schema` so
// `#[slicer_module]` and `slicer-cli::cmd_new` stay in lock-step and
// drift between the macro-emitted binding and generated manifests is
// structurally impossible (docs/03, docs/05).
use slicer_schema::{StageSpec, STAGES};

/// The composed preparation world name for an ordinary Layer world.
fn prepared_world_name(ordinary_world: &str) -> String {
    format!("prepared-{ordinary_world}")
}

/// Whether a world name is a composed prepared world.
fn is_prepared_world(world_name: &str) -> bool {
    world_name.starts_with("prepared-")
}

/// The `#[slicer_module]` attribute macro.
///
/// Applied to an `impl <Module>Trait for T` block, this macro:
/// 1. Detects which documented stage method (if any) is implemented.
/// 2. Rejects impl blocks that declare more than one stage method.
/// 3. Rejects impl blocks whose detected stage does not belong to the
///    world implied by the implemented SDK trait (e.g. `run_infill`
///    inside `impl PrepassModule for T`).
/// 4. Emits a read-only binding-schema inherent impl (world id, trait
///    name, WIT export names list, stage kebab name, type name, …)
///    plus the legacy marker helpers the existing host/tooling reads.
/// 5. Generates a compile-time `const SLICER_MODULE_SCHEMA` struct
///    describing the full WIT export surface for this module, plus a
///    thin dispatcher `__slicer_wit_run(...)` that delegates through
///    the implemented trait.
///
/// `#[slicer_module(preparation)]` additionally composes a Layer stage with
/// the private preparation capability. The type must separately implement
/// `slicer_sdk::preparation::LayerPreparation`; ordinary construction and
/// stage metadata are unchanged. No other attribute argument is accepted.
#[proc_macro_attribute]
pub fn slicer_module(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand_slicer_module(attr.into(), item.into()).into()
}

/// `#[slicer_module]` expansion over `proc_macro2` tokens, so its rejections
/// and per-stage glue selection are unit-testable.
fn expand_slicer_module(attr: TokenStream2, item: TokenStream2) -> TokenStream2 {
    let preparation = if attr.is_empty() {
        false
    } else {
        match syn::parse2::<syn::Ident>(attr.clone()) {
            Ok(ident) if ident == "preparation" => true,
            _ => {
                return syn::Error::new_spanned(
                    attr,
                    "slicer_module: the only accepted argument is `preparation`",
                )
                .to_compile_error();
            }
        }
    };
    let input = match syn::parse2::<ItemImpl>(item) {
        Ok(input) => input,
        Err(error) => return error.to_compile_error(),
    };
    let self_ty = input.self_ty.clone();

    let detected_stages = detect_stage_methods(&input);

    if detected_stages.len() > 1 {
        let names: Vec<&str> = detected_stages.iter().map(|s| s.method).collect();
        let msg = format!(
            "slicer_module: impl block contains multiple stage methods: {}. \
             A module must implement exactly one stage function.",
            names.join(", ")
        );
        return syn::Error::new_spanned(&input.self_ty, msg).to_compile_error();
    }

    // Capture the SDK trait path from `impl <Trait> for <Type>` if present.
    let trait_ident = input
        .trait_
        .as_ref()
        .and_then(|(_, path, _)| path.segments.last().map(|s| s.ident.to_string()));

    // Cross-world guardrail: if we detected a stage method AND the impl
    // declares a known SDK trait, they must agree on the WIT world.
    if let (Some(stage), Some(trait_name)) = (detected_stages.first(), trait_ident.as_deref()) {
        if is_known_trait(trait_name) && stage.trait_name != trait_name {
            let msg = format!(
                "slicer_module: stage method `{method}` belongs to world `{stage_world}` \
                 (expected trait `{expected_trait}`) but the impl declares trait `{got}` \
                 (world `{got_world}`).",
                method = stage.method,
                stage_world = stage.tier_id,
                expected_trait = stage.trait_name,
                got = trait_name,
                got_world = tier_for_trait(trait_name).unwrap_or("<unknown>"),
            );
            return syn::Error::new_spanned(&input.self_ty, msg).to_compile_error();
        }
    }

    if preparation
        && (trait_ident.as_deref() != Some("LayerModule")
            || !detected_stages
                .first()
                .is_some_and(|stage| stage.trait_name == "LayerModule"))
    {
        return syn::Error::new_spanned(
            &input.self_ty,
            "slicer_module(preparation): requires a LayerModule impl with exactly one Layer stage method",
        )
        .to_compile_error();
    }

    generate_slicer_module_impl(
        &input,
        &self_ty,
        &detected_stages,
        trait_ident.as_deref(),
        preparation,
    )
}

/// Returns true when the SDK trait name is one the macro knows about.
fn is_known_trait(name: &str) -> bool {
    matches!(
        name,
        "LayerModule" | "PrepassModule" | "FinalizationModule" | "PostpassModule"
    )
}

/// Map SDK trait name → WIT world name.
///
/// Delegates to `slicer-schema`, which owns the world names. This used to
/// be a hand-copied duplicate of that table; the copies drifted apart on
/// every edit and had to be re-synced by hand.
fn tier_for_trait(trait_name: &str) -> Option<&'static str> {
    slicer_schema::tier_for_trait(trait_name)
}

/// Detect which `run_*` stage methods are present in the impl block.
fn detect_stage_methods(input: &ItemImpl) -> Vec<&'static StageSpec> {
    let mut found = Vec::new();
    for item in &input.items {
        if let syn::ImplItem::Fn(method) = item {
            let name = method.sig.ident.to_string();
            for spec in STAGES {
                if name == spec.method {
                    found.push(spec);
                }
            }
        }
    }
    found
}

fn native_layer_entry_body(self_ty: &syn::Type, stage_method: &str) -> Option<TokenStream2> {
    let body = match stage_method {
        "run_infill" => quote! {
            let module = <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&req.config)?;
            let paint = req.paint.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native layer request is missing paint".to_string()))?;
            let mut output = ::slicer_sdk::builders::InfillOutputBuilder::new();
            let result = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_infill(
                &module, req.layer_index, &req.regions, paint, &mut output, &req.config,
            );
            ::slicer_sdk::paint_wire::check_infill_output(&output)?;
            result?;
            Ok(::slicer_sdk::native::NativeLayerResponse {
                  infill: Some(output), perimeters: None, support: None, path_optimization: None, anchored_events: None,
            })
        },
        "run_perimeters" => quote! {
            let module = <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&req.config)?;
            let paint = req.paint.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native layer request is missing paint".to_string()))?;
            let mut output = ::slicer_sdk::builders::PerimeterOutputBuilder::new();
            let result = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_perimeters(
                &module, req.layer_index, &req.regions, paint, &mut output, &req.config,
            );
            ::slicer_sdk::paint_wire::check_perimeter_output(&output)?;
            result?;
            Ok(::slicer_sdk::native::NativeLayerResponse {
                  infill: None, perimeters: Some(output), support: None, path_optimization: None, anchored_events: None,
            })
        },
        "run_wall_postprocess" => quote! {
            let module = <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&req.config)?;
            let regions = req.perimeter_regions.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native layer request is missing perimeter regions".to_string()))?;
            let mut output = ::slicer_sdk::builders::PerimeterOutputBuilder::new();
            let result = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_wall_postprocess(
                &module, req.layer_index, regions, &mut output, &req.config,
            );
            ::slicer_sdk::paint_wire::check_perimeter_output(&output)?;
            result?;
            Ok(::slicer_sdk::native::NativeLayerResponse {
                  infill: None, perimeters: Some(output), support: None, path_optimization: None, anchored_events: None,
            })
        },
        "run_infill_postprocess" => quote! {
            let module = <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&req.config)?;
            let regions = req.perimeter_regions.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native layer request is missing perimeter regions".to_string()))?;
            let prior = req.prior_infill.as_deref().unwrap_or(&[]);
            let mut output = ::slicer_sdk::builders::InfillOutputBuilder::new();
            let result = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_infill_postprocess(
                &module, req.layer_index, regions, prior, &mut output, &req.config,
            );
            ::slicer_sdk::paint_wire::check_infill_output(&output)?;
            result?;
            Ok(::slicer_sdk::native::NativeLayerResponse {
                  infill: Some(output), perimeters: None, support: None, path_optimization: None, anchored_events: None,
            })
        },
        "run_support" => quote! {
            let module = <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&req.config)?;
            let paint = req.paint.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native layer request is missing paint".to_string()))?;
            let mut output = ::slicer_sdk::builders::SupportOutputBuilder::new();
            let mut collection = ::slicer_sdk::layer_collection_builder::LayerCollectionBuilder::new();
            <#self_ty as ::slicer_sdk::traits::LayerModule>::run_support(
                &module, req.layer_index, &req.regions, paint, &mut output, &mut collection, &req.config,
            )?;
            ::slicer_sdk::paint_wire::check_support_output(&output)?;
            Ok(::slicer_sdk::native::NativeLayerResponse {
                  infill: None, perimeters: None, support: Some(::slicer_sdk::native::NativeSupportOutput { output, collection }), path_optimization: None, anchored_events: None,
            })
        },
        "run_support_postprocess" => quote! {
            let module = <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&req.config)?;
            let prior_support = req.prior_support.as_deref().unwrap_or(&[]);
            let support_queries = match req.paint.as_ref().and_then(|paint| paint.support_plan().cloned()) {
                Some(plan) => ::slicer_sdk::views::SupportPlanView::new(req.layer_index)
                    .with_support_plan(plan),
                None => ::slicer_sdk::views::SupportPlanView::new(req.layer_index),
            };
            let mut output = ::slicer_sdk::builders::SupportOutputBuilder::new();
            let result = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_support_postprocess(
                &module, req.layer_index, &req.regions, prior_support, &support_queries, &mut output, &req.config,
            );
            ::slicer_sdk::paint_wire::check_support_output(&output)?;
            result?;
            Ok(::slicer_sdk::native::NativeLayerResponse {
                  infill: None, perimeters: None, support: Some(::slicer_sdk::native::NativeSupportOutput { output, collection: ::slicer_sdk::layer_collection_builder::LayerCollectionBuilder::new() }), path_optimization: None, anchored_events: None,
            })
        },
        "run_path_optimization" => quote! {
            let module = <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&req.config)?;
            let regions = req.perimeter_regions.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native layer request is missing perimeter regions".to_string()))?;
            let mut output = ::slicer_sdk::postpass_builders::GcodeOutputBuilder::new();
            let mut collection = ::slicer_sdk::layer_collection_builder::LayerCollectionBuilder::new();
            // Ticket 47: the native request carries the same staged
            // ordered-entities snapshot the WASM leg's
            // `get-ordered-entities` returns, so `get_ordered_entities`
            // observes identical content on both transports.
            collection.set_ordered_entities(req.ordered_entities.clone());
            <#self_ty as ::slicer_sdk::traits::LayerModule>::run_path_optimization(
                &module, req.layer_index, regions, &mut output, &mut collection, &req.config,
            )?;
            Ok(::slicer_sdk::native::NativeLayerResponse {
                 infill: None, perimeters: None, support: None,
                 path_optimization: Some(::slicer_sdk::native::NativePathOptimizationOutput { output, collection }),
                 anchored_events: None,
            })
        },
        "run_anchored_events" => quote! {
            let module = <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&req.config)?;
            let regions = &req.regions;
            let mut collection = ::slicer_sdk::layer_collection_builder::LayerCollectionBuilder::new();
            // Ticket 47: same snapshot the WASM leg's builder carries.
            collection.set_ordered_entities(req.ordered_entities.clone());
            <#self_ty as ::slicer_sdk::traits::LayerModule>::run_anchored_events(
                &module, req.layer_index, regions, &mut collection, &req.config,
            )?;
            Ok(::slicer_sdk::native::NativeLayerResponse {
                 infill: None, perimeters: None, support: None,
                 path_optimization: None, anchored_events: Some(collection),
            })
        },
        _ => return None,
    };
    Some(body)
}

fn native_prepass_entry_body(self_ty: &syn::Type, stage_method: &str) -> Option<TokenStream2> {
    let body = match stage_method {
        "run_mesh_analysis" => quote! {
            let objects = req.object_ids.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing object ids".to_string()))?;
            let module = <#self_ty as ::slicer_sdk::traits::PrepassModule>::from_config(&req.config)?;
            let mut output = ::slicer_sdk::prepass_builders::MeshAnalysisOutput::new();
            <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_mesh_analysis(&module, objects, &mut output, &req.config)?;
            Ok(::slicer_sdk::native::NativePrepassResponse { mesh_analysis: Some(output), layer_plan: None, paint_segmentation: None, seam_planning: None, slice_postprocess: None, support_geometry: None })
        },
        "run_layer_planning" => quote! {
            let object_ids = req.object_ids.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing object ids".to_string()))?;
            let objects = _layer_planning_objects.ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing layer-planning object configs".to_string()))?;
            if object_ids.len() != objects.len()
                || object_ids.iter().zip(objects).any(|(object_id, object)| object_id != &object.object_id)
            {
                return Err(::slicer_sdk::error::ModuleError::fatal(1, "native prepass object ids do not match layer-planning object configs".to_string()));
            }
            let module = <#self_ty as ::slicer_sdk::traits::PrepassModule>::from_config(&req.config)?;
            let mut output = ::slicer_sdk::prepass_builders::LayerPlanOutput::new();
            <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_layer_planning(&module, objects, &mut output, &req.config)?;
            Ok(::slicer_sdk::native::NativePrepassResponse { mesh_analysis: None, layer_plan: Some(output), paint_segmentation: None, seam_planning: None, slice_postprocess: None, support_geometry: None })
        },
        "run_seam_planning" => quote! {
            let objects = req.mesh_objects.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing mesh objects".to_string()))?;
            let layer_plan = req.layer_plan.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing layer plan".to_string()))?;
            let regions = req.seam_regions.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing seam regions".to_string()))?;
            let module = <#self_ty as ::slicer_sdk::traits::PrepassModule>::from_config(&req.config)?;
            let mut output = ::slicer_sdk::prepass_builders::SeamPlanningOutput::new();
            let result = <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_seam_planning(&module, objects, layer_plan, &mut output, &req.config, regions);
            ::slicer_sdk::paint_wire::check_seam_planning_output(&output)?;
            result?;
            Ok(::slicer_sdk::native::NativePrepassResponse { mesh_analysis: None, layer_plan: None, paint_segmentation: None, seam_planning: Some(output), slice_postprocess: None, support_geometry: None })
        },
        // `PrePass::SliceTransform` and `PrePass::SlicePostProcess` share
        // one WIT world and one response field; only the method differs.
        "run_slice_transform" => quote! {
            let objects = req.mesh_objects.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing mesh objects".to_string()))?;
            let layer_plan = req.layer_plan.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing layer plan".to_string()))?;
            let regions = req.slice_regions.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing slice regions".to_string()))?;
            let module = <#self_ty as ::slicer_sdk::traits::PrepassModule>::from_config(&req.config)?;
            let mut output = ::slicer_sdk::prepass_builders::SlicePostProcessOutput::new();
            let result = <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_slice_transform(&module, objects, layer_plan, &mut output, &req.config, regions);
            ::slicer_sdk::paint_wire::check_prepass_slice_postprocess_output(&output)?;
            result?;
            Ok(::slicer_sdk::native::NativePrepassResponse { mesh_analysis: None, layer_plan: None, paint_segmentation: None, seam_planning: None, slice_postprocess: Some(output), support_geometry: None })
        },
        "run_prepass_slice_postprocess" => quote! {
            let objects = req.mesh_objects.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing mesh objects".to_string()))?;
            let layer_plan = req.layer_plan.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing layer plan".to_string()))?;
            let regions = req.slice_regions.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing slice regions".to_string()))?;
            let module = <#self_ty as ::slicer_sdk::traits::PrepassModule>::from_config(&req.config)?;
            let mut output = ::slicer_sdk::prepass_builders::SlicePostProcessOutput::new();
            let result = <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_prepass_slice_postprocess(&module, objects, layer_plan, &mut output, &req.config, regions);
            ::slicer_sdk::paint_wire::check_prepass_slice_postprocess_output(&output)?;
            result?;
            Ok(::slicer_sdk::native::NativePrepassResponse { mesh_analysis: None, layer_plan: None, paint_segmentation: None, seam_planning: None, slice_postprocess: Some(output), support_geometry: None })
        },
        "run_support_geometry" => quote! {
            let objects = req.mesh_objects.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing mesh objects".to_string()))?;
            let layer_plan = req.layer_plan.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing layer plan".to_string()))?;
            let regions = req.region_segmentation.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing region segmentation".to_string()))?;
            let analysis = req.support_analysis.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing support analysis".to_string()))?;
            let support = req.support_geometry.as_ref().ok_or_else(|| ::slicer_sdk::error::ModuleError::fatal(1, "native prepass request is missing support geometry".to_string()))?;
            let module = <#self_ty as ::slicer_sdk::traits::PrepassModule>::from_config(&req.config)?;
            let mut output = ::slicer_sdk::prepass_builders::SupportGeometryOutput::new();
            let result = <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_support_geometry_with_analysis(&module, objects, layer_plan, regions, analysis, support, &mut output, &req.config);
            ::slicer_sdk::paint_wire::check_support_geometry_output(&output)?;
            result?;
            Ok(::slicer_sdk::native::NativePrepassResponse { mesh_analysis: None, layer_plan: None, paint_segmentation: None, seam_planning: None, slice_postprocess: None, support_geometry: Some(output) })
        },
        _ => return None,
    };
    Some(body)
}

/// Generate the expanded impl.
fn generate_slicer_module_impl(
    input: &ItemImpl,
    self_ty: &syn::Type,
    detected: &[&StageSpec],
    trait_ident: Option<&str>,
    preparation: bool,
) -> TokenStream2 {
    let type_name_str = quote!(#self_ty).to_string();
    let original_impl = quote! { #input };

    let has_stage = !detected.is_empty();

    let (
        stage_id_literal,
        stage_method_literal,
        stage_export_name_literal,
        stage_export_literal,
        stage_world_literal,
    ) = if let Some(s) = detected.first() {
        let qualified_export = slicer_schema::qualified_export_for_stage_id(s.stage_id)
            .unwrap_or_else(|| s.wit_export.to_string());
        (
            s.stage_id,
            s.method,
            s.wit_export,
            qualified_export,
            s.tier_id,
        )
    } else {
        ("", "", "", String::new(), "")
    };

    // Choose effective WIT world: prefer the trait's world if the trait
    // is known, else the detected stage's world, else empty.
    let effective_tier = trait_ident
        .and_then(tier_for_trait)
        .unwrap_or(stage_world_literal);

    let trait_name_literal = trait_ident.unwrap_or("");

    let wit_exports = if stage_export_literal.is_empty() {
        Vec::new()
    } else {
        vec![stage_export_literal.clone()]
    };
    let wit_exports_tokens = wit_exports.iter().map(|e| quote! { #e });

    let preparation_sidecar = if preparation {
        let stage = detected[0];
        let ordinary_world = stage.wit_world;
        let prepared_world = prepared_world_name(ordinary_world);
        quote! {
            #[doc(hidden)]
            pub const __SLICER_PREPARATION_SCHEMA: ::slicer_schema::PreparationExportSchema =
                ::slicer_schema::PreparationExportSchema {
                    wit_package: ::slicer_schema::PREPARATION_PACKAGE,
                    ordinary_world: #ordinary_world,
                    wit_world: #prepared_world,
                    qualified_export: ::slicer_schema::PREPARATION_QUALIFIED_EXPORT,
                };

            #[doc(hidden)]
            #[cfg(not(feature = "wasm-guest"))]
            pub fn __slicer_prepared_native_entry() -> ::slicer_sdk::native::NativePreparedStageEntry {
                ::slicer_sdk::native::NativePreparedStageEntry {
                    stage: Self::__slicer_native_entry(),
                    prepare: |input, output| {
                        let result = <#self_ty as ::slicer_sdk::preparation::LayerPreparation>::prepare_print(input, output);
                        output.complete(result)
                    },
                }
            }
        }
    } else {
        quote! {}
    };

    let mut native_compile_error_tokens = quote! {};
    let mut native_entry_tokens = if stage_id_literal.starts_with("Layer::") {
        match native_layer_entry_body(self_ty, stage_method_literal) {
            Some(body) => {
                // Prepared native sidecars also call the ordinary entry in lib-test
                // builds. Preserve the historical test exclusion for plain modules.
                let native_layer_cfg = if preparation {
                    quote! { #[cfg(not(feature = "wasm-guest"))] }
                } else {
                    quote! { #[cfg(all(not(feature = "wasm-guest"), not(test)))] }
                };
                quote! {
                    #native_layer_cfg
                    #[doc(hidden)]
                    pub fn __slicer_native_entry() -> ::slicer_sdk::native::NativeStageEntry {
                        ::slicer_sdk::native::NativeStageEntry::Layer(Self::__slicer_native_layer_entry)
                    }

                    #native_layer_cfg
                    fn __slicer_native_layer_entry(
                        req: &::slicer_sdk::native::NativeLayerRequest,
                    ) -> ::std::result::Result<::slicer_sdk::native::NativeLayerResponse, ::slicer_sdk::error::ModuleError> {
                        #body
                    }
                }
            }
            None => {
                let message = format!("slicer_module: no native Layer entry for stage `{stage_id_literal}` method `{stage_method_literal}`");
                // Detection-only inherent impls have no guest native entry;
                // preserve their legacy stage-marker expansion but never emit
                // an empty, ill-typed entry function. Real trait impls still
                // fail at expansion as AC-9 requires.
                if trait_ident.is_some() {
                    native_compile_error_tokens = quote! { compile_error!(#message); };
                }
                quote! {}
            }
        }
    } else if stage_id_literal.starts_with("PrePass::") {
        match native_prepass_entry_body(self_ty, stage_method_literal) {
            Some(body) => quote! {
                #[cfg(all(not(feature = "wasm-guest"), not(test)))]
                #[doc(hidden)]
                pub fn __slicer_native_entry() -> ::slicer_sdk::native::NativeStageEntry {
                    ::slicer_sdk::native::NativeStageEntry::Prepass(Self::__slicer_native_prepass_entry)
                }
                #[cfg(all(not(feature = "wasm-guest"), not(test)))]
                fn __slicer_native_prepass_entry(
                    req: &::slicer_sdk::native::NativePrepassRequest,
                    _layer_planning_objects: ::std::option::Option<&[::slicer_sdk::traits::LayerPlanningObject]>,
                ) -> ::std::result::Result<::slicer_sdk::native::NativePrepassResponse, ::slicer_sdk::error::ModuleError> {
                    #body
                }
            },
            None => {
                let message = format!("slicer_module: no native PrePass entry for stage `{stage_id_literal}` method `{stage_method_literal}`");
                // Detection-only inherent impls have no guest native entry;
                // preserve their legacy stage-marker expansion but never emit
                // an empty, ill-typed entry function. Real trait impls still
                // fail at expansion as AC-9 requires.
                if trait_ident.is_some() {
                    native_compile_error_tokens = quote! { compile_error!(#message); };
                }
                quote! {}
            }
        }
    } else if stage_id_literal.starts_with("PostPass::")
        && stage_id_literal != "PostPass::LayerFinalization"
    {
        let body = if stage_method_literal == "run_text_postprocess" {
            quote! {
                let text = match &req.input { ::slicer_sdk::native::NativePostpassInput::Text(text) => text, _ => return Err(::slicer_sdk::error::ModuleError::fatal(1, "native postpass request has the wrong input variant".to_string())) };
                let module = <#self_ty as ::slicer_sdk::traits::PostpassModule>::from_config(&req.config)?;
                let output = <#self_ty as ::slicer_sdk::traits::PostpassModule>::run_text_postprocess(&module, text, &req.config)?;
                Ok(::slicer_sdk::native::NativePostpassResponse::Text(output))
            }
        } else {
            quote! {
                let commands = match &req.input { ::slicer_sdk::native::NativePostpassInput::Gcode(commands) => commands, _ => return Err(::slicer_sdk::error::ModuleError::fatal(1, "native postpass request has the wrong input variant".to_string())) };
                let module = <#self_ty as ::slicer_sdk::traits::PostpassModule>::from_config(&req.config)?;
                let mut output = ::slicer_sdk::postpass_builders::GcodeOutputBuilder::new();
                <#self_ty as ::slicer_sdk::traits::PostpassModule>::run_gcode_postprocess(&module, commands, &mut output, &req.config)?;
                Ok(::slicer_sdk::native::NativePostpassResponse::Gcode(output.commands().to_vec()))
            }
        };
        quote! {
            #[cfg(all(not(feature = "wasm-guest"), not(test)))]
            #[doc(hidden)]
            pub fn __slicer_native_entry() -> ::slicer_sdk::native::NativeStageEntry {
                ::slicer_sdk::native::NativeStageEntry::Postpass(Self::__slicer_native_postpass_entry)
            }
            #[cfg(all(not(feature = "wasm-guest"), not(test)))]
            fn __slicer_native_postpass_entry(req: &::slicer_sdk::native::NativePostpassRequest) -> ::std::result::Result<::slicer_sdk::native::NativePostpassResponse, ::slicer_sdk::error::ModuleError> {
                #body
            }
        }
    } else if stage_id_literal == "PostPass::LayerFinalization" {
        quote! {
            #[cfg(all(not(feature = "wasm-guest"), not(test)))]
            #[doc(hidden)]
            pub fn __slicer_native_entry() -> ::slicer_sdk::native::NativeStageEntry {
                ::slicer_sdk::native::NativeStageEntry::Finalization(Self::__slicer_native_finalization_entry)
            }
            #[cfg(all(not(feature = "wasm-guest"), not(test)))]
            fn __slicer_native_finalization_entry(req: &::slicer_sdk::native::NativeFinalizationRequest) -> ::std::result::Result<::slicer_sdk::native::NativeFinalizationResponse, ::slicer_sdk::error::ModuleError> {
                let module = <#self_ty as ::slicer_sdk::traits::FinalizationModule>::from_config(&req.config)?;
                let region_configs = req.region_configs.clone();
                let mut output = ::slicer_sdk::traits::FinalizationOutputBuilder::new()
                    .with_region_config_resolver(move |key: &::slicer_ir::RegionKey| region_configs.get(key).cloned());
                let result = <#self_ty as ::slicer_sdk::traits::FinalizationModule>::run_finalization(&module, &req.layers, &mut output, &req.config);
                ::slicer_sdk::paint_wire::check_finalization_output(&output)?;
                result?;
                Ok(::slicer_sdk::native::NativeFinalizationResponse { output })
            }
        }
    } else {
        quote! {}
    };

    // An unsupported native arm fails at expansion through the sibling
    // compile_error! below; do not also emit an empty, ill-typed entry.
    if !native_compile_error_tokens.is_empty() {
        native_entry_tokens = quote! {};
    }

    // Compile-time JSON schema blob describing the module's full binding
    // surface. This is the "real glue" consumed by the host plan/build
    // step and by the CLI `test`/`build` scaffolding; keeping it as a
    // static string avoids dragging serde into a proc-macro crate.
    let schema_json = format!(
        r#"{{"type":"{ty}","trait":"{tr}","tier":"{tier}","stage_id":"{stage}","stage_method":"{method}","stage_export":"{export}","wit_exports":[{exports}]}}"#,
        ty = type_name_str.replace('"', "\\\""),
        tr = trait_name_literal,
        tier = effective_tier,
        stage = stage_id_literal,
        method = stage_method_literal,
        export = stage_export_literal,
        exports = wit_exports
            .iter()
            .map(|e| format!("\"{e}\""))
            .collect::<Vec<_>>()
            .join(",")
    );

    let generated_methods = quote! {
        impl #self_ty {
            // ── Legacy marker surface (kept for existing tests/tooling) ──

            /// Module entry point marker. Generated by `#[slicer_module]`.
            #[doc(hidden)]
            pub fn __slicer_module_marker() -> bool { true }

            /// True when the impl block contains a recognized stage method.
            #[doc(hidden)]
            pub fn __slicer_has_stage_function() -> bool { #has_stage }

            /// True if the module is WIT export compatible.
            #[doc(hidden)]
            pub fn __slicer_wit_compatible() -> bool { true }

            /// Canonical scheduler stage id detected in the impl, or "".
            #[doc(hidden)]
            pub fn __slicer_stage_name() -> &'static str { #stage_id_literal }

            /// The module's Rust type name, as written at the impl site.
            #[doc(hidden)]
            pub fn __slicer_type_name() -> &'static str { #type_name_str }

            // ── Real binding surface ─────────────────────────────────────

            /// WIT world package id backing this module (e.g.
            /// `slicer_schema::TIER_LAYER`) or "" if the impl targets
            /// an unknown trait and no stage was detected.
            #[doc(hidden)]
            pub fn __slicer_tier_id() -> &'static str { #effective_tier }

            /// Name of the SDK trait the impl targets, or "" if the
            /// macro was applied to an inherent impl.
            #[doc(hidden)]
            pub fn __slicer_trait_name() -> &'static str { #trait_name_literal }

            /// Local WIT export name for the detected stage, e.g. `"run"`,
            /// or "" if no stage method was detected.
            #[doc(hidden)]
            pub fn __slicer_stage_export_name() -> &'static str { #stage_export_name_literal }

            /// Rust-cased name of the detected stage method, e.g.
            /// `"run_infill"`, or "" if no stage method was detected.
            #[doc(hidden)]
            pub fn __slicer_stage_method_name() -> &'static str { #stage_method_literal }

            /// The full list of WIT export names this module provides:
            /// the detected stage export, if any.
            #[doc(hidden)]
            pub fn __slicer_wit_exports() -> &'static [&'static str] {
                &[ #( #wit_exports_tokens ),* ]
            }

            /// A JSON blob describing the module's complete binding
            /// schema. Stable, machine-readable; intended to be consumed
            /// by host plan/build tooling.
            #[doc(hidden)]
            pub fn __slicer_binding_schema_json() -> &'static str { #schema_json }

            /// Typed compile-time binding schema describing this module's
            /// complete WIT export surface. This is the structured form
            /// promised by the `#[slicer_module]` docstring: consumers
            /// (host plan/build, CLI `validate`/`test`) can reflect over
            /// it without parsing JSON (docs/05 §Module Entry Point;
            /// docs/03 §WIT worlds).
            #[doc(hidden)]
            pub const SLICER_MODULE_SCHEMA: ::slicer_schema::SlicerModuleSchema =
                ::slicer_schema::SlicerModuleSchema {
                    type_name: #type_name_str,
                    trait_name: #trait_name_literal,
                    tier_id: #effective_tier,
                    stage_id: #stage_id_literal,
                    stage_method: #stage_method_literal,
                    stage_export: #stage_export_literal,
                };

            /// Accessor returning a reference to the module's typed
            /// binding schema. Present so the schema can be used through
            /// dynamic dispatch paths where an associated `const` cannot
            /// be named.
            #[doc(hidden)]
            pub fn __slicer_module_schema() -> &'static ::slicer_schema::SlicerModuleSchema {
                &Self::SLICER_MODULE_SCHEMA
            }

            #native_entry_tokens
            #preparation_sidecar

        }
    };

    // ── wasm32-only real export glue ────────────────────────────────
    //
    // On `feature = "wasm-guest"` the macro emits one `extern "C"` shim
    // for a detected stage export with `#[export_name]` set to the
    // documented kebab-case WIT export name. These shims
    // register genuine export entries in the final .wasm artifact so
    // host-side introspection (and the documented authoring contract in
    // docs/05 §Module Entry Point) sees the declared surface rather
    // than an empty export table.
    //
    // Shim bodies are intentionally minimal: the stage shim returns 0
    // (OK). Full typed data transfer
    // through the component model is handled elsewhere (the host's
    // `wasmtime::component` dispatcher + host-side wit-bindgen
    // bindings); this step closes the export-surface gap without
    // broadening into module body rewrites (TASK-111 scope).
    //
    // Symbols are module-qualified via a dedicated `const _: () = { ... }`
    // block so `#[slicer_module]` applied to multiple types in the same
    // native test crate does not collide at Rust scope; `#[export_name]`
    // still emits the kebab-case WIT name at the WASM export level,
    // which is what host tooling inspects. The `cfg(target_arch =
    // "wasm32")` guard ensures native host-side test builds are
    // unaffected.
    let type_ident_hash: u64 = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        type_name_str.hash(&mut hasher);
        hasher.finish()
    };
    let shim_mod_ident = syn::Ident::new(
        &format!("__slicer_wasm_exports_{type_ident_hash:x}"),
        proc_macro2::Span::call_site(),
    );

    // ── Real typed export glue per supported world (TASK-109) ───────
    //
    // For every world the macro now emits real, typed
    // `wit_bindgen::generate!`-backed component export glue that
    // marshals arguments through the documented WIT world into the
    // implemented SDK trait method. The placeholder `extern "C" fn ...
    // -> i32 { 0 }` stage shims are suppressed for these
    // worlds so they do not collide with or contaminate the real
    // component exports (docs/05 §Module Entry Point; docs/03
    // wit/deps/<pkg>/<pkg>.wit).
    //
    // Worlds covered: postpass (gcode + text), finalization, prepass
    // (mesh-analysis + layer-planning), layer (all 8 stage exports).
    let real_glue_world = resolve_stage_glue(stage_id_literal, trait_ident);

    let stage_shim_tokens: TokenStream2 =
        if stage_export_name_literal.is_empty() || real_glue_world.is_some() {
            quote! {}
        } else {
            let shim_name = syn::Ident::new(
                &format!(
                    "__slicer_export_{}",
                    stage_export_name_literal.replace('-', "_")
                ),
                proc_macro2::Span::call_site(),
            );
            quote! {
                #[cfg(feature = "wasm-guest")]
                #[export_name = #stage_export_name_literal]
                pub extern "C" fn #shim_name() -> i32 { 0 }
            }
        };

    let world_glue: TokenStream2 = match real_glue_world {
        Some(StageGlueKind::Postpass) => {
            // Per-stage postpass split (packet 163): the dispatcher has
            // already picked gcode vs text, so route by detected stage.
            if stage_id_literal == "PostPass::TextPostProcess" {
                build_postpass_text_glue(self_ty)
            } else {
                build_postpass_gcode_glue(self_ty)
            }
        }
        Some(StageGlueKind::Finalization) => build_finalization_world_glue(self_ty),
        Some(StageGlueKind::LayerPerimeters) => build_layer_perimeters_glue(self_ty, preparation),
        Some(StageGlueKind::LayerPerimetersPostprocess) => {
            build_layer_perimeters_postprocess_glue(self_ty, preparation)
        }
        Some(StageGlueKind::LayerInfill) => build_layer_infill_glue(self_ty, preparation),
        Some(StageGlueKind::LayerInfillPostprocess) => {
            build_layer_infill_postprocess_glue(self_ty, preparation)
        }
        Some(StageGlueKind::LayerSupport) => build_layer_support_glue(self_ty, preparation),
        Some(StageGlueKind::LayerSupportPostprocess) => {
            build_layer_support_postprocess_glue(self_ty, preparation)
        }
        Some(StageGlueKind::LayerPathOptimization) => {
            build_layer_path_optimization_glue(self_ty, preparation)
        }
        Some(StageGlueKind::LayerAnchoredEvents) => {
            build_layer_anchored_events_glue(self_ty, preparation)
        }
        Some(StageGlueKind::PrepassMeshAnalysis) => build_prepass_mesh_analysis_glue(self_ty),
        Some(StageGlueKind::PrepassLayerPlanning) => build_prepass_layer_planning_glue(self_ty),
        Some(StageGlueKind::PrepassSeamPlanning) => build_prepass_seam_planning_glue(self_ty),
        Some(StageGlueKind::PrepassSlicePostprocess) => {
            build_prepass_slice_postprocess_glue(self_ty, stage_method_literal)
        }
        Some(StageGlueKind::PrepassSupportGeometry) => build_prepass_support_geometry_glue(self_ty),
        None => quote! {},
    };

    let wasm_export_shims = quote! {
        #[cfg(feature = "wasm-guest")]
        #[allow(dead_code)]
        mod #shim_mod_ident {
            #stage_shim_tokens
        }
        #world_glue
    };

    quote! {
        #original_impl
        #native_compile_error_tokens
        #generated_methods
        #wasm_export_shims
    }
}

/// Selector for which per-stage WIT package to emit real macro-generated
/// export glue for. Postpass remains a two-stage selector because its two
/// builders predate this tier split; layer and prepass now have one variant
/// per stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StageGlueKind {
    /// Per-stage postpass (packet 163): gcode and text are split into
    /// `build_postpass_gcode_glue` / `build_postpass_text_glue`; the
    /// post-dispatch routing inside `emit_glue` picks between them.
    Postpass,
    /// `slicer:finalization-layer-finalization` — layer finalization.
    Finalization,
    LayerPerimeters,
    LayerPerimetersPostprocess,
    LayerInfill,
    LayerInfillPostprocess,
    LayerSupport,
    LayerSupportPostprocess,
    LayerPathOptimization,
    LayerAnchoredEvents,
    PrepassMeshAnalysis,
    PrepassLayerPlanning,
    PrepassSeamPlanning,
    /// `slicer:prepass-slice-postprocess@1.0.0` — shared by
    /// `PrePass::SliceTransform` and `PrePass::SlicePostProcess`; the
    /// detected stage method picks the SDK entry point.
    PrepassSlicePostprocess,
    PrepassSupportGeometry,
}

/// Decide which WIT world gets real `wit_bindgen`-backed macro-generated
/// glue for this `#[slicer_module]` invocation. Glue is emitted when:
/// - the stage id belongs to a supported per-stage package.
///
/// A stageless trait impl is intentionally not enough to select a package:
/// the legacy placeholder shim path is emitted for that case.
fn resolve_stage_glue(stage_id: &str, trait_ident: Option<&str>) -> Option<StageGlueKind> {
    match stage_id {
        "PostPass::TextPostProcess" | "PostPass::GCodePostProcess" => Some(StageGlueKind::Postpass),
        "PostPass::LayerFinalization" => Some(StageGlueKind::Finalization),
        "Layer::Perimeters" => Some(StageGlueKind::LayerPerimeters),
        "Layer::PerimetersPostProcess" => Some(StageGlueKind::LayerPerimetersPostprocess),
        "Layer::Infill" => Some(StageGlueKind::LayerInfill),
        "Layer::InfillPostProcess" => Some(StageGlueKind::LayerInfillPostprocess),
        "Layer::Support" => Some(StageGlueKind::LayerSupport),
        "Layer::SupportPostProcess" => Some(StageGlueKind::LayerSupportPostprocess),
        "Layer::PathOptimization" => Some(StageGlueKind::LayerPathOptimization),
        "Layer::AnchoredEvents" => Some(StageGlueKind::LayerAnchoredEvents),
        "PrePass::MeshAnalysis" => Some(StageGlueKind::PrepassMeshAnalysis),
        "PrePass::LayerPlanning" => Some(StageGlueKind::PrepassLayerPlanning),
        "PrePass::SeamPlanning" => Some(StageGlueKind::PrepassSeamPlanning),
        "PrePass::SliceTransform" => Some(StageGlueKind::PrepassSlicePostprocess),
        "PrePass::SlicePostProcess" => Some(StageGlueKind::PrepassSlicePostprocess),
        "PrePass::SupportGeometry" => Some(StageGlueKind::PrepassSupportGeometry),
        _ => {
            let _ = trait_ident;
            None
        }
    }
}

/// The statement every macro-generated WIT export body opens with: it installs
/// the guest profiling sink (ADR-0055).
///
/// # Why here and not somewhere shared
///
/// `slicer_core::profile`'s marks on the clipper2 primitives are inert until
/// something installs a [`slicer_sdk::profile::BridgeSink`], and the guest has
/// no other entry point — a wasm component built for `wasm32-unknown-unknown`
/// runs no constructors, so there is no "guest start" to hook. A WIT export body
/// is the first guest code that runs on every dispatch call, and *every* path
/// into a module's own code goes through one. Emitting the call at the top of
/// each `impl Guest` method is therefore the smallest thing that guarantees the
/// sink is up before any module body — and before any `polygon_ops` call —
/// executes.
///
/// It is safe to repeat: `install_guest_sink` is `OnceLock`-guarded on both the
/// prime and the install, and it compiles to nothing off `wasm32`.
///
/// Kept as one helper rather than 17 copied literals so a new world or stage
/// export picks it up by construction.
fn profile_install_stmt() -> TokenStream2 {
    quote! { ::slicer_sdk::profile::install_guest_sink(); }
}

/// Shared per-world module preamble: `wit_bindgen::generate!` expansion,
/// a `ConfigValue` `use` statement, a `__slicer_adapt_config` helper
/// and a `__slicer_error_out` helper. The `world_ident` string selects
/// the world, and `world_namespace_ident` is the Rust module path
/// produced by wit-bindgen for that world (e.g. `world_postpass`,
/// `world_layer`). Caller supplies the inline WIT and the
/// world-specific `impl Guest` body.
fn emit_world_preamble(world_name: &str, _world_namespace: &str, inline_wit: &str) -> TokenStream2 {
    // Canonical dep packages — single source of truth in slicer-schema/wit/.
    // Option A (nested-package inline): the world file is the TOP-LEVEL statement
    // header; dep packages are nested as `package slicer:X { <body> }` blocks.
    // Cross-package `use` in the world file resolves over the whole group.
    // wit-bindgen 0.57.1 UnresolvedPackageGroup::parse supports this form.
    const TYPES_WIT: &str = include_str!("../../slicer-schema/wit/deps/types.wit");
    const CONFIG_WIT: &str = include_str!("../../slicer-schema/wit/deps/config.wit");
    const IR_TYPES_WIT: &str = include_str!("../../slicer-schema/wit/deps/ir-types.wit");
    const COMMON_WIT: &str = include_str!("../../slicer-schema/wit/deps/common.wit");
    const PREPASS_TYPES_WIT: &str = include_str!("../../slicer-schema/wit/deps/prepass-types.wit");
    const SUPPORT_QUERIES_WIT: &str =
        include_str!("../../slicer-schema/wit/deps/support-queries/support-queries.wit");
    const PREPARATION_WIT: &str =
        include_str!("../../slicer-schema/wit/deps/layer-preparation/layer-preparation.wit");
    const LAYER_WITS: &[&str] = &[
        include_str!("../../slicer-schema/wit/deps/layer-perimeters/layer-perimeters.wit"),
        include_str!("../../slicer-schema/wit/deps/layer-perimeters-postprocess/layer-perimeters-postprocess.wit"),
        include_str!("../../slicer-schema/wit/deps/layer-infill/layer-infill.wit"),
        include_str!("../../slicer-schema/wit/deps/layer-infill-postprocess/layer-infill-postprocess.wit"),
        include_str!("../../slicer-schema/wit/deps/layer-support/layer-support.wit"),
        include_str!("../../slicer-schema/wit/deps/layer-support-postprocess/layer-support-postprocess.wit"),
        include_str!("../../slicer-schema/wit/deps/layer-anchored-events/layer-anchored-events.wit"),
        include_str!("../../slicer-schema/wit/deps/layer-path-optimization/layer-path-optimization.wit"),
    ];
    let prepared = is_prepared_world(world_name);
    // Compose the canonical capability world with a private initialization
    // export using the ordinary imported config resource identity. Canonical
    // interfaces stay unchanged, and old pilot linkers acquire no new imports.
    let selected_world;
    let world_name = if prepared {
        selected_world = format!(
            "world preparation-ingestion {{\n\
             include slicer:layer-preparation/{world_name}@1.0.0;\n\
             use slicer:config/config-types.{{config-view as invocation-config-view}};\n\
             use slicer:common/module-errors.{{module-error as initialization-error}};\n\
             export configure-preparation: func(config: invocation-config-view) -> result<_, initialization-error>;\n\
             }}"
        );
        // The declaration is placed in the generated root package below.
        "preparation-ingestion"
    } else {
        selected_world = String::new();
        world_name
    };

    // Strip the statement-form `package <X>;` header from a dep WIT file,
    // returning the body for brace-wrapping into a nested package block.
    fn strip_package_decl(dep_wit: &str) -> &str {
        for (i, c) in dep_wit.char_indices() {
            if c == '\n' {
                continue;
            }
            let rest = &dep_wit[i..];
            if rest.starts_with("package ") {
                let line_end = rest.find('\n').map(|p| i + p + 1).unwrap_or(dep_wit.len());
                return dep_wit[line_end..].trim_start();
            }
            break;
        }
        dep_wit
    }

    // Extract the package name for brace-wrapping, keeping any declared
    // version suffix: e.g. "package slicer:types;" → "slicer:types", and
    // "package slicer:ir-handles@2.0.0;" → "slicer:ir-handles@2.0.0".
    fn extract_dep_pkg_name(dep_wit: &str) -> &str {
        for (i, c) in dep_wit.char_indices() {
            if c == '\n' {
                continue;
            }
            let rest = &dep_wit[i..];
            if rest.starts_with("package ") {
                let line_end = rest.find('\n').map(|p| p).unwrap_or(rest.len());
                let decl = rest[..line_end].trim();
                // decl is "package slicer:types;" → strip prefix/suffix
                let inner = decl
                    .trim_start_matches("package ")
                    .trim_end_matches(';')
                    .trim();
                return inner;
            }
            break;
        }
        ""
    }

    // Build nested-package dep block: `package slicer:X { <body> }`
    fn nest_dep(dep_wit: &str) -> String {
        let name = extract_dep_pkg_name(dep_wit);
        let body = strip_package_decl(dep_wit);
        format!("package {name} {{\n{body}\n}}")
    }

    // Assemble nested-package inline blob (Option A):
    // - World file is the top-level statement (begins with "package slicer:world-X@<version>;")
    // - Dep packages are nested `package slicer:X { ... }` blocks, keeping
    //   their version suffix where declared: the core `slicer:ir-handles`
    //   package is versioned `@1.0.0`, and the specialist query package
    //   (`slicer:support-queries`) is `@1.0.0` too
    // - Cross-package `use slicer:...` in the world file resolve over the whole group
    // - ir-handles is nested unconditionally for every world: `COMMON_WIT`'s
    //   `host-services` interface (nested below, also unconditionally, into
    //   every world) itself does `use slicer:ir-handles/ir-handles.{extrusion-line}`
    //   for `generate-arachne-walls` (packet 112, Step 9A) — so every world that
    //   nests `COMMON_WIT` transitively needs the `slicer:ir-handles` package
    //   present, not just `world-layer`. Previously this was conditional
    //   per-world (`world-layer` only); that broke `world-prepass`/
    //   `world-postpass`/`world-finalization` guest builds the moment
    //   `common.wit`'s shared interface picked up the ir-handles `use` (P112
    //   Step 9B fix).
    let ir_block = format!("\n\n{}", nest_dep(IR_TYPES_WIT));

    let mut expanded_inline_wit = format!(
        "{}\n\n{}\n\n{}{}\n\n{}\n\n{}",
        if prepared {
            "package slicer:prepared-bindings;"
        } else {
            inline_wit
        },
        nest_dep(TYPES_WIT),
        nest_dep(CONFIG_WIT),
        ir_block,
        nest_dep(COMMON_WIT),
        nest_dep(PREPASS_TYPES_WIT),
    );

    // Specialist query package (layer-module-preparation packet, W7b).
    // `layer-infill@2.0.0` and `layer-support@2.0.0` import
    // support-queries into their worlds; every other world keeps its exact
    // current closure. Prepared bindings must resolve every world included
    // by the capability package, so their parsing closure includes the
    // query package even when the selected stage does not consume the
    // import.
    if prepared
        || world_name == "infill-module"
        || world_name == "support-module"
        || world_name == "support-postprocess-module"
    {
        expanded_inline_wit.push_str(&format!("\n\n{}", nest_dep(SUPPORT_QUERIES_WIT)));
    }
    if prepared {
        expanded_inline_wit.push_str(&format!("\n\n{selected_world}"));
        expanded_inline_wit.push_str(&format!("\n\n{}", nest_dep(PREPARATION_WIT)));
        for wit in LAYER_WITS {
            expanded_inline_wit.push_str(&format!("\n\n{}", nest_dep(wit)));
        }
    }

    // With Option A, ConfigValue lives in the slicer:config package, not the world package.
    // Path: self::slicer::config::config_types::ConfigValue
    let ns_path: syn::Path = syn::parse_str("self::slicer::config::config_types::ConfigValue")
        .expect("parse ConfigValue path");

    // `layer-plan-view` is declared once, in the shared unversioned
    // `slicer:prepass-types` package, so support-geometry and seam-planning
    // resolve the same generated record and need no shadow alias (ADR-0002).
    let support_geometry_type_wiring = quote! {};

    // With Option A (nested packages), wit-bindgen requires `with` entries for
    // every imported external interface — even non-resource ones — otherwise it
    // bails with `MissingWith`. Use `generate_all` to ask it to generate inline
    // code for all referenced interfaces without needing to enumerate each one.
    quote! {
        ::wit_bindgen::generate!({
            inline: #expanded_inline_wit,
            world: #world_name,
            #support_geometry_type_wiring
            generate_all,
        });

        // Bring the wit-bindgen-generated `ConfigValue` variant into
        // scope so the adapter match arms can reference it directly.
        use #ns_path as __SlicerWitConfigValue;

        /// Adapt a wit-bindgen `ConfigView` resource into a
        /// `slicer_ir::ConfigView`, preserving every declared key/value.
        ///
        /// Flat: the per-tool and per-extruder child views are not visited.
        /// `__slicer_adapt_config` adds them on the root view only, so a child
        /// never re-enters this recursion (ADR-0075: a child view is flat).
        ///
        /// Per-region configs adapt through this entry point, not the hydrating
        /// one: a region or target config carries no child maps, so `for_tool`
        /// and `for_extruder` on it always answer `None`, and walking them would
        /// only cost guest-boundary calls per region.
        fn __slicer_adapt_config_flat(
            wit_cfg: &ConfigView,
        ) -> ::slicer_ir::ConfigView {
            use ::std::collections::HashMap;
            let mut fields: HashMap<String, ::slicer_ir::ConfigValue> = HashMap::new();
            for k in wit_cfg.keys() {
                if let Some(v) = wit_cfg.get(&k) {
                    let iv = match v {
                        __SlicerWitConfigValue::BoolVal(b) => ::slicer_ir::ConfigValue::Bool(b),
                        __SlicerWitConfigValue::IntVal(i) => ::slicer_ir::ConfigValue::Int(i),
                        __SlicerWitConfigValue::FloatVal(f) => ::slicer_ir::ConfigValue::Float(f),
                        __SlicerWitConfigValue::StringVal(s) => ::slicer_ir::ConfigValue::String(s),
                        __SlicerWitConfigValue::FloatList(v) => ::slicer_ir::ConfigValue::List(
                            v.into_iter().map(::slicer_ir::ConfigValue::Float).collect()
                        ),
                        __SlicerWitConfigValue::StringList(v) => ::slicer_ir::ConfigValue::List(
                            v.into_iter().map(::slicer_ir::ConfigValue::String).collect()
                        ),
                        __SlicerWitConfigValue::PercentVal(p) => ::slicer_ir::ConfigValue::Percent(p),
                        __SlicerWitConfigValue::FloatOrPercentVal(fop) => ::slicer_ir::ConfigValue::FloatOrPercent {
                            value: fop.value,
                            is_percent: fop.is_percent,
                        },
                    };
                    fields.insert(k, iv);
                }
            }
            ::slicer_ir::ConfigView::from_map(fields)
        }

        /// Adapt a wit-bindgen `ConfigView` resource into a
        /// `slicer_ir::ConfigView`, preserving every declared key/value and
        /// hydrating the two-tier child views (ADR-0075).
        ///
        /// The host answers `tool-count` / `extruder-count` from its own
        /// topology, so this walks exactly the slots the print models. A host
        /// that serves no child view (an older host, or a module whose stage
        /// carries no topology) simply yields `None` and the children stay
        /// absent rather than fabricated.
        fn __slicer_adapt_config(
            wit_cfg: &ConfigView,
        ) -> ::slicer_ir::ConfigView {
            use ::std::collections::BTreeMap;
            let root = __slicer_adapt_config_flat(wit_cfg);
            let tool_count = ::slicer_sdk::host::tool_count();
            let significant_tool_count = u32::try_from(tool_count).unwrap_or(u32::MAX);
            let mut tool_views: BTreeMap<u32, ::slicer_ir::ConfigView> = BTreeMap::new();
            for tool in 0..significant_tool_count {
                if let Some(child) = wit_cfg.for_tool(tool) {
                    tool_views.insert(tool, __slicer_adapt_config_flat(&child));
                }
            }
            let extruder_count = ::slicer_sdk::host::extruder_count();
            let mut extruder_views: BTreeMap<u32, ::slicer_ir::ConfigView> = BTreeMap::new();
            for extruder in 0..extruder_count {
                if let Some(child) = wit_cfg.for_extruder(extruder) {
                    extruder_views.insert(extruder, __slicer_adapt_config_flat(&child));
                }
            }
            // Attach the topology too, so `ConfigView::topology()` answers the
            // same thing a native module sees from `with_scoped_tiers` instead
            // of the clamped 1:1 fallback `with_scoped_views` derives. The map
            // comes from the host accessors the guest already trusts; a tool the
            // host does not model falls back to extruder 0, matching
            // `slicer_sdk::host::extruder_for_tool` on a single-extruder machine.
            let filament_map: ::std::vec::Vec<u32> = (0..significant_tool_count)
                .map(|tool| {
                    ::slicer_sdk::host::extruder_for_tool(tool).unwrap_or(0)
                })
                .collect();
            root.with_scoped_views(tool_views, extruder_views)
                .with_topology(::slicer_ir::ConfigTopology {
                    tool_count: significant_tool_count.max(1),
                    extruder_count: extruder_count.max(1),
                    filament_map,
                })
        }

        fn __slicer_error_out(e: ::slicer_sdk::error::ModuleError) -> ModuleError {
            ModuleError { code: e.code, message: e.message, fatal: e.fatal }
        }
    }
}

/// Keep the plain world selection byte-for-byte unchanged; derive composed
/// Layer worlds from the canonical stage table only for the opt-in path.
fn emit_layer_world_preamble(
    world_name: &str,
    namespace: &str,
    inline_wit: &str,
    preparation: bool,
) -> TokenStream2 {
    if preparation {
        let stage = STAGES
            .iter()
            .find(|stage| stage.trait_name == "LayerModule" && stage.wit_world == world_name)
            .expect("Layer glue has a canonical stage");
        emit_world_preamble(&prepared_world_name(stage.wit_world), namespace, inline_wit)
    } else {
        emit_world_preamble(world_name, namespace, inline_wit)
    }
}

/// Owned typed projections of the imported, host-owned preparation resource.
fn preparation_input_glue() -> TokenStream2 {
    quote! {
        mod __slicer_preparation_input {
            use super::slicer::layer_preparation::preparation_types as wit;
            use super::slicer::ir_handles::ir_handles as ir_wit;
            use super::slicer::types::geometry as geo;
            use ::slicer_sdk::preparation as sdk;
            use sdk::PreparationInputError as Error;

            pub(super) struct Reader(pub wit::PrintPreparationInput);

            fn input_error(error: wit::PreparationInputError) -> Error {
                match error {
                    wit::PreparationInputError::AccessDenied => Error::AccessDenied,
                    wit::PreparationInputError::RangeError => Error::RangeError,
                    wit::PreparationInputError::ArithmeticOverflow => Error::ArithmeticOverflow,
                    wit::PreparationInputError::MissingRequired(read) => Error::MissingRequired { read },
                    wit::PreparationInputError::UnsupportedRead(read) => Error::UnsupportedRead { read },
                    wit::PreparationInputError::InvalidInput(detail) => Error::InvalidInput { detail },
                    wit::PreparationInputError::UnknownObject(object_id) => Error::UnknownObject { object_id },
                    wit::PreparationInputError::SelectionRejected(detail) => Error::SelectionRejected { detail },
                }
            }

            fn region_id(value: String) -> Result<u64, Error> {
                match value.parse::<u64>() {
                    Ok(id) if id.to_string() == value => Ok(id),
                    _ => Err(Error::InvalidInput {
                        detail: format!("noncanonical preparation region ID: {value}"),
                    }),
                }
            }

            fn paint(value: wit::PreparationPaintValue) -> sdk::PreparationPaintValue {
                match value {
                    wit::PreparationPaintValue::Flag(value) => sdk::PreparationPaintValue::Flag(value),
                    wit::PreparationPaintValue::Scalar(value) => sdk::PreparationPaintValue::Scalar(value),
                    wit::PreparationPaintValue::ToolIndex(value) => sdk::PreparationPaintValue::ToolIndex(value),
                    wit::PreparationPaintValue::Custom(value) => sdk::PreparationPaintValue::Custom(value),
                }
            }

            fn chain(value: wit::PreparationVariantChain) -> sdk::PreparationVariantChain {
                value.into_iter().map(|(name, value)| (name, paint(value))).collect()
            }

            fn key(value: wit::PreparationRegionKey) -> Result<sdk::PreparationRegionKey, Error> {
                Ok(sdk::PreparationRegionKey {
                    global_layer_index: value.global_layer_index,
                    object_id: value.object_id,
                    region_id: region_id(value.region_id)?,
                    variant_chain: chain(value.variant_chain),
                })
            }

            fn point(value: geo::Point3) -> ::slicer_ir::Point3 {
                ::slicer_ir::Point3 { x: value.x, y: value.y, z: value.z }
            }

            fn point_with_width(value: geo::Point3WithWidth) -> ::slicer_ir::Point3WithWidth {
                ::slicer_ir::Point3WithWidth {
                    x: value.x, y: value.y, z: value.z,
                    width: value.width, flow_factor: value.flow_factor,
                    overhang_quartile: value.overhang_quartile,
                    dist_to_top_mm: value.dist_to_top_mm,
                    overhang_distance_mm: value.overhang_distance_mm,
                }
            }

            fn bounds(value: geo::BoundingBox3) -> ::slicer_ir::BoundingBox3 {
                ::slicer_ir::BoundingBox3 { min: point(value.min), max: point(value.max) }
            }

            fn polygon(value: geo::Polygon) -> ::slicer_ir::Polygon {
                ::slicer_ir::Polygon {
                    points: value.points.into_iter().map(|p| ::slicer_ir::Point2 { x: p.x, y: p.y }).collect(),
                }
            }

            fn polygons(values: Vec<geo::ExPolygon>) -> Vec<::slicer_ir::ExPolygon> {
                values.into_iter().map(|value| ::slicer_ir::ExPolygon {
                    contour: polygon(value.contour),
                    holes: value.holes.into_iter().map(polygon).collect(),
                }).collect()
            }

            fn semantic(value: ir_wit::PaintSemantic) -> Result<::slicer_ir::PaintSemantic, Error> {
                match value {
                    ir_wit::PaintSemantic::Material => Ok(::slicer_ir::PaintSemantic::Material),
                    ir_wit::PaintSemantic::FuzzySkin => Ok(::slicer_ir::PaintSemantic::FuzzySkin),
                    ir_wit::PaintSemantic::SupportEnforcer => Ok(::slicer_ir::PaintSemantic::SupportEnforcer),
                    ir_wit::PaintSemantic::SupportBlocker => Ok(::slicer_ir::PaintSemantic::SupportBlocker),
                    ir_wit::PaintSemantic::Custom(value) => ::slicer_ir::PaintSemantic::custom(value).map_err(|e| Error::InvalidInput { detail: e.to_string() }),
                }
            }

            fn layer(value: wit::PreparationLayer) -> Result<sdk::PreparationLayer, Error> {
                Ok(sdk::PreparationLayer {
                    index: value.index, z: value.z, has_nonplanar: value.has_nonplanar,
                    is_sync_layer: value.is_sync_layer, is_raft: value.is_raft,
                    active_regions: value.active_regions.into_iter().map(|region| {
                        Ok(sdk::PreparationActiveRegion {
                            object_id: region.object_id,
                            region_id: region_id(region.region_id)?,
                            config: super::__slicer_adapt_config_flat(&region.config),
                            effective_layer_height: region.effective_layer_height,
                            nonplanar_shell: region.nonplanar_shell.map(|shell| sdk::PreparationNonplanarShell {
                                surface_group_id: shell.surface_group_id, shell_index: shell.shell_index,
                            }),
                            is_catchup_layer: region.is_catchup_layer,
                            catchup_z_bottom: region.catchup_z_bottom,
                            tool_index: region.tool_index,
                        })
                    }).collect::<Result<_, Error>>()?,
                })
            }

            fn region(value: wit::PreparationRegion) -> Result<sdk::PreparationRegion, Error> {
                Ok(sdk::PreparationRegion {
                    global_layer_index: value.global_layer_index, z: value.z,
                    object_id: value.object_id, region_id: region_id(value.region_id)?,
                    variant_chain: chain(value.variant_chain),
                    polygons: polygons(value.polygons), infill_areas: polygons(value.infill_areas),
                    nonplanar_surface: value.nonplanar_surface,
                    effective_layer_height: value.effective_layer_height,
                    segment_annotations: value.segment_annotations.into_iter().map(|entry| {
                        Ok((semantic(entry.semantic)?, entry.polygons.into_iter().map(|polygon| {
                            polygon.values.into_iter().map(|value| value.map(paint)).collect()
                        }).collect()))
                    }).collect::<Result<_, Error>>()?,
                    top_shell_index: value.top_shell_index, bottom_shell_index: value.bottom_shell_index,
                    top_solid_fill: polygons(value.top_solid_fill), bottom_solid_fill: polygons(value.bottom_solid_fill),
                    is_bridge: value.is_bridge, bridge_areas: polygons(value.bridge_areas),
                    bridge_orientation_deg: value.bridge_orientation_deg,
                    sparse_infill_area: polygons(value.sparse_infill_area),
                    sparse_infill_height_mm: value.sparse_infill_height_mm,
                    combined_sparse_infill_areas: polygons(value.combined_sparse_infill_areas),
                    sparse_infill_void_areas: polygons(value.sparse_infill_void_areas),
                    internal_solid_fill: polygons(value.internal_solid_fill),
                    internal_bridge_areas: polygons(value.internal_bridge_areas),
                    internal_bridge_angles_deg: value.internal_bridge_angles_deg,
                    raft_fill: polygons(value.raft_fill),
                    phase: match value.phase {
                        wit::PreparationInputPhase::CommittedPrepass => sdk::PreparationInputPhase::CommittedPrepass,
                    },
                })
            }

            fn surface_object(value: wit::PreparationSurfaceObject) -> sdk::PreparationSurfaceObject {
                sdk::PreparationSurfaceObject {
                    object_id: value.object_id,
                    facet_classes: value.facet_classes.into_iter().map(|class| match class {
                        wit::PreparationFacetClass::Normal => sdk::PreparationFacetClass::Normal,
                        wit::PreparationFacetClass::NearHorizontal(value) => sdk::PreparationFacetClass::NearHorizontal {
                            slope_angle_deg: value.slope_angle_deg,
                        },
                        wit::PreparationFacetClass::Overhang(value) => sdk::PreparationFacetClass::Overhang {
                            angle_deg: value.angle_deg,
                        },
                        wit::PreparationFacetClass::Bridge => sdk::PreparationFacetClass::Bridge,
                        wit::PreparationFacetClass::TopSurface => sdk::PreparationFacetClass::TopSurface,
                        wit::PreparationFacetClass::BottomSurface => sdk::PreparationFacetClass::BottomSurface,
                    }).collect(),
                    surface_groups: value.surface_groups.into_iter().map(|group| ::slicer_ir::SurfaceGroup {
                        id: group.id, facet_indices: group.facet_indices, z_min: group.z_min, z_max: group.z_max,
                        area_mm2: group.area_mm2, printable: group.printable, shell_count: group.shell_count,
                    }).collect(),
                    bridge_regions: value.bridge_regions.into_iter().map(|bridge| sdk::PreparationBridgeRegion {
                        id: bridge.id, facet_indices: bridge.facet_indices, bridge_direction_deg: bridge.bridge_direction_deg,
                        anchor_width_mm: bridge.anchor_width_mm, bridge_length_mm: bridge.bridge_length_mm,
                        expansion_margin_mm: bridge.expansion_margin_mm, is_valid: bridge.is_valid,
                        xy_footprint: polygons(bridge.xy_footprint),
                    }).collect(),
                    overhang_regions: value.overhang_regions.into_iter().map(|overhang| sdk::PreparationOverhangRegion {
                        id: overhang.id, facet_indices: overhang.facet_indices, max_angle_deg: overhang.max_angle_deg,
                        needs_support: overhang.needs_support, xy_footprint: polygons(overhang.xy_footprint),
                    }).collect(),
                }
            }

            fn surface_layer(value: wit::PreparationSurfaceLayer) -> sdk::PreparationSurfaceLayer {
                sdk::PreparationSurfaceLayer {
                    object_id: value.object_id, global_layer_index: value.global_layer_index,
                    overhang_quartile_polygons: value.overhang_quartile_polygons.into_iter().map(|band| {
                        ::slicer_ir::slice_ir::QuartileBand { quartile: band.quartile, polygons: polygons(band.polygons) }
                    }).collect(),
                    prev_layer_boundaries: polygons(value.prev_layer_boundaries),
                }
            }

            fn mesh_object(value: wit::PreparationMeshObject) -> sdk::PreparationMeshObject {
                sdk::PreparationMeshObject {
                    object_id: value.object_id, bounds: value.bounds.map(bounds),
                    vertex_count: value.vertex_count, triangle_count: value.triangle_count,
                    paint_layers: value.paint_layers.into_iter().map(|layer| sdk::PreparationPaintLayer {
                        semantic: layer.semantic,
                        facet_values: layer.facet_values.into_iter().map(|value| value.map(paint)).collect(),
                        strokes: layer.strokes.into_iter().map(|stroke| sdk::PreparationPaintStroke {
                            triangles: stroke.triangles.into_iter().map(point).collect(),
                            semantic: stroke.semantic, value: paint(stroke.value),
                        }).collect(),
                    }).collect(),
                }
            }

            fn mesh_query(value: &sdk::PreparationMeshQuery) -> wit::PreparationMeshQuery {
                match value {
                    sdk::PreparationMeshQuery::RaycastZDown { object_id, x, y, start_z } => {
                        wit::PreparationMeshQuery::RaycastZDown(wit::PreparationRaycastZDownQuery {
                            object_id: object_id.clone(), x: *x, y: *y, start_z: *start_z,
                        })
                    }
                    sdk::PreparationMeshQuery::SurfaceNormalAt { object_id, x, y, z } => {
                        wit::PreparationMeshQuery::SurfaceNormalAt(wit::PreparationSurfaceNormalAtQuery {
                            object_id: object_id.clone(), x: *x, y: *y, z: *z,
                        })
                    }
                    sdk::PreparationMeshQuery::ObjectBounds { object_id } => {
                        wit::PreparationMeshQuery::ObjectBounds(wit::PreparationObjectBoundsQuery { object_id: object_id.clone() })
                    }
                }
            }

            fn mesh_query_result(value: wit::PreparationMeshQueryResult) -> sdk::PreparationMeshQueryResult {
                match value {
                    wit::PreparationMeshQueryResult::RaycastZDown(value) => sdk::PreparationMeshQueryResult::RaycastZDown(value),
                    wit::PreparationMeshQueryResult::SurfaceNormalAt(value) => sdk::PreparationMeshQueryResult::SurfaceNormalAt(value.map(point)),
                    wit::PreparationMeshQueryResult::ObjectBounds(value) => sdk::PreparationMeshQueryResult::ObjectBounds(bounds(value)),
                }
            }

            fn seam(value: wit::PreparationSeam) -> Result<sdk::PreparationSeam, Error> {
                Ok(sdk::PreparationSeam {
                    region_key: key(value.region_key)?,
                    chosen_candidate: ::slicer_ir::SeamPosition {
                        point: point_with_width(value.chosen_candidate.point),
                        wall_index: value.chosen_candidate.wall_index,
                    },
                    scored_candidates: value.scored_candidates.into_iter().map(|candidate| sdk::PreparationScoredSeamCandidate {
                        position: point_with_width(candidate.position), score: candidate.score,
                        reason: match candidate.reason {
                            wit::PreparationSeamReason::Concave => sdk::PreparationSeamReason::Concave,
                            wit::PreparationSeamReason::Aligned => sdk::PreparationSeamReason::Aligned,
                            wit::PreparationSeamReason::UserForced => sdk::PreparationSeamReason::UserForced,
                            wit::PreparationSeamReason::Sharp => sdk::PreparationSeamReason::Sharp,
                        },
                    }).collect(),
                })
            }

            fn support_entry(value: wit::PreparationSupportGeometryEntry) -> Result<sdk::PreparationSupportGeometryEntry, Error> {
                Ok(sdk::PreparationSupportGeometryEntry {
                    key: sdk::PreparationSupportGeometryKey {
                        global_support_layer_index: value.key.global_support_layer_index,
                        object_id: value.key.object_id, region_id: region_id(value.key.region_id)?,
                        variant_chain: chain(value.key.variant_chain),
                    },
                    polygons: polygons(value.polygons),
                })
            }

            fn support_analysis(value: wit::PreparationSupportAnalysisBatch) -> Result<sdk::PreparationSupportAnalysisBatch, Error> {
                Ok(sdk::PreparationSupportAnalysisBatch {
                    candidates: value.candidates.into_iter().map(|candidate| {
                        Ok(sdk::PreparationSupportCandidate {
                            id: candidate.id, geometry: polygons(candidate.geometry),
                            source: sdk::PreparationSupportCandidateSource {
                                object_id: candidate.source.object_id, region_id: region_id(candidate.source.region_id)?,
                                global_layer_index: candidate.source.global_layer_index, z_units: candidate.source.z_units,
                                variant_chain: chain(candidate.source.variant_chain),
                            },
                            enforced: candidate.enforced, blocked: candidate.blocked,
                        })
                    }).collect::<Result<_, Error>>()?,
                    model_occupancy: value.model_occupancy.into_iter().map(support_entry).collect::<Result<_, _>>()?,
                    cantilever_surfaces: value.cantilever_surfaces.into_iter().map(support_entry).collect::<Result<_, _>>()?,
                    termination_surfaces: value.termination_surfaces.into_iter().map(support_entry).collect::<Result<_, _>>()?,
                    support_territory: value.support_territory.into_iter().map(support_entry).collect::<Result<_, _>>()?,
                    shared_settings: value.shared_settings,
                    baseline_feasible_envelope: polygons(value.baseline_feasible_envelope),
                    family_assignments: value.family_assignments.into_iter().map(|assignment| {
                        Ok(sdk::PreparationSupportFamilyAssignment {
                            key: sdk::PreparationSupportSourceKey {
                                object_id: assignment.key.object_id, region_id: region_id(assignment.key.region_id)?,
                                variant_chain: chain(assignment.key.variant_chain),
                            },
                            family_id: assignment.family_id,
                        })
                    }).collect::<Result<_, Error>>()?,
                })
            }

            fn support_geometry(value: wit::PreparationSupportGeometryBatch) -> Result<sdk::PreparationSupportGeometryBatch, Error> {
                Ok(sdk::PreparationSupportGeometryBatch {
                    support_layer_height_mm: value.support_layer_height_mm,
                    support_top_z_distance_mm: value.support_top_z_distance_mm,
                    entries: value.entries.into_iter().map(support_entry).collect::<Result<_, _>>()?,
                })
            }

            fn support_plan(value: wit::PreparationSupportPlanBatch) -> Result<sdk::PreparationSupportPlanBatch, Error> {
                Ok(sdk::PreparationSupportPlanBatch {
                    entries: value.entries.into_iter().map(|entry| {
                        Ok(sdk::PreparationSupportPlanEntry {
                            global_layer_index: entry.global_layer_index, object_id: entry.object_id,
                            region_id: region_id(entry.region_id)?, family_id: entry.family_id,
                            demand_ids: entry.demand_ids, body_ids: entry.body_ids,
                            anchor_layer_index: entry.anchor_layer_index, anchor_z: entry.anchor_z,
                            roles: entry.roles.into_iter().map(|role| sdk::PreparationSupportPlanRoleRegion {
                                role: match role.role {
                                    wit::PreparationSupportPlanRole::SupportBody => sdk::PreparationSupportPlanRole::SupportBody,
                                    wit::PreparationSupportPlanRole::TopInterface => sdk::PreparationSupportPlanRole::TopInterface,
                                    wit::PreparationSupportPlanRole::BaseInterface => sdk::PreparationSupportPlanRole::BaseInterface,
                                    wit::PreparationSupportPlanRole::BottomInterface => sdk::PreparationSupportPlanRole::BottomInterface,
                                    wit::PreparationSupportPlanRole::RaftRelated => sdk::PreparationSupportPlanRole::RaftRelated,
                                },
                                regions: polygons(role.regions),
                            }).collect(),
                            skeleton: entry.skeleton.map(|skeleton| sdk::PreparationSupportPlanSkeleton {
                                points: skeleton.points.into_iter().map(point).collect(), wall_counts: skeleton.wall_counts,
                            }),
                            capabilities: entry.capabilities, provenance: entry.provenance,
                            decline_reason: entry.decline_reason.map(|reason| match reason {
                                wit::PreparationSupportPlanDeclineReason::DeclinedPolicy => sdk::PreparationSupportPlanDeclineReason::DeclinedPolicy,
                                wit::PreparationSupportPlanDeclineReason::NoRoute => sdk::PreparationSupportPlanDeclineReason::NoRoute,
                                wit::PreparationSupportPlanDeclineReason::Blocked => sdk::PreparationSupportPlanDeclineReason::Blocked,
                                wit::PreparationSupportPlanDeclineReason::UnsupportedMode => sdk::PreparationSupportPlanDeclineReason::UnsupportedMode,
                            }),
                            variant_chain: chain(entry.variant_chain),
                        })
                    }).collect::<Result<_, Error>>()?,
                    raft_plan: value.raft_plan.map(|raft| sdk::PreparationRaftPlan {
                        raft_layers: raft.raft_layers, raft_first_layer_density: raft.raft_first_layer_density,
                        base_raft_layers: raft.base_raft_layers, interface_raft_layers: raft.interface_raft_layers,
                    }),
                })
            }

            fn target_source(value: wit::PreparationTargetSource) -> Result<sdk::PreparationTargetSource, Error> {
                Ok(match value {
                    wit::PreparationTargetSource::Model(value) => sdk::PreparationTargetSource::Model {
                        key: key(value.key)?, members: value.members.into_iter().map(key).collect::<Result<_, _>>()?,
                    },
                    wit::PreparationTargetSource::SupportCarrier(value) => sdk::PreparationTargetSource::SupportCarrier {
                        entry_index: value.entry_index, object_id: value.object_id, region_id: region_id(value.region_id)?,
                        variant_chain: chain(value.variant_chain), family: value.family,
                        demand_ids: value.demand_ids, body_ids: value.body_ids, provenance: value.provenance,
                        anchor_layer_index: value.anchor_layer_index,
                    },
                    wit::PreparationTargetSource::Raft(value) => sdk::PreparationTargetSource::Raft {
                        global_layer_index: value.global_layer_index,
                    },
                    wit::PreparationTargetSource::AnchoredStage(value) => sdk::PreparationTargetSource::AnchoredStage {
                        anchor_layer_index: value.anchor_layer_index,
                    },
                })
            }

            fn selected_target(value: wit::PreparationSelectedTarget) -> Result<sdk::PreparationSelectedTarget, Error> {
                Ok(sdk::PreparationSelectedTarget {
                    global_layer_index: value.global_layer_index, stage_id: value.stage_id, invoke: value.invoke,
                    source: target_source(value.source)?, config: super::__slicer_adapt_config_flat(&value.config),
                    held_claims: value.held_claims, authored_coloring: value.authored_coloring,
                    resolved_role_tool: value.resolved_role_tool,
                })
            }

            impl sdk::PrintPreparationRead for Reader {
                fn layer_count(&self) -> Result<u64, Error> {
                    self.0.layer_count().map_err(input_error)
                }
                fn layers(&self, offset: u64, max_items: u64) -> Result<Vec<sdk::PreparationLayer>, Error> {
                    self.0.layers(offset, max_items).map_err(input_error)?.into_iter().map(layer).collect()
                }
                fn regions(&self, layer_index: u32, offset: u64, max_items: u64) -> Result<Vec<sdk::PreparationRegion>, Error> {
                    self.0.regions(layer_index, offset, max_items).map_err(input_error)?.into_iter().map(region).collect()
                }
                fn region_configs(&self, layer_index: u32, offset: u64, max_items: u64) -> Result<Vec<sdk::PreparationRegionConfig>, Error> {
                    self.0.region_configs(layer_index, offset, max_items).map_err(input_error)?.into_iter().map(|value| {
                        Ok(sdk::PreparationRegionConfig { key: key(value.key)?, config: super::__slicer_adapt_config_flat(&value.config) })
                    }).collect()
                }
                fn surface_objects(&self, offset: u64, max_items: u64) -> Result<Option<Vec<sdk::PreparationSurfaceObject>>, Error> {
                    Ok(self.0.surface_objects(offset, max_items).map_err(input_error)?
                        .map(|values| values.into_iter().map(surface_object).collect()))
                }
                fn surface_layers(&self, layer_index: u32, offset: u64, max_items: u64) -> Result<Option<Vec<sdk::PreparationSurfaceLayer>>, Error> {
                    Ok(self.0.surface_layers(layer_index, offset, max_items).map_err(input_error)?
                        .map(|values| values.into_iter().map(surface_layer).collect()))
                }
                fn mesh_objects(&self, offset: u64, max_items: u64) -> Result<Vec<sdk::PreparationMeshObject>, Error> {
                    Ok(self.0.mesh_objects(offset, max_items).map_err(input_error)?.into_iter().map(mesh_object).collect())
                }
                fn mesh_vertices(&self, object_id: &str, offset: u64, max_items: u64) -> Result<Vec<::slicer_ir::Point3>, Error> {
                    Ok(self.0.mesh_vertices(object_id, offset, max_items).map_err(input_error)?.into_iter().map(point).collect())
                }
                fn mesh_triangles(&self, object_id: &str, offset: u64, max_items: u64) -> Result<Vec<(u32, u32, u32)>, Error> {
                    self.0.mesh_triangles(object_id, offset, max_items).map_err(input_error)
                }
                fn mesh_queries(&self, requests: &[sdk::PreparationMeshQuery]) -> Result<Vec<sdk::PreparationMeshQueryResult>, Error> {
                    let requests: Vec<_> = requests.iter().map(mesh_query).collect();
                    Ok(self.0.mesh_queries(&requests).map_err(input_error)?.into_iter().map(mesh_query_result).collect())
                }
                fn seams(&self, layer_index: u32, offset: u64, max_items: u64) -> Result<Option<Vec<sdk::PreparationSeam>>, Error> {
                    self.0.seams(layer_index, offset, max_items).map_err(input_error)?
                        .map(|values| values.into_iter().map(seam).collect()).transpose()
                }
                fn support_analysis(&self, offset: u64, max_items: u64) -> Result<Option<sdk::PreparationSupportAnalysisBatch>, Error> {
                    self.0.support_analysis(offset, max_items).map_err(input_error)?.map(support_analysis).transpose()
                }
                fn support_geometry(&self, offset: u64, max_items: u64) -> Result<Option<sdk::PreparationSupportGeometryBatch>, Error> {
                    self.0.support_geometry(offset, max_items).map_err(input_error)?.map(support_geometry).transpose()
                }
                fn support_plan(&self, offset: u64, max_items: u64) -> Result<Option<sdk::PreparationSupportPlanBatch>, Error> {
                    self.0.support_plan(offset, max_items).map_err(input_error)?.map(support_plan).transpose()
                }
                fn selected_targets(&self, layer_index: u32, offset: u64, max_items: u64) -> Result<Vec<sdk::PreparationSelectedTarget>, Error> {
                    self.0.selected_targets(layer_index, offset, max_items).map_err(input_error)?.into_iter().map(selected_target).collect()
                }
            }
        }
    }
}

/// Convert only the optional public diagnostic DTO into canonical imported types.
fn preparation_projection_glue() -> TokenStream2 {
    quote! {
        mod __slicer_preparation_projection {
            use super::slicer::layer_preparation::preparation_types as wit;
            use super::slicer::types::geometry as geo;
            use ::slicer_sdk::preparation as sdk;

            pub(super) fn error(error: wit::PreparationProjectionError) -> sdk::PreparationProjectionError {
                use wit::PreparationProjectionError as W;
                use sdk::PreparationProjectionError as S;
                match error {
                    W::AccessDenied => S::AccessDenied,
                    W::NotRequested => S::NotRequested,
                    W::UndeclaredView => S::UndeclaredView,
                    W::DuplicateScene => S::DuplicateScene,
                    W::MissingScene => S::MissingScene,
                    W::InvalidReference => S::InvalidReference,
                    W::InvalidShape => S::InvalidShape,
                    W::InvalidCoordinate => S::InvalidCoordinate,
                    W::ArithmeticOverflow => S::ArithmeticOverflow,
                    W::PoisonedOutput => S::PoisonedOutput,
                }
            }

            fn point(p: &::slicer_ir::Point2) -> geo::Point2 { geo::Point2 { x: p.x, y: p.y } }
            fn polygon(p: &::slicer_ir::Polygon) -> geo::Polygon {
                geo::Polygon { points: p.points.iter().map(point).collect() }
            }
            pub(super) fn scene(scene: &sdk::PreparationProjectionScene) -> wit::PreparationProjectionScene {
                use sdk::PreparationProjectionGeometry as S;
                use wit::PreparationProjectionGeometry as W;
                wit::PreparationProjectionScene {
                    scene_id: scene.scene_id.clone(), view: scene.view.clone(), classes: scene.classes.clone(),
                    primitives: scene.primitives.iter().map(|p| wit::PreparationProjectionPrimitive {
                        id: p.id.clone(), global_layer_index: p.global_layer_index, class: p.class.clone(), label: p.label.clone(),
                        geometry: match &p.geometry {
                            S::Point(p) => W::Point(point(p)),
                            S::Polyline(p) => W::Polyline(p.iter().map(point).collect()),
                            S::Polygon { polygon: p, filled } => W::Polygon(wit::PreparationProjectionPolygon {
                                polygon: geo::ExPolygon { contour: polygon(&p.contour), holes: p.holes.iter().map(polygon).collect() },
                                filled: *filled,
                            }),
                        },
                    }).collect(),
                }
            }

            pub(super) fn output(sink: wit::PreparationProjectionOutput) -> sdk::PreparationProjectionOutput {
                let sink = ::std::rc::Rc::new(sink);
                let views = sink.clone();
                sdk::PreparationProjectionOutput::from_callbacks(
                    move || views.requested_views().map_err(error),
                    move |value| sink.publish(&scene(value)).map_err(error),
                )
            }
        }
    }
}

/// Add preparation and lazy call-local plan access to the same component that
/// implements the unchanged ordinary stage interface.
fn build_preparation_glue(self_ty: &syn::Type, component: &str, preparation: bool) -> TokenStream2 {
    if !preparation {
        return quote! {};
    }
    let component = syn::Ident::new(component, proc_macro2::Span::call_site());
    let profile_install = profile_install_stmt();
    let input_glue = preparation_input_glue();
    let projection_glue = preparation_projection_glue();
    quote! {
        #input_glue
        #projection_glue

        fn __slicer_preparation_configuration() -> ::std::sync::MutexGuard<
            'static,
            ::slicer_sdk::preparation::PreparationConfiguration,
        > {
            static __SLICER_PREPARATION_CONFIGURED: ::std::sync::OnceLock<
                ::std::sync::Mutex<::slicer_sdk::preparation::PreparationConfiguration>,
            > = ::std::sync::OnceLock::new();
            __SLICER_PREPARATION_CONFIGURED
                .get_or_init(|| {
                    ::std::sync::Mutex::new(
                        ::slicer_sdk::preparation::PreparationConfiguration::default(),
                    )
                })
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        }

        impl Guest for #component {
            fn configure_preparation(config: ConfigView) -> Result<(), ModuleError> {
                #profile_install
                __slicer_preparation_configuration()
                    .configure(|| {
                        let config = __slicer_adapt_config(&config);
                        <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&config)
                            .map(|_| ())
                    })
                    .map_err(__slicer_error_out)
            }
        }

        fn __slicer_preparation_error(
            error: slicer::layer_preparation::preparation_types::PreparationError,
        ) -> ::slicer_sdk::preparation::PreparationError {
            use slicer::layer_preparation::preparation_types::PreparationError as Wit;
            use ::slicer_sdk::preparation::PreparationError as Sdk;
            match error {
                Wit::NotReady => Sdk::NotReady,
                Wit::InvalidName => Sdk::InvalidName,
                Wit::DuplicateName => Sdk::DuplicateName,
                Wit::PoisonedOutput => Sdk::PoisonedOutput,
                Wit::RangeError => Sdk::RangeError,
                Wit::ArithmeticOverflow => Sdk::ArithmeticOverflow,
                Wit::AccessDenied => Sdk::AccessDenied,
            }
        }

        fn __slicer_with_prepared_plan<R>(body: impl FnOnce() -> R) -> R {
            ::slicer_sdk::preparation::with_prepared_plan(
                || {
                    let view = slicer::layer_preparation::plan_access::current()
                        .map_err(__slicer_preparation_error)?;
                    Ok(::slicer_sdk::preparation::PreparedPlanCallbacks::new(move |name| {
                        view.open(name).map_err(__slicer_preparation_error).map(|piece| {
                            piece.map(|piece| {
                                let piece = ::std::rc::Rc::new(piece);
                                let len_piece = piece.clone();
                                ::slicer_sdk::preparation::PreparedPieceCallbacks::new(
                                    move || len_piece.len(),
                                    move |offset, max_bytes| piece.read(offset, max_bytes)
                                        .map_err(__slicer_preparation_error),
                                )
                            })
                        })
                    }))
                },
                body,
            )
        }

        impl exports::slicer::layer_preparation::prepare::Guest for #component {
            fn prepare_print(
                input: slicer::layer_preparation::preparation_types::PrintPreparationInput,
                output: slicer::layer_preparation::preparation_types::PreparedPlanOutput,
            ) -> Result<(), ModuleError> {
                #profile_install
                // Older pilot drivers do not call the private initialization
                // export. They retain their empty-config behavior; production
                // ingestion has already initialized this instance's hook.
                __slicer_preparation_configuration()
                    .defaulted(|| {
                        <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(
                            &::slicer_ir::ConfigView::default(),
                        )
                        .map(|_| ())
                    })
                    .map_err(__slicer_error_out)?;
                let reader = ::std::sync::Arc::new(__slicer_preparation_input::Reader(input));
                let fixture_reader = reader.clone();
                let input = ::slicer_sdk::preparation::PrintPreparationInput::from_host_input_with_fixture(
                    reader,
                    move |offset, max_bytes| fixture_reader.0.read_fixture(offset, max_bytes)
                        .map_err(__slicer_preparation_error),
                );
                let output = ::std::rc::Rc::new(output);
                let projection = output.clone();
                let mut output = ::slicer_sdk::preparation::PreparedPlanOutput::from_callbacks(
                    move |name, bytes| output.put(name, bytes).map_err(__slicer_preparation_error),
                    move || projection.projection()
                        .map(|sink| sink.map(__slicer_preparation_projection::output))
                        .map_err(__slicer_preparation_projection::error),
                );
                let result = <#self_ty as ::slicer_sdk::preparation::LayerPreparation>::prepare_print(
                    &input, &mut output,
                );
                output.complete(result).map_err(__slicer_error_out)
            }
        }
    }
}

fn prepared_stage_arm(arm: TokenStream2, preparation: bool) -> TokenStream2 {
    if preparation {
        quote! { __slicer_with_prepared_plan(|| { #arm }) }
    } else {
        arm
    }
}

/// Emit the `wit_bindgen`-backed component export glue for the postpass
/// world (`PostPass::TextPostProcess` + `PostPass::GCodePostProcess`).
/// Only compiled on `wasm32`.
///
/// Per packet 163, the postpass tier is split into two per-stage packages
/// (`slicer:postpass-gcode-postprocess@1.0.0` and
/// `slicer:postpass-text-postprocess@1.0.0`), each with its own world. The
/// `PostPass::GCodePostProcess` glue: binds the
/// `slicer:postpass-gcode-postprocess/gcode-postprocess-module` world and
/// routes into the user's `PostpassModule::run_gcode_postprocess`.
fn build_postpass_gcode_glue(self_ty: &syn::Type) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/postpass-gcode-postprocess/postpass-gcode-postprocess.wit"
    );

    let preamble = emit_world_preamble("gcode-postprocess-module", "gcode_postprocess", wit_inline);
    let profile_install = profile_install_stmt();

    let wit_role_to_sdk = role_wit_to_ir_tokens(
        &format_ident!("__slicer_wit_role_to_sdk"),
        quote!(ExtrusionRole),
    );
    let sdk_role_to_wit = role_ir_to_wit_tokens(
        &format_ident!("__slicer_sdk_role_to_wit"),
        quote!(ExtrusionRole),
    );

    let gcode_arm = quote! {
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::PostpassModule>::from_config(&ir_config) {
            Ok(m) => m,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_commands: ::std::vec::Vec<::slicer_sdk::postpass_types::GcodeCommand> =
            commands.iter().map(__slicer_adapt_postpass_command).collect();
        let mut sdk_builder = ::slicer_sdk::postpass_builders::GcodeOutputBuilder::new();
        let out = <#self_ty as ::slicer_sdk::traits::PostpassModule>::run_gcode_postprocess(
            &module, &sdk_commands, &mut sdk_builder, &ir_config,
        );
        match out {
            Ok(()) => {
                __slicer_drain_postpass_gcode(&sdk_builder, &output);
                Ok(())
            }
            Err(e) => Err(__slicer_error_out(e)),
        }
    };

    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_postpass_gcode_world_export {
            use super::#self_ty;
            // Per packet 163: the postpass tier is now a per-stage package
            // (`slicer:postpass-gcode-postprocess@1.0.0`). The bindgen
            // output namespacing puts `GcodeCommand` / `GcodeMoveCmd` /
            // `GcodeOutputBuilder` / `RetractMode` under
            // `slicer::postpass_gcode_postprocess::gcode_postprocess_types`
            // rather than at the world root. Re-export the short names
            // here so the body below (which is a verbatim port of the
            // pre-163 monomorphic `world-postpass` glue) still resolves.
            use slicer::postpass_gcode_postprocess::gcode_postprocess_types::{
                GcodeCommand, GcodeFanSpeedCmd, GcodeMoveCmd, GcodeOutputBuilder,
                GcodeRetractCmd, GcodeTemperatureCmd, GcodeToolChangeCmd, RetractMode,
            };
            use slicer::types::geometry::ExtrusionRole;
            // Per packet 163: the `Guest` trait moved from the world root
            // to `exports::slicer::postpass_gcode_postprocess::gcode_postprocess::Guest`
            // (interface-grouped exports). Use the fully-qualified path on
            // the `impl` line below; AC-6 asserts on the literal text.
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;

            #preamble

            #wit_role_to_sdk
            #sdk_role_to_wit

            fn __slicer_retract_mode_ir_to_wit(mode: &::slicer_ir::RetractMode) -> RetractMode {
                match mode {
                    ::slicer_ir::RetractMode::Gcode => RetractMode::Gcode,
                    ::slicer_ir::RetractMode::Firmware => RetractMode::Firmware,
                }
            }

            fn __slicer_retract_mode_wit_to_ir(mode: &RetractMode) -> ::slicer_ir::RetractMode {
                match mode {
                    RetractMode::Gcode => ::slicer_ir::RetractMode::Gcode,
                    RetractMode::Firmware => ::slicer_ir::RetractMode::Firmware,
                }
            }

            fn __slicer_adapt_postpass_command(command: &GcodeCommand) -> ::slicer_sdk::postpass_types::GcodeCommand {
                match command {
                    GcodeCommand::Move(cmd) => ::slicer_sdk::postpass_types::GcodeCommand::Move {
                        x: cmd.x,
                        y: cmd.y,
                        z: cmd.z,
                        e: cmd.e,
                        f: cmd.f,
                        role: __slicer_wit_role_to_sdk(&cmd.role),
                    },
                    GcodeCommand::Retract(cmd) => ::slicer_sdk::postpass_types::GcodeCommand::Retract {
                        length: cmd.length,
                        speed: cmd.speed,
                        mode: __slicer_retract_mode_wit_to_ir(&cmd.mode),
                    },
                    GcodeCommand::Unretract(cmd) => ::slicer_sdk::postpass_types::GcodeCommand::Unretract {
                        length: cmd.length,
                        speed: cmd.speed,
                        mode: __slicer_retract_mode_wit_to_ir(&cmd.mode),
                    },
                    GcodeCommand::FanSpeed(cmd) => ::slicer_sdk::postpass_types::GcodeCommand::FanSpeed {
                        value: cmd.value,
                    },
                    GcodeCommand::Temperature(cmd) => ::slicer_sdk::postpass_types::GcodeCommand::Temperature {
                        tool: cmd.tool,
                        celsius: cmd.celsius,
                        wait: cmd.wait,
                    },
                    GcodeCommand::ToolChange(cmd) => ::slicer_sdk::postpass_types::GcodeCommand::ToolChange {
                        after_entity_index: cmd.after_entity_index,
                        from: cmd.from_tool,
                        to: cmd.to_tool,
                    },
                    GcodeCommand::Comment(text) => ::slicer_sdk::postpass_types::GcodeCommand::Comment {
                        text: text.clone(),
                    },
                    GcodeCommand::Raw(text) => ::slicer_sdk::postpass_types::GcodeCommand::Raw {
                        text: text.clone(),
                    },
                }
            }

            fn __slicer_drain_postpass_gcode(
                sdk: &::slicer_sdk::postpass_builders::GcodeOutputBuilder,
                wit: &GcodeOutputBuilder,
            ) {
                for cmd in sdk.commands() {
                    match cmd {
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(
                            ::slicer_sdk::postpass_types::GcodeCommand::Move { x, y, z, e, f, role }
                        ) => {
                            let wit_cmd = GcodeMoveCmd {
                                x: *x,
                                y: *y,
                                z: *z,
                                e: *e,
                                f: *f,
                                role: __slicer_sdk_role_to_wit(role),
                            };
                            let _ = wit.push_move(&wit_cmd);
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(
                            ::slicer_sdk::postpass_types::GcodeCommand::Retract { length, speed, mode }
                        ) => {
                            let _ = wit.push_retract(*length, *speed, __slicer_retract_mode_ir_to_wit(mode));
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(
                            ::slicer_sdk::postpass_types::GcodeCommand::Unretract { length, speed, mode }
                        ) => {
                            let _ = wit.push_unretract(*length, *speed, __slicer_retract_mode_ir_to_wit(mode));
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(
                            ::slicer_sdk::postpass_types::GcodeCommand::FanSpeed { value }
                        ) => {
                            let _ = wit.push_fan_speed(*value);
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(
                            ::slicer_sdk::postpass_types::GcodeCommand::Temperature { tool, celsius, wait }
                        ) => {
                            let _ = wit.push_temperature(*tool, *celsius, *wait);
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(
                            ::slicer_sdk::postpass_types::GcodeCommand::ToolChange { after_entity_index, from, to }
                        ) => {
                            let _ = wit.push_tool_change(*after_entity_index, *from, *to);
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(
                            ::slicer_sdk::postpass_types::GcodeCommand::Comment { text }
                        ) => {
                            let _ = wit.push_comment(text);
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(
                            ::slicer_sdk::postpass_types::GcodeCommand::Raw { text }
                        ) => {
                            let _ = wit.push_raw(text);
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(
                            ::slicer_sdk::postpass_types::GcodeCommand::ExtrusionMode { absolute }
                        ) => {
                            let _ = wit.push_raw(&if *absolute { "M82\n".to_string() } else { "M83\n".to_string() });
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::ZHop { after_entity_index, hop_height } => {
                            let _ = wit.push_z_hop(*after_entity_index, *hop_height);
                        }
                    }
                }
            }

            struct __SlicerPostpassGcodeComponent;

            impl exports::slicer::postpass_gcode_postprocess::gcode_postprocess::Guest for __SlicerPostpassGcodeComponent {
                fn run(
                    commands: Vec<GcodeCommand>,
                    output: GcodeOutputBuilder,
                    config: ConfigView,
                ) -> Result<(), ModuleError> {
                    #profile_install
                    #gcode_arm
                }
            }

            export!(__SlicerPostpassGcodeComponent);
        }
    }
}

/// `PostPass::TextPostProcess` glue: binds the
/// `slicer:postpass-text-postprocess/text-postprocess-module` world and
/// routes into the user's `PostpassModule::run_text_postprocess`.
fn build_postpass_text_glue(self_ty: &syn::Type) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/postpass-text-postprocess/postpass-text-postprocess.wit"
    );

    let preamble = emit_world_preamble("text-postprocess-module", "text_postprocess", wit_inline);
    let profile_install = profile_install_stmt();

    let text_arm = quote! {
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::PostpassModule>::from_config(&ir_config) {
            Ok(m) => m,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let out = <#self_ty as ::slicer_sdk::traits::PostpassModule>::run_text_postprocess(
            &module, &gcode_text, &ir_config,
        );
        match out {
            Ok(s) => Ok(s),
            Err(e) => Err(__slicer_error_out(e)),
        }
    };

    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_postpass_text_world_export {
            use super::#self_ty;
            // Per packet 163: the postpass tier is now a per-stage package.
            // The bindgen output namespacing puts `ConfigView` /
            // `ModuleError` under the imported dep interfaces rather than
            // at the world root. Re-import the short names so the body
            // below resolves.
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;

            #preamble

            struct __SlicerPostpassTextComponent;

            impl exports::slicer::postpass_text_postprocess::text_postprocess::Guest for __SlicerPostpassTextComponent {
                fn run(
                    gcode_text: String,
                    config: ConfigView,
                ) -> Result<String, ModuleError> {
                    #profile_install
                    #text_arm
                }
            }

            export!(__SlicerPostpassTextComponent);
        }
    }
}

/// Emit the `wit_bindgen`-backed component export glue for the
/// finalization world (`PostPass::LayerFinalization`). Routes into the
/// user's `FinalizationModule::run_finalization` trait method with the
/// typed `ConfigView` pre-filtered and adapted. Resource-level deep
/// copy of `LayerCollectionView` / `FinalizationOutputBuilder` is a
/// follow-on polish; the SDK trait sees well-typed (possibly empty)
/// SDK values and its `Result<(), ModuleError>` return round-trips.
fn build_finalization_world_glue(self_ty: &syn::Type) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/finalization-layer-finalization/finalization-layer-finalization.wit"
    );

    let preamble = emit_world_preamble(
        "layer-finalization-module",
        "layer_finalization",
        wit_inline,
    );
    let profile_install = profile_install_stmt();

    let role_wit_to_ir = role_wit_to_ir_tokens(
        &format_ident!("__slicer_role_wit_to_ir"),
        quote!(ExtrusionRole),
    );
    let role_ir_to_wit = role_ir_to_wit_tokens(
        &format_ident!("__slicer_role_ir_to_wit"),
        quote!(ExtrusionRole),
    );

    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_finalization_world_export {
            // Per packet 163: the finalization tier is now a per-stage
            // package (`slicer:finalization-layer-finalization@1.0.0`).
            // The bindgen output namespacing puts the resource and
            // record types under
            // `slicer::finalization_layer_finalization::layer_finalization_types`
            // rather than at the world root. Re-export the short names
            // here so the body below (a verbatim port of the pre-163
            // monomorphic `world-finalization` glue) still resolves.
            use slicer::finalization_layer_finalization::layer_finalization_types::{
                AnnotationKind, AnnotationView, EntityMutation, FinalizationOutputBuilder,
                LayerCollectionView, PaintValue as __SlicerFinPaintValue, PrintEntityView,
                RegionKey, RetractModeView, SortKey, SyntheticLayerData, ToolChangeView, ZHopView,
            };

            /// IR→WIT finalization region key. The chain goes through
            /// `slicer_sdk::paint_wire`, so a `Custom` value is a fatal
            /// code-12 error exactly as on the native leg.
            fn __slicer_fin_region_key_to_wit(
                key: &::slicer_ir::RegionKey,
            ) -> ::std::result::Result<RegionKey, ::slicer_sdk::error::ModuleError> {
                Ok(RegionKey {
                    layer_index: key.global_layer_index,
                    object_id: key.object_id.clone(),
                    region_id: key.region_id.to_string(),
                    variant_chain: ::slicer_sdk::paint_wire::wire_variant_chain(&key.variant_chain)?
                        .into_iter()
                        .map(|(semantic, value)| {
                            let value = match value {
                                ::slicer_sdk::paint_wire::WirePaintValue::Flag(v) => __SlicerFinPaintValue::Flag(v),
                                ::slicer_sdk::paint_wire::WirePaintValue::Scalar(v) => __SlicerFinPaintValue::Scalar(v),
                                ::slicer_sdk::paint_wire::WirePaintValue::ToolIndex(v) => __SlicerFinPaintValue::ToolIndex(v),
                            };
                            (semantic, value)
                        })
                        .collect(),
                })
            }

            /// WIT→IR finalization variant chain, order preserved.
            fn __slicer_fin_chain_to_ir(
                chain: ::std::vec::Vec<(::std::string::String, __SlicerFinPaintValue)>,
            ) -> ::std::vec::Vec<(::std::string::String, ::slicer_ir::PaintValue)> {
                chain
                    .into_iter()
                    .map(|(semantic, value)| {
                        let value = match value {
                            __SlicerFinPaintValue::Flag(v) => ::slicer_ir::PaintValue::Flag(v),
                            __SlicerFinPaintValue::Scalar(v) => ::slicer_ir::PaintValue::Scalar(v),
                            __SlicerFinPaintValue::ToolIndex(v) => ::slicer_ir::PaintValue::ToolIndex(v),
                        };
                        (semantic, value)
                    })
                    .collect()
            }
            // Per packet 163: the `Guest` trait moved from the world root
            // to `exports::slicer::finalization_layer_finalization::layer_finalization::Guest`
            // (interface-grouped exports). Re-import the short name here
            // so the `impl Guest for __SlicerFinalizationComponent` body
            // below still resolves.
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            use slicer::types::geometry::{ExtrusionPath3d, ExtrusionRole};
            // Intentionally do NOT `use super::*;` — the user's module
            // may have imported types (e.g. `slicer_ir::Point3WithWidth`)
            // that would collide with the wit-bindgen-generated names.
            // Bring in only the user's module type.
            use super::#self_ty;

            #preamble

            // Unlike the prepass world, `wit_bindgen::generate!` does not
            // emit a flat top-level alias for the finalization world's
            // `point3-with-width`, so bring it into scope explicitly.
            // With Option A (nested-package), geometry lives in slicer:types.
            use self::slicer::types::geometry::Point3WithWidth;

            struct __SlicerFinalizationComponent;

            #role_wit_to_ir
            #role_ir_to_wit

            fn __slicer_path_ir_to_wit(p: &::slicer_ir::ExtrusionPath3D) -> ExtrusionPath3d {
                ExtrusionPath3d {
                    points: p
                        .points
                        .iter()
                        .map(|pt| Point3WithWidth {
                            x: pt.x,
                            y: pt.y,
                            z: pt.z,
                            width: pt.width,
                            flow_factor: pt.flow_factor,
                            overhang_quartile: pt.overhang_quartile,
                            dist_to_top_mm: 0.0,
                            overhang_distance_mm: pt.overhang_distance_mm,
                        })
                        .collect(),
                    role: __slicer_role_ir_to_wit(&p.role),
                    speed_factor: p.speed_factor,
                    tool_index: p.tool_index,
                    order_lock: p.order_lock,
                }
            }

            fn __slicer_path_wit_to_ir(p: &ExtrusionPath3d) -> ::slicer_ir::ExtrusionPath3D {
                ::slicer_ir::ExtrusionPath3D {
                    points: p
                        .points
                        .iter()
                        .map(|pt| ::slicer_ir::Point3WithWidth {
                            x: pt.x,
                            y: pt.y,
                            z: pt.z,
                            width: pt.width,
                            flow_factor: pt.flow_factor,
                            overhang_quartile: pt.overhang_quartile,
                            dist_to_top_mm: 0.0,
                            overhang_distance_mm: pt.overhang_distance_mm,
                        })
                        .collect(),
                    role: __slicer_role_wit_to_ir(&p.role),
                    speed_factor: p.speed_factor,
                    tool_index: p.tool_index,
                    order_lock: p.order_lock,
                }
            }

            fn __slicer_parse_region_id(raw: &str) -> Result<u64, ::std::string::String> {
                ::slicer_ir::parse_canonical_region_id(raw).map_err(|error| error.to_string())
            }

            impl exports::slicer::finalization_layer_finalization::layer_finalization::Guest for __SlicerFinalizationComponent {
                fn run(
                    layers: Vec<LayerCollectionView>,
                    output: FinalizationOutputBuilder,
                    config: ConfigView,
                ) -> Result<(), ModuleError> {
                    #profile_install
                    let ir_config = __slicer_adapt_config(&config);
                    let module = match <#self_ty as ::slicer_sdk::traits::FinalizationModule>::from_config(&ir_config) {
                        Ok(m) => m,
                        Err(e) => return Err(__slicer_error_out(e)),
                    };

                    // ── Lazy input view construction ─────────────
                    // Build one SDK `LayerCollectionView` per incoming
                    // wit-bindgen resource handle without eagerly pulling
                    // `ordered_entities()` across WIT. Only layers whose
                    // `ordered_entities()` is actually read by the module
                    // cross the WIT boundary; any malformed region-id error
                    // surfaced during lazy load is recorded and returned
                    // fail-closed immediately after `run_finalization`.
                    let lazy_parse_error: ::std::rc::Rc<
                        ::std::cell::RefCell<::std::option::Option<ModuleError>>,
                    > = ::std::rc::Rc::new(::std::cell::RefCell::new(::std::option::Option::None));
                    let mut sdk_layers: ::std::vec::Vec<::slicer_sdk::traits::LayerCollectionView> =
                        ::std::vec::Vec::with_capacity(layers.len());
                    for wit_layer in layers.into_iter() {
                        let layer_index = wit_layer.layer_index();
                        let z = wit_layer.z();
                        let entity_count = wit_layer.entity_count();
                        let tool_changes: ::std::vec::Vec<::slicer_ir::ToolChange> = wit_layer
                            .tool_changes()
                            .into_iter()
                            .map(|tc| ::slicer_ir::ToolChange {
                                after_entity_index: tc.after_entity_index,
                                from_tool: tc.from_tool,
                                to_tool: tc.to_tool,
                            })
                            .collect();
                        let z_hops: ::std::vec::Vec<::slicer_ir::ZHop> = wit_layer
                            .z_hops()
                            .into_iter()
                            .map(|hop| ::slicer_ir::ZHop {
                                after_entity_index: hop.after_entity_index,
                                hop_height: hop.hop_height,
                            })
                            .collect();
                        let travel_moves: ::std::vec::Vec<::slicer_ir::TravelMove> = wit_layer
                            .travel_moves()
                            .into_iter()
                            .map(|travel| ::slicer_ir::TravelMove {
                                entity_id: travel.entity_id,
                                x: travel.x,
                                y: travel.y,
                                z: travel.z,
                                f: travel.f,
                            })
                            .collect();
                        let retracts: ::std::vec::Vec<::slicer_ir::TravelRetract> = wit_layer
                            .retracts()
                            .into_iter()
                            .map(|retract| ::slicer_ir::TravelRetract {
                                after_entity_index: retract.after_entity_index,
                                length: retract.length,
                                speed: retract.speed,
                                is_unretract: retract.is_unretract,
                                mode: match retract.mode {
                                    RetractModeView::Gcode => ::slicer_ir::RetractMode::Gcode,
                                    RetractModeView::Firmware => ::slicer_ir::RetractMode::Firmware,
                                },
                            })
                            .collect();
                        let speed_profiles: ::std::vec::Vec<::slicer_ir::EntitySpeedProfile> =
                            wit_layer
                                .speed_profiles()
                                .into_iter()
                                .map(|profile| ::slicer_ir::EntitySpeedProfile {
                                    entity_id: profile.entity_id,
                                    factors: profile.factors,
                                })
                                .collect();
                        let annotations: ::std::vec::Vec<::slicer_ir::LayerAnnotation> = wit_layer
                            .annotations()
                            .into_iter()
                            .map(|annotation| ::slicer_ir::LayerAnnotation {
                                after_entity_index: annotation.after_entity_index,
                                kind: match annotation.kind {
                                    AnnotationKind::Comment(text) => {
                                        ::slicer_ir::LayerAnnotationKind::Comment(text)
                                    }
                                    AnnotationKind::Raw(text) => {
                                        ::slicer_ir::LayerAnnotationKind::Raw(text)
                                    }
                                },
                            })
                            .collect();
                        let err_slot = ::std::rc::Rc::clone(&lazy_parse_error);
                        sdk_layers.push(::slicer_sdk::traits::LayerCollectionView::new_lazy(
                            layer_index,
                            z,
                            entity_count,
                            tool_changes,
                            z_hops,
                            move || {
                                let raw_entities = wit_layer.ordered_entities();
                                let mut ordered_entities: ::std::vec::Vec<::slicer_ir::PrintEntity> =
                                    ::std::vec::Vec::with_capacity(raw_entities.len());
                                for entity in raw_entities.into_iter() {
                                    let region_id = match __slicer_parse_region_id(&entity.region_key.region_id) {
                                        Ok(region_id) => region_id,
                                        Err(reason) => {
                                            let mut slot = err_slot.borrow_mut();
                                            if slot.is_none() {
                                                *slot = ::std::option::Option::Some(ModuleError {
                                                    code: 1,
                                                    message: format!(
                                                        "finalization input region '{}'/'{}' has invalid region-id: {}",
                                                        entity.region_key.object_id,
                                                        entity.region_key.region_id,
                                                        reason,
                                                    ),
                                                    fatal: true,
                                                });
                                            }
                                            return ::std::vec::Vec::new();
                                        }
                                    };

                                    ordered_entities.push(::slicer_ir::PrintEntity {
                                        entity_id: entity.entity_id,
                                        path: __slicer_path_wit_to_ir(&entity.path),
                                        role: __slicer_role_wit_to_ir(&entity.role),
                                        tool_index: entity.tool_index,
                                        region_key: ::slicer_ir::RegionKey {
                                            global_layer_index: entity.region_key.layer_index,
                                            object_id: entity.region_key.object_id,
                                            region_id,
                                            variant_chain: __slicer_fin_chain_to_ir(entity.region_key.variant_chain),
                                        },
                                        topo_order: entity.topo_order,
                                    });
                                }
                                ordered_entities
                            },
                        )
                        .with_motion_data(travel_moves, retracts, speed_profiles, annotations));
                    }

                    let wit_output = ::std::rc::Rc::new(output);
                    let wit_output_for_config = ::std::rc::Rc::clone(&wit_output);
                    let mut sdk_output = ::slicer_sdk::traits::FinalizationOutputBuilder::new()
                        .with_region_config_resolver(move |key: &::slicer_ir::RegionKey| {
                            let wit_key = __slicer_fin_region_key_to_wit(key).ok()?;
                            wit_output_for_config
                                .config_for_region(&wit_key)
                                .map(|view| __slicer_adapt_config_flat(&view))
                        });
                    let out = <#self_ty as ::slicer_sdk::traits::FinalizationModule>::run_finalization(
                        &module, &sdk_layers, &mut sdk_output, &ir_config,
                    );
                    if let ::std::option::Option::Some(parse_err) = lazy_parse_error.borrow_mut().take() {
                        return Err(parse_err);
                    }

                    // ── Output drain-back ──────────────────────────
                    // Every entity push / synthetic layer insert that
                    // ran through the SDK builder must be replayed
                    // through the wit-bindgen builder resource so the
                    // host can apply it to the downstream layer
                    // collection (docs/03 world-finalization.wit
                    // §finalization-output-builder). Order is
                    // preserved: entity pushes first in SDK-emission
                    // order, then synthetic-layer inserts.
                    // Drain ALL pushes via priority_pushes() so that explicit priorities
                    // (e.g. top-surface-ironing's priority=6000) are forwarded across the
                    // WIT boundary. entity_pushes() is NOT iterated here to avoid
                    // double-replay (all pushes, including legacy priority=0 ones, appear
                    // in priority_pushes()).
                    for (layer_index, path, tool_index, region_key, priority) in sdk_output.priority_pushes() {
                        let wit_path = __slicer_path_ir_to_wit(path);
                        let wit_region_key = match __slicer_fin_region_key_to_wit(region_key) {
                            Ok(key) => key,
                            Err(e) => return Err(__slicer_error_out(e)),
                        };
                        let _ = wit_output.push_entity_with_priority(layer_index, &wit_path, tool_index, &wit_region_key, priority);
                    }
                    for op in sdk_output.merge_ops() {
                        match op {
                            ::slicer_sdk::traits::MergeOp::ModifyEntity { layer, entity_id, mutation } => {
                                let wit_mutation = match mutation {
                                    ::slicer_sdk::traits::EntityMutation::SetSpeedFactor(v) => EntityMutation::SetSpeedFactor(*v),
                                    ::slicer_sdk::traits::EntityMutation::SetFlowFactor(v) => EntityMutation::SetFlowFactor(*v),
                                    // Vec<f32> is not Copy: clone rather than deref.
                                    ::slicer_sdk::traits::EntityMutation::SetPointSpeedFactors(v) => EntityMutation::SetPointSpeedFactors(v.clone()),
                                    ::slicer_sdk::traits::EntityMutation::SetPathPoints(v) => EntityMutation::SetPathPoints(
                                        v.iter()
                                            .map(|pt| Point3WithWidth {
                                                x: pt.x,
                                                y: pt.y,
                                                z: pt.z,
                                                width: pt.width,
                                                flow_factor: pt.flow_factor,
                                                overhang_quartile: pt.overhang_quartile,
                                                dist_to_top_mm: pt.dist_to_top_mm,
                                                overhang_distance_mm: pt.overhang_distance_mm,
                                            })
                                            .collect(),
                                    ),
                                    ::slicer_sdk::traits::EntityMutation::SetContouredPathPoints(v) => EntityMutation::SetContouredPathPoints(
                                        v.iter()
                                            .map(|pt| Point3WithWidth {
                                                x: pt.x,
                                                y: pt.y,
                                                z: pt.z,
                                                width: pt.width,
                                                flow_factor: pt.flow_factor,
                                                overhang_quartile: pt.overhang_quartile,
                                                dist_to_top_mm: pt.dist_to_top_mm,
                                                overhang_distance_mm: pt.overhang_distance_mm,
                                            })
                                            .collect(),
                                    ),
                                };
                                // Packet 189: `entity-mutation` now carries a
                                // `list<f32>` payload, so wit-bindgen generates a
                                // by-reference parameter here (it is no longer Copy).
                                let _ = wit_output.modify_entity(*layer, *entity_id, &wit_mutation);
                            }
                            ::slicer_sdk::traits::MergeOp::SortLayer { layer, key } => {
                                let wit_key = match key {
                                    ::slicer_sdk::traits::SortKey::ByPriorityAndEntityId => SortKey::ByPriorityAndEntityId,
                                    ::slicer_sdk::traits::SortKey::ByEntityId => SortKey::ByEntityId,
                                    ::slicer_sdk::traits::SortKey::ByObjectIdThenPriority => SortKey::ByObjectIdThenPriority,
                                };
                                let _ = wit_output.sort_layer_by(*layer, wit_key);
                            }
                            ::slicer_sdk::traits::MergeOp::InsertSynthLayer { idx, data } => {
                                let wit_paths: ::std::vec::Vec<ExtrusionPath3d> =
                                    data.paths.iter().map(__slicer_path_ir_to_wit).collect();
                                let wit_data = SyntheticLayerData { z: data.z, paths: wit_paths };
                                let _ = wit_output.insert_synthetic_layer_after(*idx, &wit_data);
                            }
                            ::slicer_sdk::traits::MergeOp::InsertEntityAt { layer, position, path, tool_index, region_key } => {
                                let wit_path = __slicer_path_ir_to_wit(path);
                                let wit_region_key = match __slicer_fin_region_key_to_wit(region_key) {
                                    Ok(key) => key,
                                    Err(e) => return Err(__slicer_error_out(e)),
                                };
                                let _ = wit_output.insert_entity_at(*layer, *position, &wit_path, *tool_index, &wit_region_key);
                            }
                            ::slicer_sdk::traits::MergeOp::SetEntityOrder { layer, items } => {
                                let wit_items: ::std::vec::Vec<(u32, bool)> = items.iter().copied().collect();
                                let _ = wit_output.set_entity_order(*layer, &wit_items);
                            }
                        }
                    }
                    for (z, paths) in sdk_output.synthetic_layers() {
                        let wit_paths: ::std::vec::Vec<ExtrusionPath3d> =
                            paths.iter().map(__slicer_path_ir_to_wit).collect();
                        let _ = wit_output.insert_synthetic_layer(*z, &wit_paths);
                    }
                    // Ticket 47: replay the annotation stream (comment/raw)
                    // across the WIT boundary — `push_fan_speed` /
                    // `push_annotation` on the SDK builder previously had no
                    // WIT channel, so every guest annotation (part-cooling's
                    // M106/M107 fan commands) was silently dropped on this
                    // transport while the native leg merged them.
                    for (layer_index, annotation) in sdk_output.annotations() {
                        let wit_kind = match &annotation.kind {
                            ::slicer_ir::LayerAnnotationKind::Comment(text) => {
                                AnnotationKind::Comment(text.clone())
                            }
                            ::slicer_ir::LayerAnnotationKind::Raw(text) => {
                                AnnotationKind::Raw(text.clone())
                            }
                        };
                        let _ = wit_output.push_annotation(&AnnotationView {
                            layer_index: *layer_index,
                            after_entity_index: annotation.after_entity_index,
                            kind: wit_kind,
                        });
                    }
                    // Packet 62 (ADR-0080): replay mid-path point annotations
                    // across the WIT boundary in push order. The host records
                    // them and `apply_finalization_pushes` writes them into
                    // `LayerCollectionIR.point_annotations`.
                    for (layer_index, point_annotation) in sdk_output.point_annotations() {
                        let wit_kind = match &point_annotation.kind {
                            ::slicer_ir::LayerAnnotationKind::Comment(text) => {
                                AnnotationKind::Comment(text.clone())
                            }
                            ::slicer_ir::LayerAnnotationKind::Raw(text) => {
                                AnnotationKind::Raw(text.clone())
                            }
                        };
                        let _ = wit_output.push_point_annotation(
                            *layer_index,
                            point_annotation.entity_id,
                            point_annotation.point_index,
                            &wit_kind,
                        );
                    }

                    match out {
                        Ok(()) => Ok(()),
                        Err(e) => Err(__slicer_error_out(e)),
                    }
                }
            }

            export!(__SlicerFinalizationComponent);
        }
    }
}

fn prepass_mesh_helpers() -> TokenStream2 {
    quote! {
        fn __slicer_paint_value_from_wit(
            value: PaintValueView,
        ) -> ::slicer_sdk::prepass_types::PaintValueView {
            match value {
                PaintValueView::Flag(flag) => ::slicer_sdk::prepass_types::PaintValueView {
                    kind: ::std::string::String::from("flag"),
                    flag: Some(flag),
                    scalar: None,
                    tool_index: None,
                },
                PaintValueView::Scalar(scalar) => ::slicer_sdk::prepass_types::PaintValueView {
                    kind: ::std::string::String::from("scalar"),
                    flag: None,
                    scalar: Some(scalar),
                    tool_index: None,
                },
                PaintValueView::ToolIndex(tool_index) => ::slicer_sdk::prepass_types::PaintValueView {
                    kind: ::std::string::String::from("tool_index"),
                    flag: None,
                    scalar: None,
                    tool_index: Some(tool_index),
                },
            }
        }

        fn __slicer_paint_stroke_from_wit(
            stroke: PaintStrokeView,
        ) -> ::slicer_sdk::prepass_types::PaintStrokeView {
            let triangle_points: ::std::vec::Vec<[f32; 3]> = stroke
                .triangles
                .into_iter()
                .map(|point| [point.x, point.y, point.z])
                .collect();
            let mut triangle_chunks = triangle_points.chunks_exact(3);
            debug_assert!(
                triangle_chunks.remainder().is_empty(),
                "PaintStrokeView.triangles must contain complete triangle triplets"
            );
            ::slicer_sdk::prepass_types::PaintStrokeView {
                triangles: triangle_chunks
                    .by_ref()
                    .map(|triangle| [triangle[0], triangle[1], triangle[2]])
                    .collect(),
                semantic: stroke.semantic,
                value: __slicer_paint_value_from_wit(stroke.value),
            }
        }

        fn __slicer_paint_layer_from_wit(
            layer: PaintLayerView,
        ) -> ::slicer_sdk::prepass_types::PaintLayerView {
            ::slicer_sdk::prepass_types::PaintLayerView {
                semantic: layer.semantic,
                facet_values: layer
                    .facet_values
                    .into_iter()
                    .map(|value| value.map(__slicer_paint_value_from_wit))
                    .collect(),
                strokes: layer
                    .strokes
                    .into_iter()
                    .map(__slicer_paint_stroke_from_wit)
                    .collect(),
            }
        }

        fn __slicer_mesh_object_from_wit(
            object: MeshObjectView,
        ) -> ::slicer_sdk::prepass_types::MeshObjectView {
            ::slicer_sdk::prepass_types::MeshObjectView {
                object_id: object.object_id,
                vertices: object
                    .vertices
                    .into_iter()
                    .map(|point| [point.x, point.y, point.z])
                    .collect(),
                triangles: object
                    .triangles
                    .into_iter()
                    .map(|(a, b, c)| [a, b, c])
                    .collect(),
                paint_layers: object
                    .paint_layers
                    .into_iter()
                    .map(__slicer_paint_layer_from_wit)
                    .collect(),
            }
        }
    }
}

fn prepass_geometry_helpers() -> TokenStream2 {
    quote! {
        fn __slicer_expolygon_from_wit(
            ep: ExPolygon,
        ) -> ::slicer_ir::ExPolygon {
            ::slicer_ir::ExPolygon {
                contour: ::slicer_ir::Polygon {
                    points: ep.contour.points.iter().map(|p| ::slicer_ir::Point2 { x: p.x, y: p.y }).collect(),
                },
                holes: ep.holes.into_iter().map(|h| ::slicer_ir::Polygon {
                    points: h.points.iter().map(|p| ::slicer_ir::Point2 { x: p.x, y: p.y }).collect(),
                }).collect(),
            }
        }
    }
}

fn prepass_seam_helpers() -> TokenStream2 {
    let mesh_helpers = prepass_mesh_helpers();
    let geometry_helpers = prepass_geometry_helpers();
    quote! {
        #mesh_helpers
        #geometry_helpers

        fn __slicer_paint_semantic_from_wit(
            semantic: PaintSemantic,
        ) -> ::std::result::Result<::slicer_ir::PaintSemantic, ModuleError> {
            match semantic {
                PaintSemantic::Material => Ok(::slicer_ir::PaintSemantic::Material),
                PaintSemantic::FuzzySkin => Ok(::slicer_ir::PaintSemantic::FuzzySkin),
                PaintSemantic::SupportEnforcer => Ok(::slicer_ir::PaintSemantic::SupportEnforcer),
                PaintSemantic::SupportBlocker => Ok(::slicer_ir::PaintSemantic::SupportBlocker),
                PaintSemantic::Custom(value) => ::slicer_ir::PaintSemantic::custom(value).map_err(|e| __slicer_error_out(::slicer_sdk::paint_wire::custom_semantic_error(e))),
            }
        }

        fn __slicer_paint_value_from_ir_wit(
            value: PaintValue,
        ) -> ::slicer_ir::PaintValue {
            match value {
                PaintValue::Flag(value) => ::slicer_ir::PaintValue::Flag(value),
                PaintValue::Scalar(value) => ::slicer_ir::PaintValue::Scalar(value),
                PaintValue::ToolIndex(value) => ::slicer_ir::PaintValue::ToolIndex(value),
            }
        }

        fn __slicer_seam_planning_region_from_wit(
            region: SeamPlanningRegionInput,
        ) -> ::std::result::Result<::slicer_sdk::prepass_types::SeamPlanningRegionInput, ModuleError> {
            Ok(::slicer_sdk::prepass_types::SeamPlanningRegionInput {
                global_layer_index: region.global_layer_index,
                object_id: region.object_id,
                region_id: region.region_id,
                variant_chain: region
                    .variant_chain
                    .into_iter()
                    .map(|(semantic, value)| {
                        (semantic, __slicer_paint_value_from_ir_wit(value))
                    })
                    .collect(),
                z: region.z,
                height: region.height,
                ex_polygons: region
                    .ex_polygons
                    .into_iter()
                    .map(__slicer_expolygon_from_wit)
                    .collect(),
                segment_annotations: region
                    .segment_annotations
                    .into_iter()
                    .map(|entry| {
                        Ok((
                            __slicer_paint_semantic_from_wit(entry.semantic)?,
                            entry
                                .polygons
                                .into_iter()
                                .map(|polygon| {
                                    polygon
                                        .values
                                        .into_iter()
                                        .map(|value| value.map(__slicer_paint_value_from_ir_wit))
                                        .collect()
                                })
                                .collect(),
                        ))
                    })
                    .collect::<Result<_, ModuleError>>()?,
                scoring_width: region.scoring_width,
            })
        }
    }
}

fn build_prepass_mesh_analysis_glue(self_ty: &syn::Type) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/prepass-mesh-analysis/prepass-mesh-analysis.wit"
    );
    let preamble = emit_world_preamble("mesh-analysis-module", "mesh_analysis", wit_inline);
    let profile_install = profile_install_stmt();
    let arm = quote! {
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::PrepassModule>::from_config(&ir_config) {
            Ok(m) => m,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_objects: ::std::vec::Vec<::slicer_ir::ObjectId> = _objects.clone();
        let mut sdk_output = ::slicer_sdk::prepass_builders::MeshAnalysisOutput::new();
        let out = <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_mesh_analysis(
            &module, &sdk_objects, &mut sdk_output, &ir_config,
        );
        for (__slicer_obj, __slicer_ann) in sdk_output.facet_annotations() {
            let __slicer_wit_ann = FacetAnnotation {
                facet_index: __slicer_ann.facet_index,
                slope_angle_deg: __slicer_ann.slope_angle_deg,
                classification: match __slicer_ann.classification {
                    ::slicer_sdk::prepass_types::FacetClass::Normal => FacetClass::Normal,
                    ::slicer_sdk::prepass_types::FacetClass::NearHorizontal => FacetClass::NearHorizontal,
                    ::slicer_sdk::prepass_types::FacetClass::Overhang => FacetClass::Overhang,
                    ::slicer_sdk::prepass_types::FacetClass::Bridge => FacetClass::Bridge,
                    ::slicer_sdk::prepass_types::FacetClass::TopSurface => FacetClass::TopSurface,
                    ::slicer_sdk::prepass_types::FacetClass::BottomSurface => FacetClass::BottomSurface,
                },
            };
            if let Err(e) = output.push_facet_annotation(__slicer_obj, __slicer_wit_ann) {
                return Err(ModuleError { code: 6, message: e, fatal: true });
            }
        }
        for (__slicer_obj, __slicer_grp) in sdk_output.surface_groups() {
            let __slicer_wit_grp = SurfaceGroupProposal {
                facet_indices: __slicer_grp.facet_indices.clone(),
                z_min: __slicer_grp.z_min,
                z_max: __slicer_grp.z_max,
                shell_count: __slicer_grp.shell_count,
            };
            if let Err(e) = output.push_surface_group(__slicer_obj, &__slicer_wit_grp) {
                return Err(ModuleError { code: 7, message: e, fatal: true });
            }
        }
        match out {
            Ok(()) => Ok(()),
            Err(e) => Err(__slicer_error_out(e)),
        }
    };
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_prepass_mesh_analysis_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            use slicer::prepass_mesh_analysis::mesh_analysis_types::{
                FacetAnnotation, FacetClass, MeshAnalysisOutput, SurfaceGroupProposal,
            };
            #preamble
            struct __SlicerPrepassMeshAnalysisComponent;
            impl exports::slicer::prepass_mesh_analysis::mesh_analysis::Guest for __SlicerPrepassMeshAnalysisComponent {
                fn run(
                    _objects: Vec<String>,
                    output: MeshAnalysisOutput,
                    config: ConfigView,
                ) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            export!(__SlicerPrepassMeshAnalysisComponent);
        }
    }
}

fn build_prepass_layer_planning_glue(self_ty: &syn::Type) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/prepass-layer-planning/prepass-layer-planning.wit"
    );
    let preamble = emit_world_preamble("layer-planning-module", "layer_planning", wit_inline);
    let profile_install = profile_install_stmt();
    let arm = quote! {
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::PrepassModule>::from_config(&ir_config) {
            Ok(m) => m,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_objects: ::std::vec::Vec<::slicer_sdk::traits::LayerPlanningObject> =
            object_configs
                .into_iter()
                .map(|object_config| ::slicer_sdk::traits::LayerPlanningObject {
                    object_id: object_config.object_id,
                    object_height: object_config.object_height,
                    layer_height: object_config.layer_height,
                    first_layer_height: object_config.first_layer_height,
                    support_raft_layers: object_config.support_raft_layers,
                    layer_zs: object_config.layer_zs,
                })
                .collect();
        let mut sdk_output = ::slicer_sdk::prepass_builders::LayerPlanOutput::new();
        let out = <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_layer_planning(
            &module, &sdk_objects, &mut sdk_output, &ir_config,
        );
        for __slicer_layer in sdk_output.layers() {
            let __slicer_wit_regions: ::std::vec::Vec<RegionLayerProposal> = __slicer_layer
                .active_regions
                .iter()
                .map(|r| RegionLayerProposal {
                    object_id: r.object_id.clone(),
                    region_id: r.region_id.clone(),
                    effective_layer_height: r.effective_layer_height,
                    is_catchup: r.is_catchup,
                    catchup_z_bottom: r.catchup_z_bottom,
                })
                .collect();
            if let Err(e) = output.push_layer(&LayerProposal {
                z: __slicer_layer.z,
                active_regions: __slicer_wit_regions,
                is_raft_prefix: __slicer_layer.is_raft,
                is_sync_layer: __slicer_layer.is_sync_layer,
            }) {
                return Err(ModuleError { code: 5, message: e, fatal: true });
            }
        }
        match out {
            Ok(()) => Ok(()),
            Err(e) => Err(__slicer_error_out(e)),
        }
    };
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_prepass_layer_planning_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            use slicer::prepass_layer_planning::layer_planning_types::{
                LayerPlanOutput, LayerProposal, RegionLayerProposal,
            };
            use exports::slicer::prepass_layer_planning::layer_planning::ObjectLayerConfig;
            #preamble
            struct __SlicerPrepassLayerPlanningComponent;
            impl exports::slicer::prepass_layer_planning::layer_planning::Guest for __SlicerPrepassLayerPlanningComponent {
                fn run(
                    _objects: Vec<String>,
                    object_configs: Vec<ObjectLayerConfig>,
                    output: LayerPlanOutput,
                    config: ConfigView,
                ) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            export!(__SlicerPrepassLayerPlanningComponent);
        }
    }
}

/// IR→WIT paint converters shared by every glue module that sends a
/// `PaintValue` to the host. `wit_paint_value` is that module's name for its
/// generated `paint-value` enum.
///
/// The rule itself (`PaintValue::Custom` is a fatal `ModuleError`) lives in
/// `slicer_sdk::paint_wire`; these only map its wire values onto the enum.
fn ir_to_wit_paint_helpers(wit_paint_value: TokenStream2) -> TokenStream2 {
    quote! {
        fn __slicer_wire_paint_value(
            value: ::slicer_sdk::paint_wire::WirePaintValue,
        ) -> #wit_paint_value {
            match value {
                ::slicer_sdk::paint_wire::WirePaintValue::Flag(v) => #wit_paint_value::Flag(v),
                ::slicer_sdk::paint_wire::WirePaintValue::Scalar(v) => #wit_paint_value::Scalar(v),
                ::slicer_sdk::paint_wire::WirePaintValue::ToolIndex(v) => #wit_paint_value::ToolIndex(v),
            }
        }

        /// Convert an ordered region variant chain into the WIT
        /// `list<tuple<string, paint-value>>` shape.
        fn __slicer_ir_variant_chain_to_wit(
            chain: &[(::std::string::String, ::slicer_ir::PaintValue)],
        ) -> ::std::result::Result<
            ::std::vec::Vec<(::std::string::String, #wit_paint_value)>,
            ::slicer_sdk::error::ModuleError,
        > {
            Ok(::slicer_sdk::paint_wire::wire_variant_chain(chain)?
                .into_iter()
                .map(|(semantic, value)| (semantic, __slicer_wire_paint_value(value)))
                .collect())
        }
    }
}

fn build_prepass_seam_planning_glue(self_ty: &syn::Type) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/prepass-seam-planning/prepass-seam-planning.wit"
    );
    let preamble = emit_world_preamble("seam-planning-module", "seam_planning", wit_inline);
    let profile_install = profile_install_stmt();
    let helpers = {
        let seam = prepass_seam_helpers();
        let paint = ir_to_wit_paint_helpers(quote! { PaintValue });
        quote! { #seam #paint }
    };
    let arm = quote! {
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::PrepassModule>::from_config(&ir_config) {
            Ok(m) => m,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_objects: ::std::vec::Vec<::slicer_sdk::prepass_types::MeshObjectView> = objects
            .into_iter()
            .map(__slicer_mesh_object_from_wit)
            .collect();
        let sdk_layer_plan = ::slicer_sdk::prepass_types::LayerPlanView {
            layers: layer_plan.layers.iter().map(|e| ::slicer_sdk::prepass_types::LayerPlanViewEntry {
                global_layer_index: e.global_layer_index,
                z: e.z,
                effective_layer_height: e.effective_layer_height,
            }).collect(),
        };
        let sdk_region_input = ::slicer_sdk::prepass_types::SeamPlanningView {
            regions: region_input
                .regions()
                .into_iter()
                .map(__slicer_seam_planning_region_from_wit)
                .collect::<Result<Vec<_>, ModuleError>>()?,
        };
        let mut sdk_output = ::slicer_sdk::prepass_builders::SeamPlanningOutput::new();
        let out = <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_seam_planning(
            &module, &sdk_objects, &sdk_layer_plan, &mut sdk_output, &ir_config,
            &sdk_region_input,
        );
        for __slicer_entry in sdk_output.entries() {
            let __slicer_wit_candidates: ::std::vec::Vec<ScoredSeamCandidate> = __slicer_entry
                .scored_candidates
                .iter()
                .map(|sc| ScoredSeamCandidate {
                    position: SeamPoint3WithWidth {
                        x: sc.position.x,
                        y: sc.position.y,
                        z: sc.position.z,
                        width: sc.position.width,
                        flow_factor: sc.position.flow_factor,
                        overhang_quartile: sc.position.overhang_quartile,
                    },
                    score: sc.score,
                    reason: SeamReason { tag: sc.reason.tag.clone() },
                })
                .collect();
            let __slicer_variant_chain =
                match __slicer_ir_variant_chain_to_wit(&__slicer_entry.variant_chain) {
                    Ok(chain) => chain,
                    Err(e) => return Err(__slicer_error_out(e)),
                };
            let __slicer_wit_entry = SeamPlanEntry {
                global_layer_index: __slicer_entry.global_layer_index,
                object_id: __slicer_entry.object_id.clone(),
                region_id: __slicer_entry.region_id.clone(),
                variant_chain: __slicer_variant_chain,
                chosen_position: SeamPoint3WithWidth {
                    x: __slicer_entry.chosen_position.x,
                    y: __slicer_entry.chosen_position.y,
                    z: __slicer_entry.chosen_position.z,
                    width: __slicer_entry.chosen_position.width,
                    flow_factor: __slicer_entry.chosen_position.flow_factor,
                    overhang_quartile: __slicer_entry.chosen_position.overhang_quartile,
                },
                chosen_wall_index: __slicer_entry.chosen_wall_index,
                scored_candidates: __slicer_wit_candidates,
            };
            if let Err(e) = output.push_seam_plan(&__slicer_wit_entry) {
                return Err(ModuleError { code: 11, message: e, fatal: true });
            }
        }
        match out {
            Ok(()) => Ok(()),
            Err(e) => Err(__slicer_error_out(e)),
        }
    };
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_prepass_seam_planning_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            use slicer::ir_handles::ir_handles::{PaintSemantic, PaintValue};
            use slicer::prepass_types::prepass_types::{
                LayerPlanView, MeshObjectView, PaintLayerView, PaintStrokeView, PaintValueView,
            };
            use slicer::prepass_seam_planning::seam_planning_types::{
                ScoredSeamCandidate, SeamPlanEntry, SeamPlanningOutput,
                SeamPlanningRegionInput, SeamPlanningView, SeamReason,
            };
            use slicer::types::geometry::{SeamPoint3WithWidth, ExPolygon};
            #preamble
            #helpers
            struct __SlicerPrepassSeamPlanningComponent;
            impl exports::slicer::prepass_seam_planning::seam_planning::Guest for __SlicerPrepassSeamPlanningComponent {
                fn run(
                    objects: Vec<MeshObjectView>,
                    layer_plan: LayerPlanView,
                    output: SeamPlanningOutput,
                    config: ConfigView,
                    region_input: SeamPlanningView,
                ) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            export!(__SlicerPrepassSeamPlanningComponent);
        }
    }
}

/// Real export glue for the shared `slice-postprocess-module` world.
///
/// `PrePass::SliceTransform` and `PrePass::SlicePostProcess` export the same
/// WIT interface; `stage_method` (`run_slice_transform` or
/// `run_prepass_slice_postprocess`) selects which SDK trait method the one
/// `run` export calls.
fn build_prepass_slice_postprocess_glue(self_ty: &syn::Type, stage_method: &str) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/prepass-slice-postprocess/prepass-slice-postprocess.wit"
    );
    let preamble = emit_world_preamble("slice-postprocess-module", "slice_postprocess", wit_inline);
    let profile_install = profile_install_stmt();
    let call = if stage_method == "run_slice_transform" {
        quote! {
            <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_slice_transform(
                &module, &sdk_objects, &sdk_layer_plan, &mut sdk_output, &ir_config, &sdk_regions,
            )
        }
    } else {
        quote! {
            <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_prepass_slice_postprocess(
                &module, &sdk_objects, &sdk_layer_plan, &mut sdk_output, &ir_config, &sdk_regions,
            )
        }
    };
    let helpers = {
        let mesh = prepass_mesh_helpers();
        let geometry = prepass_geometry_helpers();
        let paint = ir_to_wit_paint_helpers(quote! { PaintValue });
        quote! {
            #mesh
            #geometry
            #paint

            fn __slicer_wit_paint_value_to_ir(value: PaintValue) -> ::slicer_ir::PaintValue {
                match value {
                    PaintValue::Flag(v) => ::slicer_ir::PaintValue::Flag(v),
                    PaintValue::Scalar(v) => ::slicer_ir::PaintValue::Scalar(v),
                    PaintValue::ToolIndex(v) => ::slicer_ir::PaintValue::ToolIndex(v),
                }
            }

            fn __slicer_slice_region_from_wit(
                region: SliceRegion,
            ) -> ::std::result::Result<
                ::slicer_sdk::prepass_types::SlicePostProcessRegionInput,
                ::slicer_sdk::error::ModuleError,
            > {
                let region_id = region.region_id.parse::<::slicer_ir::RegionId>().map_err(|e| {
                    ::slicer_sdk::error::ModuleError::fatal(
                        1,
                        ::std::format!(
                            "slice-postprocess-view: invalid region-id '{}': {e}",
                            region.region_id
                        ),
                    )
                })?;
                Ok(::slicer_sdk::prepass_types::SlicePostProcessRegionInput {
                    key: ::slicer_ir::RegionKey {
                        global_layer_index: region.global_layer_index,
                        object_id: region.object_id,
                        region_id,
                        variant_chain: region
                            .variant_chain
                            .into_iter()
                            .map(|(semantic, value)| (semantic, __slicer_wit_paint_value_to_ir(value)))
                            .collect(),
                    },
                    z: region.z,
                    polygons: region.polygons.into_iter().map(__slicer_expolygon_from_wit).collect(),
                    infill_areas: region
                        .infill_areas
                        .into_iter()
                        .map(__slicer_expolygon_from_wit)
                        .collect(),
                    uncompensated_polygons: region.uncompensated_polygons.map(|polygons| {
                        polygons.into_iter().map(__slicer_expolygon_from_wit).collect()
                    }),
                })
            }

            fn __slicer_ir_polygon_to_wit(polygon: &::slicer_ir::Polygon) -> Polygon {
                Polygon {
                    points: polygon.points.iter().map(|p| Point2 { x: p.x, y: p.y }).collect(),
                }
            }

            fn __slicer_ir_expolygons_to_wit(polygons: &[::slicer_ir::ExPolygon]) -> ::std::vec::Vec<ExPolygon> {
                polygons
                    .iter()
                    .map(|ep| ExPolygon {
                        contour: __slicer_ir_polygon_to_wit(&ep.contour),
                        holes: ep.holes.iter().map(__slicer_ir_polygon_to_wit).collect(),
                    })
                    .collect()
            }

            fn __slicer_ir_slice_key_to_wit(
                key: &::slicer_ir::RegionKey,
            ) -> ::std::result::Result<RegionKey, ::slicer_sdk::error::ModuleError> {
                Ok(RegionKey {
                    global_layer_index: key.global_layer_index,
                    object_id: key.object_id.clone(),
                    region_id: key.region_id.to_string(),
                    variant_chain: __slicer_ir_variant_chain_to_wit(&key.variant_chain)?,
                })
            }
        }
    };
    let arm = quote! {
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::PrepassModule>::from_config(&ir_config) {
            Ok(m) => m,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_objects: ::std::vec::Vec<::slicer_sdk::prepass_types::MeshObjectView> = objects
            .into_iter()
            .map(__slicer_mesh_object_from_wit)
            .collect();
        let sdk_layer_plan = ::slicer_sdk::prepass_types::LayerPlanView {
            layers: layer_plan.layers.iter().map(|e| ::slicer_sdk::prepass_types::LayerPlanViewEntry {
                global_layer_index: e.global_layer_index,
                z: e.z,
                effective_layer_height: e.effective_layer_height,
            }).collect(),
        };
        let mut sdk_region_list: ::std::vec::Vec<::slicer_sdk::prepass_types::SlicePostProcessRegionInput> = ::std::vec::Vec::new();
        let mut sdk_region_configs: ::std::collections::BTreeMap<
            ::slicer_ir::RegionKey,
            ::slicer_ir::ConfigView,
        > = ::std::collections::BTreeMap::new();
        for region in regions.regions().into_iter() {
            let wit_key = RegionKey {
                global_layer_index: region.global_layer_index,
                object_id: region.object_id.clone(),
                region_id: region.region_id.clone(),
                variant_chain: region.variant_chain.clone(),
            };
            let wit_config = regions.region_config(&wit_key);
            let parsed = match __slicer_slice_region_from_wit(region) {
                Ok(parsed) => parsed,
                Err(e) => return Err(__slicer_error_out(e)),
            };
            if let Some(wit_config) = wit_config {
                sdk_region_configs.insert(parsed.key.clone(), __slicer_adapt_config_flat(&wit_config));
            }
            sdk_region_list.push(parsed);
        }
        let sdk_regions = ::slicer_sdk::prepass_types::SlicePostProcessView {
            regions: sdk_region_list,
            region_configs: sdk_region_configs,
        };
        let mut sdk_output = ::slicer_sdk::prepass_builders::SlicePostProcessOutput::new();
        let out = #call;
        // Same precedence as the native leg: output checks, then the
        // module's own result.
        if let Err(e) = ::slicer_sdk::paint_wire::check_prepass_slice_postprocess_output(&sdk_output) {
            return Err(__slicer_error_out(e));
        }
        for (__slicer_key, __slicer_polygons) in sdk_output.polygon_updates() {
            let __slicer_key = match __slicer_ir_slice_key_to_wit(__slicer_key) {
                Ok(key) => key,
                Err(e) => return Err(__slicer_error_out(e)),
            };
            if let Err(e) = output.set_polygons(&__slicer_key, &__slicer_ir_expolygons_to_wit(__slicer_polygons)) {
                return Err(ModuleError { code: 11, message: e, fatal: true });
            }
        }
        for (__slicer_key, __slicer_polygons) in sdk_output.uncompensated_updates() {
            let __slicer_key = match __slicer_ir_slice_key_to_wit(__slicer_key) {
                Ok(key) => key,
                Err(e) => return Err(__slicer_error_out(e)),
            };
            if let Err(e) = output.set_uncompensated_polygons(&__slicer_key, &__slicer_ir_expolygons_to_wit(__slicer_polygons)) {
                return Err(ModuleError { code: 11, message: e, fatal: true });
            }
        }
        for __slicer_update in sdk_output.path_z_updates() {
            let __slicer_key = match __slicer_ir_slice_key_to_wit(&__slicer_update.key) {
                Ok(key) => key,
                Err(e) => return Err(__slicer_error_out(e)),
            };
            let __slicer_wit_update = PathZUpdate {
                key: __slicer_key,
                path_index: __slicer_update.path_index,
                vertex_index: __slicer_update.vertex_index,
                z: __slicer_update.z,
            };
            if let Err(e) = output.set_path_z(&__slicer_wit_update) {
                return Err(ModuleError { code: 11, message: e, fatal: true });
            }
        }
        match out {
            Ok(()) => Ok(()),
            Err(e) => Err(__slicer_error_out(e)),
        }
    };
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_prepass_slice_postprocess_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            use slicer::ir_handles::ir_handles::PaintValue;
            use slicer::prepass_types::prepass_types::{
                LayerPlanView, MeshObjectView, PaintLayerView, PaintStrokeView, PaintValueView,
            };
            use slicer::prepass_slice_postprocess::slice_postprocess_types::{
                PathZUpdate, RegionKey, SlicePostprocessOutput, SlicePostprocessView, SliceRegion,
            };
            use slicer::types::geometry::{ExPolygon, Point2, Polygon};
            #preamble
            #helpers
            struct __SlicerPrepassSlicePostprocessComponent;
            impl exports::slicer::prepass_slice_postprocess::slice_postprocess::Guest for __SlicerPrepassSlicePostprocessComponent {
                fn run(
                    objects: Vec<MeshObjectView>,
                    layer_plan: LayerPlanView,
                    output: SlicePostprocessOutput,
                    config: ConfigView,
                    regions: SlicePostprocessView,
                ) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            export!(__SlicerPrepassSlicePostprocessComponent);
        }
    }
}

fn build_prepass_support_geometry_glue(self_ty: &syn::Type) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/prepass-support-geometry/prepass-support-geometry.wit"
    );
    let preamble = emit_world_preamble("support-geometry-module", "support_geometry", &wit_inline);
    let profile_install = profile_install_stmt();
    let chain_converters = quote! {
        // WIT→IR chain conversion for the now-chain-bearing prepass
        // records (layer-module-preparation packet, W7b). Mirrors the
        // light-stage `__slicer_wit_paintvalue_to_ir` primitive;
        // `PaintValue` is the WIT ir-handles enum imported by this mod
        // (seam-planning precedent).
        fn __slicer_wit_paintvalue_to_ir(v: &PaintValue) -> ::slicer_ir::PaintValue {
            match v {
                PaintValue::Flag(b) => ::slicer_ir::PaintValue::Flag(*b),
                PaintValue::Scalar(f) => ::slicer_ir::PaintValue::Scalar(*f),
                PaintValue::ToolIndex(i) => ::slicer_ir::PaintValue::ToolIndex(*i),
            }
        }

        fn __slicer_wit_variant_chain_to_ir(
            chain: &[(::std::string::String, PaintValue)],
        ) -> ::std::vec::Vec<(::std::string::String, ::slicer_ir::PaintValue)> {
            chain
                .iter()
                .map(|(semantic, value)| (semantic.clone(), __slicer_wit_paintvalue_to_ir(value)))
                .collect()
        }
    };
    let helpers = {
        let mesh = prepass_mesh_helpers();
        let geometry = prepass_geometry_helpers();
        let paint = ir_to_wit_paint_helpers(quote! { PaintValue });
        quote! { #mesh #geometry #chain_converters #paint }
    };
    let arm = quote! {
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::PrepassModule>::from_config(&ir_config) {
            Ok(m) => m,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_objects: ::std::vec::Vec<::slicer_sdk::prepass_types::MeshObjectView> = objects
            .into_iter()
            .map(__slicer_mesh_object_from_wit)
            .collect();
        let sdk_layer_plan = ::slicer_sdk::prepass_types::LayerPlanView {
            layers: layer_plan.layers.iter().map(|e| ::slicer_sdk::prepass_types::LayerPlanViewEntry {
                global_layer_index: e.global_layer_index,
                z: e.z,
                effective_layer_height: e.effective_layer_height,
            }).collect(),
        };
        let sdk_region_segmentation = ::slicer_sdk::prepass_types::RegionSegmentationView {
            entries: region_segmentation.entries.iter().map(|e| ::slicer_sdk::prepass_types::RegionSegmentationViewEntry {
                object_id: e.object_id.clone(),
                layer_index: e.layer_index,
                // Real chain propagation (W7b): the WIT record carries
                // `region-origins: list<region-source-origin>` — each
                // origin is the exact (region-id, variant-chain)
                // identity of its source region.
                region_origins: e.region_origins.iter().map(|o| ::slicer_sdk::prepass_types::RegionSourceOrigin {
                    region_id: o.region_id.clone(),
                    variant_chain: __slicer_wit_variant_chain_to_ir(&o.variant_chain),
                }).collect(),
            }).collect(),
            region_support_configs: region_segmentation.region_support_configs.iter().map(|e| ::slicer_sdk::prepass_types::RegionSupportConfig {
                object_id: e.object_id.clone(),
                layer_index: e.layer_index,
                region_id: e.region_id.clone(),
                variant_chain: __slicer_wit_variant_chain_to_ir(&e.variant_chain),
                support_family: e.support_family.clone(),
                support_type: e.support_type.clone(),
            }).collect(),
        };
        let sdk_support_geometry = ::slicer_sdk::prepass_types::SupportGeometryView {
            entries: support_geometry.entries.iter().map(|e| ::slicer_sdk::prepass_types::SupportGeometryViewEntry {
                global_support_layer_index: e.global_support_layer_index,
                object_id: e.object_id.clone(),
                region_id: e.region_id.clone(),
                variant_chain: __slicer_wit_variant_chain_to_ir(&e.variant_chain),
                outlines: e.outlines.iter().map(|ep| __slicer_expolygon_from_wit(ep.clone())).collect(),
            }).collect(),
        };
        let sdk_support_analysis = ::slicer_sdk::prepass_types::SupportAnalysisView {
            candidates: support_analysis.candidates.iter().map(|e| ::slicer_sdk::prepass_types::SupportAnalysisCandidate {
                id: e.id, geometry: e.geometry.iter().map(|ep| __slicer_expolygon_from_wit(ep.clone())).collect(),
                object_id: e.object_id.clone(), region_id: e.region_id.clone(), global_layer_index: e.global_layer_index,
                z_units: e.z_units, enforced: e.enforced, blocked: e.blocked,
                variant_chain: __slicer_wit_variant_chain_to_ir(&e.variant_chain),
            }).collect(),
            model_occupancy: support_analysis.model_occupancy.iter().map(|e| ::slicer_sdk::prepass_types::SupportAnalysisGeometryEntry {
                global_support_layer_index: e.global_support_layer_index, object_id: e.object_id.clone(), region_id: e.region_id.clone(),
                variant_chain: __slicer_wit_variant_chain_to_ir(&e.variant_chain),
                polygons: e.polygons.iter().map(|ep| __slicer_expolygon_from_wit(ep.clone())).collect(),
            }).collect(),
            print_plane_occupancy: support_analysis.print_plane_occupancy.iter().map(|e| ::slicer_sdk::prepass_types::SupportAnalysisPlaneEntry {
                global_support_layer_index: e.global_support_layer_index, object_id: e.object_id.clone(),
                polygons: e.polygons.iter().map(|ep| __slicer_expolygon_from_wit(ep.clone())).collect(),
            }).collect(),
            termination_surfaces: support_analysis.termination_surfaces.iter().map(|e| ::slicer_sdk::prepass_types::SupportAnalysisGeometryEntry {
                global_support_layer_index: e.global_support_layer_index, object_id: e.object_id.clone(), region_id: e.region_id.clone(),
                variant_chain: __slicer_wit_variant_chain_to_ir(&e.variant_chain),
                polygons: e.polygons.iter().map(|ep| __slicer_expolygon_from_wit(ep.clone())).collect(),
            }).collect(),
            shared_settings: support_analysis.shared_settings.clone(),
            baseline_feasible_envelope: support_analysis.baseline_feasible_envelope.iter().map(|ep| __slicer_expolygon_from_wit(ep.clone())).collect(),
            family_assignments: support_analysis.family_assignments.iter().map(|e| ::slicer_sdk::prepass_types::SupportFamilyAssignment {
                object_id: e.object_id.clone(), region_id: e.region_id.clone(),
                variant_chain: __slicer_wit_variant_chain_to_ir(&e.variant_chain),
                family_id: e.family_id.clone(),
            }).collect(),
            support_territory: support_analysis.support_territory.iter().map(|e| ::slicer_sdk::prepass_types::SupportAnalysisGeometryEntry {
                global_support_layer_index: e.global_support_layer_index, object_id: e.object_id.clone(), region_id: e.region_id.clone(),
                variant_chain: __slicer_wit_variant_chain_to_ir(&e.variant_chain),
                polygons: e.polygons.iter().map(|ep| __slicer_expolygon_from_wit(ep.clone())).collect(),
            }).collect(),
        };
        let mut sdk_output = ::slicer_sdk::prepass_builders::SupportGeometryOutput::new();
        let out = <#self_ty as ::slicer_sdk::traits::PrepassModule>::run_support_geometry_with_analysis(
            &module, &sdk_objects, &sdk_layer_plan, &sdk_region_segmentation, &sdk_support_analysis, &sdk_support_geometry, &mut sdk_output, &ir_config,
        );
        for __slicer_entry in sdk_output.entries() {
            let __slicer_wit_entry = SupportPlanEntry {
                global_layer_index: __slicer_entry.global_layer_index,
                object_id: __slicer_entry.object_id.clone(),
                region_id: __slicer_entry.region_id.clone(),
                variant_chain: match __slicer_ir_variant_chain_to_wit(&__slicer_entry.variant_chain) {
                    Ok(chain) => chain,
                    Err(e) => return Err(__slicer_error_out(e)),
                },
                family_id: __slicer_entry.family_id.clone(),
                demand_ids: __slicer_entry.demand_ids.clone(),
                body_ids: __slicer_entry.body_ids.clone(),
                anchor_layer_index: __slicer_entry.anchor_layer_index,
                anchor_z: __slicer_entry.anchor_z,
                roles: __slicer_entry.roles.iter().map(|role| SupportPlanRoleRegion {
                    role: match role.role {
                        ::slicer_ir::SupportPlanRole::SupportBody => SupportPlanRole::SupportBody,
                        ::slicer_ir::SupportPlanRole::TopInterface => SupportPlanRole::TopInterface,
                        ::slicer_ir::SupportPlanRole::BaseInterface => SupportPlanRole::BaseInterface,
                        ::slicer_ir::SupportPlanRole::BottomInterface => SupportPlanRole::BottomInterface,
                        ::slicer_ir::SupportPlanRole::RaftRelated => SupportPlanRole::RaftRelated,
                    },
                    regions: role.regions.iter().map(|ep| ExPolygon {
                        contour: Polygon { points: ep.contour.points.iter().map(|p| Point2 { x: p.x, y: p.y }).collect() },
                        holes: ep.holes.iter().map(|h| Polygon { points: h.points.iter().map(|p| Point2 { x: p.x, y: p.y }).collect() }).collect(),
                    }).collect(),
                }).collect(),
                skeleton: __slicer_entry.skeleton.as_ref().map(|s| SupportPlanSkeleton {
                    points: s.points.iter().map(|p| Point3 { x: p.x, y: p.y, z: p.z }).collect(),
                    wall_counts: s.wall_counts.clone(),
                }),
                capabilities: __slicer_entry.capabilities.clone(),
                provenance: __slicer_entry.provenance.clone(),
                decline_reason: __slicer_entry.decline_reason.map(|reason| match reason {
                    ::slicer_ir::SupportPlanDeclineReason::DeclinedPolicy => SupportPlanDeclineReason::DeclinedPolicy,
                    ::slicer_ir::SupportPlanDeclineReason::NoRoute => SupportPlanDeclineReason::NoRoute,
                    ::slicer_ir::SupportPlanDeclineReason::Blocked => SupportPlanDeclineReason::Blocked,
                    ::slicer_ir::SupportPlanDeclineReason::UnsupportedMode => SupportPlanDeclineReason::UnsupportedMode,
                }),
            };
            if let Err(e) = output.push_support_plan_entry(&__slicer_wit_entry) {
                return Err(ModuleError { code: 11, message: e, fatal: true });
            }
        }
        if let Some(__slicer_raft_plan) = sdk_output.raft_plan() {
            let __slicer_wit_raft_plan = RaftPlan {
                raft_layers: __slicer_raft_plan.raft_layers,
                raft_first_layer_density: __slicer_raft_plan.raft_first_layer_density,
                base_raft_layers: __slicer_raft_plan.base_raft_layers,
                interface_raft_layers: __slicer_raft_plan.interface_raft_layers,
            };
            if let Err(e) = output.push_raft_plan(__slicer_wit_raft_plan) {
                return Err(ModuleError { code: 13, message: e, fatal: true });
            }
        }
        for __slicer_diag in sdk_output.diagnostics() {
            let __slicer_wit_severity = match __slicer_diag.severity {
                ::slicer_sdk::prepass_types::DiagnosticSeverity::Trace => SeverityLevel::Trace,
                ::slicer_sdk::prepass_types::DiagnosticSeverity::Debug => SeverityLevel::Debug,
                ::slicer_sdk::prepass_types::DiagnosticSeverity::Info => SeverityLevel::Info,
                ::slicer_sdk::prepass_types::DiagnosticSeverity::Warn => SeverityLevel::Warn,
                ::slicer_sdk::prepass_types::DiagnosticSeverity::Error => SeverityLevel::Error,
            };
            let __slicer_wit_diag = Diagnostic {
                severity: __slicer_wit_severity,
                code: __slicer_diag.code,
                layer: __slicer_diag.layer,
                object_id: __slicer_diag.object_id.clone(),
                message: __slicer_diag.message.clone(),
            };
            if let Err(e) = output.push_diagnostic(&__slicer_wit_diag) {
                return Err(ModuleError { code: 12, message: e, fatal: true });
            }
        }
        match out {
            Ok(()) => Ok(()),
            Err(e) => Err(__slicer_error_out(e)),
        }
    };
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_prepass_support_geometry_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            use slicer::ir_handles::ir_handles::PaintValue;
            // `layer-plan-view` is shared: it lives once in the unversioned
            // `slicer:prepass-types` package, alongside the mesh/paint views.
            use slicer::prepass_types::prepass_types::{
                LayerPlanView, LayerPlanViewEntry, MeshObjectView, PaintLayerView,
                PaintStrokeView, PaintValueView,
            };
            use slicer::prepass_support_geometry::support_geometry_types::{
                Diagnostic, ObjectId, RaftPlan,
                RegionId, RegionSegmentationView, RegionSegmentationViewEntry,
                SeverityLevel, SupportGeometryOutput, SupportGeometryView,
                SupportGeometryViewEntry, SupportAnalysisView, SupportPlanEntry, SupportPlanRole,
                SupportPlanRoleRegion, SupportPlanSkeleton, SupportPlanDeclineReason,
            };
            use slicer::types::geometry::{ExPolygon, Point2, Point3, Point3WithWidth, Polygon};
            #preamble
            #helpers
            struct __SlicerPrepassSupportGeometryComponent;
            impl exports::slicer::prepass_support_geometry::support_geometry::Guest for __SlicerPrepassSupportGeometryComponent {
                fn run(
                    objects: Vec<MeshObjectView>,
                    layer_plan: LayerPlanView,
                    region_segmentation: RegionSegmentationView,
                    support_analysis: SupportAnalysisView,
                    support_geometry: SupportGeometryView,
                    output: SupportGeometryOutput,
                    config: ConfigView,
                ) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            export!(__SlicerPrepassSupportGeometryComponent);
        }
    }
}

/// Per-stage WIT alias sets. Each per-stage `bindgen!` mod generates only
/// the types its WIT file references, so each macro-emitted `mod
/// __slicer_<stage>_world_export` must `use` only the types that the
/// per-stage WIT actually imports. The old `layer_wit_aliases()` helper
/// (carried over from the 163-era tier-world shape) referenced every
/// ir-handles type — that worked when one `world-layer.wit` imported
/// every interface, but the per-stage WITs each import only 4 ir-handles
/// types, so a single aliases block that references `PriorInfillRegion`
/// (only in `layer-infill-postprocess`) breaks the other 7 layer mods
/// at `PriorInfillRegion not found in ir_handles::ir_handles`. The shared
/// slice-input records used by the light adapters are imported only in the
/// light-stage fallback below; stage-specific records remain local to their
/// matching stage helpers.
///
/// Only the perimeters-postprocess, infill-postprocess, and
/// path-optimization bodies use `layer_glue_helpers()` (the helpers
/// carry WIT↔IR conversion code for the richer record types those
/// stages handle). The other 5 layer bodies use the lighter
/// `__slicer_adapt_*` helpers inline. So the per-stage aliases below
/// only bring in the rich type set for those 3 stages.
fn layer_per_stage_aliases(stage: &str) -> TokenStream2 {
    let ir_handles = match stage {
        "layer_perimeters_postprocess" => quote! {
            use self::slicer::ir_handles::ir_handles::{
                GcodeMoveCmd as WitGcodeMoveCmd, GcodeOutputBuilder,
                LayerCollectionBuilder, LayerIdx,
                MaterialBoundarySegment as WitMaterialBoundarySegment,
                OrderedEntityView as WitOrderedEntityView,
                PaintSemantic as WitPaintSemantic, PaintValue as WitPaintValue,
                PerimeterOutputBuilder, PerimeterRegionView,
                QuartileBand as WitQuartileBand, RetractMode as WitRetractMode,
                SeamCandidate as WitSeamCandidate, SeamPosition as WitSeamPosition,
                WallBoundaryType as WitWallBoundaryType,
                WallFeatureFlag as WitWallFeatureFlag,
                WallLoopType as WitWallLoopType, WallLoopView as WitWallLoopView,
            };
            use self::slicer::types::geometry::{
                ExPolygon as WitExPolygon, ExtrusionPath3d as WitExtrusionPath3d,
                ExtrusionRole as WitExtrusionRole, Point2 as WitPoint2, Point3 as WitPoint3,
                Point3WithWidth as WitPoint3WithWidth, Polygon as WitPolygon,
            };
        },
        "layer_infill_postprocess" => quote! {
            use self::slicer::ir_handles::ir_handles::{
                GcodeMoveCmd as WitGcodeMoveCmd,
                InfillOutputBuilder, LayerIdx, MaterialBoundarySegment as WitMaterialBoundarySegment,
                PerimeterRegionView, PriorInfillRegion,
                PaintValue as WitPaintValue, QuartileBand as WitQuartileBand,
                SeamCandidate as WitSeamCandidate, SeamPosition as WitSeamPosition,
                WallBoundaryType as WitWallBoundaryType, WallFeatureFlag as WitWallFeatureFlag,
                WallLoopType as WitWallLoopType, WallLoopView as WitWallLoopView,
            };
            use self::slicer::types::geometry::{
                ExPolygon as WitExPolygon, ExtrusionPath3d as WitExtrusionPath3d,
                ExtrusionRole as WitExtrusionRole, Point2 as WitPoint2, Point3 as WitPoint3,
                Point3WithWidth as WitPoint3WithWidth, Polygon as WitPolygon,
            };
        },
        "layer_path_optimization" => quote! {
            use self::slicer::ir_handles::ir_handles::{
                GcodeMoveCmd as WitGcodeMoveCmd, GcodeOutputBuilder,
                LayerCollectionBuilder, LayerIdx,
                MaterialBoundarySegment as WitMaterialBoundarySegment,
                OrderedEntityView as WitOrderedEntityView, PerimeterRegionView,
                PaintValue as WitPaintValue,
                QuartileBand as WitQuartileBand, RetractMode as WitRetractMode,
                SeamCandidate as WitSeamCandidate, SeamPosition as WitSeamPosition,
                SegmentAnnotationsEntry as WitSegmentAnnotationsEntry,
                SegmentAnnotationsPolygon as WitSegmentAnnotationsPolygon,
                SurfaceGroup as WitSurfaceGroup, WallBoundaryType as WitWallBoundaryType,
                WallFeatureFlag as WitWallFeatureFlag, WallLoopType as WitWallLoopType,
                WallLoopView as WitWallLoopView,
            };
            use self::slicer::types::geometry::{
                ExPolygon as WitExPolygon, ExtrusionPath3d as WitExtrusionPath3d,
                ExtrusionRole as WitExtrusionRole, Point2 as WitPoint2, Point3 as WitPoint3,
                Point3WithWidth as WitPoint3WithWidth, Polygon as WitPolygon,
            };
        },
        // `layer_infill` consumes the support-queries interface: its
        // per-stage WIT imports support-queries, so the five support-plan
        // view records resolve from the support-queries package namespace.
        // The core ir-handles paint view no longer carries plan/raft query
        // methods — the query handle does.
        "layer_infill" => quote! {
            use self::slicer::ir_handles::ir_handles::{
                InfillOutputBuilder, LayerIdx, PaintRegionLayerView,
                PaintSemantic as WitPaintSemantic, PaintValue as WitPaintValue,
                PerimeterOutputBuilder, PerimeterRegionView,
                QuartileBand as WitQuartileBand,
                SegmentAnnotationsEntry as WitSegmentAnnotationsEntry,
                SegmentAnnotationsPolygon as WitSegmentAnnotationsPolygon,
                SliceRegionView,
                SurfaceGroup as WitSurfaceGroup, SupportOutputBuilder,
            };
            use self::slicer::support_queries::support_queries::{
                SupportPlanEntryView as WitSupportPlanEntryView,
                SupportPlanViewRole as WitSupportPlanViewRole,
                SupportPlanViewRoleRegion as WitSupportPlanViewRoleRegion,
                SupportPlanViewSkeleton as WitSupportPlanViewSkeleton,
                SupportPlanViewDeclineReason as WitSupportPlanViewDeclineReason,
                SupportQueryView,
            };
            use self::slicer::types::geometry::{
                ExPolygon as WitExPolygon, Point2 as WitPoint2, Point3, Polygon as WitPolygon,
            };
        },
        // `layer_support` consumes support-queries only; lightning-queries
        // is NOT imported here — this world does not reference it, and a
        // non-consuming specialist import would be a defect.
        "layer_support" => quote! {
            use self::slicer::ir_handles::ir_handles::{
                InfillOutputBuilder, LayerIdx, PaintRegionLayerView,
                PaintSemantic as WitPaintSemantic, PaintValue as WitPaintValue,
                PerimeterOutputBuilder, PerimeterRegionView,
                QuartileBand as WitQuartileBand,
                SegmentAnnotationsEntry as WitSegmentAnnotationsEntry,
                SegmentAnnotationsPolygon as WitSegmentAnnotationsPolygon,
                SliceRegionView,
                SurfaceGroup as WitSurfaceGroup, SupportOutputBuilder,
            };
            use self::slicer::support_queries::support_queries::{
                SupportPlanEntryView as WitSupportPlanEntryView,
                SupportPlanViewRole as WitSupportPlanViewRole,
                SupportPlanViewRoleRegion as WitSupportPlanViewRoleRegion,
                SupportPlanViewSkeleton as WitSupportPlanViewSkeleton,
                SupportPlanViewDeclineReason as WitSupportPlanViewDeclineReason,
                SupportQueryView,
            };
            use self::slicer::types::geometry::{
                ExPolygon as WitExPolygon, Point2 as WitPoint2, Point3, Polygon as WitPolygon,
            };
        },
        // `layer_support_postprocess@2.0.0` consumes support-queries for its
        // structural support-plan view and carries the prior-support-entry
        // records for the shared Layer::SupportPostProcess contract.
        "layer_support_postprocess" => quote! {
            use self::slicer::ir_handles::ir_handles::{
                InfillOutputBuilder, LayerIdx, PaintRegionLayerView,
                PaintSemantic as WitPaintSemantic, PaintValue as WitPaintValue,
                PerimeterOutputBuilder, PerimeterRegionView, PriorSupportEntry,
                QuartileBand as WitQuartileBand,
                SegmentAnnotationsEntry as WitSegmentAnnotationsEntry,
                SegmentAnnotationsPolygon as WitSegmentAnnotationsPolygon,
                SliceRegionView,
                SurfaceGroup as WitSurfaceGroup, SupportOutputBuilder,
            };
            use self::slicer::support_queries::support_queries::{
                SupportPlanEntryView as WitSupportPlanEntryView,
                SupportPlanViewRole as WitSupportPlanViewRole,
                SupportPlanViewRoleRegion as WitSupportPlanViewRoleRegion,
                SupportPlanViewSkeleton as WitSupportPlanViewSkeleton,
                SupportPlanViewDeclineReason as WitSupportPlanViewDeclineReason,
                SupportQueryView,
            };
            use self::slicer::types::geometry::{
                ExPolygon as WitExPolygon, Point2 as WitPoint2, Point3, Polygon as WitPolygon,
            };
        },
        // Non-consuming light mods (slice_postprocess, perimeters,
        // support_postprocess, anchored_events) use only the WIT types
        // their own WIT references. The full ir-handles set is NOT
        // imported here because those types are not in this mod's
        // per-stage WIT, and the five support-plan view records have
        // moved to the `slicer:support-queries` package —
        // non-consuming stages must not acquire specialist imports.
        _ => quote! {
            use self::slicer::ir_handles::ir_handles::{
                InfillOutputBuilder, LayerIdx, PaintRegionLayerView,
                PaintSemantic as WitPaintSemantic, PaintValue as WitPaintValue,
                PerimeterOutputBuilder, PerimeterRegionView,
                QuartileBand as WitQuartileBand,
                SegmentAnnotationsEntry as WitSegmentAnnotationsEntry,
                SegmentAnnotationsPolygon as WitSegmentAnnotationsPolygon,
                SliceRegionView,
                SurfaceGroup as WitSurfaceGroup, SupportOutputBuilder,
            };
            use self::slicer::types::geometry::{
                ExPolygon as WitExPolygon, Point2 as WitPoint2, Point3, Polygon as WitPolygon,
            };
        },
    };
    quote! { #ir_handles }
}

/// Light helpers for the 6 lighter layer mods (slice_postprocess,
/// perimeters, infill, support, support_postprocess,
/// anchored_events). The 3 heavy mods (perimeters_postprocess,
/// infill_postprocess, path_optimization) use `layer_glue_helpers()`
/// instead, which includes the rich WIT↔IR conversion code for
/// perimeter records and post-processing inputs. The light helpers
/// keep their conversion surface limited to the shared slice and
/// paint records exposed by those stages.
///
/// The shared converters below are emitted for every light stage. The
/// paint-layer adapter and the specialist query adapters are
/// stage-scoped (layer-module-preparation packet, W7b): `layer_infill`
/// gets the support-plan-bearing adapter (support-queries handle from
/// its Guest::run params), `layer_support` the support-queries-only
/// adapter, and every other light stage the core-only adapter — the
/// ir-handles paint view now exposes get-regions/get-custom-regions/
/// layer-index/is-raft only, so non-consuming stages never reference
/// the specialist query types.
///
/// Stage-specific drain bodies and their WIT conversion helpers are
/// emitted by `layer_stage_helpers`.
fn layer_light_helpers(stage: &str) -> TokenStream2 {
    let shared_converters = quote! {
        fn __slicer_wit_point2_to_ir(p: &WitPoint2) -> ::slicer_ir::Point2 {
            ::slicer_ir::Point2 { x: p.x, y: p.y }
        }

        fn __slicer_wit_polygon_to_ir(p: &WitPolygon) -> ::slicer_ir::Polygon {
            ::slicer_ir::Polygon {
                points: p.points.iter().map(__slicer_wit_point2_to_ir).collect(),
            }
        }

        fn __slicer_wit_expolygon_to_ir(ep: &WitExPolygon) -> ::slicer_ir::ExPolygon {
            ::slicer_ir::ExPolygon {
                contour: __slicer_wit_polygon_to_ir(&ep.contour),
                holes: ep.holes.iter().map(__slicer_wit_polygon_to_ir).collect(),
            }
        }

        fn __slicer_wit_quartileband_to_ir(
            qb: &WitQuartileBand,
        ) -> ::slicer_ir::slice_ir::QuartileBand {
            ::slicer_ir::slice_ir::QuartileBand {
                quartile: qb.quartile,
                polygons: qb.polygons.iter().map(__slicer_wit_expolygon_to_ir).collect(),
            }
        }

        fn __slicer_wit_surfacegroup_to_ir(sg: &WitSurfaceGroup) -> ::slicer_ir::SurfaceGroup {
            ::slicer_ir::SurfaceGroup {
                id: sg.id,
                facet_indices: sg.facet_indices.clone(),
                z_min: sg.z_min,
                z_max: sg.z_max,
                area_mm2: sg.area_mm2,
                printable: sg.printable,
                shell_count: sg.shell_count,
            }
        }

        fn __slicer_wit_semantic_to_ir(s: &WitPaintSemantic) -> ::std::result::Result<::slicer_ir::PaintSemantic, ::slicer_sdk::error::ModuleError> {
            match s {
                WitPaintSemantic::Material => Ok(::slicer_ir::PaintSemantic::Material),
                WitPaintSemantic::FuzzySkin => Ok(::slicer_ir::PaintSemantic::FuzzySkin),
                WitPaintSemantic::SupportEnforcer => Ok(::slicer_ir::PaintSemantic::SupportEnforcer),
                WitPaintSemantic::SupportBlocker => Ok(::slicer_ir::PaintSemantic::SupportBlocker),
                WitPaintSemantic::Custom(s) => ::slicer_ir::PaintSemantic::custom(s.clone()).map_err(::slicer_sdk::paint_wire::custom_semantic_error),
            }
        }

        fn __slicer_wit_paintvalue_to_ir(v: &WitPaintValue) -> ::slicer_ir::PaintValue {
            match v {
                WitPaintValue::Flag(b) => ::slicer_ir::PaintValue::Flag(*b),
                WitPaintValue::Scalar(f) => ::slicer_ir::PaintValue::Scalar(*f),
                WitPaintValue::ToolIndex(i) => ::slicer_ir::PaintValue::ToolIndex(*i),
            }
        }

        fn __slicer_segment_annotations_to_ir(
            entries: &[WitSegmentAnnotationsEntry],
        ) -> ::std::result::Result<
            ::std::collections::HashMap<
                ::slicer_ir::PaintSemantic,
                ::std::vec::Vec<::std::vec::Vec<::core::option::Option<::slicer_ir::PaintValue>>>,
            >,
            ::slicer_sdk::error::ModuleError,
        > {
            let mut map = ::std::collections::HashMap::new();
            for entry in entries {
                let semantic = __slicer_wit_semantic_to_ir(&entry.semantic)?;
                let polygons: ::std::vec::Vec<_> = entry
                    .polygons
                    .iter()
                    .map(|polygon: &WitSegmentAnnotationsPolygon| {
                        polygon
                            .values
                            .iter()
                            .map(|value| value.as_ref().map(__slicer_wit_paintvalue_to_ir))
                            .collect()
                    })
                    .collect();
                map.insert(semantic, polygons);
            }
            Ok(map)
        }

        fn __slicer_adapt_slice_regions(
            regions: &[SliceRegionView],
        ) -> ::std::result::Result<
            ::std::vec::Vec<::slicer_sdk::views::SliceRegionView>,
            ::slicer_sdk::error::ModuleError,
        > {
            let mut out = ::std::vec::Vec::with_capacity(regions.len());
            for r in regions.iter() {
                let polys: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .polygons()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                let infill: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .infill_areas()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                let segment_annotations =
                    __slicer_segment_annotations_to_ir(&r.segment_annotations())?;
                let region_id: ::slicer_ir::RegionId = __slicer_parse_region_id(&r.region_id())
                    .map_err(|message| ::slicer_sdk::error::ModuleError::fatal(3, message))?;
                let mut sdk_view = ::slicer_sdk::views::SliceRegionView::default();
                sdk_view.set_object_id(r.object_id());
                sdk_view.set_region_id(region_id);
                sdk_view.set_polygons(polys);
                sdk_view.set_infill_areas(infill);
                sdk_view.set_effective_layer_height(r.effective_layer_height());
                sdk_view.set_z(r.z());
                sdk_view.set_needs_support(r.needs_support());
                sdk_view.set_has_nonplanar(r.has_nonplanar());
                sdk_view.set_segment_annotations(segment_annotations);
                let variant_chain: ::std::vec::Vec<(
                    ::std::string::String,
                    ::slicer_ir::PaintValue,
                )> = r
                    .variant_chain()
                    .iter()
                    .map(|(name, value)| {
                        (name.clone(), __slicer_wit_paintvalue_to_ir(value))
                    })
                    .collect();
                sdk_view.set_variant_chain(variant_chain);
                sdk_view.set_top_shell_index(r.top_shell_index());
                sdk_view.set_bottom_shell_index(r.bottom_shell_index());
                let top_fill: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .top_solid_fill()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                let bottom_fill: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .bottom_solid_fill()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                let bridge_areas: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .bridge_areas()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                let internal_bridge_areas: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .internal_bridge_areas()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                // Ticket 19 (R1): this field was never marshalled, so every
                // guest saw an empty `internal_solid_fill` and the shell
                // shadow read as exposed top.
                let internal_solid_fill: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .internal_solid_fill()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                let sparse_infill_area: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .sparse_infill_area()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                let top_surface_polygons: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .top_surface_polygons()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                let bottom_surface_polygons: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .bottom_surface_polygons()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                sdk_view.set_top_solid_fill(
                    top_fill,
                );
                sdk_view.set_bottom_solid_fill(
                    bottom_fill,
                );
                sdk_view.set_top_surface_polygons(top_surface_polygons);
                sdk_view.set_bottom_surface_polygons(bottom_surface_polygons);
                sdk_view.set_is_bridge(r.is_bridge());
                sdk_view.set_bridge_areas(bridge_areas);
                sdk_view.set_internal_bridge_areas(internal_bridge_areas);
                sdk_view.set_internal_bridge_angles_deg(r.internal_bridge_angles_deg());
                sdk_view.set_internal_solid_fill(internal_solid_fill);
                sdk_view.set_bridge_orientation_deg(r.bridge_orientation_deg());
                sdk_view.set_sparse_infill_area(sparse_infill_area);
                sdk_view.set_sparse_infill_height_mm(r.sparse_infill_height_mm());
                let combined_sparse_infill_areas: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .combined_sparse_infill_areas()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                sdk_view.set_combined_sparse_infill_areas(combined_sparse_infill_areas);
                let sparse_infill_void_areas: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .sparse_infill_void_areas()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                sdk_view.set_sparse_infill_void_areas(sparse_infill_void_areas);
                let raft_fill: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .raft_fill()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                sdk_view.set_raft_fill(raft_fill);
                sdk_view.set_held_claims(r.held_claims());
                sdk_view.set_config(__slicer_adapt_config_flat(&r.config()));
                let overhang_areas: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .overhang_areas()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                let overhang_quartile_polygons: ::std::vec::Vec<
                    ::slicer_ir::slice_ir::QuartileBand,
                > = r
                    .overhang_quartile_polygons()
                    .iter()
                    .map(__slicer_wit_quartileband_to_ir)
                    .collect();
                let prev_layer_boundary: ::std::vec::Vec<::slicer_ir::ExPolygon> = r
                    .prev_layer_boundary()
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect();
                sdk_view.set_overhang_areas(
                    overhang_areas,
                );
                sdk_view.set_overhang_band_width_mm(r.overhang_band_width_mm());
                sdk_view.set_overhang_quartile_polygons(overhang_quartile_polygons);
                sdk_view.set_prev_layer_boundary(prev_layer_boundary);
                sdk_view.set_surface_group(
                    r.surface_group()
                        .as_ref()
                        .map(__slicer_wit_surfacegroup_to_ir),
                );
                out.push(sdk_view);
            }
            Ok(out)
        }

    };

    // Stage-scoped paint-layer and specialist query adapters
    // (layer-module-preparation packet, W7b). The consumer variants
    // take the specialist query handles straight from Guest::run and
    // keep compositing the SDK facade behind them; the non-consumer
    // variant composes core-only (layer index + is-raft), because the
    // core ir-handles paint view no longer carries support-plan /
    // raft / lightning query methods.
    let support_query_adapters = quote! {
        // NOTE: `__slicer_ir_variant_chain_to_wit` comes from
        // `ir_to_wit_paint_helpers`, spliced in by `layer_stage_helpers`; the
        // specialist adapters below call it. Query keys come from host views,
        // which carry no `Custom` value, so its error is not expected here;
        // it is still propagated like every other conversion.

        fn __slicer_support_plan_from_view(
            support_queries: &SupportQueryView,
            keys: &[(::std::string::String, ::slicer_ir::RegionId, ::std::vec::Vec<(::std::string::String, ::slicer_ir::PaintValue)>)],
        ) -> ::std::result::Result<
            ::std::sync::Arc<::slicer_ir::SupportPlanIR>,
            ::slicer_sdk::error::ModuleError,
        > {
            let mut entries = ::std::vec::Vec::new();
            for (object_id, region_id, chain) in keys.iter() {
                let region_id_str = region_id.to_string();
                let wit_chain = __slicer_ir_variant_chain_to_wit(chain)?;
                for entry in support_queries.support_plan_entries(object_id, &region_id_str, &wit_chain) {
                    entries.push(::slicer_ir::SupportPlanEntry {
                        global_layer_index: entry.global_layer_index,
                        object_id: entry.object_id,
                        region_id: __slicer_parse_region_id(&entry.region_id)
                            .map_err(|message| ::slicer_sdk::error::ModuleError::fatal(3, message))?,
                        family_id: entry.family_id,
                        demand_ids: entry.demand_ids,
                        body_ids: entry.body_ids,
                        anchor_layer_index: entry.anchor_layer_index,
                        anchor_z: entry.anchor_z,
                        roles: entry.roles.into_iter().map(|role| ::slicer_ir::SupportPlanRoleRegion {
                            role: match role.role {
                                WitSupportPlanViewRole::SupportBody => ::slicer_ir::SupportPlanRole::SupportBody,
                                WitSupportPlanViewRole::TopInterface => ::slicer_ir::SupportPlanRole::TopInterface,
                                WitSupportPlanViewRole::BaseInterface => ::slicer_ir::SupportPlanRole::BaseInterface,
                                WitSupportPlanViewRole::BottomInterface => ::slicer_ir::SupportPlanRole::BottomInterface,
                                WitSupportPlanViewRole::RaftRelated => ::slicer_ir::SupportPlanRole::RaftRelated,
                            },
                            regions: role.regions.iter().map(__slicer_wit_expolygon_to_ir).collect(),
                        }).collect(),
                        skeleton: entry.skeleton.map(|s| ::slicer_ir::SupportPlanSkeleton {
                            points: s.points.into_iter().map(|p| ::slicer_ir::Point3 { x: p.x, y: p.y, z: p.z }).collect(),
                            wall_counts: s.wall_counts,
                        }),
                        capabilities: entry.capabilities,
                        provenance: entry.provenance,
                        decline_reason: entry.decline_reason.map(|reason| match reason {
                            WitSupportPlanViewDeclineReason::DeclinedPolicy => ::slicer_ir::SupportPlanDeclineReason::DeclinedPolicy,
                            WitSupportPlanViewDeclineReason::NoRoute => ::slicer_ir::SupportPlanDeclineReason::NoRoute,
                            WitSupportPlanViewDeclineReason::Blocked => ::slicer_ir::SupportPlanDeclineReason::Blocked,
                            WitSupportPlanViewDeclineReason::UnsupportedMode => ::slicer_ir::SupportPlanDeclineReason::UnsupportedMode,
                        }),
                        // Chain provenance = the query key:
                        // `support-plan-entry-view` carries no chain of its
                        // own, so the (object, region, chain) triple of the
                        // query IS the entry's chain identity. Never erase it
                        // and never re-derive it from a sibling or request id.
                        variant_chain: chain.clone(),
                    });
                }
            }
            // Raft is print-wide configuration, not per-(layer, region) work:
            // reconstruct it once, outside the key loop, from the query
            // view's print-wide raft-plan(), with no layer filter.
            let raft_plan = support_queries.raft_plan().map(|raft| ::slicer_ir::RaftPlan {
                raft_layers: raft.raft_layers,
                raft_first_layer_density: raft.raft_first_layer_density,
                base_raft_layers: raft.base_raft_layers,
                interface_raft_layers: raft.interface_raft_layers,
            });
            Ok(::std::sync::Arc::new(::slicer_ir::SupportPlanIR { entries, raft_plan, ..::core::default::Default::default() }))
        }
    };

    let paint_adapters = match stage {
        "layer_infill" => quote! {
            #support_query_adapters

            fn __slicer_adapt_paint_layer(
                paint: &PaintRegionLayerView,
                keys: &[(::std::string::String, ::slicer_ir::RegionId, ::std::vec::Vec<(::std::string::String, ::slicer_ir::PaintValue)>)],
                support_queries: &SupportQueryView,
            ) -> ::std::result::Result<
                ::slicer_sdk::traits::PaintRegionLayerView,
                ::slicer_sdk::error::ModuleError,
            > {
                let layer_idx = paint.layer_index() as u32;
                Ok(::slicer_sdk::traits::PaintRegionLayerView::new(layer_idx)
                    .with_support_plan(__slicer_support_plan_from_view(support_queries, keys)?)
                    .with_is_raft(paint.is_raft()))
            }
        },
        "layer_support" => quote! {
            #support_query_adapters

            fn __slicer_adapt_paint_layer(
                paint: &PaintRegionLayerView,
                keys: &[(::std::string::String, ::slicer_ir::RegionId, ::std::vec::Vec<(::std::string::String, ::slicer_ir::PaintValue)>)],
                support_queries: &SupportQueryView,
            ) -> ::std::result::Result<
                ::slicer_sdk::traits::PaintRegionLayerView,
                ::slicer_sdk::error::ModuleError,
            > {
                let layer_idx = paint.layer_index() as u32;
                Ok(::slicer_sdk::traits::PaintRegionLayerView::new(layer_idx)
                    .with_support_plan(__slicer_support_plan_from_view(support_queries, keys)?)
                    .with_is_raft(paint.is_raft()))
            }
        },
        // `Layer::SupportPostProcess` @2.0.0 consumes the support-queries
        // handle for its structural support-plan view; it has no paint view.
        "layer_support_postprocess" => quote! {
            #support_query_adapters
        },
        // Non-consuming light stages (slice_postprocess, perimeters,
        // support_postprocess, anchored_events) never see the specialist
        // query handles; the core ir-handles paint view now supplies
        // layer-index and is-raft only, so the facade composes exactly
        // that.
        _ => quote! {
            fn __slicer_adapt_paint_layer(
                paint: &PaintRegionLayerView,
            ) -> ::slicer_sdk::traits::PaintRegionLayerView {
                let layer_idx = paint.layer_index() as u32;
                ::slicer_sdk::traits::PaintRegionLayerView::new(layer_idx)
                    .with_is_raft(paint.is_raft())
            }
        },
    };

    quote! { #shared_converters #paint_adapters }
}

/// Emit one exhaustive WIT-to-IR role conversion for a generated world.
fn role_wit_to_ir_tokens(name: &syn::Ident, wit_role: TokenStream2) -> TokenStream2 {
    quote! {
        fn #name(r: &#wit_role) -> ::slicer_ir::ExtrusionRole {
            match r {
                #wit_role::OuterWall => ::slicer_ir::ExtrusionRole::OuterWall,
                #wit_role::InnerWall => ::slicer_ir::ExtrusionRole::InnerWall,
                #wit_role::ThinWall => ::slicer_ir::ExtrusionRole::ThinWall,
                #wit_role::TopSolidInfill => ::slicer_ir::ExtrusionRole::TopSolidInfill,
                #wit_role::BottomSolidInfill => ::slicer_ir::ExtrusionRole::BottomSolidInfill,
                #wit_role::SparseInfill => ::slicer_ir::ExtrusionRole::SparseInfill,
                #wit_role::SupportMaterial => ::slicer_ir::ExtrusionRole::SupportMaterial,
                #wit_role::SupportInterface => ::slicer_ir::ExtrusionRole::SupportInterface,
                #wit_role::SupportBaseInterface => ::slicer_ir::ExtrusionRole::SupportBaseInterface,
                #wit_role::Ironing => ::slicer_ir::ExtrusionRole::Ironing,
                #wit_role::BridgeInfill => ::slicer_ir::ExtrusionRole::BridgeInfill,
                #wit_role::InternalBridgeInfill => ::slicer_ir::ExtrusionRole::InternalBridgeInfill,
                #wit_role::WipeTower => ::slicer_ir::ExtrusionRole::WipeTower,
                #wit_role::Custom(s) if s == "slicer.builtin/prime-tower@1" => {
                    ::slicer_ir::ExtrusionRole::PrimeTower
                }
                #wit_role::Custom(s) if s == "slicer.builtin/skirt@1" => {
                    ::slicer_ir::ExtrusionRole::Skirt
                }
                #wit_role::Custom(s) if s == "slicer.builtin/brim@1" => {
                    ::slicer_ir::ExtrusionRole::Brim
                }
                #wit_role::Custom(s) if s == "slicer.builtin/internal-solid-infill@1" => {
                    ::slicer_ir::ExtrusionRole::InternalSolidInfill
                }
                #wit_role::Custom(s) if s == "slicer.builtin/overhang-perimeter@1" => {
                    ::slicer_ir::ExtrusionRole::OverhangPerimeter
                }
                #wit_role::Custom(s) => ::slicer_ir::ExtrusionRole::Custom(s.clone()),
                #wit_role::GapFill => ::slicer_ir::ExtrusionRole::GapFill,
                #wit_role::RaftInfill => ::slicer_ir::ExtrusionRole::RaftInfill,
            }
        }
    }
}

/// Emit one exhaustive IR-to-WIT role conversion for a generated world.
fn role_ir_to_wit_tokens(name: &syn::Ident, wit_role: TokenStream2) -> TokenStream2 {
    quote! {
        fn #name(r: &::slicer_ir::ExtrusionRole) -> #wit_role {
            match r {
                ::slicer_ir::ExtrusionRole::OuterWall => #wit_role::OuterWall,
                ::slicer_ir::ExtrusionRole::InnerWall => #wit_role::InnerWall,
                ::slicer_ir::ExtrusionRole::ThinWall => #wit_role::ThinWall,
                ::slicer_ir::ExtrusionRole::TopSolidInfill => #wit_role::TopSolidInfill,
                ::slicer_ir::ExtrusionRole::BottomSolidInfill => #wit_role::BottomSolidInfill,
                ::slicer_ir::ExtrusionRole::SparseInfill => #wit_role::SparseInfill,
                ::slicer_ir::ExtrusionRole::SupportMaterial => #wit_role::SupportMaterial,
                ::slicer_ir::ExtrusionRole::SupportInterface => #wit_role::SupportInterface,
                ::slicer_ir::ExtrusionRole::SupportBaseInterface => #wit_role::SupportBaseInterface,
                ::slicer_ir::ExtrusionRole::Ironing => #wit_role::Ironing,
                ::slicer_ir::ExtrusionRole::BridgeInfill => #wit_role::BridgeInfill,
                ::slicer_ir::ExtrusionRole::InternalBridgeInfill => #wit_role::InternalBridgeInfill,
                ::slicer_ir::ExtrusionRole::WipeTower => #wit_role::WipeTower,
                ::slicer_ir::ExtrusionRole::Custom(s) => #wit_role::Custom(s.clone()),
                ::slicer_ir::ExtrusionRole::PrimeTower => {
                    #wit_role::Custom(::std::string::String::from("slicer.builtin/prime-tower@1"))
                }
                ::slicer_ir::ExtrusionRole::Skirt => {
                    #wit_role::Custom(::std::string::String::from("slicer.builtin/skirt@1"))
                }
                ::slicer_ir::ExtrusionRole::Brim => {
                    #wit_role::Custom(::std::string::String::from("slicer.builtin/brim@1"))
                }
                ::slicer_ir::ExtrusionRole::InternalSolidInfill => {
                    #wit_role::Custom(::std::string::String::from(
                        "slicer.builtin/internal-solid-infill@1",
                    ))
                }
                ::slicer_ir::ExtrusionRole::OverhangPerimeter => {
                    #wit_role::Custom(::std::string::String::from(
                        "slicer.builtin/overhang-perimeter@1",
                    ))
                }
                ::slicer_ir::ExtrusionRole::GapFill => #wit_role::GapFill,
                ::slicer_ir::ExtrusionRole::RaftInfill => #wit_role::RaftInfill,
            }
        }
    }
}

fn layer_glue_helpers() -> TokenStream2 {
    let wit_role_to_ir = role_wit_to_ir_tokens(
        &format_ident!("__slicer_wit_role_to_ir"),
        quote!(WitExtrusionRole),
    );

    quote! {
        fn __slicer_wit_point2_to_ir(p: &WitPoint2) -> ::slicer_ir::Point2 {
            ::slicer_ir::Point2 { x: p.x, y: p.y }
        }
        fn __slicer_wit_polygon_to_ir(p: &WitPolygon) -> ::slicer_ir::Polygon {
            ::slicer_ir::Polygon {
                points: p.points.iter().map(__slicer_wit_point2_to_ir).collect(),
            }
        }
        fn __slicer_wit_expolygon_to_ir(ep: &WitExPolygon) -> ::slicer_ir::ExPolygon {
            ::slicer_ir::ExPolygon {
                contour: __slicer_wit_polygon_to_ir(&ep.contour),
                holes: ep.holes.iter().map(__slicer_wit_polygon_to_ir).collect(),
            }
        }
        #wit_role_to_ir
        fn __slicer_wit_point3w_to_ir(p: &WitPoint3WithWidth) -> ::slicer_ir::Point3WithWidth {
            ::slicer_ir::Point3WithWidth {
                x: p.x, y: p.y, z: p.z, width: p.width, flow_factor: p.flow_factor,
                overhang_quartile: p.overhang_quartile, dist_to_top_mm: 0.0,
                overhang_distance_mm: p.overhang_distance_mm,
            }
        }
        fn __slicer_wit_path_to_ir(p: &WitExtrusionPath3d) -> ::slicer_ir::ExtrusionPath3D {
            ::slicer_ir::ExtrusionPath3D {
                points: p.points.iter().map(__slicer_wit_point3w_to_ir).collect(),
                role: __slicer_wit_role_to_ir(&p.role), speed_factor: p.speed_factor,
                tool_index: p.tool_index,
                order_lock: p.order_lock,
            }
        }
        fn __slicer_wit_looptype_to_ir(lt: WitWallLoopType) -> ::slicer_ir::LoopType {
            match lt {
                WitWallLoopType::Outer => ::slicer_ir::LoopType::Outer,
                WitWallLoopType::Inner => ::slicer_ir::LoopType::Inner,
                WitWallLoopType::ThinWall => ::slicer_ir::LoopType::ThinWall,
                WitWallLoopType::NonplanarShell => ::slicer_ir::LoopType::NonPlanarShell,
                WitWallLoopType::GapFill => ::slicer_ir::LoopType::GapFill,
                WitWallLoopType::Hole => ::slicer_ir::LoopType::Hole,
            }
        }
        fn __slicer_wit_paintvalue_to_ir(v: &WitPaintValue) -> ::slicer_ir::PaintValue {
            match v {
                WitPaintValue::Flag(b) => ::slicer_ir::PaintValue::Flag(*b),
                WitPaintValue::Scalar(f) => ::slicer_ir::PaintValue::Scalar(*f),
                WitPaintValue::ToolIndex(i) => ::slicer_ir::PaintValue::ToolIndex(*i),
            }
        }
        fn __slicer_wit_feature_to_ir(f: &WitWallFeatureFlag) -> ::slicer_ir::WallFeatureFlags {
            let custom = f.custom.iter()
                .map(|(k, v)| (k.clone(), __slicer_wit_paintvalue_to_ir(v)))
                .collect();
            ::slicer_ir::WallFeatureFlags {
                tool_index: f.tool_index, fuzzy_skin: f.fuzzy_skin,
                is_bridge: f.is_bridge, is_thin_wall: f.is_thin_wall,
                skip_ironing: f.skip_ironing, custom,
            }
        }
        fn __slicer_wit_material_boundary_segment_to_ir(
            seg: &WitMaterialBoundarySegment,
        ) -> ::slicer_ir::MaterialBoundarySegment {
            ::slicer_ir::MaterialBoundarySegment {
                point_range: seg.point_range_start..seg.point_range_end,
                near_tool: seg.near_tool, far_tool: seg.far_tool,
            }
        }
        fn __slicer_wit_boundarytype_to_ir(bt: &WitWallBoundaryType) -> ::slicer_ir::WallBoundaryType {
            match bt {
                WitWallBoundaryType::ExteriorSurface => ::slicer_ir::WallBoundaryType::ExteriorSurface,
                WitWallBoundaryType::Interior => ::slicer_ir::WallBoundaryType::Interior,
                WitWallBoundaryType::MaterialBoundary(segments) => {
                    ::slicer_ir::WallBoundaryType::MaterialBoundary {
                        segments: segments.iter().map(__slicer_wit_material_boundary_segment_to_ir).collect(),
                    }
                }
            }
        }
        fn __slicer_wit_wallloop_to_ir(w: &WitWallLoopView) -> ::slicer_ir::WallLoop {
            let ir_path = __slicer_wit_path_to_ir(&w.path);
            let n_pts = ir_path.points.len();
            ::slicer_ir::WallLoop {
                perimeter_index: w.perimeter_index,
                loop_type: __slicer_wit_looptype_to_ir(w.loop_type),
                path: ir_path,
                width_profile: ::slicer_ir::WidthProfile {
                    widths: (0..n_pts).map(|_| 0.4_f32).collect(),
                },
                feature_flags: w.feature_flags.iter().map(__slicer_wit_feature_to_ir).collect(),
                boundary_type: __slicer_wit_boundarytype_to_ir(&w.boundary_type),
            }
        }
        fn __slicer_adapt_seam_position(sp: WitSeamPosition) -> ::slicer_ir::SeamPosition {
            ::slicer_ir::SeamPosition {
                point: __slicer_wit_point3w_to_ir(&sp.point), wall_index: sp.wall_index,
            }
        }
        fn __slicer_adapt_seam_candidate(sc: &WitSeamCandidate) -> ::slicer_ir::SeamCandidate {
            ::slicer_ir::SeamCandidate {
                position: ::slicer_ir::Point3WithWidth {
                    x: sc.position.x, y: sc.position.y, z: sc.position.z,
                    width: 0.0, flow_factor: 1.0, overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                },
                score: sc.score, reason: ::slicer_ir::SeamReason::Aligned,
            }
        }
        fn __slicer_adapt_perimeter_regions(
            regions: &[PerimeterRegionView],
        ) -> ::std::result::Result<
            ::std::vec::Vec<::slicer_sdk::views::PerimeterRegionView>,
            ::slicer_sdk::error::ModuleError,
        > {
            let mut out = ::std::vec::Vec::with_capacity(regions.len());
            for r in regions.iter() {
                let walls = r.wall_loops().iter().map(__slicer_wit_wallloop_to_ir).collect();
                let infill = r.infill_areas().iter().map(__slicer_wit_expolygon_to_ir).collect();
                let region_id: ::slicer_ir::RegionId = __slicer_parse_region_id(&r.region_id())
                    .map_err(|message| ::slicer_sdk::error::ModuleError::fatal(3, message))?;
                let resolved_seam = r.resolved_seam().map(__slicer_adapt_seam_position);
                let seam_candidates = r.seam_candidates().iter().map(__slicer_adapt_seam_candidate).collect();
                let variant_chain = r.variant_chain().iter().map(|(semantic, value)| {
                    (semantic.clone(), __slicer_wit_paintvalue_to_ir(value))
                }).collect();
                let mut perimeter_view = ::slicer_sdk::views::PerimeterRegionView::default();
                perimeter_view.set_object_id(r.object_id());
                perimeter_view.set_region_id(region_id);
                perimeter_view.set_variant_chain(variant_chain);
                perimeter_view.set_wall_loops(walls);
                perimeter_view.set_infill_areas(infill);
                perimeter_view.set_seam_candidates(seam_candidates);
                perimeter_view.set_resolved_seam(resolved_seam);
                perimeter_view.set_sparse_infill_area(r.sparse_infill_area().iter().map(__slicer_wit_expolygon_to_ir).collect());
                perimeter_view.set_top_solid_fill(r.top_solid_fill().iter().map(__slicer_wit_expolygon_to_ir).collect());
                perimeter_view.set_bottom_solid_fill(r.bottom_solid_fill().iter().map(__slicer_wit_expolygon_to_ir).collect());
                perimeter_view.set_internal_solid_fill(r.internal_solid_fill().iter().map(__slicer_wit_expolygon_to_ir).collect());
                perimeter_view.set_bridge_areas(r.bridge_areas().iter().map(__slicer_wit_expolygon_to_ir).collect());
                perimeter_view.set_raft_fill(r.raft_fill().iter().map(__slicer_wit_expolygon_to_ir).collect());
                perimeter_view.set_z(r.z());
                perimeter_view.set_effective_layer_height(r.effective_layer_height());
                perimeter_view.set_top_shell_index(r.top_shell_index());
                perimeter_view.set_bottom_shell_index(r.bottom_shell_index());
                perimeter_view.set_tool_index(r.tool_index());
                perimeter_view.set_wall_source_region_id(
                    r.wall_source_region_id()
                        .map(|s| __slicer_parse_region_id(&s))
                        .transpose()
                        .map_err(|message| ::slicer_sdk::error::ModuleError::fatal(3, message))?,
                );
                perimeter_view.set_config(__slicer_adapt_config_flat(&r.config()));
                out.push(perimeter_view);
            }
            Ok(out)
        }
    }
}

/// Stage-specific drain bodies and the WIT conversion helpers they require.
/// Keeping them out of the general helpers prevents unrelated per-stage
/// bindgen modules from needing these types in scope.
fn layer_stage_helpers(stage: &str) -> TokenStream2 {
    let paint_helpers = ir_to_wit_paint_helpers(quote! { WitPaintValue });
    let ir_role_to_wit = role_ir_to_wit_tokens(
        &format_ident!("__slicer_ir_role_to_wit"),
        quote!(WitExtrusionRole),
    );
    let anchored_role_to_wit = role_ir_to_wit_tokens(
        &format_ident!("__slicer_ir_anchored_role_to_wit"),
        quote!(AnchoredWitExtrusionRole),
    );
    let wit_role_to_ir = role_wit_to_ir_tokens(
        &format_ident!("__slicer_wit_role_to_ir"),
        quote!(WitExtrusionRole),
    );

    let ir_role_and_path_helpers = quote! {
        #paint_helpers

        #ir_role_to_wit

        fn __slicer_ir_path_to_wit(p: &::slicer_ir::ExtrusionPath3D) -> WitExtrusionPath3d {
            WitExtrusionPath3d {
                points: p.points.iter().map(|pt| WitPoint3WithWidth {
                    x: pt.x, y: pt.y, z: pt.z, width: pt.width, flow_factor: pt.flow_factor,
                    overhang_quartile: pt.overhang_quartile,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: pt.overhang_distance_mm,
                }).collect(),
                role: __slicer_ir_role_to_wit(&p.role),
                speed_factor: p.speed_factor,
                tool_index: p.tool_index,
                order_lock: p.order_lock,
            }
        }
    };

    let ir_expolygon_helpers = quote! {
        fn __slicer_ir_point2_to_wit(p: &::slicer_ir::Point2) -> WitPoint2 {
            WitPoint2 { x: p.x, y: p.y }
        }

        fn __slicer_ir_polygon_to_wit(p: &::slicer_ir::Polygon) -> WitPolygon {
            WitPolygon { points: p.points.iter().map(__slicer_ir_point2_to_wit).collect() }
        }

        fn __slicer_ir_expolygon_to_wit(ep: &::slicer_ir::ExPolygon) -> WitExPolygon {
            WitExPolygon {
                contour: __slicer_ir_polygon_to_wit(&ep.contour),
                holes: ep.holes.iter().map(__slicer_ir_polygon_to_wit).collect(),
            }
        }
    };

    let perimeter_helpers = quote! {
        #ir_role_and_path_helpers
        #ir_expolygon_helpers

        fn __slicer_ir_looptype_to_wit(lt: &::slicer_ir::LoopType) -> WitWallLoopType {
            match lt {
                ::slicer_ir::LoopType::Outer => WitWallLoopType::Outer,
                ::slicer_ir::LoopType::Inner => WitWallLoopType::Inner,
                ::slicer_ir::LoopType::ThinWall => WitWallLoopType::ThinWall,
                ::slicer_ir::LoopType::NonPlanarShell => WitWallLoopType::NonplanarShell,
                ::slicer_ir::LoopType::GapFill => WitWallLoopType::GapFill,
                ::slicer_ir::LoopType::Hole => WitWallLoopType::Hole,
                _ => WitWallLoopType::Outer,
            }
        }

        fn __slicer_ir_feature_to_wit(
            f: &::slicer_ir::WallFeatureFlags,
        ) -> ::std::result::Result<WitWallFeatureFlag, ::slicer_sdk::error::ModuleError> {
            Ok(WitWallFeatureFlag {
                tool_index: f.tool_index,
                fuzzy_skin: f.fuzzy_skin,
                is_bridge: f.is_bridge,
                is_thin_wall: f.is_thin_wall,
                skip_ironing: f.skip_ironing,
                custom: ::slicer_sdk::paint_wire::wire_wall_feature_flags_custom(&f.custom)?
                    .into_iter()
                    .map(|(key, value)| (key, __slicer_wire_paint_value(value)))
                    .collect(),
            })
        }

        fn __slicer_ir_material_boundary_segment_to_wit(
            seg: &::slicer_ir::MaterialBoundarySegment,
        ) -> WitMaterialBoundarySegment {
            WitMaterialBoundarySegment {
                point_range_start: seg.point_range.start,
                point_range_end: seg.point_range.end,
                near_tool: seg.near_tool,
                far_tool: seg.far_tool,
            }
        }

        fn __slicer_ir_boundarytype_to_wit(bt: &::slicer_ir::WallBoundaryType) -> WitWallBoundaryType {
            match bt {
                ::slicer_ir::WallBoundaryType::ExteriorSurface => WitWallBoundaryType::ExteriorSurface,
                ::slicer_ir::WallBoundaryType::Interior => WitWallBoundaryType::Interior,
                ::slicer_ir::WallBoundaryType::MaterialBoundary { segments } => {
                    WitWallBoundaryType::MaterialBoundary(
                        segments.iter().map(__slicer_ir_material_boundary_segment_to_wit).collect(),
                    )
                }
            }
        }

        fn __slicer_ir_wallloop_to_wit(
            w: &::slicer_ir::WallLoop,
        ) -> ::std::result::Result<WitWallLoopView, ::slicer_sdk::error::ModuleError> {
            Ok(WitWallLoopView {
                perimeter_index: w.perimeter_index,
                loop_type: __slicer_ir_looptype_to_wit(&w.loop_type),
                path: __slicer_ir_path_to_wit(&w.path),
                feature_flags: w
                    .feature_flags
                    .iter()
                    .map(__slicer_ir_feature_to_wit)
                    .collect::<::std::result::Result<_, _>>()?,
                boundary_type: __slicer_ir_boundarytype_to_wit(&w.boundary_type),
            })
        }
    };

    let drain_perimeter = quote! {
        fn __slicer_drain_perimeter(
            sdk: &::slicer_sdk::builders::PerimeterOutputBuilder,
            wit: &PerimeterOutputBuilder,
        ) -> ::std::result::Result<(), ::slicer_sdk::error::ModuleError> {
            let wall_loops = sdk.wall_loops();
            let wall_loop_origins = sdk.wall_loop_origins();
            for (i, w) in wall_loops.iter().enumerate() {
                if let Some(origin) = &wall_loop_origins[i] {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                let _ = wit.push_wall_loop(&__slicer_ir_wallloop_to_wit(w)?);
            }
            // Preserve each SDK set-infill-areas call's origin while draining.
            let infill_areas = sdk.infill_areas();
            let infill_areas_origins = sdk.infill_areas_origins();
            for (i, call_areas) in infill_areas.iter().enumerate() {
                let areas: ::std::vec::Vec<WitExPolygon> =
                    call_areas.iter().map(__slicer_ir_expolygon_to_wit).collect();
                if !areas.is_empty() {
                    if let Some(origin) = &infill_areas_origins[i] {
                        let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                        let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                    }
                    let _ = wit.set_infill_areas(&areas);
                }
            }
            let seam_candidates = sdk.seam_candidates();
            let seam_candidate_origins = sdk.seam_candidate_origins();
            for (i, (pos, score)) in seam_candidates.iter().enumerate() {
                if let Some(origin) = &seam_candidate_origins[i] {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                if wit
                    .push_seam_candidate(
                        WitPoint3 { x: pos.x as f32, y: pos.y as f32, z: pos.z as f32 },
                        *score,
                    )
                    .is_err()
                {
                    ::slicer_sdk::host::log_warn(&::std::format!(
                        "seam candidate at ({}, {}, {}) rejected by host and dropped",
                        pos.x, pos.y, pos.z
                    ));
                }
            }
            let rotated_wall_loops = sdk.rotated_wall_loops();
            let rotated_wall_loop_origins = sdk.rotated_wall_loop_origins();
            for (i, (pos, wall_index, loop_)) in rotated_wall_loops.iter().enumerate() {
                if let Some(origin) = &rotated_wall_loop_origins[i] {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                let _ = wit.push_reordered_wall_loop(
                    WitPoint3WithWidth {
                        x: pos.x,
                        y: pos.y,
                        z: pos.z,
                        width: pos.width,
                        flow_factor: pos.flow_factor,
                        overhang_quartile: pos.overhang_quartile,
                        dist_to_top_mm: 0.0,
                        overhang_distance_mm: pos.overhang_distance_mm,
                    },
                    *wall_index,
                    &__slicer_ir_wallloop_to_wit(loop_)?,
                );
            }
            // Forward the resolved seam under its own origin, as the native
            // leg's `collect_perimeter` does. Converting the origin chain
            // first makes a `Custom` value fatal here exactly as natively.
            if let Some(seam) = sdk.resolved_seam() {
                if let Some(origin) = sdk.resolved_seam_origin() {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                if wit
                    .push_resolved_seam(
                        WitPoint3 { x: seam.point.x, y: seam.point.y, z: seam.point.z },
                        seam.wall_index,
                    )
                    .is_err()
                {
                    ::slicer_sdk::host::log_warn(&::std::format!(
                        "resolved seam at ({}, {}, {}) rejected by host and dropped",
                        seam.point.x, seam.point.y, seam.point.z
                    ));
                }
            } else if let Some(origin) = sdk.resolved_seam_origin() {
                __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
            }
            Ok(())
        }
    };

    let drain_infill = quote! {
        fn __slicer_drain_infill(
            sdk: &::slicer_sdk::builders::InfillOutputBuilder,
            wit: &InfillOutputBuilder,
        ) -> ::std::result::Result<(), ::slicer_sdk::error::ModuleError> {
            let sparse = sdk.sparse_paths();
            let sparse_origins = sdk.sparse_path_origins();
            for (i, p) in sparse.iter().enumerate() {
                if let Some(origin) = &sparse_origins[i] {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                let _ = wit.push_sparse_path(&__slicer_ir_path_to_wit(p));
            }
            let solid = sdk.solid_paths();
            let solid_origins = sdk.solid_path_origins();
            for (i, p) in solid.iter().enumerate() {
                if let Some(origin) = &solid_origins[i] {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                let _ = wit.push_solid_path(&__slicer_ir_path_to_wit(p));
            }
            let ironing = sdk.ironing_paths();
            let ironing_origins = sdk.ironing_path_origins();
            for (i, p) in ironing.iter().enumerate() {
                if let Some(origin) = &ironing_origins[i] {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                let _ = wit.push_ironing_path(&__slicer_ir_path_to_wit(p));
            }
            let raft_origins = sdk.raft_fill_origins();
            for (i, polygons) in sdk.raft_fill().iter().enumerate() {
                if let Some(origin) = &raft_origins[i] {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                let areas: ::std::vec::Vec<WitExPolygon> =
                    polygons.iter().map(__slicer_ir_expolygon_to_wit).collect();
                let _ = wit.push_raft_fill(&areas);
            }
            let narrow_origins = sdk.narrow_internal_solid_fill_origins();
            for (i, polygons) in sdk.narrow_internal_solid_fill().iter().enumerate() {
                if let Some(origin) = &narrow_origins[i] {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                let areas: ::std::vec::Vec<WitExPolygon> =
                    polygons.iter().map(__slicer_ir_expolygon_to_wit).collect();
                let _ = wit.push_narrow_internal_solid_fill(&areas);
            }
            Ok(())
        }
    };

    let drain_support = quote! {
        fn __slicer_drain_support(
            sdk: &::slicer_sdk::builders::SupportOutputBuilder,
            wit: &SupportOutputBuilder,
        ) -> ::std::result::Result<(), ::slicer_sdk::error::ModuleError> {
            let support_origins = sdk.support_path_origins();
            for (i, p) in sdk.support_paths().iter().enumerate() {
                if let Some(origin) = &support_origins[i] {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                let _ = wit.push_support_path(&__slicer_ir_path_to_wit(p));
            }
            let interface_origins = sdk.interface_path_origins();
            for (i, (p, top)) in sdk.interface_paths().iter().enumerate() {
                if let Some(origin) = &interface_origins[i] {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                let _ = wit.push_interface_path(&__slicer_ir_path_to_wit(p), *top);
            }
            let raft_origins = sdk.raft_path_origins();
            for (i, p) in sdk.raft_paths().iter().enumerate() {
                if let Some(origin) = &raft_origins[i] {
                    let chain = __slicer_ir_variant_chain_to_wit(&origin.variant_chain)?;
                    let _ = wit.set_current_origin(&origin.object_id, &origin.region_id.to_string(), &chain);
                }
                let _ = wit.push_raft_path(&__slicer_ir_path_to_wit(p));
            }
            Ok(())
        }
    };

    let anchored_helpers = quote! {
        use self::slicer::ir_handles::ir_handles::{
            AnchoredEntity as WitAnchoredEntity,
            AnchoredEntityProvenance as WitAnchoredEntityProvenance,
            AnchoredEventRuntimeHooks as WitAnchoredEventRuntimeHooks,
            AnchoredGeometryContract as WitAnchoredGeometryContract,
            OrderedEventCollection as WitOrderedEventCollection,
        };
        use self::slicer::types::geometry::{
            ExtrusionRole as AnchoredWitExtrusionRole,
            Point3WithWidth as AnchoredWitPoint3WithWidth,
        };

        #anchored_role_to_wit

        fn __slicer_ir_anchored_collection_to_wit(
            collection: &::slicer_ir::OrderedEventCollection,
        ) -> WitOrderedEventCollection {
            WitOrderedEventCollection {
                anchor_global_layer_index: collection.anchor_global_layer_index,
                events: collection.events.iter().map(|event| WitAnchoredEntity {
                    local_id: event.local_id,
                    anchor_global_layer_index: event.anchor_global_layer_index,
                    geometry: match event.geometry {
                        ::slicer_ir::AnchoredGeometryContract::Planar { z } =>
                            WitAnchoredGeometryContract::Planar(z),
                        ::slicer_ir::AnchoredGeometryContract::ZSpanning { min_z, max_z } =>
                            WitAnchoredGeometryContract::ZSpanning((min_z, max_z)),
                    },
                    input_capabilities: event.input_capabilities.clone(),
                    output_capabilities: event.output_capabilities.clone(),
                    provenance: WitAnchoredEntityProvenance {
                        requesting_feature: event.provenance.requesting_feature.clone(),
                        source_plan_entry: event.provenance.source_plan_entry.clone(),
                    },
                    path_points: event.path_points.iter().map(|point| AnchoredWitPoint3WithWidth {
                        x: point.x,
                        y: point.y,
                        z: point.z,
                        width: point.width,
                        flow_factor: point.flow_factor,
                        overhang_quartile: point.overhang_quartile,
                        dist_to_top_mm: point.dist_to_top_mm,
                        overhang_distance_mm: point.overhang_distance_mm,
                    }).collect(),
                    role: __slicer_ir_anchored_role_to_wit(&event.role),
                }).collect(),
                runtime_hooks: WitAnchoredEventRuntimeHooks {
                    optimize_paths: collection.runtime_hooks.optimize_paths,
                    account_cooling: collection.runtime_hooks.account_cooling,
                    account_time: collection.runtime_hooks.account_time,
                },
            }
        }

        fn __slicer_drain_anchored_collection(
            sdk: &::slicer_sdk::LayerCollectionBuilder,
            wit: &LayerCollectionBuilder,
        ) -> ::std::result::Result<(), ::std::string::String> {
            if let Some(collection) = sdk.anchored_proposal() {
                wit.set_anchored_event_collection(
                    &__slicer_ir_anchored_collection_to_wit(collection),
                )?;
            }
            Ok(())
        }
    };

    // Packet 09, step 13 (INC-01): one region-id spelling rule, owned by
    // `slicer-ir`, fatal on the guest side exactly as on the host side. This
    // stream is spliced into every `build_layer_*_glue` world module
    // (`#preamble #aliases #helpers #stage_helpers`), so the emitted `fn`
    // sits in the same scope as the `layer_light_helpers` /
    // `layer_glue_helpers` bodies and the per-stage arm bodies that call it.
    // The finalization world keeps its own copy inside
    // `build_finalization_world_glue` (a different world module, so the two
    // do not collide).
    let region_id_parser = quote! {
        fn __slicer_parse_region_id(
            raw: &str,
        ) -> ::std::result::Result<u64, ::std::string::String> {
            ::slicer_ir::parse_canonical_region_id(raw).map_err(|error| error.to_string())
        }
    };

    let stage_specific = match stage {
        "layer_slice_postprocess" => quote! {
            use self::slicer::ir_handles::ir_handles::{
                PaintSemantic as __SlicerWitAnnotationSemantic, RegionKey as WitRegionKey,
                SegmentAnnotationsEntry as __SlicerWitAnnotationEntry,
                SegmentAnnotationsPolygon as __SlicerWitAnnotationPolygon,
            };
        },
        "layer_perimeters" => quote! {
            use self::slicer::ir_handles::ir_handles::{
                MaterialBoundarySegment as WitMaterialBoundarySegment,
                WallBoundaryType as WitWallBoundaryType,
                WallFeatureFlag as WitWallFeatureFlag, WallLoopType as WitWallLoopType,
                WallLoopView as WitWallLoopView,
            };
            use self::slicer::types::geometry::{
                ExtrusionPath3d as WitExtrusionPath3d,
                ExtrusionRole as WitExtrusionRole, Point3 as WitPoint3,
                Point3WithWidth as WitPoint3WithWidth,
            };
            #perimeter_helpers
            #drain_perimeter
        },
        "layer_perimeters_postprocess" => quote! {
            #perimeter_helpers
            #drain_perimeter
        },
        "layer_infill" => quote! {
            use self::slicer::types::geometry::{
                ExtrusionPath3d as WitExtrusionPath3d, ExtrusionRole as WitExtrusionRole,
                Point3WithWidth as WitPoint3WithWidth,
            };
            #ir_expolygon_helpers
            #ir_role_and_path_helpers
            #drain_infill
        },
        "layer_infill_postprocess" => quote! {
            #ir_expolygon_helpers
            #ir_role_and_path_helpers
            #drain_infill
        },
        "layer_support" => quote! {
            use self::slicer::types::geometry::{
                ExtrusionPath3d as WitExtrusionPath3d, ExtrusionRole as WitExtrusionRole,
                Point3WithWidth as WitPoint3WithWidth,
            };
            #ir_role_and_path_helpers
            #drain_support
            #anchored_helpers
        },
        "layer_support_postprocess" => quote! {
            use self::slicer::types::geometry::{
                ExtrusionPath3d as WitExtrusionPath3d, ExtrusionRole as WitExtrusionRole,
                Point3WithWidth as WitPoint3WithWidth,
            };
            use self::slicer::ir_handles::ir_handles::SupportRole as WitSupportRole;
            #ir_role_and_path_helpers
            #wit_role_to_ir
            #drain_support

            fn __slicer_wit_prior_path_to_ir(p: &WitExtrusionPath3d) -> ::slicer_ir::ExtrusionPath3D {
                ::slicer_ir::ExtrusionPath3D {
                    points: p.points.iter().map(|pt| ::slicer_ir::Point3WithWidth {
                        x: pt.x, y: pt.y, z: pt.z, width: pt.width,
                        flow_factor: pt.flow_factor,
                        overhang_quartile: pt.overhang_quartile,
                        dist_to_top_mm: pt.dist_to_top_mm,
                        overhang_distance_mm: pt.overhang_distance_mm,
                    }).collect(),
                    role: __slicer_wit_role_to_ir(&p.role),
                    speed_factor: p.speed_factor,
                    tool_index: p.tool_index,
                    order_lock: p.order_lock,
                }
            }

            fn __slicer_wit_support_role_to_ir(role: &WitSupportRole) -> ::slicer_ir::SupportRole {
                match role {
                    WitSupportRole::SupportBody => ::slicer_ir::SupportRole::SupportBody,
                    WitSupportRole::TopInterface => ::slicer_ir::SupportRole::TopInterface,
                    WitSupportRole::BottomInterface => ::slicer_ir::SupportRole::BottomInterface,
                    WitSupportRole::Raft => ::slicer_ir::SupportRole::Raft,
                    WitSupportRole::Ironing => ::slicer_ir::SupportRole::Ironing,
                }
            }

            fn __slicer_prior_support_to_ir(
                prior_support: &[PriorSupportEntry],
            ) -> ::std::result::Result<
                ::std::vec::Vec<::slicer_ir::SupportEntry>,
                ::slicer_sdk::error::ModuleError,
            > {
                let mut out = ::std::vec::Vec::with_capacity(prior_support.len());
                for entry in prior_support {
                    let region_id = __slicer_parse_region_id(&entry.region_id)
                        .map_err(|message| ::slicer_sdk::error::ModuleError::fatal(3, message))?;
                    out.push(::slicer_ir::SupportEntry {
                        family_id: entry.family_id.clone(),
                        body_id: entry.body_id.clone(),
                        demand_ids: entry.demand_ids.clone(),
                        object_id: entry.object_id.clone(),
                        region_id,
                        role: __slicer_wit_support_role_to_ir(&entry.role),
                        paths: entry.paths.iter().map(__slicer_wit_prior_path_to_ir).collect(),
                        variant_chain: entry.variant_chain.iter().map(|(semantic, value)| {
                            (semantic.clone(), __slicer_wit_paintvalue_to_ir(value))
                        }).collect(),
                    });
                }
                Ok(out)
            }
        },
        "layer_anchored_events" => quote! {
            #anchored_helpers
        },
        "layer_path_optimization" => quote! {
            #ir_role_and_path_helpers
            fn __slicer_retract_mode_ir_to_wit_layer(mode: &::slicer_ir::RetractMode) -> WitRetractMode {
                match mode {
                    ::slicer_ir::RetractMode::Gcode => WitRetractMode::Gcode,
                    ::slicer_ir::RetractMode::Firmware => WitRetractMode::Firmware,
                }
            }
            fn __slicer_drain_gcode(
                sdk: &::slicer_sdk::postpass_builders::GcodeOutputBuilder,
                wit: &GcodeOutputBuilder,
            ) {
                for cmd in sdk.commands() {
                    match cmd {
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(::slicer_sdk::postpass_types::GcodeCommand::Move { x, y, z, e, f, role }) => {
                            let _ = wit.push_move(&WitGcodeMoveCmd { x: *x, y: *y, z: *z, e: *e, f: *f, role: __slicer_ir_role_to_wit(role) });
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(::slicer_sdk::postpass_types::GcodeCommand::Retract { length, speed, mode }) => {
                            let _ = wit.push_retract(*length, *speed, __slicer_retract_mode_ir_to_wit_layer(mode));
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(::slicer_sdk::postpass_types::GcodeCommand::Unretract { length, speed, mode }) => {
                            let _ = wit.push_unretract(*length, *speed, __slicer_retract_mode_ir_to_wit_layer(mode));
                        }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(::slicer_sdk::postpass_types::GcodeCommand::FanSpeed { value }) => { let _ = wit.push_fan_speed(*value); }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(::slicer_sdk::postpass_types::GcodeCommand::Temperature { tool, celsius, wait }) => { let _ = wit.push_temperature(*tool, *celsius, *wait); }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(::slicer_sdk::postpass_types::GcodeCommand::ToolChange { after_entity_index, from, to }) => { let _ = wit.push_tool_change(*after_entity_index, *from, *to); }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(::slicer_sdk::postpass_types::GcodeCommand::Comment { text }) => { let _ = wit.push_comment(text); }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(::slicer_sdk::postpass_types::GcodeCommand::Raw { text }) => { let _ = wit.push_raw(text); }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::Command(::slicer_sdk::postpass_types::GcodeCommand::ExtrusionMode { absolute }) => { let _ = wit.push_raw(&if *absolute { "M82\n".to_string() } else { "M83\n".to_string() }); }
                        ::slicer_sdk::postpass_types::GcodeOutputCommand::ZHop { after_entity_index, hop_height } => { let _ = wit.push_z_hop(*after_entity_index, *hop_height); }
                    }
                }
            }
            fn __slicer_drain_layer_collection(
                sdk: &::slicer_sdk::LayerCollectionBuilder,
                wit: &LayerCollectionBuilder,
            ) {
                if let Some(items) = sdk.proposal() { let _ = wit.set_entity_order(items); }
            }
            fn __slicer_populate_layer_collection(
                wit: &LayerCollectionBuilder,
                sdk: &mut ::slicer_sdk::LayerCollectionBuilder,
            ) -> ::std::result::Result<(), ::slicer_sdk::error::ModuleError> {
                let wit_entities: ::std::vec::Vec<WitOrderedEntityView> = wit.get_ordered_entities();
                let sdk_entities = wit_entities.into_iter().map(|e| {
                    Ok(::slicer_sdk::OrderedEntityView {
                    original_index: e.original_index, tool_index: e.tool_index,
                    order_lock: e.order_lock,
                    region_key: ::slicer_ir::RegionKey {
                        global_layer_index: e.region_key.layer_index as u32,
                        object_id: e.region_key.object_id,
                        region_id: __slicer_parse_region_id(&e.region_key.region_id)
                            .map_err(|message| ::slicer_sdk::error::ModuleError::fatal(3, message))?,
                        // The in-scope WIT `region-key` variant chain is
                        // threaded through (paint-value converted, order
                        // preserved).
                        variant_chain: e.region_key.variant_chain.iter().map(|(semantic, value)| {
                            (semantic.clone(), __slicer_wit_paintvalue_to_ir(value))
                        }).collect(),
                    },
                    role: __slicer_wit_role_to_ir(&e.role),
                    start_point: __slicer_wit_point3w_to_ir(&e.start_point),
                    end_point: __slicer_wit_point3w_to_ir(&e.end_point),
                    point_count: e.point_count,
                    })
                }).collect::<::std::result::Result<
                    ::std::vec::Vec<_>,
                    ::slicer_sdk::error::ModuleError,
                >>()?;
                sdk.set_ordered_entities(sdk_entities);
                Ok(())
            }
        },
        _ => quote! {},
    };
    quote! { #region_id_parser #stage_specific }
}

fn build_layer_perimeters_glue(self_ty: &syn::Type, preparation: bool) -> TokenStream2 {
    let wit_inline =
        include_str!("../../slicer-schema/wit/deps/layer-perimeters/layer-perimeters.wit");
    let preamble =
        emit_layer_world_preamble("perimeters-module", "perimeters", wit_inline, preparation);
    let preparation_glue =
        build_preparation_glue(self_ty, "__SlicerLayerPerimetersComponent", preparation);
    let profile_install = profile_install_stmt();
    let aliases = layer_per_stage_aliases("layer_perimeters");
    let helpers = layer_light_helpers("layer_perimeters");
    let stage_helpers = layer_stage_helpers("layer_perimeters");
    let arm = quote! {
        let layer_index = layer_index as u32;
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&ir_config) {
            Ok(m) => m, Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_regions = match __slicer_adapt_slice_regions(&regions) {
            Ok(v) => v,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_paint = __slicer_adapt_paint_layer(&paint);
        let mut sdk_output = ::slicer_sdk::builders::PerimeterOutputBuilder::new();
        let out = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_perimeters(
            &module, layer_index, &sdk_regions, &sdk_paint, &mut sdk_output, &ir_config,
        );
        if let Err(e) = __slicer_drain_perimeter(&sdk_output, &output) {
            return Err(__slicer_error_out(e));
        }
        match out { Ok(()) => Ok(()), Err(e) => Err(__slicer_error_out(e)) }
    };
    let arm = prepared_stage_arm(arm, preparation);
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_layer_perimeters_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            #preamble #aliases #helpers #stage_helpers
            struct __SlicerLayerPerimetersComponent;
            impl exports::slicer::layer_perimeters::perimeters::Guest for __SlicerLayerPerimetersComponent {
                fn run(layer_index: i32, regions: Vec<SliceRegionView>, paint: PaintRegionLayerView, output: PerimeterOutputBuilder, config: ConfigView) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            #preparation_glue
            export!(__SlicerLayerPerimetersComponent);
        }
    }
}

fn build_layer_perimeters_postprocess_glue(self_ty: &syn::Type, preparation: bool) -> TokenStream2 {
    let wit_inline = include_str!("../../slicer-schema/wit/deps/layer-perimeters-postprocess/layer-perimeters-postprocess.wit");
    let preamble = emit_layer_world_preamble(
        "perimeters-postprocess-module",
        "perimeters_postprocess",
        wit_inline,
        preparation,
    );
    let preparation_glue = build_preparation_glue(
        self_ty,
        "__SlicerLayerPerimetersPostprocessComponent",
        preparation,
    );
    let profile_install = profile_install_stmt();
    let aliases = layer_per_stage_aliases("layer_perimeters_postprocess");
    let helpers = layer_glue_helpers();
    let stage_helpers = layer_stage_helpers("layer_perimeters_postprocess");
    let arm = quote! {
        let layer_index = layer_index as u32;
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&ir_config) {
            Ok(m) => m, Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_regions = match __slicer_adapt_perimeter_regions(&regions) {
            Ok(v) => v,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let mut sdk_output = ::slicer_sdk::builders::PerimeterOutputBuilder::new();
        let out = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_wall_postprocess(
            &module, layer_index, &sdk_regions, &mut sdk_output, &ir_config,
        );
        if let Err(e) = __slicer_drain_perimeter(&sdk_output, &output) {
            return Err(__slicer_error_out(e));
        }
        match out { Ok(()) => Ok(()), Err(e) => Err(__slicer_error_out(e)) }
    };
    let arm = prepared_stage_arm(arm, preparation);
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_layer_perimeters_postprocess_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            #preamble #aliases #helpers #stage_helpers
            struct __SlicerLayerPerimetersPostprocessComponent;
            impl exports::slicer::layer_perimeters_postprocess::perimeters_postprocess::Guest for __SlicerLayerPerimetersPostprocessComponent {
                fn run(layer_index: i32, regions: Vec<PerimeterRegionView>, output: PerimeterOutputBuilder, config: ConfigView) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            #preparation_glue
            export!(__SlicerLayerPerimetersPostprocessComponent);
        }
    }
}

fn build_layer_infill_glue(self_ty: &syn::Type, preparation: bool) -> TokenStream2 {
    let wit_inline = include_str!("../../slicer-schema/wit/deps/layer-infill/layer-infill.wit");
    let preamble = emit_layer_world_preamble("infill-module", "infill", wit_inline, preparation);
    let preparation_glue =
        build_preparation_glue(self_ty, "__SlicerLayerInfillComponent", preparation);
    let profile_install = profile_install_stmt();
    let aliases = layer_per_stage_aliases("layer_infill");
    let helpers = layer_light_helpers("layer_infill");
    let stage_helpers = layer_stage_helpers("layer_infill");
    let arm = quote! {
        let layer_index = layer_index as u32;
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&ir_config) {
            Ok(m) => m, Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_regions = match __slicer_adapt_slice_regions(&regions) {
            Ok(v) => v,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        // Chain-bearing keys: (object-id, region-id, ordered variant
        // chain) — the exact identity each specialist query is keyed on.
        let keys: ::std::vec::Vec<(::std::string::String, ::slicer_ir::RegionId, ::std::vec::Vec<(::std::string::String, ::slicer_ir::PaintValue)>)> = sdk_regions
            .iter()
            .map(|r| (r.object_id().clone(), *r.region_id(), r.variant_chain().to_vec()))
            .collect();
        let sdk_paint = match __slicer_adapt_paint_layer(&paint, &keys, &support_queries) {
            Ok(view) => view,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let mut sdk_output = ::slicer_sdk::builders::InfillOutputBuilder::new();
        let out = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_infill(
            &module, layer_index, &sdk_regions, &sdk_paint, &mut sdk_output, &ir_config,
        );
        if let Err(e) = __slicer_drain_infill(&sdk_output, &output) {
            return Err(__slicer_error_out(e));
        }
        match out { Ok(()) => Ok(()), Err(e) => Err(__slicer_error_out(e)) }
    };
    let arm = prepared_stage_arm(arm, preparation);
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_layer_infill_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            #preamble #aliases #helpers #stage_helpers
            struct __SlicerLayerInfillComponent;
            impl exports::slicer::layer_infill::infill::Guest for __SlicerLayerInfillComponent {
                fn run(layer_index: i32, regions: Vec<SliceRegionView>, paint: PaintRegionLayerView, support_queries: SupportQueryView, output: InfillOutputBuilder, config: ConfigView) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            #preparation_glue
            export!(__SlicerLayerInfillComponent);
        }
    }
}

fn build_layer_infill_postprocess_glue(self_ty: &syn::Type, preparation: bool) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/layer-infill-postprocess/layer-infill-postprocess.wit"
    );
    let preamble = emit_layer_world_preamble(
        "infill-postprocess-module",
        "infill_postprocess",
        wit_inline,
        preparation,
    );
    let preparation_glue = build_preparation_glue(
        self_ty,
        "__SlicerLayerInfillPostprocessComponent",
        preparation,
    );
    let profile_install = profile_install_stmt();
    let aliases = layer_per_stage_aliases("layer_infill_postprocess");
    let helpers = layer_glue_helpers();
    let stage_helpers = layer_stage_helpers("layer_infill_postprocess");
    let arm = quote! {
        let layer_index = layer_index as u32;
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&ir_config) {
            Ok(m) => m, Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_regions = match __slicer_adapt_perimeter_regions(&regions) {
            Ok(v) => v,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_prior_infill: ::std::vec::Vec<::slicer_ir::InfillRegion> = match prior_infill.iter().map(|r| {
            Ok(::slicer_ir::InfillRegion {
                object_id: r.object_id.clone(),
                region_id: __slicer_parse_region_id(&r.region_id)
                    .map_err(|message| ::slicer_sdk::error::ModuleError::fatal(3, message))?,
                variant_chain: r.variant_chain.iter().map(|(semantic, value)| {
                    (semantic.clone(), __slicer_wit_paintvalue_to_ir(value))
                }).collect(),
                sparse_infill: r.sparse_infill.iter().map(__slicer_wit_path_to_ir).collect(),
                solid_infill: r.solid_infill.iter().map(__slicer_wit_path_to_ir).collect(),
                ironing: r.ironing.iter().map(__slicer_wit_path_to_ir).collect(),
                internal_bridge_infill: ::std::vec::Vec::new(),
                narrow_internal_solid_fill: r
                    .narrow_internal_solid_fill
                    .iter()
                    .map(__slicer_wit_expolygon_to_ir)
                    .collect(),
            })
        }).collect::<::std::result::Result<
            ::std::vec::Vec<_>,
            ::slicer_sdk::error::ModuleError,
        >>() {
            Ok(v) => v,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let mut sdk_output = ::slicer_sdk::builders::InfillOutputBuilder::new();
        let out = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_infill_postprocess(
            &module, layer_index, &sdk_regions, &sdk_prior_infill, &mut sdk_output, &ir_config,
        );
        if let Err(e) = __slicer_drain_infill(&sdk_output, &output) {
            return Err(__slicer_error_out(e));
        }
        match out { Ok(()) => Ok(()), Err(e) => Err(__slicer_error_out(e)) }
    };
    let arm = prepared_stage_arm(arm, preparation);
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_layer_infill_postprocess_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            #preamble #aliases #helpers #stage_helpers
            struct __SlicerLayerInfillPostprocessComponent;
            impl exports::slicer::layer_infill_postprocess::infill_postprocess::Guest for __SlicerLayerInfillPostprocessComponent {
                fn run(layer_index: i32, regions: Vec<PerimeterRegionView>, prior_infill: Vec<PriorInfillRegion>, output: InfillOutputBuilder, config: ConfigView) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            #preparation_glue
            export!(__SlicerLayerInfillPostprocessComponent);
        }
    }
}

fn build_layer_support_glue(self_ty: &syn::Type, preparation: bool) -> TokenStream2 {
    let wit_inline = include_str!("../../slicer-schema/wit/deps/layer-support/layer-support.wit");
    let preamble = emit_layer_world_preamble("support-module", "support", wit_inline, preparation);
    let preparation_glue =
        build_preparation_glue(self_ty, "__SlicerLayerSupportComponent", preparation);
    let profile_install = profile_install_stmt();
    let aliases = layer_per_stage_aliases("layer_support");
    let helpers = layer_light_helpers("layer_support");
    let stage_helpers = layer_stage_helpers("layer_support");
    let arm = quote! {
        let layer_index = layer_index as u32;
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&ir_config) {
            Ok(m) => m, Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_regions = match __slicer_adapt_slice_regions(&regions) {
            Ok(v) => v,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        // Chain-bearing keys: (object-id, region-id, ordered variant
        // chain) — the exact identity the support query is keyed on.
        let keys: ::std::vec::Vec<(::std::string::String, ::slicer_ir::RegionId, ::std::vec::Vec<(::std::string::String, ::slicer_ir::PaintValue)>)> = sdk_regions
            .iter()
            .map(|r| (r.object_id().clone(), *r.region_id(), r.variant_chain().to_vec()))
            .collect();
        let sdk_paint = match __slicer_adapt_paint_layer(&paint, &keys, &support_queries) {
            Ok(view) => view,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_paint = sdk_paint.with_slice_ir(::std::sync::Arc::new(::slicer_ir::SliceIR {
            schema_version: ::slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: layer_index,
            z: sdk_regions.first().map(|r| r.z()).unwrap_or(0.0),
            regions: sdk_regions.iter().map(|r| ::slicer_ir::SlicedRegion {
                object_id: r.object_id().clone(), region_id: *r.region_id(),
                polygons: r.polygons().to_vec(), segment_annotations: r.segment_annotations().clone(),
                ..::core::default::Default::default()
            }).collect(),
        }));
        let mut sdk_output = ::slicer_sdk::builders::SupportOutputBuilder::new();
        let mut sdk_collection = ::slicer_sdk::LayerCollectionBuilder::new();
        let out = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_support(
            &module, layer_index, &sdk_regions, &sdk_paint, &mut sdk_output, &mut sdk_collection, &ir_config,
        );
        match out {
            Ok(()) => {
                if let Err(e) = __slicer_drain_support(&sdk_output, &output) {
                    return Err(__slicer_error_out(e));
                }
                if let Err(e) = __slicer_drain_anchored_collection(&sdk_collection, &collection) {
                    return Err(__slicer_error_out(::slicer_sdk::error::ModuleError::fatal(1, e)));
                }
                Ok(())
            }
            Err(e) => Err(__slicer_error_out(e)),
        }
    };
    let arm = prepared_stage_arm(arm, preparation);
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_layer_support_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            #preamble #aliases #helpers #stage_helpers
            use exports::slicer::layer_support::support::LayerCollectionBuilder;
            struct __SlicerLayerSupportComponent;
            impl exports::slicer::layer_support::support::Guest for __SlicerLayerSupportComponent {
                fn run(layer_index: i32, regions: Vec<SliceRegionView>, paint: PaintRegionLayerView, support_queries: SupportQueryView, output: SupportOutputBuilder, collection: LayerCollectionBuilder, config: ConfigView) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            #preparation_glue
            export!(__SlicerLayerSupportComponent);
        }
    }
}

fn anchored_events_wit_preamble(preparation: bool) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/layer-anchored-events/layer-anchored-events.wit"
    );
    emit_layer_world_preamble(
        "anchored-events-module",
        "anchored_events",
        wit_inline,
        preparation,
    )
}

fn build_layer_anchored_events_glue(self_ty: &syn::Type, preparation: bool) -> TokenStream2 {
    let preamble = anchored_events_wit_preamble(preparation);
    let preparation_glue =
        build_preparation_glue(self_ty, "__SlicerLayerAnchoredEventsComponent", preparation);
    let profile_install = profile_install_stmt();
    let aliases = layer_per_stage_aliases("layer_anchored_events");
    let helpers = layer_light_helpers("layer_anchored_events");
    let stage_helpers = layer_stage_helpers("layer_anchored_events");
    let arm = quote! {
        let layer_index = layer_index as u32;
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&ir_config) {
            Ok(m) => m, Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_regions = match __slicer_adapt_slice_regions(&regions) {
            Ok(v) => v,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let mut sdk_collection = ::slicer_sdk::LayerCollectionBuilder::new();
        let out = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_anchored_events(
            &module, layer_index, &sdk_regions, &mut sdk_collection, &ir_config,
        );
        match out {
            Ok(()) => {
                if let Err(e) = __slicer_drain_anchored_collection(&sdk_collection, &collection) {
                    return Err(__slicer_error_out(::slicer_sdk::error::ModuleError::fatal(1, e)));
                }
                Ok(())
            }
            Err(e) => Err(__slicer_error_out(e)),
        }
    };
    let arm = prepared_stage_arm(arm, preparation);
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_layer_anchored_events_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            #preamble #aliases #helpers #stage_helpers
            use exports::slicer::layer_anchored_events::anchored_events::LayerCollectionBuilder;
            struct __SlicerLayerAnchoredEventsComponent;
            impl exports::slicer::layer_anchored_events::anchored_events::Guest for __SlicerLayerAnchoredEventsComponent {
                fn run(layer_index: i32, regions: Vec<SliceRegionView>, collection: LayerCollectionBuilder, config: ConfigView) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            #preparation_glue
            export!(__SlicerLayerAnchoredEventsComponent);
        }
    }
}

fn build_layer_support_postprocess_glue(self_ty: &syn::Type, preparation: bool) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/layer-support-postprocess/layer-support-postprocess.wit"
    );
    let preamble = emit_layer_world_preamble(
        "support-postprocess-module",
        "support_postprocess",
        wit_inline,
        preparation,
    );
    let preparation_glue = build_preparation_glue(
        self_ty,
        "__SlicerLayerSupportPostprocessComponent",
        preparation,
    );
    let profile_install = profile_install_stmt();
    let aliases = layer_per_stage_aliases("layer_support_postprocess");
    let helpers = layer_light_helpers("layer_support_postprocess");
    let stage_helpers = layer_stage_helpers("layer_support_postprocess");
    let arm = quote! {
        let layer_index = layer_index as u32;
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&ir_config) {
            Ok(m) => m, Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_regions = match __slicer_adapt_slice_regions(&regions) {
            Ok(v) => v,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_prior_support = match __slicer_prior_support_to_ir(&prior_support) {
            Ok(v) => v,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        // Chain-bearing keys: every identity the structural support-plan view
        // must answer lookups for — the delivered regions plus every prior
        // support entry's exact source identity.
        let keys: ::std::vec::Vec<(::std::string::String, ::slicer_ir::RegionId, ::std::vec::Vec<(::std::string::String, ::slicer_ir::PaintValue)>)> = sdk_regions
            .iter()
            .map(|r| (r.object_id().clone(), *r.region_id(), r.variant_chain().to_vec()))
            .chain(sdk_prior_support.iter().map(|entry| {
                (entry.object_id.clone(), entry.region_id, entry.variant_chain.clone())
            }))
            .collect();
        let support_plan = match __slicer_support_plan_from_view(&support_queries, &keys) {
            Ok(plan) => plan,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_support_queries =
            ::slicer_sdk::views::SupportPlanView::new(layer_index).with_support_plan(support_plan);
        let mut sdk_output = ::slicer_sdk::builders::SupportOutputBuilder::new();
        let out = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_support_postprocess(
            &module, layer_index, &sdk_regions, &sdk_prior_support, &sdk_support_queries,
            &mut sdk_output, &ir_config,
        );
        if let Err(e) = __slicer_drain_support(&sdk_output, &output) {
            return Err(__slicer_error_out(e));
        }
        match out { Ok(()) => Ok(()), Err(e) => Err(__slicer_error_out(e)) }
    };
    let arm = prepared_stage_arm(arm, preparation);
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_layer_support_postprocess_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            #preamble #aliases #helpers #stage_helpers
            struct __SlicerLayerSupportPostprocessComponent;
            impl exports::slicer::layer_support_postprocess::support_postprocess::Guest for __SlicerLayerSupportPostprocessComponent {
                fn run(layer_index: i32, regions: Vec<SliceRegionView>, prior_support: Vec<PriorSupportEntry>, support_queries: SupportQueryView, output: SupportOutputBuilder, config: ConfigView) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            #preparation_glue
            export!(__SlicerLayerSupportPostprocessComponent);
        }
    }
}

fn build_layer_path_optimization_glue(self_ty: &syn::Type, preparation: bool) -> TokenStream2 {
    let wit_inline = include_str!(
        "../../slicer-schema/wit/deps/layer-path-optimization/layer-path-optimization.wit"
    );
    let preamble = emit_layer_world_preamble(
        "path-optimization-module",
        "path_optimization",
        wit_inline,
        preparation,
    );
    let preparation_glue = build_preparation_glue(
        self_ty,
        "__SlicerLayerPathOptimizationComponent",
        preparation,
    );
    let profile_install = profile_install_stmt();
    let aliases = layer_per_stage_aliases("layer_path_optimization");
    let helpers = layer_glue_helpers();
    let stage_helpers = layer_stage_helpers("layer_path_optimization");
    let arm = quote! {
        let layer_index = layer_index as u32;
        let ir_config = __slicer_adapt_config(&config);
        let module = match <#self_ty as ::slicer_sdk::traits::LayerModule>::from_config(&ir_config) {
            Ok(m) => m, Err(e) => return Err(__slicer_error_out(e)),
        };
        let sdk_regions = match __slicer_adapt_perimeter_regions(&regions) {
            Ok(v) => v,
            Err(e) => return Err(__slicer_error_out(e)),
        };
        let mut sdk_output = ::slicer_sdk::postpass_builders::GcodeOutputBuilder::new();
        let mut sdk_collection = ::slicer_sdk::LayerCollectionBuilder::new();
        if let Err(e) = __slicer_populate_layer_collection(&collection, &mut sdk_collection) {
            return Err(__slicer_error_out(e));
        }
        let out = <#self_ty as ::slicer_sdk::traits::LayerModule>::run_path_optimization(
            &module, layer_index, &sdk_regions, &mut sdk_output, &mut sdk_collection, &ir_config,
        );
        __slicer_drain_gcode(&sdk_output, &output);
        __slicer_drain_layer_collection(&sdk_collection, &collection);
        match out { Ok(()) => Ok(()), Err(e) => Err(__slicer_error_out(e)) }
    };
    let arm = prepared_stage_arm(arm, preparation);
    quote! {
        #[cfg(feature = "wasm-guest")]
        #[doc(hidden)]
        mod __slicer_layer_path_optimization_world_export {
            use super::#self_ty;
            use slicer::common::module_errors::ModuleError;
            use slicer::config::config_types::ConfigView;
            #preamble #aliases #helpers #stage_helpers
            struct __SlicerLayerPathOptimizationComponent;
            impl exports::slicer::layer_path_optimization::path_optimization::Guest for __SlicerLayerPathOptimizationComponent {
                fn run(layer_index: i32, regions: Vec<PerimeterRegionView>, output: GcodeOutputBuilder, collection: LayerCollectionBuilder, config: ConfigView) -> Result<(), ModuleError> {
                    #profile_install
                    #arm
                }
            }
            #preparation_glue
            export!(__SlicerLayerPathOptimizationComponent);
        }
    }
}

/// The `#[module_test]` attribute macro.
///
/// Wrapper around `#[test]` that automatically sets up the mock host,
/// installs the SDK's test panic handler, and resets global state between tests.
///
/// The function must be a plain `fn` with no parameters; a return type and
/// other attributes (such as `#[should_panic]`) are kept. Attribute arguments,
/// `async`, `const`, `unsafe`, `extern`, generics, `where` clauses and
/// variadics are compile errors.
///
/// # Example
///
/// ```ignore
/// #[module_test]
/// fn test_my_module() {
///     // Test code with mock host automatically available
/// }
/// ```
#[proc_macro_attribute]
pub fn module_test(attr: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as ItemFn);
    let expanded = expand_module_test(attr.into(), &input);
    TokenStream::from(expanded)
}

/// `#[module_test]` expansion over `proc_macro2` tokens, so it is unit-testable.
fn expand_module_test(attr: TokenStream2, input: &ItemFn) -> TokenStream2 {
    if !attr.is_empty() {
        return syn::Error::new_spanned(attr, "module_test: attribute arguments are not accepted")
            .to_compile_error();
    }
    generate_module_test_impl(input)
}

/// The expansion re-emits only attributes, visibility, name, return type and
/// body, so every other part of a signature is rejected instead of dropped.
fn reject_unsupported_signature(sig: &syn::Signature) -> syn::Result<()> {
    fn reject<T: quote::ToTokens>(tokens: T, form: &str) -> syn::Result<()> {
        Err(syn::Error::new_spanned(
            tokens,
            format!("module_test: {form} not supported"),
        ))
    }
    // A variadic is checked first: it only parses as valid Rust alongside
    // `unsafe`/`extern` and parameters, which would otherwise mask it.
    if let Some(variadic) = &sig.variadic {
        return reject(variadic, "variadic arguments are");
    }
    if let Some(token) = &sig.asyncness {
        return reject(token, "`async fn` is");
    }
    if let Some(token) = &sig.constness {
        return reject(token, "`const fn` is");
    }
    if let Some(token) = &sig.unsafety {
        return reject(token, "`unsafe fn` is");
    }
    if let Some(abi) = &sig.abi {
        return reject(abi, "an `extern` ABI is");
    }
    if !sig.generics.params.is_empty() {
        return reject(&sig.generics, "generic parameters are");
    }
    if let Some(clause) = &sig.generics.where_clause {
        return reject(clause, "a `where` clause is");
    }
    if !sig.inputs.is_empty() {
        return reject(&sig.inputs, "parameters are");
    }
    Ok(())
}

fn generate_module_test_impl(input: &ItemFn) -> TokenStream2 {
    if let Err(error) = reject_unsupported_signature(&input.sig) {
        return error.to_compile_error();
    }

    let fn_name = &input.sig.ident;
    let fn_vis = &input.vis;
    let fn_attrs = &input.attrs;
    let fn_block = &input.block;
    let fn_output = &input.sig.output;

    let has_return_type = !matches!(fn_output, ReturnType::Default);

    if has_return_type {
        quote! {
            #(#fn_attrs)*
            #[test]
            #fn_vis fn #fn_name() #fn_output {
                struct __SlicerTestGuard;
                impl Drop for __SlicerTestGuard {
                    fn drop(&mut self) {
                        ::slicer_sdk::test_support::mock_host_teardown();
                    }
                }

                ::slicer_sdk::test_support::reset_global_state();
                ::slicer_sdk::test_support::install_panic_handler();
                ::slicer_sdk::test_support::mock_host_setup();

                let _guard = __SlicerTestGuard;

                #fn_block
            }
        }
    } else {
        quote! {
            #(#fn_attrs)*
            #[test]
            #fn_vis fn #fn_name() {
                struct __SlicerTestGuard;
                impl Drop for __SlicerTestGuard {
                    fn drop(&mut self) {
                        ::slicer_sdk::test_support::mock_host_teardown();
                    }
                }

                ::slicer_sdk::test_support::reset_global_state();
                ::slicer_sdk::test_support::install_panic_handler();
                ::slicer_sdk::test_support::mock_host_setup();

                let _guard = __SlicerTestGuard;

                #fn_block
            }
        }
    }
}

#[cfg(test)]
mod role_table_tests {
    use super::{role_ir_to_wit_tokens, role_wit_to_ir_tokens};
    use proc_macro2::TokenStream as TokenStream2;
    use quote::{format_ident, quote, ToTokens};
    use std::collections::BTreeSet;

    fn compact(tokens: impl ToTokens) -> String {
        tokens.to_token_stream().to_string().replace(' ', "")
    }

    fn match_arms(tokens: TokenStream2) -> Vec<syn::Arm> {
        let function: syn::ItemFn = syn::parse2(tokens).expect("emitted role function parses");
        function
            .block
            .stmts
            .iter()
            .filter_map(|statement| match statement {
                syn::Stmt::Expr(syn::Expr::Match(expression), _) => {
                    Some(expression.arms.iter().cloned())
                }
                _ => None,
            })
            .flatten()
            .collect()
    }

    fn assert_no_wildcard(arms: &[syn::Arm]) {
        assert!(
            arms.iter()
                .all(|arm| !matches!(&arm.pat, syn::Pat::Wild(_))),
            "role conversion must not contain a wildcard arm"
        );
    }

    fn canonical_ir_variants() -> BTreeSet<String> {
        let file: syn::File = syn::parse_str(include_str!("../../slicer-ir/src/slice_ir.rs"))
            .expect("canonical IR source parses");
        file.items
            .iter()
            .find_map(|item| match item {
                syn::Item::Enum(enum_item) if enum_item.ident == "ExtrusionRole" => Some(
                    enum_item
                        .variants
                        .iter()
                        .map(|variant| variant.ident.to_string())
                        .collect(),
                ),
                _ => None,
            })
            .expect("canonical ExtrusionRole enum exists")
    }

    fn canonical_wit_variant_count() -> usize {
        let declarations = include_str!("../../slicer-schema/wit/deps/types.wit")
            .split("variant extrusion-role {")
            .nth(1)
            .and_then(|tail| tail.split('}').next())
            .expect("canonical WIT extrusion-role declaration exists");
        let count = declarations
            .split(',')
            .map(str::trim)
            .filter(|variant| !variant.is_empty())
            .count();
        assert_eq!(count, 16, "current WIT role census");
        count
    }

    #[test]
    fn wit_to_ir_expansion_covers_canonical_variants_without_fallback() {
        let arms = match_arms(role_wit_to_ir_tokens(
            &format_ident!("__test_wit_role_to_ir"),
            quote!(WitExtrusionRole),
        ));
        assert_eq!(arms.len(), canonical_wit_variant_count() + 5);
        assert_eq!(arms.len(), 21, "current expanded WIT-to-IR arm census");
        assert_no_wildcard(&arms);
        assert_eq!(
            arms.iter()
                .filter(|arm| compact(&arm.pat).contains("WitExtrusionRole::"))
                .count(),
            21
        );

        for (key, role) in [
            ("slicer.builtin/prime-tower@1", "PrimeTower"),
            ("slicer.builtin/skirt@1", "Skirt"),
            ("slicer.builtin/brim@1", "Brim"),
            (
                "slicer.builtin/internal-solid-infill@1",
                "InternalSolidInfill",
            ),
            ("slicer.builtin/overhang-perimeter@1", "OverhangPerimeter"),
        ] {
            let literal = format!("\"{key}\"");
            let matching: Vec<_> = arms
                .iter()
                .filter(|arm| {
                    arm.guard
                        .as_ref()
                        .is_some_and(|(_, guard)| compact(guard).contains(&literal))
                })
                .collect();
            assert_eq!(matching.len(), 1, "one guarded arm for {key}");
            assert!(
                compact(&matching[0].body).contains(&format!("::slicer_ir::ExtrusionRole::{role}")),
                "{key} maps to {role}"
            );
        }
    }

    #[test]
    fn ir_to_wit_expansion_covers_canonical_variants_without_fallback() {
        let canonical = canonical_ir_variants();
        assert_eq!(canonical.len(), 21, "current IR role census");
        let arms = match_arms(role_ir_to_wit_tokens(
            &format_ident!("__test_ir_role_to_wit"),
            quote!(WitExtrusionRole),
        ));
        assert_eq!(arms.len(), canonical.len());
        assert_no_wildcard(&arms);

        for variant in &canonical {
            let needle = format!("ExtrusionRole::{variant}");
            let matching: Vec<_> = arms
                .iter()
                .filter(|arm| compact(&arm.pat).contains(&needle))
                .collect();
            assert_eq!(matching.len(), 1, "one emitted arm for {variant}");
        }

        for (variant, key) in [
            ("PrimeTower", "slicer.builtin/prime-tower@1"),
            ("Skirt", "slicer.builtin/skirt@1"),
            ("Brim", "slicer.builtin/brim@1"),
            (
                "InternalSolidInfill",
                "slicer.builtin/internal-solid-infill@1",
            ),
            ("OverhangPerimeter", "slicer.builtin/overhang-perimeter@1"),
        ] {
            let needle = format!("ExtrusionRole::{variant}");
            let arm = arms
                .iter()
                .find(|arm| compact(&arm.pat).contains(&needle))
                .expect("builtin role arm exists");
            assert!(
                compact(&arm.body).contains(&format!("\"{key}\"")),
                "{variant} maps to {key}"
            );
        }
    }
}

#[cfg(test)]
mod module_test_expansion_tests {
    use super::{expand_module_test, generate_module_test_impl};
    use proc_macro2::TokenStream as TokenStream2;
    use quote::{quote, ToTokens};
    use syn::{parse_quote, ItemFn};

    /// The message of an expansion that is exactly one `compile_error!`.
    fn rejection(output: TokenStream2) -> String {
        let rendered = output.to_string();
        let item: syn::ItemMacro = syn::parse2(output)
            .unwrap_or_else(|_| panic!("expected only compile_error!, got: {rendered}"));
        let name = &item.mac.path.segments.last().expect("macro path").ident;
        assert_eq!(name, "compile_error", "got: {rendered}");
        item.mac
            .parse_body::<syn::LitStr>()
            .expect("compile_error! message literal")
            .value()
    }

    fn assert_rejected(input: ItemFn, form: &str) {
        let message = rejection(generate_module_test_impl(&input));
        assert!(
            message.starts_with("module_test:") && message.contains(form),
            "rejection must name {form}: {message}"
        );
    }

    fn accepted(input: &ItemFn) -> ItemFn {
        let output = expand_module_test(TokenStream2::new(), input);
        let rendered = output.to_string();
        let expanded: ItemFn =
            syn::parse2(output).unwrap_or_else(|_| panic!("expected one fn, got: {rendered}"));
        assert_eq!(expanded.sig.ident, input.sig.ident);
        assert_eq!(
            expanded.sig.output.to_token_stream().to_string(),
            input.sig.output.to_token_stream().to_string()
        );
        assert!(
            expanded
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("test")),
            "expansion must register a test: {rendered}"
        );
        expanded
    }

    #[test]
    fn rejects_async_fn() {
        assert_rejected(
            parse_quote!(
                async fn f() {}
            ),
            "`async fn`",
        );
    }

    #[test]
    fn rejects_parameters() {
        assert_rejected(
            parse_quote!(
                fn f(value: u8) {}
            ),
            "parameters",
        );
    }

    #[test]
    fn rejects_receiver() {
        assert_rejected(
            parse_quote!(
                fn f(&self) {}
            ),
            "parameters",
        );
    }

    #[test]
    fn rejects_generics() {
        assert_rejected(
            parse_quote!(
                fn f<T>() {}
            ),
            "generic",
        );
    }

    #[test]
    fn rejects_where_clause() {
        assert_rejected(
            parse_quote!(
                fn f()
                where
                    u8: Copy,
                {
                }
            ),
            "`where`",
        );
    }

    #[test]
    fn rejects_unsafe_fn() {
        assert_rejected(
            parse_quote!(
                unsafe fn f() {}
            ),
            "`unsafe fn`",
        );
    }

    #[test]
    fn rejects_const_fn() {
        assert_rejected(
            parse_quote!(
                const fn f() {}
            ),
            "`const fn`",
        );
    }

    #[test]
    fn rejects_explicit_abi() {
        assert_rejected(
            parse_quote!(
                extern "C" fn f() {}
            ),
            "`extern`",
        );
    }

    #[test]
    fn rejects_variadics() {
        assert_rejected(
            parse_quote!(
                fn f(...) {}
            ),
            "variadic",
        );
    }

    #[test]
    fn rejects_attribute_arguments() {
        let input: ItemFn = parse_quote!(
            fn f() {}
        );
        let message = rejection(expand_module_test(quote!(flavor = "x"), &input));
        assert!(
            message.starts_with("module_test:") && message.contains("arguments"),
            "{message}"
        );
    }

    #[test]
    fn accepts_plain_fn() {
        accepted(&parse_quote!(
            fn f() {}
        ));
    }

    // The two return-shape branches are separate templates and only the plain one is
    // observed at runtime (`tests/module_test_tdd.rs`), so their bodies must match.
    #[test]
    fn accepts_return_type_and_runs_the_same_hooks_as_plain() {
        let plain = accepted(&parse_quote!(
            fn f() {
                body()
            }
        ));
        let returning = accepted(&parse_quote!(
            fn f() -> Result<(), E> {
                body()
            }
        ));
        assert_eq!(
            returning.block.to_token_stream().to_string(),
            plain.block.to_token_stream().to_string()
        );
    }

    #[test]
    fn accepts_should_panic_and_keeps_the_attribute() {
        let expanded = accepted(&parse_quote!(
            #[should_panic(expected = "boom")]
            fn f() {}
        ));
        assert!(expanded
            .attrs
            .iter()
            .any(|attr| attr.path().is_ident("should_panic")));
    }
}

#[cfg(test)]
mod inherent_host_only_stage_entry_tests {
    use super::*;

    #[test]
    fn inherent_host_only_stage_suppresses_ill_typed_native_entry() {
        let item: ItemImpl = syn::parse_quote! {
            impl Probe {
                fn run_paint_segmentation(&self) {}
            }
        };
        let expanded = expand_slicer_module(TokenStream2::new(), quote! { #item });
        let rendered = expanded.to_string();
        assert!(
            !rendered.contains("__slicer_native_entry"),
            "an inherent host-only stage must not emit a native entry: {rendered}"
        );
        syn::parse2::<syn::File>(expanded)
            .unwrap_or_else(|error| panic!("unparsable expansion: {error}: {rendered}"));
    }
}

#[cfg(test)]
mod slicer_module_expansion_tests;
