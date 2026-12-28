//! WASM dispatch layer for the slicer-wasm-host crate.
//!
//! Contains all WIT/component-model dispatch machinery moved from
//! `slicer-runtime/src/dispatch.rs` in packet 83 Step 4a-iii.
//!
//! The four stage-runner trait implementations (`PrepassStageRunner`,
//! `LayerStageRunner`, `FinalizationStageRunner`, `PostpassStageRunner`)
//! are fully implemented in P83 Step 4b. No `&Blackboard`, `&LayerArena`,
//! or `&CompiledModule` references anywhere in this file.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use wasmtime::component::Resource;

use slicer_core::perimeter_spatial::diagnostics::{observe_prepared_region, RegionCaptureRecord};
use slicer_ir::{
    is_modifier_namespace_id as ir_is_modifier_namespace_id, GCodeCommand, GlobalLayer,
    LayerCollectionIR, RetractMode, StageId,
};
use slicer_scheduler::execution_plan::module_matches_active_region;
use slicer_sdk::native::{NativePostpassInput, NativeStageEntry};
use slicer_sdk::traits::{EntityMutation, LayerPlanningObject, SortKey};

use crate::binding::{
    CompiledModuleLive, FinalizationStageInput, LayerStageInput, PostpassStageInput,
    PrepassStageInput,
};
use crate::host::{self, HostExecutionContext, HostExecutionContextBuilder, PaintRegionLayerData};
use crate::instance::WasmEngine;
use crate::traits::{
    FinalizationStageRunner, LayerStageRunner, PostpassStageRunner, PrepassStageRunner,
};

thread_local! {
    /// Per-worker-thread slot holding the wasm linear-memory sample
    /// `(initial_bytes, peak_bytes)` from the most recent
    /// [`WasmRuntimeDispatcher::dispatch_layer_call`] on this thread.
    /// Read and cleared by `LayerStageRunner::last_wasm_mem_sample`.
    /// Rayon workers are stable threads, so a thread-local is safe for the
    /// per-layer parallel executor's `run_stage → on_module_end` sequence.
    static LAST_WASM_MEM_SAMPLE: Cell<(u64, u64)> = const { Cell::new((0, 0)) };

    /// Per-worker-thread slot holding the log messages emitted by the most
    /// recent module invocation on this thread. Each entry is `(level, message)`.
    /// Read and cleared by `last_log_messages` on the runner traits.
    static LAST_MODULE_LOG_MESSAGES: std::cell::RefCell<Vec<(String, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };

    /// Per-worker-thread slot holding the diagnostics emitted by the most
    /// recent prepass module invocation on this thread. Each entry is a
    /// `slicer_ir::Diagnostic`. Read and cleared by `last_diagnostics` on
    /// the `PrepassStageRunner` trait.
    static LAST_PREPASS_DIAGNOSTICS: std::cell::RefCell<Vec<slicer_ir::Diagnostic>> =
        const { std::cell::RefCell::new(Vec::new()) };

    /// Per-worker-thread slot holding the batched host-service calls made by
    /// the most recent layer- or prepass-module invocation on this thread.
    /// Each entry is `(ir_path, batch_size)`, one per batch. Read and cleared
    /// by `last_batch_calls` on the runner traits. Same thread-locality
    /// argument as `LAST_MODULE_LOG_MESSAGES`: rayon workers are stable
    /// threads, so `run_stage → audit` stays on one thread.
    static LAST_BATCH_CALLS: std::cell::RefCell<Vec<(String, u32)>> =
        const { std::cell::RefCell::new(Vec::new()) };

    /// Per-worker-thread slot holding the profile marks emitted by the most
    /// recent layer- or prepass-module invocation on this thread (ADR-0055).
    /// Read and cleared by `last_profile_marks` on the runner traits. Same
    /// thread-locality argument as `LAST_BATCH_CALLS`. Always empty when
    /// profiling is off — no store meters fuel then, and `profile_mark`
    /// records nothing.
    static LAST_PROFILE_MARKS: std::cell::RefCell<Vec<crate::profiling::ProfileMark>> =
        const { std::cell::RefCell::new(Vec::new()) };

    /// Per-worker-thread slot holding total fuel consumed by the guest during
    /// the most recent layer- or prepass-module invocation on this thread.
    /// Read and cleared by `last_call_fuel`. `0` means "no sample" — either
    /// profiling is off, or the guest genuinely executed nothing. Mirrors
    /// `LAST_WASM_MEM_SAMPLE`, including the replace-on-read semantics.
    static LAST_CALL_FUEL: Cell<u64> = const { Cell::new(0) };

    // Opt-in, call-scoped observation of the exact context handed to commit.
    // Ordinary dispatch does not clone or retain authored-coloring authority.
    static AUTHORED_COLORING_CAPTURE: std::cell::RefCell<Option<Vec<crate::marshal::AuthoredColoringContext>>> =
        const { std::cell::RefCell::new(None) };
}

fn add_wasi_to_linker(linker: &mut wasmtime::component::Linker<HostExecutionContext>) {
    wasmtime_wasi::p2::add_to_linker_sync(linker).expect("WASI linker registration must succeed");
}

// Store projection is transport-only: all resource insertion and output handling
// below remains shared, including source identity and selected-target authority.
trait LayerCallState: Sized + 'static {
    fn ordinary(&self) -> &HostExecutionContext;
    fn ordinary_mut(&mut self) -> &mut HostExecutionContext;
    fn linker(
        engine: &wasmtime::Engine,
        stage: &str,
    ) -> wasmtime::Result<wasmtime::component::Linker<Self>>;
}

impl LayerCallState for HostExecutionContext {
    fn ordinary(&self) -> &HostExecutionContext {
        self
    }
    fn ordinary_mut(&mut self) -> &mut HostExecutionContext {
        self
    }
    fn linker(
        engine: &wasmtime::Engine,
        stage: &str,
    ) -> wasmtime::Result<wasmtime::component::Linker<Self>> {
        let mut linker = wasmtime::component::Linker::new(engine);
        add_wasi_to_linker(&mut linker);
        // A preparation-capable module's single artifact imports these two
        // interfaces even when the call is an ordinary stage export, and
        // wasmtime resolves every import at instantiation. Ordinary dispatch has
        // no preparation owner or grants, so the stub in `preparation_denied`
        // denies every call; a successful slice proves the ordinary export never
        // reaches it.
        crate::preparation::preparation_types::add_to_linker::<_, wasmtime::component::HasSelf<_>>(
            &mut linker,
            |ctx| ctx,
        )?;
        crate::preparation::plan_access::add_to_linker::<_, wasmtime::component::HasSelf<_>>(
            &mut linker,
            |ctx| ctx,
        )?;
        macro_rules! register {
            ($world:ident) => {
                host::$world::LayerModule::add_to_linker::<_, wasmtime::component::HasSelf<_>>(
                    &mut linker,
                    |ctx| ctx,
                )?
            };
        }
        match stage {
            "Layer::Infill" => register!(layer_infill),
            "Layer::InfillPostProcess" => register!(layer_infill_postprocess),
            "Layer::Perimeters" => register!(layer_perimeters),
            "Layer::PerimetersPostProcess" => register!(layer_perimeters_postprocess),
            "Layer::Support" => register!(layer_support),
            "Layer::SupportPostProcess" => register!(layer_support_postprocess),
            "Layer::AnchoredEvents" => register!(layer_anchored_events),
            "Layer::PathOptimization" => register!(layer_path_optimization),
            _ => wasmtime::bail!("unknown layer stage: {stage}"),
        }
        Ok(linker)
    }
}

impl LayerCallState for crate::preparation::PreparedHostState {
    fn ordinary(&self) -> &HostExecutionContext {
        self.ordinary()
    }
    fn ordinary_mut(&mut self) -> &mut HostExecutionContext {
        self.ordinary_mut()
    }
    fn linker(
        engine: &wasmtime::Engine,
        stage: &str,
    ) -> wasmtime::Result<wasmtime::component::Linker<Self>> {
        Self::linker(engine, stage)
    }
}

// Borrows one fresh call store. Restores its empty context when extracting the
// completed ordinary context; no guest resources or arena escape the call.
struct LayerCallStore<'a, T: LayerCallState> {
    store: &'a mut wasmtime::Store<T>,
    empty: HostExecutionContext,
}

impl<T: LayerCallState> LayerCallStore<'_, T> {
    fn data(&self) -> &HostExecutionContext {
        self.store.data().ordinary()
    }
    fn data_mut(&mut self) -> &mut HostExecutionContext {
        self.store.data_mut().ordinary_mut()
    }
    fn into_data(self) -> HostExecutionContext {
        std::mem::replace(self.store.data_mut().ordinary_mut(), self.empty)
    }
}

impl<T: LayerCallState> wasmtime::AsContext for LayerCallStore<'_, T> {
    type Data = T;
    fn as_context(&self) -> wasmtime::StoreContext<'_, T> {
        self.store.as_context()
    }
}

impl<T: LayerCallState> wasmtime::AsContextMut for LayerCallStore<'_, T> {
    fn as_context_mut(&mut self) -> wasmtime::StoreContextMut<'_, T> {
        self.store.as_context_mut()
    }
}

/// Structured runtime dispatch error with full diagnostic context.
#[derive(Debug, Clone)]
pub struct DispatchError {
    /// Module identifier from manifest.
    pub module_id: String,
    /// Stage being executed.
    pub stage_id: String,
    /// Export function name that was targeted.
    pub export_name: String,
    /// Phase where the error occurred.
    pub phase: DispatchPhase,
    /// Human-readable root cause.
    pub reason: String,
}

/// Phase within the dispatch lifecycle where an error occurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchPhase {
    /// No compiled component available for the module.
    MissingComponent,
    /// Unknown stage ID with no export mapping.
    UnknownStage,
    /// Typed host import linker setup failed.
    LinkerSetup,
    /// Per-call execution context creation failed (resource push error).
    ContextCreation,
    /// Typed component-model instantiation through bindgen failed.
    TypedInstantiation,
    /// Typed export call through the component-model boundary failed.
    TypedExportCall,
    /// Collected guest output failed validation or arena commit.
    OutputCommit,
}

impl std::fmt::Display for DispatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "dispatch error for module '{}' at stage '{}' (export '{}', phase {:?}): {}",
            self.module_id, self.stage_id, self.export_name, self.phase, self.reason
        )
    }
}

impl std::error::Error for DispatchError {}

/// Log a module error that the WIT contract says the host continues past.
///
/// `common.wit`'s `module-error.fatal` doc and `slicer-sdk`'s `error.rs`
/// ("If false, host logs and continues") define `fatal = false` as a
/// degraded-success signal, not a stage abort. Every dispatch path (layer,
/// prepass, finalization, postpass — wasm and native) routes its non-fatal
/// arm through this one warning so the policy has a single source.
fn warn_non_fatal_module_error(
    module_id: &str,
    stage_id: &str,
    export_name: Option<&str>,
    module_err: &slicer_sdk::error::ModuleError,
) {
    match export_name {
        Some(export_name) => log::warn!(
            "module {} at stage {} (export `{}`) reported non-fatal error (code={}): {}",
            module_id,
            stage_id,
            export_name,
            module_err.code,
            module_err.message
        ),
        None => log::warn!(
            "module {} at stage {} reported non-fatal error (code={}): {}",
            module_id,
            stage_id,
            module_err.code,
            module_err.message
        ),
    }
}

/// Wire-side counterpart to [`warn_non_fatal_module_error`].
///
/// The bindgen-generated `module-error` record is a distinct type from
/// `slicer_sdk::error::ModuleError`, so the two fields are passed explicitly
/// rather than converting (the SDK type is never constructed on this path).
fn warn_non_fatal_wire_module_error(
    module_id: &str,
    stage_id: &str,
    export_name: Option<&str>,
    code: u32,
    message: &str,
) {
    match export_name {
        Some(export_name) => log::warn!(
            "module {} at stage {} (export `{}`) reported non-fatal error (code={}): {}",
            module_id,
            stage_id,
            export_name,
            code,
            message
        ),
        None => log::warn!(
            "module {} at stage {} reported non-fatal error (code={}): {}",
            module_id,
            stage_id,
            code,
            message
        ),
    }
}

/// Convert a borrowed resource handle into an owned handle for component calls.
fn own<T: 'static>(r: Resource<T>) -> Resource<T> {
    Resource::new_own(r.rep())
}

// Per-stage prepass mod `Host` trait impls (ADR-0002 / packet 163). The
// per-stage bindgen mods each generate a `Host` trait at the world-mod's
// nested `slicer::<pkg>::<iface>` path. The trait extends the per-stage
// `HostXxxOutput` trait implemented in `host.rs` (where the resource
// callbacks live), so an empty body suffices here. The chain is satisfied
// through `HasSelf<HostExecutionContext>` in the per-stage `add_to_linker`
// calls in the dispatch arms above.
impl host::prepass_mesh_analysis::slicer::prepass_mesh_analysis::mesh_analysis_types::Host
    for HostExecutionContext
{
}
impl host::prepass_layer_planning::slicer::prepass_layer_planning::layer_planning_types::Host
    for HostExecutionContext
{
}
impl host::prepass_seam_planning::slicer::prepass_seam_planning::seam_planning_types::Host
    for HostExecutionContext
{
}
impl host::prepass_seam_planning::slicer::prepass_types::prepass_types::Host
    for HostExecutionContext
{
}
impl host::prepass_slice_postprocess::slicer::prepass_slice_postprocess::slice_postprocess_types::Host
    for HostExecutionContext
{
}
impl host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::Host
    for HostExecutionContext
{
}
impl host::prepass_support_geometry::slicer::prepass_support_geometry::exact_z_support_query::Host
    for HostExecutionContext
{
    fn query(
        &mut self,
        object_id: String,
        region_id: u64,
        variant_chain: Vec<(
            String,
            host::layer_perimeters::slicer::ir_handles::ir_handles::PaintValue,
        )>,
        physical_z_mm: f32,
    ) -> wasmtime::Result<Result<host::prepass_support_geometry::slicer::prepass_support_geometry::exact_z_support_query::QueryResult, String>>{
        let service = self
            .exact_z_query
            .as_ref()
            .ok_or_else(|| wasmtime::Error::msg("exact-z-support-query unavailable"))?;
        // Convert the WIT chain to the IR chain the service keys on — the
        // same per-value conversion the host-side query-view trait impls
        // apply via `wit_chain_to_ir_key` (`host.rs`). An empty chain is the
        // exact identity of a genuinely chain-less source, never a wildcard.
        let ir_chain: Vec<(String, slicer_ir::PaintValue)> = variant_chain
            .iter()
            .map(|(name, value)| {
                (
                    name.clone(),
                    crate::marshal::leaf::convert_paint_value(value),
                )
            })
            .collect();
        let result = service.query(&object_id, region_id, &ir_chain, physical_z_mm);
        let result = result.map_err(|e| wasmtime::Error::msg(e))?;
        Ok(Ok(host::prepass_support_geometry::slicer::prepass_support_geometry::exact_z_support_query::QueryResult {
            z_units: result.z_units,
            occupancy: host::ir_to_wit_expolygons(&result.occupancy),
            blockers: host::ir_to_wit_expolygons(&result.blockers),
            termination_surfaces: host::ir_to_wit_expolygons(&result.termination_surfaces),
            baseline_envelope: host::ir_to_wit_expolygons(&result.baseline_envelope),
        }))
    }
}
/// Convert host-side `slicer_ir::RetractMode` to the WIT enum used by the
/// postpass-module bindings (host→guest direction).
fn retract_mode_to_postpass_wit(
    mode: RetractMode,
) -> host::postpass_gcode::slicer::postpass_gcode_postprocess::gcode_postprocess_types::RetractMode
{
    use host::postpass_gcode::slicer::postpass_gcode_postprocess::gcode_postprocess_types::RetractMode as PostpassRetractMode;
    match mode {
        RetractMode::Gcode => PostpassRetractMode::Gcode,
        RetractMode::Firmware => PostpassRetractMode::Firmware,
    }
}

fn convert_gcode_command_to_postpass_wit(
    command: &GCodeCommand,
) -> host::postpass_gcode::slicer::postpass_gcode_postprocess::gcode_postprocess_types::GcodeCommand
{
    use host::postpass_gcode::slicer::postpass_gcode_postprocess::gcode_postprocess_types as ppt;
    match command {
        GCodeCommand::Move {
            x,
            y,
            z,
            e,
            f,
            role,
        } => ppt::GcodeCommand::Move(ppt::GcodeMoveCmd {
            x: *x,
            y: *y,
            z: *z,
            e: *e,
            f: *f,
            role: host::ir_to_wit_extrusion_role(role),
        }),
        GCodeCommand::Retract {
            length,
            speed,
            mode,
        } => ppt::GcodeCommand::Retract(ppt::GcodeRetractCmd {
            length: *length,
            speed: *speed,
            mode: retract_mode_to_postpass_wit(*mode),
        }),
        GCodeCommand::Unretract {
            length,
            speed,
            mode,
        } => ppt::GcodeCommand::Unretract(ppt::GcodeRetractCmd {
            length: *length,
            speed: *speed,
            mode: retract_mode_to_postpass_wit(*mode),
        }),
        GCodeCommand::FanSpeed { value } => {
            ppt::GcodeCommand::FanSpeed(ppt::GcodeFanSpeedCmd { value: *value })
        }
        GCodeCommand::Temperature {
            tool,
            celsius,
            wait,
        } => ppt::GcodeCommand::Temperature(ppt::GcodeTemperatureCmd {
            tool: *tool,
            celsius: *celsius,
            wait: *wait,
        }),
        GCodeCommand::ToolChange {
            after_entity_index,
            from,
            to,
        } => ppt::GcodeCommand::ToolChange(ppt::GcodeToolChangeCmd {
            after_entity_index: *after_entity_index,
            from_tool: *from,
            to_tool: *to,
        }),
        GCodeCommand::Comment { text } => ppt::GcodeCommand::Comment(text.clone()),
        GCodeCommand::Raw { text } => ppt::GcodeCommand::Raw(text.clone()),
        // ExtrusionMode is not yet a WIT variant; pass through as Raw so postpass
        // modules see the correct M82/M83 line.
        GCodeCommand::ExtrusionMode { absolute } => ppt::GcodeCommand::Raw(if *absolute {
            "M82".to_string()
        } else {
            "M83".to_string()
        }),
    }
}

// collect_postpass_output moved to crate::marshal::out (packet 113, ADR-0021).
// Used below via crate::marshal::collect_postpass_output.

/// Runtime dispatcher that invokes WASM module exports through the component model.
///
/// All four runner families (layer, prepass, finalization, postpass) use typed
/// component-model boundaries through `HostExecutionContext` and world-specific
/// bindings (`LayerModule`, `PrepassModule`, `FinalizationModule`, `PostpassModule`).
///
/// Each call:
/// 1. Resolves the stage→export mapping
/// 2. Acquires a pool slot from the module's instance pool
/// 3. Creates a per-call `HostExecutionContext`
/// 4. Instantiates the compiled component through typed bindings
/// 5. Calls the resolved typed export function
/// 6. Releases the pool slot (via RAII lease drop)
pub struct WasmRuntimeDispatcher {
    engine: Arc<WasmEngine>,
    /// Host-resolved per-object inputs for `PrePass::LayerPlanning`.
    layer_planning_objects: Arc<[LayerPlanningObject]>,
    /// Accumulated runtime reads from postpass dispatch calls.
    /// Populated by `run_gcode_postprocess` and `run_text_postprocess`,
    /// consumed by `take_runtime_reads`.
    postpass_runtime_reads: std::sync::Mutex<Vec<Vec<String>>>,
    /// Accumulated batched host-service calls from postpass dispatch calls,
    /// one inner `Vec` per call that made a batched host-service call.
    /// Populated by `dispatch_postpass_gcode_call` /
    /// `dispatch_postpass_text_call`, consumed by `take_batch_calls`.
    /// A parallel stash rather than a wider tuple return, so the existing
    /// `(Result, Vec<String>)` dispatch signatures are untouched. Mutex-guarded
    /// because postpass dispatch runs through shared `&self` references and may
    /// be called concurrently.
    postpass_batch_calls: std::sync::Mutex<Vec<Vec<(String, u32)>>>,
    /// Accumulated profile marks from postpass dispatch calls, one inner `Vec`
    /// per call. Postpass dispatch runs through shared `&self` references and
    /// may run concurrently, so the stash is mutex-guarded like the other
    /// postpass captures; entries are appended in completion order, not
    /// invocation order.
    postpass_profile_marks: std::sync::Mutex<Vec<Vec<crate::profiling::ProfileMark>>>,
    /// Total fuel consumed per postpass dispatch call. One entry per call
    /// including calls that consumed nothing. Each call pushes exactly one
    /// entry, but under concurrent dispatch the separate capture mutexes do
    /// not establish a stable per-call pairing across channels.
    postpass_call_fuel: std::sync::Mutex<Vec<u64>>,
}

impl WasmRuntimeDispatcher {
    /// Create a new dispatcher backed by the given WASM engine.
    pub fn new(engine: Arc<WasmEngine>) -> Self {
        Self {
            engine,
            layer_planning_objects: Arc::from([]),
            postpass_runtime_reads: std::sync::Mutex::new(Vec::new()),
            postpass_batch_calls: std::sync::Mutex::new(Vec::new()),
            postpass_profile_marks: std::sync::Mutex::new(Vec::new()),
            postpass_call_fuel: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// Supply the host-resolved records consumed by `PrePass::LayerPlanning`.
    pub fn with_layer_planning_objects(mut self, objects: Vec<LayerPlanningObject>) -> Self {
        self.layer_planning_objects = objects.into();
        self
    }

    /// Build the `wasmtime::Store` for one dispatch call.
    ///
    /// The single construction point for every store in this file. Routing all
    /// of them through here is what guarantees the fuel budget is set — with
    /// `Config::consume_fuel` on, a store that missed it traps on its first
    /// instruction, and that failure would read as a broken module rather than
    /// as a forgotten call site. It also carries the engine's profiling flag
    /// onto the context, which is what `profile-enabled` answers with.
    fn new_call_store(
        &self,
        mut ctx: HostExecutionContext,
    ) -> wasmtime::Store<HostExecutionContext> {
        ctx.set_profiling_enabled(self.engine.profiling_enabled());
        let mut store = crate::instance::new_store(&self.engine, ctx);
        store.limiter(|ctx| &mut ctx.mem_tracker);
        store
    }

    /// Move a finished postpass call's profile marks and fuel total into the
    /// per-dispatcher stashes `take_profile_marks` / `take_call_fuel` drain.
    fn stash_postpass_profile(&self, store: &mut wasmtime::Store<HostExecutionContext>) {
        self.postpass_call_fuel
            .lock()
            .expect("postpass call-fuel capture mutex poisoned")
            .push(call_fuel_consumed(store));
        let marks: Vec<crate::profiling::ProfileMark> =
            std::mem::take(&mut store.data_mut().profile_marks);
        self.postpass_profile_marks
            .lock()
            .expect("postpass profile-marks capture mutex poisoned")
            .push(marks);
    }

    /// Move a finished postpass call's batched host-service records into the
    /// per-dispatcher stash `take_batch_calls` drains. Empty calls push nothing,
    /// mirroring how `postpass_runtime_reads` skips empty read sets.
    fn stash_postpass_batch_calls(&self, ctx: &mut HostExecutionContext) {
        if ctx.batch_calls.is_empty() {
            return;
        }
        let calls: Vec<(String, u32)> = std::mem::take(&mut ctx.batch_calls);
        self.postpass_batch_calls
            .lock()
            .expect("postpass batch-calls capture mutex poisoned")
            .push(calls);
    }

    // ── Typed layer-world dispatch ─────────────────────────────────────

    /// Dispatch a layer-stage call through the typed component-model boundary.
    ///
    /// Called by `LayerStageRunner::run_stage` with fields pre-projected from
    /// `LayerStageInput<'_>` and `CompiledModuleLive<'_>` (P83 Step 4b).
    #[allow(clippy::too_many_arguments)]
    fn dispatch_layer_call<T: LayerCallState>(
        &self,
        call_store: &mut wasmtime::Store<T>,
        stage_id: &StageId,
        module_id: &str,
        _module_id_str: &str,
        layer: &GlobalLayer,
        wasm_component: Option<&wasmtime::component::Component>,
        instance_pool: &Arc<crate::pool::WasmInstancePool>,
        _config_view: &slicer_ir::ConfigView,
        envelope_floor: f32,
        envelope_height: f32,
        mesh_ir: Arc<slicer_ir::MeshIR>,
        held_claims_map: std::collections::HashMap<crate::marshal::OriginId, Vec<String>>,
        effective_config_view: slicer_ir::ConfigView,
        tool_topology: slicer_ir::ConfigTopology,
        config_fields_per_region: std::collections::HashMap<
            crate::marshal::OriginId,
            std::collections::HashMap<String, host::ConfigValueStorage>,
        >,
        layer_index: u32,
        layer_z: f32,
        _paint_ir: Option<&()>,
        seam_plan_ir: Option<&slicer_ir::SeamPlanIR>,
        support_plan_ir: Option<&slicer_ir::SupportPlanIR>,
        slice_ir: Option<&slicer_ir::SliceIR>,
        layer_collection: Option<&slicer_ir::LayerCollectionIR>,
        surface_classification: Option<&slicer_ir::SurfaceClassificationIR>,
        infill_ir: Option<&slicer_ir::InfillIR>,
        support_ir: Option<&slicer_ir::SupportIR>,
        transport: &crate::marshal::transport::LayerTransport<'_>,
        preparation_failure: &mut Option<Arc<crate::preparation::PreparationFailure>>,
    ) -> Result<HostExecutionContext, DispatchError> {
        use slicer_schema::export_for_stage_id;
        let export_name = export_for_stage_id(stage_id).unwrap_or("unknown");

        // Acquire pool slot for concurrency control (RAII — released on drop).
        let _lease = instance_pool.acquire();

        let engine = self.engine.wasmtime_engine();

        let mk_linker_err = |e: wasmtime::Error| DispatchError {
            module_id: module_id.to_string(),
            stage_id: stage_id.clone(),
            export_name: export_name.to_string(),
            phase: DispatchPhase::LinkerSetup,
            reason: e.to_string(),
        };
        let mk_ctx_err = |e: wasmtime::Error| DispatchError {
            module_id: module_id.to_string(),
            stage_id: stage_id.clone(),
            export_name: export_name.to_string(),
            phase: DispatchPhase::ContextCreation,
            reason: e.to_string(),
        };
        let mk_call_err = |e: wasmtime::Error| DispatchError {
            module_id: module_id.to_string(),
            stage_id: stage_id.clone(),
            export_name: export_name.to_string(),
            phase: DispatchPhase::TypedExportCall,
            reason: e.to_string(),
        };
        let mk_inst_err = |e: wasmtime::Error| DispatchError {
            module_id: module_id.to_string(),
            stage_id: stage_id.clone(),
            export_name: export_name.to_string(),
            phase: DispatchPhase::TypedInstantiation,
            reason: format!(
                "{e}; module does not export the interface required by stage {stage_id}: {}",
                slicer_schema::qualified_export_for_stage_id(stage_id).unwrap_or_default(),
            ),
        };

        let new_layer_store = |mut ctx: HostExecutionContext| {
            let call_store = call_store;
            // This dispatch path requires selection; other context builders
            // retain legacy non-indexed accessor behavior.
            ctx.indexed_delivery = true;
            ctx.set_scoped_config(tool_topology.clone());
            ctx.set_profiling_enabled(self.engine.profiling_enabled());
            let empty = std::mem::replace(call_store.data_mut().ordinary_mut(), ctx);
            LayerCallStore {
                store: call_store,
                empty,
            }
        };
        let (call_result, mut store, mem_initial_bytes) = match stage_id.as_str() {
            "Layer::Infill" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let linker = T::linker(engine, stage_id).map_err(mk_linker_err)?;
                let ctx = HostExecutionContextBuilder::new(
                    module_id.to_string(),
                    envelope_floor,
                    envelope_height,
                )
                .mesh_ir(Some(mesh_ir))
                .build();
                let mut store = new_layer_store(ctx);
                store.data_mut().set_held_claims_per_region(held_claims_map);
                let default_config_fields =
                    host::config_view_to_data(&effective_config_view).fields;
                store
                    .data_mut()
                    .set_config_fields_per_region(config_fields_per_region);
                store
                    .data_mut()
                    .set_default_config_fields(default_config_fields);
                let bindings =
                    host::layer_infill::LayerModule::instantiate(&mut store, component, &linker)
                        .map_err(mk_inst_err)?;
                let mem_initial_bytes = store.data().mem_tracker.current_bytes;
                let region_handles = push_slice_regions(
                    &mut store,
                    transport,
                    slice_ir,
                    layer_z,
                    surface_classification,
                    layer,
                    false,
                )
                .map_err(mk_ctx_err)?;
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(&effective_config_view))
                    .map_err(mk_ctx_err)?;
                let (paint_data, support_data) = build_paint_layer_data_with_plan(
                    None,
                    layer_index,
                    support_plan_ir,
                    transport.non_model_targets.iter().any(|target| {
                        matches!(
                            target.source,
                            crate::selection::LayerTargetSource::Raft { .. }
                        )
                    }),
                );
                let paint = store
                    .data_mut()
                    .push_paint_region_layer_view(paint_data)
                    .map_err(mk_ctx_err)?;
                let support_query = store
                    .data_mut()
                    .push_support_query_view(support_data)
                    .map_err(mk_ctx_err)?;
                let output = store
                    .data_mut()
                    .push_infill_output_builder()
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_layer_infill_infill()
                    .call_run(
                        &mut store,
                        layer_index as i32,
                        &region_handles,
                        own(paint),
                        own(support_query),
                        own(output),
                        own(config_handle),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store, mem_initial_bytes))
            }
            "Layer::InfillPostProcess" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let linker = T::linker(engine, stage_id).map_err(mk_linker_err)?;
                let ctx = HostExecutionContextBuilder::new(
                    module_id.to_string(),
                    envelope_floor,
                    envelope_height,
                )
                .mesh_ir(Some(mesh_ir))
                .build();
                let mut store = new_layer_store(ctx);
                store.data_mut().set_held_claims_per_region(held_claims_map);
                let default_config_fields =
                    host::config_view_to_data(&effective_config_view).fields;
                store
                    .data_mut()
                    .set_config_fields_per_region(config_fields_per_region);
                store
                    .data_mut()
                    .set_default_config_fields(default_config_fields);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(&effective_config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings = host::layer_infill_postprocess::LayerModule::instantiate(
                    &mut store, component, &linker,
                )
                .map_err(mk_inst_err)?;
                let mem_initial_bytes = store.data().mem_tracker.current_bytes;
                // A perimeter-only invocation has indexed source authority but
                // no model views to enrich. Deliver those exact perimeter
                // identities instead of silently passing an empty collection.
                let region_handles = if transport.models.is_empty() {
                    push_perimeter_regions(&mut store, transport, None, layer_index)
                } else {
                    push_infill_postprocess_regions(&mut store, transport, layer_z)
                }
                .map_err(mk_ctx_err)?;
                let prior_infill = infill_ir
                    .map(crate::marshal::infill_ir_to_prior_regions)
                    .unwrap_or_default();
                let output = store
                    .data_mut()
                    .push_infill_output_builder()
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_layer_infill_postprocess_infill_postprocess()
                    .call_run(
                        &mut store,
                        layer_index as i32,
                        &region_handles,
                        &prior_infill,
                        own(output),
                        own(config_handle),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store, mem_initial_bytes))
            }
            "Layer::Perimeters" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let linker = T::linker(engine, stage_id).map_err(mk_linker_err)?;
                let ctx = HostExecutionContextBuilder::new(
                    module_id.to_string(),
                    envelope_floor,
                    envelope_height,
                )
                .mesh_ir(Some(mesh_ir))
                .build();
                let mut store = new_layer_store(ctx);
                store.data_mut().set_held_claims_per_region(held_claims_map);
                let default_config_fields =
                    host::config_view_to_data(&effective_config_view).fields;
                store
                    .data_mut()
                    .set_config_fields_per_region(config_fields_per_region);
                store
                    .data_mut()
                    .set_default_config_fields(default_config_fields);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(&effective_config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings = host::layer_perimeters::LayerModule::instantiate(
                    &mut store, component, &linker,
                )
                .map_err(mk_inst_err)?;
                let mem_initial_bytes = store.data().mem_tracker.current_bytes;
                let region_handles = push_slice_regions(
                    &mut store,
                    transport,
                    slice_ir,
                    layer_z,
                    surface_classification,
                    layer,
                    true,
                )
                .map_err(mk_ctx_err)?;
                let paint_data = build_paint_layer_data(None, layer_index, layer.is_raft);
                let paint = store
                    .data_mut()
                    .push_paint_region_layer_view(paint_data)
                    .map_err(mk_ctx_err)?;
                let output = store
                    .data_mut()
                    .push_perimeter_output_builder()
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_layer_perimeters_perimeters()
                    .call_run(
                        &mut store,
                        layer_index as i32,
                        &region_handles,
                        own(paint),
                        own(output),
                        own(config_handle),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store, mem_initial_bytes))
            }
            "Layer::PerimetersPostProcess" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let linker = T::linker(engine, stage_id).map_err(mk_linker_err)?;
                let ctx = HostExecutionContextBuilder::new(
                    module_id.to_string(),
                    envelope_floor,
                    envelope_height,
                )
                .mesh_ir(Some(mesh_ir))
                .build();
                let mut store = new_layer_store(ctx);
                store.data_mut().set_held_claims_per_region(held_claims_map);
                let default_config_fields =
                    host::config_view_to_data(&effective_config_view).fields;
                store
                    .data_mut()
                    .set_config_fields_per_region(config_fields_per_region);
                store
                    .data_mut()
                    .set_default_config_fields(default_config_fields);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(&effective_config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings = host::layer_perimeters_postprocess::LayerModule::instantiate(
                    &mut store, component, &linker,
                )
                .map_err(mk_inst_err)?;
                let mem_initial_bytes = store.data().mem_tracker.current_bytes;
                let region_handles =
                    push_perimeter_regions(&mut store, transport, seam_plan_ir, layer_index)
                        .map_err(mk_ctx_err)?;
                let output = store
                    .data_mut()
                    .push_perimeter_output_builder()
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_layer_perimeters_postprocess_perimeters_postprocess()
                    .call_run(
                        &mut store,
                        layer_index as i32,
                        &region_handles,
                        own(output),
                        own(config_handle),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store, mem_initial_bytes))
            }
            "Layer::Support" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let linker = T::linker(engine, stage_id).map_err(mk_linker_err)?;
                let ctx = HostExecutionContextBuilder::new(
                    module_id.to_string(),
                    envelope_floor,
                    envelope_height,
                )
                .mesh_ir(Some(mesh_ir))
                .build();
                let mut store = new_layer_store(ctx);
                store.data_mut().set_held_claims_per_region(held_claims_map);
                let default_config_fields =
                    host::config_view_to_data(&effective_config_view).fields;
                store
                    .data_mut()
                    .set_config_fields_per_region(config_fields_per_region);
                store
                    .data_mut()
                    .set_default_config_fields(default_config_fields);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(&effective_config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings =
                    host::layer_support::LayerModule::instantiate(&mut store, component, &linker)
                        .map_err(mk_inst_err)?;
                let mem_initial_bytes = store.data().mem_tracker.current_bytes;
                let region_handles = push_slice_regions(
                    &mut store,
                    transport,
                    slice_ir,
                    layer_z,
                    surface_classification,
                    layer,
                    false,
                )
                .map_err(mk_ctx_err)?;
                let (paint_data, support_data) = build_paint_layer_data_with_plan(
                    None,
                    layer_index,
                    support_plan_ir,
                    layer.is_raft,
                );
                let paint = store
                    .data_mut()
                    .push_paint_region_layer_view(paint_data)
                    .map_err(mk_ctx_err)?;
                let support_query = store
                    .data_mut()
                    .push_support_query_view(support_data)
                    .map_err(mk_ctx_err)?;
                let output = store
                    .data_mut()
                    .push_support_output_builder()
                    .map_err(mk_ctx_err)?;
                let collection = store
                    .data_mut()
                    .push_layer_collection_builder(project_ordered_entities_from(layer_collection))
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_layer_support_support()
                    .call_run(
                        &mut store,
                        layer_index as i32,
                        &region_handles,
                        own(paint),
                        own(support_query),
                        own(output),
                        own(collection),
                        own(config_handle),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store, mem_initial_bytes))
            }
            "Layer::AnchoredEvents" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let linker = T::linker(engine, stage_id).map_err(mk_linker_err)?;
                let ctx = HostExecutionContextBuilder::new(
                    module_id.to_string(),
                    envelope_floor,
                    envelope_height,
                )
                .mesh_ir(Some(mesh_ir))
                .build();
                let mut store = new_layer_store(ctx);
                store.data_mut().set_held_claims_per_region(held_claims_map);
                let default_config_fields =
                    host::config_view_to_data(&effective_config_view).fields;
                store
                    .data_mut()
                    .set_config_fields_per_region(config_fields_per_region);
                store
                    .data_mut()
                    .set_default_config_fields(default_config_fields);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(&effective_config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings = host::layer_anchored_events::LayerModule::instantiate(
                    &mut store, component, &linker,
                )
                .map_err(mk_inst_err)?;
                let mem_initial_bytes = store.data().mem_tracker.current_bytes;
                let region_handles = push_slice_regions(
                    &mut store,
                    transport,
                    slice_ir,
                    layer_z,
                    surface_classification,
                    layer,
                    false,
                )
                .map_err(mk_ctx_err)?;
                let snapshot = project_ordered_entities_from(layer_collection);
                let collection = store
                    .data_mut()
                    .push_layer_collection_builder(snapshot)
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_layer_anchored_events_anchored_events()
                    .call_run(
                        &mut store,
                        layer_index as i32,
                        &region_handles,
                        own(collection),
                        own(config_handle),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store, mem_initial_bytes))
            }
            "Layer::SupportPostProcess" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let linker = T::linker(engine, stage_id).map_err(mk_linker_err)?;
                let ctx = HostExecutionContextBuilder::new(
                    module_id.to_string(),
                    envelope_floor,
                    envelope_height,
                )
                .mesh_ir(Some(mesh_ir))
                .build();
                let mut store = new_layer_store(ctx);
                store.data_mut().set_held_claims_per_region(held_claims_map);
                let default_config_fields =
                    host::config_view_to_data(&effective_config_view).fields;
                store
                    .data_mut()
                    .set_config_fields_per_region(config_fields_per_region);
                store
                    .data_mut()
                    .set_default_config_fields(default_config_fields);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(&effective_config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings = host::layer_support_postprocess::LayerModule::instantiate(
                    &mut store, component, &linker,
                )
                .map_err(mk_inst_err)?;
                let mem_initial_bytes = store.data().mem_tracker.current_bytes;
                let region_handles = push_slice_regions(
                    &mut store,
                    transport,
                    slice_ir,
                    layer_z,
                    surface_classification,
                    layer,
                    false,
                )
                .map_err(mk_ctx_err)?;
                let (_, support_data) =
                    build_paint_layer_data_with_plan(None, layer_index, support_plan_ir, false);
                let support_query = store
                    .data_mut()
                    .push_support_query_view(support_data)
                    .map_err(mk_ctx_err)?;
                let prior_support = support_ir
                    .map(crate::marshal::support_ir_to_prior_entries)
                    .unwrap_or_default();
                let output = store
                    .data_mut()
                    .push_support_output_builder()
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_layer_support_postprocess_support_postprocess()
                    .call_run(
                        &mut store,
                        layer_index as i32,
                        &region_handles,
                        &prior_support,
                        own(support_query),
                        own(output),
                        own(config_handle),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store, mem_initial_bytes))
            }
            "Layer::PathOptimization" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let linker = T::linker(engine, stage_id).map_err(mk_linker_err)?;
                let ctx = HostExecutionContextBuilder::new(
                    module_id.to_string(),
                    envelope_floor,
                    envelope_height,
                )
                .mesh_ir(Some(mesh_ir))
                .build();
                let mut store = new_layer_store(ctx);
                store.data_mut().set_held_claims_per_region(held_claims_map);
                let default_config_fields =
                    host::config_view_to_data(&effective_config_view).fields;
                store
                    .data_mut()
                    .set_config_fields_per_region(config_fields_per_region);
                store
                    .data_mut()
                    .set_default_config_fields(default_config_fields);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(&effective_config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings = host::layer_path_optimization::LayerModule::instantiate(
                    &mut store, component, &linker,
                )
                .map_err(mk_inst_err)?;
                let mem_initial_bytes = store.data().mem_tracker.current_bytes;
                // `reduce_infill_retraction` reads the destination region's
                // partitioned `sparse_infill_area` (packet orca-feature-gaps_24),
                // which lives only on the `SliceIR` region; enrich the path
                // optimization views from the current slice exactly like
                // `Layer::InfillPostProcess` (falling back to perimeter-only
                // identities when the slice has no model views).
                let region_handles = if transport.models.is_empty() {
                    push_perimeter_regions(&mut store, transport, None, layer_index)
                } else {
                    push_infill_postprocess_regions(&mut store, transport, layer_z)
                }
                .map_err(mk_ctx_err)?;
                let output = store
                    .data_mut()
                    .push_gcode_output_builder()
                    .map_err(mk_ctx_err)?;
                let snapshot = project_ordered_entities_from(layer_collection);
                let collection = store
                    .data_mut()
                    .push_layer_collection_builder(snapshot)
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_layer_path_optimization_path_optimization()
                    .call_run(
                        &mut store,
                        layer_index as i32,
                        &region_handles,
                        own(output),
                        own(collection),
                        own(config_handle),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store, mem_initial_bytes))
            }
            _ => Err(DispatchError {
                module_id: module_id.to_string(),
                stage_id: stage_id.clone(),
                export_name: export_name.to_string(),
                phase: DispatchPhase::UnknownStage,
                reason: format!(
                    "no typed layer export for stage '{stage_id}': {}",
                    slicer_schema::qualified_export_for_stage_id(stage_id).unwrap_or_default()
                ),
            }),
        }?;

        // Handle module-returned error (inner Result).
        //
        // WIT contract (`common.wit` `module-error.fatal` doc + `slicer-sdk`
        // `error.rs`): fatal=false means "host logs and continues" — a
        // degraded-success signal, not a layer abort. The degraded module
        // output (walls preserved, best-effort rotation skipped) has already
        // landed in the output builder, so continuing reclaims the
        // guaranteed-emit contract that `run_wall_postprocess`'s code-6
        // degraded fallback relies on (pinned by
        // `modules/core-modules/seam-placer/tests/seam_degraded_fallback_tdd.rs`).
        // Only a fatal=true error escalates to `DispatchError` (and through
        // the runner to `LayerStageError::FatalModule`), recording the module
        // error as the preparation failure on the way out.
        if let Err(module_err) = &call_result {
            if module_err.fatal {
                *preparation_failure =
                    Some(Arc::new(crate::preparation::PreparationFailure::Module(
                        slicer_sdk::error::ModuleError {
                            code: module_err.code,
                            message: module_err.message.clone(),
                            fatal: module_err.fatal,
                        },
                    )));
                return Err(DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::TypedExportCall,
                    reason: format!(
                        "module error (code={}, fatal={}): {}",
                        module_err.code, module_err.fatal, module_err.message
                    ),
                });
            }
            warn_non_fatal_wire_module_error(
                module_id,
                stage_id,
                Some(export_name),
                module_err.code,
                &module_err.message,
            );
        }

        let mem_peak_bytes = store.data().mem_tracker.peak_bytes;
        LAST_WASM_MEM_SAMPLE.with(|c| c.set((mem_initial_bytes, mem_peak_bytes)));

        stash_batch_calls(store.data_mut());
        stash_profile(store.store);

        Ok(store.into_data())
    }

    // ── Typed prepass-world dispatch ──────────────────────────────────

    /// Dispatch a prepass-stage call through the typed prepass-module boundary.
    ///
    /// Called by `PrepassStageRunner::run_stage` with fields pre-projected from
    /// `PrepassStageInput<'_>` and `CompiledModuleLive<'_>` (P83 Step 4b).
    fn dispatch_prepass_call(
        &self,
        stage_id: &StageId,
        module_id: &str,
        wasm_component: Option<&Arc<crate::instance::WasmComponent>>,
        instance_pool: &Arc<crate::pool::WasmInstancePool>,
        config_view: &slicer_ir::ConfigView,
        mesh_ir: Arc<slicer_ir::MeshIR>,
        layer_plan: Option<Arc<slicer_ir::LayerPlanIR>>,
        slice_ir: Option<Arc<Vec<slicer_ir::SliceIR>>>,
        region_map: Option<Arc<slicer_ir::RegionMapIR>>,
        support_analysis: Option<Arc<slicer_ir::SupportAnalysisIR>>,
        support_geometry: Option<Arc<slicer_ir::SupportGeometryIR>>,
    ) -> Result<host::HostExecutionContext, DispatchError> {
        use slicer_schema::export_for_stage_id;
        let export_name = export_for_stage_id(stage_id).unwrap_or("unknown");

        let _lease = instance_pool.acquire();
        let engine = self.engine.wasmtime_engine();

        let mk_linker_err = |e: wasmtime::Error| DispatchError {
            module_id: module_id.to_string(),
            stage_id: stage_id.clone(),
            export_name: export_name.to_string(),
            phase: DispatchPhase::LinkerSetup,
            reason: e.to_string(),
        };
        let mk_call_err = |e: wasmtime::Error| DispatchError {
            module_id: module_id.to_string(),
            stage_id: stage_id.clone(),
            export_name: export_name.to_string(),
            phase: DispatchPhase::TypedExportCall,
            reason: e.to_string(),
        };
        let mk_ctx_err = |e: wasmtime::Error| DispatchError {
            module_id: module_id.to_string(),
            stage_id: stage_id.clone(),
            export_name: export_name.to_string(),
            phase: DispatchPhase::ContextCreation,
            reason: e.to_string(),
        };
        let mk_inst_err = |e: wasmtime::Error| DispatchError {
            module_id: module_id.to_string(),
            stage_id: stage_id.clone(),
            export_name: export_name.to_string(),
            phase: DispatchPhase::TypedInstantiation,
            reason: format!(
                "{e}; module does not export the interface required by stage {stage_id}: {}",
                slicer_schema::qualified_export_for_stage_id(stage_id).unwrap_or_default(),
            ),
        };

        let (call_result, mut store) = match stage_id.as_str() {
            "PrePass::MeshAnalysis" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let mut linker = wasmtime::component::Linker::<HostExecutionContext>::new(engine);
                add_wasi_to_linker(&mut linker);
                host::prepass_mesh_analysis::PrepassModule::add_to_linker::<
                    _,
                    wasmtime::component::HasSelf<_>,
                >(&mut linker, |ctx| ctx)
                .map_err(mk_linker_err)?;
                let ctx = host::HostExecutionContextBuilder::new(module_id.to_string(), 0.0, 0.0)
                    .mesh_ir(Some(mesh_ir.clone()))
                    .build();
                let mut store = self.new_call_store(ctx);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings = host::prepass_mesh_analysis::PrepassModule::instantiate(
                    &mut store,
                    component.wasmtime_component(),
                    &linker,
                )
                .map_err(mk_inst_err)?;
                let object_ids: Vec<String> =
                    mesh_ir.objects.iter().map(|o| o.id.clone()).collect();
                let output = store
                    .data_mut()
                    .push_mesh_analysis_output()
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_prepass_mesh_analysis_mesh_analysis()
                    .call_run(&mut store, &object_ids, own(output), own(config_handle))
                    .map_err(mk_call_err)?;
                Ok((call_result, store))
            }
            "PrePass::LayerPlanning" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let mut linker = wasmtime::component::Linker::<HostExecutionContext>::new(engine);
                add_wasi_to_linker(&mut linker);
                host::prepass_layer_planning::PrepassModule::add_to_linker::<
                    _,
                    wasmtime::component::HasSelf<_>,
                >(&mut linker, |ctx| ctx)
                .map_err(mk_linker_err)?;
                host::prepass_mesh_analysis::slicer::prepass_mesh_analysis::mesh_analysis_types::add_to_linker::<
                    _,
                    wasmtime::component::HasSelf<_>,
                >(&mut linker, |ctx| ctx)
                .map_err(mk_linker_err)?;
                let ctx = host::HostExecutionContextBuilder::new(module_id.to_string(), 0.0, 0.0)
                    .mesh_ir(Some(mesh_ir.clone()))
                    .build();
                let mut store = self.new_call_store(ctx);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings = host::prepass_layer_planning::PrepassModule::instantiate(
                    &mut store,
                    component.wasmtime_component(),
                    &linker,
                )
                .map_err(mk_inst_err)?;
                let object_ids: Vec<String> =
                    mesh_ir.objects.iter().map(|o| o.id.clone()).collect();
                let object_configs =
                    adapt_layer_planning_object_configs(&self.layer_planning_objects);
                validate_layer_planning_object_configs(&object_ids, &object_configs).map_err(
                    |reason| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason,
                    },
                )?;
                let output = store
                    .data_mut()
                    .push_layer_plan_output()
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_prepass_layer_planning_layer_planning()
                    .call_run(
                        &mut store,
                        &object_ids,
                        &object_configs,
                        own(output),
                        own(config_handle),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store))
            }
            "PrePass::SeamPlanning" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let mut linker = wasmtime::component::Linker::<HostExecutionContext>::new(engine);
                add_wasi_to_linker(&mut linker);
                host::prepass_seam_planning::PrepassModule::add_to_linker::<
                    _,
                    wasmtime::component::HasSelf<_>,
                >(&mut linker, |ctx| ctx)
                .map_err(mk_linker_err)?;
                let ctx = host::HostExecutionContextBuilder::new(module_id.to_string(), 0.0, 0.0)
                    .mesh_ir(Some(mesh_ir.clone()))
                    .build();
                let mut store = self.new_call_store(ctx);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings = host::prepass_seam_planning::PrepassModule::instantiate(
                    &mut store,
                    component.wasmtime_component(),
                    &linker,
                )
                .map_err(mk_inst_err)?;
                let mesh_object_views: Vec<_> = mesh_ir
                    .objects
                    .iter()
                    .map(host::object_mesh_to_wit_mesh_object_view)
                    .collect();
                // `layer-plan-view` is declared once in the shared
                // `slicer:prepass-types` package, so the projector already
                // yields the exact type this world expects — no re-marshal.
                let layer_plan_view = layer_plan
                    .as_deref()
                    .map(host::project_layer_plan_view)
                    .unwrap_or_else(|| host::prepass::LayerPlanView { layers: Vec::new() });
                let region_input = crate::marshal::in_::project_seam_planning_view(
                    slice_ir.as_deref().map_or(&[], Vec::as_slice),
                    layer_plan.as_deref(),
                    region_map.as_deref(),
                    config_view,
                );
                let region_input = store
                    .data_mut()
                    .push_seam_planning_view(region_input)
                    .map_err(mk_ctx_err)?;
                let output = store
                    .data_mut()
                    .push_seam_planning_output()
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_prepass_seam_planning_seam_planning()
                    .call_run(
                        &mut store,
                        &mesh_object_views,
                        &layer_plan_view,
                        own(output),
                        own(config_handle),
                        own(region_input),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store))
            }
            // Both slice-mutator stage ids instantiate the one shared world
            // (packet 60, D6); the guest's macro glue picks its SDK method.
            "PrePass::SliceTransform" | "PrePass::SlicePostProcess" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let mut linker = wasmtime::component::Linker::<HostExecutionContext>::new(engine);
                add_wasi_to_linker(&mut linker);
                host::prepass_slice_postprocess::PrepassModule::add_to_linker::<
                    _,
                    wasmtime::component::HasSelf<_>,
                >(&mut linker, |ctx| ctx)
                .map_err(mk_linker_err)?;
                let ctx = host::HostExecutionContextBuilder::new(module_id.to_string(), 0.0, 0.0)
                    .mesh_ir(Some(mesh_ir.clone()))
                    .build();
                let mut store = self.new_call_store(ctx);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings = host::prepass_slice_postprocess::PrepassModule::instantiate(
                    &mut store,
                    component.wasmtime_component(),
                    &linker,
                )
                .map_err(mk_inst_err)?;
                let mesh_object_views: Vec<_> = mesh_ir
                    .objects
                    .iter()
                    .map(host::object_mesh_to_wit_mesh_object_view)
                    .collect();
                let layer_plan_view = layer_plan
                    .as_deref()
                    .map(host::project_layer_plan_view)
                    .unwrap_or_else(|| host::prepass::LayerPlanView { layers: Vec::new() });
                let regions = crate::marshal::in_::project_slice_postprocess_view(
                    slice_ir.as_deref().map_or(&[], Vec::as_slice),
                    region_map.as_deref(),
                    config_view.declared_keys(),
                );
                let regions = store
                    .data_mut()
                    .push_prepass_slice_postprocess_view(regions)
                    .map_err(mk_ctx_err)?;
                let output = store
                    .data_mut()
                    .push_prepass_slice_postprocess_output()
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_prepass_slice_postprocess_slice_postprocess()
                    .call_run(
                        &mut store,
                        &mesh_object_views,
                        &layer_plan_view,
                        own(output),
                        own(config_handle),
                        own(regions),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store))
            }
            "PrePass::SupportGeometry" => {
                let component = wasm_component.ok_or_else(|| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::MissingComponent,
                    reason: "no compiled WASM component available".to_string(),
                })?;
                let mut linker = wasmtime::component::Linker::<HostExecutionContext>::new(engine);
                add_wasi_to_linker(&mut linker);
                host::prepass_support_geometry::PrepassModule::add_to_linker::<
                    _,
                    wasmtime::component::HasSelf<_>,
                >(&mut linker, |ctx| ctx)
                .map_err(mk_linker_err)?;
                let ctx = host::HostExecutionContextBuilder::new(module_id.to_string(), 0.0, 0.0)
                    .mesh_ir(Some(mesh_ir.clone()))
                    .exact_z_query(Some(Arc::new(
                        crate::exact_z_query::ExactZQueryService::new(mesh_ir.clone()),
                    )))
                    .build();
                let mut store = self.new_call_store(ctx);
                let config_handle = store
                    .data_mut()
                    .push_config_view(host::config_view_to_data(config_view))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    })?;
                let bindings = host::prepass_support_geometry::PrepassModule::instantiate(
                    &mut store,
                    component.wasmtime_component(),
                    &linker,
                )
                .map_err(mk_inst_err)?;
                let mesh_object_views: Vec<_> = mesh_ir
                    .objects
                    .iter()
                    .map(host::object_mesh_to_wit_mesh_object_view)
                    .collect();
                let layer_plan_view = layer_plan
                    .as_deref()
                    .map(|lp| host::project_layer_plan_view(lp))
                    .unwrap_or_else(|| host::prepass::LayerPlanView { layers: Vec::new() });
                let region_segmentation_view = region_map
                    .as_deref()
                    .map(|rm| {
                        host::project_region_segmentation_view(
                            rm,
                            slice_ir.as_deref().map_or(&[], Vec::as_slice),
                        )
                    })
                    .unwrap_or_else(|| host::prepass::RegionSegmentationView {
                        entries: Vec::new(),
                        region_support_configs: Vec::new(),
                    });
                let support_geometry_view = support_geometry
                    .as_deref()
                    .map(|sg| host::project_support_geometry_view(sg))
                    .unwrap_or_else(|| host::prepass::SupportGeometryView {
                        entries: Vec::new(),
                    });
                let support_analysis_view = support_analysis
                    .as_deref()
                    .map(crate::marshal::in_::project_support_analysis_view)
                    .unwrap_or_else(|| host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportAnalysisView {
                        candidates: Vec::new(), model_occupancy: Vec::new(),
                        print_plane_occupancy: Vec::new(),
                        termination_surfaces: Vec::new(),
                        shared_settings: Vec::new(), baseline_feasible_envelope: Vec::new(), family_assignments: Vec::new(),
                        support_territory: Vec::new(),
                    });
                let output = store
                    .data_mut()
                    .push_support_geometry_output()
                    .map_err(mk_ctx_err)?;
                let call_result = bindings
                    .slicer_prepass_support_geometry_support_geometry()
                    .call_run(
                        &mut store,
                        &mesh_object_views,
                        &layer_plan_view,
                        &region_segmentation_view,
                        &support_analysis_view,
                        &support_geometry_view,
                        own(output),
                        own(config_handle),
                    )
                    .map_err(mk_call_err)?;
                Ok((call_result, store))
            }
            _ => Err(DispatchError {
                module_id: module_id.to_string(),
                stage_id: stage_id.clone(),
                export_name: export_name.to_string(),
                phase: DispatchPhase::UnknownStage,
                reason: format!("no typed prepass export for stage '{stage_id}'"),
            }),
        }?;

        if let Err(module_err) = &call_result {
            if module_err.fatal {
                return Err(DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::TypedExportCall,
                    reason: format!(
                        "module error (code={}, fatal={}): {}",
                        module_err.code, module_err.fatal, module_err.message
                    ),
                });
            }
            warn_non_fatal_wire_module_error(
                module_id,
                stage_id,
                None,
                module_err.code,
                &module_err.message,
            );
        }

        // Drain diagnostics from the context into the thread-local stash
        // before the store (and its HostExecutionContext) is consumed.
        let diags: Vec<slicer_ir::Diagnostic> = std::mem::take(store.data_mut().diagnostics_mut());
        LAST_PREPASS_DIAGNOSTICS.with(|c| c.borrow_mut().extend(diags));

        stash_batch_calls(store.data_mut());
        stash_profile(&mut store);

        Ok(store.into_data())
    }

    // ── Typed finalization-world dispatch ──────────────────────────────

    /// Dispatch a finalization-stage call through the typed finalization-module boundary.
    ///
    /// Called by `FinalizationStageRunner::run_stage` with fields pre-projected from
    /// `FinalizationStageInput<'_>` and `CompiledModuleLive<'_>` (P83 Step 4b).
    fn dispatch_finalization_call(
        &self,
        stage_id: &StageId,
        module_id: &str,
        wasm_component: Option<&Arc<crate::instance::WasmComponent>>,
        instance_pool: &Arc<crate::pool::WasmInstancePool>,
        config_view: &slicer_ir::ConfigView,
        mesh_ir: Arc<slicer_ir::MeshIR>,
        region_map: Option<Arc<slicer_ir::RegionMapIR>>,
        layers: &mut [slicer_ir::LayerCollectionIR],
        ir_writes: &[String],
    ) -> Result<Vec<host::FinalizationBuilderPush>, DispatchError> {
        use slicer_schema::export_for_stage_id;
        let export_name = export_for_stage_id(stage_id).unwrap_or("unknown");
        let component = wasm_component.ok_or_else(|| DispatchError {
            module_id: module_id.to_string(),
            stage_id: stage_id.clone(),
            export_name: export_name.to_string(),
            phase: DispatchPhase::MissingComponent,
            reason: "no compiled WASM component available".to_string(),
        })?;

        let _lease = instance_pool.acquire();
        let engine = self.engine.wasmtime_engine();

        // Temporarily move each layer's `ordered_entities` into a shared `Arc`
        // so the store holds zero deep copies during dispatch. The inner
        // closure owns `store` and drops it before `Arc::try_unwrap` restores
        // the original `Vec`s in place without cloning (on both Ok and Err).
        let mut taken_entities: Vec<Arc<Vec<slicer_ir::PrintEntity>>> =
            Vec::with_capacity(layers.len());
        let call_res = (|| -> Result<Vec<host::FinalizationBuilderPush>, DispatchError> {
            let mut linker = wasmtime::component::Linker::<HostExecutionContext>::new(engine);
            add_wasi_to_linker(&mut linker);
            host::LayerFinalizationModule::add_to_linker::<_, wasmtime::component::HasSelf<_>>(
                &mut linker,
                |ctx| ctx,
            )
            .map_err(|e| DispatchError {
                module_id: module_id.to_string(),
                stage_id: stage_id.clone(),
                export_name: export_name.to_string(),
                phase: DispatchPhase::LinkerSetup,
                reason: e.to_string(),
            })?;

            let ctx = HostExecutionContextBuilder::new(module_id.to_string(), 0.0, 0.0)
                .mesh_ir(Some(mesh_ir))
                .region_map(region_map)
                .declared_config_keys(config_view.declared_keys().to_vec())
                .build()
                .with_finalization_ir_writes(ir_writes);
            let mut store = self.new_call_store(ctx);

            let config_handle = store
                .data_mut()
                .push_config_view(host::config_view_to_data(config_view))
                .map_err(|e| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::ContextCreation,
                    reason: format!("failed to push config resource: {e}"),
                })?;

            let output_handle = store
                .data_mut()
                .push_finalization_output_builder()
                .map_err(|e| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::ContextCreation,
                    reason: format!("failed to push finalization output resource: {e}"),
                })?;

            let mut layer_handles = Vec::with_capacity(layers.len());
            for layer in layers.iter_mut() {
                let shared = Arc::new(std::mem::take(&mut layer.ordered_entities));
                let h = store
                    .data_mut()
                    .push_finalization_layer_view_shared(layer, Arc::clone(&shared))
                    .map_err(|e| DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push layer-collection-view resource: {e}"),
                    })?;
                taken_entities.push(shared);
                layer_handles.push(own(h));
            }

            let bindings = host::LayerFinalizationModule::instantiate(
                &mut store,
                component.wasmtime_component(),
                &linker,
            )
            .map_err(|e| DispatchError {
                module_id: module_id.to_string(),
                stage_id: stage_id.clone(),
                export_name: export_name.to_string(),
                phase: DispatchPhase::TypedInstantiation,
                reason: format!(
                    "{e}; module does not export the interface required by stage {stage_id}: {}",
                    slicer_schema::qualified_export_for_stage_id(stage_id).unwrap_or_default(),
                ),
            })?;

            let call_result = bindings
                .slicer_finalization_layer_finalization_layer_finalization()
                .call_run(
                    &mut store,
                    &layer_handles,
                    own(output_handle),
                    own(config_handle),
                )
                .map_err(|e| DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::TypedExportCall,
                    reason: e.to_string(),
                })?;

            if let Some(reason) = store.data().finalization_write_denial.clone() {
                return Err(DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::TypedExportCall,
                    reason,
                });
            }
            // WIT contract (`common.wit` `module-error.fatal` doc +
            // `slicer-sdk` `error.rs`): `fatal = false` means "host logs and
            // continues" — a degraded-success signal, not a finalization
            // abort. Continue with no module-injected output (the output
            // builder is drained below). Only a fatal=true error escalates
            // to `DispatchError` and through the runner to
            // `FinalizationError::FatalModule`.
            if let Err(module_err) = call_result {
                if module_err.fatal {
                    return Err(DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::TypedExportCall,
                        reason: format!(
                            "module error (code={}, fatal={}): {}",
                            module_err.code, module_err.fatal, module_err.message
                        ),
                    });
                }
                warn_non_fatal_wire_module_error(
                    module_id,
                    stage_id,
                    Some(export_name),
                    module_err.code,
                    &module_err.message,
                );
            }

            // Forward module log messages to the host log facade before the
            // store (and its HostExecutionContext) is consumed.
            forward_module_logs(module_id, &store.data().log_messages);

            stash_profile(&mut store);

            Ok(store.data_mut().drain_finalization_output_builder())
        })();

        for (layer, shared) in layers.iter_mut().zip(taken_entities) {
            layer.ordered_entities = Arc::try_unwrap(shared).unwrap_or_else(|arc| (*arc).clone());
        }

        call_res
    }

    // ── Typed postpass-world dispatch ──────────────────────────────────

    /// Dispatch a postpass gcode-postprocess call through the typed postpass-module boundary.
    ///
    /// Called by `PostpassStageRunner::run_gcode_postprocess` with fields pre-projected from
    /// `PostpassStageInput<'_>` and `CompiledModuleLive<'_>` (P83 Step 4b).
    fn dispatch_postpass_gcode_call(
        &self,
        stage_id: &StageId,
        module_id: &str,
        wasm_component: Option<&Arc<crate::instance::WasmComponent>>,
        instance_pool: &Arc<crate::pool::WasmInstancePool>,
        config_view: &slicer_ir::ConfigView,
        mesh_ir: Arc<slicer_ir::MeshIR>,
        commands: &[GCodeCommand],
    ) -> (
        Result<Option<Vec<GCodeCommand>>, DispatchError>,
        Vec<String>,
    ) {
        let export_name = "run-gcode-postprocess";
        let component = match wasm_component {
            Some(c) => c,
            None => {
                return (
                    Err(DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::MissingComponent,
                        reason: "no compiled WASM component available".to_string(),
                    }),
                    Vec::new(),
                )
            }
        };

        let _lease = instance_pool.acquire();
        let engine = self.engine.wasmtime_engine();

        let mut linker = wasmtime::component::Linker::<HostExecutionContext>::new(engine);
        add_wasi_to_linker(&mut linker);
        if let Err(e) = host::GcodePostprocessModule::add_to_linker::<
            _,
            wasmtime::component::HasSelf<_>,
        >(&mut linker, |ctx| ctx)
        {
            return (
                Err(DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::LinkerSetup,
                    reason: e.to_string(),
                }),
                Vec::new(),
            );
        }

        let ctx = HostExecutionContextBuilder::new(module_id.to_string(), 0.0, 0.0)
            .mesh_ir(Some(mesh_ir))
            .build();
        let mut store = self.new_call_store(ctx);

        let config_handle = match store
            .data_mut()
            .push_config_view(host::config_view_to_data(config_view))
        {
            Ok(h) => h,
            Err(e) => {
                return (
                    Err(DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    }),
                    Vec::new(),
                )
            }
        };
        let output_handle = match store.data_mut().push_postpass_gcode_output_builder() {
            Ok(h) => h,
            Err(e) => {
                return (
                    Err(DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push gcode output resource: {e}"),
                    }),
                    Vec::new(),
                )
            }
        };

        let bindings = match host::GcodePostprocessModule::instantiate(
            &mut store,
            component.wasmtime_component(),
            &linker,
        ) {
            Ok(b) => b,
            Err(e) => {
                return (
                    Err(DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::TypedInstantiation,
                        reason: format!(
                            "{e}; module does not export the interface required by stage {stage_id}: {}",
                            slicer_schema::qualified_export_for_stage_id(stage_id).unwrap_or_default(),
                        ),
                    }),
                    Vec::new(),
                )
            }
        };

        let postpass_commands: Vec<_> = commands
            .iter()
            .map(convert_gcode_command_to_postpass_wit)
            .collect();

        let call_result = bindings
            .slicer_postpass_gcode_postprocess_gcode_postprocess()
            .call_run(
                &mut store,
                &postpass_commands,
                own(output_handle),
                own(config_handle),
            );
        let runtime_reads = store.data().runtime_reads.clone();
        self.stash_postpass_batch_calls(store.data_mut());
        self.stash_postpass_profile(&mut store);
        // Forward module log messages to the host log facade before the
        // store (and its HostExecutionContext) is consumed.
        forward_module_logs(module_id, &store.data().log_messages);

        match call_result {
            Ok(Ok(())) => {
                let output = match crate::marshal::collect_postpass_output(
                    &store.data().gcode_output.commands,
                ) {
                    Ok(output) => output,
                    Err(reason) => {
                        return (
                            Err(DispatchError {
                                module_id: module_id.to_string(),
                                stage_id: stage_id.clone(),
                                export_name: export_name.to_string(),
                                phase: DispatchPhase::OutputCommit,
                                reason,
                            }),
                            runtime_reads,
                        );
                    }
                };
                (Ok(output), runtime_reads)
            }
            // WIT `module-error.fatal` contract: `fatal = false` means the
            // host logs and continues with no module-injected output, so the
            // caller leaves the incoming command stream untouched. Only a
            // fatal=true error escalates to `DispatchError`.
            Ok(Err(module_err)) if !module_err.fatal => {
                warn_non_fatal_wire_module_error(
                    module_id,
                    stage_id,
                    Some(export_name),
                    module_err.code,
                    &module_err.message,
                );
                (Ok(None), runtime_reads)
            }
            Ok(Err(module_err)) => (
                Err(DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::TypedExportCall,
                    reason: format!(
                        "module error (code={}, fatal={}): {}",
                        module_err.code, module_err.fatal, module_err.message
                    ),
                }),
                runtime_reads,
            ),
            Err(e) => (
                Err(DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::TypedExportCall,
                    reason: e.to_string(),
                }),
                runtime_reads,
            ),
        }
    }

    /// Dispatch a postpass text-postprocess call through the typed postpass-module boundary.
    ///
    /// Called by `PostpassStageRunner::run_text_postprocess` with fields pre-projected from
    /// `PostpassStageInput<'_>` and `CompiledModuleLive<'_>` (P83 Step 4b).
    fn dispatch_postpass_text_call(
        &self,
        stage_id: &StageId,
        module_id: &str,
        wasm_component: Option<&Arc<crate::instance::WasmComponent>>,
        instance_pool: &Arc<crate::pool::WasmInstancePool>,
        config_view: &slicer_ir::ConfigView,
        mesh_ir: Arc<slicer_ir::MeshIR>,
        text: &str,
    ) -> (Result<String, DispatchError>, Vec<String>) {
        let export_name = "run-text-postprocess";
        let component = match wasm_component {
            Some(c) => c,
            None => {
                return (
                    Err(DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::MissingComponent,
                        reason: "no compiled WASM component available".to_string(),
                    }),
                    Vec::new(),
                )
            }
        };

        let _lease = instance_pool.acquire();
        let engine = self.engine.wasmtime_engine();

        let mut linker = wasmtime::component::Linker::<HostExecutionContext>::new(engine);
        add_wasi_to_linker(&mut linker);
        if let Err(e) = host::TextPostprocessModule::add_to_linker::<
            _,
            wasmtime::component::HasSelf<_>,
        >(&mut linker, |ctx| ctx)
        {
            return (
                Err(DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::LinkerSetup,
                    reason: e.to_string(),
                }),
                Vec::new(),
            );
        }
        if let Err(e) = host::postpass_gcode::slicer::postpass_gcode_postprocess::gcode_postprocess_types::add_to_linker::<
            _,
            wasmtime::component::HasSelf<_>,
        >(&mut linker, |ctx| ctx)
        {
            return (
                Err(DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::LinkerSetup,
                    reason: e.to_string(),
                }),
                Vec::new(),
            );
        }

        let ctx = HostExecutionContextBuilder::new(module_id.to_string(), 0.0, 0.0)
            .mesh_ir(Some(mesh_ir))
            .build();
        let mut store = self.new_call_store(ctx);

        let config_handle = match store
            .data_mut()
            .push_config_view(host::config_view_to_data(config_view))
        {
            Ok(h) => h,
            Err(e) => {
                return (
                    Err(DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::ContextCreation,
                        reason: format!("failed to push config resource: {e}"),
                    }),
                    Vec::new(),
                )
            }
        };

        let bindings = match host::TextPostprocessModule::instantiate(
            &mut store,
            component.wasmtime_component(),
            &linker,
        ) {
            Ok(b) => b,
            Err(e) => {
                return (
                    Err(DispatchError {
                        module_id: module_id.to_string(),
                        stage_id: stage_id.clone(),
                        export_name: export_name.to_string(),
                        phase: DispatchPhase::TypedInstantiation,
                        reason: format!(
                            "{e}; module does not export the interface required by stage {stage_id}: {}",
                            slicer_schema::qualified_export_for_stage_id(stage_id).unwrap_or_default(),
                        ),
                    }),
                    Vec::new(),
                )
            }
        };

        let call_result = bindings
            .slicer_postpass_text_postprocess_text_postprocess()
            .call_run(&mut store, text, own(config_handle));
        let runtime_reads = store.data().runtime_reads.clone();
        self.stash_postpass_batch_calls(store.data_mut());
        self.stash_postpass_profile(&mut store);
        // Forward module log messages to the host log facade before the
        // store (and its HostExecutionContext) is consumed.
        forward_module_logs(module_id, &store.data().log_messages);

        match call_result {
            Ok(Ok(result_text)) => (Ok(result_text), runtime_reads),
            // WIT `module-error.fatal` contract: `fatal = false` means the
            // host logs and continues. A text-postprocess module that injected
            // nothing leaves the incoming text unchanged, so passing it back
            // is the "no injected output" continuation. Only a fatal=true
            // error escalates to `DispatchError`.
            Ok(Err(module_err)) if !module_err.fatal => {
                warn_non_fatal_wire_module_error(
                    module_id,
                    stage_id,
                    Some(export_name),
                    module_err.code,
                    &module_err.message,
                );
                (Ok(text.to_string()), runtime_reads)
            }
            Ok(Err(module_err)) => (
                Err(DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::TypedExportCall,
                    reason: format!(
                        "module error (code={}, fatal={}): {}",
                        module_err.code, module_err.fatal, module_err.message
                    ),
                }),
                runtime_reads,
            ),
            Err(e) => (
                Err(DispatchError {
                    module_id: module_id.to_string(),
                    stage_id: stage_id.clone(),
                    export_name: export_name.to_string(),
                    phase: DispatchPhase::TypedExportCall,
                    reason: e.to_string(),
                }),
                runtime_reads,
            ),
        }
    }
}

/// Build `PaintRegionLayerData` from an optional paint source.
/// Paint annotations now live in SliceIR segment_annotations (AC-16);
/// this always returns empty-but-valid data.
fn build_paint_layer_data(
    _paint_ir: Option<&()>,
    layer_index: u32,
    is_raft: bool,
) -> PaintRegionLayerData {
    build_paint_layer_data_with_plan(_paint_ir, layer_index, None, is_raft).0
}

/// Variant of [`build_paint_layer_data`] that also indexes a committed
/// `SupportPlanIR` for this layer. Returns the paint view plus the specialist
/// support-query view relocated out of `paint-region-layer-view` (packet
/// layer-module-preparation_01, W7a): `(paint, support-query)`. The maps in the
/// query view are keyed by the FULL origin `(object_id, region_id,
/// variant_chain)` with the chain taken from the IR entries' own
/// `variant_chain` fields — never guessed or derived. Infill specialist queries
/// use the delivered source identity verbatim, so no config-address alias is
/// needed.
fn build_paint_layer_data_with_plan(
    _paint_ir: Option<&()>,
    layer_index: u32,
    support_plan_ir: Option<&slicer_ir::SupportPlanIR>,
    is_raft: bool,
) -> (PaintRegionLayerData, host::SupportQueryViewData) {
    let mut data = PaintRegionLayerData {
        layer_index,
        ..Default::default()
    };
    // Raft-ness is carried explicitly by `GlobalLayer.is_raft`, never inferred
    // from the index. The raft plan is print-wide configuration, so unlike
    // `support_plan_entries` below it takes NO `anchor_layer_index` filter.
    data.is_raft = is_raft;
    let mut support_data = host::SupportQueryViewData {
        raft_plan: support_plan_ir.and_then(|plan| plan.raft_plan.clone()),
        ..Default::default()
    };
    if let Some(plan) = support_plan_ir {
        for entry in &plan.entries {
            if entry.anchor_layer_index != layer_index {
                continue;
            }
            let key = (
                entry.object_id.clone(),
                entry.region_id.to_string(),
                entry.variant_chain.clone(),
            );
            support_data
                .support_plan_entries
                .entry(key)
                .or_default()
                .push(entry.clone());
        }
        for entries in support_data.support_plan_entries.values_mut() {
            entries.sort_by_key(|entry| (entry.anchor_z, entry.global_layer_index));
        }
    }
    (data, support_data)
}

/// Push `SliceRegionData` resources into the store from the shared call-local
/// assembly. Selected source membership, current geometry, prepared
/// annotations, config and held claims all come from the one assembly built
/// before the native/WASM split. Ordinary delivery preserves source identity.
fn push_slice_regions<T: LayerCallState>(
    store: &mut LayerCallStore<'_, T>,
    transport: &crate::marshal::transport::LayerTransport<'_>,
    current_slice: Option<&slicer_ir::SliceIR>,
    layer_z: f32,
    surface_classification: Option<&slicer_ir::SurfaceClassificationIR>,
    layer: &GlobalLayer,
    perimeter_sources: bool,
) -> Result<Vec<Resource<host::SliceRegionData>>, wasmtime::Error> {
    let current_slice = current_slice.filter(|slice| slice.global_layer_index == layer.index);
    let views: &[crate::marshal::transport::CurrentModelView<'_>] = if perimeter_sources {
        &transport.perimeter_sources
    } else {
        &transport.models
    };
    let mut handles = Vec::with_capacity(views.len());
    for (index, view) in views.iter().enumerate() {
        let region = &view.region;
        // Modifier footprints are host-internal bookkeeping, not printable
        // geometry — see `slicer_ir::MODIFIER_FOOTPRINT_REGION_ID`. Handing one
        // to a module makes it a region like any other: a perimeter generator
        // walls it, and since the footprint is the *unclipped* modifier volume,
        // the resulting loops are printed wherever the modifier sticks out of
        // the object. That is what `resources/cube_cilindrical_modifier.3mf`
        // did — the cylinder was extruded at full diameter, half of it outside
        // the cube.
        if region.region_id == slicer_ir::MODIFIER_FOOTPRINT_REGION_ID {
            continue;
        }
        observe_prepared_region(RegionCaptureRecord {
            layer_index: layer.index as usize,
            region_ordinal: index,
            contour_count: region.polygons.len(),
            hole_count: region
                .polygons
                .iter()
                .map(|polygon| polygon.holes.len())
                .sum(),
            bridge_count: region.bridge_areas.len(),
        });
        let source_origin = crate::marshal::OriginId {
            object_id: view.key.object_id.clone(),
            region_id: view.key.region_id,
            variant_chain: view.key.variant_chain.clone(),
        };
        let mut data = host::sliced_region_to_data_with_prepared(
            region,
            layer_z,
            view.target.held_claims.clone(),
            surface_classification,
            layer.index,
            Some(&view.prepared),
        );
        data.region_id = region.region_id.to_string();
        let handle = store.data_mut().push_slice_region(data)?;
        store
            .data_mut()
            .indexed_region_origins
            .insert(handle.rep(), source_origin);
        handles.push(handle);
    }
    for target in &transport.non_model_targets {
        if let crate::selection::LayerTargetSource::SupportCarrier {
            object_id,
            region_id,
            variant_chain,
            ..
        } = &target.source
        {
            let carrier = slicer_ir::SlicedRegion {
                object_id: object_id.clone(),
                region_id: *region_id,
                variant_chain: variant_chain.clone(),
                effective_layer_height: current_slice
                    .and_then(|slice| {
                        slice
                            .regions
                            .iter()
                            .find(|region| region.object_id == *object_id)
                    })
                    .map_or(0.0, |region| region.effective_layer_height),
                ..slicer_ir::SlicedRegion::default()
            };
            let data = host::sliced_region_to_data(
                &carrier,
                layer_z,
                target.held_claims.clone(),
                surface_classification,
                layer.index,
            );
            let handle = store.data_mut().push_slice_region(data)?;
            store.data_mut().indexed_region_origins.insert(
                handle.rep(),
                crate::marshal::OriginId {
                    object_id: object_id.clone(),
                    region_id: *region_id,
                    variant_chain: variant_chain.clone(),
                },
            );
            handles.push(handle);
        }
    }
    Ok(handles)
}

/// Support carrier regions (SchemaBridgeMap ticket 19).
///
/// Support is planned in the free air under an overhang, so a family may hold
/// bodies on a layer where its region has NO cross-section at all — a
/// modifier-minted sub-region below the overhang it modifies, or a floating
/// part above nothing. Both Tier-2 gates (`module_receives_slice_region` in
/// this file, and the per-layer scheduler in
/// `crates/slicer-runtime/src/layer_executor.rs`) key on
/// `layer.active_regions`, which only lists regions with geometry, so the
/// family renderer was never invoked there and the planned column vanished
/// between the plan and the G-code (measured: traditional support planned on
/// layers 0..=123 of `resources/support_test_modifier_normal_in_tree.3mf`,
/// renderer dispatched on 125..=149 only).
///
/// Returns one empty-geometry `SlicedRegion` per `(object, region)` that the
/// support plan claims on `layer_index` for a family the module holds and
/// that the slice does not already carry. The renderer only reads the
/// identity (and `effective_layer_height`, borrowed from a sibling region of
/// the same object when one exists) to look up its plan entries.
pub fn support_carrier_regions(
    module_id: &str,
    module_claims: &[String],
    layer_index: u32,
    support_plan: Option<&slicer_ir::SupportPlanIR>,
    slice: Option<&slicer_ir::SliceIR>,
    region_map: Option<&slicer_ir::RegionMapIR>,
) -> Vec<slicer_ir::SlicedRegion> {
    crate::selection::support_carrier_regions(
        module_id,
        module_claims,
        layer_index,
        support_plan,
        slice,
        region_map,
    )
}

pub(crate) fn module_receives_slice_region(
    module_id: &str,
    module_claims: &[String],
    layer: &GlobalLayer,
    region: &slicer_ir::SlicedRegion,
) -> bool {
    if !module_claims.iter().any(|claim| {
        claim.starts_with("support-family:")
            || claim == "claim:support-base-fill"
            || claim == "claim:support-interface-fill"
    }) {
        return true;
    }
    layer.active_regions.iter().any(|active| {
        active.object_id == region.object_id
            && active.region_id == region.region_id
            && module_matches_active_region(module_id, module_claims, active)
    })
}

/// Resolve the seam-plan entry belonging to one perimeter region.
///
/// Keeping the full region identity in this lookup prevents a painted variant
/// from receiving the seam selected for its unpainted sibling.
pub fn resolve_seam_for_perimeter_region(
    region: &slicer_ir::PerimeterRegion,
    seam_plan: &slicer_ir::SeamPlanIR,
    layer_index: u32,
) -> Option<slicer_ir::SeamPosition> {
    // Exact `(layer, object, region_id, variant_chain)` lookup only. Seam
    // planning runs in the LATE prepass phase, AFTER the PaintSegmentation
    // host builtin has committed the paint-split SliceIR; its entries are
    // therefore keyed on the region identity actually present in `SliceIR`
    // (including the paint variant chain), so a painted variant has its own
    // entry or none. Falling back to the chain-less base entry here would
    // hand a painted variant the seam chosen for its unpainted sibling.
    seam_plan
        .entries
        .iter()
        .find(|entry| {
            entry.region_key.global_layer_index == layer_index
                && entry.region_key.object_id == region.object_id
                && entry.region_key.region_id == region.region_id
                && entry.region_key.variant_chain == region.variant_chain
        })
        .map(|entry| entry.chosen_candidate.clone())
}

/// Push `PerimeterRegionData` resources into the store from the shared
/// call-local assembly: one view per selected perimeter authority, using the
/// current committed region when present and an explicit empty view (indexed
/// config, empty geometry) otherwise. Never a build-time snapshot.
fn push_perimeter_regions<T: LayerCallState>(
    store: &mut LayerCallStore<'_, T>,
    transport: &crate::marshal::transport::LayerTransport<'_>,
    seam_plan_ir: Option<&slicer_ir::SeamPlanIR>,
    layer_index: u32,
) -> Result<Vec<Resource<host::PerimeterRegionData>>, wasmtime::Error> {
    let mut handles = Vec::with_capacity(transport.perimeters.len());
    for view in &transport.perimeters {
        let data = match view.region {
            Some(region) => {
                let mut data = host::perimeter_region_to_data(region);
                if let Some(seam_ir) = seam_plan_ir {
                    if let Some(seam) =
                        resolve_seam_for_perimeter_region(region, seam_ir, layer_index)
                    {
                        data.resolved_seam = Some((
                            host::Point3 {
                                x: seam.point.x,
                                y: seam.point.y,
                                z: seam.point.z,
                            },
                            seam.wall_index,
                        ));
                    }
                }
                data
            }
            None => host::perimeter_region_to_data(&slicer_ir::PerimeterRegion {
                object_id: view.origin.object_id.clone(),
                region_id: view.origin.region_id,
                variant_chain: view.origin.variant_chain.clone(),
                ..slicer_ir::PerimeterRegion::default()
            }),
        };
        let handle = store.data_mut().push_perimeter_region(data)?;
        store
            .data_mut()
            .indexed_region_origins
            .insert(handle.rep(), view.origin.clone());
        handles.push(handle);
    }
    Ok(handles)
}

// ── Layer::InfillPostProcess region enrichment (ADR-0028 §Amendment) ──────

/// Build a `(object_id, region_id) → PerimeterRegion` index for a layer's
/// `PerimeterIR`. Shared with `slicer-runtime::region_partition`, which uses
/// the same index to detect virtual paint-variant regions (a slice region with
/// no `PerimeterIR` entry of its own shares its base region's wall geometry —
/// packets 92–95, ADR-0028 §Amendment 2026-07-01).
pub fn perimeter_region_index(
    perimeter: &slicer_ir::PerimeterIR,
) -> HashMap<(&slicer_ir::ObjectId, slicer_ir::RegionId), &slicer_ir::PerimeterRegion> {
    perimeter
        .regions
        .iter()
        .map(|r| ((&r.object_id, r.region_id), r))
        .collect()
}

/// Modifier sub-region id inversion (packet 132): ids carry the dedicated
/// namespace bit over a `base * MODIFIER_VARIANT_REGION_ID_STRIDE + hash`
/// payload with `hash != 0` (see `slicer_ir::modifier_sub_region_id`). The same
/// `slicer-ir` predicate and stride serve the region-map kernel
/// (`slicer-core::algos::region_mapping`) and the Tier-2 mint
/// (`slicer-runtime::region_partition`) — one source so every namespace
/// judgement in the pipeline agrees.
pub(crate) fn is_modifier_namespace_id(id: u64) -> bool {
    ir_is_modifier_namespace_id(id)
}

/// ADR-0028 §Amendment wall-source predicate.
///
/// Returns `Some(base_region_id)` iff `region` borrows another region's walls:
///   * a paint-variant region (non-empty `variant_chain`) WITHOUT its own
///     `PerimeterIR` entry — inverts `paint_segmentation::paint_variant_region_id`
///     (`base * STRIDE + hash`) via `slicer_ir::paint_variant_base_region_id`; or
///   * a modifier sub-region (packet 132): id in the modifier namespace with an
///     empty `variant_chain` and no own `PerimeterIR` entry — masks the namespace
///     bit and inverts the payload to the base id.
///
/// Returns `None` when the region has its own `PerimeterIR` entry (it owns its
/// walls) or is a base region.
pub fn wall_source_region_id(
    has_own_perimeter_entry: bool,
    region: &slicer_ir::SlicedRegion,
) -> Option<slicer_ir::RegionId> {
    if has_own_perimeter_entry {
        return None;
    }
    // Modifier sub-region (packet 132): the namespace id encodes its parent,
    // whether that parent is BASE or a painted variant.
    if is_modifier_namespace_id(region.region_id) {
        return slicer_ir::modifier_base_region_id(region.region_id);
    }
    // Paint-variant arm (ADR-0028 §Amendment): non-empty variant_chain, no own
    // perimeter entry → shares the base region's walls. A namespace-marked id
    // is not invertible through the paint path; the modifier arm above already
    // returned for those, so a `None` here is defensive.
    if region.variant_chain.is_empty() {
        return None;
    }
    slicer_ir::paint_variant_base_region_id(region.region_id)
}

/// ADR-0028 §Amendment tool-index precedence — pinned HERE, in one function:
///
/// (a) the region's `variant_chain` carries a `("material", ToolIndex(n))`
///     entry → `n` (extraction idiom mirrors slicer-core
///     `region_mapping.rs` `chain_tool_index`); else
/// (b) the interned `RegionMapIR` config for this region key carries an
///     `extensions["extruder"]` non-negative integer → that value (exact
///     variant key first, then the base key with an empty chain); else
/// (c) `0` (default tool).
pub fn resolve_region_tool_index(
    variant_chain: &[(String, slicer_ir::PaintValue)],
    region_map: Option<&slicer_ir::RegionMapIR>,
    layer_index: u32,
    object_id: &slicer_ir::ObjectId,
    region_id: slicer_ir::RegionId,
) -> u32 {
    // (a) painted material tool.
    for (sem_name, value) in variant_chain {
        if sem_name == "material" {
            if let slicer_ir::PaintValue::ToolIndex(n) = value {
                return *n;
            }
        }
    }
    // (b) modifier-volume config delta: RegionMapIR extensions["extruder"].
    if let Some(rm) = region_map {
        let region_id = crate::selection::map_space_region_id(region_id, variant_chain);
        let mk_key = |chain: Vec<(String, slicer_ir::PaintValue)>| slicer_ir::RegionKey {
            global_layer_index: layer_index,
            object_id: object_id.clone(),
            region_id,
            variant_chain: chain,
        };
        for key in [mk_key(variant_chain.to_vec()), mk_key(Vec::new())] {
            if rm.entries.contains_key(&key) {
                if let Some(slicer_ir::ConfigValue::Int(n)) =
                    rm.config_for(&key).extensions.get("extruder")
                {
                    if *n >= 0 {
                        return *n as u32;
                    }
                }
            }
        }
    }
    // (c) default tool.
    0
}

/// Translate current product identity into full-origin indexed key space.
pub(crate) fn indexed_region_origin(
    object_id: &slicer_ir::ObjectId,
    region_id: slicer_ir::RegionId,
    variant_chain: &[(String, slicer_ir::PaintValue)],
) -> crate::marshal::OriginId {
    crate::marshal::OriginId {
        object_id: object_id.clone(),
        region_id: crate::selection::map_space_region_id(region_id, variant_chain),
        variant_chain: variant_chain.to_vec(),
    }
}

/// Match a model target's exact build-time authority, never a sibling chain.
pub(crate) fn selected_model_target<'a>(
    selection: &'a crate::selection::LayerSelection,
    origin: &crate::marshal::OriginId,
) -> Option<&'a crate::selection::SelectedLayerTarget> {
    selection.targets.iter().find(|target| {
        matches!(&target.source, crate::selection::LayerTargetSource::Model { key, .. }
            if key.object_id == origin.object_id
                && key.region_id == origin.region_id
                && key.variant_chain == origin.variant_chain)
    })
}

/// Indexed tool resolution reads build-time host metadata, not module config. Direct legacy
/// builders retain the live-map exact-then-empty-chain resolution above.
pub(crate) fn resolve_region_tool_index_with_selection(
    variant_chain: &[(String, slicer_ir::PaintValue)],
    region_map: Option<&slicer_ir::RegionMapIR>,
    layer_index: u32,
    object_id: &slicer_ir::ObjectId,
    region_id: slicer_ir::RegionId,
    selection: Option<&crate::selection::LayerSelection>,
) -> u32 {
    let Some(selection) = selection else {
        return resolve_region_tool_index(
            variant_chain,
            region_map,
            layer_index,
            object_id,
            region_id,
        );
    };
    for (semantic, value) in variant_chain {
        if let ("material", slicer_ir::PaintValue::ToolIndex(tool)) = (semantic.as_str(), value) {
            return *tool;
        }
    }
    selected_model_target(
        selection,
        &indexed_region_origin(object_id, region_id, variant_chain),
    )
    .and_then(|target| target.resolved_role_tool)
    .unwrap_or(0)
}

/// Push enriched `perimeter-region-view` resources for the
/// `Layer::InfillPostProcess` stage (ADR-0028) from the shared call-local
/// assembly: one view per selected source identity, carrying the four
/// partitioned fill polygons copied verbatim from the current slice region
/// (same source `SliceRegionView` uses — NOT re-derived), the host-resolved
/// tool index, and the authorized wall-source id. Walls/seams come from the
/// region's exact own `PerimeterIR` entry when present; a modifier or painted
/// variant without its own entry borrows only its explicit parent/base donor.
fn push_infill_postprocess_regions<T: LayerCallState>(
    store: &mut LayerCallStore<'_, T>,
    transport: &crate::marshal::transport::LayerTransport<'_>,
    layer_z: f32,
) -> Result<Vec<Resource<host::PerimeterRegionData>>, wasmtime::Error> {
    let mut handles = Vec::with_capacity(transport.models.len());
    for view in &transport.models {
        let region = &view.region;
        let mut data = match view.perimeter {
            Some(perimeter) => host::perimeter_region_to_data(perimeter),
            None => host::PerimeterRegionData {
                object_id: String::new(),
                region_id: String::new(),
                wall_loops: Vec::new(),
                infill_areas: Vec::new(),
                resolved_seam: None,
                seam_candidates: Vec::new(),
                sparse_infill_area: Vec::new(),
                top_solid_fill: Vec::new(),
                bottom_solid_fill: Vec::new(),
                internal_solid_fill: Vec::new(),
                bridge_areas: Vec::new(),
                raft_fill: Vec::new(),
                z: 0.0,
                effective_layer_height: 0.0,
                top_shell_index: None,
                bottom_shell_index: None,
                tool_index: 0,
                wall_source_region_id: None,
                variant_chain: Vec::new(),
            },
        };
        // The view's identity is the slice region's, not the wall donor's.
        data.object_id = region.object_id.clone();
        data.region_id = region.region_id.to_string();
        data.variant_chain = region
            .variant_chain
            .iter()
            .map(|(name, value)| {
                (
                    name.clone(),
                    crate::marshal::leaf::ir_to_wit_paint_value(value),
                )
            })
            .collect();
        data.sparse_infill_area = crate::marshal::ir_to_wit_expolygons(&region.sparse_infill_area);
        data.top_solid_fill = crate::marshal::ir_to_wit_expolygons(&region.top_solid_fill);
        data.bottom_solid_fill = crate::marshal::ir_to_wit_expolygons(&region.bottom_solid_fill);
        data.internal_solid_fill =
            crate::marshal::ir_to_wit_expolygons(&region.internal_solid_fill);
        data.bridge_areas = crate::marshal::ir_to_wit_expolygons(&region.bridge_areas);
        data.raft_fill = crate::marshal::ir_to_wit_expolygons(&region.raft_fill);
        // SliceIR-sourced accessors (packet 63): `z` comes from the current
        // layer (the same value `slice-region-view.z` receives), the other
        // three from the matching `SlicedRegion` — `SlicedRegion` has no `z`.
        data.z = layer_z;
        data.effective_layer_height = region.effective_layer_height;
        data.top_shell_index = region.top_shell_index;
        data.bottom_shell_index = region.bottom_shell_index;
        data.tool_index = region
            .variant_chain
            .iter()
            .find_map(|(semantic, value)| match (semantic.as_str(), value) {
                ("material", slicer_ir::PaintValue::ToolIndex(tool)) => Some(*tool),
                _ => None,
            })
            .or(view.target.resolved_role_tool)
            .unwrap_or(0);
        data.wall_source_region_id = view
            .wall_source
            .as_ref()
            .map(|origin| origin.region_id.to_string());
        let handle = store.data_mut().push_perimeter_region(data)?;
        store.data_mut().indexed_region_origins.insert(
            handle.rep(),
            crate::marshal::OriginId {
                object_id: view.key.object_id.clone(),
                region_id: view.key.region_id,
                variant_chain: view.key.variant_chain.clone(),
            },
        );
        handles.push(handle);
    }
    Ok(handles)
}

// ── Layer-plan harvest ────────────────────────────────────────────────────

/// Adapt SDK layer-planning records to the versioned WIT record field-for-field.
pub fn adapt_layer_planning_object_configs(
    objects: &[LayerPlanningObject],
) -> Vec<host::prepass_layer_planning::exports::slicer::prepass_layer_planning::layer_planning::ObjectLayerConfig>
{
    objects
        .iter()
        .map(|object| {
            let object_id = object.object_id.clone();
            let object_height = object.object_height;
            let layer_height = object.layer_height;
            let first_layer_height = object.first_layer_height;
            let support_raft_layers = object.support_raft_layers;
            let layer_zs = object.layer_zs.clone();
            host::prepass_layer_planning::exports::slicer::prepass_layer_planning::layer_planning::ObjectLayerConfig {
                object_id,
                object_height,
                layer_height,
                first_layer_height,
                support_raft_layers,
                layer_zs,
            }
        })
        .collect()
}

/// Validate the positional object/config contract for layer-planning v2.
///
/// Dispatch calls this before allocating the guest's output resource, so an
/// omitted config or an ID mismatch cannot be followed by accepted output.
pub fn validate_layer_planning_object_configs(
    object_ids: &[String],
    object_configs: &[host::prepass_layer_planning::exports::slicer::prepass_layer_planning::layer_planning::ObjectLayerConfig],
) -> Result<(), String> {
    if object_ids.len() != object_configs.len() {
        return Err(format!(
            "layer-planning object/config count mismatch: {} object IDs, {} object configs",
            object_ids.len(),
            object_configs.len()
        ));
    }

    for (index, (object_id, object_config)) in object_ids.iter().zip(object_configs).enumerate() {
        if object_id != &object_config.object_id {
            return Err(format!(
                "layer-planning object/config ID mismatch at index {index}: expected `{object_id}`, got `{}`",
                object_config.object_id
            ));
        }
    }

    Ok(())
}

/// Convert WIT `LayerProposal` records collected by a `PrePass::LayerPlanning`
/// call into a host-side [`slicer_ir::LayerPlanIR`].
fn harvest_layer_plan_ir(
    _stage_id: &str,
    _module_id: &str,
    ctx: host::HostExecutionContext,
) -> Result<slicer_ir::LayerPlanIR, String> {
    harvest_layer_plan_ir_from(ctx.layer_plan_proposals)
}

// Pure core of harvest_layer_plan_ir moved to marshal/in_.rs (packet 113, Step 7 / ADR-0021).
use crate::marshal::in_::harvest_layer_plan_ir_from;

// ── Seam-plan harvest ──────────────────────────────────────────────────────

/// Convert WIT `SeamPlanEntry` records into a host-side [`slicer_ir::SeamPlanIR`].
fn harvest_seam_plan_ir(
    _stage_id: &str,
    _module_id: &str,
    ctx: host::HostExecutionContext,
) -> Result<slicer_ir::SeamPlanIR, String> {
    harvest_seam_plan_ir_from(ctx.seam_plan_entries)
}

// Pure core of harvest_seam_plan_ir moved to marshal/in_.rs (packet 113, Step 7 / ADR-0021).
use crate::marshal::in_::harvest_seam_plan_ir_from;

// ── Support-plan harvest ───────────────────────────────────────────────────

/// Convert WIT `SupportPlanEntry` records into a host-side [`slicer_ir::SupportPlanIR`].
fn harvest_support_plan_ir(
    _stage_id: &str,
    _module_id: &str,
    ctx: host::HostExecutionContext,
) -> Result<slicer_ir::SupportPlanIR, String> {
    harvest_support_plan_ir_from(ctx.support_plan_entries, ctx.raft_plan)
}

// Pure core of harvest_support_plan_ir moved to marshal/in_.rs (packet 113, Step 7 / ADR-0021).
use crate::marshal::in_::harvest_support_plan_ir_from;

/// Convert the `(object_id, FacetAnnotation)` / `(object_id, SurfaceGroupProposal)`
/// pushes into a `MeshAnalysisAuxiliary` record.
fn harvest_mesh_analysis_auxiliary(
    ctx: host::HostExecutionContext,
) -> slicer_core::MeshAnalysisAuxiliary {
    harvest_mesh_analysis_auxiliary_from(
        ctx.mesh_analysis_annotations,
        ctx.mesh_analysis_surface_groups,
    )
}

// Pure core of harvest_mesh_analysis_auxiliary moved to marshal/in_.rs (packet 113, Step 7 / ADR-0021).
use crate::marshal::in_::harvest_mesh_analysis_auxiliary_from;

// ── Host-local OrderedEntityView projection (used by Layer::PathOptimization) ──

/// Host-local projection of a single staged
/// `LayerCollectionIR.ordered_entities[i]` entry.
#[derive(Debug, Clone)]
pub struct OrderedEntityView {
    /// Index into the host-staged `LayerCollectionIR.ordered_entities`
    /// at the time this snapshot was projected.
    pub original_index: u32,
    /// Resolved tool/extruder index of the entity (first-class selector since
    /// the region_id↔tool split; the guest reads this, not `region_key.region_id`).
    pub tool_index: u32,
    /// Optional stable ordering lock carried by the extrusion path.
    pub order_lock: Option<u64>,
    /// Region key of the entity at `original_index`.
    pub region_key: slicer_ir::RegionKey,
    /// Extrusion role of the entity's path.
    pub role: slicer_ir::ExtrusionRole,
    /// First point of `path.points`.
    pub start_point: slicer_ir::Point3WithWidth,
    /// Last point of `path.points`.
    pub end_point: slicer_ir::Point3WithWidth,
    /// Number of points in `path.points`.
    pub point_count: u32,
}

/// Project the host-staged `LayerCollectionIR.ordered_entities` into
/// a snapshot list of [`OrderedEntityView`] for one
/// `Layer::PathOptimization` invocation.
///
/// This version takes an `Option<&LayerCollectionIR>` directly (IR-typed,
/// no LayerArena reference needed).
pub fn project_ordered_entities_from(
    layer_collection: Option<&slicer_ir::LayerCollectionIR>,
) -> Vec<OrderedEntityView> {
    let Some(lc) = layer_collection else {
        return Vec::new();
    };
    lc.ordered_entities
        .iter()
        .enumerate()
        .map(|(i, entity)| {
            let start_point = *entity
                .path
                .points
                .first()
                .expect("PrintEntity invariant: path.points non-empty");
            let end_point = *entity
                .path
                .points
                .last()
                .expect("PrintEntity invariant: path.points non-empty");
            OrderedEntityView {
                original_index: i as u32,
                tool_index: entity.tool_index,
                region_key: entity.region_key.clone(),
                role: entity.path.role.clone(),
                start_point,
                end_point,
                point_count: entity.path.points.len() as u32,
                order_lock: entity.path.order_lock,
            }
        })
        .collect()
}

// ── Stage runner trait implementations ───────────────────────────────────────
//
// These implement the IR-typed trait signatures from `crate::traits`, using
// the wasm-host-side dispatch helpers and deconstruction helpers below.
// Filled in P83 Step 4b: no `&Blackboard`, `&LayerArena`, or `&CompiledModule`
// references — only `*StageInput<'_>` + `&CompiledModuleLive<'_>`.

impl PrepassStageRunner for WasmRuntimeDispatcher {
    fn run_stage(
        &self,
        stage_id: &StageId,
        module: &CompiledModuleLive<'_>,
        input: PrepassStageInput<'_>,
    ) -> Result<slicer_core::PrepassStageOutput, slicer_ir::PrepassRunnerError> {
        if let Some(entry) = &module.native_entry {
            let stage_export = slicer_schema::stage_by_id(stage_id)
                .map(|s| s.stage_id)
                .ok_or_else(|| slicer_ir::PrepassRunnerError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "unknown stage ID".to_string(),
                })?;
            let NativeStageEntry::Prepass(entry) = entry else {
                return Err(slicer_ir::PrepassRunnerError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "native entry family does not match prepass runner".to_string(),
                });
            };
            let response = match with_native_tool_topology(module, || {
                entry(
                    &crate::marshal::native::build_native_prepass_request(
                        stage_export,
                        &input,
                        module,
                    ),
                    Some(&self.layer_planning_objects),
                )
            }) {
                Ok(response) => response,
                // WIT `module-error.fatal` contract: `fatal = false` is a
                // degraded success. The host logs it and continues with no
                // module-injected output instead of failing the stage.
                Err(module_err) if !module_err.fatal => {
                    warn_non_fatal_module_error(
                        &module.module_id,
                        stage_id,
                        Some(stage_export),
                        &module_err,
                    );
                    return Ok(slicer_core::PrepassStageOutput::None);
                }
                Err(module_err) => {
                    return Err(slicer_ir::PrepassRunnerError::FatalModule {
                        stage_id: stage_id.clone(),
                        module_id: module.module_id.clone(),
                        message: format!(
                            "module error (code={}, fatal={}): {}",
                            module_err.code, module_err.fatal, module_err.message
                        ),
                    });
                }
            };
            return crate::marshal::native::commit_native_prepass_response_with_inputs(
                &response,
                stage_export,
                input.layer_plan.as_deref(),
                input.region_map.as_deref(),
                Some(module.config_view.as_ref()),
            )
            .map_err(|message| slicer_ir::PrepassRunnerError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message,
            });
        }
        let module_id_str = module.module_id.as_str();

        let ctx = match self.dispatch_prepass_call(
            stage_id,
            module_id_str,
            module.wasm_component.as_ref(),
            &module.instance_pool,
            &module.config_view,
            input.mesh.clone(),
            input.layer_plan.clone(),
            input.slice_ir.clone(),
            input.region_map.clone(),
            input.support_analysis.clone(),
            input.support_geometry.clone(),
        ) {
            Ok(ctx) => ctx,
            Err(e) if e.phase == DispatchPhase::MissingComponent => {
                return Err(slicer_ir::PrepassRunnerError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: e.to_string(),
                });
            }
            Err(e) => {
                return Err(slicer_ir::PrepassRunnerError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: e.to_string(),
                });
            }
        };

        // Forward module log messages to the host log facade before the ctx
        // is consumed by the harvest functions below.
        forward_module_logs(module_id_str, &ctx.log_messages);

        // Deconstruct HostExecutionContext → PrepassStageOutput based on stage.
        if stage_id == "PrePass::LayerPlanning" {
            let mut ir = harvest_layer_plan_ir(stage_id, module_id_str, ctx).map_err(|msg| {
                slicer_ir::PrepassRunnerError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: msg,
                }
            })?;
            crate::marshal::in_::restore_layer_plan_configs(
                &mut ir,
                input.layer_plan.as_deref(),
                input.region_map.as_deref(),
                Some(module.config_view.as_ref()),
            );
            return Ok(slicer_core::PrepassStageOutput::LayerPlan(
                std::sync::Arc::new(ir),
            ));
        }

        if stage_id == "PrePass::SeamPlanning" {
            let ir = harvest_seam_plan_ir(stage_id, module_id_str, ctx).map_err(|msg| {
                slicer_ir::PrepassRunnerError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: msg,
                }
            })?;
            return Ok(slicer_core::PrepassStageOutput::SeamPlan(
                std::sync::Arc::new(ir),
            ));
        }

        if stage_id == "PrePass::SliceTransform" || stage_id == "PrePass::SlicePostProcess" {
            return crate::marshal::out::harvest_prepass_slice_postprocess_from(
                ctx.prepass_slice_polygon_updates,
                ctx.prepass_slice_uncompensated_updates,
                ctx.prepass_slice_path_z_updates,
            )
            .map_err(|message| slicer_ir::PrepassRunnerError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message,
            });
        }

        if stage_id == "PrePass::SupportGeometry" {
            let ir = harvest_support_plan_ir(stage_id, module_id_str, ctx).map_err(|msg| {
                slicer_ir::PrepassRunnerError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: msg,
                }
            })?;
            return Ok(slicer_core::PrepassStageOutput::SupportPlan(
                std::sync::Arc::new(ir),
            ));
        }

        if stage_id == "PrePass::MeshAnalysis" {
            let aux = harvest_mesh_analysis_auxiliary(ctx);
            if aux.facet_annotations.is_empty() && aux.surface_groups.is_empty() {
                return Ok(slicer_core::PrepassStageOutput::None);
            }
            return Ok(slicer_core::PrepassStageOutput::MeshAnalysisAuxiliary(
                std::sync::Arc::new(aux),
            ));
        }

        Ok(slicer_core::PrepassStageOutput::None)
    }

    fn last_log_messages(&self) -> Vec<(String, String)> {
        LAST_MODULE_LOG_MESSAGES.with(|c| c.borrow_mut().drain(..).collect())
    }

    fn last_batch_calls(&self) -> Vec<(String, u32)> {
        LAST_BATCH_CALLS.with(|c| c.borrow_mut().drain(..).collect())
    }

    fn last_diagnostics(&self) -> Vec<slicer_ir::Diagnostic> {
        LAST_PREPASS_DIAGNOSTICS.with(|c| c.borrow_mut().drain(..).collect())
    }

    fn last_profile_marks(&self) -> Vec<crate::profiling::ProfileMark> {
        LAST_PROFILE_MARKS.with(|c| c.borrow_mut().drain(..).collect())
    }

    fn last_call_fuel(&self) -> u64 {
        LAST_CALL_FUEL.with(|c| c.replace(0))
    }
}

/// Install `topology` as the native module's host-computed tool topology for
/// one invocation (ADR-0075).
///
/// The single place a native entry's `slicer_sdk::host::{tool_count,
/// extruder_count, extruder_for_tool}` answer is installed. Callers pass the
/// exact topology the equivalent WASM leg hands its `HostExecutionContext`, so
/// the two legs cannot report different counts: a module's bound config view
/// for most legs, the layer selection's own topology on the Layer leg.
pub(crate) fn with_native_topology<R>(
    topology: &slicer_ir::ConfigTopology,
    run: impl FnOnce() -> R,
) -> R {
    slicer_sdk::host::with_tool_topology(
        slicer_sdk::host::ToolTopology {
            tool_count: topology.tool_count.max(1),
            extruder_count: topology.extruder_count.max(1),
            filament_map: if topology.filament_map.is_empty() {
                vec![0]
            } else {
                topology.filament_map.clone()
            },
        },
        run,
    )
}

/// Install the module's host-computed tool topology for one native invocation.
///
/// A natively-linked module reads `slicer_sdk::host::tool_count` /
/// `extruder_count` / `extruder_for_tool` exactly like a WASM guest, so every
/// native entry — prepass, finalization and both postpass forms — runs inside
/// the same scope. The topology comes from the module's own bound config view,
/// which the plan carries; a module with no two-tier authority reports the
/// single-tool machine.
fn with_native_tool_topology<R>(module: &CompiledModuleLive<'_>, run: impl FnOnce() -> R) -> R {
    with_native_topology(module.config_view.topology(), run)
}

/// Topology a native Layer entry runs under (ADR-0075).
///
/// The WASM Layer leg installs `selection.tool_topology` on its
/// `HostExecutionContext` (`dispatch_layer_call` → `set_scoped_config`), so the
/// native leg reads the same field rather than the module's bound view. The two
/// differ exactly when a `LayerSelection` was built from a
/// `ScopedConfigSources` that `build_live_execution_plan` never saw; reading the
/// module view there made a native module report a single-tool machine for a
/// multi-tool print the WASM module saw correctly.
///
/// The module view is the fallback only for a selection that carries no topology
/// at all (`ConfigTopology::default()`, all zeros) — a production selection is
/// filled with `ConfigTopology::single()` at minimum by `build_layer`.
fn native_layer_topology<'a>(
    selection: &'a crate::selection::LayerSelection,
    module: &'a CompiledModuleLive<'_>,
) -> &'a slicer_ir::ConfigTopology {
    if selection.tool_topology.tool_count > 0 {
        &selection.tool_topology
    } else {
        module.config_view.topology()
    }
}

fn build_dispatch_authored_coloring_context(
    selection: &crate::selection::LayerSelection,
) -> crate::marshal::AuthoredColoringContext {
    let mut granted_regions = std::collections::HashSet::new();
    let mut region_tools = HashMap::new();
    for target in &selection.targets {
        if let crate::selection::LayerTargetSource::Model { key, .. } = &target.source {
            // Grants and host tool authority retain the delivered SOURCE identity.
            let origin = crate::marshal::OriginId {
                object_id: key.object_id.clone(),
                region_id: key.region_id,
                variant_chain: key.variant_chain.clone(),
            };
            if target.authored_coloring {
                granted_regions.insert(origin.clone());
            }
            if let Some(tool) = target.resolved_role_tool {
                // Preserve paint-over-extruder precedence: a material-painted
                // source keeps its paint resolution downstream.
                let painted = key.variant_chain.iter().any(|(semantic, value)| {
                    semantic == "material" && matches!(value, slicer_ir::PaintValue::ToolIndex(_))
                });
                if !painted {
                    region_tools.insert(origin, tool);
                }
            }
        }
    }
    let context = crate::marshal::AuthoredColoringContext {
        // Host-computed, not config-derived: the range check must not depend on
        // whether this module happened to declare a per-tool key (ADR-0075).
        tool_count: selection.tool_topology.tool_count,
        granted_regions,
        region_tools,
    };
    AUTHORED_COLORING_CAPTURE.with(|capture| {
        if let Some(contexts) = capture.borrow_mut().as_mut() {
            contexts.push(context.clone());
        }
    });
    context
}

/// Run a contract witness while capturing the exact contexts constructed by
/// production Layer dispatch, before either native or WASM commit consumes them.
/// Capture is thread-local, opt-in, and restored on return or unwind.
#[doc(hidden)]
pub fn with_authored_coloring_capture_for_test<R>(
    run: impl FnOnce() -> R,
) -> (R, Vec<crate::marshal::AuthoredColoringContext>) {
    struct Restore(Option<Vec<crate::marshal::AuthoredColoringContext>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            AUTHORED_COLORING_CAPTURE.with(|capture| {
                *capture.borrow_mut() = self.0.take();
            });
        }
    }
    let restore =
        Restore(AUTHORED_COLORING_CAPTURE.with(|capture| capture.borrow_mut().replace(Vec::new())));
    let result = run();
    let contexts = AUTHORED_COLORING_CAPTURE.with(|capture| {
        capture
            .borrow_mut()
            .take()
            .expect("authored-coloring capture must remain active during dispatch")
    });
    drop(restore);
    (result, contexts)
}

impl WasmRuntimeDispatcher {
    /// Invoke a selected prepared Layer module through its frozen fresh adapter.
    /// Input selection, marshalling and commit reconstruction are shared with
    /// ordinary dispatch; synthetic host anchored work never enters this method.
    #[allow(clippy::too_many_arguments)]
    pub fn run_prepared_stage(
        &self,
        stage_id: &StageId,
        layer: &GlobalLayer,
        module: &CompiledModuleLive<'_>,
        input: LayerStageInput<'_>,
        binding: &crate::preparation::FrozenPreparationBinding,
        owner: &crate::preparation::PreparationOwner,
    ) -> Result<Option<slicer_ir::LayerStageCommit>, slicer_ir::LayerStageError> {
        self.run_prepared_stage_with_failure(
            stage_id, layer, module, input, binding, owner, &mut None,
        )
    }

    /// Internal runtime observation adapter; not part of the prepared module API.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub fn run_prepared_stage_with_failure(
        &self,
        stage_id: &StageId,
        layer: &GlobalLayer,
        module: &CompiledModuleLive<'_>,
        input: LayerStageInput<'_>,
        binding: &crate::preparation::FrozenPreparationBinding,
        owner: &crate::preparation::PreparationOwner,
        failure: &mut Option<Arc<crate::preparation::PreparationFailure>>,
    ) -> Result<Option<slicer_ir::LayerStageCommit>, slicer_ir::LayerStageError> {
        self.run_layer_stage(
            stage_id,
            layer,
            module,
            input,
            Some((binding, owner)),
            failure,
        )
    }

    fn run_layer_stage(
        &self,
        stage_id: &StageId,
        layer: &GlobalLayer,
        module: &CompiledModuleLive<'_>,
        input: LayerStageInput<'_>,
        prepared: Option<(
            &crate::preparation::FrozenPreparationBinding,
            &crate::preparation::PreparationOwner,
        )>,
        preparation_failure: &mut Option<Arc<crate::preparation::PreparationFailure>>,
    ) -> Result<Option<slicer_ir::LayerStageCommit>, slicer_ir::LayerStageError> {
        let module_id_str = module.module_id.as_str();
        let selection = input
            .selection
            .ok_or_else(|| slicer_ir::LayerStageError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message: "scheduled layer module has no selection".to_string(),
            })?;
        if !selection.invoke {
            return Ok(None);
        }
        let stage_export = slicer_schema::stage_by_id(stage_id)
            .map(|stage| stage.stage_id)
            .ok_or_else(|| slicer_ir::LayerStageError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message: "unknown stage ID".to_string(),
            })?;
        let effective_config_view = (*selection.invocation_config).clone();
        let mut held_claims_map = HashMap::new();
        let mut config_fields_per_region = HashMap::new();
        for target in &selection.targets {
            if let crate::selection::LayerTargetSource::Model { key, members } = &target.source {
                for member in std::iter::once(key).chain(members.iter()) {
                    let origin = crate::marshal::OriginId {
                        object_id: member.object_id.clone(),
                        region_id: member.region_id,
                        variant_chain: member.variant_chain.clone(),
                    };
                    held_claims_map.insert(origin.clone(), target.held_claims.clone());
                    config_fields_per_region
                        .insert(origin, host::config_view_to_data(&target.config).fields);
                }
            }
        }
        if stage_export != "Layer::Infill" {
            if let Some(perimeter) = input.perimeter {
                for region in &perimeter.regions {
                    // Perimeter products are stored under their exact SOURCE
                    // identity; the temporary map-space address is never the
                    // delivered key.
                    let authority = crate::marshal::OriginId {
                        object_id: region.object_id.clone(),
                        region_id: region.region_id,
                        variant_chain: region.variant_chain.clone(),
                    };
                    if let Some(config) = selection.perimeter_configs.get(&authority) {
                        config_fields_per_region
                            .insert(authority, host::config_view_to_data(config).fields);
                    }
                }
            }
        }
        let model_origins: std::collections::HashSet<_> =
            config_fields_per_region.keys().cloned().collect();
        for target in &selection.targets {
            if let crate::selection::LayerTargetSource::SupportCarrier {
                object_id,
                region_id,
                variant_chain,
                ..
            } = &target.source
            {
                let origin = crate::marshal::OriginId {
                    object_id: object_id.clone(),
                    region_id: *region_id,
                    variant_chain: variant_chain.clone(),
                };
                if model_origins.contains(&origin) {
                    return Err(slicer_ir::LayerStageError::FatalModule {
                        stage_id: stage_id.clone(),
                        module_id: module.module_id.clone(),
                        message: format!(
                            "internal consistency: support carrier collides with model authority: {origin:?}"
                        ),
                    });
                }
                // Distinct carrier provenance may share a full source origin;
                // every such handle explicitly carries invocation authority.
                held_claims_map.insert(origin.clone(), target.held_claims.clone());
                config_fields_per_region.insert(
                    origin,
                    host::config_view_to_data(&selection.invocation_config).fields,
                );
            }
        }
        let authored_coloring_ctx = build_dispatch_authored_coloring_context(selection);
        let transport = crate::marshal::transport::assemble_layer_transport_for_stage(
            selection,
            layer.index,
            input.slice,
            input.perimeter,
            input.support_plan.as_deref(),
            input.prepared_regions,
            input.surface_classification,
            stage_export != "Layer::PerimetersPostProcess",
        );
        if let Some(entry) = &module.native_entry {
            let stage_export = slicer_schema::stage_by_id(stage_id)
                .map(|s| s.stage_id)
                .ok_or_else(|| slicer_ir::LayerStageError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "unknown stage ID".to_string(),
                })?;
            let NativeStageEntry::Layer(entry) = entry else {
                return Err(slicer_ir::LayerStageError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "native entry family does not match layer runner".to_string(),
                });
            };
            let request = crate::marshal::native::build_native_layer_request_from_selection(
                stage_export,
                layer.index,
                &input,
                module,
                selection,
                &transport,
                layer.is_raft,
            );
            let topology = native_layer_topology(selection, module);
            let mesh_guard = slicer_sdk::host::install_mesh_source_guard(Box::new(
                crate::host::NativeMeshSource {
                    mesh: std::sync::Arc::clone(&input.mesh),
                },
            ));
            let response = if let Some((binding, owner)) = prepared {
                match binding.with_native_plan(owner, |frozen_entry| {
                    let NativeStageEntry::Layer(frozen_entry) = frozen_entry else {
                        return Err(slicer_sdk::error::ModuleError::fatal(
                            57400,
                            "native entry family does not match layer runner",
                        ));
                    };
                    with_native_topology(topology, || frozen_entry(&request))
                }) {
                    Ok(response) => response,
                    // WIT `module-error.fatal` contract: a prepared native
                    // entry that reports `fatal = false` is a degraded success,
                    // exactly like the ordinary leg below and the wasm leg.
                    // Log, record no preparation failure (there is none — the
                    // prepare phase succeeded) and continue with no commit.
                    Err(crate::preparation::PreparationFailure::Module(module_err))
                        if !module_err.fatal =>
                    {
                        warn_non_fatal_module_error(
                            &module.module_id,
                            stage_id,
                            Some(stage_export),
                            &module_err,
                        );
                        return Ok(None);
                    }
                    Err(error) => {
                        let message = error.to_string();
                        *preparation_failure = Some(Arc::new(error));
                        return Err(slicer_ir::LayerStageError::FatalModule {
                            stage_id: stage_id.clone(),
                            module_id: module.module_id.clone(),
                            message,
                        });
                    }
                }
            } else {
                match with_native_topology(topology, || entry(&request)) {
                    Ok(response) => response,
                    // WIT `module-error.fatal` contract: `fatal = false` is a
                    // degraded success. The host logs it and continues with no
                    // module-injected output instead of failing the layer.
                    Err(module_err) if !module_err.fatal => {
                        warn_non_fatal_module_error(
                            &module.module_id,
                            stage_id,
                            Some(stage_export),
                            &module_err,
                        );
                        return Ok(None);
                    }
                    Err(module_err) => {
                        return Err(slicer_ir::LayerStageError::FatalModule {
                            stage_id: stage_id.clone(),
                            module_id: module.module_id.clone(),
                            message: format!(
                                "module error (code={}, fatal={}): {}",
                                module_err.code, module_err.fatal, module_err.message
                            ),
                        });
                    }
                }
            };
            drop(mesh_guard);
            return crate::marshal::native::commit_native_layer_response_with_authored(
                &response,
                stage_export,
                layer.index,
                input.support_plan.as_deref(),
                Some(&authored_coloring_ctx),
                crate::marshal::native::native_untagged_origin_fallback(&request),
            )
            .map_err(|message| slicer_ir::LayerStageError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message,
            });
        }
        let (envelope_floor, envelope_height) =
            derive_layer_output_envelope_from_input(layer, input.slice);

        macro_rules! dispatch {
            ($store:expr, $component:expr) => {
                self.dispatch_layer_call(
                    $store,
                    stage_id,
                    module_id_str,
                    module_id_str,
                    layer,
                    $component,
                    &module.instance_pool,
                    &module.config_view,
                    envelope_floor,
                    envelope_height,
                    input.mesh.clone(),
                    held_claims_map,
                    effective_config_view,
                    selection.tool_topology.clone(),
                    config_fields_per_region,
                    layer.index,
                    layer.z,
                    None,
                    input.seam_plan.as_deref(),
                    input.support_plan.as_deref(),
                    input.slice,
                    input.layer_collection,
                    input.surface_classification,
                    input.infill,
                    input.support,
                    &transport,
                    preparation_failure,
                )
            };
        }
        let empty_context = || {
            HostExecutionContextBuilder::new(module_id_str, envelope_floor, envelope_height).build()
        };
        let dispatched = if let Some((binding, owner)) = prepared {
            binding
                .with_wasm_plan(owner, empty_context(), |component, store| {
                    // The fresh adapter owns the Store; configure the same ordinary
                    // call budget, limiter and optional profiling boundary hook.
                    store.limiter(|state| &mut state.ordinary_mut().mem_tracker);
                    if self.engine.profiling_enabled() {
                        store.set_fuel(crate::instance::FUEL_BUDGET)?;
                        store.call_hook(|mut cx, hook| {
                            if matches!(hook, wasmtime::CallHook::CallingHost) {
                                let remaining =
                                    cx.get_fuel().unwrap_or(crate::instance::FUEL_BUDGET);
                                use crate::instance::FuelSampleSink;
                                cx.data_mut().ordinary_mut().record_host_entry_fuel(
                                    crate::instance::FUEL_BUDGET.saturating_sub(remaining),
                                );
                            }
                            Ok(())
                        });
                    }
                    Ok(dispatch!(store, Some(component)))
                })
                .map_err(|error| {
                    let message = error.to_string();
                    *preparation_failure = Some(Arc::new(error));
                    slicer_ir::LayerStageError::FatalModule {
                        stage_id: stage_id.clone(),
                        module_id: module.module_id.clone(),
                        message,
                    }
                })?
        } else {
            let mut store = self.new_call_store(empty_context());
            dispatch!(
                &mut store,
                module
                    .wasm_component
                    .as_ref()
                    .map(|component| component.wasmtime_component())
            )
        };
        let ctx = match dispatched {
            Ok(ctx) => ctx,
            Err(e) if e.phase == DispatchPhase::MissingComponent => {
                return Err(slicer_ir::LayerStageError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: e.to_string(),
                });
            }
            Err(e) => {
                if prepared.is_some() && preparation_failure.is_none() {
                    // Preserve the original Wasmtime detail before wrapping it
                    // in the ordinary dispatcher/stage diagnostic strings.
                    *preparation_failure =
                        Some(Arc::new(crate::preparation::PreparationFailure::Trap {
                            detail: e.reason.clone(),
                        }));
                }
                return Err(slicer_ir::LayerStageError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: e.to_string(),
                });
            }
        };

        // Deconstruct HostExecutionContext → Option<LayerStageCommit>.
        deconstruct_layer_ctx(
            stage_id,
            module_id_str,
            layer.index,
            input.support_plan.as_deref(),
            ctx,
            Some(&authored_coloring_ctx),
        )
    }
}

impl LayerStageRunner for WasmRuntimeDispatcher {
    fn run_stage(
        &self,
        stage_id: &StageId,
        layer: &GlobalLayer,
        module: &CompiledModuleLive<'_>,
        input: LayerStageInput<'_>,
    ) -> Result<Option<slicer_ir::LayerStageCommit>, slicer_ir::LayerStageError> {
        self.run_layer_stage(stage_id, layer, module, input, None, &mut None)
    }

    fn last_wasm_mem_sample(&self) -> (u64, u64) {
        LAST_WASM_MEM_SAMPLE.with(|c| c.replace((0, 0)))
    }

    fn last_batch_calls(&self) -> Vec<(String, u32)> {
        LAST_BATCH_CALLS.with(|c| c.borrow_mut().drain(..).collect())
    }

    fn last_log_messages(&self) -> Vec<(String, String)> {
        LAST_MODULE_LOG_MESSAGES.with(|c| c.borrow_mut().drain(..).collect())
    }

    fn last_profile_marks(&self) -> Vec<crate::profiling::ProfileMark> {
        LAST_PROFILE_MARKS.with(|c| c.borrow_mut().drain(..).collect())
    }

    fn last_call_fuel(&self) -> u64 {
        LAST_CALL_FUEL.with(|c| c.replace(0))
    }
}

impl FinalizationStageRunner for WasmRuntimeDispatcher {
    fn run_stage(
        &self,
        stage_id: &StageId,
        module: &CompiledModuleLive<'_>,
        input: FinalizationStageInput<'_>,
        layers: &mut Vec<LayerCollectionIR>,
    ) -> Result<slicer_ir::FinalizationOutput, slicer_ir::FinalizationError> {
        if let Some(entry) = &module.native_entry {
            let stage_export = slicer_schema::stage_by_id(stage_id)
                .map(|s| s.stage_id)
                .ok_or_else(|| slicer_ir::FinalizationError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "unknown stage ID".to_string(),
                })?;
            let NativeStageEntry::Finalization(entry) = entry else {
                return Err(slicer_ir::FinalizationError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "native entry family does not match finalization runner".to_string(),
                });
            };
            let _mesh_guard = slicer_sdk::host::install_mesh_source_guard(Box::new(
                crate::host::NativeMeshSource {
                    mesh: std::sync::Arc::clone(&input.mesh),
                },
            ));
            let response = match with_native_tool_topology(module, || {
                entry(&crate::marshal::native::build_native_finalization_request(
                    stage_export,
                    &input,
                    module,
                    layers,
                ))
            }) {
                Ok(response) => response,
                // WIT `module-error.fatal` contract: `fatal = false` means the
                // host logs and continues with no module-injected output, so
                // the layer set stays exactly as it arrived. Only a fatal=true
                // error fails the stage.
                Err(module_err) if !module_err.fatal => {
                    warn_non_fatal_module_error(
                        &module.module_id,
                        stage_id,
                        Some(stage_export),
                        &module_err,
                    );
                    return Ok(slicer_ir::FinalizationOutput::NonFatalError {
                        message: module_err.to_string(),
                    });
                }
                Err(module_err) => {
                    return Err(slicer_ir::FinalizationError::FatalModule {
                        stage_id: stage_id.clone(),
                        module_id: module.module_id.clone(),
                        message: format!(
                            "module error (code={}, fatal={}): {}",
                            module_err.code, module_err.fatal, module_err.message
                        ),
                    });
                }
            };
            return crate::marshal::native::commit_native_finalization_response(
                response, module, stage_id, layers,
            )
            .map_err(|message| slicer_ir::FinalizationError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message,
            });
        }
        let module_id_str = module.module_id.as_str();

        let pushes = match self.dispatch_finalization_call(
            stage_id,
            module_id_str,
            module.wasm_component.as_ref(),
            &module.instance_pool,
            &module.config_view,
            input.mesh.clone(),
            input.region_map.clone(),
            layers,
            module.ir_writes,
        ) {
            Ok(p) => p,
            Err(e) if e.phase == DispatchPhase::MissingComponent => {
                return Err(slicer_ir::FinalizationError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: e.to_string(),
                });
            }
            Err(e) => {
                return Err(slicer_ir::FinalizationError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: e.to_string(),
                });
            }
        };

        apply_finalization_pushes(stage_id, module_id_str, pushes, layers)
    }

    fn last_log_messages(&self) -> Vec<(String, String)> {
        LAST_MODULE_LOG_MESSAGES.with(|c| c.borrow_mut().drain(..).collect())
    }

    fn last_profile_marks(&self) -> Vec<crate::profiling::ProfileMark> {
        LAST_PROFILE_MARKS.with(|c| c.borrow_mut().drain(..).collect())
    }

    fn last_call_fuel(&self) -> u64 {
        LAST_CALL_FUEL.with(|c| c.replace(0))
    }
}

impl PostpassStageRunner for WasmRuntimeDispatcher {
    fn run_gcode_postprocess(
        &self,
        stage_id: &StageId,
        module: &CompiledModuleLive<'_>,
        input: PostpassStageInput<'_>,
        commands: &mut Vec<GCodeCommand>,
    ) -> Result<slicer_ir::PostpassOutput, slicer_ir::PostpassError> {
        if let Some(entry) = &module.native_entry {
            let stage_export = slicer_schema::stage_by_id(stage_id)
                .map(|s| s.stage_id)
                .ok_or_else(|| slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "unknown stage ID".to_string(),
                })?;
            let NativeStageEntry::Postpass(entry) = entry else {
                return Err(slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "native entry family does not match postpass runner".to_string(),
                });
            };
            let response = match with_native_tool_topology(module, || {
                entry(&crate::marshal::native::build_native_postpass_request(
                    stage_export,
                    &input,
                    module,
                    NativePostpassInput::Gcode(commands.clone()),
                ))
            }) {
                Ok(response) => response,
                // WIT `module-error.fatal` contract: `fatal = false` means the
                // host logs and continues with no module-injected output; the
                // command stream is left exactly as it arrived. Only a
                // fatal=true error fails the stage.
                Err(module_err) if !module_err.fatal => {
                    warn_non_fatal_module_error(
                        &module.module_id,
                        stage_id,
                        Some(stage_export),
                        &module_err,
                    );
                    return Ok(slicer_ir::PostpassOutput::NonFatalError {
                        message: module_err.to_string(),
                    });
                }
                Err(module_err) => {
                    return Err(slicer_ir::PostpassError::FatalModule {
                        stage_id: stage_id.clone(),
                        module_id: module.module_id.clone(),
                        message: format!(
                            "module error (code={}, fatal={}): {}",
                            module_err.code, module_err.fatal, module_err.message
                        ),
                    });
                }
            };
            return crate::marshal::native::commit_native_postpass_response(
                response,
                Some(commands),
            )
            .map_err(|message| slicer_ir::PostpassError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message,
            });
        }
        let module_id_str = module.module_id.as_str();
        let (result, reads) = self.dispatch_postpass_gcode_call(
            stage_id,
            module_id_str,
            module.wasm_component.as_ref(),
            &module.instance_pool,
            &module.config_view,
            input.mesh.clone(),
            commands,
        );
        if !reads.is_empty() {
            self.postpass_runtime_reads
                .lock()
                .expect("postpass runtime-read capture mutex poisoned")
                .push(reads);
        }
        match result {
            Ok(Some(new_commands)) => {
                *commands = new_commands;
                Ok(slicer_ir::PostpassOutput::GCodeSuccess)
            }
            Ok(None) => Ok(slicer_ir::PostpassOutput::GCodeSuccess),
            Err(e) if e.phase == DispatchPhase::MissingComponent => {
                Err(slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: e.to_string(),
                })
            }
            Err(e) => Err(slicer_ir::PostpassError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message: e.to_string(),
            }),
        }
    }

    fn run_text_postprocess(
        &self,
        stage_id: &StageId,
        module: &CompiledModuleLive<'_>,
        input: PostpassStageInput<'_>,
        text: String,
    ) -> Result<slicer_ir::PostpassOutput, slicer_ir::PostpassError> {
        if let Some(entry) = &module.native_entry {
            let stage_export = slicer_schema::stage_by_id(stage_id)
                .map(|s| s.stage_id)
                .ok_or_else(|| slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "unknown stage ID".to_string(),
                })?;
            let NativeStageEntry::Postpass(entry) = entry else {
                return Err(slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "native entry family does not match postpass runner".to_string(),
                });
            };
            let response = match with_native_tool_topology(module, || {
                entry(&crate::marshal::native::build_native_postpass_request(
                    stage_export,
                    &input,
                    module,
                    NativePostpassInput::Text(text),
                ))
            }) {
                Ok(response) => response,
                // WIT `module-error.fatal` contract: `fatal = false` means the
                // host logs and continues. No module-injected text replaces the
                // incoming text. Only a fatal=true error fails the stage.
                Err(module_err) if !module_err.fatal => {
                    warn_non_fatal_module_error(
                        &module.module_id,
                        stage_id,
                        Some(stage_export),
                        &module_err,
                    );
                    return Ok(slicer_ir::PostpassOutput::NonFatalError {
                        message: module_err.to_string(),
                    });
                }
                Err(module_err) => {
                    return Err(slicer_ir::PostpassError::FatalModule {
                        stage_id: stage_id.clone(),
                        module_id: module.module_id.clone(),
                        message: format!(
                            "module error (code={}, fatal={}): {}",
                            module_err.code, module_err.fatal, module_err.message
                        ),
                    });
                }
            };
            return crate::marshal::native::commit_native_postpass_response(response, None)
                .map_err(|message| slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message,
                });
        }
        let module_id_str = module.module_id.as_str();
        let (result, reads) = self.dispatch_postpass_text_call(
            stage_id,
            module_id_str,
            module.wasm_component.as_ref(),
            &module.instance_pool,
            &module.config_view,
            input.mesh.clone(),
            &text,
        );
        if !reads.is_empty() {
            self.postpass_runtime_reads
                .lock()
                .expect("postpass runtime-read capture mutex poisoned")
                .push(reads);
        }
        match result {
            Ok(result_text) => Ok(slicer_ir::PostpassOutput::TextSuccess { text: result_text }),
            Err(e) if e.phase == DispatchPhase::MissingComponent => {
                Err(slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: e.to_string(),
                })
            }
            Err(e) => Err(slicer_ir::PostpassError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message: e.to_string(),
            }),
        }
    }

    fn take_runtime_reads(&mut self) -> Vec<Vec<String>> {
        self.postpass_runtime_reads
            .get_mut()
            .expect("postpass runtime-read capture mutex poisoned")
            .drain(..)
            .collect()
    }

    fn take_batch_calls(&mut self) -> Vec<Vec<(String, u32)>> {
        self.postpass_batch_calls
            .get_mut()
            .expect("postpass batch-calls capture mutex poisoned")
            .drain(..)
            .collect()
    }

    fn last_log_messages(&self) -> Vec<(String, String)> {
        LAST_MODULE_LOG_MESSAGES.with(|c| c.borrow_mut().drain(..).collect())
    }

    fn take_profile_marks(&mut self) -> Vec<Vec<crate::profiling::ProfileMark>> {
        self.postpass_profile_marks
            .get_mut()
            .expect("postpass profile-marks capture mutex poisoned")
            .drain(..)
            .collect()
    }

    fn take_call_fuel(&mut self) -> Vec<u64> {
        self.postpass_call_fuel
            .get_mut()
            .expect("postpass call-fuel capture mutex poisoned")
            .drain(..)
            .collect()
    }
}

// ── Layer-envelope helper (no LayerArena) ─────────────────────────────────────

/// Derive the Z-envelope `(floor, height)` for a layer dispatch call using
/// only the `GlobalLayer` and an optional `SliceIR` reference from
/// `LayerStageInput`. Mirrors the original `derive_layer_output_envelope`
/// from `slicer-runtime::dispatch` but takes `SliceIR` directly instead of
/// reading it from the arena.
fn derive_layer_output_envelope_from_input(
    layer: &GlobalLayer,
    slice_ir: Option<&slicer_ir::SliceIR>,
) -> (f32, f32) {
    let fallback_height = slice_ir
        .and_then(|s| s.regions.first())
        .map(|region| region.effective_layer_height)
        .unwrap_or(0.2);

    if layer.active_regions.is_empty() {
        return (layer.z, fallback_height);
    }

    let mut floor = f32::INFINITY;
    let mut ceiling = f32::NEG_INFINITY;

    for region in &layer.active_regions {
        let region_floor = if region.is_catchup_layer {
            region.catchup_z_bottom
        } else {
            layer.z
        };
        floor = floor.min(region_floor);
        ceiling = ceiling.max(region_floor + region.effective_layer_height);
    }

    if !floor.is_finite() || !ceiling.is_finite() || ceiling <= floor {
        return (layer.z, fallback_height);
    }

    (floor, ceiling - floor)
}

// ── Layer-context deconstruction (HostExecutionContext → LayerStageCommit) ─────

/// A `(level, message)` pair the human channel emitted more than once during
/// the current slice, with its total occurrence count.
///
/// Produced by [`drain_module_log_repeats`]; rendered by
/// [`emit_module_log_repeat_summary`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleLogRepeat {
    /// Lower-case level label (`trace`/`debug`/`info`/`warn`/`error`).
    pub level: String,
    /// `log` target of the first module that emitted this pair
    /// (`slicer_module::<module_id>`).
    pub target: String,
    /// The message text.
    pub message: String,
    /// Total occurrences across the slice, including the one emission that
    /// actually reached the human channel. Always `>= 2`.
    pub count: u64,
}

/// First-seen target plus running occurrence count for one `(level, message)`
/// pair on the human channel.
struct ModuleLogSeen {
    target: String,
    count: u64,
}

/// Human-channel de-duplication table, keyed by `(level, message)`.
///
/// Process-global rather than thread-local on purpose: identical records from
/// the same module on different rayon workers are the case this exists to
/// collapse. A per-call `warn` in a hot module fires once per layer per
/// region — tens of thousands of identical lines in one slice — which drowns
/// every other diagnostic on stderr.
///
/// Only the `log` facade is gated. The structured `module_log` JSONL stream is
/// fed from `LAST_MODULE_LOG_MESSAGES` via each executor's drain loop and keeps
/// every occurrence.
static MODULE_LOG_DEDUP: std::sync::LazyLock<
    std::sync::Mutex<HashMap<(String, String), ModuleLogSeen>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// Record one `(level, message)` occurrence and report whether it is the first
/// — i.e. whether the caller should emit it on the human channel.
fn record_human_channel_occurrence(level: &str, message: &str, target: &str) -> bool {
    let mut table = MODULE_LOG_DEDUP
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match table.get_mut(&(level.to_string(), message.to_string())) {
        Some(seen) => {
            seen.count = seen.count.saturating_add(1);
            false
        }
        None => {
            table.insert(
                (level.to_string(), message.to_string()),
                ModuleLogSeen {
                    target: target.to_string(),
                    count: 1,
                },
            );
            true
        }
    }
}

/// Drain the de-duplication table, returning every `(level, message)` pair that
/// occurred more than once, sorted by `(level, message)` for deterministic
/// output. Pairs seen exactly once are dropped — they were already emitted in
/// full and have nothing to summarize.
pub fn drain_module_log_repeats() -> Vec<ModuleLogRepeat> {
    let drained: Vec<ModuleLogRepeat> = {
        let mut table = MODULE_LOG_DEDUP
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        std::mem::take(&mut *table)
            .into_iter()
            .filter(|(_, seen)| seen.count > 1)
            .map(|((level, message), seen)| ModuleLogRepeat {
                level,
                target: seen.target,
                message,
                count: seen.count,
            })
            .collect()
    };
    let mut drained = drained;
    drained.sort_by(|a, b| {
        a.level
            .cmp(&b.level)
            .then_with(|| a.message.cmp(&b.message))
    });
    drained
}

/// Drain the de-duplication table and report each suppressed repeat on the
/// human channel, at the level the original record carried (so `RUST_LOG`
/// filtering behaves identically for the summary and the original line).
///
/// Called once per slice by `run_slice` (`crates/slicer-runtime/src/run.rs`)
/// on both the success and the failure path.
pub fn emit_module_log_repeat_summary() {
    for repeat in drain_module_log_repeats() {
        let suppressed = repeat.count - 1;
        emit_to_log_facade(
            &repeat.level,
            &repeat.target,
            &format!(
                "{} [repeated {} more time(s) this slice; --instrument-stderr module_log carries every occurrence]",
                repeat.message, suppressed
            ),
        );
    }
}

/// Emit one record on the `log` facade at the named level. Unknown level
/// labels fall back to `info`, matching the WIT `log-level` enum's closed set.
fn emit_to_log_facade(level: &str, target: &str, message: &str) {
    match level {
        "trace" => log::trace!(target: target, "{}", message),
        "debug" => log::debug!(target: target, "{}", message),
        "info" => log::info!(target: target, "{}", message),
        "warn" => log::warn!(target: target, "{}", message),
        "error" => log::error!(target: target, "{}", message),
        _ => log::info!(target: target, "{}", message),
    }
}

/// Forward module log messages to the host's `log` facade and stash them
/// in the thread-local `LAST_MODULE_LOG_MESSAGES` for the `last_log_messages`
/// accessor. Each message is emitted with target `slicer_module::<module_id>`
/// so `RUST_LOG` filtering applies per-module.
///
/// The `log`-facade fan-out is de-duplicated by `(level, message)` — see
/// `MODULE_LOG_DEDUP`. The thread-local stash that feeds the structured
/// `module_log` JSONL stream is not: every record is kept there.
pub fn forward_module_logs(module_id: &str, messages: &[(String, String)]) {
    if messages.is_empty() {
        return;
    }
    let target = format!("slicer_module::{module_id}");
    for (level, msg) in messages {
        if record_human_channel_occurrence(level, msg, &target) {
            emit_to_log_facade(level, &target, msg);
        }
    }
    LAST_MODULE_LOG_MESSAGES.with(|c| c.borrow_mut().extend(messages.iter().cloned()));
}

/// Test-only accessor: drain the thread-local log message stash.
/// Mirrors `WasmRuntimeDispatcher::last_log_messages` but callable without
/// a dispatcher instance.
#[doc(hidden)]
pub fn last_log_messages_for_test() -> Vec<(String, String)> {
    LAST_MODULE_LOG_MESSAGES.with(|c| c.borrow_mut().drain(..).collect())
}

/// Move the batched host-service records off a finished call's context into the
/// thread-local stash the layer/prepass `last_batch_calls` accessors drain.
///
/// Draining rather than cloning: the context is about to be consumed by
/// `into_data`, and the records must not be double-counted if a caller inspects
/// the returned context.
fn stash_batch_calls(ctx: &mut HostExecutionContext) {
    if ctx.batch_calls.is_empty() {
        return;
    }
    let calls: Vec<(String, u32)> = std::mem::take(&mut ctx.batch_calls);
    LAST_BATCH_CALLS.with(|c| c.borrow_mut().extend(calls));
}

/// Test-only accessor: drain the thread-local batch-call stash.
/// Mirrors `WasmRuntimeDispatcher::last_batch_calls` but callable without
/// a dispatcher instance.
#[doc(hidden)]
pub fn last_batch_calls_for_test() -> Vec<(String, u32)> {
    LAST_BATCH_CALLS.with(|c| c.borrow_mut().drain(..).collect())
}

/// Total fuel the guest burned during this call: budget minus what is left.
///
/// Returns `0` when the store's engine does not meter fuel — `get_fuel` errors
/// in that case, and "no sample" is the honest answer, matching how
/// `LAST_WASM_MEM_SAMPLE` reports `(0, 0)` for a component with no memory.
pub(crate) fn call_fuel_consumed<T>(store: &wasmtime::Store<T>) -> u64 {
    let remaining = store.get_fuel().unwrap_or(crate::instance::FUEL_BUDGET);
    crate::instance::FUEL_BUDGET.saturating_sub(remaining)
}

/// Move a finished layer/prepass call's profile marks and fuel total off the
/// store into the thread-local stashes `last_profile_marks` / `last_call_fuel`
/// drain. Draining rather than cloning, for the same reason as
/// [`stash_batch_calls`]: the context is about to be consumed by `into_data`.
fn stash_profile<T: LayerCallState>(store: &mut wasmtime::Store<T>) {
    LAST_CALL_FUEL.with(|c| c.set(call_fuel_consumed(store)));
    if store.data().ordinary().profile_marks().is_empty() {
        return;
    }
    let marks: Vec<crate::profiling::ProfileMark> =
        std::mem::take(&mut store.data_mut().ordinary_mut().profile_marks);
    LAST_PROFILE_MARKS.with(|c| c.borrow_mut().extend(marks));
}

/// Test-only accessor: drain the thread-local profile-mark stash.
/// Mirrors `WasmRuntimeDispatcher::last_profile_marks` but callable without
/// a dispatcher instance.
#[doc(hidden)]
pub fn last_profile_marks_for_test() -> Vec<crate::profiling::ProfileMark> {
    LAST_PROFILE_MARKS.with(|c| c.borrow_mut().drain(..).collect())
}

/// Build support-plan paint-layer data for dispatch contract tests.
#[doc(hidden)]
pub fn build_support_plan_layer_data_for_test(
    layer_index: u32,
    support_plan_ir: &slicer_ir::SupportPlanIR,
) -> PaintRegionLayerData {
    build_paint_layer_data_with_plan(None, layer_index, Some(support_plan_ir), false).0
}

/// Deconstruct a `HostExecutionContext` returned from `dispatch_layer_call` into
/// the per-stage [`slicer_ir::LayerStageCommit`] the runtime's `apply` consumes
/// (ADR-0020). Produces only plain IR values — no arena mutations. Returns
/// `Ok(None)` when the invocation committed nothing (empty guest output).
///
/// The deferred g-code groups carry **no** anchor: the producer has no arena and
/// cannot compute `ordered_entities.len()-1`, so `apply` stamps it. There is no
/// placeholder field to leak (the structural fix for the anchor bug). The
/// `Layer::Perimeters` seam injection is no longer flagged — it is implied by the
/// `Perimeters` variant and performed inside `apply`.
pub fn deconstruct_layer_ctx(
    stage_id: &str,
    module_id: &str,
    layer_index: u32,
    support_plan: Option<&slicer_ir::SupportPlanIR>,
    ctx: HostExecutionContext,
    authored: Option<&crate::marshal::AuthoredColoringContext>,
) -> Result<Option<slicer_ir::LayerStageCommit>, slicer_ir::LayerStageError> {
    // Forward module log messages to the host log facade before the ctx is consumed.
    forward_module_logs(module_id, &ctx.log_messages);

    use slicer_ir::LayerStageCommit;
    let mk_fatal = |what: &str, reason: String| slicer_ir::LayerStageError::FatalModule {
        stage_id: stage_id.to_string(),
        module_id: module_id.to_string(),
        message: format!("invalid {what} output: {reason}"),
    };

    match stage_id {
        "Layer::Infill" | "Layer::InfillPostProcess" => {
            let infill = &ctx.infill_output;
            let empty = infill.sparse_paths.is_empty()
                && infill.solid_paths.is_empty()
                && infill.ironing_paths.is_empty()
                && infill.raft_fill.is_empty()
                && infill.narrow_internal_solid_fill.is_empty();
            if empty && stage_id == "Layer::InfillPostProcess" {
                // The stage's contract is replace-with-complete-re-emit
                // (ADR-0028 §Amendment Change 3), so an invocation that ran and
                // re-emitted nothing has committed the EMPTY replacement set —
                // a verdict, not an absence. Returning `Ok(None)` here instead
                // preserved the prior `InfillIR` (the raw emitter envelope the
                // infill-linker had just clipped to nothing), the containment
                // hole localized by wayfinder ticket 35 and fixed by ticket 37.
                // The `Layer::Infill` merge semantics below are unaffected: for
                // that stage an empty output really is "no contribution".
                return Ok(Some(LayerStageCommit::InfillPostProcess(
                    crate::marshal::empty_infill_replacement(layer_index),
                )));
            }
            if empty {
                return Ok(None);
            }
            let ir = crate::marshal::convert_infill_output(infill, layer_index, authored)
                .map_err(|r| mk_fatal("infill", r))?;
            Ok(Some(if stage_id == "Layer::InfillPostProcess" {
                LayerStageCommit::InfillPostProcess(ir)
            } else {
                LayerStageCommit::Infill(ir)
            }))
        }
        "Layer::Support" | "Layer::SupportPostProcess" => {
            let support = &ctx.support_output;
            let anchored_events = if let Some(collection) = ctx.anchored_events.collection.as_ref()
            {
                for entity in &collection.events {
                    crate::marshal::validate_anchored_entity_geometry(entity)
                        .map_err(|reason| mk_fatal("anchored events", reason))?;
                }
                Some(vec![collection.clone()])
            } else {
                None
            };
            if support.support_paths.is_empty()
                && support.interface_paths.is_empty()
                && support.raft_paths.is_empty()
            {
                let Some(collections) = anchored_events else {
                    return Ok(None);
                };
                return Ok(Some(LayerStageCommit::AnchoredEvents(collections)));
            }
            let ir = crate::marshal::convert_support_output_with_plan(
                support,
                layer_index,
                support_plan,
            )
            .map_err(|r| mk_fatal("support", r))?;
            Ok(Some(match (stage_id, anchored_events) {
                ("Layer::SupportPostProcess", Some(anchored_events)) => {
                    LayerStageCommit::SupportPostProcessWithAnchoredEvents {
                        support: ir,
                        anchored_events,
                    }
                }
                ("Layer::SupportPostProcess", None) => LayerStageCommit::SupportPostProcess(ir),
                (_, Some(anchored_events)) => LayerStageCommit::SupportWithAnchoredEvents {
                    support: ir,
                    anchored_events,
                },
                (_, None) => LayerStageCommit::Support(ir),
            }))
        }
        "Layer::AnchoredEvents" => {
            let Some(collection) = ctx.anchored_events.collection.as_ref() else {
                return Ok(None);
            };
            for entity in &collection.events {
                crate::marshal::validate_anchored_entity_geometry(entity)
                    .map_err(|reason| mk_fatal("anchored events", reason))?;
            }
            Ok(Some(LayerStageCommit::AnchoredEvents(vec![
                collection.clone()
            ])))
        }
        "Layer::Perimeters" => {
            let perimeter = &ctx.perimeter_output;
            // Same emptiness rule as the native commit
            // (`commit_native_layer_response`): rotated loops are output.
            let has_any_output = !perimeter.wall_loops.is_empty()
                || !perimeter.rotated_wall_loops.is_empty()
                || !perimeter.infill_areas.is_empty()
                || !perimeter.seam_candidates.is_empty();
            if !has_any_output {
                return Ok(None);
            }
            let ir = crate::marshal::convert_perimeter_output(perimeter, layer_index)
                .map_err(|r| mk_fatal("perimeter", r))?;
            Ok(Some(LayerStageCommit::Perimeters(ir)))
        }
        "Layer::PerimetersPostProcess" => {
            // Post-process always commits for its stage: even an empty output
            // re-partitions the existing perimeter (apply's `(None, Some)` arm).
            let perimeter = &ctx.perimeter_output;
            let has_any_output = !perimeter.wall_loops.is_empty()
                || !perimeter.rotated_wall_loops.is_empty()
                || !perimeter.infill_areas.is_empty()
                || !perimeter.seam_candidates.is_empty();
            let ir = if has_any_output {
                Some(
                    crate::marshal::convert_perimeter_output(perimeter, layer_index)
                        .map_err(|r| mk_fatal("perimeter", r))?,
                )
            } else {
                None
            };
            Ok(Some(LayerStageCommit::PerimetersPostProcess(ir)))
        }
        "Layer::PathOptimization" => {
            // The deferred groups carry no anchor — `apply` stamps the real
            // end-of-layer value from arena state (ADR-0020). `tool_changes`
            // keep their guest-provided `after_entity_index`.
            let mut commit = slicer_ir::PathOptimizationCommit::default();
            use host::GcodeCommandCollected;
            for (i, cmd) in ctx.gcode_output.commands.iter().enumerate() {
                match cmd {
                    GcodeCommandCollected::ToolChange {
                        after_entity_index,
                        from_tool,
                        to_tool,
                    } => {
                        commit.tool_changes.push(slicer_ir::ToolChange {
                            after_entity_index: *after_entity_index,
                            from_tool: *from_tool,
                            to_tool: *to_tool,
                        });
                    }
                    GcodeCommandCollected::Comment(text) => {
                        commit
                            .annotations
                            .push(slicer_ir::LayerAnnotationKind::Comment(text.clone()));
                    }
                    GcodeCommandCollected::Raw(text) => {
                        commit
                            .annotations
                            .push(slicer_ir::LayerAnnotationKind::Raw(text.clone()));
                    }
                    GcodeCommandCollected::Move(cmd) => {
                        commit.travel_moves.push(slicer_ir::TravelMoveDest {
                            x: cmd.x,
                            y: cmd.y,
                            z: cmd.z,
                            f: cmd.f,
                        });
                    }
                    GcodeCommandCollected::ZHop { hop_height, .. } => {
                        if !hop_height.is_finite() || *hop_height <= 0.0 {
                            return Err(slicer_ir::LayerStageError::FatalModule {
                                stage_id: stage_id.to_string(),
                                module_id: module_id.to_string(),
                                message: format!(
                                    "Layer::PathOptimization push-z-hop call {i} rejected: \
                                     hop-height={hop_height} is not finite and strictly positive"
                                ),
                            });
                        }
                        commit.z_hops.push(*hop_height);
                    }
                    GcodeCommandCollected::Retract {
                        length,
                        speed,
                        mode,
                    } => {
                        commit.retracts.push(slicer_ir::RetractSpec {
                            length: *length,
                            speed: *speed,
                            is_unretract: false,
                            mode: *mode,
                        });
                    }
                    GcodeCommandCollected::Unretract {
                        length,
                        speed,
                        mode,
                    } => {
                        commit.retracts.push(slicer_ir::RetractSpec {
                            length: *length,
                            speed: *speed,
                            is_unretract: true,
                            mode: *mode,
                        });
                    }
                    other => {
                        return Err(slicer_ir::LayerStageError::FatalModule {
                            stage_id: stage_id.to_string(),
                            module_id: module_id.to_string(),
                            message: format!(
                                "Layer::PathOptimization guest emitted unsupported GCode command at index {i} ({:?}); \
                                 accepted overrides: tool-change/comment/raw/z-hop/retract/unretract/move",
                                std::mem::discriminant(other)
                            ),
                        });
                    }
                }
            }
            commit.order_proposal = ctx.layer_collection_proposal().cloned();
            Ok(Some(LayerStageCommit::PathOptimization(commit)))
        }
        _ => Ok(None),
    }
}

// ── Finalization pushes applier ────────────────────────────────────────────────

/// Apply a `FinalizationBuilderPush` stream to the mutable `layers` collection.
///
/// Mirrors the loop in the original `FinalizationStageRunner::run_stage` from
/// `slicer-runtime::dispatch`. Now lives in `slicer-wasm-host` because
/// `FinalizationBuilderPush` is a wasm-host-internal type. The runtime-side
/// `FinalizationStageRunner` impl calls this and applies the result to `layers`.
pub fn apply_finalization_pushes(
    stage_id: &StageId,
    module_id: &str,
    pushes: Vec<host::FinalizationBuilderPush>,
    layers: &mut Vec<LayerCollectionIR>,
) -> Result<slicer_ir::FinalizationOutput, slicer_ir::FinalizationError> {
    use slicer_sdk::traits::{FinalizationOutputBuilder, SyntheticLayerData};

    let mut sdk_builder = FinalizationOutputBuilder::new();
    let mut legacy_synthetic_layers: Vec<(f32, Vec<slicer_ir::ExtrusionPath3D>)> = Vec::new();
    let push_count = pushes.len();
    // A stream of annotations plus append-only entity pushes has no fallible
    // merge op: annotations only need every target layer to exist, priority
    // pushes cannot fail, and the order-lock pass is guarded below. Such a
    // stream can be applied to the stage-local working copy without the
    // whole-print rollback clone.
    let infallible_stream = {
        let known_layers: std::collections::HashSet<u32> =
            layers.iter().map(|l| l.global_layer_index).collect();
        pushes.iter().all(|push| match push {
            host::FinalizationBuilderPush::Annotation(layer_index, _) => {
                known_layers.contains(layer_index)
            }
            host::FinalizationBuilderPush::EntityToLayer { .. }
            | host::FinalizationBuilderPush::EntityToLayerWithPriority { .. } => true,
            _ => false,
        })
    };

    for push in pushes {
        match push {
            host::FinalizationBuilderPush::EntityToLayer {
                layer_index,
                path,
                tool_index,
                region_key,
            } => {
                sdk_builder
                    .push_entity_to_layer(layer_index, path, tool_index, region_key)
                    .unwrap_or_else(|e| {
                        log::warn!("finalization: push_entity_to_layer rejected: {e}")
                    });
            }
            host::FinalizationBuilderPush::EntityToLayerWithPriority {
                layer_index,
                path,
                tool_index,
                region_key,
                priority,
            } => {
                sdk_builder
                    .push_entity_with_priority(layer_index, path, tool_index, region_key, priority)
                    .unwrap_or_else(|e| {
                        log::warn!("finalization: push_entity_with_priority rejected: {e}")
                    });
            }
            host::FinalizationBuilderPush::ModifyEntity {
                layer_index,
                entity_id,
                mutation,
            } => {
                let sdk_mutation = match mutation {
                    host::WitEntityMutation::SetSpeedFactor(v) => EntityMutation::SetSpeedFactor(v),
                    host::WitEntityMutation::SetFlowFactor(v) => EntityMutation::SetFlowFactor(v),
                    host::WitEntityMutation::SetPathPoints(v) => EntityMutation::SetPathPoints(
                        v.into_iter()
                            .map(|pt| slicer_ir::Point3WithWidth {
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
                    host::WitEntityMutation::SetContouredPathPoints(v) => {
                        EntityMutation::SetContouredPathPoints(
                            v.into_iter()
                                .map(|pt| slicer_ir::Point3WithWidth {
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
                        )
                    }
                    host::WitEntityMutation::SetPointSpeedFactors(v) => {
                        EntityMutation::SetPointSpeedFactors(v)
                    }
                };
                sdk_builder
                    .modify_entity(layer_index, entity_id, sdk_mutation)
                    .unwrap_or_else(|e| log::warn!("finalization: modify_entity rejected: {e}"));
            }
            host::FinalizationBuilderPush::SortLayerBy { layer_index, key } => {
                let sdk_key = match key {
                    host::WitSortKey::ByPriorityAndEntityId => SortKey::ByPriorityAndEntityId,
                    host::WitSortKey::ByEntityId => SortKey::ByEntityId,
                    host::WitSortKey::ByObjectIdThenPriority => SortKey::ByObjectIdThenPriority,
                };
                sdk_builder
                    .sort_layer_by(layer_index, sdk_key)
                    .unwrap_or_else(|e| log::warn!("finalization: sort_layer_by rejected: {e}"));
            }
            host::FinalizationBuilderPush::InsertSyntheticLayerAfter { idx, z, paths } => {
                sdk_builder
                    .insert_synthetic_layer_after(idx, SyntheticLayerData { z, paths })
                    .unwrap_or_else(|e| {
                        log::warn!("finalization: insert_synthetic_layer_after rejected: {e}")
                    });
            }
            host::FinalizationBuilderPush::SyntheticLayer { z, paths } => {
                legacy_synthetic_layers.push((z, paths));
            }
            host::FinalizationBuilderPush::InsertEntityAt {
                layer_index,
                position,
                path,
                tool_index,
                region_key,
            } => {
                sdk_builder
                    .insert_entity_at(layer_index, position, path, tool_index, region_key)
                    .unwrap_or_else(|e| log::warn!("finalization: insert_entity_at rejected: {e}"));
            }
            host::FinalizationBuilderPush::SetEntityOrder { layer_index, items } => {
                sdk_builder
                    .set_entity_order(layer_index, items)
                    .unwrap_or_else(|e| log::warn!("finalization: set_entity_order rejected: {e}"));
            }
            host::FinalizationBuilderPush::Annotation(layer_index, annotation) => {
                // Ticket 47: the WASM annotation relay lands in the same
                // merge the native leg's `apply_to` performs, so the two
                // transports commit identical annotation streams.
                sdk_builder
                    .push_annotation(layer_index, annotation)
                    .unwrap_or_else(|e| log::warn!("finalization: push_annotation rejected: {e}"));
            }
            host::FinalizationBuilderPush::PointAnnotation(layer_index, point_annotation) => {
                // Packet 62 (ADR-0080): mid-path point annotation relay, in
                // the same push order the native leg records through the SDK.
                sdk_builder
                    .push_point_annotation(
                        layer_index,
                        point_annotation.entity_id,
                        point_annotation.point_index,
                        point_annotation.kind,
                    )
                    .unwrap_or_else(|e| {
                        log::warn!("finalization: push_point_annotation rejected: {e}")
                    });
            }
        }
    }

    // Empty-push fast path: with no recorded pushes the merge mutates nothing
    // except the final order-lock globalisation pass. When every tag is already
    // global (and valid), that pass writes nothing either, so `apply_to` would
    // be a true no-op and the whole-print rollback clone can be skipped.
    let lock_remap_noop = order_lock_remap_is_noop(layers);
    if push_count == 0 && lock_remap_noop {
        return Ok(slicer_ir::FinalizationOutput::Success);
    }

    // Append-only fast path: `apply_to` can only append annotations/entities and
    // sort touched layers here (no fallible merge op), and the order-lock pass is
    // a proven no-op, so applying directly to the stage-local working copy is
    // infallible and needs no rollback clone. Streams with modify/sort/insert/
    // synthetic ops keep the clone that
    // `malformed_finalization_merge_rolls_back_prior_entity_push_on_both_transports`
    // pins.
    if infallible_stream && lock_remap_noop {
        sdk_builder.apply_to(layers).map_err(|error| {
            slicer_ir::FinalizationError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module_id.to_string(),
                message: format!("finalization merge failed: {error}"),
            }
        })?;
        return Ok(slicer_ir::FinalizationOutput::Success);
    }

    let mut candidate = layers.clone();
    sdk_builder.apply_to(&mut candidate).map_err(|error| {
        slicer_ir::FinalizationError::FatalModule {
            stage_id: stage_id.clone(),
            module_id: module_id.to_string(),
            message: format!("finalization merge failed: {error}"),
        }
    })?;

    // AC-12/13: drain legacy synthetic layers through the shared helper.
    // Entity IDs allocate above the collection-wide max; the helper rejects
    // order_lock-bearing paths (AC-18) and overflow (AC-12) before mutation.
    if !legacy_synthetic_layers.is_empty() {
        let max_entity_id = candidate
            .iter()
            .flat_map(|l| l.ordered_entities.iter().map(|e| e.entity_id))
            .max()
            .unwrap_or(0);
        crate::finalization_drain::append_legacy_synthetic_layers(
            &mut candidate,
            &legacy_synthetic_layers,
            max_entity_id,
        )
        .map_err(|error| slicer_ir::FinalizationError::FatalModule {
            stage_id: stage_id.clone(),
            module_id: module_id.to_string(),
            message: format!("finalization merge failed: {error}"),
        })?;
    }

    *layers = candidate;
    Ok(slicer_ir::FinalizationOutput::Success)
}

/// True when the finalization merge's order-lock pass would write nothing.
///
/// Mirrors the tag walk at the end of `FinalizationOutputBuilder::apply_to`:
/// local tags (`GLOBAL_BIT` clear) are always rewritten, and global tags at or
/// above the next free global tag are rejected. A stream that passes this check
/// with no pushes has an empty merge that is a true no-op.
fn order_lock_remap_is_noop(layers: &[LayerCollectionIR]) -> bool {
    const GLOBAL_BIT: u64 = 1 << 63;
    let next_global = layers
        .iter()
        .flat_map(|layer| layer.ordered_entities.iter())
        .filter_map(|entity| entity.path.order_lock)
        .filter(|tag| tag & GLOBAL_BIT != 0)
        .map(|tag| tag & !GLOBAL_BIT)
        .max()
        .map_or(0, |max| max + 1);
    for entity in layers
        .iter()
        .flat_map(|layer| layer.ordered_entities.iter())
    {
        match entity.path.order_lock {
            None => {}
            Some(tag) if tag & GLOBAL_BIT == 0 => return false,
            Some(tag) if tag >= GLOBAL_BIT | next_global => return false,
            Some(_) => {}
        }
    }
    true
}

// ============================================================================
// WIT `module-error.fatal` continuation witness (finalization wasm leg)
// ============================================================================

#[cfg(test)]
mod fatal_policy_tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use slicer_ir::{ConfigValue, ConfigView, LayerCollectionIR, MeshIR, StageId};

    use super::*;
    use crate::instance::{WasmComponent, WasmEngine};
    use crate::pool::WasmInstancePool;

    fn guest_component(engine: &WasmEngine, name: &str) -> Arc<WasmComponent> {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test-guests")
            .join(format!("{name}.component.wasm"));
        let bytes = std::fs::read(&path).unwrap_or_else(|e| {
            panic!(
                "read {} ({e}); run `cargo xtask build-guests`",
                path.display()
            )
        });
        Arc::new(
            engine
                .compile_component(&bytes)
                .unwrap_or_else(|e| panic!("compile {}: {e}", path.display())),
        )
    }

    fn config_with_int(key: &str, value: i64) -> ConfigView {
        ConfigView::from_map(HashMap::from([(key.to_string(), ConfigValue::Int(value))]))
    }

    fn dispatch_finalization(
        dispatcher: &WasmRuntimeDispatcher,
        component: &Arc<WasmComponent>,
        config: ConfigView,
    ) -> Result<Vec<host::FinalizationBuilderPush>, DispatchError> {
        let stage: StageId = "PostPass::LayerFinalization".to_string();
        let mut layers = vec![LayerCollectionIR::default()];
        dispatcher.dispatch_finalization_call(
            &stage,
            "com.test.sdk-finalization-fatal-policy",
            Some(component),
            &WasmInstancePool::placeholder(),
            &config,
            Arc::new(MeshIR::default()),
            None,
            &mut layers,
            &[],
        )
    }

    /// Positive control: with no error key the guest injects its per-layer
    /// witness entity. This makes the empty-push assertion below falsifiable —
    /// an empty result means the module produced nothing, not that the guest
    /// never ran.
    // test-quality: real typed guest witness; the control pins that the guest
    // actually injects output so the non-fatal "no injected output" arm means
    // something.
    #[test]
    fn finalization_guest_injects_output_without_error_config() {
        let engine = WasmEngine::new();
        let component = guest_component(&engine, "sdk-finalization-guest");
        let dispatcher = WasmRuntimeDispatcher::new(Arc::new(engine));

        let pushes = dispatch_finalization(&dispatcher, &component, ConfigView::new())
            .expect("control run must succeed through the typed guest");
        assert!(
            !pushes.is_empty(),
            "control: the guest must inject its per-layer witness entity"
        );
    }

    /// `common.wit`'s `module-error.fatal` doc + `slicer-sdk` `error.rs`:
    /// `fatal = false` is "host logs and continues". The dispatch must return
    /// Ok with no module-injected output instead of escalating the error.
    // test-quality: pins the WIT `module-error.fatal` continuation contract at
    // the finalization wasm dispatch site with a real typed guest witness.
    #[test]
    fn finalization_dispatch_continues_on_non_fatal_module_error() {
        let engine = WasmEngine::new();
        let component = guest_component(&engine, "sdk-finalization-guest");
        let dispatcher = WasmRuntimeDispatcher::new(Arc::new(engine));

        let pushes = dispatch_finalization(
            &dispatcher,
            &component,
            config_with_int("intentional_non_fatal_error_code", 0x51),
        )
        .expect("fatal=false must continue the finalization stage, not fail it");
        assert!(
            pushes.is_empty(),
            "continuation must not inject module output; got {pushes:?}"
        );
    }

    /// Negative control for the witness above: the same guest on the fatal
    /// key must still fail, so the continuation assertion cannot pass by the
    /// typed error never being raised.
    // test-quality: pins that the new non-fatal arm does not swallow fatal
    // errors on the same dispatch site and the same guest.
    #[test]
    fn finalization_dispatch_still_fails_on_fatal_module_error() {
        let engine = WasmEngine::new();
        let component = guest_component(&engine, "sdk-finalization-guest");
        let dispatcher = WasmRuntimeDispatcher::new(Arc::new(engine));

        let error = dispatch_finalization(
            &dispatcher,
            &component,
            config_with_int("intentional_error_code", 0x52),
        )
        .expect_err("fatal=true must fail the finalization stage");
        assert!(
            error.reason.contains("fatal=true"),
            "fatal error must surface the typed fatal flag: {error}"
        );
        assert!(
            error.reason.contains("82"),
            "fatal error must carry the guest code 0x52 (82): {error}"
        );
    }
}

#[cfg(test)]
mod wall_source_region_id_tests {
    use super::*;

    // PIN, not a red-first driver: the modifier arm already precedes the paint
    // arm today, so this test is green before and after the step-7 change. It
    // exists because the paint arm now returns `None` for a namespace-marked id
    // (`slicer_ir::paint_variant_base_region_id`), which makes the arm ordering
    // load-bearing: an inverted ordering would route a modifier id through the
    // paint arm and lose the parent (`None` instead of `Some(parent)`).
    #[test]
    fn wall_source_region_id_reads_the_modifier_arm_before_the_paint_arm() {
        let parent = 11_000_003u64;
        let child_id = slicer_ir::modifier_sub_region_id(parent, "model", &[]);
        let region = slicer_ir::SlicedRegion {
            object_id: "model".to_string(),
            region_id: child_id,
            variant_chain: vec![("material".into(), slicer_ir::PaintValue::ToolIndex(2))],
            ..Default::default()
        };
        // The modifier arm wins even with a non-empty variant chain: the exact
        // parent id, not the paint arm's `None` (or a bare-division quotient).
        assert_eq!(wall_source_region_id(false, &region), Some(parent));
        assert_eq!(
            wall_source_region_id(false, &region),
            slicer_ir::modifier_base_region_id(child_id),
        );
    }
}
