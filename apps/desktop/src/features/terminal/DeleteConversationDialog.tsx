import { Trash } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { rewindsOf, type SaidProvider } from '@/features/claudeChat/provider';
import { useTabWorktree } from '@/features/claudeChat/worktree/worktreeStore';
import { dismissMove } from '@/features/continueInDesktop/moveFlow';
import { moveKey } from '@/features/continueInDesktop/moves';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, InstanceView } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { showToast } from '@/ui/Toast';
import { forgetDeletedSession } from './conversationActions';
import { closeTab } from './tabActions';
import type { TerminalTab } from './terminalStore';

export interface DeleteConversationDialogProps {
  view: InstanceView;
  /** The tab holding it, if one is open. */
  tab: TerminalTab | null;
  /** It started in a worktree, which stays; known without a tab from the conversation list. */
  isInWorktree?: boolean;
  title: string;
  session: string;
  /** Whose agent it is with; left out for Claude. */
  provider?: SaidProvider;
  /** Sub-sessions open under it, which are conversations of their own. */
  subSessions: number;
  onOpenChange(isOpen: boolean): void;
}

/** Whether the tab's own `claude` still runs the conversation. */
export function isRunningHere(tab: Pick<TerminalTab, 'phase'>): boolean {
  return tab.phase === 'connecting' || tab.phase === 'starting' || tab.phase === 'ready';
}

type InUseKey =
  | 'tabs.delete.inUse.thisComputer'
  | 'tabs.delete.inUse.account'
  | 'tabs.delete.inUse.terminal'
  | 'tabs.delete.inUse.linux';

/** What the dialog says when the daemon finds the conversation open; null for other errors. */
export function inUseKey(error: ApiError): InUseKey | null {
  if (error.code !== 'conversation_in_use') return null;
  switch (error.params?.place) {
    case 'thisComputer':
      return 'tabs.delete.inUse.thisComputer';
    case 'account':
      return 'tabs.delete.inUse.account';
    case 'terminal':
      return 'tabs.delete.inUse.terminal';
    default:
      return 'tabs.delete.inUse.linux';
  }
}

/**
 * Asks before a conversation goes for good, saying what goes with it and what stays. One that
 * runs in this tab is ended first; one open anywhere else is never ended from here, except
 * elsewhere in this account's own Linux after the person agrees. One that a terminal's command
 * works in cannot be ended from here at all, only waited for. One that others were forked from
 * may only be off the list until those are gone too, which is said then.
 */
export function DeleteConversationDialog({
  view,
  tab,
  isInWorktree = false,
  title,
  session,
  provider,
  subSessions,
  onOpenChange,
}: DeleteConversationDialogProps) {
  const { t } = useTranslation();
  const client = useDaemon();
  const worktree = useTabWorktree(tab?.id ?? '');
  const [error, setError] = useState<ApiError | null>(null);
  const [isPending, setPending] = useState(false);
  const isRunning = tab !== null && isRunningHere(tab);
  const inUse = error ? inUseKey(error) : null;
  const place = inUse && error?.params?.place;
  // Elsewhere in this account's Linux it can be ended too, once the person says so.
  const mayStop = (isRunning && place !== 'terminal') || place === 'linux';
  // One that can take files back keeps them, and its to-dos, beside the record.
  const hasMoreThanRecords = rewindsOf(provider).includes('files');

  const remove = async () => {
    setPending(true);
    setError(null);
    // Waiting for its work to end, it would go to Claude Desktop once that is cut off here.
    const leave = () => dismissMove(moveKey(view.instance.id, session));
    if (mayStop) leave();
    try {
      const { isKeptForForks } = await client.call('conversations.delete', {
        instance: view.instance.id,
        session,
        stop: mayStop,
      });
      leave();
      if (tab) closeTab(tab.id);
      forgetDeletedSession(session);
      onOpenChange(false);
      showToast(
        isKeptForForks
          ? {
              title: t('tabs.delete.kept', { title }),
              description: t('tabs.delete.keptLead'),
              tone: 'neutral',
            }
          : { title: t('tabs.delete.done', { title }), tone: 'success' },
      );
    } catch (failure) {
      setError(toApiError(failure));
    } finally {
      setPending(false);
    }
  };

  return (
    <AlertDialog
      isOpen
      onOpenChange={onOpenChange}
      tone="danger"
      icon={<Trash />}
      title={t('tabs.delete.title', { title })}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button variant="destructive" isPending={isPending} onPress={() => void remove()}>
            {mayStop ? t('tabs.delete.confirmRunning') : t('tabs.delete.confirm')}
          </Button>
        </>
      )}
    >
      <p>{t(hasMoreThanRecords ? 'tabs.delete.body' : 'tabs.delete.bodyRecord')}</p>
      {isRunning && <p>{t('tabs.delete.running')}</p>}
      {subSessions > 0 && <p>{t('tabs.delete.subSessions', { count: subSessions })}</p>}
      {(worktree || isInWorktree) && <p>{t('tabs.delete.worktree')}</p>}
      {inUse && <p role="alert">{t(inUse, { name: error?.params?.name ?? '' })}</p>}
      {error && !inUse && <ErrorNotice error={error} instanceId={view.instance.id} />}
    </AlertDialog>
  );
}
