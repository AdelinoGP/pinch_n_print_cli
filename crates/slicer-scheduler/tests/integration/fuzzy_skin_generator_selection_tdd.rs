//! AC-2, AC-N3, and AC-N4 (packet `orca-feature-gaps_10`): the six
//! `claim:fuzzy-skin-generator` modules are resolved from the typed
//! `fuzzy_skin_noise_type` selector at load-dedup time; unknown values are
//! rejected loudly; and the duplicate-claim safety net stays armed behind the
//! dedup.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use slicer_config::{assemble_registry, ConfigIngestor, HostChannels};
use slicer_ir::{ConfigValue, SemVer};
use slicer_scheduler::manifest::LoadedModuleBuilder;
use slicer_scheduler::{
    dedup_same_claim_modules_with_selectors, load_modules_from_roots, validate_startup_dag,
    ClaimHolder, ClaimSelectionError, ConflictScope, DagValidationPass, DagValidationRequest,
    LoadedModule, SchedulerError,
};

const FUZZY_CLAIM: &str = "claim:fuzzy-skin-generator";
const STAGE: &str = "Layer::PerimetersPostProcess";
const IDS: [&str; 6] = [
    "com.core.fuzzy-skin",
    "com.core.perlin-fuzzy-skin",
    "com.core.billow-fuzzy-skin",
    "com.core.ridged-multi-fuzzy-skin",
    "com.core.voronoi-fuzzy-skin",
    "com.core.ripple-fuzzy-skin",
];

fn module(id: &str) -> LoadedModule {
    LoadedModuleBuilder::new(
        id,
        SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        },
        STAGE,
        PathBuf::from(format!("fixtures/{id}.wasm")),
    )
    .claims(vec![FUZZY_CLAIM.to_string()])
    .min_host_version(SemVer {
        major: 0,
        minor: 1,
        patch: 0,
    })
    .min_ir_schema(SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    })
    .max_ir_schema(SemVer {
        major: 5,
        minor: 0,
        patch: 0,
    })
    .layer_parallel_safe(true)
    .build()
}

fn candidates() -> Vec<LoadedModule> {
    IDS.iter().map(|id| module(id)).collect()
}

fn select(fuzzy_skin_noise_type: Option<&ConfigValue>) -> Result<Vec<String>, ClaimSelectionError> {
    let mut modules = candidates();
    let mut diagnostics = Vec::new();
    let kept = dedup_same_claim_modules_with_selectors(
        &mut modules,
        &mut diagnostics,
        None,
        fuzzy_skin_noise_type,
        false,
        None,
        &BTreeMap::new(),
        &BTreeSet::new(),
    )?;
    Ok(kept.iter().map(|module| module.id().to_owned()).collect())
}

fn authored(value: &str) -> ConfigValue {
    ConfigValue::String(value.to_owned())
}

#[test]
fn fuzzy_skin_noise_type_selects_exactly_one_holder_per_value() {
    let cases = [
        ("classic", "com.core.fuzzy-skin"),
        ("perlin", "com.core.perlin-fuzzy-skin"),
        ("billow", "com.core.billow-fuzzy-skin"),
        ("ridgedmulti", "com.core.ridged-multi-fuzzy-skin"),
        ("voronoi", "com.core.voronoi-fuzzy-skin"),
        ("ripple", "com.core.ripple-fuzzy-skin"),
    ];
    for (value, expected_module) in cases {
        let kept = select(Some(&authored(value)))
            .unwrap_or_else(|error| panic!("fuzzy_skin_noise_type={value} must resolve: {error}"));
        assert_eq!(
            kept,
            vec![expected_module.to_string()],
            "fuzzy_skin_noise_type={value} must keep exactly {expected_module}"
        );
    }

    let absent = select(None).expect("absent fuzzy_skin_noise_type must resolve to classic");
    assert_eq!(
        absent,
        vec!["com.core.fuzzy-skin".to_string()],
        "absent fuzzy_skin_noise_type keeps the canonical default classic holder"
    );
}

#[test]
fn unknown_fuzzy_skin_noise_type_is_rejected_naming_key_value_and_legal_values() {
    let error = match select(Some(&authored("bogus"))) {
        Ok(kept) => {
            panic!("unknown fuzzy_skin_noise_type must fail loudly, never resolve to {kept:?}")
        }
        Err(error) => error,
    };
    let legal = [
        "classic",
        "perlin",
        "billow",
        "ridgedmulti",
        "voronoi",
        "ripple",
    ];
    match &error {
        ClaimSelectionError::UnknownSelectorValue {
            key,
            value,
            legal_values,
        } => {
            assert_eq!(*key, "fuzzy_skin_noise_type");
            assert_eq!(value, "bogus");
            assert_eq!(
                legal_values.as_slice(),
                legal.as_slice(),
                "error must list all six legal values in canonical order"
            );
        }
        other => panic!("expected UnknownSelectorValue, got {other:?}"),
    }
    let text = error.to_string();
    assert!(
        text.contains("fuzzy_skin_noise_type"),
        "error names key: {text}"
    );
    assert!(text.contains("bogus"), "error names value: {text}");
    for legal_value in legal {
        assert!(
            text.contains(legal_value),
            "error must list legal value {legal_value}: {text}"
        );
    }
}

#[test]
fn typed_selector_channel_feeds_fuzzy_skin_generator_selection() {
    let registry = assemble_registry(&[], &HostChannels::from_live())
        .expect("live host channel registry must assemble")
        .registry;
    let authored_map = HashMap::from([(
        "fuzzy_skin_noise_type".to_string(),
        ConfigValue::String("perlin".to_string()),
    )]);
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&authored_map)
        .expect("selector ingestion");
    let outcome = ingestor.finish();
    let selector = outcome
        .selector_values
        .get("fuzzy_skin_noise_type")
        .expect("fuzzy_skin_noise_type must populate the typed selector channel");
    assert_eq!(selector, &ConfigValue::String("perlin".to_string()));
    let kept = select(Some(selector)).expect("typed selector resolves perlin");
    assert_eq!(kept, vec!["com.core.perlin-fuzzy-skin".to_string()]);
}

#[test]
fn real_core_catalog_resolves_fuzzy_skin_noise_type() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules")
        .canonicalize()
        .expect("core-modules tree");
    let report = load_modules_from_roots(&[root]).expect("core modules must load");
    let mut modules = report.modules;
    let mut diagnostics = Vec::new();
    let kept = dedup_same_claim_modules_with_selectors(
        &mut modules,
        &mut diagnostics,
        None,
        Some(&authored("voronoi")),
        false,
        None,
        &BTreeMap::new(),
        &BTreeSet::new(),
    )
    .expect("voronoi selection resolves against the real catalog");
    let fuzzy_holders: Vec<&str> = kept
        .iter()
        .map(|module| module.id())
        .filter(|id| id.ends_with("fuzzy-skin"))
        .collect();
    assert_eq!(
        fuzzy_holders,
        vec!["com.core.voronoi-fuzzy-skin"],
        "dedup must keep exactly the voronoi holder among the real six candidates"
    );
}

#[test]
fn duplicate_fuzzy_skin_generator_claim_still_fails_startup_validation_without_dedup() {
    let modules = vec![
        module("com.core.perlin-fuzzy-skin"),
        module("com.core.billow-fuzzy-skin"),
    ];
    let claim_holders = modules
        .iter()
        .map(|module| ClaimHolder {
            claim: FUZZY_CLAIM.to_string(),
            module_id: module.id().to_owned(),
            scope: ConflictScope::Global,
        })
        .collect();
    // exhaustive: this helper intentionally supplies the complete validation request boundary.
    let request = DagValidationRequest {
        modules,
        stage_dags: Vec::new(),
        host_ir_schema_version: SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        host_version: SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        },
        claim_holders,
        access_audits: Vec::new(),
    };
    let report = validate_startup_dag(&request);
    let conflict = report
        .errors
        .iter()
        .find(|diagnostic| {
            diagnostic.pass == DagValidationPass::GlobalClaimConflicts
                && matches!(
                    &diagnostic.detail,
                    SchedulerError::ClaimConflict { claim, .. } if claim == FUZZY_CLAIM
                )
        })
        .unwrap_or_else(|| {
            panic!(
                "two un-deduped claim:fuzzy-skin-generator holders must fail startup validation; errors: {:?}",
                report.errors
            )
        });
    match &conflict.detail {
        SchedulerError::ClaimConflict {
            claim,
            module_a,
            module_b,
            scope,
        } => {
            assert_eq!(claim, FUZZY_CLAIM);
            let pair = BTreeSet::from([module_a.as_str(), module_b.as_str()]);
            assert_eq!(
                pair,
                BTreeSet::from(["com.core.perlin-fuzzy-skin", "com.core.billow-fuzzy-skin"]),
                "duplicate-claim error must name both module ids"
            );
            assert_eq!(*scope, ConflictScope::Global);
        }
        other => panic!("expected ClaimConflict, got {other:?}"),
    }
}
