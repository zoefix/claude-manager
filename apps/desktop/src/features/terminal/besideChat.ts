// The terminal beside a chat, for an agent whose conversations have no terminal of their own
// (`claudeChat/provider.ts`): a tab in which its own program goes on with the conversation. Both
// tabs have the same one open, so what is said or answered in either shows in the other.
import { useMemo } from 'react';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { hostPath } from '@/features/claudeChat/fileLinks';
import { accountTabHolding, endedTabHolding } from '@/features/claudeChat/history/historyActions';
import { hasTerminal, providerOf, resumeCommand } from '@/features/claudeChat/provider';
import type { SessionKind } from '@/ipc/types';
import { sessionToReopen } from './closedConversations';
import { closeTab, openTerminalTab } from './tabActions';
import { type TerminalTab, useTerminalStore } from './terminalStore';

const hasEnded = ({ phase }: TerminalTab) => phase === 'exited' || phase === 'failed';

/** What the tab's terminal runs. */
export function programOf({
  kind,
  cwd,
  continues,
}: Pick<TerminalTab, 'kind' | 'cwd' | 'continues'>): {
  kind: SessionKind;
  cwd: string;
  command?: readonly string[];
} {
  if (!continues) return { kind, cwd };
  const { provider, session, folder } = continues;
  return { kind, cwd: folder, command: resumeCommand(provider, session) };
}

/** The tab in which the conversation goes on as a terminal: one that runs, else one that ended. */
function terminalOf(slot: number, session: string): TerminalTab | null {
  const { tabs, order } = useTerminalStore.getState();
  const found = (order[slot] ?? [])
    .flatMap((id) => tabs[id] ?? [])
    .filter((tab) => tab.continues?.session === session);
  return found.find((tab) => !hasEnded(tab)) ?? found[0] ?? null;
}

/** Whether the account's conversation goes on in a terminal now, whatever becomes of its chat. */
export function goesOnInTerminal(slot: number, session: string): boolean {
  const terminal = terminalOf(slot, session);
  return terminal !== null && !hasEnded(terminal);
}

/** The chat of the conversation a terminal goes on with: a tab that runs, else one that ended. */
function chatOf({ slot, continues }: Pick<TerminalTab, 'slot' | 'continues'>): string | null {
  if (!continues) return null;
  const { session } = continues;
  return accountTabHolding(slot, session) ?? endedTabHolding(slot, session);
}

/** `chatOf`, as it is now; null too for a tab that is no such terminal. */
export function useChatBeside(tab: TerminalTab): TerminalTab | null {
  const chat = useChatStore(() => chatOf(tab));
  return useTerminalStore((state) => state.tabs[chat ?? chatOf(tab) ?? ''] ?? null);
}

/**
 * The tab a heading goes by: for a terminal beside a chat that chat's, or, with none open, one as
 * it would be; any other tab itself.
 */
export function useNamingTab(tab: TerminalTab): TerminalTab {
  const chat = useChatBeside(tab);
  return useMemo(() => {
    const { continues, ...rest } = tab;
    if (!continues) return tab;
    const { provider, session } = continues;
    return chat ?? { ...rest, id: '', kind: 'claude', provider, resume: session };
  }, [tab, chat]);
}

/** Whether `goOnInTerminal` has something to go on with in this tab. */
export function useCanGoOnInTerminal(tab: TerminalTab): boolean {
  const isKnown = useChatStore(() => sessionToReopen(tab) !== null);
  return isKnown && !hasTerminal(tab.provider);
}

/** Goes on with the chat tab's conversation in a terminal beside it: the one it has, else a new one. */
export function goOnInTerminal(tabId: string): void {
  const { tabs, activateTab } = useTerminalStore.getState();
  const tab = tabs[tabId];
  const session = tab ? sessionToReopen(tab) : null;
  if (!tab || !session) return;
  const { slot, cwd } = tab;
  const known = terminalOf(slot, session);
  if (known && !hasEnded(known)) {
    activateTab(slot, known.id);
    return;
  }
  // Started in another folder than the conversation's, the program would ask which one to use.
  const works = useChatStore.getState().chats[tabId]?.sessionCwd;
  const folder = works ? hostPath(works, cwd) : cwd;
  openTerminalTab(slot, 'shell', cwd, {
    continues: { provider: providerOf(tab.provider), session, folder },
    after: known?.id ?? tabId,
  });
  if (known) closeTab(known.id);
}

/** Back from such a terminal, which stays: to the conversation's chat, opened again if it is closed. */
export function goBackToChat(tabId: string): void {
  const { tabs, activateTab } = useTerminalStore.getState();
  const tab = tabs[tabId];
  if (!tab?.continues) return;
  const chat = chatOf(tab);
  if (chat) {
    activateTab(tab.slot, chat);
    return;
  }
  const { provider, session } = tab.continues;
  openTerminalTab(tab.slot, 'claude', tab.cwd, { chat: true, provider, resume: session });
}
