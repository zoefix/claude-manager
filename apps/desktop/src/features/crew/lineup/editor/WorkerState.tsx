import { useNavigate } from '@tanstack/react-router';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewWorkers } from '@/ipc/crewQueries';
import { useInstances } from '@/ipc/queries';
import type { ClaudeEngine, CrewWorker, TeamMemberRef } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import { problemWords, workerWords } from '../../model/words';
import { accountOf, workerOf } from '../../model/workers';
import { EngineFixButton } from '../../ui/EngineFixButton';
import { useWhen } from '../../useWhen';
import { canTryNow, holdsNewStarts } from '../model/cards';
import { useStartAnyway } from '../useStartAnyway';
import styles from './WorkerState.module.css';

const isSignIn = ({ problem }: CrewWorker) =>
  problem === 'signed_out' || problem === 'needs_authorization';

/**
 * Why a worker takes nothing now, and the one thing to do about it: a usage limit may be over
 * sooner than it said, so it can be tried now; one nearly full can start anyway; an account
 * signs in or is authorized right here.
 */
export function WorkerState({
  worker,
  reference,
  engine,
}: {
  /** `null` once it is known to be gone. */
  worker: CrewWorker | null;
  reference: TeamMemberRef;
  /** Whose sign-in an account works with here. */
  engine: ClaudeEngine;
}) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const now = useNow(30_000);
  const navigate = useNavigate();
  const { data: instances } = useInstances();
  const { data: signIns } = useCrewWorkers();
  const startAnyway = useStartAnyway();
  if (worker && worker.state !== 'resting' && worker.state !== 'unavailable') {
    if (!holdsNewStarts(workerOf(signIns, reference), engine)) return null;
    return (
      <div className={styles.state} data-tone="rest" role="status">
        <div className={styles.text}>
          <span className={styles.main}>{t('crewPanels.quota.hold')}</span>
          <span className={styles.detail}>{t('crewPanels.quota.holdAbout')}</span>
        </div>
        <Button
          className={styles.action}
          isPending={startAnyway.isStarting(reference)}
          onPress={() => startAnyway.start(reference)}
        >
          {t('crewPanels.quota.startAnyway')}
        </Button>
      </div>
    );
  }
  const words = worker
    ? workerWords(t, worker, now, clock)
    : { text: problemWords(t, 'gone'), tone: 'danger' as const };
  const account = accountOf(reference);
  const view = account ? instances?.find((each) => each.instance.id === account) : undefined;
  const openAccount = view && (
    <Button
      className={styles.action}
      onPress={() =>
        void navigate({
          to: '/accounts/$slot',
          params: { slot: view.instance.slot },
        })
      }
    >
      {t('crewLineup.editor.openAccount')}
    </Button>
  );
  return (
    <div className={styles.state} data-tone={words.tone} role="status">
      <div className={styles.text}>
        <span className={styles.main}>{words.text}</span>
        {worker?.detail && worker.state === 'unavailable' && (
          <span className={styles.detail}>{worker.detail}</span>
        )}
      </div>
      {canTryNow(worker) ? (
        <Button
          className={styles.action}
          isPending={startAnyway.isStarting(reference)}
          onPress={() => startAnyway.start(reference)}
        >
          {t('crewLineup.editor.tryNow')}
        </Button>
      ) : view && worker && isSignIn(worker) ? (
        <EngineFixButton worker={reference} engine={engine} fallback={openAccount} />
      ) : (
        openAccount
      )}
    </div>
  );
}
