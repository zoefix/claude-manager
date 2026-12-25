// Test support for sub-sessions, the parts that need no conversation: what tests read of the app's
// stores, the hosts a stand-in daemon makes for the sub-sessions it starts (as `chatHost.list`
// gives them and `chatHost.update` writes a tab's record into them), and a start card as the
// daemon answers it. Only tests import this.
import { vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { CardAsk, ChatHost, ChatRef, ItemBody } from '@/gen/proto';
import { DaemonError } from '@/ipc/errors';
import type { Provider } from '@/ipc/types';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { type SaidProvider, saidProvider } from '../provider';
import { type FakeChatClient, freshHost } from '../viewer/daemonTestKit';
import { INSTANCE, iso, START_MS } from '../viewer/fixtures/daemonLog';

export type SubSessionAsk = Extract<CardAsk, { kind: 'subSession' }>;
type RequestItem = Extract<ChatItem, { kind: 'request' }>;

export const terminal = () => useTerminalStore.getState();

export function chat(tabId: string) {
  const found = useChatStore.getState().chats[tabId];
  if (!found) throw new Error(`no chat for ${tabId}`);
  return found;
}

export async function pass(milliseconds: number): Promise<void> {
  await vi.advanceTimersByTimeAsync(milliseconds);
  await vi.dynamicImportSettled();
}

export async function settle<T>(promise: Promise<T>): Promise<T> {
  let result: { value: T } | null = null;
  void promise.then((value) => {
    result = { value };
  });
  for (let waited = 0; result === null && waited < 120_000; waited += 50) await pass(50);
  if (result === null) throw new Error('never settled');
  return (result as { value: T }).value;
}

export const startCard = (tabId: string) =>
  chat(tabId).items.findLast(
    (item): item is RequestItem => item.kind === 'request' && item.request === 'session',
  );
export const childOf = (tabId: string) =>
  Object.values(terminal().tabs).find((tab) => tab.parent === tabId);
export const childrenOf = (tabId: string) =>
  Object.values(terminal().tabs).filter((tab) => tab.parent === tabId);
export const userTexts = (tabId: string) =>
  chat(tabId).items.flatMap((item) => (item.kind === 'user' ? [item.text] : []));

const RUNNING: ChatHost['terminal'] = {
  state: { kind: 'running' },
  first: 0,
  next: 1,
  size: { cols: 100, rows: 30 },
  hasViewer: false,
};

/** What Claude asks for when it asks to start a sub-session. */
export interface StartInput {
  title: string;
  prompt: string;
  context?: string;
  folder?: string;
  worktree?: boolean;
  /** The person's own message asked for it: the daemon starts it with no card waiting. */
  isAsked?: boolean;
  /** Another agent than the conversation's own. */
  provider?: Provider;
}

/** What the daemon's card asks, for what Claude asked. */
export function askOf(input: StartInput): SubSessionAsk {
  return {
    kind: 'subSession',
    title: input.title,
    prompt: input.prompt,
    ...(input.folder ? { folder: input.folder } : {}),
    ...(input.worktree ? { isWorktree: true } : {}),
    ...(input.provider ? { provider: input.provider } : {}),
  };
}

/** A start card the daemon answered: started once `ask` names its session. */
export function answeredCard(ask: SubSessionAsk, isStarted: boolean): ItemBody {
  return {
    kind: 'card',
    ask,
    state: {
      state: 'answered',
      answer: { kind: 'subSession', isStarted },
      by: 'desktop',
      at: iso(START_MS),
    },
  };
}

export function standInHosts() {
  const hosts: ChatHost[] = [];
  let count = 0;
  const hostOf = (session: string) => hosts.find((host) => host.chat?.session === session);

  return {
    /** A host of the daemon's own now runs `chat` in `cwd`, with no tab of the app in it. */
    make(chat: ChatRef, cwd: string, provider?: SaidProvider): void {
      count += 1;
      hosts.push({
        ...freshHost(`sub-host-${count}`, INSTANCE, cwd),
        ...saidProvider(provider),
        record: { madeFor: 'subSession' },
        engine: 'daemon',
        terminal: RUNNING,
        chat,
      });
    },

    /** The session's `claude` ended: its host no longer runs it. */
    exited(session: string): void {
      const host = hostOf(session);
      if (host) host.terminal = { ...RUNNING, state: { kind: 'exited' } } as ChatHost['terminal'];
    },

    /** The app ended the session's host, as it does with the tab that held it. */
    ended(session: string): void {
      const host = hostOf(session);
      if (host) host.state = { kind: 'ended', endedBy: 'exited' };
    },

    /** The client answers `chatHost.list` and `chatHost.update` for these hosts. */
    serve(client: FakeChatClient): FakeChatClient {
      return client
        .answer('chatHost.list', () => hosts.map((host) => ({ ...host })))
        .answer('chatHost.update', (params) => {
          const { host: id, record } = params as { host: string; record: ChatHost['record'] };
          const host = hosts.find((each) => each.id === id);
          if (!host) throw new DaemonError({ code: 'not_found', message: 'no such host' });
          host.record = record;
          host.revision += 1;
          return { ...host };
        });
    },

    clear(): void {
      hosts.length = 0;
    },
  };
}
