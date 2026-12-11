import { Pin } from 'lucide-react';
import { useId, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewPost } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { useWhen } from '../useWhen';
import { posterName } from './boardWords';
import styles from './PinnedDecisions.module.css';

/** Decisions shown before the rest wait behind a press. */
const SHOWN = 2;

/**
 * 「目標的決定」 on top of the board: what 駕駛員 or the person settled, newest first, each one
 * opening the thread it was settled in.
 */
export function PinnedDecisions({
  decisions,
  now,
  onOpen,
}: {
  decisions: readonly CrewPost[];
  now: number;
  onOpen: (thread: string) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const when = useWhen();
  const listId = useId();
  const [isWhole, setIsWhole] = useState(false);
  if (decisions.length === 0) return null;
  const shown = isWhole ? decisions : decisions.slice(0, SHOWN);
  const rest = decisions.length - SHOWN;
  return (
    <section className={styles.pinned} aria-label={t('crew.board.pinned.title')}>
      <h3 className={styles.title}>
        <Pin className={styles.pin} aria-hidden="true" />
        {t('crew.board.pinned.title')}
        <span className={styles.count} aria-hidden="true">
          {format.number(decisions.length)}
        </span>
      </h3>
      <ul id={listId} className={styles.list}>
        {shown.map((decision) => {
          const who = posterName(decision.by, t);
          return (
            <li key={decision.id}>
              <Button
                className={styles.decision}
                data-decision-open={decision.thread}
                aria-label={[decision.text, who, when.clock(decision.at)].join(
                  t('common.listSeparator'),
                )}
                onPress={() => onOpen(decision.thread)}
              >
                <span className={styles.text} aria-hidden="true">
                  {decision.text}
                </span>
                <span className={styles.meta} aria-hidden="true">
                  {who}
                  <span className={styles.dot}>·</span>
                  <span title={when.clock(decision.at)}>{when.ago(decision.at, now)}</span>
                </span>
              </Button>
            </li>
          );
        })}
      </ul>
      {rest > 0 && (
        <Button
          className={styles.more}
          aria-expanded={isWhole}
          aria-controls={listId}
          onPress={() => setIsWhole(!isWhole)}
        >
          {isWhole ? t('crew.board.pinned.less') : t('crew.board.pinned.more', { count: rest })}
        </Button>
      )}
    </section>
  );
}
