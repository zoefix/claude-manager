import type { TFunction } from 'i18next';
import { ArrowUpRight, FileCode } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { useCrewNav } from '../useCrewNav';
import type { Digest, PeerPost } from './digest';
import { KindMark } from './KindMark';
import styles from './PeerCard.module.css';
import { setPanelTab } from './panelTab';
import { SystemWords } from './SystemWords';

type Said = 'question' | 'answer' | 'warning' | 'decision';

const SAID: ReadonlySet<string> = new Set<Said>(['question', 'answer', 'warning', 'decision']);

/** 「後端在討論板提醒你」: who wrote to the member, and how. */
function labelOf(post: PeerPost, t: TFunction): string {
  if (post.kind === 'system' || post.by === 'system') return t('crew.board.peer.system');
  const kind = post.kind !== null && SAID.has(post.kind) ? (post.kind as Said) : null;
  // The person's own words on the board are said as theirs to it, not as a teammate's to them.
  if (post.by === 'you') {
    return kind ? t(`crew.board.peer.you.${kind}`) : t('crew.board.peer.you.plain');
  }
  const who = post.by === 'lead' ? t('crew.lead.name') : post.name;
  const name = spacedName(who ?? t('crew.board.who.teammate'));
  return tightenPunctuation(
    kind ? t(`crew.board.peer.${kind}`, { name }) : t('crew.board.peer.plain', { name }),
  );
}

function PeerPostCard({
  post,
  onOpen,
}: {
  post: PeerPost;
  onOpen: (thread: string | null) => void;
}) {
  const { t } = useTranslation();
  const label = labelOf(post, t);
  const isSystem = post.kind === 'system' || post.by === 'system';
  return (
    <section className={styles.card} data-kind={post.kind ?? 'plain'} aria-label={label}>
      <p className={styles.head}>
        <KindMark kind={post.kind ?? 'plain'} size="small" />
        <span className={styles.label}>{label}</span>
        <Button className={styles.open} onPress={() => onOpen(post.thread)}>
          {t(post.thread ? 'crew.board.peer.open' : 'crew.board.peer.openBoard')}
          <ArrowUpRight aria-hidden="true" />
        </Button>
      </p>
      {post.text &&
        (isSystem ? <SystemWords text={post.text} /> : <p className={styles.text}>{post.text}</p>)}
      {post.paths.length > 0 && (
        <ul className={styles.paths} aria-label={t('crew.board.peer.paths')}>
          {post.paths.map((path) => (
            <li key={path} className={styles.path} title={path}>
              <FileCode aria-hidden="true" />
              <span className={styles.pathName}>{path}</span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/**
 * A teammate's words in a member's conversation: a card that says whose they are and how they
 * came, on the member's own side, never the person's bubble. It leads to the thread, or to the
 * board when the thread is not known. Claude Manager's own words follow in small type: that the
 * answer a waiting member was woken with came, and how many more posts wait on the board.
 */
export function PeerCard({
  id,
  project,
  digest: { posts, isAnswerCame, more },
}: {
  /** The row's id in the transcript. */
  id: string;
  project: string;
  digest: Digest;
}) {
  const { t } = useTranslation();
  const go = useCrewNav();
  const open = (thread: string | null) => {
    setPanelTab(project, 'board');
    if (thread) go({ thread, tab: 'chat' });
    else go({ task: undefined, thread: undefined, tab: 'chat' });
  };
  return (
    <div className={styles.peers} data-item-id={id}>
      {posts.map((post, at) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: a message's posts never change.
        <PeerPostCard key={at} post={post} onOpen={open} />
      ))}
      {isAnswerCame && (
        <p className={styles.note}>
          <span className={styles.noteWho}>Claude Manager</span>
          {t('crew.board.peer.answerCame')}
        </p>
      )}
      {more > 0 && <p className={styles.note}>{t('crew.board.peer.more', { count: more })}</p>}
    </div>
  );
}
