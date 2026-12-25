import { Ellipsis } from 'lucide-react';
import { useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { SignOutDialog } from '@/features/accounts/settings/providers/SignOutDialog';
import type { ClaudeEngine, InstanceView } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import { engineSignOut } from './engineSignOut';

/** Signing in again, and out, for an engine that works. */
export function EngineMore({
  view,
  engine,
  onAgain,
}: {
  view: InstanceView;
  engine: ClaudeEngine;
  onAgain: () => void;
}) {
  const { t } = useTranslation();
  const [asks, setAsks] = useState(false);
  // Signing out goes through Claude Code in Linux.
  const isRunning = view.status.state.kind === 'running';
  const label = tightenPunctuation(
    t('engine.action.more', { engine: spacedName(t(`engine.name.${engine}`)) }),
  );
  const signOut = engineSignOut(t, view, engine);
  return (
    <>
      <MenuTrigger>
        <IconButton size="small" label={label} icon={<Ellipsis />} />
        <Menu
          aria-label={label}
          onAction={(key) => {
            if (key === 'again') onAgain();
            else setAsks(true);
          }}
        >
          {engine === 'cli' && <MenuItem id="again">{t('engine.auth.againCli')}</MenuItem>}
          <MenuItem
            id="leave"
            isDestructive
            isDisabled={!isRunning}
            detail={isRunning ? undefined : t('engine.revoke.needsRunning')}
          >
            {signOut.label}
          </MenuItem>
        </Menu>
      </MenuTrigger>
      <SignOutDialog
        instance={view.instance.id}
        signOut={signOut}
        isOpen={asks}
        onOpenChange={setAsks}
      />
    </>
  );
}
