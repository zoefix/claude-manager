import { useNavigate, useRouterState } from '@tanstack/react-router';
import { Trash } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { hasCodex } from '@/features/codexAccount/codexModel';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { directlyBehind } from '@/features/proxies/proxyRoute';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { useInstanceById, useInstances, useProxies, useProxy } from '@/ipc/queries';
import type { ApiError, InstanceId } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import type { ModalProps } from '@/ui/Sheet';
import { TextField } from '@/ui/TextField';
import { showToast } from '@/ui/Toast';
import { commandOf } from './accountStatus';
import styles from './DeleteAccountDialog.module.css';
import { DeleteLater } from './disk/DeleteLater';

export interface DeleteAccountDialogProps extends ModalProps {
  instanceId: InstanceId;
}

/**
 * Deleting removes the account's Linux for good, so the person types the
 * account's command to confirm; focus starts on 「取消」. Folders on the Mac are never touched.
 */
export function DeleteAccountDialog({ instanceId, ...props }: DeleteAccountDialogProps) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const view = useInstanceById(instanceId);
  const { data: instances } = useInstances();
  const { data: proxies } = useProxies();
  const proxy = useProxy(view?.instance.proxyId);
  const [typed, setTyped] = useState('');
  const [deleteProxy, setDeleteProxy] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);
  const remove = useDaemonMutation('instance.delete', {
    onError: (failure) => setError(toApiError(failure)),
  });

  // Keep the last known account while the dialog animates out after deletion.
  const [snapshot] = useState(view);
  const shown = view ?? snapshot;
  if (!shown) return null;
  const name = shown.instance.name;
  const command = commandOf(shown);
  const proxyShared = instances?.some(
    (other) =>
      other.instance.id !== instanceId && other.instance.proxyId === shown.instance.proxyId,
  );
  const proxyIsFront = proxy && directlyBehind(proxy.id, proxies ?? []).length > 0;
  const offerProxy = proxy && !proxyShared && !proxyIsFront;
  const matches = typed === command;

  const confirm = () => {
    setError(null);
    remove.mutate(
      { id: instanceId, confirm: typed, deleteProxy: Boolean(offerProxy && deleteProxy) },
      {
        onSuccess: () => {
          props.onOpenChange(false);
          showToast({ title: t('deleteAccount.deleted', { name }), tone: 'success' });
          if (pathname === `/accounts/${shown.instance.slot}`) void navigate({ to: '/accounts' });
        },
      },
    );
  };

  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<Trash />}
      title={t('deleteAccount.title', { name })}
      actions={(close) => (
        <>
          <Button onPress={close} isDisabled={remove.isPending} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isDisabled={!matches}
            isPending={remove.isPending}
            onPress={confirm}
          >
            {t('deleteAccount.confirm')}
          </Button>
        </>
      )}
    >
      <p>{t(isWindows() ? 'deleteAccount.windows.body' : 'deleteAccount.body', { name })}</p>
      {hasCodex(shown) && <p>{t('deleteAccount.codexConversations')}</p>}
      <DeleteLater view={shown} />
      {offerProxy && (
        <Checkbox isSelected={deleteProxy} onChange={setDeleteProxy}>
          {t('deleteAccount.alsoDeleteProxy', { proxy: proxy.name })}
        </Checkbox>
      )}
      <form
        className={styles.confirm}
        onSubmit={(event) => {
          event.preventDefault();
          if (matches) confirm();
        }}
      >
        <TextField
          label={t('deleteAccount.confirmLabel', { command })}
          value={typed}
          onChange={setTyped}
          isMono
          autoComplete="off"
          autoCorrect="off"
          spellCheck="false"
          aria-describedby={undefined}
        />
      </form>
      {error && <ErrorNotice error={error} instanceId={instanceId} />}
    </AlertDialog>
  );
}
