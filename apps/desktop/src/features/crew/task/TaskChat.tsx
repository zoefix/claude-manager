import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { TranscriptFrame } from '@/features/claudeChat/ChatTranscript';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { StatusLine } from '@/features/claudeChat/StatusLine';
import { TasksWait } from '@/features/claudeChat/tasks/TasksWait';
import { openTasksPanel } from '@/features/claudeChat/tasks/tasksActions';
import { useKeptRows } from '@/features/claudeChat/transcript/keptRows';
import type { Row } from '@/features/claudeChat/transcript/rows';
import { showEarlier } from '@/features/claudeChat/viewer/daemonWatch';
import { pluginWords } from '@/features/plugins/pluginWords';
import type { CrewTask } from '@/ipc/types';
import { PeerCard } from '../board/PeerCard';
import { TranscriptSkeleton } from '../chat/ConversationSkeleton';
import { LeadQueue } from '../chat/LeadQueue';
import { useChatRun, WithTasksPanel } from '../chat/LeadTranscript';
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
  folder,
  chatKey,
  onShowTerminal,
  onFocusBox,
}: {
  task: CrewTask;
  /** The goal's, where a task without a work folder of its own is done. */
  folder?: string | undefined;
  chatKey: string;
  /** Left out where the conversation has no terminal. */
  onShowTerminal: (() => void) | undefined;
  onFocusBox: () => void;
}) {
  const { t } = useTranslation();
  const items = useChatStore((state) => state.chats[chatKey]?.items ?? NO_ITEMS);
  const { isRunning, turnStartedAt, tokens, isAwaiting, hasEarlier, isRead } = useChatRun(chatKey);
  const rows = useKeptRows(items);
  const isLive = task.chat !== undefined;
  // What 駕駛員 asked for opens it, and what it says later is framed: its words, not the person's;
  // a teammate's from the board are framed too, and show as whose they are. A plugin's words are
  // marked as that plugin's, and go under its name.
  const first = hasEarlier ? undefined : rows[0]?.id;
  const renderRow = useCallback(
    (row: Row) => {
      if (row.kind !== 'user') return undefined;
      const said = pluginWords(row.text);
      const framed = said ? null : framedWords(row.text, row.id === first);
      if (framed?.kind === 'peer') {
        return <PeerCard id={row.id} project={task.project} digest={framed.digest} />;
      }
      const text = said?.text ?? framed?.text;
      if (text === undefined) return undefined;
      const from = said ? 'plugin' : 'leader';
      return (
        <MessageRow
          id={row.id}
          name={task.workerName}
          project={task.project}
          message={{
            kind: 'message',
            from,
            ...(said ? { plugin: said.plugin } : {}),
            text,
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
    <WithTasksPanel chatKey={chatKey} onFocusBox={onFocusBox}>
      <div className={styles.chat}>
        <TranscriptFrame
          tabId={chatKey}
          folder={task.worktree ?? folder}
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
                <TasksWait tabId={chatKey} onOpen={() => openTasksPanel(chatKey)} />
              </>
            )
          }
        />
      </div>
    </WithTasksPanel>
  );
}
