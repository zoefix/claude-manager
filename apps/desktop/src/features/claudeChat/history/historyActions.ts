import { resumeConversation } from '@/features/terminal/conversationActions';
import { closeTab } from '@/features/terminal/tabActions';
import { lastUsed } from '@/features/terminal/tabRecency';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { send } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { isReadAnytime, saidProvider } from '../provider';
import { tabProvider } from '../tabProvider';
import { isUnusedTab } from '../unusedTab';
import type { SessionSummary } from './historyProtocol';
import { beginHistoryRequest, dropRequest, type TabHistory, useHistoryStore } from './historyStore';
import { readPastPreview } from './pastPreview';

function update(tabId: string, change: (history: TabHistory) => TabHistory): void {
  useHistoryStore.getState().update(tabId, change);
}

/** Asks for this folder's sessions again; what is listed stays on screen until they arrive. */
export function refreshSessions(tabId: string): void {
  update(tabId, (history) =>
    history.sessions.length > 0 ? history : { ...history, listState: 'loading' },
  );
  send(tabId, { type: 'list_sessions', requestId: beginHistoryRequest(tabId, 'list') });
}

/** What a tab holds before its `claude` says: a fork is a new session, not the one it came from. */
function heldBefore(tab: { resume?: string; fork?: boolean }): string | undefined {
  return tab.fork ? undefined : tab.resume;
}

/** The tab already holding a session, if any: one session in two tabs would talk over itself. */
export function tabHolding(tabId: string, sessionId: string): string | null {
  const slot = useTerminalStore.getState().tabs[tabId]?.slot;
  return slot === undefined ? null : accountTabHolding(slot, sessionId);
}

/** The account's chat tab holding a session, if any. */
export function accountTabHolding(slot: number, sessionId: string): string | null {
  const { tabs, order } = useTerminalStore.getState();
  const { chats } = useChatStore.getState();
  for (const id of order[slot] ?? []) {
    const tab = tabs[id];
    if (!tab?.chat || tab.phase === 'exited' || tab.phase === 'failed') continue;
    if ((chats[id]?.sessionId ?? heldBefore(tab)) === sessionId) return id;
  }
  return null;
}

/** The account's chat tab that held a session and has ended, the one used last when several did. */
export function endedTabHolding(slot: number, sessionId: string): string | null {
  const { tabs, order } = useTerminalStore.getState();
  const { chats } = useChatStore.getState();
  let found: TerminalTab | null = null;
  for (const id of order[slot] ?? []) {
    const tab = tabs[id];
    if (!tab?.chat || (tab.phase !== 'exited' && tab.phase !== 'failed')) continue;
    if ((chats[id]?.sessionId ?? heldBefore(tab)) !== sessionId) continue;
    if (!found || lastUsed(tab) > lastUsed(found)) found = tab;
  }
  return found?.id ?? null;
}

/** Whatever the tab's preview still waits for is not to come any more. */
function stopReading(tabId: string): void {
  const requestId = useHistoryStore.getState().tabs[tabId]?.preview?.requestId;
  if (requestId) dropRequest(requestId);
}

/** Shows a past session to read. Nothing starts: it costs no tokens and leaves the CLI alone. */
export function previewSession(tabId: string, session: SessionSummary): void {
  if (tabHolding(tabId, session.id) === tabId) {
    closePreview(tabId);
    return;
  }
  stopReading(tabId);
  const requestId = beginHistoryRequest(tabId, 'preview', session.id);
  update(tabId, (history) => ({
    ...history,
    preview: { session, requestId, state: 'loading', items: [], isPartial: false },
  }));
  if (isReadAnytime(tabProvider(tabId))) void readPastPreview(tabId, requestId, session.id);
  else send(tabId, { type: 'read_session', requestId, id: session.id });
}

export function closePreview(tabId: string): void {
  stopReading(tabId);
  update(tabId, (history) => ({ ...history, preview: null }));
}

/** How the person takes a saved session up; `takesOver`: though it is open elsewhere. */
export interface TakeUpChoice {
  fork?: boolean;
  takesOver?: boolean;
}

/**
 * Takes the session up again: in the tab that has it, else where a tab of it ended (the one used
 * last), as that tab's own row does in the sidebar, else in a new tab, which replaces this one when
 * nothing has been said here yet. A fork starts a new session from its past instead.
 */
export function continueSession(
  tabId: string,
  session: SessionSummary,
  { fork = false, takesOver = false }: TakeUpChoice = {},
): void {
  const terminal = useTerminalStore.getState();
  const tab = terminal.tabs[tabId];
  if (!tab) return;
  closePreview(tabId);
  const holder = fork ? null : tabHolding(tabId, session.id);
  if (holder) {
    terminal.activateTab(tab.slot, holder);
    return;
  }
  const ended = fork ? null : endedTabHolding(tab.slot, session.id);
  if (ended) {
    resumeConversation(ended, session.id, { takesOver });
    return;
  }
  const isEmpty = useChatStore.getState().chats[tabId]?.items.length === 0;
  const isReplaced = isEmpty && isUnusedTab(tabId);
  terminal.openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    resume: session.id,
    ...saidProvider(tabProvider(tabId)),
    ...(fork ? { fork: true } : {}),
    ...(takesOver ? { takesOver: true } : {}),
  });
  if (isReplaced) closeTab(tabId);
}
