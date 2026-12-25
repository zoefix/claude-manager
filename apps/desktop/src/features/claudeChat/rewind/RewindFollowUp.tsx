import { RotateCcw } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { showToast } from '@/ui/Toast';
import type { Draft } from '../branch/branchActions';
import { useChatStore } from '../chatStore';
import { ChatButton } from '../kit/ChatButton';
import { ConfirmDialog } from '../kit/ConfirmDialog';
import { ICON } from '../kit/icons';
import styles from './RewindFollowUp.module.css';
import { promptExcerpt } from './RewindMenu';
import { useRunningTasks } from './RewindQuestion';
import { cancelRewind, finishRewind } from './rewindActions';

/**
 * After files were restored in the terminal: the conversation can follow them back to the same
 * prompt. Stands above the box until answered, until a new turn starts, or until the tab closes.
 */
export function RewindFollowUp({
  tabId,
  readDraft,
  onClosed,
}: {
  tabId: string;
  readDraft: () => Draft | null;
  /** Where the keyboard goes when it is put away. */
  onClosed: () => void;
}) {
  const { t } = useTranslation();
  const text = useId();
  const point = useChatStore((state) => state.chats[tabId]?.pendingRewind ?? null);
  const runningTasks = useRunningTasks(tabId);
  const [isWorking, setIsWorking] = useState(false);
  const [confirmsTasks, setConfirmsTasks] = useState(false);
  if (!point) return null;

  const finish = async () => {
    setIsWorking(true);
    try {
      if ((await finishRewind(tabId, readDraft())) === 'failed') {
        showToast({
          title: t('chat.branch.failed'),
          description: t('chat.branch.failedLead'),
          tone: 'warn',
        });
      }
    } finally {
      setIsWorking(false);
    }
  };

  return (
    <section className={styles.card} aria-labelledby={text} data-working={isWorking || undefined}>
      <div className={styles.lead}>
        <RotateCcw {...ICON} className={styles.icon} />
        <p id={text} className={styles.text} role="status">
          {t('chat.rewind.followUp', { prompt: promptExcerpt(point.text) })}
        </p>
      </div>
      <div className={styles.actions}>
        <ChatButton
          variant="ghost"
          isDisabled={isWorking}
          onPress={() => {
            cancelRewind(tabId);
            onClosed();
          }}
        >
          {t('chat.rewind.followUpCancel')}
        </ChatButton>
        <ChatButton
          variant="primary"
          isDisabled={isWorking}
          onPress={() => (runningTasks > 0 ? setConfirmsTasks(true) : void finish())}
        >
          {t('chat.rewind.followUpConfirm')}
        </ChatButton>
      </div>
      <ConfirmDialog
        isOpen={confirmsTasks}
        title={t('chat.branch.rewindTitle')}
        body={t('chat.branch.rewindBody', { count: runningTasks })}
        confirmLabel={t('chat.branch.rewindConfirm')}
        isDanger
        onOpenChange={setConfirmsTasks}
        onConfirm={() => void finish()}
      />
    </section>
  );
}
