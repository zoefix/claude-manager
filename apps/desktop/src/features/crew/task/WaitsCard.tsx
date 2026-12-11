import type { TFunction } from 'i18next';
import { Hourglass, Rocket } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useCancelCrewWatch } from '@/ipc/crewOpsMutations';
import { useCrewTask } from '@/ipc/crewQueries';
import type { CrewCondition, CrewProject, CrewTask, CrewWatch } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { showToast } from '@/ui/Toast';
import { Tooltip } from '@/ui/Tooltip';
import { answerWords } from '../board/boardWords';
import { useStartAnyway } from '../lineup/useStartAnyway';
import { TalkButton } from '../ui/TalkButton';
import { useRefusal } from '../useRefusal';
import { useWhen } from '../useWhen';
import { useWordContext } from '../useWordContext';
import { FootCard } from './FootCard';
import { shownPath } from './useOpenFile';
import styles from './WaitsCard.module.css';

function conditionWords(
  condition: CrewCondition,
  folders: readonly string[],
  clock: (at: string) => string,
  nameOf: ((task: string) => string | undefined) | undefined,
  t: TFunction,
): string {
  switch (condition.kind) {
    case 'time':
      return t('crewTask.waits.time', { time: clock(condition.at) });
    case 'file':
      return t('crewTask.waits.file', { path: shownPath(condition.path, folders) });
    case 'files': {
      const paths = condition.paths.map((path) => shownPath(path, folders));
      return paths.length === 1
        ? t('crewTask.waits.file', { path: paths[0] })
        : t('crewTask.waits.files', { paths: paths.join(t('common.listSeparator')) });
    }
    case 'log':
      return t('crewTask.waits.log', {
        path: shownPath(condition.path, folders),
        text: condition.contains,
      });
    case 'process':
      return t('crewTask.waits.process', { pid: condition.pid });
    case 'job':
      return t('crewTask.waits.job', { job: condition.job });
    case 'answer':
      return answerWords(condition, nameOf, t);
  }
}

/** What a task waits for outside the collaboration, each wait one the person may end. */
export function WaitsCard({ project, task }: { project: CrewProject; task: CrewTask }) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const { memberNameOf } = useWordContext(project);
  const refuse = useRefusal();
  const cancelling = useCancelCrewWatch();
  const { data: detail } = useCrewTask(task.id);
  const watches = detail?.watches?.filter((watch) => watch.state === 'pending') ?? [];
  if (watches.length === 0) return null;
  const cancel = (watch: CrewWatch) => {
    void cancelling
      .mutateAsync({ watch: watch.id })
      .then(() => showToast({ title: t('crewTask.waits.cancelled') }), refuse);
  };
  return (
    <FootCard icon={<Hourglass />} title={t('crewTask.waits.title')}>
      <ul className={styles.list}>
        {watches.map((watch) => (
          <li key={watch.id} className={styles.wait}>
            <div className={styles.words}>
              <p className={styles.what}>
                {conditionWords(watch.condition, project.folders, clock, memberNameOf, t)}
              </p>
              <p className={styles.more}>
                {watch.note && <span>{watch.note}</span>}
                <span>{t('crewTask.waits.deadline', { time: clock(watch.deadline) })}</span>
              </p>
            </div>
            <Tooltip content={t('crewTask.waits.cancelHint')}>
              <TalkButton
                size="small"
                isPending={cancelling.isPending && cancelling.variables?.watch === watch.id}
                onPress={() => cancel(watch)}
              >
                {t('crewTask.waits.cancel')}
              </TalkButton>
            </Tooltip>
          </li>
        ))}
      </ul>
    </FootCard>
  );
}

/**
 * Held back to spare a nearly full quota: it starts by itself once the limit resets, or now if
 * the person says so (`crew.endRest`).
 */
export function QuotaCard({ task }: { task: CrewTask }) {
  const { t } = useTranslation();
  const anyway = useStartAnyway();
  const name = spacedName(task.workerName);
  return (
    <FootCard icon={<Hourglass />} title={t('crewTask.quota.title')}>
      <div className={styles.wait}>
        <div className={styles.words}>
          <p className={styles.what}>{tightenPunctuation(t('crewTask.quota.say', { name }))}</p>
        </div>
        <TalkButton
          size="small"
          icon={<Rocket size={13} strokeWidth={2} aria-hidden="true" />}
          isPending={anyway.isStarting(task.worker)}
          aria-label={tightenPunctuation(t('crewRail.wait.startAnywayOn', { name }))}
          onPress={() => anyway.start(task.worker)}
        >
          {t('crewRail.wait.startAnyway')}
        </TalkButton>
      </div>
    </FootCard>
  );
}
