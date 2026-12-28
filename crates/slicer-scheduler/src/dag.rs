//! Intra-stage DAG construction contracts.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use slicer_ir::{ModuleId, SemVer, StageId};

use crate::instrumentation::EdgeReason;
use crate::manifest::LoadedModule;
use crate::validation::SchedulerError;

// ---------------------------------------------------------------------------
// Producer trait — smallest projection all DAG validators and CLI commands need
// ---------------------------------------------------------------------------

/// Uniform projection over anything that behaves like a scheduled module:
/// either a WASM [`LoadedModule`] or a compile-time [`BuiltinProducer`].
///
/// The 12-method surface is locked; do not add methods without a spec change.
pub trait Producer {
    /// Reverse-domain module identifier.
    fn id(&self) -> &str;
    /// Canonical scheduler stage identifier.
    fn stage(&self) -> &str;
    /// Declared IR write paths.
    fn ir_writes(&self) -> &[String];
    /// Declared IR read paths.
    fn ir_reads(&self) -> &[String];
    /// Claims held by this producer.
    fn claims_holds(&self) -> &[String];
    /// Claims required from peer producers.
    fn claims_requires(&self) -> &[String];
    /// Explicit peer-module dependencies.
    fn requires_modules(&self) -> &[String];
    /// Soft same-stage `after` ordering declarations.
    fn after(&self) -> &[String] {
        &[]
    }
    /// Soft same-stage `before` ordering declarations.
    fn before(&self) -> &[String] {
        &[]
    }
    /// Deterministic tie-break among modules with no edge between them.
    fn priority(&self) -> u32 {
        0
    }
    /// Inclusive minimum IR schema version accepted.
    fn min_ir_schema(&self) -> SemVer;
    /// Exclusive maximum IR schema version accepted; `None` means no upper
    /// bound (an in-process `LoadedModule` builder that never set one).
    fn max_ir_schema(&self) -> Option<SemVer>;
}

// LoadedModule already stores Vec<String> for all list fields — zero allocation.
// Implemented on the value type so `&LoadedModule` coerces to `&dyn Producer`.
impl Producer for LoadedModule {
    fn id(&self) -> &str {
        &self.id
    }
    fn stage(&self) -> &str {
        &self.stage
    }
    fn ir_writes(&self) -> &[String] {
        &self.ir_writes
    }
    fn ir_reads(&self) -> &[String] {
        &self.ir_reads
    }
    fn claims_holds(&self) -> &[String] {
        &self.claims
    }
    fn claims_requires(&self) -> &[String] {
        &self.requires_claims
    }
    fn requires_modules(&self) -> &[String] {
        &self.requires_modules
    }
    fn after(&self) -> &[String] {
        &self.after
    }
    fn before(&self) -> &[String] {
        &self.before
    }
    fn priority(&self) -> u32 {
        self.priority
    }
    fn min_ir_schema(&self) -> SemVer {
        self.min_ir_schema
    }
    fn max_ir_schema(&self) -> Option<SemVer> {
        self.max_ir_schema
    }
}

// ---------------------------------------------------------------------------
// BuiltinProducer — compile-time-declarable record for built-in pipeline steps
// ---------------------------------------------------------------------------

/// Compile-time-declarable record representing a built-in (non-WASM) pipeline
/// step. Fields use `&'static str` / `&'static [&'static str]` so instances
/// can be expressed as `const`.
///
/// `Producer` methods that return `&[String]` are backed by a per-instance
/// `OnceLock<Vec<String>>` cache (allocated once on first call; BuiltinProducer
/// instances are per-process singletons so this is acceptable).
pub struct BuiltinProducer {
    /// Reverse-domain module identifier.
    pub id: &'static str,
    /// Canonical scheduler stage identifier.
    pub stage: &'static str,
    /// Declared IR write paths.
    pub ir_writes: &'static [&'static str],
    /// Declared IR read paths.
    pub ir_reads: &'static [&'static str],
    /// Claims held by this producer.
    pub claims_holds: &'static [&'static str],
    /// Claims required from peer producers.
    pub claims_requires: &'static [&'static str],
    /// Explicit peer-module dependencies.
    pub requires_modules: &'static [&'static str],
    /// Inclusive minimum IR schema version.
    pub min_ir_schema: SemVer,
    /// Exclusive maximum IR schema version.
    pub max_ir_schema: SemVer,
    // OnceLock caches — one per list field that the trait returns as &[String].
    #[doc(hidden)]
    pub _cache_ir_writes: OnceLock<Vec<String>>,
    #[doc(hidden)]
    pub _cache_ir_reads: OnceLock<Vec<String>>,
    #[doc(hidden)]
    pub _cache_claims_holds: OnceLock<Vec<String>>,
    #[doc(hidden)]
    pub _cache_claims_requires: OnceLock<Vec<String>>,
    #[doc(hidden)]
    pub _cache_requires_modules: OnceLock<Vec<String>>,
}

// Implemented on the value type so `&BuiltinProducer` coerces to `&dyn Producer`.
// The OnceLock caches are initialised lazily on first call and are safe to
// share across threads because `OnceLock::get_or_init` is thread-safe.
impl Producer for BuiltinProducer {
    fn id(&self) -> &str {
        self.id
    }
    fn stage(&self) -> &str {
        self.stage
    }
    fn ir_writes(&self) -> &[String] {
        self._cache_ir_writes
            .get_or_init(|| self.ir_writes.iter().map(|s| s.to_string()).collect())
    }
    fn ir_reads(&self) -> &[String] {
        self._cache_ir_reads
            .get_or_init(|| self.ir_reads.iter().map(|s| s.to_string()).collect())
    }
    fn claims_holds(&self) -> &[String] {
        self._cache_claims_holds
            .get_or_init(|| self.claims_holds.iter().map(|s| s.to_string()).collect())
    }
    fn claims_requires(&self) -> &[String] {
        self._cache_claims_requires
            .get_or_init(|| self.claims_requires.iter().map(|s| s.to_string()).collect())
    }
    fn requires_modules(&self) -> &[String] {
        self._cache_requires_modules.get_or_init(|| {
            self.requires_modules
                .iter()
                .map(|s| s.to_string())
                .collect()
        })
    }
    fn min_ir_schema(&self) -> SemVer {
        self.min_ir_schema
    }
    fn max_ir_schema(&self) -> Option<SemVer> {
        // BuiltinProducer always declares an explicit bound at compile time.
        Some(self.max_ir_schema)
    }
}

/// One outgoing edge from a [`ModuleNode`]: the downstream module plus
/// every reason the scheduler had to place it after the source.
///
/// Each `(from, to)` pair appears at most once in [`ModuleNode::edges_to`];
/// multiple reasons (e.g. an IR write/read overlap plus an explicit
/// `requires_modules`) accumulate into `reasons`. Consumers that only need
/// the topology (in-degree, reachability) read `edge.to`; consumers that
/// need to explain ordering (the slicer report) read both fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeTo {
    /// Downstream module that must run after the source.
    pub to: ModuleId,
    /// Non-empty list of distinct reasons this edge exists.
    pub reasons: Vec<EdgeReason>,
}

/// One module node in an intra-stage dependency graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleNode {
    /// Deterministic node identity derived from `LoadedModule.id`.
    pub module_id: ModuleId,
    /// Declared IR read paths copied from the module manifest.
    pub ir_reads: Vec<String>,
    /// Declared IR write paths copied from the module manifest.
    pub ir_writes: Vec<String>,
    /// Deterministic tie-break among modules with no edge between them
    /// (`module.priority`; lower runs first).
    pub priority: u32,
    /// Outgoing edges to downstream modules in the same stage, each carrying
    /// the reasons it exists. Sorted by `to` for deterministic traversal.
    pub edges_to: Vec<EdgeTo>,
}

/// How the synthetic `IrWriteRead` edge builders treat two same-stage modules
/// that each read and write the same IR path (a mutual read-modify-write pair).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedPathPolicy {
    /// Ordinary stages emit the per-direction `IrWriteRead` edge, so a mutual
    /// pair produces a 2-cycle that `validate_cycles` reports.
    Strict,
    /// `PrePass::SliceTransform` / `PrePass::SlicePostProcess` /
    /// `Layer::SupportPostProcess` / `Layer::InfillPostProcess`: emit no
    /// synthetic edge for a mutual pair. The serial order comes from
    /// `requires` / `after` / `before` edges plus the `(priority, module id)`
    /// tie-break, so a transitive soft-order chain with inverted priorities
    /// does not gain a spurious back-edge.
    ///
    /// `Layer::InfillPostProcess` is the packet-63 addition: `infill-linker`
    /// and `infill-gap-fill` both read and write `InfillIR`, and the ordering
    /// comes from `infill-gap-fill`'s `compatibility.after`. See ADR-0077
    /// §Amendment.
    SoftOrdered,
    /// `PostPass::GCodePostProcess` / `PostPass::TextPostProcess`: emit one
    /// directed chain edge instead of a mutual pair, core modules first, then
    /// lexical by module id.
    CoreFirst,
}

/// The one stage table for shared-path handling.
///
/// Returns the [`SharedPathPolicy`] for `stage`. This is the single place the
/// shared-path stages are named: `build_intra_stage_dag`,
/// `build_global_dag`, `compute_serial_edges_for_stage` and the runtime
/// serial-edge mirror all consult it instead of keeping their own stage lists.
pub fn shared_path_policy(stage: &str) -> SharedPathPolicy {
    match stage {
        "PrePass::SliceTransform"
        | "PrePass::SlicePostProcess"
        | "Layer::SupportPostProcess"
        | "Layer::InfillPostProcess" => SharedPathPolicy::SoftOrdered,
        "PostPass::GCodePostProcess" | "PostPass::TextPostProcess" => SharedPathPolicy::CoreFirst,
        _ => SharedPathPolicy::Strict,
    }
}

/// True for stages whose modules may read-modify-write one shared IR path
/// without a synthetic `IrWriteRead` cycle between them.
///
/// This is the gate every `IrWriteRead` edge builder consults before applying
/// a shared-path policy; a `false` result keeps the ordinary per-direction
/// edge rule.
pub fn stage_allows_shared_path_chain(stage: &str) -> bool {
    shared_path_policy(stage) != SharedPathPolicy::Strict
}

/// True for the soft-ordered mutator stages — the two PrePass slice mutators
/// (`PrePass::SliceTransform`, `PrePass::SlicePostProcess`),
/// `Layer::SupportPostProcess` and `Layer::InfillPostProcess` — whose mutual
/// read-modify-write pairs are ordered by `requires` / `after` / `before`
/// edges and the `(priority, module id)` tie-break rather than by a synthetic
/// `IrWriteRead` edge.
pub fn is_soft_ordered_mutator_stage(stage: &str) -> bool {
    shared_path_policy(stage) == SharedPathPolicy::SoftOrdered
}

/// True when a synthetic `IrWriteRead` edge from `writer` to `reader` should
/// be emitted for a mutual read-modify-write pair on a shared-path stage.
///
/// Callers gate on [`stage_allows_shared_path_chain`] first. `SoftOrdered`
/// stages suppress both directions; `CoreFirst` stages keep exactly one
/// direction, core module first and then lexical by module id. `Strict`
/// returns `true` so the ordinary per-direction rule stays the default.
pub fn shared_path_chain_emits(stage: &str, writer: &str, reader: &str) -> bool {
    match shared_path_policy(stage) {
        SharedPathPolicy::Strict => true,
        SharedPathPolicy::SoftOrdered => false,
        SharedPathPolicy::CoreFirst => {
            let writer_is_core = writer.starts_with("com.core.");
            let reader_is_core = reader.starts_with("com.core.");
            match (writer_is_core, reader_is_core) {
                (true, false) => true,
                (false, true) => false,
                _ => writer < reader,
            }
        }
    }
}

/// True when the two modules of an intra-stage pair are already ordered by a
/// manifest soft-order declaration (`compatibility.before` on either side, in
/// either direction).
///
/// A shared-path stage synthesises an `IrWriteRead` chain edge for a mutual
/// read-modify-write pair so the pair has a deterministic order. When the
/// manifests already declare that order, the synthetic edge must not be
/// emitted: on a `CoreFirst` stage the lexical tie-break can point the opposite
/// way from the declaration (`com.core.machine-gcode-emit` sorts before
/// `com.core.pressure-equalizer`, which declares
/// `before = ["com.core.machine-gcode-emit"]`), and the two edges together are
/// a 2-cycle that `validate_cycles` reports as `CyclicDependency`.
pub fn soft_order_declares_pair(
    writer: &str,
    writer_before: &[ModuleId],
    writer_after: &[ModuleId],
    reader: &str,
    reader_before: &[ModuleId],
    reader_after: &[ModuleId],
) -> bool {
    writer_before.iter().any(|id| id == reader)
        || writer_after.iter().any(|id| id == reader)
        || reader_before.iter().any(|id| id == writer)
        || reader_after.iter().any(|id| id == writer)
}

/// One cross-stage serial edge between two modules anywhere in the
/// discovered module set.
///
/// Returned by [`build_global_dag`] so `dag depends` can show edges that
/// cross stage boundaries (e.g. `Layer::Infill` → `PostPass::GCodeEmit` via
/// an `InfillIR.regions[].paths` write/read overlap).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalEdge {
    /// Upstream module — runs first.
    pub from: ModuleId,
    /// Stage that `from` belongs to.
    pub from_stage: StageId,
    /// Downstream module — runs after `from`.
    pub to: ModuleId,
    /// Stage that `to` belongs to.
    pub to_stage: StageId,
    /// Why the scheduler placed `from` before `to`.
    pub reason: EdgeReason,
}

/// Apply the same `IrWriteRead` + `ExplicitRequires` edge rules as
/// [`build_intra_stage_dag`] across all producers without a stage filter.
/// Returns every edge with `(from_stage, to_stage)` populated so callers can
/// identify stage-boundary crossings.
///
/// A same-stage mutual read-modify-write pair follows
/// [`shared_path_policy`], exactly as the intra-stage builder does.
///
/// Sort order is deterministic: by `(from, to, reason_tag, writer_path)`,
/// matching `compute_serial_edges_for_stage`.
pub fn build_global_dag(producers: &[&dyn Producer]) -> Vec<GlobalEdge> {
    let mut edges: Vec<GlobalEdge> = Vec::new();
    for writer in producers {
        for reader in producers {
            if writer.id() == reader.id() {
                continue;
            }
            let mutual_rmw_on_shared_path_stage =
                writer.stage() == reader.stage() && stage_allows_shared_path_chain(writer.stage());
            for written_path in writer.ir_writes() {
                if reader.ir_reads().contains(written_path) {
                    let mutual = reader.ir_writes().contains(written_path)
                        && writer.ir_reads().contains(written_path);
                    if mutual
                        && mutual_rmw_on_shared_path_stage
                        && (soft_order_declares_pair(
                            writer.id(),
                            writer.before(),
                            writer.after(),
                            reader.id(),
                            reader.before(),
                            reader.after(),
                        ) || !shared_path_chain_emits(writer.stage(), writer.id(), reader.id()))
                    {
                        continue;
                    }
                    edges.push(GlobalEdge {
                        from: writer.id().to_string(),
                        from_stage: writer.stage().to_string(),
                        to: reader.id().to_string(),
                        to_stage: reader.stage().to_string(),
                        reason: EdgeReason::IrWriteRead {
                            writer_path: written_path.clone(),
                        },
                    });
                }
            }
        }
    }
    for producer in producers {
        for required in producer.requires_modules() {
            if let Some(req) = producers.iter().find(|p| p.id() == required.as_str()) {
                edges.push(GlobalEdge {
                    from: req.id().to_string(),
                    from_stage: req.stage().to_string(),
                    to: producer.id().to_string(),
                    to_stage: producer.stage().to_string(),
                    reason: EdgeReason::ExplicitRequires,
                });
            }
        }
        for after in producer.after() {
            if let Some(peer) = producers
                .iter()
                .find(|p| p.id() == after.as_str() && p.stage() == producer.stage())
            {
                edges.push(GlobalEdge {
                    from: peer.id().to_string(),
                    from_stage: peer.stage().to_string(),
                    to: producer.id().to_string(),
                    to_stage: producer.stage().to_string(),
                    reason: EdgeReason::SoftOrdering {
                        declaration: String::from("after"),
                    },
                });
            }
        }
        for before in producer.before() {
            if let Some(peer) = producers
                .iter()
                .find(|p| p.id() == before.as_str() && p.stage() == producer.stage())
            {
                edges.push(GlobalEdge {
                    from: producer.id().to_string(),
                    from_stage: producer.stage().to_string(),
                    to: peer.id().to_string(),
                    to_stage: peer.stage().to_string(),
                    reason: EdgeReason::SoftOrdering {
                        declaration: String::from("before"),
                    },
                });
            }
        }
    }
    edges.sort_by(|a, b| {
        let a_tag = reason_tag(&a.reason);
        let b_tag = reason_tag(&b.reason);
        a.from
            .cmp(&b.from)
            .then_with(|| a.to.cmp(&b.to))
            .then_with(|| a_tag.cmp(&b_tag))
            .then_with(|| match (&a.reason, &b.reason) {
                (
                    EdgeReason::IrWriteRead { writer_path: ap },
                    EdgeReason::IrWriteRead { writer_path: bp },
                ) => ap.cmp(bp),
                _ => std::cmp::Ordering::Equal,
            })
    });
    edges
}

fn reason_tag(reason: &EdgeReason) -> u8 {
    match reason {
        EdgeReason::IrWriteRead { .. } => 0,
        EdgeReason::ExplicitRequires => 1,
        EdgeReason::SoftOrdering { .. } => 2,
    }
}

/// Builds the dependency graph for one scheduler stage.
pub fn build_intra_stage_dag(
    stage: StageId,
    producers: &[&dyn Producer],
) -> Result<Vec<ModuleNode>, Box<SchedulerError>> {
    let stage_producers: Vec<&dyn Producer> = producers
        .iter()
        .copied()
        .filter(|p| p.stage() == stage)
        .collect();

    let mut nodes = BTreeMap::new();
    for producer in &stage_producers {
        nodes.insert(
            producer.id().to_string(),
            ModuleNode {
                module_id: producer.id().to_string(),
                ir_reads: producer.ir_reads().to_vec(),
                ir_writes: producer.ir_writes().to_vec(),
                priority: producer.priority(),
                edges_to: Vec::new(),
            },
        );
    }

    // Per-source adjacency keyed by downstream module, with deduped reasons.
    let stage_ids: Vec<ModuleId> = nodes.keys().cloned().collect();
    let mut edges_by_source: BTreeMap<ModuleId, BTreeMap<ModuleId, Vec<EdgeReason>>> = stage_ids
        .iter()
        .cloned()
        .map(|module_id| (module_id, BTreeMap::new()))
        .collect();

    let shared_path_chain = stage_allows_shared_path_chain(&stage);

    for writer in &stage_producers {
        for reader in &stage_producers {
            if writer.id() == reader.id() {
                continue;
            }
            for written_path in writer.ir_writes() {
                if reader.ir_reads().contains(written_path) {
                    let mutual = reader.ir_writes().contains(written_path)
                        && writer.ir_reads().contains(written_path);
                    // Shared-path stages own the order between a mutual RMW
                    // pair: `SoftOrdered` suppresses both synthetic edges,
                    // `CoreFirst` keeps one directed chain edge. Every other
                    // stage keeps the ordinary per-direction rule. An explicit
                    // `compatibility.before` / `after` declaration already
                    // orders the pair, so no synthetic edge is added (it would
                    // be a spurious back-edge against `CoreFirst`).
                    if mutual
                        && shared_path_chain
                        && (soft_order_declares_pair(
                            writer.id(),
                            writer.before(),
                            writer.after(),
                            reader.id(),
                            reader.before(),
                            reader.after(),
                        ) || !shared_path_chain_emits(&stage, writer.id(), reader.id()))
                    {
                        continue;
                    }
                    let reason = EdgeReason::IrWriteRead {
                        writer_path: written_path.clone(),
                    };
                    if let Some(by_dst) = edges_by_source.get_mut(writer.id()) {
                        let reasons = by_dst.entry(reader.id().to_string()).or_default();
                        if !reasons.contains(&reason) {
                            reasons.push(reason);
                        }
                    }
                }
            }
        }
    }

    for producer in &stage_producers {
        for required_module in producer.requires_modules() {
            if let Some(by_dst) = edges_by_source.get_mut(required_module.as_str()) {
                let reasons = by_dst.entry(producer.id().to_string()).or_default();
                if !reasons.contains(&EdgeReason::ExplicitRequires) {
                    reasons.push(EdgeReason::ExplicitRequires);
                }
            }
        }
        // Soft ordering is intra-stage only: `get_mut` succeeds only for ids
        // loaded on this stage, so a name on another stage adds no edge and is
        // reported at `Info` instead (see `log_cross_stage_soft_order`).
        for after in producer.after() {
            if let Some(by_dst) = edges_by_source.get_mut(after.as_str()) {
                let reason = EdgeReason::SoftOrdering {
                    declaration: String::from("after"),
                };
                let reasons = by_dst.entry(producer.id().to_string()).or_default();
                if !reasons.contains(&reason) {
                    reasons.push(reason);
                }
            } else {
                log_cross_stage_soft_order(
                    producers,
                    &stage,
                    *producer,
                    after,
                    "compatibility.after",
                );
            }
        }
        for before in producer.before() {
            if stage_ids.contains(before) {
                if let Some(by_dst) = edges_by_source.get_mut(producer.id()) {
                    let reason = EdgeReason::SoftOrdering {
                        declaration: String::from("before"),
                    };
                    let reasons = by_dst.entry(before.clone()).or_default();
                    if !reasons.contains(&reason) {
                        reasons.push(reason);
                    }
                }
            } else {
                log_cross_stage_soft_order(
                    producers,
                    &stage,
                    *producer,
                    before,
                    "compatibility.before",
                );
            }
        }
    }

    for (module_id, by_dst) in edges_by_source {
        if let Some(node) = nodes.get_mut(&module_id) {
            node.edges_to = by_dst
                .into_iter()
                .map(|(to, reasons)| EdgeTo { to, reasons })
                .collect();
        }
    }

    Ok(nodes.into_values().collect())
}

/// Reports a soft-ordering declaration that names a module loaded on a
/// *different* stage.
///
/// Soft ordering is intra-stage only, so such a declaration adds no edge, but
/// it is not silent either: the declaring module's manifest asked for an order
/// the scheduler will never honour, and an author needs to see that. A name
/// that is loaded nowhere stays silent — an absent peer is the ordinary state
/// while a module set is being assembled, and AC-8(b) keeps it below `Warning`.
fn log_cross_stage_soft_order(
    producers: &[&dyn Producer],
    stage: &str,
    declaring: &dyn Producer,
    target: &str,
    field: &str,
) {
    let cross_stage_peer = producers
        .iter()
        .copied()
        .find(|candidate| candidate.id() == target && candidate.stage() != stage);
    let Some(peer) = cross_stage_peer else {
        return;
    };
    log::info!(
        "module '{}' on stage '{}' ignores {field} declaration naming '{}' on stage '{}' \
         (soft ordering is intra-stage only)",
        declaring.id(),
        stage,
        peer.id(),
        peer.stage(),
    );
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use slicer_ir::SemVer;

    use super::{build_global_dag, build_intra_stage_dag, EdgeTo, ModuleNode, Producer};
    use crate::instrumentation::EdgeReason;
    use crate::manifest::{LoadedModule, LoadedModuleBuilder};

    #[test]
    fn deduplicates_and_sorts_edges_by_module_id() {
        let stage = String::from("Layer::Perimeters");
        let base = loaded_module(
            "com.example.base",
            &stage,
            &[],
            &["PerimeterIR.regions.walls"],
            &[],
        );
        let alpha = loaded_module(
            "com.example.alpha",
            &stage,
            &["PerimeterIR.regions.walls"],
            &[],
            &["com.example.base"],
        );
        let beta = loaded_module(
            "com.example.beta",
            &stage,
            &["PerimeterIR.regions.walls"],
            &[],
            &["com.example.base"],
        );
        let producers: Vec<&dyn Producer> = vec![&base, &alpha, &beta];
        let nodes = build_intra_stage_dag(stage.clone(), &producers)
            .expect("intra-stage DAG construction should succeed");

        let base_node = nodes
            .iter()
            .find(|node| node.module_id == "com.example.base")
            .expect("base node should exist");

        assert_eq!(
            base_node,
            // exhaustive: test asserts every field of the constructed node.
            &ModuleNode {
                module_id: String::from("com.example.base"),
                ir_reads: Vec::new(),
                ir_writes: vec![String::from("PerimeterIR.regions.walls")],
                priority: 0,
                edges_to: vec![
                    EdgeTo {
                        to: String::from("com.example.alpha"),
                        reasons: vec![
                            EdgeReason::IrWriteRead {
                                writer_path: String::from("PerimeterIR.regions.walls"),
                            },
                            EdgeReason::ExplicitRequires,
                        ],
                    },
                    EdgeTo {
                        to: String::from("com.example.beta"),
                        reasons: vec![
                            EdgeReason::IrWriteRead {
                                writer_path: String::from("PerimeterIR.regions.walls"),
                            },
                            EdgeReason::ExplicitRequires,
                        ],
                    },
                ],
            }
        );
    }

    /// The global DAG obeys the same shared-path policy as the intra-stage
    /// builder: PrePass mutator pairs emit no synthetic edge, PostPass filter
    /// pairs keep one core-first chain edge.
    #[test]
    fn global_dag_applies_shared_path_policy() {
        let stage = "PrePass::SliceTransform";
        let a = loaded_module("com.example.a", stage, &["SliceIR"], &["SliceIR"], &[]);
        let b = loaded_module("com.example.b", stage, &["SliceIR"], &["SliceIR"], &[]);
        let producers: Vec<&dyn Producer> = vec![&a, &b];
        assert!(
            build_global_dag(&producers)
                .iter()
                .all(|edge| !matches!(edge.reason, EdgeReason::IrWriteRead { .. })),
            "a PrePass slice-mutator mutual pair must emit no global IrWriteRead edge"
        );

        let stage = "PostPass::TextPostProcess";
        let plugin = loaded_module(
            "com.example.plugin",
            stage,
            &["GCodeIR.text"],
            &["GCodeIR.text"],
            &[],
        );
        let core = loaded_module(
            "com.core.emitter",
            stage,
            &["GCodeIR.text"],
            &["GCodeIR.text"],
            &[],
        );
        let producers: Vec<&dyn Producer> = vec![&plugin, &core];
        let edges = build_global_dag(&producers);
        assert_eq!(edges.len(), 1, "expected one core-first chain edge");
        assert_eq!(edges[0].from, "com.core.emitter");
        assert_eq!(edges[0].to, "com.example.plugin");
    }

    fn loaded_module(
        id: &str,
        stage: &str,
        ir_reads: &[&str],
        ir_writes: &[&str],
        requires_modules: &[&str],
    ) -> LoadedModule {
        LoadedModuleBuilder::new(
            id,
            semver(1, 0, 0),
            stage,
            PathBuf::from(format!("fixtures/{id}.wasm")),
        )
        .ir_reads(strings(ir_reads))
        .ir_writes(strings(ir_writes))
        .requires_modules(strings(requires_modules))
        .min_host_version(semver(0, 1, 0))
        .min_ir_schema(semver(1, 0, 0))
        .max_ir_schema(semver(2, 0, 0))
        .layer_parallel_safe(true)
        .build()
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| String::from(*value)).collect()
    }

    fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
        SemVer {
            major,
            minor,
            patch,
        }
    }
}
