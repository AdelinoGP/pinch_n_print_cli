// T3 Code workflow: Swarm (Planner-Worker spec packet implementation) for Pinch 'n Print.
//
// Mirrors `.agents/skills/swarm/SKILL.md`:
//   1. load-and-plan   -> Claude Sonnet 5.5 (reads packet, sanity-checks tree, builds step ledger)
//   2. implement-step  -> DeepSeek V4.1 Flash (auto-spread across Ollama Cloud & Mistral Vibe)
//   3. workspace-verify-> DeepSeek V4.1 Flash (opposite provider from implementer in auto mode)
//   4. review-pass-N   -> Claude Opus 5.5 effort=high (cold adversarial spec-review)
//      fix-pass-N      -> DeepSeek V4.1 Flash (continued implementer thread)
//   5. close-packet    -> Claude Sonnet 5.5 (sets status: implemented only on full APPROVED)
//
// Example payload:
//   { "packet": "257b-brim-ears", "mode": "implement", "stepTimeout": "12 hours" }
//
// `stepTimeout` bounds each implementer/fix attempt. Default 12 hours; raise it
// per run for unusually large packets, e.g. "24 hours" or "2 days".

import { DEFAULT_PROJECT, resolveRoles } from "./roles.ts";

const { workflow, agent, title } = T3;

const Mode = Schema.Literals(["implement", "refine-draft", "review-only"]);
const DeepSeekProvider = Schema.Literals(["auto", "ollama-cloud", "mistral"]);

const Payload = Schema.Struct({
  packet: Schema.String,
  mode: Schema.optional(Mode),
  maxIterations: Schema.optional(Schema.Number),
  scope: Schema.optional(Schema.Array(Schema.String)),
  baseBranch: Schema.optional(Schema.String),
  project: Schema.optional(Schema.String),
  deepseekProvider: Schema.optional(DeepSeekProvider),
  stepTimeout: Schema.optional(Schema.String),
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

const SwarmReport = Schema.Struct({
  packet: Schema.String,
  status: Schema.Literals(["COMPLETED", "PARTIAL", "BLOCKED"]),
  mode: Mode,
  iterations: Schema.Number,
  steps: Schema.Array(
    Schema.Struct({
      stepId: Schema.String,
      status: Schema.Literals(["DONE", "PARTIAL", "BLOCKED"]),
      evidence: Schema.String,
    }),
  ),
  reviewVerdict: Schema.String,
  packetChanges: Schema.Array(Schema.String),
  remainingIssues: Schema.Array(Schema.String),
});

const REVIEWER_CHARTER =
  "You did not write this code; review it cold and bias toward finding problems. Burden of proof is on the implementation: an AC without passing evidence is FAIL, a claim you cannot trace to file:line is [unverified], and any [unverified] load-bearing row caps the verdict at CHANGES REQUESTED. Return the evidence line behind every PASS.";

workflow(
  "pinch-swarm",
  {
    version: 1,
    payload: Payload,
    returns: SwarmReport,
  },
  Effect.fn(function* (input) {
    const project = input.project ?? DEFAULT_PROJECT;
    const mode = input.mode ?? "implement";
    const roles = resolveRoles(
      `pinch-swarm:${input.packet}`,
      input.deepseekProvider ?? "auto",
    );
    const maxIterations = Math.max(1, Math.min(4, Math.floor(input.maxIterations ?? 4)));
    const stepTimeout = input.stepTimeout?.trim() || "12 hours";
    const workspace =
      input.baseBranch !== undefined && input.baseBranch.trim().length > 0
        ? { type: "worktree" as const, baseRef: input.baseBranch.trim() }
        : undefined;

    yield* title(`swarm (${mode}): ${input.packet}`);

    // 1. Load packet & build step ledger (Planner - Claude Sonnet 5.5)
    const { value: plan } = yield* agent("load-and-plan", {
      project,
      model: roles.planner,
      title: `swarm plan: ${input.packet}`,
      workspace,
      runtimeMode: "full-access",
      timeout: "30 minutes",
      returns: PacketPlan,
      brief: [
        "You are the Swarm Planner for Pinch 'n Print.",
        "Read `.agents/skills/swarm/SKILL.md` and `docs/spec_packets/README.md` first.",
        "",
        `Packet: ${input.packet}`,
        `Mode: ${mode}`,
        input.scope && input.scope.length > 0 ? `Scope filter (only these steps): ${input.scope.join(", ")}` : "Scope: full packet",
        "",
        "Instructions:",
        "1. Load `packet.spec.md` and `implementation-plan.md` (and any legacy/predecessor files per SKILL.md §1).",
        "2. Sanity-check cited symbols, test binaries, and prerequisites against the current tree.",
        "3. If mode is `refine-draft`: update only the packet docs, run the authoring checklist, and return with empty `steps`.",
        "4. If mode is `review-only`: do NOT edit any files; return the packet metadata and ACs.",
        "5. If mode is `implement`: if there are `[BLOCK]` questions or unmet prerequisites, set `blockedReason`. Otherwise build the ordered step ledger with verbatim step blocks and applicable gotchas.",
        "6. Do NOT implement code in this step and do NOT commit.",
      ].join("\n"),
    });

    if (mode === "refine-draft") {
      return {
        packet: input.packet,
        status: plan.blockedReason ? ("BLOCKED" as const) : ("COMPLETED" as const),
        mode,
        iterations: 0,
        steps: [],
        reviewVerdict: "N/A (refine-draft)",
        packetChanges: plan.deviationsRecorded,
        remainingIssues: plan.blockedReason ? [plan.blockedReason] : [],
      };
    }

    if (mode === "review-only") {
      const { value: review } = yield* agent("review-only-audit", {
        project,
        model: roles.reviewer,
        title: `swarm audit: ${input.packet}`,
        runtimeMode: "full-access",
        timeout: "45 minutes",
        returns: PacketReviewVerdict,
        brief: [
          "Run a strictly READ-ONLY full `spec-review` packet-scope audit. Do NOT edit files or commit.",
          `Packet: ${plan.packetPath}`,
          "",
          REVIEWER_CHARTER,
          "",
          "Read `.agents/skills/spec-review/SKILL.md` and `.agents/skills/spec-review/references/packet-review.md`.",
          "Return PacketReviewVerdict with concrete file:line evidence behind every PASS.",
        ].join("\n"),
      });

      return {
        packet: input.packet,
        status: review.verdict === "APPROVED" || review.verdict === "APPROVED WITH NOTES" ? ("COMPLETED" as const) : ("PARTIAL" as const),
        mode,
        iterations: 1,
        steps: [],
        reviewVerdict: review.verdict,
        packetChanges: [],
        remainingIssues: review.findings.map((f) => `[${f.severity}] ${f.location}: ${f.issue}`),
      };
    }

    if (plan.blockedReason) {
      return {
        packet: input.packet,
        status: "BLOCKED" as const,
        mode,
        iterations: 0,
        steps: [],
        reviewVerdict: "BLOCKED_BEFORE_DISPATCH",
        packetChanges: plan.deviationsRecorded,
        remainingIssues: [plan.blockedReason],
      };
    }

    // 2. Dispatch Implementer steps on a single continued thread (DeepSeek V4.1 Flash)
    let implThread: { threadId: string; environment?: string } | undefined = undefined;
    const stepSummaries: Array<{ stepId: string; status: "DONE" | "PARTIAL" | "BLOCKED"; evidence: string }> = [];

    for (let i = 0; i < plan.steps.length; i++) {
      const s = plan.steps[i];
      const stepBrief = [
        `You are a Swarm Implementer worker executing step ${i + 1}/${plan.steps.length}: ${s.id} — ${s.title}.`,
        "",
        `Packet: ${plan.packetPath}`,
        `Goal: ${plan.packetGoal}`,
        `Acceptance criteria:\n- ${plan.acceptanceCriteria.join("\n- ")}`,
        "",
        "Step block (verbatim from implementation-plan.md):",
        s.stepBlockVerbatim,
        "",
        s.applicableGotchas.length > 0 ? `Applicable gotchas:\n- ${s.applicableGotchas.join("\n- ")}` : "",
        `Verify command: ${s.verifyCommand}`,
        `Done when: ${s.doneWhen}`,
        "",
        "Rules:",
        "- Edit only files in this step's surface unless required (and explain why if so).",
        "- Run the verify command after edits and capture literal PASS/FAIL evidence.",
        "- Do NOT commit or create branches.",
      ].join("\n");

      const res =
        implThread === undefined
          ? yield* agent(`implement-${i + 1}-${s.id}`, {
              project,
              model: roles.implementer,
              title: `swarm impl: ${input.packet}`,
              workspace,
              runtimeMode: "full-access",
              timeout: stepTimeout,
              returns: WorkerStepResult,
              brief: stepBrief,
            })
          : yield* agent(`implement-${i + 1}-${s.id}`, {
              thread: implThread,
              timeout: stepTimeout,
              returns: WorkerStepResult,
              brief: stepBrief,
            });

      implThread = res.thread;
      const evidence =
        res.value.commands.map((c) => `${c.passed ? "PASS" : "FAIL"}: ${c.command} (${c.evidenceLine})`).join("; ") ||
        res.value.notes;
      stepSummaries.push({ stepId: s.id, status: res.value.status, evidence });

      if (res.value.status === "BLOCKED") {
        return {
          packet: input.packet,
          status: "BLOCKED" as const,
          mode,
          iterations: 0,
          steps: stepSummaries,
          reviewVerdict: "NOT_REACHED",
          packetChanges: plan.deviationsRecorded,
          remainingIssues: [`Step ${s.id} blocked: ${res.value.notes}`],
        };
      }
    }

    // 3. Workspace verification gate (Verifier - DeepSeek V4.1 Flash, opposite provider from implementer)
    const { value: verification } = yield* agent("workspace-verify", {
      project,
      model: roles.verifier,
      title: `swarm verify: ${input.packet}`,
      runtimeMode: "full-access",
      timeout: "90 minutes",
      returns: VerificationSummary,
      brief: [
        "You are the Swarm Verifier. Run the required closure verification commands (do NOT edit code or commit):",
        "- `cargo build --workspace`",
        "- `cargo clippy --workspace --all-targets -- -D warnings`",
        ...plan.verificationCommands.map((c) => `- ${c}`),
        "",
        "Follow AGENTS.md §Test Discipline. Return literal PASS/FAIL evidence lines for every command.",
      ].join("\n"),
    });

    // 4. Cold adversarial review + fix loop (Reviewer - Claude Opus 5.5)
    let iterations = 0;
    let finalReview: {
      verdict: "APPROVED" | "APPROVED WITH NOTES" | "CHANGES REQUESTED" | "BLOCKED" | "DEFERRED";
      summary: string;
      findings: ReadonlyArray<{
        severity: "blocker" | "warning" | "note";
        kind: "packet-defect" | "implementation-defect";
        location: string;
        issue: string;
        evidence: string;
      }>;
      evidenceLines: ReadonlyArray<string>;
    } = {
      verdict: "CHANGES REQUESTED",
      summary: "Review not executed.",
      findings: [],
      evidenceLines: [],
    };

    for (let iter = 1; iter <= maxIterations; iter++) {
      iterations = iter;
      const { value: review } = yield* agent(`review-iter-${iter}`, {
        project,
        model: roles.reviewer,
        title: `swarm review #${iter}: ${input.packet}`,
        runtimeMode: "full-access",
        timeout: "45 minutes",
        returns: PacketReviewVerdict,
        brief: [
          `Run a full READ-ONLY spec-review (packet scope) for ${plan.packetPath} (iteration ${iter}/${maxIterations}).`,
          "Read `.agents/skills/spec-review/SKILL.md` and `.agents/skills/spec-review/references/packet-review.md`.",
          "",
          REVIEWER_CHARTER,
          "",
          "Recent verification results (reuse valid evidence where tree is unchanged):",
          JSON.stringify(verification, null, 2),
          "",
          "Do NOT edit files or commit. Return PacketReviewVerdict.",
        ].join("\n"),
      });

      finalReview = review;

      if (
        review.verdict === "APPROVED" ||
        review.verdict === "APPROVED WITH NOTES" ||
        review.verdict === "BLOCKED" ||
        review.verdict === "DEFERRED" ||
        iter === maxIterations ||
        implThread === undefined
      ) {
        break;
      }

      const blockers = review.findings.filter((f) => f.severity === "blocker");
      yield* agent(`fix-iter-${iter}`, {
        thread: implThread,
        timeout: stepTimeout,
        returns: WorkerStepResult,
        brief: [
          `Review iteration ${iter} returned CHANGES REQUESTED. Fix all blocker findings below and re-run affected verification commands.`,
          "",
          "Review summary:",
          review.summary,
          "",
          "Findings to fix:",
          JSON.stringify(blockers.length > 0 ? blockers : review.findings, null, 2),
          "",
          "Do NOT commit. Return WorkerStepResult with PASS/FAIL evidence.",
        ].join("\n"),
      });
    }

    // 5. Close packet if full review approved and run was not step-scoped
    const isScoped = input.scope !== undefined && input.scope.length > 0;
    const reviewApproved =
      finalReview.verdict === "APPROVED" || finalReview.verdict === "APPROVED WITH NOTES";
    const packetChanges = [...plan.deviationsRecorded];

    if (reviewApproved && !isScoped) {
      const { value: closed } = yield* agent("close-packet", {
        project,
        model: roles.planner,
        title: `swarm close: ${input.packet}`,
        runtimeMode: "full-access",
        timeout: "20 minutes",
        returns: CloseResult,
        brief: [
          `Close packet ${plan.packetPath} per `.concat("`.agents/skills/swarm/SKILL.md` §5:"),
          "1. Set `status: implemented` in `packet.spec.md`.",
          "2. If this packet has `supersedes:`, set the predecessor's `status: superseded` and `superseded_by:`.",
          "3. Apply any remaining Docs impact edits if noted:",
          plan.docsImpactNotes || "(none)",
          "4. Do NOT commit or push.",
        ].join("\n"),
      });
      packetChanges.push(...closed.packetChanges);
    }

    const finalStatus =
      reviewApproved && !isScoped ? ("COMPLETED" as const) : ("PARTIAL" as const);

    return {
      packet: input.packet,
      status: finalStatus,
      mode,
      iterations,
      steps: stepSummaries,
      reviewVerdict: finalReview.verdict,
      packetChanges,
      remainingIssues: finalReview.findings
        .filter((f) => f.severity !== "note")
        .map((f) => `[${f.severity}/${f.kind}] ${f.location}: ${f.issue}`),
    };
  }),
);
