import { MonitorDown, Pause, Play } from 'lucide-react';
import { type ReactNode, useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import styles from './ChatOnlyEnd.module.css';
import { type TabEndProps, tabEndOf } from './tabEnd';

/**
 * In place of a chat tab that is over, with nothing of its conversation here yet and no terminal
 * whose last screen could stand there: why it ended, and the way on. `note` is what else there is
 * to say of it.
 */
export function ChatOnlyEnd({
  tab,
  chatEnded = null,
  recovery = null,
  failure = null,
  isChecking = false,
  note,
  onReopen,
  onClose,
}: TabEndProps & { note?: ReactNode }) {
  const { t } = useTranslation();
  const root = useRef<HTMLDivElement>(null);
  const { message, isPlain, isTakenOver } = tabEndOf(t, { tab, chatEnded, recovery, failure });
  const isSaidAlone = isPlain || isTakenOver;
  // What had the keyboard went away with the conversation: the next Tab goes on from here.
  useEffect(() => {
    if (document.activeElement === document.body) root.current?.focus({ preventScroll: true });
  }, []);
  return (
    <div ref={root} tabIndex={-1} className={styles.state}>
      <EmptyState
        icon={isTakenOver ? <MonitorDown /> : <Pause />}
        title={<span role="status">{isSaidAlone ? message : t('chat.stopped.title')}</span>}
        description={isSaidAlone ? undefined : message}
        actions={
          <>
            <Button
              variant="primary"
              icon={isTakenOver ? <MonitorDown /> : <Play />}
              isPending={isChecking}
              onPress={onReopen}
            >
              {t(isTakenOver ? 'terminal.held.takeBack' : 'terminal.held.continue')}
            </Button>
            <Button variant="plain" onPress={onClose}>
              {t('terminal.closeTab')}
            </Button>
          </>
        }
        footnote={note}
      />
    </div>
  );
}
