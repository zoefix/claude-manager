import { History } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commandOf } from '@/features/accounts/accountStatus';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useSetMcpEnabled } from '@/ipc/mutations';
import type { InstanceView, McpServer } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { Disclosure } from '@/ui/Disclosure';
import { InlineError } from '@/ui/InlineError';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Switch } from '@/ui/Switch';
import styles from './McpServerSheet.module.css';
import { isEnabledFor } from './mcpServer';
import { ServerIcon } from './ServerIcon';
import { useServerView } from './useServerView';

export interface McpServerSheetProps extends ModalProps {
  server: McpServer;
  accounts: InstanceView[];
  onRemove: (server: McpServer) => void;
}

/**
 * Everything about one server, and which accounts may use it. Switches apply at once; the
 * daemon's refusal puts a switch back and says why.
 */
export function McpServerSheet({ server, accounts, onRemove, ...props }: McpServerSheetProps) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const setEnabled = useSetMcpEnabled({ onError: (error) => showError(error) });
  const view = useServerView(server, accounts);
  const { transport, vm } = view;
  const isCommand = transport.kind === 'stdio';
  const isLongSource = Boolean(vm || view.project);

  return (
    <Sheet
      {...props}
      title={view.name}
      description={view.route}
      leading={
        <span className={styles.icon} aria-hidden="true">
          <ServerIcon server={server} />
        </span>
      }
      footer={(close) => (
        <>
          {view.isRemovable && (
            <Button
              variant="plain"
              tone="danger"
              className={styles.remove}
              isDisabled={!view.ownerRunning}
              onPress={() => onRemove(server)}
            >
              {t('mcp.removeMenu')}
            </Button>
          )}
          <Button variant="primary" onPress={close}>
            {t('common.done')}
          </Button>
        </>
      )}
    >
      <div className={styles.body}>
        {view.isStale && (
          <div className={styles.stale}>
            <span className={styles.staleIcon} aria-hidden="true">
              <History />
            </span>
            <div className={styles.staleText}>
              <p className={styles.staleTitle}>{t('mcp.vm.stale.title')}</p>
              <p>{view.staleHint}</p>
            </div>
          </div>
        )}
        {view.hasProblem && (
          <div className={styles.problem}>
            <InlineError tone="warn" title={t('mcp.problem.title')} hint={view.problemHint} />
            <Disclosure title={t('common.details')} level={3}>
              <p className={`${styles.reason} selectable`} lang="en">
                {server.problem}
              </p>
            </Disclosure>
          </div>
        )}

        <SettingsGroup>
          <SettingsRow
            label={t('mcp.details.source')}
            description={view.project ? t('mcp.projectHint') : undefined}
            // A path or an account's setting is long: the value gets the row's full width, so it
            // never squeezes the label into a column of single characters.
            layout={isLongSource ? 'stacked' : 'inline'}
          >
            <span className={isLongSource ? styles.valueStacked : styles.value}>
              {view.source}
              {view.project && <span className={styles.path}>{tildePath(view.project)}</span>}
            </span>
          </SettingsRow>
          <SettingsRow
            label={t(`mcp.details.${transport.kind}`)}
            description={vm ? t('mcp.vm.settingsHint') : undefined}
            layout="stacked"
          >
            <code className={`${styles.target} selectable`}>{transport.target}</code>
          </SettingsRow>
          {transport.secretNames.length > 0 && (
            <SettingsRow
              label={t(isCommand ? 'mcp.details.env' : 'mcp.details.headers')}
              description={server.route === 'direct' ? t('mcp.directHint') : undefined}
              // Any number of names wraps under the label instead of pushing it aside.
              layout="stacked"
            >
              <span className={styles.names}>
                {transport.secretNames.map((name) => (
                  <Chip key={name} variant="command">
                    {name}
                  </Chip>
                ))}
              </span>
            </SettingsRow>
          )}
        </SettingsGroup>

        <SettingsGroup
          title={t(vm ? 'mcp.vm.access' : 'mcp.access')}
          description={view.terminalHint}
          footer={
            !view.ownerRunning
              ? t('mcp.vm.offline')
              : vm
                ? t('mcp.vm.applyHint')
                : (view.security ?? undefined)
          }
        >
          {view.candidates.map((account) => (
            <SettingsRow
              key={account.instance.id}
              label={
                <span className={styles.account}>
                  <AccountAvatar instance={account.instance} />
                  <span className={styles.accountName}>{account.instance.name}</span>
                  <span className={styles.command}>{commandOf(account)}</span>
                </span>
              }
            >
              <Switch
                aria-label={t('mcp.accessToggle', { name: account.instance.name })}
                isSelected={isEnabledFor(server, account.instance.id)}
                isDisabled={!view.ownerRunning}
                onChange={(enabled) =>
                  setEnabled.mutate({ server: server.id, instance: account.instance.id, enabled })
                }
              />
            </SettingsRow>
          ))}
        </SettingsGroup>
      </div>
    </Sheet>
  );
}
