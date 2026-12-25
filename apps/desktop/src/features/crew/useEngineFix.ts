import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useAccountDesktop } from '@/features/accounts/desktop/useAccountDesktop';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { awaitsCodexSignIn } from '@/features/codexAccount/codexModel';
import { enginesOf, needOf } from '@/features/engines/engineModel';
import type { ClaudeEngine, InstanceView } from '@/ipc/types';

export interface EngineFix {
  label: string;
  /** What a screen reader hears of it, where several may be on the page. */
  name: string;
  run: () => void;
}

/** The one thing to do before an account can work with `engine`; null when there is none. */
export function useEngineFix(
  view: InstanceView,
  engine: ClaudeEngine,
  onDone?: () => void,
): EngineFix | null {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const desktop = useAccountDesktop(view.instance.id);
  const sides = useBothSides(view);
  const need = needOf(enginesOf(view.status), engine);
  if (!need) return null;
  const { id, name } = view.instance;
  const signIn = (which: ClaudeEngine) =>
    dialogs.open({ kind: 'engineSignIn', instanceId: id, engine: which, onDone });
  if (engine === 'desktop' && (need.kind === 'authorize' || need.kind === 'ended')) {
    return {
      label: t('engine.action.authorize'),
      name: t('engine.action.authorizeNamed', { name }),
      run: () => signIn('desktop'),
    };
  }
  if (engine === 'desktop') {
    const label = t('engine.action.signInDesktop');
    return { label, name: label, run: () => sides.beforeDesktop(desktop.open) };
  }
  const label = t('engine.action.signInCli');
  return { label, name: label, run: () => signIn('cli') };
}

/** As `useEngineFix`, for the account's Codex, which has one sign-in for all it does there. */
export function useCodexFix(view: InstanceView, onDone?: () => void): EngineFix | null {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  if (!awaitsCodexSignIn(view)) return null;
  const label = t('codex.account.signIn.button');
  return {
    label,
    name: label,
    run: () => dialogs.open({ kind: 'codexSignIn', instanceId: view.instance.id, onDone }),
  };
}
