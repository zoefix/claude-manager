// A tab whose conversation ended, started again: what the daemon kept of it is taken up from the
// host it ran in, which ends after that.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatHostOf, holdChatHost, resetChatHosts } from '@/features/terminal/chatHosts';
import { resetHostRecords } from '@/features/terminal/hostRecord';
import { closeTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { DaemonError } from '@/ipc/errors';
import type { ChatHost, ErrorCode, Provider } from '@/ipc/types';
import { detach } from './chatRoute';
import { restartTab, startTab } from './chatStart';
import { useChatStore } from './chatStore';
import { forgetChat } from './chatTabs';
import { FakeChatClient, freshHost, settle } from './viewer/daemonTestKit';
import { chatRef, INSTANCE, NEXT_SESSION, SESSION } from './viewer/fixtures/daemonLog';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  connectTerminal: vi.fn(),
  reconnectTerminal: vi.fn(),
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
}));

const PROGRAM = { kind: 'claude', cwd: '/work' } as const;
const TAKEN_UP = { session: SESSION, isFork: false };

/** Where the tab's conversation ran until the background service restarted. */
const ENDED: ChatHost = {
  ...freshHost('h-old', INSTANCE),
  state: { kind: 'ended', endedBy: 'daemon_restarted' },
  engine: 'daemon',
  chat: chatRef(),
};

let fake: FakeChatClient;
/** Those the background service has. */
let hosts: ChatHost[] = [];
let tabId = '';

const target = () => ({
  client: fake as never,
  instance: INSTANCE,
  appVersion: '0.1.0',
  openLink: vi.fn(),
  copyText: vi.fn(),
  copyFromLinux: vi.fn(),
});

function tab() {
  const opened = useTerminalStore.getState().tabs[tabId];
  if (!opened) throw new Error('no tab');
  return opened;
}

/** The same moments after its `claude` ended: its bridge has yet to. */
const ENDING = {
  ...ENDED,
  state: { kind: 'live' },
  terminal: { state: { kind: 'exited' } },
} as ChatHost;

/** Opens the tab on what ran in `host`. */
function open(
  options: { resume?: string; fork?: boolean; provider?: Provider },
  host: ChatHost | null,
) {
  tabId = useTerminalStore.getState().openTab(7, 'claude', '/work', { chat: true, ...options });
  if (!host) return;
  holdChatHost(tabId, host, fake as never);
  useTerminalStore.getState().updateTab(tabId, { phase: 'exited' });
}

const starts = () => fake.sent('chat.start') as { host: string; resume?: unknown }[];
/** The start and what ended, in the order they were asked for. */
const order = () =>
  fake.calls.flatMap(({ method, params }) => {
    if (method === 'chat.start') return ['start'];
    return method === 'chatHost.end' ? [`end ${(params as { host: string }).host}`] : [];
  });

beforeEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
  hosts = [ENDED];
  fake = new FakeChatClient()
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h-1' }))
    .answer('chatHost.list', () => hosts)
    .answer('chatHost.end', () => null)
    .answer('chatHost.update', (params) => {
      const { host, revision } = params as { host: string; revision: number };
      return { ...hosts.find(({ id }) => id === host), revision: revision + 1 };
    })
    .answer('chatHost.create', () => {
      const made = freshHost(`h-${hosts.length}`, INSTANCE);
      hosts.push(made);
      return made;
    })
    .answer('claude.models', () => ({
      instance: INSTANCE,
      engine: 'cli',
      defaultModel: 'claude-opus-6',
      models: [{ id: 'opus', label: 'Opus 6', model: 'claude-opus-6', efforts: ['low', 'high'] }],
    }));
});

afterEach(() => {
  forgetChat(tabId);
  useTerminalStore.getState().closeAll();
  resetHostRecords();
  resetChatHosts();
});

describe('a tab in which nothing was said', () => {
  it('goes on by itself with the conversation the daemon kept, at an effort its model takes', async () => {
    open({}, ENDED);
    await restartTab(tab(), target(), PROGRAM);
    expect(starts()).toEqual([
      expect.objectContaining({ host: 'h-1', folder: '/work', effort: 'high', resume: TAKEN_UP }),
    ]);
    expect(tab().phase).not.toBe('failed');
    await expect.poll(order).toEqual(['start', 'end h-old']);
  });

  it('starts a new one where nothing ran before', async () => {
    open({}, null);
    await startTab(tab(), target(), {});
    expect(starts()).toHaveLength(1);
    expect(starts()[0]).not.toHaveProperty('resume');
  });

  it('starts a new one where the daemon ran none before', async () => {
    const apps: ChatHost = { ...ENDED, engine: 'app', chat: null };
    hosts = [apps];
    open({}, apps);
    await restartTab(tab(), target(), PROGRAM);
    expect(starts()).toHaveLength(1);
    expect(starts()[0]).not.toHaveProperty('resume');
    await expect.poll(order).toEqual(['start', 'end h-old']);
  });
});

describe('a tab in which something was said', () => {
  it('takes its conversation up before the host it ran in ends', async () => {
    open({ resume: SESSION }, ENDED);
    await restartTab(tab(), target(), PROGRAM);
    expect(starts()).toEqual([
      expect.objectContaining({ host: 'h-1', effort: 'xhigh', resume: TAKEN_UP }),
    ]);
    await expect.poll(order).toEqual(['start', 'end h-old']);
  });

  it('does so too while that host still ends', async () => {
    hosts = [ENDING];
    open({ resume: SESSION }, ENDING);
    await restartTab(tab(), target(), PROGRAM);
    expect(starts()).toEqual([expect.objectContaining({ host: 'h-1', resume: TAKEN_UP })]);
    await expect.poll(order).toEqual(['start', 'end h-old']);
  });
});

it('joins its conversation where it runs now, though no host can be made any more', async () => {
  const { terminal } = ENDING;
  const elsewhere = {
    ...ENDING,
    id: 'h-other',
    terminal: { ...terminal, state: { kind: 'running' } },
  };
  hosts = [ENDED, elsewhere as ChatHost];
  fake.answer('chatHost.create', () => {
    throw new DaemonError({ code: 'chat_limit_reached', message: 'full' });
  });
  open({ resume: SESSION }, ENDED);
  await restartTab(tab(), target(), PROGRAM);
  expect(chatHostOf(tabId)?.id).toBe('h-other');
  expect(tab().phase).not.toBe('failed');
  await expect.poll(order).toEqual(['end h-old']);
});

describe('a conversation whose tab closed with a worktree to remove', () => {
  /** Its `claude` was told to end, and has yet to. */
  const GOING = { ...ENDING, terminal: { state: { kind: 'running' } } } as ChatHost;
  let removed = () => {};

  beforeEach(async () => {
    hosts = [GOING];
    fake.answer('chatHost.end', (params) => {
      hosts = hosts.filter(({ id }) => id !== (params as { host: string }).host);
      return null;
    });
    open({ resume: SESSION }, null);
    await startTab(tab(), target(), { resume: SESSION });
    expect(chatHostOf(tabId)?.id).toBe('h-old');
    const bridge = detach(tabId);
    removed = () => bridge?.close();
    closeTab(tabId);
    forgetChat(tabId);
  });

  it('starts again, opened at once, only when that is done, and never joins what is ending', async () => {
    open({ resume: SESSION }, null);
    const started = startTab(tab(), target(), { resume: SESSION });
    await settle(20);
    expect(chatHostOf(tabId)).toBeNull();
    // Its `claude` is gone by now, and the worktree still going.
    hosts = [ENDING];
    await settle(20);
    expect(order()).toEqual([]);
    expect(tab().phase).toBe('connecting');
    removed();
    await started;
    expect(order()).toEqual(['end h-old', 'start']);
    expect(starts()).toEqual([expect.objectContaining({ resume: TAKEN_UP })]);
    expect(tab().phase).not.toBe('failed');
  });

  it('starts nothing for a tab closed again meanwhile', async () => {
    open({ resume: SESSION }, null);
    const started = startTab(tab(), target(), { resume: SESSION });
    closeTab(tabId);
    removed();
    await started;
    expect(order()).toEqual(['end h-old']);
    expect(fake.sent('chatHost.create')).toEqual([]);
  });

  it('keeps no other conversation waiting', async () => {
    fake.answer('chat.start', () => ({ chat: chatRef(NEXT_SESSION), host: 'h-1' }));
    open({ resume: NEXT_SESSION }, null);
    await startTab(tab(), target(), { resume: NEXT_SESSION });
    expect(order()).toEqual(['start']);
    removed();
    await expect.poll(order).toEqual(['start', 'end h-old']);
  });
});

it('keeps the host it ran in for the next try when the start is refused', async () => {
  let isRefused = true;
  fake.answer('chat.start', () => {
    if (isRefused) throw new DaemonError({ code: 'busy', message: 'no' });
    return { chat: chatRef(), host: 'h-1' };
  });
  open({}, ENDED);
  await restartTab(tab(), target(), PROGRAM);
  expect(tab()).toMatchObject({ phase: 'failed', error: { code: 'busy' } });
  await settle();
  expect(order()).toEqual(['start']);
  isRefused = false;
  await restartTab(tab(), target(), PROGRAM);
  expect(starts().map(({ resume }) => resume)).toEqual([TAKEN_UP, TAKEN_UP]);
  await expect.poll(order).toEqual(['start', 'start', 'end h-old']);
});

describe('a conversation Codex will not go on with', () => {
  const viewer = () => useChatStore.getState().viewers[tabId]?.viewer;
  const refuse = (code: ErrorCode) =>
    fake.answer('chat.start', () => {
      throw new DaemonError({ code, message: code });
    });

  beforeEach(() => {
    hosts = [];
    fake.answer('chatHost.create', () => {
      const made: ChatHost = { ...freshHost(`h-${hosts.length}`, INSTANCE), provider: 'codex' };
      hosts.push(made);
      return made;
    });
  });

  it.each([
    ['codex_conversation_archived', 'archived'],
    ['codex_conversation_missing', 'missing'],
  ] as const)('is there to read after %s, and nothing new begins in its place', async (...told) => {
    const [code, why] = told;
    refuse(code);
    open({ resume: SESSION, provider: 'codex' }, null);
    await startTab(tab(), target(), { resume: SESSION });
    expect(tab()).toMatchObject({ phase: 'exited', isPast: true, error: null, resume: SESSION });
    expect(viewer()).toMatchObject({ chat: chatRef(), status: { cannotResume: why } });
    expect(useChatStore.getState().chats[tabId]).toMatchObject({
      phase: 'unavailable',
      pane: 'chat',
    });
    expect(starts().map(({ resume }) => resume)).toEqual([TAKEN_UP]);
  });

  it('comes back only once the person says so in its tab', async () => {
    refuse('codex_conversation_archived');
    open({ resume: SESSION, provider: 'codex' }, null);
    await startTab(tab(), target(), { resume: SESSION });
    fake.answer('chat.start', () => ({ chat: chatRef(), host: 'h-0' }));
    await restartTab(tab(), target(), PROGRAM);
    const asked = starts().map(({ resume }) => resume);
    expect(asked).toEqual([TAKEN_UP, { ...TAKEN_UP, unarchive: true }]);
    expect(viewer()?.status.cannotResume).toBeUndefined();
  });

  it.each<[string, { fork?: boolean }, ErrorCode]>([
    ['a copy of it could not be made', { fork: true }, 'codex_conversation_missing'],
    ['something else is in the way', {}, 'codex_signed_out'],
  ])('says only why it could not start when %s', async (_why, more, code) => {
    refuse(code);
    open({ resume: SESSION, provider: 'codex', ...more }, null);
    await startTab(tab(), target(), { resume: SESSION, ...more });
    expect(tab()).toMatchObject({ phase: 'failed', error: { code } });
    expect(tab()).not.toHaveProperty('isPast');
    expect(viewer()).toBeUndefined();
  });
});
