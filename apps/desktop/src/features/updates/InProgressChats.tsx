import { ChevronDown } from 'lucide-react';
import { useEffect, useId, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { ProviderTag } from '@/features/claudeChat/ProviderTag';
import { namedInList, providerName } from '@/features/claudeChat/provider';
import { TabActivityMark } from '@/features/claudeChat/TabActivityMark';
import { useConversationLabel } from '@/features/terminal/conversationLabel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';
import type { ChatInProgress, ChatWork } from './chatsInProgress';
import styles from './InProgressChats.module.css';

/** A row of the list: what it is doing now, or that its turn ended while the dialog was open. */
export interface ListedChat {
  tabId: string;
  slot: number;
  work: ChatWork | 'ended';
}

/** Rows shown before 「還有 N 段」; one more than this shows them all. */
const FOLDED_ROWS = 3;

const WORK_WORDS = {
  working: 'appUpdate.chatWorking',
  waiting: 'appUpdate.chatWaiting',
  ended: 'appUpdate.chatEnded',
} as const;

/**
 * The chats in progress when the dialog opened and since, each with what it does now. Rows stay
 * while it is open, so nothing moves under the pointer; a closed tab leaves.
 */
export function useListedChats(chats: readonly ChatInProgress[]): ListedChat[] {
  const [listed, setListed] = useState<readonly ChatInProgress[]>(chats);
  const tabs = useTerminalStore((state) => state.tabs);
  useEffect(() => {
    const fresh = chats.filter((chat) => !listed.some((seen) => seen.tabId === chat.tabId));
    if (fresh.length > 0) setListed([...listed, ...fresh]);
  }, [chats, listed]);
  const now = new Map(chats.map((chat) => [chat.tabId, chat.work]));
  return listed
    .filter((chat) => tabs[chat.tabId] !== undefined)
    .map((chat) => ({ ...chat, work: now.get(chat.tabId) ?? 'ended' }));
}

function ChatRow({ chat }: { chat: ListedChat }) {
  const { t } = useTranslation();
  const tab = useTerminalStore((state) => state.tabs[chat.tabId] ?? null);
  const label = useConversationLabel(tab);
  const account = useInstanceBySlot(chat.slot)?.instance;
  return (
    <li className={styles.row} data-work={chat.work}>
      {account && <AccountAvatar instance={account} size="small" className={styles.avatar} />}
      <span className={styles.title}>
        <span className={styles.name}>{label.title}</span>
        <ProviderTag provider={namedInList(account ?? {}, tab?.provider)} />
      </span>
      <span className={styles.detail}>
        {account && (
          <>
            <span className={styles.account}>{account.name}</span>
            <span aria-hidden="true">·</span>
          </>
        )}
        {chat.work !== 'ended' && <TabActivityMark activity={chat.work} />}
        <span>{t(WORK_WORDS[chat.work], { name: providerName(tab?.provider) })}</span>
      </span>
    </li>
  );
}

/** Account, title and state of each conversation the update would interrupt. */
export function InProgressChats({ chats }: { chats: readonly ListedChat[] }) {
  const { t } = useTranslation();
  const listId = useId();
  const [isUnfolded, setUnfolded] = useState(false);
  const canFold = chats.length > FOLDED_ROWS + 1;
  const shown = canFold && !isUnfolded ? chats.slice(0, FOLDED_ROWS) : chats;
  return (
    <div className={styles.group}>
      <ul id={listId} className={styles.list} aria-label={t('appUpdate.chats')}>
        {shown.map((chat) => (
          <ChatRow key={chat.tabId} chat={chat} />
        ))}
      </ul>
      {canFold && (
        <Button
          className={styles.more}
          aria-expanded={isUnfolded}
          aria-controls={listId}
          onPress={() => setUnfolded(!isUnfolded)}
        >
          <ChevronDown className={styles.chevron} aria-hidden="true" />
          {isUnfolded
            ? t('appUpdate.fewerChats')
            : t('appUpdate.moreChats', { count: chats.length - FOLDED_ROWS })}
        </Button>
      )}
    </div>
  );
}
