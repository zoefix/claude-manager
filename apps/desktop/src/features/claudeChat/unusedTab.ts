// Whether a chat tab can give its place to another opened from it, or start over elsewhere: it
// ends then, and any message still in it with it.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { isUnsaid } from './chatModel';
import { useChatStore } from './chatStore';
import { EMPTY_DRAFT, isSameDraft, readDraft } from './draft/draftStore';
import { areWordsUnderWay } from './viewer/wordsUnderWay';

/** Nothing was said in it, nothing runs, and no message waits to go in or is on its way. */
export function isUnsaidTab(tabId: string): boolean {
  const chat = useChatStore.getState().chats[tabId];
  return chat !== undefined && isUnsaid(chat) && !areWordsUnderWay(tabId);
}

/** Nor is anything in its box: closing it loses no words. */
export function isUnusedTab(tabId: string): boolean {
  return isUnsaidTab(tabId) && isSameDraft(readDraft(tabId), EMPTY_DRAFT);
}

/**
 * A new tab nothing became of yet: nothing was said, it takes nothing up and is in no worktree.
 * It can start over in another folder, in a worktree or with another agent.
 */
export function isUntouchedTab(tabId: string): boolean {
  const tab = useTerminalStore.getState().tabs[tabId];
  const chat = useChatStore.getState().chats[tabId];
  return (
    tab !== undefined &&
    chat !== undefined &&
    !tab.resume &&
    !tab.worktree &&
    chat.worktree === null &&
    isUnsaidTab(tabId)
  );
}

/** The same for what offers it, which goes by what is on screen. */
export function useIsUntouchedTab(tabId: string): boolean {
  const isPlainTab = useTerminalStore((state) => {
    const tab = state.tabs[tabId];
    return tab !== undefined && !tab.resume && !tab.worktree;
  });
  const isFresh = useChatStore((state) => {
    const chat = state.chats[tabId];
    return chat !== undefined && chat.worktree === null && isUnsaid(chat);
  });
  return isPlainTab && isFresh;
}
