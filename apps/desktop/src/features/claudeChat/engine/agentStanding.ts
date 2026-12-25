// How each agent of an account stands, for the menu that chooses between them: who is signed in
// to it, or what keeps a conversation with it from opening.
import type { TFunction } from 'i18next';
import type { DialogRequest } from '@/app/dialogs';
import { type CodexStage, codexStage, codexStatusOf } from '@/features/codexAccount/codexModel';
import { codexStanding, codexWho } from '@/features/codexAccount/codexText';
import { enginesOf, resolveEngine } from '@/features/engines/engineModel';
import { engineStateText, engineWho } from '@/features/engines/engineText';
import type { ClaudeEngine, InstanceId, InstanceView, Provider } from '@/ipc/types';
import type { PickerStanding } from './PickerRow';

export interface AgentStanding extends PickerStanding {
  /** What the person goes through before one opens; what they were after waits for `onDone`. */
  before?: ((onDone: () => void) => DialogRequest) | undefined;
}

function claudeStanding(
  t: TFunction,
  { instance, status }: InstanceView,
  choice?: ClaudeEngine,
): AgentStanding {
  const engines = enginesOf(status);
  const engine = resolveEngine(engines, choice, instance.engine);
  const isReady = engines[engine].state === 'ready';
  const who = isReady ? engineWho(t, engines[engine]) : null;
  return who ? { text: who } : engineStateText(t, engines, engine);
}

function beforeCodex(stage: CodexStage, instanceId: InstanceId): AgentStanding['before'] {
  switch (stage) {
    case 'signedOut':
    case 'ended':
    case 'leftBehind':
      return (onDone) => ({ kind: 'codexSignIn', instanceId, onDone });
    // Its tab would have no box yet: what is typed here would go out of sight with it. How far it
    // is, or what went wrong and helps, is in the settings.
    case 'waiting':
    case 'installing':
    case 'failed':
    case 'down':
      return () => ({ kind: 'accountSettings', instanceId, section: 'general', field: 'codex' });
    default:
      return undefined;
  }
}

function codexStandingOf(t: TFunction, view: InstanceView): AgentStanding {
  const stage = codexStage(view);
  const before = beforeCodex(stage, view.instance.id);
  const { title, state } = codexStanding(t, view, false);
  switch (stage) {
    case 'signedIn':
      return { text: codexWho(t, codexStatusOf(view).signIn) ?? title };
    case 'failed':
      return { text: t('codex.account.setup.failed'), tone: 'warn', before };
    case 'down':
      return { text: t('codex.account.setup.notStarted'), tone: 'warn', before };
    default:
      return { text: state?.text ?? title, tone: state?.tone ?? 'off', before };
  }
}

const STANDINGS: Record<
  Provider,
  (t: TFunction, view: InstanceView, choice?: ClaudeEngine) => AgentStanding
> = { claude: claudeStanding, codex: codexStandingOf };

/** `choice`: the engine the tab chose for itself, where that is its agent's to choose. */
export function agentStanding(
  t: TFunction,
  view: InstanceView,
  provider: Provider,
  choice?: ClaudeEngine,
): AgentStanding {
  return STANDINGS[provider](t, view, choice);
}
