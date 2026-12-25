import { TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Spinner } from '@/ui/Spinner';
import { mayRetry } from '../answer/send';
import { type Card, endOf } from '../model/desk';
import { leavesWords, questionsOf } from '../model/entry';
import type { DeskActs } from '../useDesk';
import styles from './FootLine.module.css';
import { problemLine, takenBackLine } from './standing';

export interface FootLineProps {
  card: Card;
  isConnected: boolean;
  /** The buttons under it lead to the app already. */
  hasWay: boolean;
  acts: DeskActs;
}

const hasUnsent = ({ entry, notice }: Card) => leavesWords(entry, questionsOf(notice));

/** Whether something stands in the way of an answer, or has to be said before it goes. */
export function hasLine(card: Card, isConnected: boolean): boolean {
  switch (card.entry.phase.kind) {
    case 'failed':
    case 'wordless':
    case 'parting':
      return true;
    case 'counting':
      return hasUnsent(card);
    case 'open':
      return endOf(card) !== null || !isConnected;
    default:
      return false;
  }
}

/** One line over the answer row: what went wrong, or what the words typed will come to. */
export function FootLine({ card, isConnected, hasWay, acts }: FootLineProps) {
  const { t } = useTranslation();
  const { phase } = card.entry;
  if (endOf(card) !== null) return <Line tone="quiet">{takenBackLine(card, t)}</Line>;
  switch (phase.kind) {
    case 'failed': {
      const mayAgain = mayRetry(phase.problem);
      return (
        <Line
          tone="danger"
          icon={<TriangleAlert size={13} strokeWidth={2.2} aria-hidden="true" />}
          action={
            (mayAgain || !hasWay) && (
              <button
                type="button"
                className={styles.action}
                disabled={mayAgain && !isConnected}
                onClick={() => (mayAgain ? acts.retry(card.id) : acts.go(card.id))}
              >
                {mayAgain ? t('notices.action.retry') : t('notices.open')}
              </button>
            )
          }
        >
          {problemLine(phase, card.notice, t)}
        </Line>
      );
    }
    case 'wordless':
      return (
        <Line tone="warn">
          {t(card.notice.body.kind === 'plan' ? 'notices.noNote.plan' : 'notices.noNote.allow')}
        </Line>
      );
    case 'parting':
      return <Line tone="warn">{t('notices.parting')}</Line>;
    case 'counting':
      return <Line tone="warn">{t('notices.noNote.option')}</Line>;
    default:
      return (
        <Line tone="quiet" icon={<Spinner size="small" />}>
          {t('notices.offline')}
        </Line>
      );
  }
}

function Line({
  tone,
  icon,
  action,
  children,
}: {
  tone: 'danger' | 'warn' | 'quiet';
  icon?: ReactNode;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className={styles.line} data-tone={tone}>
      {icon}
      <span className={styles.text}>{children}</span>
      {action}
    </div>
  );
}
