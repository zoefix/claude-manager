// What subagents did that the tasks panel does not list, as those of an earlier turn: each is read
// once the person opens it (`readPastAgent.ts`), and kept for as long as the tab is there.
import { create } from 'zustand';
import type { BackgroundTask } from './taskModel';

/** Why one cannot be shown: its account is not running, its record is gone, or it was not read. */
export type AgentProblem = 'accountOff' | 'gone' | 'unread';

export type PastAgent =
  | { state: 'reading' }
  | { state: 'read'; task: BackgroundTask }
  | { state: 'failed'; why: AgentProblem };

interface PastAgents {
  /** By tab, then by the item that started each. */
  tabs: Readonly<Record<string, Readonly<Record<string, PastAgent>>>>;
}

export const usePastAgents = create<PastAgents>()(() => ({ tabs: {} }));

export function pastAgentOf(tabId: string, item: string): PastAgent | undefined {
  return usePastAgents.getState().tabs[tabId]?.[item];
}

export function putPastAgent(tabId: string, item: string, agent: PastAgent): void {
  usePastAgents.setState(({ tabs }) => ({
    tabs: { ...tabs, [tabId]: { ...tabs[tabId], [item]: agent } },
  }));
}

export function forgetPastAgents(tabId: string): void {
  if (!usePastAgents.getState().tabs[tabId]) return;
  usePastAgents.setState((state) => {
    const { [tabId]: _removed, ...tabs } = state.tabs;
    return { tabs };
  });
}
