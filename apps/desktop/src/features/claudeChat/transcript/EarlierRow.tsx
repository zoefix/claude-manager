import { useContext } from 'react';
import { useTranslation } from 'react-i18next';
import { Spinner } from '@/ui/Spinner';
import { useRetry } from '../history/useRetry';
import { EndedPast, ReadTab } from '../stopped/EndedPast';
import { useAgentName, useHasTabTerminal } from '../tabProvider';
import { isSettled } from '../viewer/chatViewer';
import type { PassingProblem, PastProblem } from '../viewer/viewerTypes';
import styles from './EarlierRow.module.css';

const NOTES = {
  waiting: 'chat.history.past.waitingDetail',
  unread: 'chat.history.resumeFailed',
  nothing: 'chat.history.past.nothing',
} as const satisfies Record<PassingProblem, string>;

interface EarlierRowProps<Problem> {
  problem: Problem | null;
  isLoading: boolean;
  onShow: () => void;
}

/** Above the first row drawn, the way to what came before it; when that did not come, why. */
export function EarlierRow({ problem, ...rest }: EarlierRowProps<PastProblem>) {
  const tabId = useContext(ReadTab);
  // Nothing to press: it takes the conversation going on, or its account running.
  if (problem !== null && isSettled(problem)) {
    return (
      <p className={styles.note}>
        <EndedPast tabId={tabId} />
      </p>
    );
  }
  return <EarlierButton {...rest} problem={problem} />;
}

function EarlierButton({ problem, isLoading, onShow }: EarlierRowProps<PassingProblem>) {
  const { t } = useTranslation();
  const name = useAgentName(useContext(ReadTab));
  const { isSlow, isPending, retry } = useRetry(isLoading, onShow);
  const isBusy = problem ? isPending : isSlow;
  const idle = problem ? 'chat.history.past.retry' : 'chat.history.showEarlier';
  return (
    <>
      {problem && (
        <div className={styles.note} role="status">
          {t(NOTES[problem], { name })}
        </div>
      )}
      <button
        type="button"
        className={styles.earlier}
        aria-busy={isBusy || undefined}
        onClick={problem ? retry : onShow}
      >
        {isBusy && <Spinner size="small" />}
        {t(isSlow && !problem ? 'chat.history.past.loading' : idle)}
      </button>
    </>
  );
}

/** Above the first row held when there are older ones than the view has room for. */
export function EarlierCut() {
  const { t } = useTranslation();
  const hasTerminal = useHasTabTerminal(useContext(ReadTab));
  return (
    <p className={styles.note}>
      {t(hasTerminal ? 'chat.history.past.cut' : 'codex.chat.past.cut')}
    </p>
  );
}
