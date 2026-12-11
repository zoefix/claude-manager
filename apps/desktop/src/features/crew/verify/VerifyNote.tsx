import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewBoard } from '@/ipc/crewBoardQueries';
import type { CrewTask, CrewThread } from '@/ipc/types';
import { setPanelTab } from '../board/panelTab';
import { TalkButton } from '../ui/TalkButton';
import { useCrewNav } from '../useCrewNav';
import type { Verification } from './fields';
import styles from './VerifyNote.module.css';
import { verifierWords, verifyStateWords } from './verifyWords';

/** The board thread of a task's reviews: the rounds between its author and its reviewer. */
export function reviewThreadOf(
  threads: readonly CrewThread[] | undefined,
  task: string,
): string | undefined {
  return threads?.find((thread) =>
    thread.posts.some((post) => post.fact?.kind === 'review' && post.fact.task === task),
  )?.id;
}

/**
 * Who verifies a task and how far it went, under who does it: the verifier's task, and the thread
 * of its comments and the author's fixes on the board, a press away.
 */
export function VerifyNote({
  task,
  verification,
  onOpen,
}: {
  task: CrewTask;
  verification: Verification;
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const go = useCrewNav();
  const hasReview = verification.review !== undefined;
  // Reviews are said on the board by Claude Manager: its posts alone, older pages read on until
  // the thread turns up.
  const board = useCrewBoard(task.goal, { kind: 'system' }, hasReview);
  const thread = hasReview
    ? reviewThreadOf(
        board.data?.pages.flatMap((page) => page.threads),
        task.id,
      )
    : undefined;
  const { hasNextPage, isFetchingNextPage, fetchNextPage } = board;
  useEffect(() => {
    if (hasReview && thread === undefined && hasNextPage && !isFetchingNextPage) {
      void fetchNextPage();
    }
  }, [hasReview, thread, hasNextPage, isFetchingNextPage, fetchNextPage]);
  const state = verifyStateWords(verification, t);
  const { review } = verification;
  return (
    <span className={styles.note}>
      <span title={state?.detail}>
        {verifierWords(verification, t)}
        {state && (
          <>
            <span className={styles.dot} aria-hidden="true">
              {' · '}
            </span>
            <span className={styles.state} data-tone={state.tone}>
              {state.short}
            </span>
          </>
        )}
      </span>
      {review && (
        <TalkButton
          variant="link"
          size="small"
          className={styles.link}
          onPress={() => onOpen(review)}
        >
          {t('crew.verify.openReview')}
        </TalkButton>
      )}
      {thread && (
        <TalkButton
          variant="link"
          size="small"
          className={styles.link}
          onPress={() => {
            setPanelTab(task.project, 'board');
            go({ thread, tab: 'chat' });
          }}
        >
          {t('crew.verify.openThread')}
        </TalkButton>
      )}
    </span>
  );
}
