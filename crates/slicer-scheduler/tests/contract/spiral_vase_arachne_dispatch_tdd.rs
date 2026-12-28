#![allow(missing_docs)]

//! AC-N1 (packet 151): spiral-vase dispatch — arachne stays selected when
//! spiral is INACTIVE; classic is forced when spiral is ACTIVE (even with
//! wall_generator=arachne).
//!
//! The G8 gap test (`arachne_parity_pipeline_spiral_vase_forces_classic_generator`)
//! is a static source-text probe and does not exercise the actual behavior.
//! This contract test exercises the real `dedup_same_claim_modules_*` API.

use std::collections::HashMap;
use std::path::PathBuf;

use slicer_config::{ExpansionContext, ResolutionTarget};
use slicer_ir::{ConfigKey, ConfigValue, SemVer};
use slicer_scheduler::config_resolution::{resolve_config, ConfigBoundsIndex};
use slicer_scheduler::{
    dedup_same_claim_modules_for_test, dedup_same_claim_modules_with_wall_generator,
    LoadDiagnostic, LoadedModule, LoadedModuleBuilder,
};

// Module ids match the private `CLASSIC_PERIMETERS_MODULE_ID` /
// `ARACHNE_PERIMETERS_MODULE_ID` consts in execution_plan.rs.
const CLASSIC_PERIMETERS_MODULE_ID: &str = "com.core.classic-perimeters";
const ARACHNE_PERIMETERS_MODULE_ID: &str = "com.core.arachne-perimeters";

const PERIMETER_STAGE: &str = "Layer::Perimeters";
const PERIMETER_GENERATOR_CLAIM: &str = "perimeter-generator";
const INFILL_POSTPROCESS_STAGE: &str = "Layer::InfillPostProcess";
const INFILL_LINK_CLAIM: &str = "claim:infill-link";

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn perimeter_module(id: &str) -> LoadedModule {
    LoadedModuleBuilder::new(
        id,
        semver(0, 1, 0),
        PERIMETER_STAGE,
        PathBuf::from("/tmp/placeholder.wasm"),
    )
    .claims(vec![PERIMETER_GENERATOR_CLAIM.to_string()])
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .placeholder_wasm(true)
    .build()
}

fn two_module_set() -> Vec<LoadedModule> {
    // Both modules claim the perimeter-generator role in the same stage; dedup
    // must pick exactly one based on wall_generator + spiral_vase.
    vec![
        perimeter_module(CLASSIC_PERIMETERS_MODULE_ID),
        perimeter_module(ARACHNE_PERIMETERS_MODULE_ID),
    ]
}

fn kept_ids(
    modules: &mut Vec<LoadedModule>,
    wall_generator: Option<&str>,
    spiral_vase: bool,
) -> Vec<String> {
    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let kept = dedup_same_claim_modules_with_wall_generator(
        modules,
        &mut diagnostics,
        wall_generator,
        spiral_vase,
        None,
    );
    kept.iter().map(|m| m.id().to_string()).collect()
}

fn infill_link_module(id: &str) -> LoadedModule {
    LoadedModuleBuilder::new(
        id,
        semver(0, 1, 0),
        INFILL_POSTPROCESS_STAGE,
        PathBuf::from("/tmp/placeholder.wasm"),
    )
    .claims(vec![INFILL_LINK_CLAIM.to_string()])
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .placeholder_wasm(true)
    .build()
}

#[test]
fn spiral_vase_arachne_dispatch_inactive_keeps_arachne() {
    // wall_generator=arachne, spiral_vase=false → arachne wins.
    let mut modules = two_module_set();
    let ids = kept_ids(&mut modules, Some("arachne"), false);
    assert!(
        ids.contains(&ARACHNE_PERIMETERS_MODULE_ID.to_string())
            && !ids.contains(&CLASSIC_PERIMETERS_MODULE_ID.to_string()),
        "spiral_vase=false + wall_generator=arachne must keep the arachne module; got {:?}",
        ids
    );
}

#[test]
fn spiral_vase_arachne_dispatch_active_forces_classic() {
    // wall_generator=arachne, spiral_vase=true → classic must be forced.
    let mut modules = two_module_set();
    let ids = kept_ids(&mut modules, Some("arachne"), true);
    assert!(
        ids.contains(&CLASSIC_PERIMETERS_MODULE_ID.to_string())
            && !ids.contains(&ARACHNE_PERIMETERS_MODULE_ID.to_string()),
        "spiral_vase=true must force classic-perimeters regardless of \
         wall_generator=arachne; got {:?}",
        ids
    );
}

fn resolve_spiral_flag(entries: &[(&str, ConfigValue)]) -> Result<bool, String> {
    let source: HashMap<ConfigKey, ConfigValue> = entries
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect();
    let bounds = ConfigBoundsIndex::empty();
    let resolved = resolve_config(
        &source,
        &bounds,
        &ResolutionTarget::default(),
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .map_err(|error| error.to_string())?;
    resolved
        .spiral_vase_config()
        .map(|config| config.enabled)
        .map_err(|error| error.to_string())
}

/// AC-1: canonical `spiral_mode` and legacy `spiral_vase` (routed through
/// `CONFIG_KEY_ALIASES`) both force classic-perimeters; both spellings in one
/// source are rejected; neither spelling leaves `wall_generator` untouched.
#[test]
fn spiral_vase_arachne_dispatch_alias_and_canonical_sources() {
    let wall = |value: &str| ("wall_generator", ConfigValue::String(value.to_owned()));
    for (label, entries) in [
        (
            "canonical spiral_mode",
            vec![wall("arachne"), ("spiral_mode", ConfigValue::Bool(true))],
        ),
        (
            "legacy spiral_vase alias",
            vec![wall("arachne"), ("spiral_vase", ConfigValue::Bool(true))],
        ),
    ] {
        let spiral = resolve_spiral_flag(&entries)
            .unwrap_or_else(|error| panic!("{label}: resolution must succeed: {error}"));
        assert!(spiral, "{label}: resolved spiral flag must be true");
        let mut modules = two_module_set();
        let ids = kept_ids(&mut modules, Some("arachne"), spiral);
        assert_eq!(
            ids,
            vec![CLASSIC_PERIMETERS_MODULE_ID.to_string()],
            "{label}: classic-perimeters must be forced over wall_generator=arachne"
        );
    }

    let default_spiral =
        resolve_spiral_flag(&[wall("arachne")]).expect("default source must resolve");
    assert!(
        !default_spiral,
        "absent spiral_mode must resolve to the canonical false default"
    );
    let mut modules = two_module_set();
    let ids = kept_ids(&mut modules, Some("arachne"), default_spiral);
    assert_eq!(
        ids,
        vec![ARACHNE_PERIMETERS_MODULE_ID.to_string()],
        "both spiral spellings absent must preserve wall_generator=arachne"
    );

    let conflict = resolve_spiral_flag(&[
        wall("arachne"),
        ("spiral_mode", ConfigValue::Bool(true)),
        ("spiral_vase", ConfigValue::Bool(false)),
    ])
    .expect_err("supplying both spiral spellings in one source must reject");
    assert!(
        conflict.contains("spiral_mode") && conflict.contains("spiral_vase"),
        "alias conflict error must name both spellings, got {conflict}"
    );
}

#[test]
fn infill_link_claim_dedup() {
    let mut modules = vec![
        infill_link_module("com.test.infill-linker-a"),
        infill_link_module("com.test.infill-linker-b"),
    ];
    let mut diagnostics = Vec::new();

    let kept = dedup_same_claim_modules_for_test(&mut modules, &mut diagnostics);
    let kept_ids: Vec<_> = kept.iter().map(|module| module.id()).collect();

    assert_eq!(kept_ids, vec!["com.test.infill-linker-a"]);
}
