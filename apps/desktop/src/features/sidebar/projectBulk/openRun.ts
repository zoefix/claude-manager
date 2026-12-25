// Opens a folder's conversations one after another, a few starting at a time, out of sight: the
// conversation on screen stays there. Kept outside React, so it outlives the page that began it.
import { create } from 'zustand';
import { accountTabHolding } from '@/features/claudeChat/history/historyActions';
import { providerOf, saidProvider } from '@/features/claudeChat/provider';
import { resumeConversation } from '@/features/terminal/conversationActions';
import { closeTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ApiError, InstanceId, Provider } from '@/ipc/types';
import { type Refusal, reachOf } from './refusal';
import { GROWS_FOR_MS, type Short } from './room';
import { accountSettled, isUp, type StartingAccount, tabStarted } from './tabStart';

/** How many start at the same time. */
export const AT_ONCE = 2;
/** How soon the memory is read again, while the latest ones still take their share of it. */
const READ_AGAIN_MS = 2_500;

export interface OpenItem {
  session: string;
  title: string;
  /** The folder a new tab goes on in. */
  path: string;
  /** Its ended tab, taken up where that one is; null when no tab holds it. */
  tabId: string | null;
  /** The person had it taken over though it is open elsewhere. */
  takesOver: boolean;
  /** Whose agent it is with; left out it is Claude. */
  provider?: Provider;
}

export interface OpenTools extends StartingAccount {
  /** Whose memory is too short for one more, `growing` having started lately. */
  shortOf(growing: number): Promise<Short | null>;
  /** Why no conversation with `agent` starts in the account; null as long as one may. */
  troubleWith(agent: Provider): ApiError | null;
}

export type StopReason =
  | { kind: 'person' }
  /** The person closes the folder's conversations instead. */
  | { kind: 'closing' }
  | { kind: 'memory'; of: Short }
  /** No other one would start either: too many run, the account needs its sign-in, or the
   *  background service is away. */
  | ({ kind: 'refused' } & Refusal)
  /** The account's Linux stopped meanwhile, or its start was called off. */
  | { kind: 'accountDown' }
  /** It never came up. */
  | { kind: 'accountFailed' };

/** One that did not start, and the tab that says why. */
export interface NotOpened {
  session: string;
  title: string;
  tabId: string;
  /** It was not up in time, and may still come up. */
  isSlow?: true;
}

export interface OpenEnd {
  opened: number;
  failed: readonly NotOpened[];
  /** Not tried any more. */
  left: number;
  stop: StopReason | null;
  /** What else kept some of them back. */
  also?: readonly Refusal[];
}

export interface OpenRun {
  instance: InstanceId;
  slot: number;
  /** `projectKey` of the folder, and what the list calls it. */
  project: string;
  name: string;
  /** Only those with this agent open; left out, all of them. */
  agent?: Provider | undefined;
  /** `checking`: whether they are open somewhere else, before anything opens. */
  phase: 'checking' | 'opening';
  total: number;
  /** Opened or given up on so far. */
  done: number;
}

/** One at a time per account. */
export const useOpenRuns = create<{ runs: Readonly<Record<InstanceId, OpenRun>> }>()(() => ({
  runs: {},
}));

const stops = new Map<InstanceId, (reason: StopReason) => void>();

export function showRun(run: OpenRun): void {
  useOpenRuns.setState(({ runs }) => ({ runs: { ...runs, [run.instance]: run } }));
}

export function dropRun(instance: InstanceId): void {
  useOpenRuns.setState(({ runs }) => {
    const { [instance]: _over, ...rest } = runs;
    return { runs: rest };
  });
}

/** Nothing more opens; what is starting goes on. */
export function stopOpening(instance: InstanceId, reason: StopReason = { kind: 'person' }): void {
  const stop = stops.get(instance);
  if (stop) stop(reason);
  else dropRun(instance);
}

/** The new tab: out of sight, unless nothing is on screen or it takes up the one that is. */
function takeUp(slot: number, item: OpenItem): { tabId: string; isNew: boolean } | null {
  const { session, path, takesOver } = item;
  const { tabs, openTab } = useTerminalStore.getState();
  if (item.tabId && tabs[item.tabId]) {
    const tabId = resumeConversation(item.tabId, session, { takesOver, isBackground: true });
    return tabId ? { tabId, isNew: false } : null;
  }
  const tabId = openTab(slot, 'claude', path, {
    chat: true,
    resume: session,
    isBackground: true,
    ...saidProvider(item.provider),
    ...(takesOver ? { takesOver } : {}),
  });
  return { tabId, isNew: true };
}

export async function openMany(
  subject: Pick<OpenRun, 'instance' | 'slot' | 'project' | 'name' | 'agent'>,
  items: readonly OpenItem[],
  tools: OpenTools,
): Promise<OpenEnd> {
  const { instance, slot } = subject;
  const total = items.length;
  const failed: NotOpened[] = [];
  const starting = new Set<Promise<void>>();
  /** When each one started. */
  const begun: number[] = [];
  let opened = 0;
  let done = 0;
  let refused = 0;
  let stop = null as StopReason | null;
  const isMixed = new Set(items.map(({ provider }) => providerOf(provider))).size > 1;
  /** What keeps back those with one agent while the others go on. */
  const refusals = new Map<Provider, Refusal>();
  const mayTry = (agent: Provider) => !stop && !refusals.has(agent);
  /** Why others start no more either, once one with `agent` failed with `error`. */
  const refusalBy = (agent: Provider, error: ApiError | null): Refusal | null => {
    const reach = reachOf(error);
    if (error && reach === 'all') return { error };
    const its = reach === 'agent' ? error : tools.troubleWith(agent);
    return its && { error: its, ...(isMixed ? { agent } : {}) };
  };
  /** The account was up, or had its try: down from then on, it stopped or would not start. */
  let hadItsTry = false;
  let hasRun = false;
  /** Why its Linux is down, when it is. One that broke down while it ran is `failed` too. */
  const lookAtAccount = (): StopReason | null => {
    const state = tools.accountState();
    if (state === 'running') hasRun = true;
    if (state === 'running' || state === 'starting') hadItsTry = true;
    if (state !== 'failed' && state !== 'down') return null;
    const cameUp = hasRun || opened > 0;
    return { kind: state === 'failed' && !cameUp ? 'accountFailed' : 'accountDown' };
  };
  let isOver = false;
  let stopNow = () => {};
  const stopped = new Promise<void>((resolve) => {
    stopNow = resolve;
  });
  stops.set(instance, (reason) => {
    stop ??= reason;
    stopNow();
  });
  /** Ends what still watches the tabs and the account. */
  const over = new AbortController();
  /** How many failed, and wait for what the account says next: that may be why. */
  let unexplained = 0;
  const count = () => {
    done += 1;
    if (!isOver) showRun({ ...subject, phase: 'opening', total, done });
  };

  const settle = async ({ session, title, provider }: OpenItem, tabId: string, isNew: boolean) => {
    const outcome = await tabStarted(tabId, tools, over.signal);
    if (outcome.kind === 'opened') opened += 1;
    if (outcome.kind !== 'failed') {
      count();
      return;
    }
    const { error, isSlow } = outcome;
    const agent = providerOf(provider);
    hadItsTry = true;
    let refusal = refusalBy(agent, error);
    if (!refusal) {
      // It keeps its place until then: the next one would start again what was called off.
      unexplained += 1;
      await accountSettled(tools, over.signal);
      if (isOver) return;
      unexplained -= 1;
      refusal = refusalBy(agent, error);
    }
    const down = lookAtAccount();
    if (!down && !refusal) {
      failed.push({ session, title, tabId, ...(isSlow ? { isSlow } : {}) });
      count();
      return;
    }
    refused += 1;
    if (!down && refusal?.agent) {
      if (!refusals.has(agent)) refusals.set(agent, refusal);
      count();
      return;
    }
    const why = down ? error : (refusal?.error ?? error);
    stop ??= why ? { kind: 'refused', error: why } : down;
    // One too many: its row is again as it was, and what its box holds waits for it (`keptDrafts.ts`).
    if (isNew && error?.code === 'chat_limit_reached') closeTab(tabId);
  };

  /** Memory that looks short only for what the latest ones may yet take is read again. */
  const shortNow = async (agent: Provider): Promise<Short | null> => {
    for (;;) {
      const growing = begun.filter((at) => Date.now() - at < GROWS_FOR_MS).length;
      const short = await tools.shortOf(growing);
      if (short !== 'account' || growing === 0 || !mayTry(agent)) return short;
      await Promise.race([new Promise((resolve) => setTimeout(resolve, READ_AGAIN_MS)), stopped]);
    }
  };

  showRun({ ...subject, phase: 'opening', total, done });
  let tried = 0;
  /** Those whose agent is still being installed come last: no other has to wait for that. */
  const comesLate = ({ provider }: OpenItem) => Number(tools.isSettingUp(providerOf(provider)));
  for (const item of items.toSorted((one, other) => comesLate(one) - comesLate(other))) {
    const agent = providerOf(item.provider);
    while (starting.size >= AT_ONCE && mayTry(agent)) await Promise.race([...starting, stopped]);
    const short = mayTry(agent) ? await shortNow(agent) : null;
    if (!stop && refusals.has(agent)) {
      count();
      continue;
    }
    if (!stop && short) stop = { kind: 'memory', of: short };
    const down = lookAtAccount();
    if (!stop && hadItsTry) stop = down;
    if (stop) break;
    tried += 1;
    // Opened by hand meanwhile, it runs already.
    const taken = accountTabHolding(slot, item.session) ? null : takeUp(slot, item);
    if (!taken) {
      count();
      continue;
    }
    begun.push(Date.now());
    const start: Promise<void> = settle(item, taken.tabId, taken.isNew).finally(() => {
      starting.delete(start);
    });
    starting.add(start);
  }
  await Promise.race([Promise.all(starting), stopped]);
  isOver = true;
  stops.delete(instance);
  dropRun(instance);
  /** Given up on, and up by now after all. */
  const late = failed.filter(({ isSlow, tabId }) => isSlow && isUp(tabId));
  const end = {
    // What the person left starting goes on opening by itself.
    opened: opened + late.length + starting.size - unexplained,
    failed: failed.filter((one) => !late.includes(one)),
    left: total - tried + refused + unexplained,
  };
  over.abort();
  // Stopped with nothing left to stop.
  const cause = end.left === 0 && stop?.kind === 'person' ? null : stop;
  const also = [...refusals.values()];
  const first = cause ? undefined : also.shift();
  return {
    ...end,
    stop: first ? { kind: 'refused', ...first } : cause,
    ...(also.length > 0 ? { also } : {}),
  };
}
