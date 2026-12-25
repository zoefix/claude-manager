// Whether a tab opened out of sight got its conversation going.
import { useChatStore } from '@/features/claudeChat/chatStore';
import { tabProvider } from '@/features/claudeChat/tabProvider';
import { refusedEngine } from '@/features/engines/engineRefusal';
import { chatHostOf, onHeldHostChange } from '@/features/terminal/chatHosts';
import { useStartWaits } from '@/features/terminal/startWait';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ApiError, Provider } from '@/ipc/types';

export type StartOutcome =
  | { kind: 'opened' }
  /** It could not start, or its program ended at once; `error` when that says why. `isSlow`: it
   *  was still on its way when its time was up. */
  | { kind: 'failed'; error: ApiError | null; isSlow?: true }
  /** The tab was closed meanwhile, or nobody waits for it any more. */
  | { kind: 'gone' };

/** The account the tabs start in, as far as their start depends on it. */
export interface StartingAccount {
  /** The account's Linux, as far as it is known; `failed`: it did not come up, or broke down. */
  accountState(): 'running' | 'starting' | 'failed' | 'down' | 'unknown';
  /** Whether it still gets the program of `agent`, which every conversation with it waits for. */
  isSettingUp(agent: Provider): boolean;
  /** Hears of every change of the account. */
  onAccountChange(listener: () => void): () => void;
}

/** A program that runs, and whose chat says nothing this long, counts as open. */
export const QUIET_MS = 8_000;
/** How long one may take that waits for nothing else; `sidebar.bulk.end.slow` says it in words. */
export const UP_WITHIN_MS = 120_000;
/** A start that is over ends its tabs first: how much later its account may say so. */
export const ACCOUNT_LAG_MS = 2_000;

/** `quiet`: its program runs, and its chat has not said so yet. */
function stateOf(tabId: string): StartOutcome | 'quiet' | null {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab) return { kind: 'gone' };
  // The tab is ready, and its chat there, from before the background service starts the program:
  // the account's sign-in may still keep that from starting.
  const program = chatHostOf(tabId)?.terminal?.state;
  if (program?.kind === 'failed' && refusedEngine(program.error)) {
    return { kind: 'failed', error: program.error };
  }
  if (tab.phase === 'failed' || tab.phase === 'exited') return { kind: 'failed', error: tab.error };
  if (tab.phase !== 'ready' || program?.kind === 'starting') return null;
  const phase = useChatStore.getState().chats[tabId]?.phase;
  return phase === undefined || phase === 'starting' ? 'quiet' : { kind: 'opened' };
}

/** Whether its program runs by now, even if its pane or its chat has yet to show it. */
export function isUp(tabId: string): boolean {
  const state = stateOf(tabId);
  // Its pane has no size, and the tab goes on connecting, while another page shows.
  if (state === null) return chatHostOf(tabId)?.terminal?.state.kind === 'running';
  return state === 'quiet' || state.kind === 'opened';
}

/** Whether it waits for something else first, which takes its own time and says when it is over. */
function isHeldUp(tabId: string, account: StartingAccount): boolean {
  if (account.accountState() === 'starting') return true;
  if (account.isSettingUp(tabProvider(tabId))) return true;
  // Only its account's page starts it (`BackgroundSessions`): until that shows, nobody has.
  if (chatHostOf(tabId) === null) return true;
  return useStartWaits.getState().tabs[tabId]?.kind === 'conversations_moving';
}

/** Settles at the latest once it had `UP_WITHIN_MS` to itself, or when `signal` aborts. */
export function tabStarted(
  tabId: string,
  account: StartingAccount,
  signal: AbortSignal,
): Promise<StartOutcome> {
  return new Promise((resolve) => {
    let quiet: number | undefined;
    let limit: number | undefined;
    const end = (outcome: StartOutcome) => {
      window.clearTimeout(quiet);
      window.clearTimeout(limit);
      signal.removeEventListener('abort', leave);
      for (const stop of stops) stop();
      resolve(outcome);
    };
    const leave = () => end({ kind: 'gone' });
    const giveUp = () =>
      end(isUp(tabId) ? { kind: 'opened' } : { kind: 'failed', error: null, isSlow: true });
    const look = () => {
      const state = stateOf(tabId);
      if (state === 'quiet') {
        quiet ??= window.setTimeout(() => end({ kind: 'opened' }), QUIET_MS);
      } else if (state !== null) {
        end(state);
      } else if (isHeldUp(tabId, account)) {
        window.clearTimeout(limit);
        limit = undefined;
      } else {
        limit ??= window.setTimeout(giveUp, UP_WITHIN_MS);
      }
    };
    const stops = [
      useTerminalStore.subscribe(look),
      useChatStore.subscribe(look),
      onHeldHostChange((id) => {
        if (id === tabId) look();
      }),
      account.onAccountChange(look),
    ];
    signal.addEventListener('abort', leave);
    look();
  });
}

/** Settles once the account no longer says that it starts, at the latest after `ACCOUNT_LAG_MS`. */
export function accountSettled(account: StartingAccount, signal: AbortSignal): Promise<void> {
  if (signal.aborted || account.accountState() !== 'starting') return Promise.resolve();
  return new Promise((resolve) => {
    const end = () => {
      window.clearTimeout(timer);
      signal.removeEventListener('abort', end);
      stop();
      resolve();
    };
    const timer = window.setTimeout(end, ACCOUNT_LAG_MS);
    const stop = account.onAccountChange(() => {
      if (account.accountState() !== 'starting') end();
    });
    signal.addEventListener('abort', end);
  });
}
