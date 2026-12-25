import type { ComponentType } from 'react';
import { useDialogs } from '@/app/dialogs';
import { providerOf } from '@/features/claudeChat/provider';
import { awaitsCodexSignIn } from '@/features/codexAccount/codexModel';
import { useEngineFix } from '@/features/crew/useEngineFix';
import { CLAUDE_ENGINES, enginesOf, needOf, resolveEngine } from '@/features/engines/engineModel';
import type { ClaudeEngine, DeskNoticePlace, InstanceView, Provider } from '@/ipc/types';
import { useAccountPage } from './useAccountPage';
import { useOnce } from './useOnce';

type Place = Extract<DeskNoticePlace, { kind: 'account' }>;

/** The sign-in of the account's Claude that waits for somebody: the one it works with first. */
export function signInWaiting({ instance, status }: InstanceView): ClaudeEngine | null {
  const engines = enginesOf(status);
  const inUse = resolveEngine(engines, undefined, instance.engine);
  if (needOf(engines, inUse)) return inUse;
  return CLAUDE_ENGINES.find((engine) => engines[engine].state === 'ended') ?? null;
}

function SignIn({ view }: { view: InstanceView }) {
  const engine = signInWaiting(view);
  const fix = useEngineFix(view, engine ?? 'cli');
  useOnce(() => {
    if (engine) fix?.run();
  });
  return null;
}

function CodexSignIn({ view }: { view: InstanceView }) {
  const dialogs = useDialogs();
  useOnce(() => {
    if (!awaitsCodexSignIn(view)) return;
    dialogs.open({ kind: 'codexSignIn', instanceId: view.instance.id });
  });
  return null;
}

const SIGN_INS: Record<Provider, ComponentType<{ view: InstanceView }>> = {
  claude: SignIn,
  codex: CodexSignIn,
};

/**
 * An account's page, and signing in again there when that is what it waits for: to the one the
 * card is about, Claude where it names none.
 */
export function AccountPlace({ instance, provider }: Omit<Place, 'kind'>) {
  const view = useAccountPage(instance);
  if (!view) return null;
  const SignInAgain = SIGN_INS[providerOf(provider)];
  return <SignInAgain view={view} />;
}
