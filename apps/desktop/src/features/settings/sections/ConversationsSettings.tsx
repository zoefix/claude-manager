import { TriangleAlert } from 'lucide-react';
import { startTransition, useId, useOptimistic } from 'react';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { canSyncConversations } from '@/features/claudeChat/provider';
import {
  type AccountSync,
  accountSync,
  useSyncForAccount,
  useSyncForAll,
} from '@/features/conversations/conversationSync';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useInstanceMutation, useUpdatePreferences } from '@/ipc/mutations';
import { useConversationSyncStatus, useInstances } from '@/ipc/queries';
import type { ConversationSyncProblem, ConversationSyncStatus, InstanceView } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { isWindows } from '@/lib/platform';
import { classNames } from '@/ui/classNames';
import { Disclosure } from '@/ui/Disclosure';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { StatusDot, type StatusTone } from '@/ui/StatusDot';
import { Switch } from '@/ui/Switch';
import styles from './ConversationsSettings.module.css';
import shared from './settings.module.css';

const TONE: Record<AccountSync['kind'], StatusTone> = {
  paused: 'off',
  off: 'off',
  starting: 'off',
  stopped: 'off',
  syncing: 'ok',
  failed: 'warn',
};

function useStateText(sync: AccountSync): string {
  const { t } = useTranslation();
  switch (sync.kind) {
    case 'paused':
    case 'off':
    case 'starting':
    case 'stopped':
      return t(`settings.conversations.state.${sync.kind}`);
    case 'syncing':
      return sync.projects === null
        ? t('settings.conversations.state.on')
        : t('settings.conversations.state.syncingProjects', { count: sync.projects });
    case 'failed':
      return t('settings.conversations.state.failed');
  }
}

/** Why sync failed, or what is still left over, calmly and in plain words; the raw text below. */
function SyncNote({
  id,
  problem,
  detail,
}: {
  id: string;
  problem: ConversationSyncProblem | null;
  detail: string | null;
}) {
  const { t } = useTranslation();
  const reason =
    problem === 'folderUnavailable' && isWindows()
      ? t('settings.conversations.problem.windows.folderUnavailable')
      : t(`settings.conversations.problem.${problem ?? 'notMounted'}`);
  return (
    <div className={styles.note}>
      <p id={id} className={classNames(shared.warning, styles.reason)}>
        <TriangleAlert aria-hidden="true" />
        <span className={styles.prose}>{reason}</span>
      </p>
      {detail && (
        <Disclosure title={t('common.details')} level={3} className={styles.details}>
          <p className={classNames(styles.detail, 'mono', 'selectable')}>{detail}</p>
        </Disclosure>
      )}
    </div>
  );
}

function AccountRow({
  view,
  sync,
  isOn,
  isLocked,
  onChange,
}: {
  view: InstanceView;
  sync: AccountSync;
  /** The account's own switch, which keeps its place while sync is off for everyone. */
  isOn: boolean;
  isLocked: boolean;
  onChange: (isOn: boolean) => Promise<unknown>;
}) {
  const { t } = useTranslation();
  const stateId = useId();
  const noteId = useId();
  const text = useStateText(sync);
  // The switch moves at once; a refused change goes back once saving ends.
  const [isShownOn, showOn] = useOptimistic(isOn);
  const change = (next: boolean) =>
    startTransition(async () => {
      showOn(next);
      await onChange(next).catch(() => undefined);
    });
  const note =
    sync.kind === 'failed' || (sync.kind === 'syncing' && sync.problem)
      ? { problem: sync.problem, detail: sync.detail }
      : null;
  const label = (
    <div className={classNames(shared.accountLabel, note && styles.raised)}>
      <AccountAvatar instance={view.instance} size="medium" />
      <div className={styles.account}>
        <span className={shared.accountName}>{view.instance.name}</span>
        <span id={stateId} className={styles.state} data-state={sync.kind}>
          <StatusDot tone={TONE[sync.kind]} size="small" />
          {text}
        </span>
        <Collapse isOpen={note !== null}>{note && <SyncNote id={noteId} {...note} />}</Collapse>
      </div>
    </div>
  );
  return (
    <SettingsRow label={label} className={note ? styles.rowWithNote : undefined}>
      <Switch
        aria-label={t('settings.conversations.syncAccount', { name: view.instance.name })}
        aria-describedby={note ? `${stateId} ${noteId}` : stateId}
        isSelected={isShownOn}
        isDisabled={isLocked}
        onChange={change}
      />
    </SettingsRow>
  );
}

/**
 * One copy of the conversations in shared folders for every account and this computer
 * (`docs/conversation-sync.md`): a switch for everyone, then one per account with how its sync
 * is doing.
 */
export function ConversationsSettings() {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const { data: instances } = useInstances();
  const { data: statuses } = useConversationSyncStatus(true);
  const isOnForAll = useSyncForAll();
  const isOnForAccount = useSyncForAccount();
  const updatePreferences = useUpdatePreferences({ onError: (error) => showError(error) });
  const updateInstance = useInstanceMutation('instance.update', {
    onError: (error) => showError(error),
  });
  const [isShownOnForAll, showOnForAll] = useOptimistic(isOnForAll);
  const changeForAll = (conversationSync: boolean) =>
    startTransition(async () => {
      showOnForAll(conversationSync);
      await updatePreferences.mutateAsync({ conversationSync }).catch(() => undefined);
    });
  const windows = isWindows();
  const accounts = (instances ?? []).filter((view) => canSyncConversations(view.instance));
  const byAccount = new Map<string, ConversationSyncStatus>(
    (statuses ?? []).map((status) => [status.instance, status]),
  );
  const scope = (
    <span className={styles.prose}>
      {t(windows ? 'settings.conversations.windows.scope' : 'settings.conversations.scope')}
    </span>
  );

  return (
    <div className={shared.stack}>
      <SettingsGroup footer={instances && accounts.length === 0 ? scope : undefined}>
        <SettingsRow
          label={t('settings.conversations.sync')}
          description={
            <span className={styles.prose}>
              {t(
                windows
                  ? 'settings.conversations.windows.syncLead'
                  : 'settings.conversations.syncLead',
              )}
            </span>
          }
        >
          <Switch
            aria-label={t('settings.conversations.sync')}
            isSelected={isShownOnForAll ?? false}
            isDisabled={isOnForAll === undefined}
            onChange={changeForAll}
          />
        </SettingsRow>
      </SettingsGroup>
      {accounts.length > 0 && (
        <SettingsGroup title={t('settings.conversations.accounts')} footer={scope}>
          {accounts.map((view) => {
            const isOn = isOnForAccount(view);
            return (
              <AccountRow
                key={view.instance.id}
                view={view}
                sync={accountSync(
                  isOnForAll ?? true,
                  isOn,
                  view.status.state.kind,
                  byAccount.get(view.instance.id),
                )}
                isOn={isOn}
                isLocked={isOnForAll === false}
                onChange={(syncHostSessions) =>
                  updateInstance.mutateAsync({ id: view.instance.id, patch: { syncHostSessions } })
                }
              />
            );
          })}
        </SettingsGroup>
      )}
    </div>
  );
}
