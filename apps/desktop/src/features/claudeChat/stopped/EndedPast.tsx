import { createContext } from 'react';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';
import { useChatStore } from '../chatStore';
import type { PastBlock } from '../viewer/pastBlock';
import { usePastBlock } from './usePastBlock';

/** The tab whose conversation is read, for a row above it that says what is out of reach. */
export const ReadTab = createContext('');

/** Where only the conversation's agent stands in the way of the rest. */
const BLOCKED = {
  archived: 'chat.stopped.afterBringBack',
  missing: 'chat.stopped.notKept',
} as const satisfies Record<PastBlock, string>;

/** What it takes to see more of a conversation that is over than this window holds of it. */
export function EndedPast({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const state = useInstanceBySlot(slot ?? -1)?.status.state.kind;
  const block = usePastBlock(tabId);
  const isKept = useChatStore((chats) => (chats.viewers[tabId]?.viewer.kept ?? null) !== null);
  if (block) return t(BLOCKED[block]);
  if (state === 'running' || state === 'starting') return t('chat.stopped.afterContinue');
  return t(isKept ? 'chat.stopped.notKeptHere' : 'chat.stopped.afterStart');
}
