import { CheckCheck, RotateCcw } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { KIND_ICONS } from '@/features/crew/board/KindMark';
import { setPanelTab } from '@/features/crew/board/panelTab';
import { useCrewNav } from '@/features/crew/useCrewNav';
import type { ToolItem } from '../chatModel';
import { boardCallOf, boardCardKind } from './boardCall';
import { Card, type Tone } from './CallParts';
import styles from './CrewCallCard.module.css';
import { useCrewCalls } from './crewCalls';
import { boardTitle } from './crewWords';

/**
 * 駕駛員's say on the board as a quiet card: a decision with its words, a warning or a question
 * and whom it reached, a thread put away or opened again. On the 協作 page it leads to the
 * thread.
 */
export function BoardCallCard({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  const calls = useCrewCalls();
  const go = useCrewNav();
  const isRunning = tool.state === 'running';
  const call = boardCallOf(tool);
  const shown = boardCardKind(call);
  const thread = call.thread ?? call.answeredThread;
  const icon =
    shown === 'closed'
      ? CheckCheck
      : shown === 'opened'
        ? RotateCcw
        : KIND_ICONS[shown === 'warned' ? 'warning' : shown === 'asked' ? 'question' : 'decision'];
  const tone: Tone = shown === 'warned' && !call.isRepeated ? 'warn' : 'plain';
  // Whom it reached as the daemon answered; nothing when it posted nothing.
  const names = call.isRepeated ? [] : call.isToAll ? [t('crew.board.who.all')] : call.reached;
  return (
    <Card icon={icon} title={boardTitle(tool, isRunning, t)} tone={tone} isRunning={isRunning}>
      {call.text && (
        <p className={styles.note} data-board={call.isRepeated ? undefined : (shown ?? undefined)}>
          {call.text}
        </p>
      )}
      {(names.length > 0 || (thread && calls)) && (
        <div className={styles.chips}>
          {names.map((name) => (
            <span key={name} className={styles.chip}>
              <span className={styles.chipTitle}>{name}</span>
            </span>
          ))}
          {thread && calls && (
            <Button
              className={styles.chip}
              data-opens=""
              onPress={() => {
                setPanelTab(calls.project.id, 'board');
                go({ thread, tab: 'chat' });
              }}
            >
              <span className={styles.chipTitle}>{t('crew.board.peer.open')}</span>
            </Button>
          )}
        </div>
      )}
    </Card>
  );
}
