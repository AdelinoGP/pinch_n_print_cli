// Shared provider/model tier table for all Pinch 'n Print T3 Workflows.
// Update TIERS here to rotate models across every PnP workflow at once.

export const DEFAULT_PROJECT = "D:\\slicerProject\\pinch_n_print_cli";

export const TIERS = {
  cheap: {
    instanceId: "opencode",
    model: "ollama-cloud/deepseek-v4.1-flash",
    options: [{ id: "variant", value: "max" }],
  },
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

export const ROLES = {
  recon: TIERS.cheap,
  implementer: TIERS.cheap,
  verifier: TIERS.cheap,
  planner: TIERS.mid,
  reviewer: TIERS.strong,
};
