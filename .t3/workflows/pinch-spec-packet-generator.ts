// T3 Code workflow: Spec Packet Generator for Pinch 'n Print.
//
// Mirrors `.agents/skills/spec-packet-generator/SKILL.md`:
//   1. ground-in-tree  -> DeepSeek V4.1 Flash (auto-spread across Ollama Cloud & Mistral Vibe)
//   2. confirm-packet  -> Human gate via ask() (unless skipConfirmation=true)
//   3. author-packet   -> Claude Sonnet 5.5 (writes packet.spec.md + implementation-plan.md)
//   4. preflight-check -> Claude Opus 5.5 effort=high (cold preflight-checklist audit)
//
// Example payload:
//   { "input": "Make seam placement honour painted blockers", "packetPrefix": "seam-paint" }

import { DEFAULT_PROJECT, resolveRoles } from "./roles.ts";

const { workflow, agent, ask, title } = T3;

const DeepSeekProvider = Schema.Literals(["auto", "ollama-cloud", "mistral"]);

const Payload = Schema.Struct({
  input: Schema.String,
  packetPrefix: Schema.optional(Schema.String),
  packetNumber: Schema.optional(Schema.String),
  packetName: Schema.optional(Schema.String),
  skipConfirmation: Schema.optional(Schema.Boolean),
  project: Schema.optional(Schema.String),
  deepseekProvider: Schema.optional(DeepSeekProvider),
});

const GroundingReport = Schema.Struct({
  proposedPrefix: Schema.String,
  proposedNumber: Schema.String,
  proposedName: Schema.String,
  proposedDirectory: Schema.String,
  directoryAlreadyExists: Schema.Boolean,
  goal: Schema.String,
  inScope: Schema.Array(Schema.String),
  outOfScope: Schema.Array(Schema.String),
  verifiedSymbolsAndPaths: Schema.Array(Schema.String),
  falsifiedClaims: Schema.Array(Schema.String),
  testBinaries: Schema.Array(Schema.String),
  governingDocs: Schema.Array(Schema.String),
});

const AuthoredPacket = Schema.Struct({
  packetPath: Schema.String,
  filesWritten: Schema.Array(Schema.String),
  openQuestions: Schema.Array(Schema.String),
  assumptions: Schema.Array(Schema.String),
});

const PreflightResult = Schema.Struct({
  verdict: Schema.Literals(["PREFLIGHT PASS", "PREFLIGHT BLOCKED"]),
  summary: Schema.String,
  blockingItems: Schema.Array(Schema.String),
  notes: Schema.Array(Schema.String),
});

const GeneratorResult = Schema.Struct({
  status: Schema.Literals(["authored", "rejected", "preflight-blocked"]),
  packetPath: Schema.String,
  preflightVerdict: Schema.String,
  openQuestions: Schema.Array(Schema.String),
  blockingItems: Schema.Array(Schema.String),
  nextAction: Schema.String,
});

workflow(
  "pinch-spec-packet-generator",
  {
    version: 1,
    payload: Payload,
    returns: GeneratorResult,
    asks: {
      packetConfirmation: "Confirm spec packet identity and scope before writing?",
    },
  },
  Effect.fn(function* (input) {
    const project = input.project ?? DEFAULT_PROJECT;
    const shortInput = input.input.trim().split("\n")[0].slice(0, 60);
    const roles = resolveRoles(
      `pinch-spec-packet-generator:${input.packetName ?? shortInput}`,
      input.deepseekProvider ?? "auto",
    );

    yield* title(`spec-packet: ${input.packetName ?? shortInput}`);

    // 1. Understand & ground in the tree (Recon - DeepSeek V4.1 Flash, read-only)
    const { value: ground } = yield* agent("ground-in-tree", {
      project,
      model: roles.recon,
      title: `packet recon: ${input.packetName ?? shortInput}`,
      runtimeMode: "full-access",
      timeout: "15 minutes",
      returns: GroundingReport,
      brief: [
        "You are the Recon agent grounding a new Pinch 'n Print spec packet in the tree.",
        "This step is strictly READ-ONLY: do NOT write or modify any files.",
        "",
        "Read `.agents/skills/spec-packet-generator/SKILL.md`, `docs/spec_packets/README.md`, and `.agents/doc-index.md`.",
        "",
        `Input: ${input.input}`,
        `Requested packet_prefix: ${input.packetPrefix ?? "(derive from plan/scope)"}`,
        `Requested packet_number: ${input.packetNumber ?? "(next free NN for prefix)"}`,
        `Requested packet_name: ${input.packetName ?? "(derive kebab-case slug)"}`,
        "",
        "Instructions:",
        "1. Treat the input as claims; verify every symbol, path, WIT/IR name, prerequisite packet, ADR slot, and test binary against the actual tree.",
        "2. Check `OrcaSlicerDocumented/` if OrcaSlicer parity applies.",
        "3. Check whether the proposed packet directory already exists under `docs/spec_packets/`.",
        "4. Return a factual GroundingReport JSON object.",
      ].join("\n"),
    });

    // 2. Confirm once before writing (unless skipConfirmation=true and directory doesn't exist)
    if (!input.skipConfirmation || ground.directoryAlreadyExists) {
      const decision = yield* ask("confirm-packet", {
        kind: "packetConfirmation",
        title: `Write draft packet ${ground.proposedDirectory}?`,
        choices: [
          {
            value: "approve",
            description: ground.directoryAlreadyExists
              ? "Overwrite/update existing packet directory"
              : "Author packet.spec.md + implementation-plan.md",
          },
          { value: "reject", description: "Abort without writing files", requireReason: true },
        ],
        data: {
          directory: ground.proposedDirectory,
          exists: ground.directoryAlreadyExists,
          goal: ground.goal,
          inScope: ground.inScope,
          outOfScope: ground.outOfScope,
          falsifiedClaims: ground.falsifiedClaims,
        },
      });

      if (decision.choice === "reject") {
        return {
          status: "rejected" as const,
          packetPath: ground.proposedDirectory,
          preflightVerdict: "CANCELLED",
          openQuestions: [],
          blockingItems: [],
          nextAction: `Aborted by user: ${decision.reason ?? "no reason given"}`,
        };
      }
    }

    // 3. Author packet.spec.md + implementation-plan.md (Planner - Claude Sonnet 5.5)
    const { value: authored } = yield* agent("author-packet", {
      project,
      model: roles.planner,
      title: `author packet: ${ground.proposedName}`,
      runtimeMode: "full-access",
      timeout: "20 minutes",
      returns: AuthoredPacket,
      brief: [
        "You are the Spec Packet Author for Pinch 'n Print. Author the packet; NEVER implement code.",
        "Follow `.agents/skills/spec-packet-generator/SKILL.md` strictly:",
        "- Use `.agents/skills/spec-packet-generator/references/templates/packet.spec.md` and `implementation-plan.md`.",
        "- Copy applicable blocks from `references/snippets.md` with their markers.",
        "- Start `status: draft`, leave zero `TBD` or template placeholders.",
        "- Every AC must be plain and checkable with exact names/commands; include negative criteria where applicable.",
        "- Follow AGENTS.md §Test Discipline.",
        "- Do NOT commit.",
        "",
        "Grounding report:",
        JSON.stringify(ground, null, 2),
      ].join("\n"),
    });

    // 4. Cold preflight check (Reviewer - Claude Opus 5.5, read-only)
    const { value: preflight } = yield* agent("preflight-check", {
      project,
      model: roles.reviewer,
      title: `preflight: ${ground.proposedName}`,
      runtimeMode: "full-access",
      timeout: "15 minutes",
      returns: PreflightResult,
      brief: [
        "Run a strictly READ-ONLY cold preflight audit of the newly authored spec packet.",
        `Packet path: ${authored.packetPath}`,
        "",
        "Read `.agents/skills/spec-packet-generator/references/preflight-checklist.md` and verify every item against the tree.",
        "Do NOT edit files or commit. Return PreflightResult.",
      ].join("\n"),
    });

    const passed = preflight.verdict === "PREFLIGHT PASS";
    return {
      status: passed ? ("authored" as const) : ("preflight-blocked" as const),
      packetPath: authored.packetPath,
      preflightVerdict: preflight.verdict,
      openQuestions: authored.openQuestions,
      blockingItems: preflight.blockingItems,
      nextAction: passed
        ? `Ready for pinch-swarm with { "packet": "${authored.packetPath}" }`
        : `Resolve ${preflight.blockingItems.length} preflight blocker(s) before running pinch-swarm.`,
    };
  }),
);
