// What a tab's conversation starts with by whose agent it is with (`provider.ts`): the view a tab
// without a terminal opens in, and the stand-in an agent that names its conversations itself goes
// by until it does, as a fork does. A stand-in is never taken for the tab's own session.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatRef } from '@/ipc/types';
import { holdOwnSession } from '../ownSession';
import { namesConversations } from '../provider';
import { hasTabTerminal, tabProvider } from '../tabProvider';
import { linkOf } from './daemonLink';
import { type ChatViewState, INITIAL_VIEW } from './viewState';

/** With no terminal there is nothing but the chat to show, from the first moment on. */
export function firstView(tabId: string): ChatViewState {
  return hasTabTerminal(tabId) ? INITIAL_VIEW : { ...INITIAL_VIEW, pane: 'chat' };
}

/**
 * The tab's conversation started as `chat`. Its agent has yet to name one that is new, or a copy:
 * the tab keeps what that goes by meanwhile, also for when the app comes back before or after.
 * One taken up changes nothing: tried again before it had a name, it still goes by the same, and
 * once it is opened under one, what hangs on the stand-in goes along (`holdOnceNamed`).
 */
export function noteStandIn(tabId: string, chat: ChatRef, isTakenUp: boolean): void {
  if (isTakenUp || !namesConversations(tabProvider(tabId))) return;
  const { updateTab } = useTerminalStore.getState();
  updateTab(tabId, { standIn: chat.session });
}

/** Whether `chat` is only what the daemon calls the tab's conversation until its agent names it. */
export function isUnnamed(tabId: string, chat: ChatRef): boolean {
  return useTerminalStore.getState().tabs[tabId]?.standIn === chat.session;
}

/** Named, it no longer goes by its stand-in, and is the tab's own once something was said in it. */
export function holdOnceNamed(tabId: string): void {
  if (!namesConversations(tabProvider(tabId))) return;
  const { tabs, updateTab } = useTerminalStore.getState();
  const chat = linkOf(tabId)?.chat;
  if (chat && tabs[tabId]?.standIn && !isUnnamed(tabId, chat)) {
    updateTab(tabId, { standIn: undefined });
  }
  holdOwnSession(tabId);
}
