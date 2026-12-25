// What a conversation row's menu does beyond the tab itself: taking an ended conversation up
// again, duplicating one into a new conversation, and forgetting what the app kept of one that
// was deleted.
import { restoreDraft, takeDraft } from '@/features/claudeChat/draft/draftStore';
import { forgetKeptDraft } from '@/features/claudeChat/draft/keptDrafts';
import { engineOption } from '@/features/claudeChat/engine/engineControl';
import { useHistoryStore } from '@/features/claudeChat/history/historyStore';
import { closeWalk } from '@/features/claudeChat/promptHistory/promptWalk';
import { saidProvider } from '@/features/claudeChat/provider';
import { forgetSessionLinks } from '@/features/claudeChat/subSession/subSessionStore';
import { tabProvider } from '@/features/claudeChat/tabProvider';
import type { ClaudeEngine } from '@/ipc/types';
import { forgetClosed } from './closedConversations';
import { descendantsOf } from './conversationTree';
import { handOnChatHost } from './hostEnd';
import { closeTab } from './tabActions';
import { requestTerminalFocus } from './terminalFocus';
import { type TerminalTab, useTerminalStore } from './terminalStore';

/** The tab at the top of `id`'s tree, and the last tab under it. */
function rootSpan(id: string): { root: string; end: string } | null {
  const { tabs, order } = useTerminalStore.getState();
  const tab = tabs[id];
  if (!tab) return null;
  let root = tab;
  const seen = new Set<string>();
  while (root.parent && tabs[root.parent] && !seen.has(root.id)) {
    seen.add(root.id);
    root = tabs[root.parent] as TerminalTab;
  }
  const list = (order[tab.slot] ?? []).flatMap((other) => tabs[other] ?? []);
  return { root: root.id, end: descendantsOf(list, root.id).at(-1)?.id ?? root.id };
}

/**
 * Starts an ended conversation again in a new tab where this one was, and closes this one. What
 * was left unsent in its box goes along, previews and all. `takesOver`: the person chose to,
 * though it is open elsewhere. `isBackground`: one of many opened at once, it changes neither the
 * conversation on screen nor where the keyboard is.
 */
export function resumeConversation(
  tabId: string,
  session: string,
  { takesOver = false, isBackground = false }: { takesOver?: boolean; isBackground?: boolean } = {},
): string | null {
  const store = useTerminalStore.getState();
  const tab = store.tabs[tabId];
  if (!tab) return null;
  const origin = document.activeElement;
  const isOnScreen = store.active[tab.slot] === tabId;
  const id = store.openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    resume: session,
    ...(takesOver ? { takesOver } : {}),
    ...(isBackground && !isOnScreen ? { isBackground } : {}),
    after: tabId,
    ...(tab.parent ? { parent: tab.parent } : {}),
    ...(tab.mode ? { mode: tab.mode } : {}),
    ...engineOption(tabId),
  });
  closeWalk(tabId);
  restoreDraft(id, takeDraft(tabId));
  handOnChatHost(tabId, id);
  closeTab(tabId);
  if (!isBackground) requestTerminalFocus(id, origin);
  return id;
}

/**
 * Starts a new conversation from a copy of this one's past (`--fork-session`), as a conversation
 * of its own after this one's tree; the original goes on unchanged. The copy works with the
 * original's sign-in, or with `engine`.
 */
export function duplicateConversation(
  tabId: string,
  session: string,
  engine?: ClaudeEngine,
): string | null {
  const store = useTerminalStore.getState();
  const tab = store.tabs[tabId];
  const span = rootSpan(tabId);
  if (!tab || !span) return null;
  const origin = document.activeElement;
  const id = store.openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    resume: session,
    fork: true,
    after: span.end,
    ...saidProvider(tabProvider(tabId)),
    ...(tab.mode ? { mode: tab.mode } : {}),
    ...(engine ? { engine } : {}),
  });
  requestTerminalFocus(id, origin);
  return id;
}

/**
 * Forgets what the app kept of a deleted session: its draft, sub-session links and history rows,
 * and that it was closed.
 */
export function forgetDeletedSession(session: string): void {
  forgetKeptDraft(session);
  forgetClosed(session);
  forgetSessionLinks(session);
  const { tabs, update } = useHistoryStore.getState();
  for (const [tabId, history] of Object.entries(tabs)) {
    if (!history.sessions.some((summary) => summary.id === session)) continue;
    update(tabId, (current) => ({
      ...current,
      sessions: current.sessions.filter((summary) => summary.id !== session),
      preview: current.preview?.session.id === session ? null : current.preview,
    }));
  }
}
