import {
  Ellipsis,
  FolderPlus,
  Play,
  RotateCw,
  Settings2,
  Square,
  SquareTerminal,
  Trash,
} from 'lucide-react';
import { type ReactNode, useRef } from 'react';
import {
  Button as AriaButton,
  type ButtonProps as AriaButtonProps,
  MenuTrigger,
  Toolbar,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { SHORTCUTS } from '@/app/shortcuts';
import { accountSetup } from '@/features/accounts/accountSetup';
import {
  isActive,
  isBusy,
  isHeld,
  isOutOfReach,
  networkCutBy,
} from '@/features/accounts/accountStatus';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { CommandLabels } from '@/features/accounts/CommandLabels';
import { CopyCommandItems } from '@/features/accounts/CopyCommandItems';
import { CrewSeatsBadge } from '@/features/accounts/crewSeats/CrewSeatsBadge';
import { MonitoredBadge } from '@/features/accounts/MonitoredBadge';
import type { useAccountActions } from '@/features/accounts/useAccountActions';
import { useAccountStatus } from '@/features/accounts/useAccountStatus';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { providerName } from '@/features/claudeChat/provider';
import { PluginToolbarButtons } from '@/features/plugins/frame/PluginToolbarButtons';
import type { InstanceView } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { Menu, MenuItem, MenuSeparator } from '@/ui/Menu';
import { Spinner } from '@/ui/Spinner';
import { StatusDot } from '@/ui/StatusDot';
import { Tooltip } from '@/ui/Tooltip';
import { MeterCapsule } from './meters/MeterCapsule';
import { useMeterDensity } from './meters/useMeterDensity';
import { NewTabLabel } from './NewTabLabel';
import { ProxyCapsule } from './ProxyCapsule';
import { useAutoProxyCheck } from './useAutoProxyCheck';
import { useOfferedProviders } from './useOfferedProviders';
import type { useOpenTab } from './useOpenTab';
import styles from './WorkspaceToolbar.module.css';

export interface WorkspaceToolbarProps {
  view: InstanceView;
  actions: ReturnType<typeof useAccountActions>;
  tabs: ReturnType<typeof useOpenTab>;
}

interface ActionButtonProps extends Omit<AriaButtonProps, 'children' | 'className'> {
  label: string;
  shortcut: string;
  icon: ReactNode;
}

/** A capsule item: icon and label, only the icon once the toolbar runs out of room. */
function ActionButton({ label, shortcut, icon, ...props }: ActionButtonProps) {
  return (
    <Tooltip content={label} shortcut={shortcut}>
      <AriaButton {...props} aria-label={label} className={styles.item}>
        {({ isPending }) => (
          <>
            {isPending ? <Spinner size="small" /> : icon}
            <span className={styles.label}>{label}</span>
          </>
        )}
      </AriaButton>
    </Tooltip>
  );
}

/**
 * The page header of an account, on the window buttons' line: who it is and what it is
 * doing, then its proxy and its actions as two glass capsules.
 */
export function WorkspaceToolbar({ view, actions, tabs }: WorkspaceToolbarProps) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const status = useAccountStatus(view);
  const { current, defaultFolder } = tabs;
  const offered = useOfferedProviders(view, tabs.usual);
  const { instance } = view;
  const { state } = view.status;
  useAutoProxyCheck(instance.proxyId, state.kind === 'running');
  const header = useRef<HTMLElement>(null);
  const density = useMeterDensity(header, state.kind === 'running');
  const active = isActive(state);
  const busy = isBusy(state);
  const outOfReach = isOutOfReach(view.status);

  // Running as usual says nothing here: the sidebar's dot already does, and the meters take the
  // room. Anything else (starting, stopped, failing, cut off) says what's going on.
  const isUsual =
    state.kind === 'running' && !accountSetup(instance, view.status) && !networkCutBy(view.status);
  const detail = status.detail;
  const isDiskOutOfUse = status.diskMissing !== undefined || state.kind === 'moving';

  return (
    <header ref={header} className={styles.toolbar} data-tauri-drag-region>
      <div className={styles.identity} data-tauri-drag-region data-header-identity>
        <AccountAvatar instance={instance} className={styles.avatar} />
        <div className={styles.titles} data-tauri-drag-region data-header-titles>
          <h1 className={styles.name} tabIndex={-1} data-page-title>
            {instance.name}
          </h1>
          <CommandLabels view={view} />
          <MonitoredBadge status={view.status} />
          <p className={styles.status} data-tauri-drag-region>
            {!isUsual && (
              <>
                <StatusDot tone={status.tone} className={styles.dot} />
                <span className={styles.state} data-tone={status.tone}>
                  {status.label}
                </span>
                {detail.length > 0 && (
                  <span className={styles.detail} title={detail.join(' · ')}>
                    {detail.join(' · ')}
                  </span>
                )}
              </>
            )}
            <CrewSeatsBadge
              account={instance.id}
              className={classNames(styles.seats, isDiskOutOfUse && styles.brief)}
            />
          </p>
        </div>
      </div>
      <div className={styles.trailing} data-header-trailing>
        {state.kind === 'running' && (
          <MeterCapsule view={view} density={density} className={styles.meters} />
        )}
        <ProxyCapsule view={view} />
        <PluginToolbarButtons />
        <Toolbar aria-label={t('workspace.actions')} className={styles.actions}>
          {active ? (
            <ActionButton
              label={t('common.stop')}
              shortcut={SHORTCUTS.stop.display}
              icon={<Square className={styles.stop} />}
              isPending={state.kind === 'stopping'}
              isDisabled={busy}
              onPress={actions.stop}
            />
          ) : (
            <ActionButton
              label={t('common.start')}
              shortcut={SHORTCUTS.start.display}
              icon={<Play className={styles.play} />}
              isDisabled={busy || !actions.canStart}
              onPress={actions.start}
            />
          )}
          <MenuTrigger>
            <Tooltip content={t('workspace.moreActions')}>
              <AriaButton aria-label={t('workspace.moreActions')} className={styles.more}>
                <Ellipsis aria-hidden="true" />
              </AriaButton>
            </Tooltip>
            <Menu aria-label={t('workspace.moreActions')} placement="bottom end">
              <MenuItem
                id="restart"
                icon={<RotateCw />}
                isDisabled={state.kind !== 'running' || !actions.canStart}
                onAction={actions.restart}
              >
                {t('common.restart')}
              </MenuItem>
              <MenuSeparator />
              {offered.map((provider) => (
                <MenuItem
                  key={provider}
                  id={provider}
                  textValue={t('codex.chat.newTab', { name: providerName(provider) })}
                  icon={<ProviderIcon provider={provider} />}
                  shortcut={provider === tabs.usual ? SHORTCUTS.claudeTab.display : undefined}
                  isDisabled={outOfReach}
                  onAction={() => tabs.openDefault('claude', provider)}
                >
                  <NewTabLabel
                    tabs={tabs}
                    folder={current.kind === 'project' ? current.path : null}
                  >
                    {t('codex.chat.newTab', { name: providerName(provider) })}
                  </NewTabLabel>
                </MenuItem>
              ))}
              <MenuItem
                id="shell"
                textValue={t('tabs.newShellTab')}
                icon={<SquareTerminal />}
                shortcut={SHORTCUTS.shellTab.display}
                isDisabled={outOfReach}
                onAction={() => tabs.openDefault('shell')}
              >
                <NewTabLabel
                  tabs={tabs}
                  folder={current.kind === 'none' ? (defaultFolder ?? undefined) : undefined}
                >
                  {t('tabs.newShellTab')}
                </NewTabLabel>
              </MenuItem>
              <MenuItem
                id="share"
                icon={<FolderPlus />}
                shortcut={SHORTCUTS.shareFolder.display}
                onAction={() => dialogs.open({ kind: 'shareFolder', instanceIds: [instance.id] })}
              >
                {t('workspace.shareFolder')}
              </MenuItem>
              <CopyCommandItems view={view} onCopy={actions.copyCommand} />
              <MenuSeparator />
              <MenuItem id="settings" icon={<Settings2 />} onAction={actions.openSettings}>
                {t('account.settings')}
              </MenuItem>
              <MenuItem
                id="delete"
                icon={<Trash />}
                isDestructive
                isDisabled={isHeld(state)}
                onAction={actions.delete}
              >
                {t('account.delete')}
              </MenuItem>
            </Menu>
          </MenuTrigger>
        </Toolbar>
      </div>
    </header>
  );
}
