import { MessagesSquare } from 'lucide-react';
import { memo } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewGoal, CrewProject, CrewTask, CrewThread } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { useWhen } from '../useWhen';
import { openerOf, pathsOf, shownState, subjectOf } from './boardModel';
import { fromToWords, stateWords } from './boardWords';
import { KindMark } from './KindMark';
import { PathChips } from './PathChips';
import { FromTo } from './PosterFace';
import { StatePill } from './StatePill';
import { useSystemPost } from './SystemWords';
import styles from './ThreadRow.module.css';

/** Paths a row names before it counts the rest. */
const ROW_PATHS = 2;

/**
 * One thread: its kind, who asked or warned whom, its first words over two lines, the paths it
 * names, how it stands and when it last moved. Pressed it opens at the side; its paths open the
 * files.
 */
export const ThreadRow = memo(function ThreadRow({
  thread,
  project,
  goal,
  taskOf,
  now,
  isOpen,
  onOpen,
}: {
  thread: CrewThread;
  project: CrewProject;
  goal: Pick<CrewGoal, 'lead' | 'folder'> | undefined;
  taskOf: (id: string) => CrewTask | undefined;
  now: number;
  /** It shows at the side. */
  isOpen: boolean;
  onOpen: (thread: string) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const when = useWhen();
  const opener = openerOf(thread);
  const system = useSystemPost(opener?.by.kind === 'system' ? opener.text : '');
  if (!opener) return null;
  const words = system.sentences[0] ?? opener.text;
  const state = shownState(thread);
  const replies = thread.posts.length - 1;
  const paths = pathsOf(thread);
  const subject = subjectOf(opener);
  const kind = t(`crew.board.kinds.${thread.kind}`);
  const label = [
    kind,
    fromToWords(opener, t),
    state ? stateWords(state, t) : null,
    replies > 0 ? t('crew.board.replies', { count: replies }) : null,
    when.clock(thread.updatedAt),
    words,
  ]
    .filter(Boolean)
    .join(t('common.listSeparator'));
  return (
    <div
      className={styles.row}
      data-kind={thread.kind}
      data-state={thread.state}
      data-for-you={state === 'you' || undefined}
      data-open={isOpen || undefined}
    >
      <Button
        className={styles.open}
        data-thread-open={thread.id}
        aria-current={isOpen || undefined}
        aria-label={label}
        onPress={() => onOpen(thread.id)}
      >
        <KindMark kind={thread.kind} className={styles.mark} />
        <span className={styles.words} aria-hidden="true">
          <span className={styles.top}>
            <FromTo project={project} goal={goal} post={opener} />
            <span className={styles.time} title={when.clock(thread.updatedAt)}>
              {when.short(thread.updatedAt, now)}
            </span>
          </span>
          <span className={styles.text}>{words}</span>
        </span>
      </Button>
      {(state || paths.length > 0 || replies > 0) && (
        <span className={styles.foot}>
          {state && <StatePill state={state} label={stateWords(state, t)} />}
          <PathChips
            project={project}
            goal={goal}
            task={subject ? taskOf(subject) : undefined}
            paths={paths}
            limit={ROW_PATHS}
          />
          {replies > 0 && (
            <span className={styles.replies} aria-hidden="true">
              <MessagesSquare />
              {format.number(replies)}
            </span>
          )}
        </span>
      )}
    </div>
  );
});
