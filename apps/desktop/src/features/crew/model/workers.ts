// One account's Claude or Codex, or one agent, whatever cards it has.
import {
  hasDesktopApp,
  hasTerminal,
  offersOtherAccounts,
  providerName,
} from '@/features/claudeChat/provider';
import type {
  CrewMember,
  CrewWorker,
  InstanceId,
  Provider,
  TeamMemberName,
  TeamMemberRef,
} from '@/ipc/types';

/**
 * `account:<uuid>` for an account's Claude, `account:<uuid>#codex` for its Codex, or `agent:<id>`,
 * as the daemon keys them; one and the same for whatever a newer daemon names.
 */
export function workerKey(worker: TeamMemberRef): string {
  if ('account' in worker) return `account:${worker.account}`;
  if ('codex' in worker) return `account:${worker.codex}#codex`;
  return 'agent' in worker ? `agent:${worker.agent}` : 'unknown';
}

/** The account it works in, be it the Claude or the Codex there; none for one on this computer. */
export function accountOf(worker: TeamMemberRef): InstanceId | undefined {
  if ('account' in worker) return worker.account;
  return 'codex' in worker ? worker.codex : undefined;
}

/**
 * Whose agent it is in its account: what follows from that is `claudeChat/provider` to say. Null
 * for a program on this computer, whatever that runs.
 */
export function providerOfWorker(worker: TeamMemberRef): Provider | null {
  if ('account' in worker) return 'claude';
  return 'codex' in worker ? 'codex' : null;
}

/**
 * The name without whose agent it is, which that of an account with several tells (`Work · Codex`):
 * for a sentence that says it another way.
 */
export function plainName({ worker, name }: TeamMemberName): string {
  const provider = providerOfWorker(worker);
  const told = provider ? ` · ${providerName(provider)}` : '';
  return told && name.endsWith(told) ? name.slice(0, -told.length) : name;
}

/** Which of its account's agents it is, where its name does not tell; none where that does. */
export function untoldAgent(whose: TeamMemberName): string | undefined {
  const provider = providerOfWorker(whose.worker);
  return provider && plainName(whose) === whose.name ? providerName(provider) : undefined;
}

/** Whether they are of several providers; programs on this computer count for none. */
export function hasSeveralProviders(them: readonly { worker: TeamMemberRef }[]): boolean {
  return new Set(them.flatMap(({ worker }) => providerOfWorker(worker) ?? [])).size > 1;
}

/**
 * Whose agent `worker` is, for a list of `them` to say in words: they are of several providers,
 * and its name does not tell, as that of an account with more than one does.
 */
export function untoldProvider(
  worker: TeamMemberRef,
  them: readonly { worker: TeamMemberRef }[],
): Provider | null {
  const own = them.filter((each) => accountOf(each.worker) === accountOf(worker));
  return hasSeveralProviders(them) && !hasSeveralProviders(own) ? providerOfWorker(worker) : null;
}

/** Whether it works in an account, as its Claude or its Codex; else a program on this computer. */
export function isAccount(worker: TeamMemberRef): boolean {
  return accountOf(worker) !== undefined;
}

/** Whether it has two sign-ins, of which a card may choose one (docs/engines.md). */
export function hasEngines(worker: TeamMemberRef): boolean {
  const provider = providerOfWorker(worker);
  return provider !== null && hasDesktopApp(provider);
}

/**
 * Whether what it asks may be in a terminal, which its conversation can also be shown as; else it
 * has its conversation alone.
 */
export function runsInTerminal(worker: TeamMemberRef): boolean {
  return hasTerminal(providerOfWorker(worker));
}

/** Which sort of program it is: two of one sort take the same models and efforts. */
export function sortOf({ worker, kind }: Pick<CrewWorker, 'worker' | 'kind'>): string {
  const provider = providerOfWorker(worker);
  return provider ? `${kind}:${provider}` : kind;
}

/** The worker as it is now; `undefined` while not read, `null` once it is known to be gone. */
export function workerOf(
  workers: readonly CrewWorker[] | undefined,
  worker: TeamMemberRef,
): CrewWorker | null | undefined {
  if (!workers) return undefined;
  const key = workerKey(worker);
  return workers.find((each) => workerKey(each.worker) === key) ?? null;
}

/**
 * Whether this app may itself offer `other` where `worker` cannot go on: never one Codex for
 * another once an account's is among the two, which is for the person alone to think of.
 */
export function mayStandIn(
  other: TeamMemberRef,
  worker: TeamMemberRef,
  workers: readonly CrewWorker[] | undefined,
): boolean {
  const provider = providerOfWorker(worker) ?? providerOfWorker(other);
  if (provider === null || offersOtherAccounts(provider)) return true;
  if (workerKey(other) === workerKey(worker)) return true;
  // This computer's own Codex goes by the same word, as its kind.
  const agentOf = (each: TeamMemberRef) => providerOfWorker(each) ?? workerOf(workers, each)?.kind;
  return agentOf(other) !== agentOf(worker);
}

/** Tasks of `member`'s own that run now: a worker may have several cards. */
export function runningOf(
  member: CrewMember,
  tasks: readonly { member?: string; state: string }[],
): number {
  return tasks.filter((task) => task.member === member.id && task.state === 'working').length;
}
