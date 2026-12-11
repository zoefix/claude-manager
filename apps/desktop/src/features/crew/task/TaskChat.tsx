import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { TranscriptFrame } from '@/features/claudeChat/ChatTranscript';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { StatusLine } from '@/features/claudeChat/StatusLine';
import { useKeptRows } from '@/features/claudeChat/transcript/keptRows';
import type { Row } from '@/features/claudeChat/transcript/rows';
import { showEarlier } from '@/features/claudeChat/viewer/daemonWatch';
import type { CrewTask } from '@/ipc/types';
import { PeerCard } from '../board/PeerCard';
import { TranscriptSkeleton } from '../chat/ConversationSkeleton';
import { LeadQueue } from '../chat/LeadQueue';
import { useChatRun } from '../chat/LeadTranscript';
import { MessageRow } from '../live/MessageRow';
import { framedWords } from './frames';
import styles from './TaskBody.module.css';

const NO_ITEMS: readonly ChatItem[] = [];

/**
 * An account's conversation on a task, as the chat draws any: live while its program runs, else as
 * Claude Code's record keeps it (the same watch gives either).
 */
export function TaskChat({
  task,
  chatKey,
  onShowTerminal,
  onFocusBox,
}: {
  task: CrewTask;
  chatKey: string;
  onShowTerminal: () => void;
  onFocusBox: () => void;
}) {
  const { t } = useTranslation();
  const items = useChatStore((state) => state.chats[chatKey]?.items ?? NO_ITEMS);
  const { isRunning, turnStartedAt, tokens, isAwaiting, hasEarlier, isRead } = useChatRun(chatKey);
  const rows = useKeptRows(items);
  const isLive = task.chat !== undefined;
  // What 駕駛員 asked for opens it, and what it says later is framed: its words, not the person's;
  // a teammate's from the board are framed too, and show as whose they are.
  const first = hasEarlier ? undefined : rows[0]?.id;
  const renderRow = useCallback(
    (row: Row) => {
      if (row.kind !== 'user') return undefined;
      const framed = framedWords(row.text, row.id === first);
      if (framed === null) return undefined;
      if (framed.kind === 'peer') {
        return <PeerCard id={row.id} project={task.project} posts={framed.posts} />;
      }
      if (framed.kind === 'answer') {
        return <PeerCard id={row.id} project={task.project} posts={[framed.post]} isAnswerCame />;
      }
      return (
        <MessageRow
          id={row.id}
          name={task.workerName}
          project={task.project}
          message={{
            kind: 'message',
            from: 'leader',
            text: framed.text,
            images: [],
            delivery: null,
          }}
        />
      );
    },
    [first, task.workerName, task.project],
  );
  if (!isRead) return <TranscriptSkeleton />;
  if (items.length === 0 && !isLive) {
    return <p className={styles.quiet}>{t('crew.task.noRecord', { name: task.workerName })}</p>;
  }
  return (
    <div className={styles.chat}>
      <TranscriptFrame
        tabId={chatKey}
        rows={rows}
        isRunning={isLive && isRunning}
        isLive={isLive}
        onShowTerminal={onShowTerminal}
        renderRow={renderRow}
        hasEarlier={hasEarlier}
        onEarlier={hasEarlier ? () => showEarlier(chatKey) : undefined}
        label={t('crew.task.transcript', { title: task.title })}
        footer={
          isLive && (
            <>
              {isRunning && (
                <StatusLine
                  startedAt={turnStartedAt}
                  tokens={tokens}
                  isAwaiting={isAwaiting}
                  isHidden={false}
                />
              )}
              <LeadQueue chatKey={chatKey} onEmpty={onFocusBox} />
            </>
          )
        }
      />
    </div>
  );
}
