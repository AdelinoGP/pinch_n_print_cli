// T3 Code workflow: read-only adversarial spec-review for Pinch 'n Print.
//
// Pipeline:
//   1. recon-verify       -> DeepSeek V4.1 Flash (auto-spread across Ollama Cloud & Mistral Vibe)
//   2. adversarial-review -> Claude Agent (claude-opus-5-5, effort=high)
//
// Start manually from the T3 Workflows UI (Command Palette -> "Open workflows")
// with payload e.g.:
//   { "target": "257b-brim-ears", "scope": "packet" }
//   { "target": "HEAD~1", "scope": "code" }
//
// Loaded by C:\Users\agpen\.t3\workflows\pinch-spec-review.ts.

import { DEFAULT_PROJECT, resolveRoles } from "./roles.ts";

const { workflow, agent, title } = T3;

const Scope = Schema.Literals(["packet", "code", "session"]);
const DeepSeekProvider = Schema.Literals(["auto", "ollama-cloud", "mistral"]);

const Payload = Schema.Struct({
  target: Schema.String,
  scope: Schema.optional(Scope),
  project: Schema.optional(Schema.String),
  deepseekProvider: Schema.optional(DeepSeekProvider),
});

const ReconReport = Schema.Struct({
  resolvedScope: Scope,
  targetPathOrRef: Schema.String,
  referenceWorkflowRead: Schema.String,
  gitBranch: Schema.String,
  gitStatusSummary: Schema.String,
  filesExamined: Schema.Array(Schema.String),
  verificationChecks: Schema.Array(
    Schema.Struct({
      command: Schema.String,
      passed: Schema.Boolean,
      summary: Schema.String,
    }),
  ),
  keyFacts: Schema.Array(Schema.String),
  openQuestions: Schema.Array(Schema.String),
});

const Finding = Schema.Struct({
  severity: Schema.Literals(["blocker", "warning", "note"]),
  location: Schema.String,
  issue: Schema.String,
  evidence: Schema.String,
});

const ReviewVerdict = Schema.Struct({
  verdict: Schema.Literals([
    "APPROVED",
    "APPROVED WITH NOTES",
    "CHANGES REQUESTED",
    "BLOCKED",
    "DEFERRED",
    "SHIP",
    "DO NOT SHIP",
  ]),
  scope: Scope,
  target: Schema.String,
  summary: Schema.String,
  findings: Schema.Array(Finding),
  evidenceChecked: Schema.Array(Schema.String),
});

workflow(
  "pinch-spec-review",
  {
    version: 1,
    payload: Payload,
    returns: ReviewVerdict,
  },
  Effect.fn(function* (input) {
    const project = input.project ?? DEFAULT_PROJECT;
    const scopeHint = input.scope ?? "auto-detect from target";
    const roles = resolveRoles(
      `pinch-spec-review:${input.target}:${scopeHint}`,
      input.deepseekProvider ?? "auto",
    );

    yield* title(`spec-review: ${input.target}`);

    const { value: recon } = yield* agent("recon-verify", {
      project,
      model: roles.recon,
      title: `recon: ${input.target}`,
      runtimeMode: "full-access",
      timeout: "15 minutes",
      returns: ReconReport,
      brief: [
        "You are the Recon/Verifier agent for a strictly READ-ONLY Pinch 'n Print review.",
        "Do NOT edit, create, or delete any tracked files, and do NOT make commits.",
        "",
        `Target: ${input.target}`,
        `Requested scope: ${scopeHint}`,
        "",
        "Instructions:",
        "1. Read `.agents/skills/spec-review/SKILL.md` and the matching reference workflow file (`packet-review.md`, `code-review.md`, or `session-audit.md`).",
        "2. Inspect git status, current branch, and the relevant packet files (`docs/spec_packets/...`) or diff/files for the target.",
        "3. Run any lightweight read-only verification commands needed to gather concrete evidence (capture literal pass/fail summaries).",
        "4. Return a complete, factual ReconReport JSON object with exact file paths, check results, key facts, and any suspicious areas for the Reviewer to double-check.",
      ].join("\n"),
    });

    const { value: review } = yield* agent("adversarial-review", {
      project,
      model: roles.reviewer,
      title: `review: ${input.target}`,
      runtimeMode: "full-access",
      timeout: "20 minutes",
      returns: ReviewVerdict,
      brief: [
        "You are the independent Adversarial Reviewer for Pinch 'n Print.",
        "This review is strictly READ-ONLY: do NOT modify repository files or create commits.",
        "",
        `Target: ${input.target}`,
        `Resolved scope: ${recon.resolvedScope}`,
        "",
        "Instructions:",
        "1. Read `.agents/skills/spec-review/SKILL.md` and the reference file named in the recon report.",
        "2. Use the Recon/Verifier report below as a starting index, then independently verify every high-risk claim, acceptance criterion, and architecture-contract rule directly against the repository.",
        "3. Produce an evidence-based ReviewVerdict using the exact verdict vocabulary for the scope.",
        "",
        "Recon/Verifier report:",
        JSON.stringify(recon, null, 2),
      ].join("\n"),
    });

    return review;
  }),
);
