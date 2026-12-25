// How each agent of an account stands, at the head of its settings: in the same words for all.
import type { TFunction } from 'i18next';
import { codexStage, codexStatusOf, isComingUp } from '@/features/codexAccount/codexModel';
import { codexWho, planName } from '@/features/codexAccount/codexText';
import { isOver, latestOf } from '@/features/engines/authorizations';
import {
  CLAUDE_ENGINES,
  desktopSignInOf,
  enginesOf,
  resolveEngine,
} from '@/features/engines/engineModel';
import { engineWho } from '@/features/engines/engineText';
import type { EngineAuthorization, InstanceView, Provider } from '@/ipc/types';
import type { StatusTone } from '@/ui/StatusDot';

const TONES = {
  waiting: 'off',
  preparing: 'off',
  installing: 'off',
  notInstalled: 'danger',
  notStarted: 'danger',
  signedOut: 'off',
  signingIn: 'off',
  signedIn: 'ok',
  needsAuthorization: 'warn',
  ended: 'warn',
  leftBehind: 'off',
  unsure: 'off',
} as const satisfies Record<string, StatusTone>;

type State = keyof typeof TONES;

interface Found {
  state: State;
  /** Whom it is signed in as, in as many words as are known. */
  who?: string | null;
  /** What it signed in with: one of its two programs, or a plan. */
  way?: string;
  /** How far its installation is, in percent. */
  percent?: number;
}

export interface ProviderStanding {
  state: { text: string; tone: StatusTone; percent?: number };
  /** Who is signed in; what it is where nobody is. */
  detail: string;
  way?: string;
  /** There is nothing to see to, for all that is known. */
  isSettled: boolean;
}

export interface Known {
  view: InstanceView;
  /** Those of Claude's sign-ins under way, of all accounts. */
  authorizations: readonly EngineAuthorization[];
}

/** By the sign-in its conversations work with, which is one of two. */
function claude(t: TFunction, { view, authorizations }: Known): Found {
  const { instance, status } = view;
  const engines = enginesOf(status);
  const inUse = resolveEngine(engines, undefined, instance.engine);
  const engine = engines[inUse];
  const who = engineWho(t, engine);
  const named = who ? { who, way: t(`engine.name.${inUse}`) } : {};
  if (engine.state === 'ready') return { ...named, state: 'signedIn' };
  const isUnderWay = CLAUDE_ENGINES.some((each) => {
    const latest = latestOf(authorizations, instance.id, each);
    return latest !== null && !isOver(latest.state);
  });
  if (isUnderWay) return { ...named, state: 'signingIn' };
  if (engine.state === 'needs_authorization') return { ...named, state: 'needsAuthorization' };
  if (engine.state === 'ended') return { ...named, state: 'ended' };
  const isUnsure = instance.engine !== 'cli' && desktopSignInOf(engines) === 'unsure';
  return { state: isUnsure ? 'unsure' : 'signedOut' };
}

function codex(t: TFunction, { view }: Known): Found {
  const { setup, signIn, signingIn } = codexStatusOf(view);
  const who = codexWho(t, signIn);
  const plan = signIn.kind === 'signedIn' && signIn.plan ? planName(signIn.plan) : undefined;
  const named = who ? { who, ...(plan && { way: plan }) } : {};
  const isUnderWay = signingIn !== undefined && signingIn.step.kind !== 'failed';
  const stage = codexStage(view);
  switch (stage) {
    case 'waiting':
      if (isComingUp(view)) return { state: 'preparing' };
      return { state: signIn.kind === 'leftBehind' ? 'leftBehind' : 'waiting' };
    case 'installing':
      return {
        state: 'installing',
        ...(setup.kind === 'installing' && { percent: setup.percent }),
      };
    case 'failed':
      return { state: 'notInstalled' };
    case 'down':
      return { ...named, state: 'notStarted' };
    case 'signedIn':
      return { ...named, state: 'signedIn' };
    case 'signedOut':
    case 'ended':
    case 'leftBehind':
    case 'unsure':
      return { ...named, state: isUnderWay ? 'signingIn' : stage };
    case 'none':
      return { state: 'unsure' };
  }
}

const FINDS: Record<Provider, (t: TFunction, known: Known) => Found> = { claude, codex };

export function providerStanding(t: TFunction, known: Known, provider: Provider): ProviderStanding {
  const { state, who, way, percent } = FINDS[provider](t, known);
  return {
    state: { text: t(`accountSettings.provider.state.${state}`), tone: TONES[state], percent },
    detail: who ?? t(`accountSettings.provider.about.${provider}`),
    way: who ? way : undefined,
    isSettled: state === 'signedIn' || state === 'unsure',
  };
}
