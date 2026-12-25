import { Check, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { isCrewCall } from '../crew/isCrewCall';
import { DiffChip } from '../DiffView';
import { formatElapsed } from '../format';
import { ICON_XS } from '../kit/icons';
import type { DiffStats } from '../lineDiff';
import { isRefused, isStopped } from '../toolActivity';
import { RefusedMark } from '../tools/Refusal';
import type { CallEnd } from './callKinds';
import styles from './StretchHead.module.css';
import {
  failuresOf,
  isJobGoing,
  type Stretch,
  stretchEnd,
  timeFollowed,
  timeSpent,
} from './stretches';
import { stretchCount } from './stretchWords';

/** Below a second the time says nothing a check mark does not. */
const MIN_SHOWN_MS = 1000;

/** How a line ended, in the place it keeps while it runs; what a mark cannot say, in words. */
function EndMark({ end }: { end: CallEnd | null }) {
  const { t } = useTranslation();
  if (end === 'stopped') return <span>{t('chat.toolStopped')}</span>;
  if (end === 'turnedDown') return <span>{t('codex.chat.turnedDown.mark')}</span>;
  if (end === 'interrupted') return <span>{t('chat.toolView.interrupted')}</span>;
  if (end === 'ended') return <span>{t('chat.toolView.ended')}</span>;
  return (
    <span className={styles.end} data-tone={end === 'failed' ? 'bad' : undefined}>
      {end === 'done' && <Check {...ICON_XS} />}
      {end === 'failed' && <X {...ICON_XS} />}
      {end !== null && (
        <span className="visually-hidden">
          {t(end === 'done' ? 'chat.toolView.succeeded' : 'chat.toolFailed')}
        </span>
      )}
    </span>
  );
}

/**
 * Crew calls keep no clock of their own: their tasks' rows say how long the work takes. Those that
 * were turned down took none: they only waited for the answer.
 */
function timeOf(stretch: Stretch, now: number, isGoing: boolean): number | null {
  if (stretch.family === 'turnedDown') return null;
  if (stretch.tools.every((tool) => isCrewCall(tool.tool))) return null;
  return stretch.family === 'follow'
    ? timeFollowed(stretch, now, isGoing)
    : timeSpent(stretch.tools, now);
}

/**
 * The right of a line of several calls: what they changed, how many failed or were stopped, how
 * often, how long, and how it ended. Failures are never folded away: a press leads to the last.
 */
export function StretchNumbers({
  stretch,
  stats,
  now,
  isGoing,
  isActive,
  asked,
  controls,
  onOpen,
}: {
  stretch: Stretch;
  stats: DiffStats | null;
  now: number;
  /** One of its calls runs, or what it follows does. */
  isGoing: boolean;
  /** The same, and a moment longer. */
  isActive: boolean;
  /** The call a press on the failures has opened, and what it opened in. */
  asked: string | null;
  controls: string;
  onOpen: (call: string) => void;
}) {
  const { t } = useTranslation();
  const { tools, family } = stretch;
  const failed = failuresOf(stretch);
  const last = failed.at(-1);
  // The last call's own end is told by the mark, and so is a background command's.
  const stopped = family === 'follow' ? 0 : tools.slice(0, -1).filter(isStopped).length;
  const time = timeOf(stretch, now, isGoing);
  const count = stretchCount(stretch, t);
  const end = isActive || isJobGoing(stretch) ? null : stretchEnd(stretch);
  const isAllFailed = tools.length > 1 && failed.length === tools.length;
  // One background command that failed says so with its mark and its last words.
  const isToldByEnd = family === 'follow' && failed.length === 1 && end === 'failed';
  return (
    <>
      {stats && <DiffChip added={stats.added} removed={stats.removed} />}
      {last && !isToldByEnd && (
        <button
          type="button"
          className={styles.failed}
          title={t('chat.runs.openFailed')}
          aria-expanded={asked === last.id}
          aria-controls={controls}
          onClick={() => onOpen(last.id)}
        >
          {t(isAllFailed ? 'chat.runs.allFailed' : 'chat.runs.failed', { count: failed.length })}
        </button>
      )}
      {stopped > 0 && (
        <span className={styles.stopped}>{t('chat.runs.stopped', { count: stopped })}</span>
      )}
      {tools.some(isRefused) && <RefusedMark />}
      {count && !isAllFailed && (
        <span className={family === 'follow' ? styles.quiet : undefined}>{count}</span>
      )}
      {time !== null && (isGoing || time >= MIN_SHOWN_MS) && <span>{formatElapsed(time)}</span>}
      <EndMark end={end} />
    </>
  );
}
