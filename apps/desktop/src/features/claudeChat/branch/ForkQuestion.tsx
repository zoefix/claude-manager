import { useTranslation } from 'react-i18next';
import { isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import { ConfirmDialog } from '../kit/ConfirmDialog';
import { forksWhileBusy } from '../provider';
import { tabProvider } from '../tabProvider';

/** Whether a copy of all of the tab's conversation takes a turn along that still runs. */
export function takesTurnAlong(tabId: string): boolean {
  return isBusy(useChatStore.getState().chats[tabId]) && forksWhileBusy(tabProvider(tabId));
}

/** Asked before one does: the copy has the turn as far as it has come, and stops there. */
export function ForkQuestion({
  isOpen,
  onOpenChange,
  onConfirm,
}: {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  onConfirm: () => void;
}) {
  const { t } = useTranslation();
  return (
    <ConfirmDialog
      isOpen={isOpen}
      title={t('chat.branch.forkRunningTitle')}
      body={t('chat.branch.forkRunningBody')}
      confirmLabel={t('chat.branch.forkRunningConfirm')}
      onOpenChange={onOpenChange}
      onConfirm={onConfirm}
    />
  );
}
