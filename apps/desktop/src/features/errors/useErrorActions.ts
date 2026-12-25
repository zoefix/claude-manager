import { useNavigate } from '@tanstack/react-router';
import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { commandOf, isActive } from '@/features/accounts/accountStatus';
import { describeAccountError, isProxyHidden } from '@/features/accounts/hiddenProxy';
import { useStartAccount } from '@/features/accounts/startChoice/useStartAccount';
import { proxyToFix } from '@/features/proxies/proxyToFix';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { currentLanguage } from '@/i18n';
import { isProxyNotStored } from '@/i18n/errorText';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useFolders, useInstances, useProxies } from '@/ipc/queries';
import type { ApiError, InstanceId, InstanceView } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { showToast } from '@/ui/Toast';
import { actionsForError, type ErrorActionId } from './errorActions';

/** Windows reasons the log explains better than any button could. */
const RUNTIME_REASONS = new Set(['runtime_verification_failed', 'runtime_failed', 'unknown']);

export interface ErrorContext {
  /** The account the error is about, when the caller knows it. */
  instanceId?: InstanceId;
  /** Repeats what failed; enables the 「重試」 button. */
  retry?: () => void;
  /** `retry` is on its way: the button that runs it says so. */
  isRetrying?: boolean;
  /**
   * The error belongs to a conversation or shell: starting again only boots the sandbox, as
   * the tab itself would, rather than asking which side to use. With `retry` it is the tab that
   * does so, and goes on once the account is up.
   */
  sandboxOnly?: boolean;
}

export interface ErrorAction {
  id: ErrorActionId;
  label: string;
  onPress: () => void;
  /** It runs the caller's `retry`, which needs no button beside this one. */
  isRetry?: boolean;
}

/** The account an error is about: the caller's, or the first one its parameters name. */
export function errorInstance(
  instances: readonly InstanceView[] | undefined,
  error: ApiError,
  context: ErrorContext = {},
): InstanceView | undefined {
  const params = error.params ?? {};
  // `accounts` lists every account concerned (`claude1, claude3`); the first one will do.
  const account = params.account ?? params.accounts?.split(',')[0]?.trim();
  return (
    instances?.find((view) => view.instance.id === context.instanceId) ??
    instances?.find((view) => view.instance.name === account || commandOf(view) === account)
  );
}

/** Returns a function that turns an error into the buttons that fix it. */
export function useErrorActionResolver() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const dialogs = useDialogs();
  const client = useDaemon();
  const host = useHost();
  const { data: instances } = useInstances();
  const { data: proxies } = useProxies();
  const { data: folders } = useFolders();
  const starter = useStartAccount();

  return useCallback(
    function resolve(error: ApiError, context: ErrorContext = {}): ErrorAction[] {
      const params = error.params ?? {};
      const instance = errorInstance(instances, error, context);
      const instanceId = instance?.instance.id;
      // The company manages the account's proxy: nothing here can check, edit, set or replace it.
      const isHidden = isProxyHidden(instance);
      const proxy = isHidden
        ? undefined
        : (proxyToFix(error, proxies) ??
          proxies?.find((candidate) => candidate.id === instance?.instance.proxyId));
      const folder = folders?.find((candidate) => candidate.path === params.path);
      // Whose settings file is mended in a terminal. No file is wrong where a server is named.
      const settingsOf =
        error.code === 'codex_settings_broken' && params.server ? undefined : instance;
      // A fix that fails in turn shows what went wrong, with its own best fix.
      const report = (failure: unknown) => {
        const apiError = toApiError(failure);
        const text = describeAccountError(apiError, instance, currentLanguage());
        const [fix] = resolve(apiError, { instanceId });
        showToast({
          title: text.title,
          description: text.hint,
          tone: 'error',
          action: fix ? { label: fix.label, onAction: fix.onPress } : undefined,
        });
      };
      const isUp = instance !== undefined && isActive(instance.status.state);
      // A tab's own `retry` starts the account too, and then goes on.
      const goOn = (context.sandboxOnly && context.retry) || null;
      // Starting again is the person's own start: the side they pick, or the remembered one;
      // from a tab, only the sandbox the tab runs in.
      const startAgain = instance
        ? () =>
            context.sandboxOnly ? starter.boot(instance, report) : starter.start(instance, report)
        : null;
      const restartAccount = instanceId
        ? () =>
            void client
              .call('instance.restart', { instance: instanceId, wait: false })
              .catch(report)
        : null;
      const openCodexSettings = instanceId
        ? () =>
            dialogs.open({
              kind: 'accountSettings',
              instanceId,
              section: 'general',
              field: 'codex',
            })
        : null;
      const handlers: Record<ErrorActionId, (() => void) | null> = {
        retry: context.retry ?? null,
        startAgain: goOn ?? startAgain,
        tryAgain: goOn ?? startAgain,
        // Restarting one that is up is more than a retry: all that runs in it ends.
        restartAccount: (isUp ? null : goOn) ?? restartAccount,
        showLogs: () => dialogs.open({ kind: 'logs' }),
        checkProxy: isHidden ? null : () => void navigate({ to: '/proxies' }),
        editProxy: proxy
          ? () =>
              dialogs.open({
                kind: 'proxyEditor',
                proxyId: proxy.id,
                isNotStored: isProxyNotStored(error),
              })
          : null,
        chooseProxy:
          instanceId && !isHidden
            ? () => dialogs.open({ kind: 'accountSettings', instanceId, section: 'connection' })
            : null,
        chooseClaudeVersion: instanceId
          ? () =>
              dialogs.open({
                kind: 'accountSettings',
                instanceId,
                section: 'general',
                field: 'claudeVersion',
              })
          : null,
        chooseTimezone: instanceId
          ? () =>
              dialogs.open({
                kind: 'accountSettings',
                instanceId,
                section: 'linux',
                field: 'timezone',
              })
          : null,
        showCodexSetup: openCodexSettings,
        openCodexSettings,
        // What could not open goes on by itself once it is done.
        signInToCodex: instanceId
          ? () => dialogs.open({ kind: 'codexSignIn', instanceId, onDone: context.retry })
          : null,
        openShell: settingsOf
          ? () => {
              const { id, slot } = settingsOf.instance;
              void client
                .call('folder.workspace', { instance: id })
                .then(({ path }) => {
                  openTerminalTab(slot, 'shell', path);
                  void navigate({ to: '/accounts/$slot', params: { slot } });
                })
                .catch(report);
            }
          : null,
        openComponents: () =>
          void navigate({ to: '/settings/$section', params: { section: 'components' } }),
        shareFolder: () =>
          dialogs.open({
            kind: 'shareFolder',
            path: params.suggestion ?? params.path,
            instanceIds: instanceId ? [instanceId] : undefined,
          }),
        reshareFolder: folder
          ? () => void client.call('folder.refresh', { id: folder.id }).catch(report)
          : null,
        openFolders: () => void navigate({ to: '/folders' }),
        // The folder's own permissions are fixed in Finder, not in the privacy settings.
        openPrivacySettings:
          params.reason === 'no_permission'
            ? null
            : () => void host.openSystemSettings('filesAndFolders'),
        openStorageSettings: () => void host.openSystemSettings('storage'),
        openCommandsSettings: () =>
          void navigate({ to: '/settings/$section', params: { section: 'commands' } }),
        openDeveloperSettings: () =>
          void navigate({ to: '/settings/$section', params: { section: 'developer' } }),
        // The button itself is the consent the daemon asks for before editing a shell file.
        addToPath: () => void client.call('shortcuts.install', { addToPath: true }).catch(report),
        stopAllAndRetry: context.retry
          ? () => {
              const retry = context.retry;
              void client
                .call('instance.stopAll', { force: false })
                .then(() => retry?.())
                .catch(report);
            }
          : null,
        revealSaved: params.saved
          ? () => void host.revealInFinder(params.saved ?? '').catch(report)
          : null,
        moveToApplications: params.applications
          ? () => dialogs.open({ kind: 'moveToApplications' })
          : null,
        revealApp: params.path
          ? () => void host.revealInFinder(params.path ?? '').catch(report)
          : null,
        enableHypervisor:
          isWindows() && params.reason === 'feature_off'
            ? () => dialogs.open({ kind: 'hypervisor', step: 'enable' })
            : null,
        restartWindows:
          isWindows() && params.reason === 'restart_pending'
            ? () => dialogs.open({ kind: 'hypervisor', step: 'restart' })
            : null,
        showRuntimeLogs:
          isWindows() && RUNTIME_REASONS.has(params.reason ?? '')
            ? () => dialogs.open({ kind: 'logs' })
            : null,
      };

      return actionsForError(error).flatMap((id) => {
        const onPress = handlers[id];
        if (!onPress) return [];
        const isRetry = onPress === context.retry;
        // Started meanwhile some other way, the account is not started again.
        const name = isRetry && isUp ? 'retry' : id;
        return [{ id, label: t(`errorAction.${name}`), onPress, isRetry }];
      });
    },
    [t, navigate, dialogs, client, host, instances, proxies, folders, starter],
  );
}

export function useErrorActions(error: ApiError | null, context: ErrorContext = {}): ErrorAction[] {
  const resolve = useErrorActionResolver();
  return error ? resolve(error, context) : [];
}
