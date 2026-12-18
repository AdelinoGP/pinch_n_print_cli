#![allow(missing_docs)]

//! Failing-first tests for packet 09 step 1 (BUG-11 external skip): a malformed
//! external manifest must be diagnosed and skipped instead of aborting the module
//! scan (AC-1), while an integrated registration's malformed manifest (AC-N1) and
//! the three ADR-mandated fatal invariant kinds on disk (AC-N10) stay `Err`.
//!
//! AC-1's `report.skipped` row assertions landed with step 2, which added
//! `SkippedModule` and `LoadModulesReport::skipped`
//! (`crates/slicer-scheduler/src/manifest.rs`); before that field existed this
//! file asserted only the `modules`/`diagnostics` halves so it could compile
//! against the pre-step-2 tree.
//!
//! Step 6 (INV-07) adds `builder_default_max_ir_schema_is_unbounded` (AC-6)
//! and `explicit_max_ir_schema_is_still_enforced` (AC-N3): `max_ir_schema`
//! becomes `Option<SemVer>` so a builder default means "no upper bound".

use std::fs;
use std::path::{Path, PathBuf};

use slicer_ir::{SemVer, CURRENT_SLICE_IR_SCHEMA_VERSION};
use slicer_scheduler::{
    load_modules_from_roots_with_integrated, validate_startup_dag, DagValidationDiagnostic,
    DagValidationPass, DagValidationReport, DagValidationRequest, DiagnosticLevel,
    IntegratedModuleRegistration, LoadErrorKind, LoadedModule, LoadedModuleBuilder, SchedulerError,
};
use tempfile::TempDir;

/// A manifest whose only defect is a missing `[stage]` section:
/// `required_stage` (`crates/slicer-scheduler/src/manifest.rs`) raises
/// `LoadErrorKind::Schema` with the message "missing required manifest section
/// '[stage]' …". Kept as a `&'static str` because
/// `IntegratedModuleRegistration::manifest_toml` is `&'static str`; AC-1 writes
/// the same text to disk and AC-N1 registers it as embedded TOML.
const MISSING_STAGE_MANIFEST_TOML: &str = r#"
[module]
id = "com.test.missing-stage"
version = "1.2.0"
display-name = "Missing Stage"
description = "fixture manifest whose only defect is a missing [stage] section"
author = "community"
license = "MIT"
homepage = "https://example.invalid/missing-stage"

[ir-access]
reads = []
writes = []

[claims]
holds = []
requires = []

[compatibility]
incompatible-with = []
requires = []
min-host-version = "0.5.0"
min-ir-schema = "1.2.0"
max-ir-schema = "2.0.0"

[config.schema]

[hints]
layer-parallel-safe = true
"#;

/// AC-1: a malformed external manifest is diagnosed and skipped, not fatal.
///
/// Failing-first proof: against the pre-fix tree the disk loop's `?`
/// propagates the `LoadErrorKind::Schema`, so this test fails on the `expect`
/// below. Both fixtures carry a companion `.wasm` (`with_wasm = true`) because
/// `ingest_manifest` calls `ensure_same_stem_wasm_exists` before it parses
/// anything — without it the error kind would be `MissingWasm`, never `Schema`.
#[test]
fn malformed_external_manifest_is_skipped_with_error_diagnostic() {
    let fixture = ModuleFixture::new("external-skip");
    write_module_in(
        fixture.root(),
        "valid-module",
        &valid_manifest_toml("com.test.valid", "Layer::Infill", true),
        true,
    );
    let malformed_path = write_module_in(
        fixture.root(),
        "malformed-module",
        MISSING_STAGE_MANIFEST_TOML,
        true,
    );

    let report = load_modules_from_roots_with_integrated(&[fixture.root().to_path_buf()], &[])
        .expect("a malformed external manifest must not abort the scan");

    assert_eq!(
        report.modules.len(),
        1,
        "only the valid module should load: {:?}",
        report.modules.iter().map(|m| m.id()).collect::<Vec<_>>()
    );
    assert_eq!(report.modules[0].id(), "com.test.valid");

    let errors: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.level == DiagnosticLevel::Error)
        .collect();
    assert_eq!(
        errors.len(),
        1,
        "the malformed manifest should produce exactly one Error diagnostic: {errors:?}"
    );
    assert_eq!(errors[0].path, malformed_path);
    assert!(
        errors[0].message.contains("[stage]"),
        "the diagnostic should name the missing section: {}",
        errors[0].message
    );

    // AC-1 skipped row: `Schema` is not one of the three ADR-mandated fatal
    // kinds, so this fixture lands in the skippable set by construction.
    assert_eq!(
        report.skipped.len(),
        1,
        "the malformed manifest should produce exactly one skipped row: {:?}",
        report.skipped
    );
    assert_eq!(report.skipped[0].path, malformed_path);
    assert_eq!(report.skipped[0].reason.kind, LoadErrorKind::Schema);
    // The manifest parsed `[module].id` before failing on `[stage]`, so the
    // skip names itself — the id step 3's fail-closed check matches against.
    assert_eq!(
        report.skipped[0].module_id.as_deref(),
        Some("com.test.missing-stage")
    );
}

/// AC-N1: an integrated registration's malformed manifest stays fatal — the
/// difference from AC-1 is provenance, not severity. Guard test: passes on the
/// pre-fix tree and must keep passing after the skip lands.
#[test]
fn malformed_integrated_registration_stays_fatal() {
    let registration = IntegratedModuleRegistration {
        manifest_toml: MISSING_STAGE_MANIFEST_TOML,
        origin_label: "test-integrated",
    };

    let error = load_modules_from_roots_with_integrated(&[], &[registration])
        .expect_err("an integrated registration's malformed manifest must stay fatal");

    assert_eq!(error.kind, LoadErrorKind::Schema);
    assert_eq!(error.path, PathBuf::from("test-integrated"));
    assert!(
        error.message.contains("[stage]"),
        "the error should name the missing section: {}",
        error.message
    );
}

/// AC-N10: the three ADR-mandated fatal invariant kinds stay fatal on disk.
/// One manifest per root, because a fatal error ends the scan and
/// `discover_manifest_paths` sorts the paths it returns — a second manifest in
/// the same root would make which one fails a question of file naming. Guard
/// test: passes on the pre-fix tree and must keep passing after the skip lands.
#[test]
fn adr_mandated_fatal_ingest_kinds_stay_fatal() {
    // ADR-0071: `paint_only = true` with no `[[region_split]]`. The bare key is
    // prepended because TOML binds a bare key to the last table header —
    // appending it after `[hints]` would parse as `hints.paint_only`.
    let paint_only_fixture = ModuleFixture::new("paint-only");
    let paint_only_manifest = format!(
        "paint_only = true\n{}",
        valid_manifest_toml("com.test.paint-only", "Layer::Infill", true)
    );
    let paint_only_path = write_module_in(
        paint_only_fixture.root(),
        "paint-only",
        &paint_only_manifest,
        true,
    );
    let paint_only_error =
        load_modules_from_roots_with_integrated(&[paint_only_fixture.root().to_path_buf()], &[])
            .expect_err("paint_only without [[region_split]] must stay fatal on disk");
    assert_eq!(paint_only_error.path, paint_only_path);
    assert_eq!(paint_only_error.field.as_deref(), Some("paint_only"));
    assert_eq!(
        paint_only_error.kind,
        LoadErrorKind::PaintOnlyWithoutRegionSplit
    );

    // ADR-0018: a core semantic at a priority other than its registered value.
    // `[[region_split]]` opens a new root-level array-of-tables, so it appends
    // after `[hints]`.
    let core_fixture = ModuleFixture::new("core-mismatch");
    let core_manifest = format!(
        "{}\n[[region_split]]\nsemantic = \"material\"\npriority = 101\nvalue_type = \"tool_index\"\n",
        valid_manifest_toml("com.test.core-mismatch", "Layer::Infill", true)
    );
    let core_path = write_module_in(core_fixture.root(), "core-mismatch", &core_manifest, true);
    let core_error =
        load_modules_from_roots_with_integrated(&[core_fixture.root().to_path_buf()], &[])
            .expect_err("a core semantic at the wrong priority must stay fatal on disk");
    assert_eq!(core_error.path, core_path);
    match &core_error.kind {
        LoadErrorKind::CorePriorityMismatch {
            semantic,
            given_priority,
            expected_priority,
        } => {
            assert_eq!(semantic, "material");
            assert_eq!(*given_priority, 101);
            assert_eq!(*expected_priority, 100);
        }
        other => panic!("expected CorePriorityMismatch, got {other:?}"),
    }

    // ADR-0018: a community semantic (outside `CORE_REGION_SPLIT_PRIORITIES`)
    // below `COMMUNITY_PRIORITY_FLOOR`.
    let community_fixture = ModuleFixture::new("community-floor");
    let community_manifest = format!(
        "{}\n[[region_split]]\nsemantic = \"custom_semantic\"\npriority = 999\nvalue_type = \"tool_index\"\n",
        valid_manifest_toml("com.test.community-floor", "Layer::Infill", true)
    );
    let community_path = write_module_in(
        community_fixture.root(),
        "community-floor",
        &community_manifest,
        true,
    );
    let community_error =
        load_modules_from_roots_with_integrated(&[community_fixture.root().to_path_buf()], &[])
            .expect_err("a community semantic below the priority floor must stay fatal on disk");
    assert_eq!(community_error.path, community_path);
    match &community_error.kind {
        LoadErrorKind::CommunityPriorityBelowFloor {
            semantic,
            given_priority,
            floor,
        } => {
            assert_eq!(semantic, "custom_semantic");
            assert_eq!(*given_priority, 999);
            assert_eq!(*floor, 1000);
        }
        other => panic!("expected CommunityPriorityBelowFloor, got {other:?}"),
    }
}

fn write_module_in(root: &Path, stem: &str, manifest: &str, with_wasm: bool) -> PathBuf {
    let manifest_path = root.join(format!("{stem}.toml"));
    fs::write(&manifest_path, manifest).expect("write manifest fixture");

    if with_wasm {
        fs::write(root.join(format!("{stem}.wasm")), b"placeholder wasm")
            .expect("write wasm fixture");
    }

    manifest_path
}

fn valid_manifest_toml(id: &str, stage: &str, layer_parallel_safe: bool) -> String {
    format!(
        r#"
[module]
id = "{id}"
version = "1.2.0"
display-name = "Fixture Module"
description = "fixture manifest"
author = "community"
license = "MIT"
homepage = "https://example.invalid/{id}"
[stage]
id = "{stage}"

[ir-access]
reads = ["SliceIR.regions.infill_areas", "RegionMapIR"]
writes = ["InfillIR.regions.sparse_infill"]

[claims]
holds = ["infill-generator"]
requires = ["region-map"]

[compatibility]
incompatible-with = ["com.community.lines-*"]
requires = ["com.community.support-prep"]
min-host-version = "0.5.0"
min-ir-schema = "1.2.0"
max-ir-schema = "2.0.0"

[config.schema]

[hints]
layer-parallel-safe = {layer_parallel_safe}
"#
    )
}

struct ModuleFixture {
    temp_dir: TempDir,
}

impl ModuleFixture {
    fn new(label: &str) -> Self {
        let temp_dir = tempfile::Builder::new()
            .prefix(&format!("manifest-skip-{label}-"))
            .tempdir()
            .expect("create temp fixture dir");
        Self { temp_dir }
    }

    fn root(&self) -> &Path {
        self.temp_dir.path()
    }
}

// ---------------------------------------------------------------------------
// Packet 09 step 6 (INV-07): `LoadedModule::max_ir_schema` becomes
// `Option<SemVer>` so "unset" means "no upper bound". The pre-fix builder
// defaulted the field to `SemVer::default()` (0.0.0), which
// `validate_ir_versions` (`crates/slicer-scheduler/src/validation.rs`) read as
// an exclusive bound below every possible host (`!semver_lt(host, 0.0.0)` is
// always true), so every builder-defaulted module was rejected at startup.
// ---------------------------------------------------------------------------

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

/// The minimal `DagValidationRequest` AC-6/AC-N3 drive: one module, no stage
/// DAGs, no claim holders, no access audits, host IR schema at
/// `CURRENT_SLICE_IR_SCHEMA_VERSION`. With empty `stage_dags` /
/// `claim_holders` / `access_audits` and a module that declares no claims,
/// requires or IR access, `validate_ir_versions` is the only pass that can
/// fire, so the assertions below isolate exactly the criterion under test.
fn ir_version_request(module: LoadedModule) -> DagValidationRequest {
    // exhaustive: AC-6/AC-N3 fixture names every request field it validates.
    DagValidationRequest {
        modules: vec![module],
        stage_dags: Vec::new(),
        host_ir_schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        host_version: semver(1, 0, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    }
}

/// The `IrVersionCompatibility` errors in a report, so each assertion below
/// isolates the pass the criterion names instead of counting unrelated
/// diagnostics.
fn ir_version_errors(report: &DagValidationReport) -> Vec<&DagValidationDiagnostic> {
    report
        .errors
        .iter()
        .filter(|diagnostic| diagnostic.pass == DagValidationPass::IrVersionCompatibility)
        .collect()
}

/// AC-6: a builder-defaulted module is loadable. `LoadedModuleBuilder::new`
/// with no `.max_ir_schema(..)` yields `max_ir_schema() == None` — "no upper
/// bound" — so `validate_startup_dag` at the current host IR schema reports no
/// `IrVersionCompatibility` error for it, where the same module with an
/// explicit `.max_ir_schema(semver(0, 0, 0))` still reports one, proving the
/// default leg is not a disabled check.
///
/// RED (pre-fix, recorded in target/test-output.step6-red.log): the builder
/// defaulted `max_ir_schema` to `SemVer::default()` (0.0.0) and
/// `validate_ir_versions` rejected every host against that bound
/// (`!semver_lt(host, 0.0.0)` is always true), so the first validation
/// assertion failed with `IrVersionIncompatible { required: 0.0.0,
/// available: 4.11.0 }`. `new` takes the four identity fields; the ignored
/// legacy slot was removed in step 7 (AC-15).
#[test]
fn builder_default_max_ir_schema_is_unbounded() {
    let module = LoadedModuleBuilder::new(
        "com.test.builder-default",
        semver(1, 0, 0),
        "Layer::Infill",
        PathBuf::from("fixtures/com.test.builder-default.wasm"),
    )
    .build();

    assert_eq!(
        module.max_ir_schema(),
        None,
        "a builder default must mean no upper bound"
    );

    let report = validate_startup_dag(&ir_version_request(module));
    let errors = ir_version_errors(&report);
    assert!(
        errors.is_empty(),
        "a builder-defaulted module must carry no upper bound, got: {errors:?}"
    );

    // Contrast leg: an explicit exclusive upper bound below the host still
    // rejects.
    let bounded = LoadedModuleBuilder::new(
        "com.test.builder-default",
        semver(1, 0, 0),
        "Layer::Infill",
        PathBuf::from("fixtures/com.test.builder-default.wasm"),
    )
    .max_ir_schema(semver(0, 0, 0))
    .build();

    let report = validate_startup_dag(&ir_version_request(bounded));
    let errors = ir_version_errors(&report);
    assert_eq!(
        errors.len(),
        1,
        "an explicit max_ir_schema below the host must still reject: {errors:?}"
    );
    assert!(matches!(
        errors[0].detail,
        SchedulerError::IrVersionIncompatible { .. }
    ));
}

/// AC-N3: an explicit upper bound is still enforced. The builder setter keeps
/// its `SemVer` parameter (storing `Some(v)`), and a manifest-declared
/// `compatibility.max-ir-schema = "0.0.1"` round-trips through ingestion as
/// `Some(SemVer { major: 0, minor: 0, patch: 1 })`.
///
/// Guard test: both legs passed on the pre-fix tree and must keep passing
/// after the `Option<SemVer>` change.
#[test]
fn explicit_max_ir_schema_is_still_enforced() {
    let module = LoadedModuleBuilder::new(
        "com.test.explicit-max",
        semver(1, 0, 0),
        "Layer::Infill",
        PathBuf::from("fixtures/com.test.explicit-max.wasm"),
    )
    .max_ir_schema(semver(0, 0, 1))
    .build();

    assert_eq!(module.max_ir_schema(), Some(semver(0, 0, 1)));

    let report = validate_startup_dag(&ir_version_request(module));
    let errors = ir_version_errors(&report);
    assert_eq!(
        errors.len(),
        1,
        "an explicit max_ir_schema below the host must reject exactly once: {errors:?}"
    );
    assert!(matches!(
        errors[0].detail,
        SchedulerError::IrVersionIncompatible { .. }
    ));

    // Manifest half: `compatibility.max-ir-schema = "0.0.1"` round-trips
    // through ingestion as the declared bound.
    let fixture = ModuleFixture::new("explicit-max");
    write_module_in(
        fixture.root(),
        "explicit-max",
        &valid_manifest_toml("com.test.explicit-max", "Layer::Infill", true)
            .replace("max-ir-schema = \"2.0.0\"", "max-ir-schema = \"0.0.1\""),
        true,
    );
    let report = load_modules_from_roots_with_integrated(&[fixture.root().to_path_buf()], &[])
        .expect("the explicit-max manifest is valid");
    assert_eq!(report.modules.len(), 1);
    assert_eq!(
        report.modules[0].max_ir_schema(),
        Some(SemVer {
            major: 0,
            minor: 0,
            patch: 1
        })
    );
}
