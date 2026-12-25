import { logChatTab } from '@/features/claudeChat/sessionLog';
import { forgetCloseAsk } from '@/features/claudeChat/worktree/worktreeClose';
import { worktreeLaunchEnded } from '@/features/claudeChat/worktree/worktreeLaunch';
import type { Signal, StreamEvent } from '@/ipc/types';
import { entries } from './terminalEntries';
import { type TerminalTab, useTerminalStore } from './terminalStore';

/** What a session tells its tab: started, ended, or failed. */
export type TabPatch = Partial<
  Pick<TerminalTab, 'phase' | 'exitCode' | 'endedByStop' | 'error' | 'held' | 'isPast'>
>;

const SIGNAL_NUMBERS: Record<Signal, number> = {
  HUP: 1,
  INT: 2,
  QUIT: 3,
  ILL: 4,
  TRAP: 5,
  ABRT: 6,
  FPE: 8,
  KILL: 9,
  SEGV: 11,
  PIPE: 13,
  ALRM: 14,
  TERM: 15,
};

export function updateAccountTab(tabId: string, patch: TabPatch): void {
  useTerminalStore.getState().updateTab(tabId, patch);
}

export function isChatTab(tabId: string): boolean {
  const tab = useTerminalStore.getState().tabs[tabId];
  return tab?.kind === 'claude' && tab.chat;
}

/** What a session's control messages do to its tab: progress, ready, a stop, exit, failure. */
export function handleEvent(
  tabId: string,
  event: StreamEvent,
  updateTab: (tabId: string, patch: TabPatch) => void,
): void {
  if ('progress' in event) updateTab(tabId, { phase: 'starting' });
  else if ('ready' in event) {
    updateTab(tabId, { phase: 'ready', error: null, exitCode: null, endedByStop: false });
  } else if ('notice' in event) {
    if (event.notice.code === 'instance_stopping') updateTab(tabId, { endedByStop: true });
  } else if ('exit' in event) {
    const { exit } = event;
    const exitCode = 'code' in exit ? exit.code : 128 + SIGNAL_NUMBERS[exit.signal];
    if (isChatTab(tabId)) logChatTab(tabId, "a chat tab's claude ended", { code: exitCode });
    updateTab(tabId, { phase: 'exited', exitCode });
    // A question about closing the tab was about the session that just ended.
    forgetCloseAsk(tabId);
    // A `claude` that could not start in its worktree gives the tab's first message back.
    worktreeLaunchEnded(tabId);
    entries.get(tabId)?.terminal.blur();
  } else if ('error' in event) {
    if (isChatTab(tabId)) {
      logChatTab(tabId, "a chat tab's claude failed", { error: event.error.code });
    }
    updateTab(tabId, { phase: 'failed', error: event.error });
    forgetCloseAsk(tabId);
  }
}
