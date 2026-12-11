import { BellRing, UserRound, UsersRound } from 'lucide-react';
import type { CSSProperties } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewGoal, CrewPost, CrewPoster, CrewProject } from '@/ipc/types';
import { leadCard } from '../chat/TalkRows';
import { MemberAvatar } from '../people/MemberAvatar';
import { recipientsOf } from './boardModel';
import { fromToWords, posterName, recipientWords } from './boardWords';
import styles from './PosterFace.module.css';

/** Faces past this many are counted. */
const FACES = 2;

/**
 * Who a poster is, as a tile: a member's card, 駕駛員's lead card, or a sign for the person, the
 * system and everyone. Decorative: the name is beside it.
 */
export function PosterFace({
  project,
  goal,
  poster,
  size = 18,
}: {
  project: CrewProject;
  goal: Pick<CrewGoal, 'lead'> | undefined;
  poster: CrewPoster | 'all';
  size?: number;
}) {
  const card =
    poster === 'all'
      ? undefined
      : poster.kind === 'task'
        ? project.members.find((member) => member.id === poster.member)
        : poster.kind === 'lead'
          ? leadCard(project, goal?.lead)
          : undefined;
  if (card) return <MemberAvatar project={project.id} member={card} size={size} />;
  const Icon = poster === 'all' ? UsersRound : poster.kind === 'system' ? BellRing : UserRound;
  return (
    <span
      className={styles.sign}
      data-who={poster === 'all' ? 'all' : poster.kind}
      style={{ '--_size': `${size}px` } as CSSProperties}
      aria-hidden="true"
    >
      <Icon />
    </span>
  );
}

/**
 * 「[後端] 後端 → [前端] 前端」: who wrote a post and whom it went to, faces and names, the rest
 * counted. A screen reader hears it as one phrase.
 */
export function FromTo({
  project,
  goal,
  post,
  size = 16,
}: {
  project: CrewProject;
  goal: Pick<CrewGoal, 'lead'> | undefined;
  post: CrewPost;
  size?: number;
}) {
  const { t } = useTranslation();
  // Two tasks of one card show one face.
  const cards = new Set<string>();
  const recipients = recipientsOf(post).filter((who) => {
    const key = who.member ?? `${who.kind}:${who.task ?? ''}`;
    if (cards.has(key)) return false;
    cards.add(key);
    return true;
  });
  const to = recipientWords(post, t);
  // Claude Manager's own notes are said by whom they reach, when they reach anyone.
  const showsFrom = post.by.kind !== 'system' || !to;
  const faces: (CrewPoster | 'all')[] = post.isToAll ? ['all'] : recipients.slice(0, FACES);
  return (
    <span className={styles.fromTo} title={fromToWords(post, t)}>
      <span className="visually-hidden">{fromToWords(post, t)}</span>
      {showsFrom && (
        <span className={styles.end} data-from="" aria-hidden="true">
          <PosterFace project={project} goal={goal} poster={post.by} size={size} />
          <span className={styles.name}>{posterName(post.by, t)}</span>
        </span>
      )}
      {to && (
        <>
          {showsFrom && (
            <span className={styles.arrow} aria-hidden="true">
              →
            </span>
          )}
          <span className={styles.end} data-to="" aria-hidden="true">
            <span className={styles.faces}>
              {faces.map((who, at) => (
                <PosterFace
                  // biome-ignore lint/suspicious/noArrayIndexKey: a post's recipients keep their order.
                  key={at}
                  project={project}
                  goal={goal}
                  poster={who}
                  size={size}
                />
              ))}
            </span>
            <span className={styles.name}>{to}</span>
          </span>
        </>
      )}
    </span>
  );
}
