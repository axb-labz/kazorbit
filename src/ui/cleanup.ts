/** The cleanup commands, used by a project's Storage tab and by the toolkit. */
import { call } from "./api";
import { cleanupProblem } from "./format";
import type { CleanupPlan, CleanupReceipt, Quarantined } from "./types";

export const planSize = (plan: CleanupPlan) => plan.items.reduce((sum, i) => sum + i.estimated_bytes, 0);

export const previewCleanup = (projectId: string) => call<CleanupPlan>("cleanup_preview", { projectId });

/** Moves what the plan lists. Anything short of all of it is thrown. */
export async function quarantine(projectId: string, plan: CleanupPlan) {
  const receipt = await call<CleanupReceipt>("execute_cleanup", { projectId, plan, confirmed: true });
  if (receipt.state !== "completed") throw cleanupProblem(receipt);
  return receipt;
}

export const listQuarantine = (projectId: string) => call<Quarantined[]>("list_quarantine", { projectId });

export const restoreQuarantined = (projectId: string, id: string) =>
  call("restore_quarantined", { projectId, id });

/** Resolves to the number of bytes freed. */
export const purgeQuarantine = (projectId: string) => call<number>("purge_quarantine", { projectId });
