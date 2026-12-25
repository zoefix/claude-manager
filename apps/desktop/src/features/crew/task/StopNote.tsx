import { CircleAlert, Play } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewProject, CrewStop, CrewTask } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { fullName } from '../model/words';
import { isAccount } from '../model/workers';
import { useMovableTo } from '../rail/MoveMenu';
import { EngineFixButton } from '../ui/EngineFixButton';
import { TalkButton } from '../ui/TalkButton';
import { MoveTaskMenu } from './MoveTaskMenu';
import styles from './StopNote.module.css';
import { movesFirst } from './taskModel';
import type { TaskActions } from './useTaskActions';

/**
 * Why a task stopped, when the cause is known: one plain sentence and the step that gets it
 * going again. What the program said stays under it, as it came.
 */
export function StopNote({
  project,
  task,
  stop,
  actions,
}: {
  project: CrewProject;
  task: CrewTask;
  stop: CrewStop;
  actions: TaskActions;
}) {
  const { t } = useTranslation();
  const sayId = useId();
  const standIns = useMovableTo(project, task.member, task.worker);
  const { cause } = stop;
  if (!cause) {
    return stop.detail ? <p className={styles.detail}>{stop.detail}</p> : null;
  }
  const goOn = (
    <TalkButton
      variant="primary"
      size="small"
      icon={<Play size={11} fill="currentColor" strokeWidth={0} aria-hidden="true" />}
      isPending={actions.isGoingOn}
      onPress={actions.goOn}
    >
      {t('crew.task.goOn')}
    </TalkButton>
  );
  let step = goOn;
  if (movesFirst(cause) && standIns.length > 0) {
    step = (
      <MoveTaskMenu
        project={project}
        task={task}
        actions={actions}
        variant="primary"
        avoid={task.worker}
      />
    );
  } else if (cause === 'signed_out' && isAccount(task.worker)) {
    const engine = project.members.find((each) => each.id === task.member)?.engine;
    step = (
      <EngineFixButton
        worker={task.worker}
        engine={engine ?? 'desktop'}
        look="primary"
        fallback={goOn}
      />
    );
  }
  const name = spacedName(fullName(t, { worker: task.worker, name: task.workerName }));
  return (
    <section className={styles.card} aria-labelledby={sayId}>
      <CircleAlert className={styles.mark} aria-hidden="true" />
      <div className={styles.words}>
        <p id={sayId} className={styles.say}>
          {tightenPunctuation(t(`crewTask.stop.${cause}`, { name }))}
        </p>
        {stop.detail && <p className={styles.said}>{stop.detail}</p>}
      </div>
      <div className={styles.step}>{step}</div>
    </section>
  );
}
