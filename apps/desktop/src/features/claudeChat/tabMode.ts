// Keeps each tab's own mode the one its conversation is in, so that starting it again, or
// duplicating it, goes on as it stopped. Full access is never taken up again without being asked
// for: a tab in it starts again in the mode its folder keeps, or with manual approval.
import { chatHostOf } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatMode, ChatState } from './chatModel';
import { useChatStore } from './chatStore';
import { modeToStartAgain } from './prefs/folderPrefs';
import { switchesWithNextMessage } from './provider';
import { tabProvider } from './tabProvider';

type Chats = ReturnType<typeof useChatStore.getState>;

/**
 * The mode the tab's `claude` is in; null while that is only what it was asked for: before the
 * daemon said it, before `claude` runs (it names its model then), and during a switch, unless
 * that is sure to come with the next message.
 */
function settledMode({ chats, viewers }: Chats, tabId: string): ChatMode | null {
  const chat = chats[tabId];
  if (chat?.phase !== 'active' || chat.model === null) return null;
  if (chat.switchingMode !== null) {
    return switchesWithNextMessage(tabProvider(tabId)) ? chat.switchingMode : null;
  }
  return viewers[tabId]?.viewer.controls.mode === chat.mode ? chat.mode : null;
}

function hasSaid(chat: ChatState | undefined): boolean {
  return chat?.items.some((item) => item.kind === 'user') === true;
}

/** `was`: the mode it was last in, null for none known. */
function follow(tabId: string, state: Chats, was: ChatMode | null): void {
  const tab = useTerminalStore.getState().tabs[tabId];
  const settled = settledMode(state, tabId);
  // A tab that still connects would start over with another mode.
  if (tab?.phase !== 'ready' || settled === null) return;
  const mode = modeToStartAgain(settled, chatHostOf(tabId));
  if (tab.mode === mode) return;
  // Nobody chose a mode in an empty conversation: it has none to take along to another folder.
  const isChosen = tab.mode !== undefined || (was !== null && was !== settled);
  if (!isChosen && settled !== 'bypass' && !hasSaid(state.chats[tabId])) return;
  useTerminalStore.getState().updateTab(tabId, { mode });
}

/** The mode each tab was last seen in. */
const seen = new Map<string, ChatMode>();
let isFollowing = false;

/** Follows the mode of every tab's conversation, from now on. */
export function followTabModes(): void {
  if (isFollowing) return;
  isFollowing = true;
  const look = (tabId: string) => {
    const state = useChatStore.getState();
    follow(tabId, state, seen.get(tabId) ?? null);
    const settled = settledMode(state, tabId);
    if (settled) seen.set(tabId, settled);
  };
  useChatStore.subscribe((state, previous) => {
    for (const [tabId, chat] of Object.entries(state.chats)) {
      if (chat !== previous.chats[tabId]) look(tabId);
    }
    for (const tabId of seen.keys()) if (!state.chats[tabId]) seen.delete(tabId);
  });
  useTerminalStore.subscribe((state, previous) => {
    if (state.tabs === previous.tabs) return;
    for (const [tabId, tab] of Object.entries(state.tabs)) {
      if (tab.phase !== previous.tabs[tabId]?.phase) look(tabId);
    }
  });
}
