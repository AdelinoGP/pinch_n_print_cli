//! `#[slicer_module]` over `proc_macro2` tokens: every rejection, and the glue
//! each stage's expansion selects (`resolve_stage_glue` plus the
//! `StageGlueKind` to builder match). Expectations come from
//! `slicer_schema::STAGES`.

use super::{
    expand_slicer_module, native_layer_entry_body, native_prepass_entry_body, STAGES,
};
use proc_macro2::{TokenStream as TokenStream2, TokenTree};
use quote::{format_ident, quote, ToTokens};
use slicer_schema::StageSpec;
use std::collections::BTreeSet;

fn module_impl(trait_name: Option<&str>, methods: &[&str]) -> TokenStream2 {
    let header = trait_name.map(|name| {
        let name = format_ident!("{name}");
        quote!(#name for)
    });
    let methods = methods.iter().map(|method| format_ident!("{method}"));
    quote! { impl #header Probe { #(fn #methods(&self) {})* } }
}

fn wit_backed_stages() -> Vec<&'static StageSpec> {
    let stages: Vec<_> = STAGES
        .iter()
        .filter(|stage| !stage.wit_package.is_empty())
        .collect();
    assert!(!stages.is_empty(), "no WIT-backed stage in STAGES");
    stages
}

fn sdk_traits() -> BTreeSet<&'static str> {
    let traits: BTreeSet<_> = STAGES.iter().map(|stage| stage.trait_name).collect();
    assert!(traits.len() > 1, "cross-world checks need two traits");
    traits
}

/// What an expansion emits, collected through every nested module.
#[derive(Default)]
struct Emitted {
    /// `(world, inline WIT)` of each `wit_bindgen::generate!`.
    worlds: Vec<(String, String)>,
    /// `(trait path, body tokens)` of each exported-interface `Guest` impl.
    guests: Vec<(String, String)>,
    /// Messages of each `compile_error!`.
    errors: Vec<String>,
}

fn string_field(tokens: &TokenStream2, name: &str) -> String {
    let trees: Vec<TokenTree> = tokens.clone().into_iter().collect();
    let at = trees
        .iter()
        .position(|tree| matches!(tree, TokenTree::Ident(ident) if ident == name))
        .unwrap_or_else(|| panic!("generate! has no `{name}` field"));
    let value = trees[at + 2].to_token_stream();
    syn::parse2::<syn::LitStr>(value)
        .unwrap_or_else(|_| panic!("generate! `{name}` is not a string literal"))
        .value()
}

fn collect(items: &[syn::Item], emitted: &mut Emitted) {
    for item in items {
        match item {
            syn::Item::Mod(module) => {
                if let Some((_, items)) = &module.content {
                    collect(items, emitted);
                }
            }
            syn::Item::Macro(item) => {
                let name = &item.mac.path.segments.last().expect("macro path").ident;
                if name == "generate" {
                    let fields = match item.mac.tokens.clone().into_iter().next() {
                        Some(TokenTree::Group(group)) => group.stream(),
                        _ => panic!("generate! takes a braced argument"),
                    };
                    emitted.worlds.push((
                        string_field(&fields, "world"),
                        string_field(&fields, "inline"),
                    ));
                } else if name == "compile_error" {
                    let message: syn::LitStr =
                        item.mac.parse_body().expect("compile_error! literal");
                    emitted.errors.push(message.value());
                }
            }
            syn::Item::Impl(item) => {
                let Some((_, path, _)) = &item.trait_ else {
                    continue;
                };
                let path = path.to_token_stream().to_string().replace(' ', "");
                if path.starts_with("exports::") {
                    let body = item.items.iter().map(ToTokens::to_token_stream);
                    emitted
                        .guests
                        .push((path, body.collect::<TokenStream2>().to_string()));
                }
            }
            _ => {}
        }
    }
}

fn expand(attr: TokenStream2, item: TokenStream2) -> Emitted {
    let output = expand_slicer_module(attr, item);
    let rendered = output.to_string();
    let file: syn::File =
        syn::parse2(output).unwrap_or_else(|e| panic!("unparsable expansion: {e}: {rendered}"));
    let mut emitted = Emitted::default();
    collect(&file.items, &mut emitted);
    emitted
}

// ── Stage to glue selection ─────────────────────────────────────────────

#[test]
fn every_stage_expands_to_the_glue_of_its_own_world() {
    for stage in wit_backed_stages() {
        let id = stage.stage_id;
        let emitted = expand(
            TokenStream2::new(),
            module_impl(Some(stage.trait_name), &[stage.method]),
        );

        let worlds: Vec<&str> = emitted.worlds.iter().map(|(w, _)| w.as_str()).collect();
        assert_eq!(worlds, [stage.wit_world], "{id}: generated world");

        let guest_path = format!(
            "exports::slicer::{}::{}::Guest",
            stage.wit_dir.replace('-', "_"),
            stage.wit_interface.replace('-', "_")
        );
        let paths: Vec<&str> = emitted.guests.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, [guest_path.as_str()], "{id}: exported interface");

        // The glue passes the support analysis through the trait's
        // `_with_analysis` method, whose default forwards to the stage method.
        let method = if id == "PrePass::SupportGeometry" {
            format!("{}_with_analysis", stage.method)
        } else {
            stage.method.to_string()
        };
        let method = format_ident!("{method}");
        let trait_name = format_ident!("{}", stage.trait_name);
        let call = quote!(<Probe as ::slicer_sdk::traits::#trait_name>::#method(&)).to_string();
        let call = call.trim_end_matches(['&', ')', ' ']);
        assert!(
            emitted.guests[0].1.contains(call),
            "{id}: Guest impl must call `{call}`"
        );
    }
}

#[test]
fn every_prepared_layer_stage_composes_its_own_world() {
    let mut checked = 0usize;
    for stage in wit_backed_stages() {
        if stage.trait_name != "LayerModule" {
            continue;
        }
        let emitted = expand(
            quote!(preparation),
            module_impl(Some("LayerModule"), &[stage.method]),
        );
        assert!(emitted.errors.is_empty(), "{:?}", emitted.errors);
        let [(world, wit)] = emitted.worlds.as_slice() else {
            panic!("{}: expected one generated world", stage.stage_id);
        };
        assert_eq!(world, "preparation-ingestion", "{}", stage.stage_id);
        let include = format!(
            "include slicer:layer-preparation/prepared-{}@",
            stage.wit_world
        );
        assert!(
            wit.contains(&include),
            "{}: preparation world must `{include}`",
            stage.stage_id
        );
        checked += 1;
    }
    assert!(checked > 0, "no Layer stage in STAGES");
}

#[test]
fn a_trait_impl_without_a_stage_method_gets_no_glue() {
    for trait_name in sdk_traits() {
        let emitted = expand(
            TokenStream2::new(),
            module_impl(Some(trait_name), &["from_config"]),
        );
        assert!(emitted.errors.is_empty(), "{trait_name}");
        assert!(emitted.worlds.is_empty(), "{trait_name}");
        assert!(emitted.guests.is_empty(), "{trait_name}");
    }
}

// ── Native-entry arm roster ─────────────────────────────────────────────

#[test]
fn native_entry_arms_cover_every_guest_exportable_layer_and_prepass_stage() {
    let self_ty: syn::Type = syn::parse_quote!(Probe);
    let mut layer_count = 0usize;
    let mut prepass_count = 0usize;

    for stage in STAGES.iter().filter(|stage| !stage.wit_export.is_empty()) {
        let body = if stage.tier_id == slicer_schema::TIER_LAYER {
            layer_count += 1;
            native_layer_entry_body(&self_ty, stage.method)
        } else if stage.tier_id == slicer_schema::TIER_PREPASS {
            prepass_count += 1;
            native_prepass_entry_body(&self_ty, stage.method)
        } else {
            continue;
        };
        assert!(
            body.is_some(),
            "{}: method `{}` has no native-entry arm",
            stage.stage_id,
            stage.method
        );
    }

    assert_eq!(layer_count, 8, "Layer native-arm roster changed");
    assert_eq!(prepass_count, 6, "PrePass native-arm roster changed");
    assert!(native_layer_entry_body(&self_ty, "run_no_such_method").is_none());

    let host_only: Vec<_> = STAGES
        .iter()
        .filter(|stage| {
            stage.wit_export.is_empty() && stage.tier_id == slicer_schema::TIER_PREPASS
        })
        .collect();
    assert_eq!(host_only.len(), 1, "host-only PrePass roster changed");
    assert_eq!(host_only[0].stage_id, "PrePass::PaintSegmentation");
    assert!(native_prepass_entry_body(&self_ty, host_only[0].method).is_none());
}

#[test]
fn host_only_native_stage_emits_a_sibling_compile_error() {
    let stage = STAGES
        .iter()
        .find(|stage| stage.stage_id == "PrePass::PaintSegmentation")
        .expect("host-only PaintSegmentation stage");
    let output = expand_slicer_module(
        TokenStream2::new(),
        module_impl(Some(stage.trait_name), &[stage.method]),
    );
    let rendered = output.to_string();
    assert!(!rendered.contains("unreachable"), "{rendered}");
    assert!(!rendered.contains("__slicer_native_entry"), "{rendered}");

    // Parsing the expansion as a file and finding the macro at file scope
    // proves the error is a sibling item, not inside the native-entry cfg.
    let file = syn::parse2::<syn::File>(output)
        .unwrap_or_else(|error| panic!("unparsable expansion: {error}: {rendered}"));
    let messages: Vec<String> = file
        .items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Macro(item)
                if item.mac.path.segments.last().expect("macro path").ident
                    == "compile_error" =>
            {
                Some(
                    item.mac
                        .parse_body::<syn::LitStr>()
                        .expect("compile_error! literal")
                        .value(),
                )
            }
            _ => None,
        })
        .collect();
    assert_eq!(messages.len(), 1, "{rendered}");
    assert!(messages[0].contains(stage.stage_id), "{}", messages[0]);
    assert!(messages[0].contains(stage.method), "{}", messages[0]);
}

// ── Rejections ──────────────────────────────────────────────────────────

/// The message of an expansion that is exactly one `compile_error!`.
fn rejection(attr: TokenStream2, item: TokenStream2) -> String {
    let output = expand_slicer_module(attr, item);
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

#[test]
fn rejects_every_attribute_argument_other_than_preparation() {
    for attr in [
        quote!(prepared),
        quote!("preparation"),
        quote!(preparation, extra),
        quote!(preparation = true),
    ] {
        let label = attr.to_string();
        assert_eq!(
            rejection(attr, module_impl(Some("LayerModule"), &["run_infill"])),
            "slicer_module: the only accepted argument is `preparation`",
            "{label}"
        );
    }
}

#[test]
fn rejects_an_item_that_is_not_an_impl_block() {
    let message = rejection(
        TokenStream2::new(),
        quote!(
            struct Probe;
        ),
    );
    assert!(message.contains("expected `impl`"), "{message}");
}

#[test]
fn rejects_more_than_one_stage_method() {
    assert_eq!(
        rejection(
            TokenStream2::new(),
            module_impl(Some("LayerModule"), &["run_infill", "run_perimeters"]),
        ),
        "slicer_module: impl block contains multiple stage methods: run_infill, \
         run_perimeters. A module must implement exactly one stage function."
    );
}

#[test]
fn rejects_every_stage_method_under_another_sdk_trait() {
    for stage in wit_backed_stages() {
        for got in sdk_traits() {
            if got == stage.trait_name {
                continue;
            }
            let message = rejection(TokenStream2::new(), module_impl(Some(got), &[stage.method]));
            let got_tier = slicer_schema::tier_for_trait(got).expect("known trait has a tier");
            assert_eq!(
                message,
                format!(
                    "slicer_module: stage method `{}` belongs to world `{}` (expected trait \
                     `{}`) but the impl declares trait `{got}` (world `{got_tier}`).",
                    stage.method, stage.tier_id, stage.trait_name
                )
            );
        }
    }
}

#[test]
fn rejects_preparation_without_a_layer_module_stage() {
    let mut cases = vec![
        module_impl(Some("LayerModule"), &["from_config"]),
        module_impl(None, &["run_infill"]),
        // Passes the cross-world check, which only knows the SDK traits.
        module_impl(Some("OtherModule"), &["run_infill"]),
    ];
    cases.extend(
        wit_backed_stages()
            .into_iter()
            .filter(|stage| stage.trait_name != "LayerModule")
            .map(|stage| module_impl(Some(stage.trait_name), &[stage.method])),
    );
    for item in cases {
        let label = item.to_string();
        assert_eq!(
            rejection(quote!(preparation), item),
            "slicer_module(preparation): requires a LayerModule impl with exactly one Layer \
             stage method",
            "{label}"
        );
    }
}
