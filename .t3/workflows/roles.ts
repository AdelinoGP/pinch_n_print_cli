// Shared provider/model tier table for all Pinch 'n Print T3 Workflows.
// Update TIERS / DEEPSEEK_PROVIDERS here to rotate models across every PnP workflow at once.

export const DEFAULT_PROJECT = "D:\\slicerProject\\pinch_n_print_cli";

export const DEEPSEEK_PROVIDERS = {
  "ollama-cloud": {
    instanceId: "opencode",
    model: "ollama-cloud/deepseek-v4.1-flash",
    options: [{ id: "variant", value: "max" }],
  },
  mistral: {
    instanceId: "acpRegistry_mistral_vibe",
    model: "deepseek-v4-1-flash-1017",
    options: [
      { id: "mode", value: "auto-approve" },
      { id: "thinking", value: "max" },
    ],
  },
} as const;

export type DeepSeekProvider = "auto" | keyof typeof DEEPSEEK_PROVIDERS;

const DEEPSEEK_POOL = [
  DEEPSEEK_PROVIDERS["ollama-cloud"],
  DEEPSEEK_PROVIDERS.mistral,
] as const;

export const TIERS = {
  cheap: DEEPSEEK_PROVIDERS["ollama-cloud"],
  cheapMistral: DEEPSEEK_PROVIDERS.mistral,
  mid: {
    instanceId: "claudeAgent",
    model: "claude-sonnet-5-5",
  },
  strong: {
    instanceId: "claudeAgent",
    model: "claude-opus-5-5",
    options: [{ id: "effort", value: "high" }],
  },
} as const;

// Deterministic FNV-1a 32-bit hash so durable workflow replays pick the exact same provider.
function hashSeed(seed: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < seed.length; i++) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

export function pickDeepSeek(
  seed: string,
  slot = 0,
  preferred: DeepSeekProvider = "auto",
) {
  if (preferred !== "auto") {
    return DEEPSEEK_PROVIDERS[preferred];
  }
  const index = (hashSeed(seed) + slot) % DEEPSEEK_POOL.length;
  return DEEPSEEK_POOL[index];
}

// Spreads DeepSeek usage ~50/50 across Ollama Cloud and Mistral Vibe both across runs
// (via the deterministic seed hash) and across roles within a single run (via slot offsets).
export function resolveRoles(seed: string, preferred: DeepSeekProvider = "auto") {
  return {
    recon: pickDeepSeek(seed, 0, preferred),
    implementer: pickDeepSeek(seed, 1, preferred),
    verifier: pickDeepSeek(seed, 0, preferred),
    planner: TIERS.mid,
    reviewer: TIERS.strong,
  };
}

export const ROLES = {
  recon: TIERS.cheap,
  implementer: TIERS.cheap,
  verifier: TIERS.cheap,
  planner: TIERS.mid,
  reviewer: TIERS.strong,
};
