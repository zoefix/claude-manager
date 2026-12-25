// Whether a chat tab whose session ended goes on showing its conversation: what was said stays to
// be read, with a bar where the message box was (StoppedBar). A conversation that was never loaded
// leaves the tab to its terminal's last screen.
import type { TerminalTab } from '@/features/terminal/terminalStore';
import type { ChatState } from '../chatModel';
import { isAside } from '../history/useAwaitedPast';
import { hasTerminal } from '../provider';

type EndedTab = Pick<TerminalTab, 'chat' | 'phase' | 'endedByStop' | 'provider'>;

/** Whether any of what was said is held, beyond rows that only say where it runs. */
export function hasConversation(chat: ChatState | undefined): boolean {
  return chat !== undefined && !chat.items.every(isAside);
}

/**
 * The tab holds a conversation that is over: its session ended, or is ending with its account. One
 * without a terminal shows its chat also when nothing was said in it: there is nothing else.
 */
export function isChatOver(tab: EndedTab, chat: ChatState | undefined): boolean {
  if (!tab.chat || !(hasConversation(chat) || (chat && !hasTerminal(tab.provider)))) return false;
  if (tab.phase === 'ready') return tab.endedByStop && chat?.phase === 'unavailable';
  return tab.phase === 'exited';
}

/** Whether the tab shows its conversation, running or over, rather than its terminal. */
export function isChatShown(tab: EndedTab, chat: ChatState | undefined): boolean {
  return chat?.pane === 'chat' && (tab.phase === 'ready' || isChatOver(tab, chat));
}
