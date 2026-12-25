import { keepDraft } from '@/features/claudeChat/draft/keptDrafts';
import { CHAT_BY_DEFAULT } from '@/features/claudeChat/featureFlag';
import { closeWalk } from '@/features/claudeChat/promptHistory/promptWalk';
import type { WorktreeLaunch } from '@/features/claudeChat/worktree/worktreeModel';
import type { Provider, SessionKind } from '@/ipc/types';
import { forgetAllClosed, noteClosed } from './closedConversations';
import { endChatHost } from './hostEnd';
import { tabToGoBackTo } from './tabRecency';
import { requestTerminalFocus } from './terminalFocus';
import { type ContinuedConversation, useTerminalStore } from './terminalStore';

/**
 * Opens a new tab and hands it the keyboard. Whether a Claude tab shows the chat view is
 * decided here, so every button, menu and shortcut opens it the same way.
 */
export function openTerminalTab(
  slot: number,
  kind: SessionKind,
  cwd: string,
  options?: {
    provider?: Provider;
    worktree?: WorktreeLaunch;
    chat?: boolean;
    resume?: string;
    continues?: ContinuedConversation;
    after?: string;
  },
): string {
  const origin = document.activeElement;
  const isClaude = kind === 'claude';
  const worktree = isClaude ? options?.worktree : undefined;
  const resume = isClaude ? options?.resume : undefined;
  const id = useTerminalStore.getState().openTab(slot, kind, cwd, {
    // A worktree is started and followed through the chat view's bridge.
    chat: isClaude && (options?.chat === true || CHAT_BY_DEFAULT || worktree !== undefined),
    ...(isClaude && options?.provider ? { provider: options.provider } : {}),
    ...(worktree ? { worktree } : {}),
    ...(resume ? { resume } : {}),
    ...(options?.continues ? { continues: options.continues } : {}),
    ...(options?.after ? { after: options.after } : {}),
  });
  requestTerminalFocus(id, origin);
  return id;
}

// The registry brings in xterm.js. It is already loaded whenever a terminal exists, so
// importing it here on demand costs nothing and keeps it out of the startup bundle.
function disposeTerminal(id: string): void {
  void import('./terminalRegistry').then((registry) => registry.disposeTerminal(id));
}

/**
 * Closes a tab and ends its session; a chat tab's host ends with it, and what was left unsent
 * waits for its conversation to be opened again. From the one on screen, the screen goes back to
 * the tab looked at before it. For the app itself, as when another tab takes its place: one the
 * person closes goes through `closeTabByPerson` or `closeTabs`, and ⇧⌘T opens it again.
 */
export function closeTab(id: string): void {
  close([id], []);
}

/** Closes a tab as the person asked to. */
export function closeTabByPerson(id: string): void {
  closeTabs([id]);
}

/**
 * Closes tabs together, as the person asked to: the screen moves once, to a tab that stays.
 * `leaving` names others about to close too, which it does not go to while there is another.
 */
export function closeTabs(ids: readonly string[], leaving: readonly string[] = []): void {
  noteClosed(ids);
  close(ids, leaving);
}

function close(ids: readonly string[], leaving: readonly string[]): void {
  const { tabs, active, activateTab } = useTerminalStore.getState();
  const shown = ids.flatMap((id) => tabs[id] ?? []).find((tab) => active[tab.slot] === tab.id);
  const next = shown ? tabToGoBackTo(shown, new Set(ids), new Set(leaving)) : null;
  if (shown && next) activateTab(shown.slot, next);
  for (const id of ids) {
    closeWalk(id);
    keepDraft(id);
    disposeTerminal(id);
    endChatHost(id);
    useTerminalStore.getState().closeTab(id);
  }
}

/** Closes every tab of an account except `keep`. */
export function closeOtherTabs(slot: number, keep: string): void {
  const ids = useTerminalStore.getState().order[slot] ?? [];
  closeTabs(ids.filter((id) => id !== keep));
}

/** Closes all of an account's tabs, as when it is deleted. */
export function closeAccountTabs(slot: number): void {
  const ids = [...(useTerminalStore.getState().order[slot] ?? [])];
  for (const id of ids) {
    disposeTerminal(id);
    endChatHost(id);
  }
  useTerminalStore.getState().closeAll(slot);
  forgetAllClosed(slot);
}
