import { GitBranch } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { isThisComputer } from '@/features/workspace/thisComputer';
import { useFolders } from '@/ipc/queries';
import { Spinner } from '@/ui/Spinner';
import { useChatStore } from '../chatStore';
import { ICON_SM } from '../kit/icons';
import styles from '../PromptFooter.module.css';
import { WorktreeChip } from './WorktreeChip';
import { WorktreeToggle } from './WorktreeToggle';
import { useCanStartInWorktree, useIsStartingWorktree } from './worktreeLaunch';
import { shortName } from './worktreeModel';
import { useTabWorktree } from './worktreeStore';

/**
 * The worktree's place in the row under the message box: whether a new conversation gets one,
 * that one is being made, or the one the session is in.
 */
export function WorktreeControl({
  tabId,
  isOpen,
  onOpenChange,
}: {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}) {
  const { t } = useTranslation();
  const canStart = useCanStartInWorktree(tabId);
  const isStarting = useIsStartingWorktree(tabId);
  const isInWorktree = useChatStore((state) => state.chats[tabId]?.worktree != null);
  const launched = useTabWorktree(tabId);
  const cwd = useTerminalStore((state) => state.tabs[tabId]?.cwd);
  const { data: folders } = useFolders();

  // "This computer" is no project: there is nothing to make a worktree of.
  if (cwd !== undefined && isThisComputer(cwd, folders) && !isInWorktree) return null;
  if (canStart) return <WorktreeToggle tabId={tabId} isOpen={isOpen} onOpenChange={onOpenChange} />;
  if (isStarting) {
    const creating = t('chat.worktree.row.creating');
    return (
      <span className={styles.starting} role="status" title={creating}>
        <Spinner size="small" />
        <span className={styles.startingLabel}>{creating}</span>
      </span>
    );
  }
  // The chip stays mounted out of a worktree too: it closes its own panel when Claude leaves.
  const chip = <WorktreeChip tabId={tabId} isOpen={isOpen} onOpenChange={onOpenChange} />;
  if (isInWorktree || !launched) return chip;
  // Launched in a worktree the session has yet to report: its name, until there is more to tell.
  const label = t('chat.worktree.start.inWorktree', { name: launched.name });
  return (
    <>
      {chip}
      <span className={styles.launched} title={label}>
        <GitBranch {...ICON_SM} className={styles.glyph} />
        <span aria-hidden="true" className={styles.launchedName}>
          {shortName(launched.name)}
        </span>
        <span className="visually-hidden">{label}</span>
      </span>
    </>
  );
}
