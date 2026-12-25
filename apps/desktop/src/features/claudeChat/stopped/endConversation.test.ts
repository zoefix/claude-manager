import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatEndReason } from '@/gen/proto';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { showPane } from '../viewer/daemonChat';
import { startDaemonTab } from '../viewer/daemonStart';
import { FakeChatClient, freshHost, settle } from '../viewer/daemonTestKit';
import { showEarlier } from '../viewer/daemonWatch';
import {
  chatRef,
  DaemonLog,
  INSTANCE,
  iso,
  NEXT_SESSION,
  START_MS,
} from '../viewer/fixtures/daemonLog';
import { userBody } from '../viewer/fixtures/messages';
import { LIVES_ON_MS } from './endConversation';
import { isChatOver, isChatShown } from './endedChat';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const A_WHILE = LIVES_ON_MS * 20;
let tabId = '';
let fake: FakeChatClient;
let log: DaemonLog;

const chat = () => useChatStore.getState().chats[tabId];
const tab = () => useTerminalStore.getState().tabs[tabId] as TerminalTab;
const change = (patch: Partial<TerminalTab>) => useTerminalStore.getState().updateTab(tabId, patch);
const isShown = () => isChatShown(tab(), chat());
const isOver = () => isChatOver(tab(), chat());

function open(words?: string, earlier?: string) {
  log = new DaemonLog(chatRef());
  if (words) log.add('user-1', userBody(words));
  fake.watch.watching().push('opened', log.opened(200, earlier));
}

function end(reason: ChatEndReason) {
  log.ended(reason);
  fake.watch.push('events', log.batch());
}

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  useChatStore.setState({ chats: {}, viewers: {} });
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.items', () => ({ items: [] }));
  tabId = useTerminalStore.getState().openTab(5, 'claude', '/work', { chat: true });
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
  change({ phase: 'ready' });
});

afterEach(() => {
  vi.useRealTimers();
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
});

describe('a conversation whose session ends with it', () => {
  it.each<[string, () => void]>([
    [
      'the conversation’s end is heard first',
      () => {
        end('exited');
        expect(isShown()).toBe(true);
        vi.advanceTimersByTime(LIVES_ON_MS - 1);
        expect(isShown()).toBe(true);
        change({ phase: 'exited', exitCode: 0 });
      },
    ],
    [
      'the session’s end is heard first',
      () => {
        change({ phase: 'exited', exitCode: 0 });
        expect(isShown()).toBe(true);
        end('exited');
      },
    ],
    [
      'it was given up after it broke too often',
      () => {
        end('failed');
        change({ phase: 'exited', exitCode: 1 });
      },
    ],
  ])('never leaves the screen when %s', (_order, finish) => {
    open('first');
    finish();
    vi.advanceTimersByTime(A_WHILE);
    expect(isShown()).toBe(true);
    expect(isOver()).toBe(true);
  });

  it('is over at once when its account stops, however long its session takes to go', () => {
    open('first');
    change({ endedByStop: true });
    expect(isOver()).toBe(false);
    end('exited');
    expect(isOver()).toBe(true);
    vi.advanceTimersByTime(A_WHILE);
    expect(isShown()).toBe(true);
    change({ phase: 'exited', exitCode: 0 });
    expect(isShown()).toBe(true);
  });

  it('stays while its tab finds out what became of the session', () => {
    open('first');
    change({ phase: 'connecting', held: { kind: 'attaching' } });
    end('unknown');
    vi.advanceTimersByTime(A_WHILE);
    change({ phase: 'exited', held: { kind: 'ended', reason: 'daemon_restarted' } });
    expect(isShown()).toBe(true);
  });

  it('can still be left for the terminal’s last screen, and come back to', () => {
    open('first');
    end('exited');
    change({ phase: 'exited', exitCode: 0 });
    showPane(tabId, 'terminal');
    expect(isShown()).toBe(false);
    expect(isOver()).toBe(true);
    showPane(tabId, 'chat');
    expect(isShown()).toBe(true);
  });

  it('asks the daemon for nothing older', () => {
    open('first', 'o1');
    end('exited');
    showEarlier(tabId);
    expect(fake.sent('chat.items')).toEqual([]);
    expect(useChatStore.getState().viewers[tabId]?.viewer.pastProblem).toBe('ended');
  });
});

describe('a conversation with Codex that is over', () => {
  afterEach(closeAgentTabs);

  it('still goes back to what was said before, and shows nothing as going on', async () => {
    const over = await openAgentTab('codex');
    const page = {
      items: [{ id: 'u-a', order: 9_000_000, at: iso(START_MS), body: userBody('long ago') }],
    };
    over.fake.answer('chat.items', () => page);
    const ending = new DaemonLog(chatRef(), 'epoch2');
    ending.add('user-9', userBody('first'));
    ending.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
    over.fake.watch.push('opened', { ...ending.opened(200, 'o9'), provider: 'codex' });
    expect(over.chat().isRunning).toBe(true);
    ending.ended('exited');
    over.fake.watch.push('events', ending.batch());
    expect(over.chat()).toMatchObject({ phase: 'unavailable', isRunning: false });
    showEarlier(over.id);
    await settle();
    expect(over.fake.sent('chat.items')).toEqual([{ chat: chatRef(), cursor: 'o9' }]);
    const said = over.chat().items.map((item) => ('text' in item ? item.text : item.kind));
    expect(said).toEqual(['long ago', 'first']);
    // The conversation is read by asking alone: nothing of it is followed any more.
    expect(over.fake.watches.every(({ isClosed }) => isClosed)).toBe(true);
  });
});

describe('a conversation whose claude goes on without it', () => {
  it('gives way to the terminal, which is all there is to show', () => {
    open('first');
    end('failed');
    vi.advanceTimersByTime(LIVES_ON_MS);
    expect(chat()).toMatchObject({ phase: 'unavailable', pane: 'terminal' });
    showPane(tabId, 'chat');
    expect(chat()?.pane).toBe('terminal');
    // Once that claude has gone too, what was said can be read again.
    change({ phase: 'exited', exitCode: 0 });
    expect(isOver()).toBe(true);
    showPane(tabId, 'chat');
    expect(isShown()).toBe(true);
  });

  it('does so once the tab is back at its session', () => {
    open('first');
    change({ phase: 'connecting', held: { kind: 'attaching' } });
    end('failed');
    vi.advanceTimersByTime(A_WHILE);
    expect(chat()?.pane).toBe('chat');
    change({ phase: 'ready', held: undefined });
    vi.advanceTimersByTime(LIVES_ON_MS);
    expect(chat()?.pane).toBe('terminal');
  });

  it('gives way at once when nothing was said in it', () => {
    open();
    end('failed');
    expect(chat()).toMatchObject({ phase: 'unavailable', pane: 'terminal' });
  });
});

describe('a conversation that began in the tab since', () => {
  it('is left alone', async () => {
    open('first');
    end('failed');
    const next = chatRef(NEXT_SESSION);
    fake.answer('chat.start', () => ({ chat: next, host: 'h2' }));
    await startDaemonTab(tabId, fake as never, freshHost('h2', INSTANCE), {});
    const began = new DaemonLog(next, 'epoch2');
    began.add('user-1', userBody('again'));
    fake.watch.watching().push('opened', began.opened());
    vi.advanceTimersByTime(A_WHILE);
    expect(chat()).toMatchObject({ phase: 'active', pane: 'chat' });
  });
});
