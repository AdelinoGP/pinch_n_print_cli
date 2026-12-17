//! Acceptance-gate gap closure (docs/11 Â§3 Gate Rubric, docs/12 metrics).
//!
//! Each test category below corresponds to one row of the docs/11 Â§3 gate
//! rubric or one bound from docs/12 Â§Resource Bounds / Â§Operability.
//! No production code changes are required.

#![allow(missing_docs)]

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use slicer_ir::{
    BoundingBox3, ConfigValue, IndexedTriangleSet, MeshIR, ObjectMesh, Point3, RegionKey, SemVer,
    Transform3d,
};
use slicer_runtime::progress_events::{
    JsonLinesEmitter, ProgressError, ProgressEvent, ProgressEventType, ProgressPhase,
    ProgressStatus, SliceEventCollector,
};
use slicer_runtime::run::{run_slice_with_collector, SliceRunOptions};
use slicer_runtime::{
    build_intra_stage_dag, build_wasm_instance_pool, validate_startup_dag, AccessKind,
    DagValidationPass, DagValidationRequest, InstancePoolMode, LoadedModule, LoadedModuleBuilder,
    ModuleAccessAudit, Producer, SchedulerError, StageDag, WasmArtifactMetadata,
};

// â”€â”€ Shared fixtures â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn loaded_module(id: &str, stage: &str, reads: &[&str], writes: &[&str]) -> LoadedModule {
    LoadedModuleBuilder::new(
        id,
        semver(1, 0, 0),
        stage,
        slicer_schema::TIER_LAYER,
        PathBuf::from(format!("fixtures/{id}.wasm")),
    )
    .ir_reads(reads.iter().map(|s| s.to_string()).collect())
    .ir_writes(writes.iter().map(|s| s.to_string()).collect())
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .build()
}

fn artifact_meta(shared_memory: bool) -> WasmArtifactMetadata {
    WasmArtifactMetadata {
        uses_shared_memory: shared_memory,
    }
}

// exhaustive: DagValidationRequest explicit test fixture preserves boundary data
fn dag_request(modules: Vec<LoadedModule>, audits: Vec<ModuleAccessAudit>) -> DagValidationRequest {
    let stage = "Layer::Support".to_string();
    let producers: Vec<&dyn Producer> = modules.iter().map(|m| m as &dyn Producer).collect();
    let nodes = build_intra_stage_dag(stage.clone(), &producers).expect("dag should build");
    // exhaustive: DagValidationRequest explicit test fixture preserves boundary data
    DagValidationRequest {
        modules,
        stage_dags: vec![StageDag { stage, nodes }],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: audits,
        // exhaustive: DagValidationRequest boundary/test fixture requires explicit field construction
        // exhaustive: DagValidationRequest explicit test fixture preserves boundary data
    }
    // exhaustive: DagValidationRequest explicit test fixture preserves boundary data
}

// â”€â”€ Coupling Control: host-boundary access enforcement parity â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// docs/11 Â§3 row "Coupling Control"; docs/12 Â§Coupling Control.

/// An undeclared READ is one whose IR **root** the module never declared.
///
/// Reads are validated at root granularity (`read_is_declared` in
/// `crates/slicer-scheduler/src/validation.rs`), so the undeclared path here
/// uses a different root than the declared one. A same-root path such as
/// `A.undeclared.read` against a declared `A.declared` is *not* an undeclared
/// read: declaring a root declares the root. That asymmetry with writes — which
/// stay exact — is deliberate and is pinned by
/// `reads_match_at_root_granularity_writes_do_not` in
/// `crates/slicer-scheduler/tests/contract/core_module_ir_access_contract_tdd.rs`.
#[test]
fn undeclared_runtime_read_emits_structured_diagnostic_with_module_path_and_kind() {
    let m = loaded_module(
        "com.test.r",
        "Layer::Support",
        &["A.declared"],
        &["A.placeholder"],
    );
    // exhaustive: ModuleAccessAudit explicit test fixture preserves boundary data
    let audit = ModuleAccessAudit {
        module_id: m.id().to_string(),
        runtime_reads: vec!["B.undeclared.read".to_string()],
        runtime_writes: vec![],
        batch_calls: Vec::new(),
        diagnostics: Vec::new(),
        // exhaustive: ModuleAccessAudit boundary/test fixture requires explicit field construction
        // exhaustive: ModuleAccessAudit explicit test fixture preserves boundary data
    };
    let report = validate_startup_dag(&dag_request(vec![m], vec![audit]));
    let hits: Vec<_> = report
        .errors
        .iter()
        .filter(|d| d.pass == DagValidationPass::UndeclaredAccess)
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "exactly one undeclared-read diagnostic expected"
    );
    match &hits[0].detail {
        SchedulerError::UndeclaredAccess {
            module,
            access,
            path,
        } => {
            assert_eq!(module, "com.test.r");
            assert!(matches!(access, AccessKind::Read));
            assert_eq!(path, "B.undeclared.read");
        }
        other => panic!("unexpected detail: {other:?}"),
    }
}

#[test]
fn undeclared_runtime_write_emits_structured_diagnostic_with_kind_write() {
    let m = loaded_module("com.test.w", "Layer::Support", &[], &["A.declared"]);
    // exhaustive: ModuleAccessAudit explicit test fixture preserves boundary data
    let audit = ModuleAccessAudit {
        module_id: m.id().to_string(),
        runtime_reads: vec![],
        runtime_writes: vec!["A.undeclared.write".to_string()],
        batch_calls: Vec::new(),
        diagnostics: Vec::new(),
        // exhaustive: ModuleAccessAudit boundary/test fixture requires explicit field construction
        // exhaustive: ModuleAccessAudit explicit test fixture preserves boundary data
    };
    let report = validate_startup_dag(&dag_request(vec![m], vec![audit]));
    let kinds: Vec<&AccessKind> = report
        .errors
        .iter()
        .filter_map(|d| match &d.detail {
            SchedulerError::UndeclaredAccess { access, .. }
                if d.pass == DagValidationPass::UndeclaredAccess =>
            {
                Some(access)
            }
            _ => None,
        })
        .collect();
    assert_eq!(kinds.len(), 1);
    assert!(matches!(kinds[0], AccessKind::Write));
}

#[test]
fn declared_access_produces_no_undeclared_access_diagnostic() {
    let m = loaded_module("com.test.ok", "Layer::Support", &["A.r"], &["A.w"]);
    // exhaustive: ModuleAccessAudit explicit test fixture preserves boundary data
    let audit = ModuleAccessAudit {
        module_id: m.id().to_string(),
        runtime_reads: vec!["A.r".to_string()],
        runtime_writes: vec!["A.w".to_string()],
        batch_calls: Vec::new(),
        diagnostics: Vec::new(),
        // exhaustive: ModuleAccessAudit boundary/test fixture requires explicit field construction
        // exhaustive: ModuleAccessAudit explicit test fixture preserves boundary data
    };
    let report = validate_startup_dag(&dag_request(vec![m], vec![audit]));
    assert!(report
        .errors
        .iter()
        .all(|d| d.pass != DagValidationPass::UndeclaredAccess));
}

// â”€â”€ Determinism: instance pool isolation/serialization/concurrency â”€â”€â”€â”€â”€â”€
// docs/12 Â§Determinism + docs/04 instance-pool contract.

#[test]
fn parallel_safe_module_returns_distinct_slot_indices_across_threads() {
    let m = loaded_module("com.test.parallel", "Layer::Support", &[], &["A"]);
    let pool = Arc::new(
        build_wasm_instance_pool(
            m.id(),
            m.stage(),
            m.layer_parallel_safe(),
            4,
            artifact_meta(false),
        )
        .expect("parallel pool should build"),
    );
    assert_eq!(pool.mode(), InstancePoolMode::Parallel);

    // Hold all four slots simultaneously so each thread observes a distinct
    // slot index. Without holding the leases, slot reuse is allowed.
    let leases: Vec<_> = (0..4).map(|_| pool.acquire()).collect();
    let mut seen = HashSet::new();
    for l in &leases {
        seen.insert(l.slot_index());
    }
    assert_eq!(
        seen.len(),
        4,
        "parallel pool of size 4 must allocate 4 distinct slots"
    );
    drop(leases);

    // Concurrent re-acquisition must still terminate (no deadlock) â€” exercise
    // it from multiple threads to catch any contended-state regression.
    let mut handles = Vec::new();
    for _ in 0..8 {
        let p = Arc::clone(&pool);
        handles.push(thread::spawn(move || {
            let lease = p.acquire();
            let idx = lease.slot_index();
            drop(lease);
            idx
        }));
    }
    for h in handles {
        let idx = h.join().unwrap();
        assert!(idx < 4);
    }
}

// â”€â”€ Canonical ID / numeric edge cases â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// docs/12 Â§Determinism (canonical hash); docs/02 IR types.

#[test]
fn region_key_distinguishes_layer_object_and_region_components() {
    let base = RegionKey {
        global_layer_index: 1,
        object_id: "x".to_string(),
        region_id: 2,
        variant_chain: Vec::new(),
    };
    assert_ne!(
        base,
        RegionKey {
            global_layer_index: 99,
            ..base.clone()
        }
    );
    assert_ne!(
        base,
        RegionKey {
            object_id: "y".to_string(),
            ..base.clone()
        }
    );
    assert_ne!(
        base,
        RegionKey {
            region_id: 3,
            ..base.clone()
        }
    );
}

// â”€â”€ Operability: required progress-event set per slice â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// docs/12 Â§Operability "Required event set present for each run".

fn ts() -> u64 {
    1_000
}
fn sid() -> String {
    "slice-1".to_string()
}

/// The production module tree, resolved from the workspace root.
fn core_modules_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must resolve")
        .join("modules")
        .join("core-modules")
}

/// A closed `xy_extent` x `xy_extent` x `z_extent` mm box at `origin`, the same
/// fixture shape `tests/integration/layer_range_scope_tdd.rs::cube` slices. The
/// two extents are separate so the mesh's real height can match the
/// `world_z_extent` the planner reads (a 10 mm-tall mesh pinned to a 1 mm
/// world-Z extent would make the layer-count derivation meaningless).
fn block(origin: f32, xy_extent: f32, z_extent: f32) -> IndexedTriangleSet {
    let lo = origin;
    let hi = origin + xy_extent;
    let z_hi = origin + z_extent;
    IndexedTriangleSet {
        vertices: vec![
            Point3 {
                x: lo,
                y: lo,
                z: lo,
            },
            Point3 {
                x: hi,
                y: lo,
                z: lo,
            },
            Point3 {
                x: hi,
                y: hi,
                z: lo,
            },
            Point3 {
                x: lo,
                y: hi,
                z: lo,
            },
            Point3 {
                x: lo,
                y: lo,
                z: z_hi,
            },
            Point3 {
                x: hi,
                y: lo,
                z: z_hi,
            },
            Point3 {
                x: hi,
                y: hi,
                z: z_hi,
            },
            Point3 {
                x: lo,
                y: hi,
                z: z_hi,
            },
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7,
            6, 3, 0, 4, 3, 4, 7,
        ],
    }
}

/// A closed 10 x 10 x 1.0 mm block with its world-Z extent pinned to `[0, 1]`,
/// so the layer count is the object's own, not an inferred one.
fn cube_mesh() -> Arc<MeshIR> {
    Arc::new(MeshIR {
        // exhaustive: object geometry and its world-Z extent define the fixture.
        objects: vec![ObjectMesh {
            id: "acceptance-gate-cube".to_string(),
            mesh: block(0.0, 10.0, 1.0),
            transform: Transform3d {
                matrix: [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ],
            },
            world_z_extent: Some((0.0, 1.0)),
            ..Default::default()
        }],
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
        ..Default::default()
    })
}

/// `event[/phase]` counts in recorded order, for assertion messages.
fn event_histogram(events: &[ProgressEvent]) -> String {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for event in events {
        let label = format!("{:?}/{:?}", event.event, event.phase);
        match counts.iter_mut().find(|(seen, _)| *seen == label) {
            Some((_, count)) => *count += 1,
            None => counts.push((label, 1)),
        }
    }
    counts
        .into_iter()
        .map(|(label, count)| format!("{label}={count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// docs/12 §Operability "Required event set present for each run": every
/// documented event must be recorded by the pipeline that ran. The collector is
/// handed to `run_slice_with_collector`, so each assertion reads a value
/// production produced — this test constructs no `ProgressEvent`.
#[test]
fn required_event_set_is_present_for_a_minimal_run() {
    let collector = Arc::new(Mutex::new(SliceEventCollector::new()));
    let outcome = run_slice_with_collector(
        SliceRunOptions {
            mesh: cube_mesh(),
            model_label: "acceptance-gate-cube".to_string(),
            module_dirs: vec![core_modules_dir()],
            no_default_module_paths: true,
            // The `pnp_cli slice` default (docs/09). This is the switch that
            // attaches the per-phase/per-layer progress adapter; without it the
            // run takes the raw-config pipeline path and only the
            // validation/slice-end events reach the collector.
            progress_events: true,
            ..SliceRunOptions::default()
        },
        Some(Arc::clone(&collector)),
    )
    .expect("the minimal cube slice must succeed");

    let guard = collector.lock().expect("slice event collector mutex");
    let events = guard.events();
    let histogram = event_histogram(events);

    for phase in [
        ProgressPhase::Validation,
        ProgressPhase::Prepass,
        ProgressPhase::PerLayer,
        ProgressPhase::Postpass,
    ] {
        let starts = events
            .iter()
            .filter(|event| {
                event.event == ProgressEventType::PhaseStart && event.phase == Some(phase)
            })
            .count();
        assert_eq!(
            starts, 1,
            "expected exactly one phase_start for {phase:?}, got {starts}; events: {histogram}"
        );
        let completes = events
            .iter()
            .filter(|event| {
                event.event == ProgressEventType::PhaseComplete && event.phase == Some(phase)
            })
            .count();
        assert_eq!(
            completes, 1,
            "expected exactly one phase_complete for {phase:?}, got {completes}; events: {histogram}"
        );
    }

    // docs/09 §Required Events requires `layer_start`/`layer_complete` "for
    // every global layer". The pipeline announces that count on its `per_layer`
    // `phase_start` (`ProgressPipelineInstrumentation::on_phase_start_with_layer_count`
    // is called with `plan.global_layers.len()`), so the bound below is a value
    // this run produced.
    //
    // `SliceOutcome.layer_count` is still not the global-layer bound: it is
    // `PrintMetadata.layer_count` from the final `GCodeIR`, and a by-object
    // print sums per-instance rows there. It no longer derives from G-code
    // comment text, so CONFIG_BLOCK comments cannot inflate it; on this
    // single-object fixture it reads 5, the same value `slice_stats` reports.
    let announced_layers = events
        .iter()
        .find(|event| {
            event.event == ProgressEventType::PhaseStart
                && event.phase == Some(ProgressPhase::PerLayer)
        })
        .and_then(|event| event.layer_count)
        .expect("the per_layer phase_start must announce the global layer count");

    // Independent pin, so the coverage assertions below cannot pass vacuously:
    // if the pipeline announced 0 layers and emitted no layer events, the
    // sorted-equality checks against an empty `0..0` range would succeed. The
    // fixture is 1.0 mm tall with the default 0.2 mm first-layer/layer height,
    // so this run must announce exactly 5 global layers.
    assert_eq!(
        announced_layers, 5,
        "the 1.0 mm fixture at 0.2 mm layers must announce 5 global layers; \
         event histogram: {histogram}"
    );

    let layer_indices = |kind: ProgressEventType| -> Vec<u32> {
        let mut indices: Vec<u32> = events
            .iter()
            .filter(|event| event.event == kind)
            .map(|event| {
                event.layer_index.unwrap_or_else(|| {
                    panic!("{kind:?} must carry layer_index; events: {histogram}")
                })
            })
            .collect();
        indices.sort_unstable();
        indices
    };
    let expected_indices: Vec<u32> = (0..announced_layers).collect();
    assert_eq!(
        layer_indices(ProgressEventType::LayerStart),
        expected_indices,
        "expected exactly one layer_start for each of the {announced_layers} \
         announced layers, in index order; event histogram: {histogram}"
    );
    assert_eq!(
        layer_indices(ProgressEventType::LayerComplete),
        expected_indices,
        "expected exactly one layer_complete for each of the {announced_layers} \
         announced layers, in index order; event histogram: {histogram}"
    );
    // `SliceOutcome.layer_count` is `PrintMetadata.layer_count` — the same
    // field `slice_stats.layer_count` reports — and equals the announced
    // global count on this single-object fixture. The `>=` shape is retained
    // for by-object prints, whose per-instance rows can sum above the global
    // layer count; tightening this bound to equality is
    // `slice_outcome_layer_count_matches_slice_stats`'s job, not this test's.
    assert!(
        outcome.layer_count >= announced_layers,
        "SliceOutcome.layer_count ({}) must be at least the announced global \
         layer count ({announced_layers}); event histogram: {histogram}",
        outcome.layer_count
    );

    let slice_completes = events
        .iter()
        .filter(|event| event.event == ProgressEventType::SliceComplete)
        .count();
    assert_eq!(
        slice_completes, 1,
        "slice_complete must appear exactly once, got {slice_completes}; events: {histogram}"
    );
    assert_eq!(
        events.last().map(|event| event.event),
        Some(ProgressEventType::SliceComplete),
        "slice_complete must be the last event; events: {histogram}"
    );
}

/// AC-8 (packet 02 step 6): `SliceOutcome.layer_count` is
/// `PrintMetadata.layer_count` from the final `GCodeIR` — the same value the
/// `slice_stats` event reports — not a count of G-code comment lines. On the
/// 1.0 mm cube at 0.2 mm layers both read 5; the deleted marker counter read
/// 7 for this fixture (5 `;LAYER_CHANGE` markers plus the CONFIG_BLOCK
/// header's own `; layer_*` comment lines).
#[test]
fn slice_outcome_layer_count_matches_slice_stats() {
    let collector = Arc::new(Mutex::new(SliceEventCollector::new()));
    let outcome = run_slice_with_collector(
        SliceRunOptions {
            mesh: cube_mesh(),
            model_label: "acceptance-gate-cube".to_string(),
            module_dirs: vec![core_modules_dir()],
            no_default_module_paths: true,
            progress_events: true,
            ..SliceRunOptions::default()
        },
        Some(Arc::clone(&collector)),
    )
    .expect("the minimal cube slice must succeed");

    let guard = collector.lock().expect("slice event collector mutex");
    let events = guard.events();
    let histogram = event_histogram(events);

    let stats_layer_count = events
        .iter()
        .find(|event| event.event == ProgressEventType::SliceStats)
        .and_then(|event| event.layer_count)
        .expect("a successful slice must emit slice_stats carrying layer_count");
    assert_eq!(
        stats_layer_count, 5,
        "the 1.0 mm fixture at 0.2 mm layers must report 5 layers in slice_stats; \
         event histogram: {histogram}"
    );
    assert_eq!(
        outcome.layer_count, stats_layer_count,
        "SliceOutcome.layer_count must equal the slice_stats layer_count \
         (PrintMetadata.layer_count), got {} vs {stats_layer_count}; \
         event histogram: {histogram}",
        outcome.layer_count
    );
    assert_eq!(
        outcome.layer_count, 5,
        "SliceOutcome.layer_count must read 5 on this fixture, got {}",
        outcome.layer_count
    );
}

/// AC-N5 (packet 02 step 6): `SliceOutcome.layer_count` is independent of
/// CONFIG_BLOCK comment text. Two slices of the same model — one with
/// `layer_change_gcode` set to a template whose emitted text begins with
/// "; layer" (lines the deleted marker counter would have counted as extra
/// layers), one without — must report the same layer_count.
#[test]
fn layer_count_ignores_config_block_comment_text() {
    let slice = |config_overrides: HashMap<String, ConfigValue>| {
        run_slice_with_collector(
            SliceRunOptions {
                mesh: cube_mesh(),
                model_label: "acceptance-gate-cube".to_string(),
                module_dirs: vec![core_modules_dir()],
                no_default_module_paths: true,
                progress_events: true,
                config_overrides,
                ..SliceRunOptions::default()
            },
            None,
        )
        .expect("the cube slice must succeed")
    };

    let baseline = slice(HashMap::new());
    let mut overrides = HashMap::new();
    overrides.insert(
        "layer_change_gcode".to_string(),
        ConfigValue::String("; layer custom [layer_num]".to_string()),
    );
    let with_template = slice(overrides);

    assert_eq!(
        baseline.layer_count, with_template.layer_count,
        "layer_count must not depend on comment text: baseline {} vs \
         layer_change_gcode-template {}",
        baseline.layer_count, with_template.layer_count
    );
    assert_eq!(
        baseline.layer_count, 5,
        "the baseline slice must report 5 layers, got {}",
        baseline.layer_count
    );
}

#[test]
fn json_lines_emitter_preserves_event_order_and_one_event_per_line() {
    let events = vec![
        ProgressEvent::phase_start(sid(), ProgressPhase::PerLayer, ts()),
        ProgressEvent::layer_start(sid(), ProgressPhase::PerLayer, 0, ts()),
        ProgressEvent::layer_complete(
            sid(),
            ProgressPhase::PerLayer,
            0,
            ts(),
            1,
            ProgressStatus::Ok,
            false,
        ),
    ];
    let mut buf: Vec<u8> = Vec::new();
    {
        let emitter = JsonLinesEmitter::new(&mut buf);
        for e in &events {
            emitter.emit_event(e).expect("emit");
        }
    }
    let text = String::from_utf8(buf).expect("utf8");
    let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(lines.len(), events.len(), "exactly one JSON line per event");
    for line in &lines {
        let _: serde_json::Value = serde_json::from_str(line).expect("each line is valid JSON");
    }
    // Ordering preserved: layer_start precedes layer_complete (docs/11 Â§74).
    let ls_pos = text.find("layer_start").unwrap();
    let lc_pos = text.find("layer_complete").unwrap();
    assert!(ls_pos < lc_pos);
}

// â”€â”€ Recoverability: structured ProgressError variants serialize â”€â”€â”€â”€â”€â”€â”€â”€â”€
// docs/11 Â§74 + docs/04 Â§770-775.

#[test]
fn progress_error_serde_round_trips_with_all_fields() {
    // exhaustive: ProgressError serde fixture explicitly covers every serialized field
    let e = ProgressError {
        code: 504,
        message: "paint fallback".to_string(),
        fatal: false,
        suggestion: Some("regen paint".to_string()),
        reason: None,
    };
    let json = serde_json::to_string(&e).unwrap();
    let back: ProgressError = serde_json::from_str(&json).unwrap();
    assert_eq!(back, e);
    // suggestion=None is skipped in serialization (per `skip_serializing_if`).
    let no_suggestion = ProgressError {
        suggestion: None,
        ..e
    };
    let json2 = serde_json::to_string(&no_suggestion).unwrap();
    assert!(!json2.contains("suggestion"));
}
