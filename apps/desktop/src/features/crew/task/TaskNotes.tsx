import {
  GitFork,
  Hammer,
  Info,
  MessagesSquare,
  MoonStar,
  ScanSearch,
  ShieldAlert,
  ShieldCheck,
  ShieldOff,
} from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewOpenTasks, useCrewTask } from '@/ipc/crewQueries';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { tightenPunctuation } from '@/lib/quotes';
import { useNow } from '@/lib/useFormat';
import { QUIET_AFTER_MS } from '../model/flags';
import { oneLine } from '../model/taskWords';
import { TalkButton } from '../ui/TalkButton';
import { useWhen } from '../useWhen';
import { useWordContext } from '../useWordContext';
import { VerifyNote } from '../verify/VerifyNote';
import { skipWords } from '../verify/verifyWords';
import styles from './TaskNotes.module.css';

function Note({ icon, tone, children }: { icon: ReactNode; tone?: 'warn'; children: ReactNode }) {
  return (
    <li className={styles.note} data-tone={tone}>
      <span className={styles.icon} aria-hidden="true">
        {icon}
      </span>
      <span className={styles.words}>{children}</span>
    </li>
  );
}

/** A sentence naming another task, which opens it. */
function TaskLink({
  task,
  words,
  onOpen,
}: {
  task: string;
  words: (title: string) => string;
  onOpen: (task: string) => void;
}) {
  const { data } = useCrewTask(task);
  if (!data) return null;
  return (
    <TalkButton variant="link" size="small" className={styles.link} onPress={() => onOpen(task)}>
      {words(data.task.title)}
    </TalkButton>
  );
}

/**
 * What else to know of a task, under who does it: limits on what it may write, a long silence,
 * its place for a build, where it came from, who reviews or verifies it, and that Codex shows it
 * too.
 */
export function TaskNotes({
  project,
  task,
  onOpen,
}: {
  project: CrewProject;
  task: CrewTask;
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const { span } = useWhen();
  const context = useWordContext(project);
  const now = useNow(30_000, task.state === 'working');
  const { data: tasks = [] } = useCrewOpenTasks(project.id);
  const isOver = task.state === 'closed';

  const since = task.lastOutputAt;
  const isQuiet =
    task.state === 'working' &&
    !context.isPaused &&
    since !== undefined &&
    now - Date.parse(since) >= QUIET_AFTER_MS;
  const step = oneLine(task.lastTool?.text);
  const isCodex =
    !isOver && task.startedAt !== undefined && context.workerOf(task)?.kind === 'codex';
  const place = task.buildQueue ?? 0;
  const { forkedFrom, review } = task;
  const verification = isOver ? undefined : task.verification;
  const isSkipped = verification?.state === 'skipped';
  // A review says what it reviews already; that it is not verified in turn goes without saying,
  // as nobody's verifying does in a project with no verifier cards (as `start` says it too).
  const hasVerifiers = project.members.some((member) => !member.isLead && member.isVerifier);
  const isUnsaid = review !== undefined || (verification?.skip === 'no_verifier' && !hasVerifiers);
  const skip = isSkipped && !isUnsaid ? verification : undefined;
  const verify = isSkipped ? undefined : verification;
  const isVerifyWarn = verify?.state === 'sent_back' || verify?.state === 'with_lead';
  // The verifier's review is said with who verifies it, not again among the reviews.
  const reviews = tasks.filter((each) => each.review?.of === task.id && each.id !== verify?.review);

  const hasNotes =
    (task.isRestricted && !isOver) ||
    isQuiet ||
    place > 0 ||
    forkedFrom !== undefined ||
    review !== undefined ||
    reviews.length > 0 ||
    verify !== undefined ||
    skip !== undefined ||
    isCodex;
  if (!hasNotes) return null;

  return (
    <ul className={styles.notes}>
      {task.isRestricted && !isOver && (
        <Note icon={<ShieldAlert />} tone="warn">
          {t('crewTask.notes.restricted')}
        </Note>
      )}
      {isQuiet && since !== undefined && (
        <Note icon={<MoonStar />} tone="warn">
          {tightenPunctuation(
            step
              ? t('crewTask.notes.quietAfter', { span: span(since, now), tool: step })
              : t('crewTask.notes.quiet', { span: span(since, now) }),
          )}
        </Note>
      )}
      {place > 0 && (
        <Note icon={<Hammer />}>{t('crewTask.notes.buildQueue', { position: place })}</Note>
      )}
      {forkedFrom !== undefined && (
        <Note icon={<GitFork />}>
          <TaskLink
            task={forkedFrom}
            words={(title) => t('crewTask.notes.forkedFrom', { title })}
            onOpen={onOpen}
          />
        </Note>
      )}
      {review && (
        <Note icon={<ScanSearch />}>
          <TaskLink
            task={review.of}
            words={(title) => t('crewTask.review.of', { title })}
            onOpen={onOpen}
          />
        </Note>
      )}
      {reviews.map((each) => (
        <Note
          key={each.id}
          icon={<MessagesSquare />}
          tone={each.review?.verdict === 'fix_then_merge' ? 'warn' : undefined}
        >
          <TalkButton
            variant="link"
            size="small"
            className={styles.link}
            onPress={() => onOpen(each.id)}
          >
            {each.review?.verdict
              ? t('crewTask.review.by', {
                  verdict: t(`crewTask.review.verdict.${each.review.verdict}`),
                })
              : t('crewTask.review.underway', { title: each.title })}
          </TalkButton>
        </Note>
      ))}
      {verify && (
        <Note icon={<ShieldCheck />} tone={isVerifyWarn ? 'warn' : undefined}>
          <VerifyNote task={task} verification={verify} onOpen={onOpen} />
        </Note>
      )}
      {skip && <Note icon={<ShieldOff />}>{skipWords(skip.skip, t)}</Note>}
      {isCodex && <Note icon={<Info />}>{t('crewTask.notes.codex')}</Note>}
    </ul>
  );
}
