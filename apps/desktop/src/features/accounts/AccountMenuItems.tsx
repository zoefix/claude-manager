import { Globe, Play, RotateCw, Settings2, Square, Trash } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS } from '@/app/shortcuts';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { offersDesktopApp, providerName, providersOf } from '@/features/claudeChat/provider';
import type { InstanceView } from '@/ipc/types';
import { MenuItem, MenuSeparator } from '@/ui/Menu';
import { isActive, isBusy, isHeld, isOutOfReach } from './accountStatus';
import { CopyCommandItems } from './CopyCommandItems';
import { DesktopAppIcon } from './desktop/desktopIcon';
import { desktopIsDisabled } from './desktop/desktopText';
import type { useAccountActions } from './useAccountActions';

export interface AccountMenuItemsProps {
  view: InstanceView;
  actions: ReturnType<typeof useAccountActions>;
  /** Shortcuts apply to the current account only, so hide them elsewhere. */
  showShortcuts?: boolean;
}

/**
 * Account actions shared by the row, workspace and sidebar menus: a new conversation with each
 * agent the account has, and 桌面版 where one of them has it.
 */
export function AccountMenuItems({ view, actions, showShortcuts }: AccountMenuItemsProps) {
  const { t } = useTranslation();
  const { state } = view.status;
  const active = isActive(state);
  const busy = isBusy(state);
  const outOfReach = isOutOfReach(view.status);
  return (
    <>
      <MenuItem
        id="start"
        icon={<Play />}
        shortcut={showShortcuts ? SHORTCUTS.start.display : undefined}
        isDisabled={active || busy || !actions.canStart}
        onAction={actions.start}
      >
        {t('common.start')}
      </MenuItem>
      <MenuItem
        id="stop"
        icon={<Square />}
        shortcut={showShortcuts ? SHORTCUTS.stop.display : undefined}
        isDisabled={!active || busy}
        onAction={actions.stop}
      >
        {t('common.stop')}
      </MenuItem>
      <MenuItem
        id="restart"
        icon={<RotateCw />}
        isDisabled={state.kind !== 'running' || !actions.canStart}
        onAction={actions.restart}
      >
        {t('common.restart')}
      </MenuItem>
      <MenuSeparator />
      <MenuItem
        id="openBrowser"
        icon={<Globe />}
        isDisabled={outOfReach || actions.browser.busy}
        onAction={actions.browser.open}
      >
        {t('browser.guest.open')}
      </MenuItem>
      {offersDesktopApp(view.instance) && (
        <MenuItem
          id="openDesktop"
          icon={<DesktopAppIcon />}
          detail={view.status.monitored ? t('desktopApp.monitoredHint') : undefined}
          isDisabled={desktopIsDisabled(view, actions)}
          onAction={actions.openDesktop}
        >
          {t('desktopApp.open')}
        </MenuItem>
      )}
      <MenuSeparator />
      {providersOf(view.instance).map((provider) => (
        <MenuItem
          key={provider}
          id={`new-${provider}`}
          icon={<ProviderIcon provider={provider} />}
          isDisabled={busy || outOfReach}
          onAction={() => actions.newConversation(provider)}
        >
          {t('codex.chat.newTab', { name: providerName(provider) })}
        </MenuItem>
      ))}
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
    </>
  );
}
