// Shared provider/model role table for all Pinch 'n Print T3 Workflows.
// Mistral 5 Flash Max is the general implementer; Gemini 4 Neon Medium is the
// independent reviewer. Update these two constants to rotate models globally.

export const DEFAULT_PROJECT = "D:\\slicerProject\\pinch_n_print_cli";

export const MISTRAL_IMPLEMENTER = {
  instanceId: "acpRegistry_mistral_vibe",
  model: "mistral-5-0-flash",
  options: [
    { id: "mode", value: "auto-approve" },
    { id: "thinking", value: "max" },
  ],
} as const;

export const GEMINI_REVIEWER = {
  instanceId: "antigravity",
  model: "gemini-4-neon",
  options: [{ id: "thought_level", value: "medium" }],
} as const;

export const TIERS = {
  general: MISTRAL_IMPLEMENTER,
  reviewer: GEMINI_REVIEWER,
} as const;

export function resolveRoles() {
  return {
    recon: MISTRAL_IMPLEMENTER,
    implementer: MISTRAL_IMPLEMENTER,
    verifier: MISTRAL_IMPLEMENTER,
    planner: MISTRAL_IMPLEMENTER,
    reviewer: GEMINI_REVIEWER,
  };
}

export const ROLES = resolveRoles();
