import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  applyChatHostEvent,
  chatHostOf,
  holdChatHost,
  releaseChatHost,
} from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { readDraft } from '../draft/draftStore';
import { linkOf } from './daemonLink';
import { startDaemonTab, watchDaemonHost } from './daemonStart';
import { isDaemonTab } from './daemonTabs';
import { FakeChatClient, freshHost, HELLO, settle } from './daemonTestKit';
import { CONTROLS, chatRef, DaemonLog, INSTANCE } from './fixtures/daemonLog';
import { assistantBody, userBody } from './fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => ({ cols: 132, rows: 41 }),
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const SLOT = 3;
type StartedLaunch = Parameters<typeof startDaemonTab>[3];
const tabs: string[] = [];

function openTab(options: Parameters<ReturnType<typeof useTerminalStore.getState>['openTab']>[3]) {
  const tabId = useTerminalStore.getState().openTab(SLOT, 'claude', '/work', {
    chat: true,
    ...options,
  });
  tabs.push(tabId);
  return tabId;
}

function client(): FakeChatClient {
  return new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chatHost.list', () => []);
}

const chat = (tabId: string) => useChatStore.getState().chats[tabId];

beforeEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
});

afterEach(() => {
  for (const tabId of tabs.splice(0)) {
    forgetChat(tabId);
    releaseChatHost(tabId);
    useTerminalStore.getState().closeTab(tabId);
  }
});

describe('starting a tab', () => {
  it('asks `chat.start` for the tab’s host, at the terminal’s size, in the tab’s mode', async () => {
    const fake = client();
    const tabId = openTab({ mode: 'acceptEdits' });
    expect(await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {})).toBe(true);
    const [start] = fake.sent('chat.start') as Record<string, unknown>[];
    expect(start).toMatchObject({
      instance: INSTANCE,
      folder: '/work',
      host: 'h1',
      mode: 'acceptEdits',
      effort: 'xhigh',
      size: { cols: 132, rows: 41 },
    });
    expect(start?.key).toMatch(/^start-[\w-]+$/);
    expect(String(start?.key).length).toBeLessThanOrEqual(64);
    expect(start).not.toHaveProperty('resume');
    expect(isDaemonTab(tabId)).toBe(true);
    expect(chatHostOf(tabId)).toMatchObject({ id: 'h1', engine: 'daemon', chat: chatRef() });
  });

  it('keeps what its host said before the start was answered', async () => {
    const tabId = openTab({});
    const host = freshHost('h1', INSTANCE);
    // Its account is refused within milliseconds.
    const over = {
      ...host,
      state: { kind: 'ended' as const, endedBy: 'exited' as const },
      engine: 'daemon' as const,
      chat: chatRef(),
    };
    const fake = client().answer('chat.start', () => {
      applyChatHostEvent({ event: 'chatHost.changed', data: over } as never);
      return { chat: chatRef(), host: 'h1' };
    });
    holdChatHost(tabId, host, fake as never);
    expect(await startDaemonTab(tabId, fake as never, host, {})).toBe(true);
    expect(chatHostOf(tabId)).toEqual(over);
  });

  it('takes a saved conversation up, or forks it, as the tab says', async () => {
    const fake = client();
    const tabId = openTab({ resume: '99999999-2222-4333-8444-555555555555', fork: true });
    const launch = { resume: '99999999-2222-4333-8444-555555555555', fork: true };
    await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), launch);
    expect(fake.sent('chat.start')[0]).toMatchObject({
      resume: { session: '99999999-2222-4333-8444-555555555555', isFork: true },
    });
  });

  it('says that the person takes a conversation over, to a daemon that knows of it', async () => {
    const session = '99999999-2222-4333-8444-555555555555';
    const resumed = async (capabilities: string[], launch: StartedLaunch) => {
      const fake = client().answer('chat.hello', () => ({ ...HELLO, capabilities }));
      const taken = { resume: session, ...launch };
      await startDaemonTab(openTab(taken), fake as never, freshHost('h1', INSTANCE), taken);
      return (fake.sent('chat.start')[0] as { resume?: unknown }).resume;
    };
    const { capabilities } = HELLO;
    const newer = [...capabilities, 'takeOver'];
    const takenUp = { session, isFork: false };
    expect(await resumed(newer, { takesOver: true })).toEqual({ ...takenUp, takeOver: true });
    expect(await resumed(newer, {})).toEqual(takenUp);
    // A fork writes nothing in it, and an older daemon would refuse what it doesn't know.
    const fork = { fork: true, takesOver: true };
    expect(await resumed(newer, fork)).toEqual({ session, isFork: true });
    expect(await resumed(capabilities, { takesOver: true })).toEqual(takenUp);
  });

  it('says that the person has a conversation back, but not of a copy of it', async () => {
    const session = '99999999-2222-4333-8444-555555555555';
    const resumed = async (launch: StartedLaunch) => {
      const fake = client();
      const taken = { resume: session, ...launch };
      await startDaemonTab(openTab(taken), fake as never, freshHost('h1', INSTANCE), taken);
      return (fake.sent('chat.start')[0] as { resume?: unknown }).resume;
    };
    const takenUp = { session, isFork: false };
    expect(await resumed({ unarchive: true })).toEqual({ ...takenUp, unarchive: true });
    expect(await resumed({ unarchive: false })).toEqual(takenUp);
    expect(await resumed({ unarchive: true, fork: true })).toEqual({ session, isFork: true });
  });

  it('shows the conversation once the first snapshot comes, in the chat pane', async () => {
    const fake = client();
    const tabId = openTab({});
    await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
    expect(fake.watch.params).toEqual({ chat: chatRef(), place: 'tab' });
    expect(chat(tabId)?.phase).toBe('starting');
    const log = new DaemonLog();
    log.add('user-1', userBody('hello'));
    log.add('assistant-2', assistantBody('hi there'));
    fake.watch.watching('main:tab').push('opened', log.opened());
    expect(chat(tabId)).toMatchObject({
      phase: 'active',
      pane: 'chat',
      sessionId: chatRef().session,
      model: CONTROLS.model,
    });
    expect(chat(tabId)?.items.map((item) => item.kind)).toEqual(['user', 'assistant']);
    expect(linkOf(tabId)?.viewer).toBe('main:tab');
    await settle();
    // What a session's view asks once it is up: its past sessions and its title, through `chat.ask`.
    const asked = fake.sent('chat.ask').map((params) => params as { question: { type: string } });
    expect(asked.map((params) => params.question.type)).toEqual(
      expect.arrayContaining(['list_sessions', 'read_title']),
    );
  });

  it('starts full access with its confirmation, and any worktree the tab was opened in', async () => {
    const fake = client();
    const tabId = openTab({ mode: 'bypass' });
    const worktree = { name: null, base: 'head' as const, setsBase: true, isExisting: false };
    expect(
      await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), { worktree }),
    ).toBe(true);
    expect(fake.sent('chat.start')[0]).toMatchObject({
      mode: 'bypass',
      confirmDangerous: true,
      worktreeStart: { base: 'head', setsBase: true },
    });
    expect(fake.sent('chat.start')[0]).not.toHaveProperty('worktreeStart.name');
    const named = openTab({});
    const existing = { name: 'feature', base: 'fresh' as const, setsBase: false, isExisting: true };
    await startDaemonTab(named, fake as never, freshHost('h2', INSTANCE), { worktree: existing });
    expect(fake.sent('chat.start')[1]).toMatchObject({
      worktreeStart: { name: 'feature', base: 'fresh', isExisting: true },
    });
    expect(fake.sent('chat.start')[1]).not.toHaveProperty('confirmDangerous');
  });

  it('starts at the effort the account’s own model takes, the nearest below the usual one', async () => {
    const offering = (efforts: string[]) =>
      client().answer('claude.models', () => ({
        instance: INSTANCE,
        engine: 'cli',
        defaultModel: 'claude-opus-6',
        models: [{ id: 'opus', label: 'Opus 6', model: 'claude-opus-6', efforts }],
      }));
    const effortFrom = async (efforts: string[], launch: StartedLaunch = {}) => {
      const fake = offering(efforts);
      await startDaemonTab(openTab(launch), fake as never, freshHost('h1', INSTANCE), launch);
      return (fake.sent('chat.start')[0] as { effort?: string }).effort;
    };
    expect(await effortFrom(['low', 'high', 'xhigh', 'ultra'])).toBe('xhigh');
    expect(await effortFrom(['low', 'high'])).toBe('high');
    expect(await effortFrom([])).toBeUndefined();
    // One taken up goes on with its own model, which only its Claude Code knows.
    const resume = '99999999-2222-4333-8444-555555555555';
    expect(await effortFrom(['low', 'high'], { resume })).toBe('xhigh');
  });

  it('starts with the engine the tab chose, and leaves the account’s to the daemon', async () => {
    const fake = client();
    await startDaemonTab(openTab({}), fake as never, freshHost('h1', INSTANCE), {});
    expect(fake.sent('chat.start')[0]).not.toHaveProperty('engine');
    const chosen = openTab({});
    useTerminalStore.getState().updateTab(chosen, { engine: 'desktop' });
    await startDaemonTab(chosen, fake as never, freshHost('h2', INSTANCE), {});
    expect(fake.sent('chat.start')[1]).toMatchObject({ engine: 'desktop' });
  });

  it('says why the daemon refused the start, and starts nothing', async () => {
    for (const refusal of ['unsupported', 'internal', 'busy']) {
      const error =
        refusal === 'unsupported'
          ? { code: 'invalid_request', message: 'no', params: { reason: 'unsupported' } }
          : { code: refusal, message: 'no' };
      const fake = new FakeChatClient().answer('chat.start', () => {
        throw error;
      });
      const tabId = openTab({});
      expect(await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {})).toEqual({
        error: expect.objectContaining({ code: error.code }),
      });
      expect(isDaemonTab(tabId)).toBe(false);
      expect(fake.watches).toEqual([]);
      expect(useChatStore.getState().viewers[tabId]).toBeUndefined();
    }
  });
});

describe('a tab put back', () => {
  it('watches the conversation its host names, after the last event it has', async () => {
    const fake = client().answer('chat.hello', () => HELLO);
    const tabId = openTab({});
    const host = { ...freshHost('h1', INSTANCE), engine: 'daemon' as const, chat: chatRef() };
    await watchDaemonHost(tabId, fake as never, host);
    const log = new DaemonLog();
    log.add('user-1', userBody('before the reload'));
    fake.watch.push('opened', log.opened());
    expect(chat(tabId)?.phase).toBe('active');
    // The connection dropped: the watch opens again after what it holds, not afresh.
    fake.connect('reconnecting');
    fake.watch.end({ code: 'disconnected', message: 'gone' });
    expect(fake.watches).toHaveLength(1);
    fake.connect('connected');
    expect(fake.watches).toHaveLength(2);
    expect(fake.watch.params).toEqual({
      chat: chatRef(),
      epoch: 'epoch1',
      after: log.next - 1,
      place: 'tab',
    });
    // Watching it again while it is watched opens nothing more.
    await watchDaemonHost(tabId, fake as never, host);
    expect(fake.watches).toHaveLength(2);
    expect(readDraft(tabId).text).toBe('');
  });
});
