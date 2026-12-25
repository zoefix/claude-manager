import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { hasCodex } from '@/features/codexAccount/codexModel';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { actionsFor } from '@/features/errors/errorActions';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { useInstanceById } from '@/ipc/queries';
import type { ApiError, ArchiveStage, InstanceId } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { SecureField } from '@/ui/SecureField';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { isCopyRestrictedError, isExportRestricted } from '../copyRestriction';
import styles from './AccountArchiveSheets.module.css';
import { ArchiveProgress } from './ArchiveProgress';
import { archiveFileName } from './archiveFileName';
import { CopyRestrictedNotice } from './CopyRestrictedNotice';
import { FrontPasswordsNote } from './FrontPasswordsNote';
import { useArchiveProgress } from './useArchiveProgress';

const MIN_PASSWORD = 12;
/** Until the daemon names the stages this account needs. */
const EXPORT_STAGES: ArchiveStage[] = ['preparing', 'writing', 'verifying'];
/** Every stage an export can name (the daemon's `export_stages`, after preparing). */
const EVERY_EXPORT_STAGE: ArchiveStage[] = [
  'preparing',
  'linuxCopy',
  'linuxCheck',
  'scanning',
  'writing',
  'verifying',
];

interface Props extends ModalProps {
  instanceId: InstanceId;
}

interface Destination {
  path: string;
  replaces: boolean;
}

/**
 * What is seen to somewhere else first: errors on the sandbox's disk, which only starting the
 * account can repair, and a Codex sign-in where no copy can leave it out.
 */
function isSeenToElsewhere(error: ApiError | null): error is ApiError {
  if (error?.code === 'account_archive_unsupported') {
    return error.params?.reason === 'linux_disk_damaged';
  }
  return error?.code === 'codex_sign_in_in_keyring';
}

/**
 * Packs one stopped account into a password-protected file for another computer. A company seat
 * this person may not copy, known before or found while packing, and what is seen to somewhere
 * else first end in the reason and a way to close, never in a retry that would fail the same way.
 * Worktrees of Codex that would stay behind are asked about, before anything is packed.
 */
export function CreateAccountArchiveSheet({ instanceId, ...props }: Props) {
  const { t } = useTranslation();
  const host = useHost();
  const view = useInstanceById(instanceId);
  const [password, setPassword] = useState('');
  const [again, setAgain] = useState('');
  const [submitted, setSubmitted] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const [destination, setDestination] = useState<Destination | null>(null);
  const [error, setError] = useState<ApiError | null>(null);
  const progress = useArchiveProgress(EXPORT_STAGES);
  const create = useDaemonMutation('account.archive.create', {
    onSuccess: ({ path }) => {
      progress.end();
      setPassword('');
      setAgain('');
      props.onOpenChange(false);
      showToast({ title: t('accountTransfer.saved', { file: baseName(path) }), tone: 'success' });
    },
    onError: (failure) => {
      const cancelled = progress.end();
      const reason = toApiError(failure);
      if (reason.code === 'cancelled' && cancelled) {
        showToast({ title: t('accountTransfer.exportCancelled') });
        return;
      }
      if (isCopyRestrictedError(reason) || isSeenToElsewhere(reason)) {
        setPassword('');
        setAgain('');
      }
      setError(reason);
    },
  });
  const tooShort = [...password].length < MIN_PASSWORD;
  const tooLong = new TextEncoder().encode(password).length > 1024;
  const running = create.isPending;
  const pending = running || choosing;
  const restricted =
    !running &&
    ((view !== undefined && isExportRestricted(view.status)) || isCopyRestrictedError(error));
  const isStuck = !running && !restricted && isSeenToElsewhere(error);
  const isAsking = !running && !restricted && error?.code === 'codex_worktrees_left_out';
  const withCodex = view !== undefined && hasCodex(view);
  const start = (chosen: Destination, withoutCodexWorktrees = false) => {
    setError(null);
    setDestination(chosen);
    create.mutate({
      instanceId,
      path: chosen.path,
      password,
      overwrite: chosen.replaces,
      // Chrome's data is on the sandbox's disk; there is no other browser profile to leave out.
      withoutBrowser: false,
      withoutCodexWorktrees,
      operation: progress.begin(),
    });
  };
  const save = async () => {
    if (pending) return;
    setSubmitted(true);
    setError(null);
    if (tooShort || tooLong || password !== again) return;
    setChoosing(true);
    try {
      const chosen = await host.chooseAccountArchiveDestination(
        archiveFileName(view?.instance.name ?? ''),
      );
      if (chosen) start(chosen);
    } catch (failure) {
      setError(toApiError(failure));
    } finally {
      setChoosing(false);
    }
  };
  return (
    <Sheet
      {...props}
      title={
        view
          ? t('accountTransfer.exportSheetTitle', { name: view.instance.name })
          : t('accountTransfer.exportTitle')
      }
      size="small"
      isDismissable={!pending && (password.length === 0 || restricted)}
      isClosable={!running}
      onOpenChange={(open) => {
        if (!pending) props.onOpenChange(open);
      }}
      footer={(close) =>
        running ? (
          <Button isPending={progress.cancelling} onPress={() => void progress.cancel()}>
            {t(progress.cancelling ? 'accountTransfer.cancelling' : 'accountTransfer.cancelExport')}
          </Button>
        ) : restricted || isStuck ? (
          <Button
            key="close"
            // Where the notice has what helps, that is the one to press.
            variant={isStuck && actionsFor(error.code).length > 0 ? 'secondary' : 'primary'}
            autoFocus
            isDisabled={choosing}
            onPress={close}
          >
            {t('common.close')}
          </Button>
        ) : isAsking && destination ? (
          <>
            <Button key="keep" autoFocus onPress={close}>
              {t('common.cancel')}
            </Button>
            <Button key="anyway" variant="primary" onPress={() => start(destination, true)}>
              {t('accountTransfer.codex.exportAnyway')}
            </Button>
          </>
        ) : (
          <>
            <Button isDisabled={pending} onPress={close}>
              {t('common.cancel')}
            </Button>
            <Button variant="primary" isPending={pending} onPress={() => void save()}>
              {t('accountTransfer.export')}
            </Button>
          </>
        )
      }
    >
      {running && progress.view && destination ? (
        <ArchiveProgress
          kind="export"
          file={baseName(destination.path)}
          progress={progress.view}
          room={EVERY_EXPORT_STAGE.length}
        />
      ) : restricted ? (
        <CopyRestrictedNotice />
      ) : isStuck ? (
        <ErrorNotice error={error} instanceId={instanceId} />
      ) : isAsking ? (
        <div role="alert">
          <InlineError tone="warn" {...describeError(error, currentLanguage())} />
        </div>
      ) : (
        <form
          className={styles.form}
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <div className={styles.fields}>
            <SecureField
              autoFocus
              label={t('accountTransfer.password')}
              value={password}
              onChange={setPassword}
              isDisabled={pending}
              description={t('accountTransfer.passwordHint', { min: MIN_PASSWORD })}
              errorMessage={
                submitted && (tooShort || tooLong)
                  ? t(
                      tooShort
                        ? 'accountTransfer.passwordTooShort'
                        : 'accountTransfer.passwordTooLong',
                      { min: MIN_PASSWORD },
                    )
                  : undefined
              }
            />
            <SecureField
              label={t('accountTransfer.confirmPassword')}
              value={again}
              onChange={setAgain}
              isDisabled={pending}
              errorMessage={
                submitted && password !== again ? t('accountTransfer.passwordMismatch') : undefined
              }
            />
          </div>
          <dl className={styles.facts}>
            <dt>{t('accountTransfer.includes')}</dt>
            <dd>{t('accountTransfer.includesList')}</dd>
            <dt>{t('accountTransfer.excludes')}</dt>
            <dd>
              {t(
                withCodex
                  ? 'accountTransfer.codex.excludesList'
                  : isWindows()
                    ? 'accountTransfer.windows.excludesList'
                    : 'accountTransfer.excludesList',
              )}
            </dd>
            {withCodex && (
              <>
                <dt>Codex</dt>
                <dd>{t('accountTransfer.codex.goes')}</dd>
              </>
            )}
          </dl>
          <FrontPasswordsNote proxyId={view?.instance.proxyId} />
          <p className={styles.note}>{t('accountTransfer.sourcePreserved')}</p>
          <p className={styles.note}>{t('accountTransfer.browserNote')}</p>
          <p className={styles.note}>
            {t(
              isWindows()
                ? 'accountTransfer.windows.compatibility'
                : 'accountTransfer.compatibility',
            )}
          </p>
          {error && <ErrorNotice error={error} />}
          <button type="submit" hidden />
        </form>
      )}
    </Sheet>
  );
}
