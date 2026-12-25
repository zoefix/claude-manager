// The chat tabs an update would cut short: an agent at work in them, or waiting for the person's
// answer. The chat view knows both for every tab it put back, from the same bridge lines the
// background service reads for its idle rule (crates/cm-daemon/src/chat_host/turns.rs), which
// tells the two apart and the service does not.
import { useMemo } from 'react';
import { useShallow } from 'zustand/react/shallow';
import type { ChatState } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { type TabActivity, tabActivityOf } from '@/features/claudeChat/tabActivity';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';

export type ChatWork = 'working' | 'waiting';

export interface ChatInProgress {
  tabId: string;
  /** The account's slot. */
  slot: number;
  work: ChatWork;
}

type Activities = Record<string, TabActivity>;

function activitiesOf(chats: Record<string, ChatState | undefined>): Activities {
  const marks: Activities = {};
  for (const [tabId, chat] of Object.entries(chats)) {
    const activity = tabActivityOf(chat);
    if (activity) marks[tabId] = activity;
  }
  return marks;
}

/** What a tab is in the middle of; null when updating cuts nothing short. */
function workOf(tab: TerminalTab | undefined, activity: TabActivity | undefined): ChatWork | null {
  if (tab?.kind !== 'claude' || !tab.chat || tab.phase !== 'ready') return null;
  if (tab.held?.kind === 'ended') return null;
  return activity === 'working' || activity === 'waiting' ? activity : null;
}

/** At work first, then waiting; each in the order of accounts and of their tabs. */
export function chatsInProgress(
  tabs: Record<string, TerminalTab>,
  order: Record<number, string[]>,
  activities: Activities,
): ChatInProgress[] {
  const found: ChatInProgress[] = [];
  const slots = Object.keys(order)
    .map(Number)
    .sort((a, b) => a - b);
  for (const slot of slots) {
    for (const tabId of order[slot] ?? []) {
      const work = workOf(tabs[tabId], activities[tabId]);
      if (work) found.push({ tabId, slot, work });
    }
  }
  return [
    ...found.filter((chat) => chat.work === 'working'),
    ...found.filter((chat) => chat.work === 'waiting'),
  ];
}

export function useChatsInProgress(): readonly ChatInProgress[] {
  const tabs = useTerminalStore((state) => state.tabs);
  const order = useTerminalStore((state) => state.order);
  const activities = useChatStore(useShallow((state) => activitiesOf(state.chats)));
  return useMemo(() => chatsInProgress(tabs, order, activities), [tabs, order, activities]);
}

/** The same, read once outside React. */
export function readChatsInProgress(): ChatInProgress[] {
  const { tabs, order } = useTerminalStore.getState();
  return chatsInProgress(tabs, order, activitiesOf(useChatStore.getState().chats));
}

/** Messages wait to go once the tab's turn ends: none does behind one that waits for the person. */
export function hasQueuedMessages(tabId: string): boolean {
  return useChatStore.getState().chats[tabId]?.waiting[0]?.state === 'waiting';
}
