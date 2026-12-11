import { Check, CheckCheck, Clock, Undo2 } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewGoal, CrewPost, CrewProject, CrewTask } from '@/ipc/types';
import { useWhen } from '../useWhen';
import { posterKey, subjectOf } from './boardModel';
import { posterName } from './boardWords';
import { KindBadge } from './KindMark';
import { PathChips } from './PathChips';
import styles from './PostCard.module.css';
import { PosterFace } from './PosterFace';
import { SystemWords } from './SystemWords';

const STAGE_ICONS = {
  pending: Clock,
  delivered: Check,
  read: CheckCheck,
  later: Clock,
  withdrawn: Undo2,
} as const;

/** Whom it went to and how far it got to each: 「前端 已讀」. */
function Recipients({ post }: { post: CrewPost }) {
  const { t } = useTranslation();
  if (post.isToAll) {
    return <p className={styles.to}>{t('crew.board.post.toAll')}</p>;
  }
  const seen = new Set<string>();
  const reached = (post.to ?? []).filter(({ who }) => {
    const key = posterKey(who);
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
  if (reached.length === 0) return null;
  return (
    <ul className={styles.to} aria-label={t('crew.board.post.to')}>
      {reached.map(({ who, stage }) => {
        // How far a post got to 駕駛員 or the person is not followed: never 「待送」 for them.
        const isFollowed = stage !== 'pending' || who.kind === 'task';
        const Icon = STAGE_ICONS[stage];
        return (
          <li
            key={posterKey(who)}
            className={styles.reached}
            data-stage={isFollowed ? stage : undefined}
          >
            {isFollowed && <Icon aria-hidden="true" />}
            <span>
              {posterName(who, t)}
              {isFollowed && <span className={styles.stage}>{t(`crew.board.stage.${stage}`)}</span>}
            </span>
          </li>
        );
      })}
    </ul>
  );
}

/**
 * One post of a thread as a card: who wrote it, its kind, the task it came from, its words as
 * they were written (data, never the person's), the paths it names and how far it got. One a
 * member without the board's tool wrote in its last message says it was read from that text.
 */
export function PostCard({
  post,
  project,
  goal,
  taskOf,
  onOpenTask,
}: {
  post: CrewPost;
  project: CrewProject;
  goal: Pick<CrewGoal, 'lead' | 'folder'> | undefined;
  taskOf: (id: string) => CrewTask | undefined;
  onOpenTask: (task: string) => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const who = posterName(post.by, t);
  const from = post.by.kind === 'task' && post.by.task ? taskOf(post.by.task) : undefined;
  const subject = subjectOf(post);
  const fromText = post.isFromText === true;
  return (
    <article
      className={styles.post}
      data-kind={post.kind}
      data-by={post.by.kind}
      aria-label={[
        who,
        t(`crew.board.kinds.${post.kind}`),
        fromText ? t('crew.board.post.fromText') : null,
        when.clock(post.at),
      ]
        .filter(Boolean)
        .join(t('common.listSeparator'))}
    >
      <header className={styles.head}>
        <PosterFace project={project} goal={goal} poster={post.by} size={22} />
        <span className={styles.who}>{who}</span>
        <KindBadge kind={post.kind} label={t(`crew.board.kinds.${post.kind}`)} />
        {from && (
          <Button
            className={styles.task}
            aria-label={t('crew.call.open', { title: from.title })}
            onPress={() => onOpenTask(from.id)}
          >
            {from.title}
          </Button>
        )}
        {fromText && (
          <span className={styles.fromText} title={t('crew.board.post.fromTextTip')}>
            {t('crew.board.post.fromText')}
          </span>
        )}
        <time className={styles.time} dateTime={post.at}>
          {when.clock(post.at)}
        </time>
      </header>
      {post.by.kind === 'system' ? (
        <SystemWords text={post.text} />
      ) : (
        <p className={styles.text}>{post.text}</p>
      )}
      <PathChips
        project={project}
        goal={goal}
        task={subject ? taskOf(subject) : undefined}
        paths={post.paths ?? []}
      />
      <Recipients post={post} />
    </article>
  );
}
