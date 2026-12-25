// What the view itself asks of a tab's conversation, which the daemon runs: answers to its cards,
// the pane on screen, a stop, a refresh.

import { isBusy, isWaitedFor } from './chatModel';
import { useChatStore } from './chatStore';
import { folderOf } from './chatTabs';
import type { PermissionOption } from './permission/suggestions';
import { rememberFolderPrefs } from './prefs/folderPrefs';
import { skipAsked } from './subSession/subSessionActions';
import { tabProvider } from './tabProvider';
import { openTerminalElsewhere } from './terminalOpeners';
import * as daemon from './viewer/daemonChat';

export function stopTurn(tabId: string): void {
  daemon.stopTurn(tabId);
}

/** Answers a permission or a plan. */
export function answerRequest(
  tabId: string,
  itemId: string,
  decision: 'allow' | 'allow_session' | 'deny',
  message?: string,
): void {
  daemon.answerRequest(tabId, itemId, decision, message);
}

/**
 * Allows a permission and applies one of the CLI's own suggestions with it, by index. `label` is
 * how the option read, for the line it leaves. The daemon follows the CLI's mode itself.
 */
export function answerWithOption(
  tabId: string,
  itemId: string,
  option: PermissionOption,
  label: string,
): void {
  // The contract takes eight options at most; anything else names none of them.
  if (!Number.isInteger(option.index) || option.index < 0 || option.index > 7) return;
  daemon.answerWithOption(tabId, itemId, option, label);
}

/**
 * Esc in the chat view, once nothing open took it: the first waiting card is refused if it asks
 * for permission or to start a sub-session; else the turn stops, also one yet to start, as the
 * stop button does. True when it did either.
 */
export function escapeChat(tabId: string): boolean {
  const chat = useChatStore.getState().chats[tabId];
  if (chat?.phase !== 'active' || chat.pane !== 'chat') return false;
  const first = chat.items.filter(isWaitedFor).find((item) => !item.isAnswering);
  if (first?.request === 'permission') {
    answerRequest(tabId, first.id, 'deny');
    return true;
  }
  // A sub-session not started yet is skipped, as a permission is refused: the turn goes on.
  if (first?.request === 'session') {
    skipAsked(tabId, first.id);
    return true;
  }
  if (isBusy(chat)) {
    stopTurn(tabId);
    return true;
  }
  return false;
}

/** Answers a question: each question's text maps to the chosen label or labels. */
export function answerQuestion(
  tabId: string,
  itemId: string,
  answers: Record<string, string>,
): void {
  daemon.answerQuestion(tabId, itemId, answers);
}

/** Shows chat or terminal; cards stay in the chat either way, until answered in the terminal. */
export function showChatPane(tabId: string, pane: 'chat' | 'terminal'): void {
  if (pane === 'terminal' && openTerminalElsewhere(tabId)) return;
  daemon.showPane(tabId, pane);
}

/**
 * The effort the person picks is kept for the folder too; a choice the app makes for them is not.
 * The model is only where its agent does not keep it: `/model` does, as the CLI's own default for
 * new sessions.
 */
export function rememberChoice(
  tabId: string,
  patch: { model?: string | null; effort?: string | null },
): void {
  const folder = folderOf(tabId);
  if (folder) rememberFolderPrefs(folder.instance, folder.cwd, patch, tabProvider(tabId));
}

export function refreshContext(tabId: string): void {
  daemon.refresh(tabId, 'context');
}

export function refreshUsage(tabId: string): void {
  daemon.refresh(tabId, 'usage');
}

export function refreshMcp(tabId: string): void {
  daemon.refresh(tabId, 'mcp');
}

/** Reconnects `server` (or `all`); how it then stands comes with the desktop's next frame. */
export function reconnectMcp(tabId: string, server: string): Promise<null> {
  return daemon.reconnectMcp(tabId, server);
}
