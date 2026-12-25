import { useQueryClient } from '@tanstack/react-query';
import { Archive } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { AccountArchiveSummary, ApiError, ArchiveStage } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { SecureField } from '@/ui/SecureField';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { isCopyRestrictedError } from '../copyRestriction';
import styles from './AccountArchiveSheets.module.css';
import { ArchiveProgress } from './ArchiveProgress';
import { CopyRestrictedNotice } from './CopyRestrictedNotice';
import { useArchiveProgress } from './useArchiveProgress';

const INSPECT_STAGES: ArchiveStage[] = ['reading'];
const IMPORT_STAGES: ArchiveStage[] = ['extracting', 'finishing'];

/**
 * Brings an account in from another computer: pick the file, unlock it to see what it holds,
 * then import it as a new account. A copy of a company seat this person may not bring in is
 * refused once the password opens it, or at the import: the sheet says why and offers another
 * file.
 */
export function ImportAccountArchiveSheet(props: ModalProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const host = useHost();
  const cache = useQueryClient();
  const [path, setPath] = useState<string | null>(null);
  const [password, setPassword] = useState('');
  const [summary, setSummary] = useState<AccountArchiveSummary | null>(null);
  const withCodex = summary?.hasCodex === true;
  const projectLinksExcluded = withCodex
    ? 'accountTransfer.codex.projectLinksExcluded'
    : isWindows()
      ? 'accountTransfer.windows.projectLinksExcluded'
      : 'accountTransfer.projectLinksExcluded';
  const [error, setError] = useState<ApiError | null>(null);
  const checking = useArchiveProgress(INSPECT_STAGES);
  const importing = useArchiveProgress(IMPORT_STAGES);
  const failed = (failure: unknown, cancelled: boolean) => {
    const reason = toApiError(failure);
    if (reason.code === 'cancelled' && cancelled) {
      showToast({ title: t('accountTransfer.importCancelled') });
      return;
    }
    if (isCopyRestrictedError(reason)) {
      setPassword('');
      setSummary(null);
    }
    setError(reason);
  };
  const inspect = useDaemonMutation('account.archive.inspect', {
    onSuccess: (found) => {
      checking.end();
      setSummary(found);
    },
    onError: (failure) => failed(failure, checking.end()),
  });
  const restore = useDaemonMutation('account.archive.import', {
    onSuccess: async (result) => {
      importing.end();
      setPassword('');
      await cache.invalidateQueries({ queryKey: queryKeys.instances });
      await cache.invalidateQueries({ queryKey: queryKeys.proxies });
      props.onOpenChange(false);
      showToast({
        title: t('accountTransfer.imported', { name: result.name }),
        description: t(withCodex ? 'accountTransfer.codex.imported' : projectLinksExcluded),
        tone: 'success',
      });
    },
    onError: (failure) => failed(failure, importing.end()),
  });
  const pending = inspect.isPending || restore.isPending;
  const running = inspect.isPending ? checking : restore.isPending ? importing : null;
  const refused = isCopyRestrictedError(error);
  const choose = async () => {
    if (pending) return;
    try {
      const picked = await host.pickAccountArchive();
      if (picked) {
        setPath(picked);
        setSummary(null);
        setPassword('');
        setError(null);
      }
    } catch (failure) {
      setError(toApiError(failure));
    }
  };
  const submit = () => {
    if (!path || !password || pending) return;
    setError(null);
    if (summary) restore.mutate({ path, password, operation: importing.begin() });
    else inspect.mutate({ path, password, operation: checking.begin() });
  };
  return (
    <Sheet
      {...props}
      title={t('accountTransfer.importTitle')}
      isDismissable={!pending && !path}
      isClosable={!running}
      onOpenChange={(open) => {
        if (!pending) props.onOpenChange(open);
      }}
      footer={(close) =>
        refused ? (
          <>
            <Button key="close" onPress={close}>
              {t('common.close')}
            </Button>
            <Button key="another" variant="primary" autoFocus onPress={() => void choose()}>
              {t('accountTransfer.chooseAnotherFile')}
            </Button>
          </>
        ) : (
          <>
            {running ? (
              <Button isPending={running.cancelling} onPress={() => void running.cancel()}>
                {t(
                  running.cancelling
                    ? 'accountTransfer.cancelling'
                    : 'accountTransfer.cancelImport',
                )}
              </Button>
            ) : (
              <Button onPress={close}>{t('common.cancel')}</Button>
            )}
            <Button
              variant="primary"
              isDisabled={!path || !password}
              isPending={pending}
              onPress={submit}
            >
              {t(summary ? 'accountTransfer.import' : 'common.continue')}
            </Button>
          </>
        )
      }
    >
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        {!refused && <p className={styles.note}>{t('accountTransfer.importBrowserNote')}</p>}
        <SettingsGroup>
          <SettingsRow
            label={
              <span className={styles.file}>
                <Archive aria-hidden="true" className={styles.fileIcon} />
                <span className={styles.fileName} data-empty={path ? undefined : true}>
                  {path ? baseName(path) : t('accountTransfer.chooseFile')}
                </span>
              </span>
            }
          >
            <Button size="small" isDisabled={pending} onPress={() => void choose()}>
              {t(path ? 'accountTransfer.changeFile' : 'accountTransfer.chooseFileButton')}
            </Button>
          </SettingsRow>
        </SettingsGroup>
        {running?.view && path && (
          <ArchiveProgress kind="import" file={baseName(path)} progress={running.view} />
        )}
        {path && !summary && !running && !refused && (
          <SecureField
            label={t('accountTransfer.password')}
            value={password}
            onChange={(value) => {
              setPassword(value);
              setError(null);
            }}
            isDisabled={pending}
            autoFocus
          />
        )}
        {summary && !restore.isPending && (
          <SettingsGroup
            title={summary.name}
            footer={t(
              summary.schema >= 3
                ? 'accountTransfer.independentCopy'
                : 'accountTransfer.noOverwrite',
            )}
          >
            <SettingsRow label={t('accountTransfer.source')}>
              <span className={styles.value}>
                {t('accountTransfer.sourceValue', {
                  platform: summary.platform,
                  architecture: summary.architecture,
                })}
              </span>
            </SettingsRow>
            <SettingsRow label={t('accountTransfer.sizeLabel')}>
              <span className={styles.value}>
                {t('accountTransfer.size', {
                  size: format.bytes(summary.logicalBytes),
                  count: summary.fileCount,
                })}
              </span>
            </SettingsRow>
            {summary.includesLinux && (
              <SettingsRow label={t('accountTransfer.includes')}>
                <span className={styles.value}>{t('accountTransfer.linux')}</span>
              </SettingsRow>
            )}
            <SettingsRow label={t('accountTransfer.history')}>
              <span className={styles.value}>
                {t(
                  summary.conversationScope !== 'excluded'
                    ? 'accountTransfer.historyLegacy'
                    : withCodex
                      ? 'accountTransfer.codex.historyExcluded'
                      : 'accountTransfer.historyExcluded',
                )}
              </span>
            </SettingsRow>
            {withCodex && (
              <SettingsRow label="Codex">
                <span className={styles.value}>{t('accountTransfer.codex.signInAgain')}</span>
              </SettingsRow>
            )}
          </SettingsGroup>
        )}
        {summary && !pending && <p className={styles.note}>{t(projectLinksExcluded)}</p>}
        {!summary && !pending && !refused && (
          <p className={styles.note}>
            {t(
              isWindows()
                ? 'accountTransfer.windows.compatibility'
                : 'accountTransfer.compatibility',
            )}
          </p>
        )}
        {refused ? <CopyRestrictedNotice /> : error && <ErrorNotice error={error} />}
        <button type="submit" hidden />
      </form>
    </Sheet>
  );
}
