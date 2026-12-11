import {
  GitMerge,
  GitPullRequestArrow,
  GitPullRequestClosed,
  RefreshCw,
  Send,
  Undo2,
} from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewTaskStep } from '@/ipc/crewOpsMutations';
import { useCrewOpenTasks } from '@/ipc/crewQueries';
import type { ChangeCrewHandIn, CrewHandIn, CrewProject, CrewTask } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { TextField } from '@/ui/TextField';
import { takeInProblem } from '../model/handIn';
import { TalkButton } from '../ui/TalkButton';
import { useRefusal } from '../useRefusal';
import { useWhen } from '../useWhen';
import { type CardTone, FootCard } from './FootCard';
import styles from './HandInCard.module.css';
import { canCheck, canMarkMerged, canMarkRejected, canWithdraw, waitingOn } from './handInModel';

type Step = Omit<ChangeCrewHandIn, 'task'>;

/** The daemon takes a commit id of at least 7 hex digits. */
const COMMIT_ID = /^[0-9a-f]{7,64}$/i;

function toneOf(task: CrewTask, handIn: CrewHandIn): CardTone {
  if (handIn.state === 'rejected') return 'danger';
  if (handIn.state === 'withdrawn') return 'quiet';
  if (handIn.state === 'merged' && takeInProblem(task) === undefined) return 'ok';
  return task.next === 'you' ? 'you' : 'live';
}

function useStateWords(task: CrewTask, handIn: CrewHandIn): string {
  const { t } = useTranslation();
  switch (handIn.state) {
    case 'queued':
      if (handIn.byHand) return t('crewTask.handIn.state.byHand');
      return handIn.position === undefined
        ? t('crewTask.handIn.state.queued')
        : t('crewTask.handIn.state.queuedAt', { position: handIn.position });
    case 'merged':
      if (task.state === 'closed') return t('crewTask.handIn.state.merged');
      return t(
        takeInProblem(task) === undefined
          ? 'crewTask.handIn.state.wrapping'
          : 'crewTask.handIn.state.notTaken',
      );
    default:
      return t(`crewTask.handIn.state.${handIn.state}`);
  }
}

/**
 * Where a task's hand-in to the project's merge queue stands, and what the person can do about
 * it: take it back, say how it went where nothing else can, have it looked at now, or let later
 * tasks start anyway.
 */
export function HandInCard({
  project,
  task,
  handIn,
}: {
  project: CrewProject;
  task: CrewTask;
  handIn: CrewHandIn;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const { clock } = useWhen();
  const now = useNow(60_000);
  const refuse = useRefusal();
  const stepping = useCrewTaskStep('crew.handIn');
  const words = useStateWords(task, handIn);
  const { data: tasks = [] } = useCrewOpenTasks(project.id);
  const waiting = waitingOn(task, tasks);
  const [confirming, setConfirming] = useState<'withdraw' | 'dont_wait' | null>(null);
  const [marking, setMarking] = useState<'mark_merged' | 'mark_rejected' | null>(null);
  const [value, setValue] = useState('');
  const isStuck = takeInProblem(task) !== undefined;
  // While the queue's word still counts, as the daemon has it.
  const withdraws = canWithdraw(task);
  const canRelease = withdraws && !handIn.isReleased && waiting.length > 0;
  const marksMerged = canMarkMerged(task);
  const marksRejected = canMarkRejected(task);
  const checks = canCheck(task);

  const said = value.trim();
  // Where the queue's own commit is not here, only the one it became will do.
  const isCommitBad = marking === 'mark_merged' && (said === '' ? isStuck : !COMMIT_ID.test(said));

  const take = (step: Step) => {
    // Not by a per-call callback: a step may close the task and take this card with it.
    void stepping.mutateAsync({ task: task.id, ...step }).then(() => {
      setMarking(null);
      setValue('');
    }, refuse);
  };
  const confirmMark = () => {
    if (isCommitBad || stepping.isPending) return;
    if (marking === 'mark_merged') take({ step: marking, ...(said ? { commit: said } : {}) });
    else if (marking) take({ step: marking, ...(said ? { reason: said } : {}) });
  };
  const startMarking = (step: 'mark_merged' | 'mark_rejected') => {
    setValue('');
    setMarking(step);
  };

  const ids = [
    handIn.id,
    handIn.commit && t('crewTask.handIn.commit', { commit: handIn.commit }),
    handIn.mergedCommit && t('crewTask.handIn.mergedAs', { commit: handIn.mergedCommit }),
  ].filter(Boolean);

  return (
    <FootCard
      tone={toneOf(task, handIn)}
      icon={
        handIn.state === 'merged' ? (
          <GitMerge />
        ) : handIn.state === 'rejected' ? (
          <GitPullRequestClosed />
        ) : handIn.state === 'sending' ? (
          <Send />
        ) : (
          <GitPullRequestArrow />
        )
      }
      title={words}
      aside={
        handIn.checkedAt && withdraws
          ? t('crewTask.handIn.checked', { time: clock(handIn.checkedAt) })
          : format.relative(handIn.at, now)
      }
    >
      {isStuck && <p className={styles.why}>{t('crewTask.handIn.whyNotTaken')}</p>}
      {handIn.reason && (handIn.state === 'rejected' || isStuck) && (
        <p className={isStuck ? styles.detail : styles.reason}>{handIn.reason}</p>
      )}
      {ids.length > 0 && <p className={styles.ids}>{ids.join(' · ')}</p>}
      {waiting.length > 0 && !handIn.isReleased && (
        <p className={styles.waiting}>
          {t('crewTask.handIn.waiting', {
            count: waiting.length,
            title: waiting[0]?.title ?? '',
          })}
        </p>
      )}
      {handIn.isReleased && <p className={styles.waiting}>{t('crewTask.handIn.released')}</p>}
      {marking ? (
        <form
          className={styles.mark}
          onSubmit={(event) => {
            event.preventDefault();
            confirmMark();
          }}
        >
          <TextField
            className={styles.field}
            label={t(
              marking === 'mark_rejected'
                ? 'crewTask.handIn.reasonField'
                : isStuck
                  ? 'crewTask.handIn.commitNeeded'
                  : 'crewTask.handIn.commitField',
            )}
            errorMessage={
              marking === 'mark_merged' && said !== '' && !COMMIT_ID.test(said)
                ? t('crewTask.handIn.commitInvalid')
                : undefined
            }
            isMono={marking === 'mark_merged'}
            value={value}
            onChange={setValue}
            autoFocus
          />
          <div className={styles.actions}>
            <TalkButton size="small" onPress={() => setMarking(null)}>
              {t('common.cancel')}
            </TalkButton>
            <TalkButton
              size="small"
              variant="primary"
              type="submit"
              isDisabled={isCommitBad}
              isPending={stepping.isPending}
            >
              {t(
                marking === 'mark_merged'
                  ? 'crewTask.handIn.confirmMerged'
                  : 'crewTask.handIn.confirmRejected',
              )}
            </TalkButton>
          </div>
        </form>
      ) : (
        (canRelease || marksMerged || withdraws || checks) && (
          <div className={styles.actions}>
            {checks && (
              <TalkButton
                size="small"
                icon={<RefreshCw size={13} strokeWidth={2} aria-hidden="true" />}
                isPending={stepping.isPending && stepping.variables?.step === 'check'}
                onPress={() => take({ step: 'check' })}
              >
                {t('crewTask.handIn.checkNow')}
              </TalkButton>
            )}
            {canRelease && (
              <TalkButton size="small" onPress={() => setConfirming('dont_wait')}>
                {t('crewTask.handIn.dontWait')}
              </TalkButton>
            )}
            {marksMerged && (
              <TalkButton size="small" onPress={() => startMarking('mark_merged')}>
                {t('crewTask.handIn.markMerged')}
              </TalkButton>
            )}
            {marksRejected && (
              <TalkButton size="small" onPress={() => startMarking('mark_rejected')}>
                {t('crewTask.handIn.markRejected')}
              </TalkButton>
            )}
            {withdraws && (
              <TalkButton
                size="small"
                icon={<Undo2 size={13} strokeWidth={2} aria-hidden="true" />}
                isPending={stepping.isPending && stepping.variables?.step === 'withdraw'}
                onPress={() => setConfirming('withdraw')}
              >
                {t('crewTask.handIn.withdraw')}
              </TalkButton>
            )}
          </div>
        )
      )}
      <AlertDialog
        isOpen={confirming !== null}
        onOpenChange={(isShown) => !isShown && setConfirming(null)}
        title={
          confirming === 'dont_wait'
            ? t('crewTask.handIn.dontWaitTitle')
            : t('crewTask.handIn.withdrawTitle', { title: task.title })
        }
        actions={(close) => (
          <>
            <Button onPress={close} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button
              variant="primary"
              onPress={() => {
                const step = confirming;
                close();
                if (step) take({ step });
              }}
            >
              {t(
                confirming === 'dont_wait'
                  ? 'crewTask.handIn.dontWait'
                  : 'crewTask.handIn.withdraw',
              )}
            </Button>
          </>
        )}
      >
        {t(
          confirming === 'dont_wait'
            ? 'crewTask.handIn.dontWaitBody'
            : isStuck
              ? 'crewTask.handIn.withdrawMergedBody'
              : 'crewTask.handIn.withdrawBody',
        )}
      </AlertDialog>
    </FootCard>
  );
}
