import {
  CirclePause,
  CircleStop,
  Clock,
  FolderX,
  KeyRound,
  MemoryStick,
  MessagesSquare,
  TimerOff,
  UserRoundX,
  UsersRound,
} from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewProjects } from '@/ipc/crewQueries';
import type { CrewGoal, CrewGoalWaitReason } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import { useGoalChange } from '../crewMutations';
import { triedAgainAt } from '../model/goalWait';
import { isAccount, workerKey } from '../model/workers';
import { usePauseAll } from '../pause/usePauseAll';
import { GiveFolder } from '../project/GiveFolder';
import { EngineFixButton } from '../ui/EngineFixButton';
import { useScrollEdges } from '../ui/scrollEdges';
import { TalkButton } from '../ui/TalkButton';
import { useCrewNav } from '../useCrewNav';
import { useRefusal } from '../useRefusal';
import { useWhen } from '../useWhen';
import { useEngineOf } from '../useWorkers';
import conversation from './Conversation.module.css';
import styles from './GoalWaitPanel.module.css';
import { goalWaitDetail, goalWaitWords, leadProgram } from './goalWords';
import { useTakeOver } from './takeOver/useTakeOver';

/** Why it waits. `stopped`, with no reason of its own: until the person lets it go on. */
type Wait = CrewGoalWaitReason | 'stopped';

const ICONS: Readonly<Record<Wait, ReactNode>> = {
  no_lead: <UsersRound />,
  seats_full: <Clock />,
  resting: <Clock />,
  signed_out: <UserRoundX />,
  needs_authorization: <KeyRound />,
  held: <CirclePause />,
  folder_not_shared: <FolderX />,
  claude_not_ready: <TimerOff />,
  unavailable: <UserRoundX />,
  paused: <CirclePause />,
  memory: <MemoryStick />,
  chats: <MessagesSquare />,
  stopped: <CircleStop />,
};

/** Reasons that only pass once the person, or another try, does something. */
const TRY_AGAIN: ReadonlySet<Wait> = new Set([
  'folder_not_shared',
  'claude_not_ready',
  'unavailable',
  'signed_out',
  'stopped',
]);
const LINEUP: ReadonlySet<Wait> = new Set([
  'no_lead',
  'seats_full',
  'resting',
  'signed_out',
  'needs_authorization',
  'held',
  'unavailable',
]);

/**
 * How a new conversation helps a goal that waits: `first`, where another try would most likely
 * stop at the same place, or beside it.
 */
function anewFor({ session, waiting }: CrewGoal): 'first' | 'beside' | undefined {
  // A goal with no conversation yet has nothing to leave.
  if (session === undefined) return undefined;
  if (waiting?.reason === 'unavailable') return waiting.why === 'gone' ? undefined : 'beside';
  if (waiting?.reason !== 'claude_not_ready') return undefined;
  // It was only slow: a new one would be no faster.
  if (triedAgainAt(waiting) !== undefined) return undefined;
  const { why } = waiting;
  if (why === 'timed_out' || why === 'record_not_found') return 'first';
  // It goes on by itself once its conversations are there.
  return why === 'records_not_mounted' || why === 'records_account_stopped' ? 'beside' : undefined;
}

/**
 * In the conversation's place while a goal waits for 駕駛員: why, in the person's words, and what
 * they can do about it.
 */
export function GoalWaitPanel({ goal, onSettings }: { goal: CrewGoal; onSettings: () => void }) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const go = useCrewNav();
  const refuse = useRefusal();
  const open = useGoalChange('crew.openGoal');
  const anew = useTakeOver(goal);
  const { bytes } = useFormat();
  const pause = usePauseAll();
  const edges = useScrollEdges('y');
  const reason: Wait = goal.waiting?.reason ?? 'stopped';
  const wider = goal.waiting?.wider;
  const isFolder = reason === 'folder_not_shared' && wider !== undefined;
  const detail = goal.waiting ? goalWaitDetail(goal.waiting, clock, t) : t('crew.goalWait.stopped');
  const goesOnItself = triedAgainAt(goal.waiting) !== undefined;
  const worker = goal.waiting?.worker?.worker;
  const engineOf = useEngineOf();
  const { data: projects } = useCrewProjects();
  const card =
    worker &&
    projects
      ?.find((each) => each.id === goal.project)
      ?.members.find((each) => each.isLead && workerKey(each.worker) === workerKey(worker));
  // An account's sign-in, which the person gives right here.
  const signsIn =
    (reason === 'signed_out' || reason === 'needs_authorization') &&
    worker !== undefined &&
    isAccount(worker);
  const again = () => open.mutate({ goal: goal.id }, { onError: refuse });
  const startsAnew = anewFor(goal);
  // A large record explains a timeout, and nothing else.
  const record = goal.waiting?.why === 'timed_out' ? goal.record : undefined;
  return (
    <div className={styles.wait} data-wait={reason} role="status">
      <span className={styles.icon} aria-hidden="true">
        {goesOnItself ? <Clock /> : ICONS[reason]}
      </span>
      <h3 className={styles.title}>{goalWaitWords(goal.waiting, clock, t, pause.state?.plugin)}</h3>
      <div ref={edges} className={classNames(styles.words, conversation.givesWay)}>
        {detail && !isFolder && <p className={styles.body}>{detail}</p>}
        {startsAnew && (
          <p className={styles.body}>
            {record
              ? t('crew.goalWait.anewLarge', {
                  size: bytes(record.bytes),
                  program: leadProgram(goal.waiting?.worker),
                })
              : t('crew.goalWait.anew')}
          </p>
        )}
      </div>
      {wider && <GiveFolder project={goal.project} wider={wider} />}
      <div className={styles.actions}>
        {LINEUP.has(reason) && (
          <TalkButton
            variant={reason === 'no_lead' ? 'primary' : 'card'}
            onPress={() => go({ tab: 'lineup' })}
          >
            {t('crew.goalWait.lineup')}
          </TalkButton>
        )}
        {reason === 'folder_not_shared' && !isFolder && (
          <TalkButton onPress={onSettings}>{t('crew.goalWait.folders')}</TalkButton>
        )}
        {reason === 'paused' && (
          <TalkButton variant="primary" onPress={pause.resume}>
            {t('crew.pause.pill.resume')}
          </TalkButton>
        )}
        {startsAnew && (
          <TalkButton
            variant={startsAnew === 'first' ? 'primary' : 'card'}
            isPending={anew.isPending}
            isDisabled={open.isPending}
            onPress={() => anew.takeOver()}
          >
            {t('crew.anew.start')}
          </TalkButton>
        )}
        {TRY_AGAIN.has(reason) && !isFolder && (
          <TalkButton
            variant={signsIn || goesOnItself || startsAnew === 'first' ? 'card' : 'primary'}
            isPending={open.isPending}
            isDisabled={anew.isPending}
            onPress={again}
          >
            {reason === 'stopped'
              ? t('crew.task.goOn')
              : t(startsAnew ? 'crew.goalWait.again' : 'crew.retry')}
          </TalkButton>
        )}
        {signsIn && (
          <EngineFixButton
            worker={worker}
            engine={reason === 'needs_authorization' ? 'desktop' : engineOf(worker, card?.engine)}
            look="primary"
            onDone={again}
          />
        )}
      </div>
    </div>
  );
}
