// The one mark a Claude tab shows on the tab strip: it waits for the person, it works, a turn
// ended that nobody has seen, or only what it left in the background still runs. Nothing is asked
// of the CLI: the chat already knows them all.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { type ChatState, isBusy, isWaitedFor } from './chatModel';
import { useChatStore } from './chatStore';
import { runningCount } from './tasks/panelTasks';
import * as daemon from './viewer/daemonChat';

export type TabActivity = 'waiting' | 'working' | 'unseen' | 'tasks';

function isWaiting(chat: ChatState): boolean {
  if (chat.attention !== null) return true;
  // Cards that wait are the newest rows: looking from the end finds them first.
  for (let index = chat.items.length - 1; index >= 0; index -= 1) {
    const item = chat.items[index];
    if (item && isWaitedFor(item) && !item.isAnswering) return true;
  }
  return false;
}

/**
 * Waiting, then working, then unseen, then background tasks; null unless the chat is active, or
 * waits for an answer in its terminal to become so. A task may run for days (a dev server), so it
 * never hides that a turn ended. What ended on screen is no news.
 */
export function tabActivityOf(chat: ChatState | undefined, isOnScreen = false): TabActivity | null {
  if (chat?.startPrompt) return 'waiting';
  if (chat?.phase !== 'active') return null;
  if (isWaiting(chat)) return 'waiting';
  if (isBusy(chat)) return 'working';
  if (chat.hasUnseenEnd && !isOnScreen) return 'unseen';
  return runningCount(chat.tasks) > 0 ? 'tasks' : null;
}

/** The tab's mark. The selected tab of its account never shows the unseen one. */
export function useTabActivity(tabId: string): TabActivity | null {
  const isSelected = useTerminalStore((state) => {
    const slot = state.tabs[tabId]?.slot;
    return slot !== undefined && state.active[slot] === tabId;
  });
  return useChatStore((state) => tabActivityOf(state.chats[tabId], isSelected));
}

/** The person has seen the tab since its last turn ended. */
export function markSeen(tabId: string): void {
  daemon.markSeen(tabId);
}
