import type { TFunction } from 'i18next';
import { Ellipsis } from 'lucide-react';
import { useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { providerName, providersOf } from '@/features/claudeChat/provider';
import { codexSignOut } from '@/features/codexAccount/codexSignOut';
import { enginesOf, resolveEngine } from '@/features/engines/engineModel';
import { engineSignOut } from '@/features/engines/engineSignOut';
import type { InstanceView, Provider } from '@/ipc/types';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import { type SignOut, SignOutDialog } from './SignOutDialog';

/** Leaving the sign-in its conversations work with; null while there is none to leave. */
const SIGN_OUTS: Record<Provider, (t: TFunction, view: InstanceView) => SignOut | null> = {
  claude: (t, view) => {
    const engines = enginesOf(view.status);
    const inUse = resolveEngine(engines, undefined, view.instance.engine);
    // With one sign-in for both, the command line's is the one there is to leave.
    const engine = engines.isOneSignIn ? 'cli' : inUse;
    return engines[engine].state === 'ready' ? engineSignOut(t, view, engine) : null;
  },
  codex: codexSignOut,
};

/** What else there is to do with one agent of an account: the same for each, in the same order. */
export function ProviderMore({
  view,
  provider,
  onRemove,
}: {
  view: InstanceView;
  provider: Provider;
  /** Asks whether to take it out of the account. */
  onRemove: () => void;
}) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const [leaving, setLeaving] = useState<SignOut | null>(null);
  const [isAsking, setAsking] = useState(false);
  const name = providerName(provider);
  const label = t('accountSettings.provider.more', { name });
  const signOut = SIGN_OUTS[provider](t, view);
  // The agent itself signs out, inside the sandbox.
  const isRunning = view.status.state.kind === 'running';
  const isOnly = providersOf(view.instance).length === 1;
  const actions: Record<string, () => void> = {
    logs: () => dialogs.open({ kind: 'logs' }),
    signOut: () => {
      setLeaving(signOut);
      setAsking(true);
    },
    remove: onRemove,
  };
  return (
    <>
      <MenuTrigger>
        <IconButton size="small" label={label} icon={<Ellipsis />} />
        <Menu aria-label={label} onAction={(key) => actions[String(key)]?.()}>
          <MenuItem id="logs">{t('errorAction.showLogs')}</MenuItem>
          {signOut && (
            <MenuItem
              id="signOut"
              isDisabled={!isRunning}
              detail={isRunning ? undefined : t('engine.revoke.needsRunning')}
            >
              {signOut.label}
            </MenuItem>
          )}
          <MenuItem
            id="remove"
            isDestructive
            isDisabled={isOnly}
            detail={isOnly ? t('providers.remove.onlyOne', { provider: name }) : undefined}
          >
            {t('providers.remove.button', { provider: name })}
          </MenuItem>
        </Menu>
      </MenuTrigger>
      {leaving && (
        <SignOutDialog
          instance={view.instance.id}
          signOut={leaving}
          isOpen={isAsking}
          onOpenChange={setAsking}
        />
      )}
    </>
  );
}
