import type { TFunction } from 'i18next';
import { CircleAlert, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError, inOneLine } from '@/i18n/errorText';
import { ChatButton, ChatIconButton } from '../kit/ChatButton';
import { ICON_SM } from '../kit/icons';
import { focusMessageBox } from '../kit/messageBox';
import styles from './WorktreeNote.module.css';
import { dismissLaunchError, refreshRepo } from './worktreeActions';
import { useCanStartInWorktree } from './worktreeLaunch';
import { type TabWorktrees, useTabWorktrees } from './worktreeStore';

function whyFailed(launchError: NonNullable<TabWorktrees['launchError']>, t: TFunction): string {
  if ('error' in launchError) return inOneLine(describeError(launchError.error, currentLanguage()));
  const { reason } = launchError;
  return reason
    ? t('chat.worktree.start.launchFailed', { reason })
    : t('chat.worktree.start.launchFailedUnknown');
}

/**
 * Above the message box, what about the worktree needs the person: why it was not made, until
 * read (the CLI's own words where it is the one to make it), or git that could not be read at all,
 * to ask again.
 */
export function WorktreeNote({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const canStart = useCanStartInWorktree(tabId);
  const { repo, repoState, launchError } = useTabWorktrees(tabId);

  if (launchError) {
    return (
      <div className={styles.note} data-tone="danger" role="alert">
        <CircleAlert {...ICON_SM} className={styles.icon} />
        <p className={styles.text}>{whyFailed(launchError, t)}</p>
        <ChatIconButton
          label={t('chat.worktree.start.dismissError')}
          size="small"
          isMuted
          icon={<X {...ICON_SM} />}
          onPress={() => {
            dismissLaunchError(tabId);
            focusMessageBox(tabId);
          }}
        />
      </div>
    );
  }
  if (!canStart || repo !== null || repoState !== 'failed') return null;
  return (
    <div className={styles.note}>
      <p className={styles.text}>{t('chat.worktree.start.unavailable')}</p>
      <ChatButton
        size="small"
        variant="ghost"
        onPress={() => {
          refreshRepo(tabId);
          focusMessageBox(tabId);
        }}
      >
        {t('chat.history.retry')}
      </ChatButton>
    </div>
  );
}
