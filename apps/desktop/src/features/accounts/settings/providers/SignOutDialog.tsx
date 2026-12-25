import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { InstanceId } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';

/** Signing out of one of an account's sign-ins, in its own words. */
export interface SignOut {
  /** What it is called, in a menu and on the button that does it. */
  label: string;
  title: string;
  body: string;
  send: (client: DaemonClient) => Promise<unknown>;
}

/** Asks before anybody is signed out. */
export function SignOutDialog({
  instance,
  signOut: { label, title, body, send },
  isOpen,
  onOpenChange,
}: {
  instance: InstanceId;
  signOut: SignOut;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}) {
  const { t } = useTranslation();
  const client = useDaemon();
  const showError = useErrorToast();
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      title={title}
      actions={(close) => (
        <>
          <Button autoFocus onPress={close}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            onPress={() => {
              close();
              void send(client).catch((error: unknown) =>
                showError(error, { instanceId: instance }),
              );
            }}
          >
            {label}
          </Button>
        </>
      )}
    >
      {body}
    </AlertDialog>
  );
}
