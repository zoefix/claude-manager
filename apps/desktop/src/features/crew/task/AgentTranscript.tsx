import { CircleAlert } from 'lucide-react';
import { type ReactNode, useCallback, useMemo, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { TranscriptFrame } from '@/features/claudeChat/ChatTranscript';
import { DotsSpinner } from '@/features/claudeChat/kit/DotsSpinner';
import { ICON_SM } from '@/features/claudeChat/kit/icons';
import { StatusLine } from '@/features/claudeChat/StatusLine';
import { firstItemOf, type Row } from '@/features/claudeChat/transcript/rows';
import type { CrewTask, TeamJobEvent } from '@/ipc/types';
import { TranscriptSkeleton } from '../chat/ConversationSkeleton';
import { LivePlan } from '../live/LivePlan';
import { LiveRowView } from '../live/LiveRowView';
import { useLiveAnnouncement } from '../live/liveAnnounce';
import { isLiveRow } from '../live/liveModel';
import { MAX_EVENTS } from '../live/transcriptStore';
import { useLiveView } from '../live/useLiveView';
import { useRowArrivals } from '../live/useRowArrivals';
import styles from './TaskBody.module.css';
import { useTaskTranscript } from './useTaskTranscript';

const NO_EVENTS: readonly TeamJobEvent[] = [];
const noTerminal = () => {};

function Placeholder({ children }: { children: ReactNode }) {
  return <div className={styles.quiet}>{children}</div>;
}

/**
 * What an agent on this computer does and says on a task, drawn as the chat draws a conversation
 * and kept current while it works. Assistive technology hears a short summary now and then.
 */
export function AgentTranscript({ task }: { task: CrewTask }) {
  const { t } = useTranslation();
  const { state, loadEarlier, retry } = useTaskTranscript(task.id);
  const isRunning = task.state === 'working';
  const events = state?.events ?? NO_EVENTS;
  const view = useLiveView(events, isRunning);
  const name = task.workerName;
  const announcement = useLiveAnnouncement(events, name, isRunning);
  const renderRow = useCallback(
    (row: Row) =>
      isLiveRow(row) ? <LiveRowView row={row} name={name} project={task.project} /> : undefined,
    [name, task.project],
  );
  const isLoading = !state || (state.status === 'loading' && events.length === 0);
  const box = useRef<HTMLDivElement>(null);
  // What it does next comes in gently; what it had done when the view opened just shows.
  useRowArrivals(
    box,
    useMemo(() => view.rows.map(firstItemOf), [view.rows]),
    !isLoading,
  );
  let body: ReactNode;
  if (isLoading) body = <TranscriptSkeleton />;
  else if (state.status === 'failed') {
    body = (
      <Placeholder>
        <CircleAlert {...ICON_SM} />
        <span>{t('crewLive.failed')}</span>
        <button type="button" className={styles.retry} onClick={retry}>
          {t('crew.retry')}
        </button>
      </Placeholder>
    );
  } else if (events.length === 0) {
    body = (
      <Placeholder>
        {isRunning && <DotsSpinner isSmall />}
        <span>{isRunning ? t('crewLive.waiting', { helper: name }) : t('crewLive.empty')}</span>
      </Placeholder>
    );
  } else {
    const canLoadEarlier = state.hasEarlier && events.length < MAX_EVENTS;
    const isTrimmed = !state.hasEarlier && (events[0]?.seq ?? 1) > 1;
    const note = isTrimmed
      ? t('crewLive.trimmed')
      : state.hasEarlier && !canLoadEarlier
        ? t('crewLive.capped')
        : null;
    body = (
      <TranscriptFrame
        tabId={`crew-live-${task.id}`}
        rows={view.rows}
        isRunning={isRunning}
        isLive={false}
        onShowTerminal={noTerminal}
        renderRow={renderRow}
        hasEarlier={canLoadEarlier}
        onEarlier={loadEarlier}
        label={t('crew.task.transcript', { title: task.title })}
        header={note && <p className={styles.note}>{note}</p>}
        footer={
          <>
            {/* The summary below speaks for it; its own status would speak at every call. */}
            {isRunning && (
              <div aria-hidden="true">
                <StatusLine
                  startedAt={view.runStartedAt}
                  tokens={0}
                  isAwaiting={false}
                  isHidden={view.isStepShown}
                  activity={view.isThinking ? undefined : t('crewLive.working')}
                />
              </div>
            )}
            <LivePlan plan={view.todos} isRunning={isRunning} />
          </>
        }
      />
    );
  }
  return (
    <div ref={box} className={styles.chat}>
      {body}
      <div className="visually-hidden" role="status" aria-live="polite">
        {announcement}
      </div>
    </div>
  );
}
