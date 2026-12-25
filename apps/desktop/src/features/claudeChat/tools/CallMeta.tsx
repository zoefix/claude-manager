import { Check, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ToolChild } from '../chatModel';
import { isCrewCall } from '../crew/isCrewCall';
import { DiffChip } from '../DiffView';
import { formatElapsed } from '../format';
import { ICON_XS } from '../kit/icons';
import type { DiffStats } from '../lineDiff';
import { stageOf } from '../runs/commandWords';
import { hasSwitchedInPart } from '../subSession/switchCall';
import { isFailed, isRefused, isStopped, isTurnedDown } from '../toolActivity';
import { useNow } from '../useNow';
import styles from './CallMeta.module.css';
import { isEndUntold } from './hostCommand';
import { RefusedMark } from './Refusal';

/** Below a second the time says nothing a check mark does not. */
const MIN_SHOWN_MS = 1000;

/** How long a call has run, live while it runs; null when that is not known. */
export function useElapsed(item: ToolChild): number | null {
  const isRunning = item.state === 'running' && item.startedAt !== undefined;
  const now = useNow(isRunning && !isCrewCall(item.tool));
  if (item.startedAt === undefined) return null;
  if (isRunning) return Math.max(0, now - item.startedAt);
  return item.endedAt === undefined ? null : Math.max(0, item.endedAt - item.startedAt);
}

/** What a change did, when it did it: nothing for one that failed, stopped or was refused. */
export function shownStats(item: ToolChild, stats: DiffStats | null): DiffStats | null {
  if (!stats || (stats.added === 0 && stats.removed === 0)) return null;
  return item.state === 'done' || item.state === 'running' ? stats : null;
}

/** The right of a call's line: what it changed, how long it took, and how it ended. */
export function CallMeta({
  item,
  stats,
  isReasonShown,
}: {
  item: ToolChild;
  stats: DiffStats | null;
  /** The row's body, or the line above it, already says why it was refused. */
  isReasonShown: boolean;
}) {
  const { t } = useTranslation();
  const elapsed = useElapsed(item);
  const isRefusal = isRefused(item);
  const hasFailed = isFailed(item);
  const hasStopped = isStopped(item);
  const isDenied = isTurnedDown(item);
  const isInterrupted = item.detail?.kind === 'bash' && item.detail.isInterrupted;
  const isUntold = isEndUntold(item);
  const hasOnlyBegun = stageOf(item, false) === 'started';
  const isDone =
    item.state === 'done' &&
    !hasFailed &&
    !hasStopped &&
    !isUntold &&
    !hasOnlyBegun &&
    !hasSwitchedInPart(item);
  const changed = shownStats(item, stats);
  // A crew call's own time says nothing: its tasks' rows keep time. Nor does how long it was until a
  // command went on in the background, or until somebody turned it down.
  const isTimed =
    elapsed !== null &&
    !isCrewCall(item.tool) &&
    !isDenied &&
    (item.state === 'running' || (elapsed >= MIN_SHOWN_MS && !isRefusal && !hasOnlyBegun));
  return (
    <>
      {changed && <DiffChip added={changed.added} removed={changed.removed} />}
      {isTimed && <span className={styles.elapsed}>{formatElapsed(elapsed)}</span>}
      {isDone && !isInterrupted && (
        <span className={styles.done}>
          <Check {...ICON_XS} />
          <span className="visually-hidden">{t('chat.toolView.succeeded')}</span>
        </span>
      )}
      {item.state === 'done' && isInterrupted && (
        <span className={styles.word}>{t('chat.toolView.interrupted')}</span>
      )}
      {hasFailed && (
        <span className={styles.failed}>
          <X {...ICON_XS} />
          <span className="visually-hidden">{t('chat.toolFailed')}</span>
        </span>
      )}
      {hasStopped && <span className={styles.word}>{t('chat.toolStopped')}</span>}
      {isDenied && <span className={styles.word}>{t('codex.chat.turnedDown.mark')}</span>}
      {isUntold && <span className={styles.word}>{t('chat.toolView.ended')}</span>}
      {isRefusal && !isReasonShown && <RefusedMark />}
    </>
  );
}
