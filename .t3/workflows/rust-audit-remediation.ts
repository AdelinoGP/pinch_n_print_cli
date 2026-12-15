// T3 Code workflow: Rust audit remediation program (19 packets, docs/specs/rust-audit-remediation-plan.md).
//
// Topology (disk-safe: only the two warm target dirs compile, the third checkout integrates):
//   lane A  = pinch_n_print_cli_2   (packets 01,03,04,05,06,07,13,08,09,18)
//   lane B  = pinch_n_print_cli_3   (packets 02,10,12,14,11,15,16,17,19)
//   landing = pinch_n_print_cli     (integration branch only; no cargo target dir)
//
// Each packet run mirrors `.agents/skills/swarm/SKILL.md`:
//   prepare -> plan (cold packet audit) -> implement step-by-step on one thread ->
//   workspace verify -> cold adversarial review -> fix loop -> close docs -> squash ->
//   pin ledger. The program lands each completed packet into the integration checkout
//   under a single-flight pool, so later packets start from the merged tree.
//
// Start with:
//   t3 workflow start rust-audit-program --input '{}' --key rust-audit-2026-12-14
//
// Packet 01 is run and landed before both lanes start; every other packet depends on it.

const LANE_A = "D:/slicerProject/pinch_n_print_cli_2";
const LANE_B = "D:/slicerProject/pinch_n_print_cli_3";
const INTEGRATION = "D:/slicerProject/pinch_n_print_cli";
const INTEGRATION_BRANCH = "rust-audit-remediation";

const DEEPSEEK = {
  instanceId: "opencode",
  model: "ollama-cloud/deepseek-v4.1-flash:1214",
  options: [{ id: "variant", value: "max" }],
} as const;
const CLAUDE = {
  instanceId: "claudeAgent",
  model: "claude-opus-5-5",
  options: [{ id: "effort", value: "high" }],
} as const;
const CLAUDE_ALT = { instanceId: "antigravity", model: "claude-opus-5-5" } as const;

const { workflow, agent, invoke, within, title, tags, stop } = T3;

const PACKETS = [
  { id: "01", slug: "ci-gate-fail-closed", deps: [] as string[] },
  { id: "02", slug: "live-bugs-and-soundness", deps: ["01"] },
  { id: "03", slug: "ast-gate-tightening-and-xtask", deps: ["01"] },
  { id: "04", slug: "wipe-tower-purge-parity", deps: ["01"] },
  { id: "05", slug: "module-canonical-parity", deps: ["01"] },
  { id: "06", slug: "skeletal-sentinel-and-layer-precision", deps: ["01"] },
  { id: "07", slug: "mesh-input-hardening", deps: ["01"] },
  { id: "08", slug: "numeric-and-allocator-hardening", deps: ["01"] },
  { id: "09", slug: "module-loading-and-error-boundaries", deps: ["01"] },
  { id: "10", slug: "transform-and-coord-ssot", deps: ["01"] },
  { id: "11", slug: "layer-and-parallel-vec-invariants", deps: ["10"] },
  { id: "12", slug: "simplify-tolerance", deps: ["01"] },
  { id: "13", slug: "aabb-tree-bvh", deps: ["07"] },
  { id: "14", slug: "paint-semantic-ssot", deps: ["01"] },
  { id: "15", slug: "host-and-sdk-state-machines", deps: ["11"] },
  { id: "16", slug: "module-state-machines", deps: ["15"] },
  { id: "17", slug: "helper-dedup", deps: ["16"] },
  { id: "18", slug: "orca-gap-gated", deps: ["01"] },
  { id: "19", slug: "hygiene-and-pins", deps: ["17"] },
];

const LANE_A_QUEUE = ["03", "04", "05", "06", "07", "13", "08", "09", "18"];
const LANE_B_QUEUE = ["02", "10", "12", "14", "11", "15", "16", "17", "19"];

function packetMeta(id: string) {
  const meta = PACKETS.find((p) => p.id === id);
  if (!meta) throw new Error(`unknown packet ${id}`);
  return meta;
}

function packetDir(meta: { id: string; slug: string }) {
  return `docs/spec_packets/rust-audit-remediation_${meta.id}_${meta.slug}`;
}

function branchName(meta: { id: string; slug: string }) {
  return `pkt/${meta.id}-${meta.slug}`;
}

// ---------------------------------------------------------------- schemas

const Mode = Schema.Literals(["implement", "refine-draft", "review-only"]);

const PacketPayload = Schema.Struct({
  packetId: Schema.String,
  slug: Schema.String,
  lane: Schema.String,
  integrationPath: Schema.String,
  baseRef: Schema.String,
  branch: Schema.String,
  mode: Schema.optional(Mode),
  maxIterations: Schema.optional(Schema.Number),
  stepTimeout: Schema.optional(Schema.String),
});

const PrepareResult = Schema.Struct({
  ok: Schema.Boolean,
  baseSha: Schema.String,
  branch: Schema.String,
  stashed: Schema.Boolean,
  notes: Schema.String,
});

const LedgerStep = Schema.Struct({
  id: Schema.String,
  title: Schema.String,
  filesTouched: Schema.Array(Schema.String),
  stepBlockVerbatim: Schema.String,
  verifyCommand: Schema.String,
  doneWhen: Schema.String,
  applicableGotchas: Schema.Array(Schema.String),
});

const PacketPlan = Schema.Struct({
  packetPath: Schema.String,
  packetGoal: Schema.String,
  packetStatus: Schema.String,
  blockedReason: Schema.optional(Schema.String),
  acceptanceCriteria: Schema.Array(Schema.String),
  verificationCommands: Schema.Array(Schema.String),
  docsImpactNotes: Schema.String,
  steps: Schema.Array(LedgerStep),
  deviationsRecorded: Schema.Array(Schema.String),
});

const WorkerStepResult = Schema.Struct({
  stepId: Schema.String,
  status: Schema.Literals(["DONE", "PARTIAL", "BLOCKED"]),
  filesChanged: Schema.Array(Schema.String),
  commands: Schema.Array(
    Schema.Struct({
      command: Schema.String,
      passed: Schema.Boolean,
      evidenceLine: Schema.String,
    }),
  ),
  notes: Schema.String,
});

const VerificationSummary = Schema.Struct({
  allPassed: Schema.Boolean,
  checks: Schema.Array(
    Schema.Struct({
      command: Schema.String,
      passed: Schema.Boolean,
      evidenceLine: Schema.String,
    }),
  ),
});

const ReviewFinding = Schema.Struct({
  severity: Schema.Literals(["blocker", "warning", "note"]),
  kind: Schema.Literals(["packet-defect", "implementation-defect"]),
  location: Schema.String,
  issue: Schema.String,
  evidence: Schema.String,
});

const PacketReviewVerdict = Schema.Struct({
  verdict: Schema.Literals([
    "APPROVED",
    "APPROVED WITH NOTES",
    "CHANGES REQUESTED",
    "BLOCKED",
    "DEFERRED",
  ]),
  summary: Schema.String,
  findings: Schema.Array(ReviewFinding),
  evidenceLines: Schema.Array(Schema.String),
});

const CloseResult = Schema.Struct({
  closed: Schema.Boolean,
  packetChanges: Schema.Array(Schema.String),
  notes: Schema.String,
});

const SquashResult = Schema.Struct({
  ok: Schema.Boolean,
  commit: Schema.String,
  notes: Schema.String,
});

const LedgerPinResult = Schema.Struct({
  ok: Schema.Boolean,
  commit: Schema.String,
  notes: Schema.String,
});

const PacketReport = Schema.Struct({
  packetId: Schema.String,
  status: Schema.Literals(["COMPLETED", "PARTIAL", "BLOCKED", "SKIPPED"]),
  commit: Schema.String,
  docsCommit: Schema.String,
  baseSha: Schema.String,
  reviewVerdict: Schema.String,
  iterations: Schema.Number,
  stepStatuses: Schema.Array(
    Schema.Struct({
      stepId: Schema.String,
      status: Schema.Literals(["DONE", "PARTIAL", "BLOCKED"]),
      evidence: Schema.String,
    }),
  ),
  checks: Schema.Array(
    Schema.Struct({
      command: Schema.String,
      passed: Schema.Boolean,
      evidenceLine: Schema.String,
    }),
  ),
  remainingIssues: Schema.Array(Schema.String),
});

const LandingPayload = Schema.Struct({
  packetId: Schema.String,
  slug: Schema.String,
  branch: Schema.String,
  lanePath: Schema.String,
  laneCommit: Schema.String,
  integrationPath: Schema.String,
  integrationBranch: Schema.String,
});

const LandingResult = Schema.Struct({
  ok: Schema.Boolean,
  integrationSha: Schema.String,
  conflicts: Schema.Array(Schema.String),
  notes: Schema.String,
});

const FinalVerifyResult = Schema.Struct({
  allPassed: Schema.Boolean,
  checks: Schema.Array(
    Schema.Struct({
      command: Schema.String,
      passed: Schema.Boolean,
      evidenceLine: Schema.String,
    }),
  ),
  notes: Schema.String,
});

const ProgramPayload = Schema.Struct({
  laneA: Schema.optional(Schema.String),
  laneB: Schema.optional(Schema.String),
  integration: Schema.optional(Schema.String),
  maxIterations: Schema.optional(Schema.Number),
  stepTimeout: Schema.optional(Schema.String),
  runFinalVerify: Schema.optional(Schema.Boolean),
});

const LanePacketResult = Schema.Struct({
  packetId: Schema.String,
  status: Schema.Literals([
    "COMPLETED",
    "PARTIAL",
    "BLOCKED",
    "SKIPPED",
    "DEPENDENCY_MISSING",
    "LAND_FAILED",
  ]),
  commit: Schema.String,
  reason: Schema.String,
});

const LaneReport = Schema.Struct({
  lane: Schema.String,
  results: Schema.Array(LanePacketResult),
});

const ProgramReport = Schema.Struct({
  status: Schema.Literals(["COMPLETED", "PARTIAL", "BLOCKED"]),
  integrationPath: Schema.String,
  integrationBranch: Schema.String,
  integrationSha: Schema.String,
  packet01: LanePacketResult,
  lanes: Schema.Array(LaneReport),
  finalVerify: Schema.optional(FinalVerifyResult),
  remainingIssues: Schema.Array(Schema.String),
});

const REVIEWER_CHARTER =
  "You did not write this code; review it cold and bias toward finding problems. " +
  "Burden of proof is on the implementation: an AC without passing evidence is FAIL, " +
  "a claim you cannot trace to file:line is [unverified], and any [unverified] load-bearing " +
  "row caps the verdict at CHANGES REQUESTED. Return the evidence line behind every PASS.";

const COMMON_RULES = [
  "Repo rules that bind every action:",
  "- Read AGENTS.md and .agents/skills/swarm/SKILL.md before acting.",
  "- Never weaken a test, tolerance, parity assertion, gate, or acceptance criterion to get green.",
  "- Never run `cargo test --workspace` unless the packet's own acceptance ceremony requires it;",
  "  default to the narrowest test. Always tee cargo test output to target/test-output.log",
  "  (`cargo test ... 2>&1 | tee target/test-output.log`) and read the file, never re-run for output.",
  "- Use `--all-targets` for every cargo check/clippy gate.",
  "- Guest WASM staleness is your bug until `cargo xtask build-guests --check` exits 0.",
  "- Before committing: `cargo xtask check-literals`, `cargo xtask check-test-quality`, `cargo xtask check-fmt`.",
  "- Cite in-tree code by crate-qualified symbol, never by line number alone; cite canonical OrcaSlicer",
  "  by file + function, never by line number.",
  "- Re-derive ledger facts (DEV ids, ticket status, next packet number) at the point of use.",
  "- Commit local only. Never push, never amend or rewrite commits before this packet's base SHA,",
  "  never drop a stash, never discard another agent's or the user's work.",
  "- If you must touch a file outside your step's surface, explain why in `notes`.",
].join("\n");

// ---------------------------------------------------------------- packet workflow

const packetWorkflow = workflow(
  "rust-audit-packet",
  {
    version: 1,
    payload: PacketPayload,
    returns: PacketReport,
    resumeAfter: ["10 minutes", "30 minutes", "2 hours"],
  },
  Effect.fn(function* (input) {
    const meta = packetMeta(input.packetId);
    if (meta.slug !== input.slug) throw new Error(`slug mismatch for packet ${input.packetId}`);
    const dir = packetDir(meta);
    const mode = input.mode ?? "implement";
    const maxIterations = Math.max(1, Math.min(5, Math.floor(input.maxIterations ?? 3)));
    const stepTimeout = input.stepTimeout?.trim() || "4 hours";

    yield* title(`rust-audit packet ${meta.id}: ${meta.slug}`);
    yield* tags(["rust-audit-remediation", `packet-${meta.id}`]);

    // 1. Prepare a clean packet branch off the latest integration tree.
    const prep = yield* agent.try("prepare", {
      project: input.lane,
      model: DEEPSEEK,
      title: `packet ${meta.id} prepare`,
      runtimeMode: "full-access",
      timeout: "20 minutes",
      returns: PrepareResult,
      brief: [
        `You are the lane preparer for rust-audit-remediation packet ${meta.id} (${meta.slug}).`,
        `Lane checkout: ${input.lane}`,
        `Integration checkout: ${input.integrationPath}`,
        `Integration branch: ${input.baseRef}`,
        `Packet branch to create: ${input.branch}`,
        "",
        "Do not edit source files. Perform exactly these git operations in the lane checkout:",
        "1. `git rev-parse --show-toplevel` must equal the lane checkout.",
        "2. If `git status --porcelain` is non-empty, run `git stash push -u -m \"rust-audit swarm: leftovers before packet " + meta.id + "\"`",
        "   and keep the stash (never drop it). Report stashed: true.",
        `3. Fetch the integration branch: \`git fetch ${input.integrationPath} +refs/heads/${input.baseRef}:refs/remotes/integration/${input.baseRef}\`.`,
        `   Then \`git checkout -B ${input.branch} refs/remotes/integration/${input.baseRef}\` and \`git reset --hard refs/remotes/integration/${input.baseRef}\`.`,
        "   Never fetch into the local integration branch ref: it may be checked out.",
        "4. `git rev-parse HEAD` -> baseSha.",
        `5. Confirm \`${dir}/packet.spec.md\` and \`${dir}/implementation-plan.md\` exist.`,
        "If any step fails, return ok: false with the literal command and output in notes.",
        "Return PrepareResult exactly. Do not commit.",
      ].join("\n"),
    });

    if (prep.outcome === "failed" || !prep.value.ok) {
      return {
        packetId: meta.id,
        status: "BLOCKED" as const,
        commit: "",
        docsCommit: "",
        baseSha: prep.outcome === "done" ? prep.value.baseSha : "",
        reviewVerdict: "PREPARE_FAILED",
        iterations: 0,
        stepStatuses: [],
        checks: [],
        remainingIssues: [prep.outcome === "done" ? prep.value.notes : prep.reason],
      };
    }

    const baseSha = prep.value.baseSha;

    // 2. Plan: cold packet audit + ordered step ledger.
    let planAttempt = yield* agent.try("plan-claude", {
      project: input.lane,
      model: CLAUDE,
      title: `packet ${meta.id} plan`,
      runtimeMode: "full-access",
      timeout: "45 minutes",
      returns: PacketPlan,
      brief: plannerBrief(input, meta, dir, mode),
    });
    if (planAttempt.outcome === "failed") {
      planAttempt = yield* agent.try("plan-claude-alt", {
        project: input.lane,
        model: CLAUDE_ALT,
        title: `packet ${meta.id} plan fallback (antigravity)`,
        runtimeMode: "full-access",
        timeout: "45 minutes",
        returns: PacketPlan,
        brief: plannerBrief(input, meta, dir, mode),
      });
    }
    if (planAttempt.outcome === "failed") {
      planAttempt = yield* agent.try("plan-deepseek", {
        project: input.lane,
        model: DEEPSEEK,
        title: `packet ${meta.id} plan fallback (deepseek)`,
        runtimeMode: "full-access",
        timeout: "45 minutes",
        returns: PacketPlan,
        brief: plannerBrief(input, meta, dir, mode),
      });
    }
    if (planAttempt.outcome === "failed") {
      return packetFailure(meta, baseSha, "PLAN_FAILED", planAttempt.reason);
    }

    const plan = planAttempt.value;
    if (plan.blockedReason) {
      return packetFailure(meta, baseSha, "BLOCKED_BEFORE_DISPATCH", plan.blockedReason, plan);
    }
    if (plan.packetStatus === "implemented") {
      return {
        packetId: meta.id,
        status: "SKIPPED" as const,
        commit: "",
        docsCommit: "",
        baseSha,
        reviewVerdict: "ALREADY_IMPLEMENTED",
        iterations: 0,
        stepStatuses: [],
        checks: [],
        remainingIssues: [],
      };
    }
    if (plan.steps.length === 0) {
      return packetFailure(meta, baseSha, "NO_STEPS", "planner returned an empty step ledger", plan);
    }

    // 3. Implement each step on one continued thread; checkpoint after every verified step.
    let implThread: { threadId: string; environment?: string } | undefined = undefined;
    const stepStatuses: Array<{
      stepId: string;
      status: "DONE" | "PARTIAL" | "BLOCKED";
      evidence: string;
    }> = [];

    for (let i = 0; i < plan.steps.length; i++) {
      const s = plan.steps[i];
      const brief = implementerBrief(input, meta, plan, dir, i, s);
      const res =
        implThread === undefined
          ? yield* agent.try(`impl-${i + 1}`, {
              project: input.lane,
              model: DEEPSEEK,
              title: `packet ${meta.id} impl`,
              runtimeMode: "full-access",
              timeout: stepTimeout,
              returns: WorkerStepResult,
              brief,
            })
          : yield* agent.try(`impl-${i + 1}`, {
              thread: implThread,
              timeout: stepTimeout,
              returns: WorkerStepResult,
              brief,
            });

      if (res.outcome === "failed") {
        return packetFailure(meta, baseSha, `STEP_${s.id}_AGENT_FAILED`, res.reason, plan, stepStatuses);
      }
      implThread = res.thread;
      const evidence =
        res.value.commands
          .map((c) => `${c.passed ? "PASS" : "FAIL"}: ${c.command} (${c.evidenceLine})`)
          .join("; ") || res.value.notes;
      stepStatuses.push({ stepId: s.id, status: res.value.status, evidence });

      if (res.value.status !== "DONE") {
        return packetFailure(
          meta,
          baseSha,
          `STEP_${s.id}_${res.value.status}`,
          res.value.notes,
          plan,
          stepStatuses,
        );
      }
    }

    // 4. Workspace verification.
    let verifyAttempt = yield* agent.try("verify-initial", {
      project: input.lane,
      model: DEEPSEEK,
      title: `packet ${meta.id} verify`,
      runtimeMode: "full-access",
      timeout: "4 hours",
      returns: VerificationSummary,
      brief: verifierBrief(input, meta, plan, baseSha, "initial"),
    });
    if (verifyAttempt.outcome === "failed") {
      verifyAttempt = yield* agent.try("verify-initial-retry", {
        project: input.lane,
        model: DEEPSEEK,
        title: `packet ${meta.id} verify fallback`,
        runtimeMode: "full-access",
        timeout: "4 hours",
        returns: VerificationSummary,
        brief: verifierBrief(input, meta, plan, baseSha, "initial"),
      });
    }
    let verification: VerificationSummary =
      verifyAttempt.outcome === "done"
        ? verifyAttempt.value
        : {
            allPassed: false,
            checks: [
              {
                command: "verifier",
                passed: false,
                evidenceLine: verifyAttempt.reason,
              },
            ],
          };

    // 5. Cold adversarial review + fix loop.
    let iterations = 0;
    let finalReview: PacketReviewVerdict = {
      verdict: "CHANGES REQUESTED",
      summary: "Review not executed.",
      findings: [],
      evidenceLines: [],
    };

    for (let iter = 1; iter <= maxIterations; iter++) {
      iterations = iter;
      let reviewAttempt = yield* agent.try(`review-${iter}`, {
        project: input.lane,
        model: CLAUDE,
        title: `packet ${meta.id} review ${iter}`,
        runtimeMode: "full-access",
        timeout: "1 hour",
        returns: PacketReviewVerdict,
        brief: reviewerBrief(input, meta, plan, dir, baseSha, verification, iter, maxIterations),
      });
      if (reviewAttempt.outcome === "failed") {
        reviewAttempt = yield* agent.try(`review-${iter}-claude-alt`, {
          project: input.lane,
          model: CLAUDE_ALT,
          title: `packet ${meta.id} review ${iter} fallback (antigravity)`,
          runtimeMode: "full-access",
          timeout: "1 hour",
          returns: PacketReviewVerdict,
          brief: reviewerBrief(input, meta, plan, dir, baseSha, verification, iter, maxIterations),
        });
      }
      if (reviewAttempt.outcome === "failed") {
        reviewAttempt = yield* agent.try(`review-${iter}-deepseek`, {
          project: input.lane,
          model: DEEPSEEK,
          title: `packet ${meta.id} review ${iter} fallback (deepseek)`,
          runtimeMode: "full-access",
          timeout: "1 hour",
          returns: PacketReviewVerdict,
          brief: reviewerBrief(input, meta, plan, dir, baseSha, verification, iter, maxIterations),
        });
      }
      if (reviewAttempt.outcome === "failed") {
        finalReview = {
          verdict: "BLOCKED",
          summary: `reviewer failed: ${reviewAttempt.reason}`,
          findings: [],
          evidenceLines: [],
        };
        break;
      }
      finalReview = reviewAttempt.value;

      if (
        finalReview.verdict === "APPROVED" ||
        finalReview.verdict === "APPROVED WITH NOTES" ||
        finalReview.verdict === "BLOCKED" ||
        finalReview.verdict === "DEFERRED" ||
        iter === maxIterations
      ) {
        break;
      }

      const fixBrief = fixerBrief(input, meta, finalReview, iter);
      const fix =
        implThread === undefined
          ? yield* agent.try(`fix-${iter}`, {
              project: input.lane,
              model: DEEPSEEK,
              title: `packet ${meta.id} fix ${iter}`,
              runtimeMode: "full-access",
              timeout: stepTimeout,
              returns: WorkerStepResult,
              brief: fixBrief,
            })
          : yield* agent.try(`fix-${iter}`, {
              thread: implThread,
              timeout: stepTimeout,
              returns: WorkerStepResult,
              brief: fixBrief,
            });
      if (fix.outcome === "failed") {
        finalReview = {
          verdict: "BLOCKED",
          summary: `fixer failed: ${fix.reason}`,
          findings: finalReview.findings,
          evidenceLines: [],
        };
        break;
      }
      implThread = fix.thread;
      stepStatuses.push({ stepId: `fix-${iter}`, status: fix.value.status, evidence: fix.value.notes });

      const reVerify = yield* agent.try(`verify-${iter}`, {
        project: input.lane,
        model: DEEPSEEK,
        title: `packet ${meta.id} verify ${iter}`,
        runtimeMode: "full-access",
        timeout: "4 hours",
        returns: VerificationSummary,
        brief: verifierBrief(input, meta, plan, baseSha, `after review ${iter}`),
      });
      if (reVerify.outcome === "done") verification = reVerify.value;
    }

    const approved =
      finalReview.verdict === "APPROVED" || finalReview.verdict === "APPROVED WITH NOTES";
    if (!approved) {
      return {
        packetId: meta.id,
        status: "PARTIAL" as const,
        commit: "",
        docsCommit: "",
        baseSha,
        reviewVerdict: finalReview.verdict,
        iterations,
        stepStatuses,
        checks: verification.checks,
        remainingIssues: finalReview.findings
          .filter((f) => f.severity !== "note")
          .map((f) => `[${f.severity}/${f.kind}] ${f.location}: ${f.issue}`),
      };
    }

    // 6. Close docs, squash checkpoints, pin the ledger row.
    let closeAttempt = yield* agent.try("close-docs", {
      project: input.lane,
      model: DEEPSEEK,
      title: `packet ${meta.id} close`,
      runtimeMode: "full-access",
      timeout: "30 minutes",
      returns: CloseResult,
      brief: closeBrief(input, meta, plan, dir),
    });
    if (closeAttempt.outcome === "failed") {
      closeAttempt = yield* agent.try("close-docs-claude", {
        project: input.lane,
        model: CLAUDE,
        title: `packet ${meta.id} close fallback`,
        runtimeMode: "full-access",
        timeout: "30 minutes",
        returns: CloseResult,
        brief: closeBrief(input, meta, plan, dir),
      });
    }
    if (closeAttempt.outcome === "failed" || !closeAttempt.value.closed) {
      return {
        packetId: meta.id,
        status: "PARTIAL" as const,
        commit: "",
        docsCommit: "",
        baseSha,
        reviewVerdict: finalReview.verdict,
        iterations,
        stepStatuses,
        checks: verification.checks,
        remainingIssues: [
          closeAttempt.outcome === "failed"
            ? `close docs failed: ${closeAttempt.reason}`
            : `close docs incomplete: ${closeAttempt.value.notes}`,
        ],
      };
    }

    let squashAttempt = yield* agent.try("squash", {
      project: input.lane,
      model: DEEPSEEK,
      title: `packet ${meta.id} squash`,
      runtimeMode: "full-access",
      timeout: "20 minutes",
      returns: SquashResult,
      brief: squashBrief(input, meta, baseSha),
    });
    if (squashAttempt.outcome === "failed") {
      squashAttempt = yield* agent.try("squash-claude", {
        project: input.lane,
        model: CLAUDE,
        title: `packet ${meta.id} squash fallback`,
        runtimeMode: "full-access",
        timeout: "20 minutes",
        returns: SquashResult,
        brief: squashBrief(input, meta, baseSha),
      });
    }
    if (squashAttempt.outcome === "failed" || !squashAttempt.value.ok) {
      return {
        packetId: meta.id,
        status: "PARTIAL" as const,
        commit: "",
        docsCommit: "",
        baseSha,
        reviewVerdict: finalReview.verdict,
        iterations,
        stepStatuses,
        checks: verification.checks,
        remainingIssues: [
          squashAttempt.outcome === "failed"
            ? `squash failed: ${squashAttempt.reason}`
            : `squash incomplete: ${squashAttempt.value.notes}`,
        ],
      };
    }

    const packetCommit = squashAttempt.value.commit;

    let pinAttempt = yield* agent.try("ledger-pin", {
      project: input.lane,
      model: DEEPSEEK,
      title: `packet ${meta.id} ledger pin`,
      runtimeMode: "full-access",
      timeout: "20 minutes",
      returns: LedgerPinResult,
      brief: ledgerPinBrief(meta, packetCommit),
    });
    if (pinAttempt.outcome === "failed") {
      pinAttempt = yield* agent.try("ledger-pin-claude", {
        project: input.lane,
        model: CLAUDE,
        title: `packet ${meta.id} ledger pin fallback`,
        runtimeMode: "full-access",
        timeout: "20 minutes",
        returns: LedgerPinResult,
        brief: ledgerPinBrief(meta, packetCommit),
      });
    }

    const docsCommit =
      pinAttempt.outcome === "done" && pinAttempt.value.ok ? pinAttempt.value.commit : "";

    return {
      packetId: meta.id,
      status: "COMPLETED" as const,
      commit: packetCommit,
      docsCommit,
      baseSha,
      reviewVerdict: finalReview.verdict,
      iterations,
      stepStatuses,
      checks: verification.checks,
      remainingIssues: finalReview.findings
        .filter((f) => f.severity !== "note")
        .map((f) => `[${f.severity}/${f.kind}] ${f.location}: ${f.issue}`),
    };
  }),
);

// ---------------------------------------------------------------- briefs

function plannerBrief(
  input: typeof PacketPayload.Type,
  meta: { id: string; slug: string },
  dir: string,
  mode: string,
) {
  return [
    "You are the Swarm Planner for the Pinch 'n Print rust-audit remediation program.",
    `Lane checkout: ${input.lane}. Packet ${meta.id}: ${meta.slug}. Mode: ${mode}.`,
    "",
    "Read, in order:",
    "1. `.agents/skills/swarm/SKILL.md`",
    "2. `docs/spec_packets/README.md`",
    `3. \`${dir}/packet.spec.md\` and \`${dir}/implementation-plan.md\``,
    "4. `docs/specs/rust-audit-remediation-plan.md` sections 1-5 and the queue row for this packet",
    "5. `AGENTS.md`",
    "",
    "Do:",
    "- Sanity-check the packet against the live tree: every cited symbol, file, test binary, and prerequisite must exist/resolve. `MR-018` was a known false positive; re-verify self-validated census rows before locking acceptance criteria.",
    "- Re-derive ledger facts (DEV ids, ticket status) at the point of use. Never freeze a mutable number.",
    "- Packet 14: verify orca-gap packet 54 is in history (`git log --oneline --all --grep='packet 54'`); packet 18: verify packets 54 and 60. If absent, set `blockedReason` and do not dispatch.",
    "- If a cited symbol is missing, an AC cannot be driven by a test binary, or a negative case is absent for an enforcement change, fix the packet docs and record each fix under `## Deviations` in `packet.spec.md`. If the fix changes scope, set `blockedReason` instead.",
    "- Build the ordered step ledger from `implementation-plan.md`: keep each step block verbatim, list the files it touches, its verify command, its done-when, and the gotchas that apply to it (guest rebuilds, feature flags, test-quality waivers, struct-literal churn, property registration, docs/ADR impacts).",
    "- If the packet is already `status: implemented`, return `packetStatus: \"implemented\"` with an empty `steps` array.",
    "",
    "Do NOT edit source code. Do NOT commit. Do NOT run tests.",
    "Return PacketPlan exactly. Every string must be plain text (no nested JSON).",
  ].join("\n");
}

function implementerBrief(
  input: typeof PacketPayload.Type,
  meta: { id: string; slug: string },
  plan: PacketPlan.Type,
  dir: string,
  index: number,
  s: LedgerStep.Type,
) {
  return [
    `You are a Swarm Implementer worker executing step ${index + 1}/${plan.steps.length}: ${s.id} — ${s.title}.`,
    "",
    `Packet: ${meta.id} ${meta.slug} (\`${dir}\`).`,
    `Goal: ${plan.packetGoal}`,
    `Acceptance criteria:\n- ${plan.acceptanceCriteria.join("\n- ")}`,
    "",
    "Step block (verbatim from implementation-plan.md):",
    s.stepBlockVerbatim,
    "",
    s.applicableGotchas.length > 0
      ? `Applicable gotchas:\n- ${s.applicableGotchas.join("\n- ")}`
      : "Applicable gotchas: none recorded for this step.",
    `Verify command: ${s.verifyCommand}`,
    `Done when: ${s.doneWhen}`,
    "",
    COMMON_RULES,
    "",
    "Step discipline:",
    "- Test-first: add the failing test, run it, confirm it fails for the stated reason, then implement.",
    "- Run the step's verify command and capture literal PASS/FAIL evidence.",
    "- When done-when is met, commit a checkpoint: `git add -A && git commit -m \"wip(" + meta.id + "): step " + (index + 1) + " " + s.id + "\"`.",
    "- Do not squash, do not push, do not switch branches.",
    "- If blocked, return BLOCKED with the exact command/output evidence; do not invent APIs.",
    "",
    "Return WorkerStepResult exactly.",
  ].join("\n");
}

function verifierBrief(
  input: typeof PacketPayload.Type,
  meta: { id: string; slug: string },
  plan: PacketPlan.Type,
  baseSha: string,
  phase: string,
) {
  return [
    `You are the Swarm Verifier for packet ${meta.id} ${meta.slug} (${phase}).`,
    `Work in ${input.lane}, branch ${input.branch}. Do NOT edit code. Do NOT commit.`,
    "",
    "Run and capture literal PASS/FAIL evidence for every command below:",
    "- `cargo build --workspace`",
    "- `cargo check --workspace --all-targets`",
    "- `cargo clippy --workspace --all-targets -- -D warnings`",
    "- `cargo xtask check-literals`",
    "- `cargo xtask check-test-quality`",
    "- `cargo xtask check-fmt`",
    "- `cargo xtask build-guests --check; echo \"exit=$?\"` (must be 0; exit 3 is infrastructure, not clean)",
    ...plan.verificationCommands.map((c) => `- ${c}`),
    "",
    "Also confirm the packet's Docs impact greps and that `git diff --check` is clean.",
    "If a command is a narrow cargo test, run it with `2>&1 | tee target/test-output.log` and read the log; never re-run to see output.",
    "Do not fix anything. Return VerificationSummary exactly, one check per command.",
  ].join("\n");
}

function reviewerBrief(
  input: typeof PacketPayload.Type,
  meta: { id: string; slug: string },
  plan: PacketPlan.Type,
  dir: string,
  baseSha: string,
  verification: VerificationSummary.Type,
  iter: number,
  maxIterations: number,
) {
  return [
    `Run a full READ-ONLY spec-review (packet scope) for ${dir} (iteration ${iter}/${maxIterations}).`,
    `Work in ${input.lane}, branch ${input.branch}. Diff: \`git diff ${baseSha}..HEAD\`.`,
    "Read `.agents/skills/spec-review/SKILL.md` and `.agents/skills/spec-review/references/packet-review.md`.",
    "",
    REVIEWER_CHARTER,
    "",
    "Check every acceptance criterion against the diff and the recorded verification evidence below.",
    "Reuse valid evidence only where the tree is unchanged; otherwise rerun the narrow command.",
    "Treat a self-referential test, success-only assertion, vacuous loop, or weakened tolerance as a blocker.",
    "",
    "Recorded verification:",
    JSON.stringify(verification, null, 2),
    "",
    "Do NOT edit files or commit. Return PacketReviewVerdict exactly.",
  ].join("\n");
}

function fixerBrief(
  input: typeof PacketPayload.Type,
  meta: { id: string; slug: string },
  review: PacketReviewVerdict.Type,
  iter: number,
) {
  const findings = review.findings.filter((f) => f.severity === "blocker");
  return [
    `Review iteration ${iter} for packet ${meta.id} returned CHANGES REQUESTED.`,
    "Fix every blocker finding below (and any warning you can fix without scope change),",
    "re-run the affected verification commands, and commit a checkpoint.",
    "",
    "Review summary:",
    review.summary,
    "",
    "Findings to fix:",
    JSON.stringify(findings.length > 0 ? findings : review.findings, null, 2),
    "",
    COMMON_RULES,
    "Do not squash, push, or switch branches. Return WorkerStepResult exactly.",
  ].join("\n");
}

function closeBrief(
  input: typeof PacketPayload.Type,
  meta: { id: string; slug: string },
  plan: PacketPlan.Type,
  dir: string,
) {
  return [
    `Close packet ${meta.id} ${meta.slug} in \`${dir}\` per `.concat(
      "`.agents/skills/swarm/SKILL.md` §5.",
    ),
    "",
    "1. Set `status: implemented` in `packet.spec.md`.",
    "2. If this packet has `supersedes:`, set the predecessor's `status: superseded` and `superseded_by:`.",
    `3. Add one row to \`docs/specs/rust-audit-remediation-plan.md\` §6 (Ledger) for packet #${Number(meta.id)}:`,
    "   closed census ids, `pending squash` in the commit cell, and the verification commands actually run.",
    "   Keep the table's column order; do not add a frozen counts summary.",
    `4. Apply the packet's Docs impact edits, including ADR amendments: ${plan.docsImpactNotes || "(none)"}`,
    "5. Run `cargo xtask sync-agents` if AGENTS.md changed (regenerates the gitignored CLAUDE.md).",
    "Do NOT commit yet; the squash step commits. Do NOT push.",
    "Return CloseResult exactly.",
  ].join("\n");
}

function squashBrief(
  input: typeof PacketPayload.Type,
  meta: { id: string; slug: string },
  baseSha: string,
) {
  return [
    `Squash this packet's checkpoint commits on branch ${input.branch}.`,
    `Base SHA (exclusive): ${baseSha}`,
    "",
    "Steps:",
    "1. `git status --porcelain` must be empty; if not, commit the remaining edits as a `wip(...)` checkpoint first.",
    `2. \`git log --oneline ${baseSha}..HEAD\` and confirm every commit is this packet's checkpoint (wip(...)).`,
    `3. \`git reset --soft ${baseSha}\``,
    `4. \`git commit -m "feat(rust-audit): packet ${meta.id} ${meta.slug}"\``,
    "5. `git diff --check` (no whitespace errors), then `git rev-parse HEAD` -> commit.",
    "6. Do not push, rebase, or touch other branches.",
    "Return SquashResult exactly.",
  ].join("\n");
}

function ledgerPinBrief(meta: { id: string; slug: string }, packetCommit: string) {
  return [
    `Pin the ledger row for packet ${meta.id} to commit ${packetCommit}.`,
    `Read docs/specs/rust-audit-remediation-plan.md section 6 (Ledger).`,
    `In the row for packet #${Number(meta.id)}, replace the placeholder commit text with \`${packetCommit}\``,
    "and make the verification cell list the commands actually run in this packet.",
    "Keep the row's census ids unchanged.",
    "Then `git add -A && git commit -m \"docs(rust-audit): pin packet " + meta.id + " ledger commit\"`.",
    "Return ok: true and the new commit SHA in `commit`.",
    "Do not push and do not amend the packet commit.",
  ].join("\n");
}

// ---------------------------------------------------------------- landing workflow

const landingWorkflow = workflow(
  "rust-audit-landing",
  {
    version: 1,
    payload: LandingPayload,
    returns: LandingResult,
    resumeAfter: ["10 minutes", "30 minutes", "2 hours"],
  },
  Effect.fn(function* (input) {
    yield* title(`land packet ${input.packetId}`);

    const brief = (stronger: boolean) =>
      [
        `${stronger ? "You are the senior integrator. A first merge attempt failed or left conflicts." : "You are the integration lander."}`,
        `Integration checkout: ${input.integrationPath}`,
        `Integration branch: ${input.integrationBranch}`,
        `Packet branch: ${input.branch} (from lane ${input.lanePath})`,
        `Packet lane commit: ${input.laneCommit}`,
        `Packet docs: docs/spec_packets/rust-audit-remediation_${input.packetId}_${input.slug}/`,
        "",
        "Land this packet into the integration branch:",
        "1. If a merge is in progress, run `git merge --abort` first. `git status --porcelain` must then be clean; if not, stash with a message and keep the stash.",
        `2. \`git checkout ${input.integrationBranch}\` and stay on it.`,
        `3. \`git fetch ${input.lanePath} +refs/heads/${input.branch}:refs/remotes/packets/${input.branch}\` (fetch into the remote-tracking namespace, never into a local branch).`,
        `4. If \`git merge-base --is-ancestor ${input.laneCommit} HEAD\` succeeds, the packet is already landed; return ok: true with integrationSha=HEAD.`,
        `5. \`git merge --no-ff refs/remotes/packets/${input.branch} -m "merge(rust-audit): packet ${input.packetId} ${input.slug}"\`.`,
        "6. On conflicts: resolve them by reading the packet spec and both sides' intent. Preserve the packet's tests, ACs, and the already-landed behaviour. Never drop a test or weaken an assertion. Stage with `git add -A` and finish the merge commit.",
        "7. Prove the tree is clean: `git diff --check`, `git status --porcelain` empty, and no conflict markers in changed code files (`git grep -nE '^(<<<<<<<|=======|>>>>>>>)' -- '*.rs' '*.toml' '*.md'` must be empty; document examples are acceptable only if pre-existing).",
        "8. `git rev-parse HEAD` -> integrationSha.",
        "",
        "Do NOT run cargo in this checkout (it has no target directory). Do NOT push. Do NOT modify packet content beyond conflict resolution.",
        "Return LandingResult exactly; list every conflicted path in `conflicts`.",
      ].join("\n");

    let attempt = yield* agent.try("land-deepseek", {
      project: input.integrationPath,
      model: DEEPSEEK,
      title: `land packet ${input.packetId}`,
      runtimeMode: "full-access",
      timeout: "2 hours",
      returns: LandingResult,
      brief: brief(false),
    });
    if (attempt.outcome === "done" && attempt.value.ok) return attempt.value;

    const firstFailure =
      attempt.outcome === "done" ? attempt.value.notes : attempt.reason;

    const retry = yield* agent.try("land-claude", {
      project: input.integrationPath,
      model: CLAUDE,
      title: `land packet ${input.packetId} (senior)`,
      runtimeMode: "full-access",
      timeout: "2 hours",
      returns: LandingResult,
      brief: [
        brief(true),
        "",
        "First attempt reported:",
        firstFailure,
        "Start from `git merge --abort` if a merge is in progress; do not reset away landed commits.",
      ].join("\n"),
    });
    if (retry.outcome === "done") return retry.value;
    return {
      ok: false,
      integrationSha: "",
      conflicts: [],
      notes: `first: ${firstFailure}; senior: ${retry.reason}`,
    };
  }),
);

// ---------------------------------------------------------------- lane runner

function runLane(
  lane: string,
  queue: string[],
  input: typeof ProgramPayload.Type,
  maxIterations: number,
  stepTimeout: string,
  integration: string,
) {
  return Effect.gen(function* () {
    const landed = new Set<string>(["01"]);
    const results: Array<{
      packetId: string;
      status:
        | "COMPLETED"
        | "PARTIAL"
        | "BLOCKED"
        | "SKIPPED"
        | "DEPENDENCY_MISSING"
        | "LAND_FAILED";
      commit: string;
      reason: string;
    }> = [];

    for (const id of queue) {
      const meta = packetMeta(id);
      const missing = meta.deps.filter((d) => !landed.has(d));
      if (missing.length > 0) {
        results.push({
          packetId: id,
          status: "DEPENDENCY_MISSING",
          commit: "",
          reason: `missing landed dependencies: ${missing.join(", ")}`,
        });
        continue;
      }

      const res = yield* invoke(`packet-${id}`, packetWorkflow, {
        packetId: id,
        slug: meta.slug,
        lane,
        integrationPath: integration,
        baseRef: INTEGRATION_BRANCH,
        branch: branchName(meta),
        maxIterations,
        stepTimeout,
      });

      if (res.outcome !== "completed") {
        results.push({
          packetId: id,
          status: "BLOCKED",
          commit: "",
          reason: `packet run ${res.outcome}: ${res.reason}`,
        });
        continue;
      }

      const report = res.value;
      if (report.status === "SKIPPED") {
        landed.add(id);
        results.push({ packetId: id, status: "SKIPPED", commit: "", reason: "already implemented" });
        continue;
      }
      if (report.status !== "COMPLETED" || !report.commit) {
        results.push({
          packetId: id,
          status: report.status,
          commit: report.commit,
          reason:
            report.remainingIssues.join("; ") ||
            `packet ${report.status.toLowerCase()} with no closing commit`,
        });
        continue;
      }

      const landing = yield* within(
        "integration-landing",
        { limit: 1 },
        invoke(`land-${id}`, landingWorkflow, {
          packetId: id,
          slug: meta.slug,
          branch: branchName(meta),
          lanePath: lane,
          laneCommit: report.commit,
          integrationPath: integration,
          integrationBranch: INTEGRATION_BRANCH,
        }),
      );

      if (landing.outcome === "completed" && landing.value.ok) {
        landed.add(id);
        results.push({
          packetId: id,
          status: "COMPLETED",
          commit: report.commit,
          reason: `landed at ${landing.value.integrationSha}`,
        });
      } else {
        const why =
          landing.outcome === "completed" ? landing.value.notes : landing.reason;
        results.push({
          packetId: id,
          status: "LAND_FAILED",
          commit: report.commit,
          reason: why,
        });
      }
    }

    return { lane, results };
  });
}

// ---------------------------------------------------------------- program workflow

workflow(
  "rust-audit-program",
  {
    version: 1,
    payload: ProgramPayload,
    returns: ProgramReport,
    resumeAfter: ["10 minutes", "30 minutes", "2 hours"],
  },
  Effect.fn(function* (input) {
    const laneA = input.laneA ?? LANE_A;
    const laneB = input.laneB ?? LANE_B;
    const integration = input.integration ?? INTEGRATION;
    const maxIterations = Math.max(1, Math.min(5, Math.floor(input.maxIterations ?? 3)));
    const stepTimeout = input.stepTimeout?.trim() || "4 hours";
    const runFinalVerify = input.runFinalVerify ?? true;

    yield* title("rust audit remediation: 19-packet swarm");
    yield* tags(["rust-audit-remediation", "program"]);

    // 0. Bootstrap: the integration checkout must already be on the integration branch.
    const boot = yield* agent.try("bootstrap", {
      project: integration,
      model: DEEPSEEK,
      title: "rust-audit bootstrap",
      runtimeMode: "full-access",
      timeout: "20 minutes",
      returns: PrepareResult,
      brief: [
        `You are bootstrapping the rust-audit remediation integration checkout at ${integration}.`,
        "Do not edit source. Verify and report:",
        `1. \`git rev-parse --abbrev-ref HEAD\` is \`${INTEGRATION_BRANCH}\`; if not, \`git checkout ${INTEGRATION_BRANCH}\` (stash first if the tree is dirty, keep the stash).`,
        "2. `git status --porcelain` is empty.",
        `3. \`git rev-parse HEAD\` -> baseSha; \`git log --oneline -3\` in notes.`,
        `4. Confirm \`docs/spec_packets/rust-audit-remediation_01_ci-gate-fail-closed/packet.spec.md\` exists.`,
        "Return PrepareResult exactly (branch = integration branch). Do not commit.",
      ].join("\n"),
    });
    if (boot.outcome === "failed" || !boot.value.ok) {
      return {
        status: "BLOCKED" as const,
        integrationPath: integration,
        integrationBranch: INTEGRATION_BRANCH,
        integrationSha: "",
        packet01: {
          packetId: "01",
          status: "BLOCKED" as const,
          commit: "",
          reason: boot.outcome === "failed" ? boot.reason : boot.value.notes,
        },
        lanes: [],
        remainingIssues: ["integration bootstrap failed"],
      };
    }

    // 1. Packet 01 first, landed before any other packet starts.
    let p1result: {
      packetId: string;
      status:
        | "COMPLETED"
        | "PARTIAL"
        | "BLOCKED"
        | "SKIPPED"
        | "DEPENDENCY_MISSING"
        | "LAND_FAILED";
      commit: string;
      reason: string;
    };
    const p1 = yield* invoke("packet-01", packetWorkflow, {
      packetId: "01",
      slug: "ci-gate-fail-closed",
      lane: laneA,
      integrationPath: integration,
      baseRef: INTEGRATION_BRANCH,
      branch: "pkt/01-ci-gate-fail-closed",
      maxIterations,
      stepTimeout,
    });

    if (p1.outcome !== "completed") {
      p1result = {
        packetId: "01",
        status: "BLOCKED",
        commit: "",
        reason: `packet run ${p1.outcome}: ${p1.reason}`,
      };
    } else if (p1.value.status === "SKIPPED") {
      p1result = { packetId: "01", status: "SKIPPED", commit: "", reason: "already implemented" };
    } else if (p1.value.status !== "COMPLETED" || !p1.value.commit) {
      p1result = {
        packetId: "01",
        status: p1.value.status,
        commit: p1.value.commit,
        reason: p1.value.remainingIssues.join("; ") || "packet did not complete",
      };
    } else {
      const land = yield* within(
        "integration-landing",
        { limit: 1 },
        invoke("land-01", landingWorkflow, {
          packetId: "01",
          slug: "ci-gate-fail-closed",
          branch: "pkt/01-ci-gate-fail-closed",
          lanePath: laneA,
          laneCommit: p1.value.commit,
          integrationPath: integration,
          integrationBranch: INTEGRATION_BRANCH,
        }),
      );
      p1result =
        land.outcome === "completed" && land.value.ok
          ? {
              packetId: "01",
              status: "COMPLETED",
              commit: p1.value.commit,
              reason: `landed at ${land.value.integrationSha}`,
            }
          : {
              packetId: "01",
              status: "LAND_FAILED",
              commit: p1.value.commit,
              reason: land.outcome === "completed" ? land.value.notes : land.reason,
            };
    }

    if (p1result.status !== "COMPLETED" && p1result.status !== "SKIPPED") {
      return {
        status: "BLOCKED" as const,
        integrationPath: integration,
        integrationBranch: INTEGRATION_BRANCH,
        integrationSha: boot.value.baseSha,
        packet01: p1result,
        lanes: [],
        remainingIssues: [
          "packet 01 did not land; every other packet depends on it",
          p1result.reason,
        ],
      };
    }

    // 2. Both lanes in parallel, each packet landed single-flight.
    const lanes = yield* Effect.all(
      [
        runLane(laneA, LANE_A_QUEUE, input, maxIterations, stepTimeout, integration),
        runLane(laneB, LANE_B_QUEUE, input, maxIterations, stepTimeout, integration),
      ],
      { concurrency: 2 },
    );

    // 3. Final verification on the warm lane checkout after both lanes are done.
    let finalVerify: FinalVerifyResult | undefined = undefined;
    if (runFinalVerify) {
      const verifyAttempt = yield* agent.try("final-verify", {
        project: laneB,
        model: DEEPSEEK,
        title: "rust-audit final verify",
        runtimeMode: "full-access",
        timeout: "6 hours",
        returns: FinalVerifyResult,
        brief: [
          "You are the program-level verifier for the rust audit remediation branch.",
          `Work in ${laneB}. Integration checkout: ${integration}.`,
          "",
          `1. Stash leftovers if dirty (keep the stash), then \`git fetch ${integration} +refs/heads/${INTEGRATION_BRANCH}:refs/remotes/integration/${INTEGRATION_BRANCH}\``,
          `2. \`git checkout -B ${INTEGRATION_BRANCH} refs/remotes/integration/${INTEGRATION_BRANCH}\` and \`git reset --hard refs/remotes/integration/${INTEGRATION_BRANCH}\`.`,
          "   Never fetch into a checked-out local integration branch; use the remote-tracking ref.",
          "3. Confirm the packet merges are ancestors: `git log --oneline --merges --grep='merge(rust-audit)'` and the §6 ledger rows.",
          "4. Run and capture literal PASS/FAIL evidence for:",
          "- `cargo build --workspace`",
          "- `cargo check --workspace --all-targets`",
          "- `cargo clippy --workspace --all-targets -- -D warnings`",
          "- `cargo xtask check-literals`",
          "- `cargo xtask check-test-quality`",
          "- `cargo xtask check-fmt`",
          "- `cargo xtask build-guests --check; echo \"exit=$?\"`",
          "- `cargo xtask test --summary --workspace` (allowed here: program closure requires it; every narrow packet command already passed)",
          "",
          "Do not fix code. Return FinalVerifyResult exactly; a run without a non-zero pass count is not evidence.",
        ].join("\n"),
      });
      if (verifyAttempt.outcome === "done") finalVerify = verifyAttempt.value;
    }

    const failedLanes = lanes.flatMap((l: LaneReport.Type) =>
      l.results
        .filter((r: LanePacketResult.Type) => r.status !== "COMPLETED" && r.status !== "SKIPPED")
        .map((r: LanePacketResult.Type) => `${r.packetId} ${r.status}: ${r.reason}`),
    );
    const finalOk =
      finalVerify === undefined ||
      (finalVerify.allPassed && finalVerify.checks.every((c) => c.passed));

    return {
      status: failedLanes.length === 0 && finalOk ? ("COMPLETED" as const) : ("PARTIAL" as const),
      integrationPath: integration,
      integrationBranch: INTEGRATION_BRANCH,
      integrationSha: boot.value.baseSha,
      packet01: p1result,
      lanes,
      finalVerify,
      remainingIssues: failedLanes,
    };
  }),
);

// ---------------------------------------------------------------- helpers used by packet workflow

function packetFailure(
  meta: { id: string; slug: string },
  baseSha: string,
  reviewVerdict: string,
  reason: string,
  plan?: PacketPlan.Type,
  stepStatuses?: Array<{
    stepId: string;
    status: "DONE" | "PARTIAL" | "BLOCKED";
    evidence: string;
  }>,
): PacketReport.Type {
  return {
    packetId: meta.id,
    status: "BLOCKED",
    commit: "",
    docsCommit: "",
    baseSha,
    reviewVerdict,
    iterations: 0,
    stepStatuses: stepStatuses ?? [],
    checks: [],
    remainingIssues: [reason, ...(plan?.deviationsRecorded ?? [])],
  };
}
