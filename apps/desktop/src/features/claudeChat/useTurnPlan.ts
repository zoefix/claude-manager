// The task list the running turn wrote. The background service starts every turn without one
// (`Desktop::turn_started`), but its word that a turn started and the state it cleared travel
// apart: the state comes up to a quarter second later, and a turn taken up from the waiting list
// follows the last one without a pause. A list already there as a turn starts is an earlier
// turn's: it stays back until it goes or changes.
import { useState } from 'react';
import type { PlanItem } from './protocol';

const NO_PLAN: readonly PlanItem[] = [];

function isSamePlan(a: readonly PlanItem[], b: readonly PlanItem[]): boolean {
  return (
    a.length === b.length &&
    a.every((item, index) => item.content === b[index]?.content && item.status === b[index]?.status)
  );
}

/** `plan` as the turn that started at `turnStartedAt` wrote it; none while an earlier one stays. */
export function useTurnPlan(
  plan: readonly PlanItem[],
  turnStartedAt: number | null,
): readonly PlanItem[] {
  const [turn, setTurn] = useState(turnStartedAt);
  const [carried, setCarried] = useState<readonly PlanItem[] | null>(null);
  let held = carried;
  if (turnStartedAt !== turn) {
    setTurn(turnStartedAt);
    held = turnStartedAt !== null && plan.length > 0 ? plan : null;
    setCarried(held);
  } else if (held && (plan.length === 0 || !isSamePlan(plan, held))) {
    held = null;
    setCarried(null);
  }
  return held ? NO_PLAN : plan;
}
