// The id Claude knows a sub-session by: the Claude Code session it was started under, given to the
// CLI with `--session-id` before it ran. Starting it again goes on in that session (Reopen, a new
// tab from the list, the app's next launch), so the id stays; a tab's own id does not. After
// `/clear` the tab holds a new session, whose link carries the first one's id along.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { keepLink, leaveLink, useSubSessionStore } from './subSessionStore';

/** The session the tab's conversation is in: the one the CLI reports, else the one it starts in. */
export function conversationOf(tabId: string): string | null {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab) return null;
  const reported = useChatStore.getState().chats[tabId]?.sessionId ?? null;
  return reported ?? tab.resume ?? tab.newSession ?? null;
}

/** The id Claude is given for a sub-session's tab, and finds it by again. */
export function subSessionIdOf(tabId: string): string {
  const session = conversationOf(tabId);
  if (!session) return tabId;
  return useSubSessionStore.getState().links[session]?.id ?? session;
}

/**
 * The tab's conversation goes on in the tab `next` (a rewind's copy): a sub-session is nested there
 * under the same parent, and keeps the id Claude knows it by. `session` is what it goes on in;
 * without one its agent has yet to name it, and the link waits with the tab.
 */
export function carrySubSession(tabId: string, next: string, session: string | undefined): void {
  const own = conversationOf(tabId);
  const link = own ? useSubSessionStore.getState().links[own] : undefined;
  if (!own || !link || own === session) return;
  const carried = { parent: link.parent, title: link.title, at: Date.now(), id: link.id ?? own };
  if (session) keepLink(session, carried);
  else leaveLink(next, carried);
}

/** Whether the tab holds `session`, or went on from it in another (`/clear`, a rewind's copy). */
function isKnownBy(tabId: string, session: string): boolean {
  return conversationOf(tabId) === session || subSessionIdOf(tabId) === session;
}

/** The open tab of the account in `slot` whose conversation Claude knows by `session`. */
export function sessionTabOf(slot: number, session: string): string | null {
  const { tabs, order } = useTerminalStore.getState();
  return (order[slot] ?? []).find((id) => tabs[id] && isKnownBy(id, session)) ?? null;
}

/** The tab's own sub-sessions Claude knows by `sessions`, as tabs still open, in that order. */
export function ownTabsOf(tabId: string, sessions: readonly string[]): string[] {
  const { tabs, order } = useTerminalStore.getState();
  const slot = tabs[tabId]?.slot;
  if (slot === undefined || sessions.length === 0) return [];
  const own = (order[slot] ?? []).filter((id) => tabs[id]?.parent === tabId);
  const found = sessions.flatMap((session) => own.find((id) => isKnownBy(id, session)) ?? []);
  return [...new Set(found)];
}
