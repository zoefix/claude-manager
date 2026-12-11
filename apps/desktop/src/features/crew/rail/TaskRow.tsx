import {
  Check,
  Clock,
  Copy,
  GitFork,
  Hammer,
  Hourglass,
  type LucideIcon,
  MessageCircleQuestion,
  MessagesSquare,
  SearchCheck,
  ShieldAlert,
  ShieldCheck,
  SquaresIntersect,
  TriangleAlert,
  Zap,
} from 'lucide-react';
import { memo, type ReactNode } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember, CrewTask } from '@/ipc/types';
import { isUnseen, useSeenStore } from '../attention/seenStore';
import type { FlagKind, TaskFlag } from '../model/flags';
import type { LineTone } from '../model/words';
import { TaskFace } from '../people/TaskFace';
import { useRunsWith } from '../useRunsWith';
import styles from './TaskRow.module.css';
import type { TaskTime } from './useTaskTime';

const FLAG_ICONS: Readonly<Record<FlagKind, LucideIcon>> = {
  variant: Copy,
  review: SearchCheck,
  verify: ShieldCheck,
  standing: MessageCircleQuestion,
  fork: GitFork,
  quiet: Hourglass,
  queue: Hammer,
  restricted: ShieldAlert,
  overlap: SquaresIntersect,
  outside: TriangleAlert,
  board: MessagesSquare,
};

/** Two bolts for this one, as on its card. */
const FASTEST = 'ultrafast';

/** A task the person may pick among others, to act on several at once. */
export interface RowPick {
  /** Tasks are being picked: a press picks it instead of opening it. */
  isOn: boolean;
  isPicked: boolean;
  /** With Shift it picks a range, and starts picking when nothing was. */
  press: (isRange: boolean) => void;
}

/**
 * One task: who does it, its title, one line on how it goes, what it works with, when, and a dot
 * while its result has not been looked at. Pressed it opens at the side, ⌘-pressed in the middle;
 * Shift-pressed, or while picking, it is picked.
 */
export const TaskRow = memo(function TaskRow({
  project,
  task,
  member,
  line,
  detail,
  tone,
  time,
  isOpen,
  isNested = false,
  isOnCard = false,
  action = null,
  flags = [],
  pick,
  onOpen,
}: {
  project: string;
  task: CrewTask;
  member: CrewMember | undefined;
  line: string;
  /** What a tooltip says of the line instead of it. */
  detail?: string | undefined;
  tone: LineTone;
  time: TaskTime;
  /** It shows in the middle. */
  isOpen: boolean;
  /** Under a folded row that is open. */
  isNested?: boolean;
  /** In the tray, whose card its colors go by. */
  isOnCard?: boolean;
  /** A button of its own at the end of its line. */
  action?: ReactNode;
  /** What it is marked with, under its line. */
  flags?: readonly TaskFlag[];
  pick?: RowPick | undefined;
  onOpen: (task: string, at: 'side' | 'middle') => void;
}) {
  const { t } = useTranslation();
  const isNew = useSeenStore((state) => isUnseen(task, state.seen));
  const unread = task.unread ?? 0;
  const name = task.memberName;
  const runs = useRunsWith(task);
  const runsTip = [
    runs.words.sentence,
    runs.speed ? t('crewLineup.speed.is', { tier: runs.speed }) : null,
  ]
    .filter(Boolean)
    .join(t('common.listSeparator'));
  const label = [
    task.title,
    name,
    line,
    ...flags.map((flag) => flag.text),
    runsTip,
    task.ref,
    time.title,
    isNew ? t('crew.rail.unseen') : null,
    unread > 0 ? t('crew.rail.unread', { count: unread }) : null,
  ]
    .filter(Boolean)
    .join(t('common.listSeparator'));
  const isPicking = pick?.isOn === true;
  const row = (
    <Button
      className={styles.row}
      data-task-open={task.id}
      data-tone={tone}
      data-nested={isNested || undefined}
      data-open={isOpen || undefined}
      data-card={isOnCard || undefined}
      data-picking={isPicking || undefined}
      data-picked={(isPicking && pick.isPicked) || undefined}
      aria-current={isOpen || undefined}
      aria-pressed={isPicking ? pick.isPicked : undefined}
      aria-label={label}
      onPress={(event) => {
        if (event.metaKey || event.ctrlKey) onOpen(task.id, 'middle');
        else if (pick && (pick.isOn || event.shiftKey)) pick.press(event.shiftKey);
        else onOpen(task.id, 'side');
      }}
    >
      {pick && (
        <span className={styles.pick} aria-hidden="true">
          <span className={styles.pickBox}>{pick.isPicked && <Check />}</span>
        </span>
      )}
      <TaskFace
        project={project}
        member={member}
        task={task}
        tone={task.state === 'working' || tone === 'you' ? tone : undefined}
        className={styles.face}
      />
      <span className={styles.words}>
        <span className={styles.top}>
          <span className={styles.title} title={task.title}>
            {task.title}
          </span>
          {task.ref && <span className={styles.ref}>{task.ref}</span>}
          <span className={styles.time} title={time.title}>
            {time.text}
          </span>
        </span>
        <span className={styles.bottom}>
          <span key={line} className={styles.line} title={detail ?? line}>
            {line}
          </span>
          <span className={styles.runs} title={runsTip}>
            <span className={styles.runsText}>
              {[runs.words.model, runs.words.effort].filter(Boolean).join(' · ')}
            </span>
            {runs.speed && <Zap className={styles.speed} aria-hidden="true" />}
            {runs.speed && task.tier === FASTEST && (
              <Zap className={styles.speed} aria-hidden="true" />
            )}
          </span>
          {unread > 0 && <Clock className={styles.unread} aria-hidden="true" />}
          {isNew && <span className={styles.dot} aria-hidden="true" />}
        </span>
        {flags.length > 0 && (
          <span className={styles.flags}>
            {flags.map((flag) => {
              const Icon = FLAG_ICONS[flag.kind];
              return (
                <span
                  key={flag.kind}
                  className={styles.flag}
                  data-tone={flag.tone}
                  title={flag.detail ?? flag.text}
                >
                  <Icon className={styles.flagIcon} aria-hidden="true" />
                  <span className={styles.flagText}>{flag.text}</span>
                </span>
              );
            })}
          </span>
        )}
      </span>
    </Button>
  );
  if (action === null) return row;
  return (
    <div className={styles.withAction}>
      {row}
      <span className={styles.action}>{action}</span>
    </div>
  );
});
