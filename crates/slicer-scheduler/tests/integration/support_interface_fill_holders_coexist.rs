//! Packet orca-feature-gaps_16 AC-2(b): the two holders of
//! `claim:support-interface-fill` survive module load and global claim
//! dedup/conflict validation, and the configured holder selects one of them.

use std::path::PathBuf;

use slicer_ir::SemVer;
use slicer_scheduler::{
    dedup_same_claim_modules_for_test, load_modules_from_roots_with_integrated,
    validate_startup_dag_with_configured_holders, ClaimHolder, ConflictScope, DagValidationRequest,
    SchedulerError,
};

fn core_modules_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("modules")
        .join("core-modules")
        .canonicalize()
        .expect("core-modules directory must resolve")
}

#[test]
fn support_interface_fill_holders_coexist() {
    let report = load_modules_from_roots_with_integrated(&[core_modules_dir()], &[])
        .expect("core modules must load");
    let find = |id: &str| {
        report
            .modules
            .iter()
            .find(|module| module.id() == id)
            .unwrap_or_else(|| panic!("missing loaded module {id}"))
    };
    let traditional = find("com.core.traditional-support");
    let grid = find("com.core.traditional-support-interface-grid");

    fn claims(module: &slicer_scheduler::LoadedModule) -> std::collections::BTreeSet<String> {
        module.claims().iter().cloned().collect()
    }
    let traditional_claims = claims(traditional);
    assert!(
        traditional_claims.contains("support-generator"),
        "traditional-support keeps support-generator: {traditional_claims:?}"
    );
    assert!(traditional_claims.contains("support-family:traditional"));
    assert!(traditional_claims.contains("claim:support-interface-fill"));
    let grid_claims = claims(grid);
    assert!(grid_claims.contains("support-family:traditional"));
    assert!(grid_claims.contains("claim:support-interface-fill"));
    assert!(
        !grid_claims.contains("support-generator"),
        "grid holder must not hold support-generator: {grid_claims:?}"
    );

    let mut modules = report.modules.clone();
    let mut diagnostics = Vec::new();
    let kept = dedup_same_claim_modules_for_test(&mut modules, &mut diagnostics);
    for id in [
        "com.core.traditional-support",
        "com.core.traditional-support-interface-grid",
    ] {
        assert!(
            kept.iter().any(|module| module.id() == id),
            "{id} must survive dedup; diagnostics: {diagnostics:?}"
        );
    }

    let claim_holders: Vec<ClaimHolder> = kept
        .iter()
        .flat_map(|module| {
            module.claims().iter().map(|claim| ClaimHolder {
                claim: claim.clone(),
                module_id: module.id().to_string(),
                scope: ConflictScope::Global,
            })
        })
        .collect();
    // exhaustive: this test intentionally supplies the complete validation request boundary.
    let request = DagValidationRequest {
        modules: kept,
        stage_dags: Vec::new(),
        host_ir_schema_version: SemVer {
            major: 5,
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

    for holder in ["traditional-support-interface-grid", "traditional-support"] {
        let report = validate_startup_dag_with_configured_holders(
            &request,
            &[("claim:support-interface-fill", holder)],
        );
        assert!(
            !report.errors.iter().any(|diagnostic| matches!(
                &diagnostic.detail,
                SchedulerError::ClaimConflict { claim, .. } if claim == "claim:support-interface-fill"
            )),
            "coexisting interface holders must not conflict (holder={holder}): {:?}",
            report.errors
        );
        assert!(
            !report.errors.iter().any(|diagnostic| matches!(
                &diagnostic.detail,
                SchedulerError::UnmatchedClaimHolder { claim, .. }
                    | SchedulerError::ClaimHolderDoesNotDeclareClaim { claim, .. }
                    if claim == "claim:support-interface-fill"
            )),
            "configured interface holder {holder} must validate against the loaded modules: {:?}",
            report.errors
        );
    }
}
