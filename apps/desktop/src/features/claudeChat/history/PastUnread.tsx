import { History, RotateCw, SquareTerminal } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { useChatStore } from '../chatStore';
import { usePastBlock } from '../stopped/usePastBlock';
import { isSettled } from '../viewer/chatViewer';
import { showEarlier } from '../viewer/daemonWatch';
import styles from './PastUnread.module.css';
import type { AwaitedProblem } from './useAwaitedPast';
import { useRetry } from './useRetry';

const WORDS = {
  waiting: { title: 'chat.history.past.waiting', detail: 'chat.history.past.waitingDetail' },
  unread: { title: 'chat.history.past.unread', detail: 'chat.history.past.unreadDetail' },
  nothing: { title: 'chat.history.past.nothing', detail: 'chat.history.past.nothingDetail' },
  asleep: { title: 'chat.history.past.asleep', detail: 'chat.history.past.asleepDetail' },
  gone: { title: 'chat.history.past.gone', detail: 'chat.history.past.missingDetail' },
} as const satisfies Record<AwaitedProblem, { title: string; detail: string }>;

/** Where there is no terminal to read it in. */
const HERE_ALONE = {
  waiting: WORDS.waiting.detail,
  unread: 'codex.chat.past.unreadDetail',
  nothing: 'codex.chat.past.nothingDetail',
  asleep: WORDS.asleep.detail,
  gone: WORDS.gone.detail,
} as const satisfies Record<AwaitedProblem, string>;

/**
 * In place of a conversation whose past did not come: what keeps it away, and the ways on. It
 * stays while the past is asked for again by itself, and gives way once some of it comes. Where
 * asking again would change nothing, the bar under it has the way on.
 */
export function PastUnread({
  tabId,
  problem,
  onShowTerminal,
}: {
  tabId: string;
  problem: AwaitedProblem;
  /** Left out where the conversation has no terminal. */
  onShowTerminal?: (() => void) | undefined;
}) {
  const { t } = useTranslation();
  const isLoading = useChatStore((state) => state.chats[tabId]?.isLoadingHistory === true);
  const { isPending, retry } = useRetry(isLoading, () => showEarlier(tabId));
  const { title, detail } = WORDS[problem];
  const canRetry = !isSettled(problem);
  const isPutAway = usePastBlock(tabId) === 'archived' && problem === 'gone';
  const words = onShowTerminal ? detail : HERE_ALONE[problem];
  return (
    <div className={styles.state}>
      <EmptyState
        headingLevel={3}
        icon={<History />}
        title={<span role="status">{t(title)}</span>}
        description={t(isPutAway ? 'chat.history.past.archivedDetail' : words)}
        actions={
          (canRetry || onShowTerminal) && (
            <>
              {canRetry && (
                <Button variant="primary" icon={<RotateCw />} isPending={isPending} onPress={retry}>
                  {t('chat.history.past.retry')}
                </Button>
              )}
              {onShowTerminal && (
                <Button icon={<SquareTerminal />} onPress={onShowTerminal}>
                  {t('chat.history.past.terminal')}
                </Button>
              )}
            </>
          )
        }
      />
    </div>
  );
}
