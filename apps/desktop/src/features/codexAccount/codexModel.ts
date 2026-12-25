// How an account's Codex stands: what its settings, its card, and a conversation that could not
// open go by.
import { providerName, providersOf } from '@/features/claudeChat/provider';
import type { CodexStatus, InstanceView } from '@/ipc/types';

type Providers = Pick<InstanceView, 'instance'>;

/** An account from before there was a choice says nothing: it has Claude alone. */
export function hasClaude({ instance }: Providers): boolean {
  return instance.hasClaude !== false;
}

export function hasCodex({ instance }: Providers): boolean {
  return instance.hasCodex === true;
}

/** The names of the agents it has beside Codex, whom nothing about Codex concerns. */
export function besideCodex({ instance }: Providers): readonly string[] {
  return providersOf(instance)
    .filter((provider) => provider !== 'codex')
    .map(providerName);
}

/** As last seen; an account that has it says nothing of it until it was first looked at. */
export function codexStatusOf({ status }: Pick<InstanceView, 'status'>): CodexStatus {
  return status.codex ?? { setup: { kind: 'unknown' }, signIn: { kind: 'unread' } };
}

/** Running, or on its way there: what waits for the account's next start is about to begin. */
export function isComingUp({ status }: Pick<InstanceView, 'status'>): boolean {
  return status.state.kind === 'starting' || status.state.kind === 'running';
}

export type CodexStage =
  /** The account has no Codex, which can be added. */
  | 'none'
  /** Not there yet: installed with the next start, being installed, or that went wrong. */
  | 'waiting'
  | 'installing'
  | 'failed'
  /** There, but its service did not start, which everything else needs. */
  | 'down'
  /** There, by who is signed in to it. */
  | 'signedOut'
  | 'signedIn'
  | 'ended'
  /** The account came in a copy, which leaves the sign-in where it was. */
  | 'leftBehind'
  /** Nobody looked yet, or a newer service says it in words this app does not know. */
  | 'unsure';

export function codexStage(view: InstanceView): CodexStage {
  if (!hasCodex(view)) return 'none';
  const { setup, version, signIn } = codexStatusOf(view);
  if (setup.kind === 'failed') {
    // A release from before is still named when a later installation fails.
    const isThere = version !== undefined && setup.error.code !== 'codex_not_installed';
    return isThere ? 'down' : 'failed';
  }
  if (setup.kind === 'waiting' || setup.kind === 'installing') return setup.kind;
  return signIn.kind === 'unread' || signIn.kind === 'unknown' ? 'unsure' : signIn.kind;
}

/** Codex still names who it was, but OpenAI would not renew that sign-in. */
export function codexSignInEnded(view: InstanceView): boolean {
  return codexStage(view) === 'ended';
}

/** Nobody is signed in to it, whatever became of whoever was. */
export function isSignedOutStage(stage: CodexStage): boolean {
  return stage === 'signedOut' || stage === 'ended' || stage === 'leftBehind';
}

/** Signing in is there to be done: nobody is, for all that is known, and it can work. */
export function awaitsCodexSignIn(view: InstanceView): boolean {
  const stage = codexStage(view);
  return isSignedOutStage(stage) || stage === 'unsure';
}
