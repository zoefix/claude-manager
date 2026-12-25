import { CircleArrowUp } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import { providerName } from '@/features/claudeChat/provider';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ChatInProgress } from './chatsInProgress';
import { InProgressChats, type ListedChat, useListedChats } from './InProgressChats';
import { InstallProgress } from './InstallProgress';
import { REQUIRED_WAIT_LIMIT_MS } from './updateWait';
import type { AppUpdate } from './useAppUpdate';

export interface InstallConfirmDialogProps {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** Running accounts, which stop when the app is replaced. */
  running: number;
  /** Moves of sandboxes, which the update calls off. */
  moves?: number;
  /** Conversations in the middle of a turn or of a question, which the update interrupts. */
  chats?: readonly ChatInProgress[];
  /** The server requires the version: waiting has a limit, then it installs by itself. */
  isRequired?: boolean;
  isInstalling: boolean;
  /** Windows: the steps of installing, shown while it goes. */
  update?: AppUpdate;
  onInstall: () => void;
  /** 「這一輪結束後再更新」. */
  onWait?: () => void;
}

/**
 * Installing stops every account first; this says what that costs before it happens. With
 * conversations in progress it lists them and offers to wait for their turns to end.
 */
export function InstallConfirmDialog(props: InstallConfirmDialogProps) {
  const listed = useListedChats(props.chats ?? []);
  return listed.length === 0 ? (
    <PlainConfirm {...props} />
  ) : (
    <ChatsConfirm {...props} listed={listed} />
  );
}

function PlainConfirm({
  isOpen,
  onOpenChange,
  running,
  moves = 0,
  isInstalling,
  update,
  onInstall,
}: InstallConfirmDialogProps) {
  const { t } = useTranslation();
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      icon={<CircleArrowUp />}
      title={t('appUpdate.confirmTitle')}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button variant="primary" isPending={isInstalling} onPress={onInstall}>
            {t('appUpdate.install')}
          </Button>
        </>
      )}
    >
      {(running > 0 || moves === 0) && <p>{t('appUpdate.confirmRunning', { count: running })}</p>}
      {moves > 0 && <p>{t('disks.move.callsOff', { count: moves })}</p>}
      {update && <InstallProgress update={update} />}
    </AlertDialog>
  );
}

function ChatsConfirm({
  isOpen,
  onOpenChange,
  running,
  moves = 0,
  chats = [],
  listed,
  isRequired = false,
  isInstalling,
  update,
  onInstall,
  onWait,
}: InstallConfirmDialogProps & { listed: readonly ListedChat[] }) {
  const { t } = useTranslation();
  const agents = useTerminalStore(
    useShallow(({ tabs }) => [
      ...new Set(listed.map(({ tabId }) => providerName(tabs[tabId]?.provider))),
    ]),
  );
  const isWorking = chats.some((chat) => chat.work === 'working');
  // Once offered, the choice stays: a button never leaves from under the pointer.
  const [offersWait, setOffersWait] = useState(isWorking);
  useEffect(() => {
    if (isWorking) setOffersWait(true);
  }, [isWorking]);
  const canWait = offersWait && onWait !== undefined;
  const isAsked = listed.some((chat) => chat.work === 'waiting');
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (!isInstalling) onOpenChange(open);
      }}
      icon={<CircleArrowUp />}
      title={t('appUpdate.confirmTitle')}
      actions={(close) => (
        <>
          <Button onPress={close} isDisabled={isInstalling} autoFocus={!canWait}>
            {t('appUpdate.later')}
          </Button>
          <Button
            variant={canWait ? 'secondary' : 'destructive'}
            tone={canWait ? 'danger' : 'neutral'}
            isPending={isInstalling}
            onPress={onInstall}
          >
            {t('appUpdate.updateNow')}
          </Button>
          {canWait && (
            <Button variant="primary" autoFocus isDisabled={isInstalling} onPress={onWait}>
              {t('appUpdate.waitForTurn')}
            </Button>
          )}
        </>
      )}
    >
      <p>
        {chats.length > 0
          ? t('appUpdate.confirmChats', { count: chats.length })
          : t('appUpdate.confirmChatsEnded', { count: listed.length })}
      </p>
      <InProgressChats chats={listed} />
      {isAsked && (
        <p>
          {canWait
            ? t(`appUpdate.confirmWaitingSkipped${agents.length > 1 ? 'Both' : ''}`, {
                name: agents[0],
              })
            : t('appUpdate.confirmWaitingLost')}
        </p>
      )}
      {canWait && isRequired && (
        <p>{t('appUpdate.confirmRequiredLimit', { minutes: REQUIRED_WAIT_LIMIT_MS / 60_000 })}</p>
      )}
      {running > 0 && <p>{t('appUpdate.confirmAccounts', { count: running })}</p>}
      {moves > 0 && <p>{t('disks.move.callsOff', { count: moves })}</p>}
      {update && <InstallProgress update={update} />}
    </AlertDialog>
  );
}
