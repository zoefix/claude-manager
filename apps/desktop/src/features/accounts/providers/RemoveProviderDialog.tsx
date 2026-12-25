import { Trash } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { providerName } from '@/features/claudeChat/provider';
import { isComingUp } from '@/features/codexAccount/codexModel';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { currentLanguage } from '@/i18n';
import { toApiError } from '@/ipc/errors';
import { useInstanceMutation } from '@/ipc/mutations';
import type { ApiError, InstanceView, Provider } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { InlineError } from '@/ui/InlineError';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { endsReports, refusalText, removalErrorText } from './providerRemoval';

/** The person went on with something else meanwhile. */
const LATE = { leavesBoxFree: true, waitsForSomebody: true };
/** Long enough to read what stood in the way. */
const LASTING = { timeout: 15_000 };

/**
 * Takes Claude or Codex out of an account that has both, which is started for that where it is
 * not. What it wrote there stays, and is there again once it is added back, unless the person
 * wants that gone as well. It goes on with the window closed; a toast then says how it ended.
 */
export function RemoveProviderDialog({
  view,
  provider: of,
  onGone,
  ...props
}: ModalProps & {
  view: InstanceView;
  provider: Provider;
  /** Hears when it has left the screen, whose button may be gone by then. */
  onGone: () => void;
}) {
  const { t } = useTranslation();
  const { id, name } = view.instance;
  const provider = providerName(of);
  const [deletesRecords, setDeletesRecords] = useState(false);
  const isShown = useRef(false);
  const remove = useInstanceMutation('instance.removeProvider', {
    onSuccess: () => {
      if (isShown.current) props.onOpenChange(false);
      else {
        const title = t('providers.remove.done', { name, provider });
        showToast({ ...LATE, title, tone: 'success' });
      }
    },
    onError: (reason) => {
      if (isShown.current) return;
      const error = toApiError(reason);
      showToast(
        {
          ...LATE,
          title: t('providers.remove.failed', { name, provider }),
          description: removalErrorText(t, error, view, of),
          tone: refusalText(t, error, of) ? 'warn' : 'error',
        },
        LASTING,
      );
    },
  });
  const { reset, isPending } = remove;
  const isUnderWay = useRef(isPending);
  isUnderWay.current = isPending;
  useEffect(() => {
    isShown.current = props.isOpen;
    // Opened again over one that is under way, it shows that one.
    if (props.isOpen && !isUnderWay.current) {
      setDeletesRecords(false);
      reset();
    }
    return () => {
      isShown.current = false;
    };
  }, [props.isOpen, reset]);
  // As it was when asked: the account comes up on the way.
  const startsFirst = useRef(false);
  if (props.isOpen && !isPending) startsFirst.current = !isComingUp(view);
  return (
    <AlertDialog
      {...props}
      tone={deletesRecords ? 'danger' : 'neutral'}
      icon={<Trash />}
      title={t('providers.remove.title', { name, provider })}
      actions={(close) => (
        <>
          <Button autoFocus onPress={close}>
            {t(isPending ? 'common.close' : 'common.cancel')}
          </Button>
          <Button
            variant={deletesRecords ? 'destructive' : 'primary'}
            isPending={isPending}
            onPress={() => remove.mutate({ instance: id, provider: of, deletesRecords })}
          >
            {t(deletesRecords ? 'providers.remove.confirmDelete' : 'providers.remove.confirm')}
          </Button>
        </>
      )}
    >
      <p>
        {deletesRecords ? (
          <Trans i18nKey={`providers.remove.gone.${of}`} components={{ code: <code /> }} />
        ) : (
          t(`providers.remove.stays.${of}`)
        )}
      </p>
      {endsReports(view, of) && <p>{t('providers.remove.reported')}</p>}
      <Checkbox isSelected={deletesRecords} onChange={setDeletesRecords} isDisabled={isPending}>
        {t('providers.remove.alsoDelete', { provider })}
      </Checkbox>
      {startsFirst.current ? (
        <div role="status">
          <p>{t('providers.remove.startsFirst')}</p>
          <Collapse isOpen={isPending}>
            <p>{t('providers.remove.mayClose')}</p>
          </Collapse>
        </div>
      ) : (
        <p>{t('providers.remove.endsOpen', { provider })}</p>
      )}
      {remove.error && <Refused error={toApiError(remove.error)} view={view} of={of} />}
      <Leaving onGone={onGone} />
    </AlertDialog>
  );
}

function Refused({ error, view, of }: { error: ApiError; view: InstanceView; of: Provider }) {
  const { t } = useTranslation();
  const refused = refusalText(t, error, of);
  if (refused) {
    return (
      <div role="alert">
        <InlineError tone="warn" {...refused} />
      </div>
    );
  }
  return (
    <div role="alert">
      {isComingUp(view) ? (
        <ErrorNotice error={error} instanceId={view.instance.id} />
      ) : (
        // The account did not start: the dialog's own button tries that again, and goes on.
        <InlineError
          {...describeAccountError(error, view, currentLanguage())}
          details={{ code: error.code, message: error.message }}
        />
      )}
    </div>
  );
}

/** Mounted with what the dialog shows, which goes only once it has faded out. */
function Leaving({ onGone }: { onGone: () => void }) {
  const heard = useRef(onGone);
  heard.current = onGone;
  useEffect(() => () => heard.current(), []);
  return null;
}
