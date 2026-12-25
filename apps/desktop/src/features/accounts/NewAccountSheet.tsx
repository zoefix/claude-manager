import { useNavigate } from '@tanstack/react-router';
import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { AccountFormFields } from './AccountFormFields';
import { commandWords } from './accountCommands';
import { useAccountDraft } from './useAccountDraft';
import { useAddProxy } from './useAddProxy';

/** ⌘N: name the account, pick its color and proxy; everything else has good defaults. */
export function NewAccountSheet(props: ModalProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const navigate = useNavigate();
  const state = useAccountDraft(props.isOpen, (view, note) => {
    props.onOpenChange(false);
    showToast({
      title: t('accountForm.created', {
        name: view.instance.name,
        ...commandWords(view, format.list),
      }),
      description: note ?? undefined,
      tone: 'success',
    });
    void navigate({ to: '/accounts/$slot', params: { slot: view.instance.slot } });
  });
  // The draft survives adding a proxy, which then becomes the account's choice.
  const addProxy = useAddProxy(state.testedFor, (proxyId) => state.update({ proxyId }));

  return (
    <Sheet
      {...props}
      title={t('accountForm.sheetTitle')}
      isDismissable={state.draft.name.length === 0}
      footer={(close) => (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            isPending={state.isSubmitting}
            isDisabled={!state.canSubmit}
            onPress={state.submit}
          >
            {t('accountForm.create')}
          </Button>
        </>
      )}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          state.submit();
        }}
      >
        <AccountFormFields state={state} onAddProxy={addProxy.open} />
        <button type="submit" hidden />
      </form>
      {addProxy.editor}
    </Sheet>
  );
}
