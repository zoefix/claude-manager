// A tab that shows what was said in a conversation nobody has open: read once from its end, with
// nothing started for it, and again once there may be more.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatStatus, ErrorCode } from '@/gen/proto';
import { DaemonError } from '@/ipc/errors';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { closeAgentTabs, openAgentTab } from './agentTabKit';
import { type PastProblem, pastOf } from './chatViewer';
import { FakeChatClient, settle } from './daemonTestKit';
import { reachPast, showEarlier } from './daemonWatch';
import { chatRef, DaemonLog, iso, SESSION, START_MS } from './fixtures/daemonLog';
import { toolBody, userBody } from './fixtures/messages';
import { showPast } from './pastView';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const HOUR_MS = 3_600_000;
const OLDER = 'hb.user-1';
const KEPT = { until: '2026-11-21T08:00:00Z' };
const OVER: ChatStatus = {
  state: 'finished',
  isLive: false,
  turnTokens: 0,
  cannotSend: 'notRunning',
};
const PAGE = {
  items: [{ id: 'u-a', order: 9_000_000, at: iso(START_MS), body: userBody('long ago') }],
};

let tabId = '';
let fake: FakeChatClient;

/** A tab opened to read the conversation; `patch` makes it one that ended some other way. */
function openTab(isPast = true): void {
  const { openTab: open, updateTab } = useTerminalStore.getState();
  tabId = open(5, 'claude', '/work', {
    chat: true,
    provider: 'codex',
    resume: SESSION,
    isPast,
  });
  updateTab(tabId, { phase: 'exited' });
}

/** What the daemon answers for a conversation that runs nowhere. */
function record(words: string | null, more: Record<string, unknown> = {}) {
  const log = new DaemonLog(chatRef(), 'record', 1);
  log.status = OVER;
  if (words !== null) log.add('user-1', userBody(words));
  return { ...log.opened(), ...more };
}

const show = () => showPast(tabId, fake as never, chatRef(), '/work');
const answer = (opened: unknown) => fake.watch.watching().push('opened', opened);
const fail = (code: ErrorCode) => fake.watch.end({ code, message: code });
const viewer = () => useChatStore.getState().viewers[tabId]?.viewer;
const chat = () => useChatStore.getState().chats[tabId];
const texts = () => (chat()?.items ?? []).map((item) => ('text' in item ? item.text : item.kind));

async function pass(ms: number): Promise<void> {
  vi.advanceTimersByTime(ms);
  await settle();
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  useChatStore.setState({ chats: {}, viewers: {} });
  fake = new FakeChatClient();
});

afterEach(() => {
  vi.useRealTimers();
  closeAgentTabs();
  forgetChat(tabId);
  useTerminalStore.getState().closeAll();
});

describe('a conversation opened to be read', () => {
  beforeEach(() => openTab());

  it('says at once that it is on its way, and is read once, with nothing started for it', () => {
    show();
    expect(chat()).toMatchObject({ phase: 'unavailable', pane: 'chat', isLoadingHistory: true });
    expect(fake.watch.params).toEqual({ chat: chatRef(), place: 'tab' });
    answer(record('hello'));
    expect(texts()).toEqual(['hello']);
    expect(chat()).toMatchObject({ phase: 'unavailable', isLoadingHistory: false });
    expect(fake.watch.isClosed).toBe(true);
    show();
    expect(fake.watches).toHaveLength(1);
    expect(fake.calls).toEqual([]);
  });

  it('shows nothing as going on, whatever it was in the middle of', () => {
    show();
    const log = new DaemonLog(chatRef(), 'record', 1);
    log.add('tool-1', toolBody('tool-1', 'Bash', 'command', { command: 'npm test' }));
    answer({ ...log.opened(), status: { ...OVER, state: 'replying', isLive: true } });
    expect(viewer()?.status.isLive).toBe(false);
    expect(viewer()?.entries[0]?.item.body).toMatchObject({ kind: 'tool', state: 'error' });
  });

  it('goes further back a page at a time', async () => {
    fake.answer('chat.items', () => PAGE);
    show();
    answer(record('hello', { earlier: OLDER }));
    expect(fake.sent('chat.items')).toEqual([]);
    showEarlier(tabId);
    await settle();
    expect(fake.sent('chat.items')).toEqual([{ chat: chatRef(), cursor: OLDER }]);
    expect(texts()).toEqual(['long ago', 'hello']);
    expect(fake.watches).toHaveLength(1);
  });

  it('is read afresh once when the daemon no longer knows the way back', async () => {
    let isForgotten = true;
    fake.answer('chat.items', () => {
      if (isForgotten) throw new DaemonError({ code: 'invalid_request', message: 'cursor' });
      return PAGE;
    });
    show();
    answer(record('hello', { earlier: 'o7' }));
    showEarlier(tabId);
    await settle();
    expect(fake.watches).toHaveLength(2);
    isForgotten = false;
    answer(record('hello', { earlier: OLDER }));
    await settle();
    expect(texts()).toEqual(['long ago', 'hello']);
  });

  it.each<[ErrorCode, PastProblem]>([
    ['instance_not_running', 'asleep'],
    ['codex_conversation_archived', 'gone'],
    ['codex_conversation_missing', 'gone'],
  ])('is not asked for again by itself after %s', async (code, problem) => {
    show();
    fail(code);
    expect(pastOf(viewer())).toBe(problem);
    show();
    await pass(HOUR_MS);
    expect(fake.watches).toHaveLength(1);
  });

  it('is asked for again while its account’s sandbox does not answer', async () => {
    show();
    fail('guest_unreachable');
    expect(pastOf(viewer())).toBe('waiting');
    await pass(1500);
    expect(fake.watches).toHaveLength(2);
    // Until the answer comes there is nothing to ask for.
    await pass(HOUR_MS);
    expect(fake.watches).toHaveLength(2);
    answer(record('hello'));
    expect(texts()).toEqual(['hello']);
    await pass(HOUR_MS);
    expect(fake.watches).toHaveLength(2);
  });

  it.each<[string, () => void]>([
    ['nobody ever spoke in it', () => fail('not_found')],
    ['nothing was in it', () => answer(record(null))],
  ])('never passes for a new one when %s', async (_why, comes) => {
    show();
    comes();
    expect(pastOf(viewer())).toBe('nothing');
    for (const wait of [1500, 3000, 6000]) {
      await pass(wait);
      comes();
    }
    expect(fake.watches).toHaveLength(4);
    await pass(HOUR_MS);
    expect(fake.watches).toHaveLength(4);
    showEarlier(tabId);
    expect(fake.watches).toHaveLength(5);
  });

  it('is said to be unreadable only the second time its answer cannot be read', async () => {
    show();
    answer({ kind: 'snapshot', chat: chatRef(), items: [], earlier: OLDER });
    expect(pastOf(viewer())).toBe('loading');
    await pass(1500);
    answer({ kind: 'snapshot' });
    expect(pastOf(viewer())).toBe('unread');
  });

  it('is let go of with its tab', () => {
    show();
    forgetChat(tabId);
    expect(fake.watch.isClosed).toBe(true);
    expect(viewer()).toBeUndefined();
  });
});

describe('the account running again', () => {
  beforeEach(() => openTab());

  it('has the conversation’s own record take the place of the kept copy', () => {
    show();
    answer(record('hello', { kept: KEPT }));
    expect(viewer()?.kept).toEqual(KEPT);
    reachPast(tabId);
    expect(texts()).toEqual(['hello']);
    answer(record('hello, and more since'));
    expect(texts()).toEqual(['hello, and more since']);
    expect(viewer()?.kept).toBeNull();
    reachPast(tabId);
    expect(fake.watches).toHaveLength(2);
  });

  it('leaves the kept copy where it is once the person has gone back in it', async () => {
    fake.answer('chat.items', () => PAGE);
    show();
    answer(record('hello', { kept: KEPT, earlier: OLDER }));
    showEarlier(tabId);
    await settle();
    reachPast(tabId);
    expect(fake.watches).toHaveLength(1);
    expect(texts()).toEqual(['long ago', 'hello']);
  });

  it('lets what was not kept be asked for', async () => {
    fake.answer('chat.items', () => {
      throw new DaemonError({ code: 'instance_not_running', message: 'stopped' });
    });
    show();
    answer(record('hello', { earlier: OLDER }));
    showEarlier(tabId);
    await settle();
    expect(pastOf(viewer())).toBe('ended');
    showEarlier(tabId);
    await settle();
    expect(fake.sent('chat.items')).toHaveLength(1);
    fake.answer('chat.items', () => PAGE);
    reachPast(tabId);
    showEarlier(tabId);
    await settle();
    expect(texts()).toEqual(['long ago', 'hello']);
  });

  it('brings a conversation none of which was kept', () => {
    show();
    fail('instance_not_running');
    reachPast(tabId);
    expect(pastOf(viewer())).toBe('loading');
    answer(record('hello'));
    expect(texts()).toEqual(['hello']);
  });

  it.each<[ErrorCode]>([['codex_conversation_archived'], ['codex_conversation_missing']])(
    'asks once more after %s, and goes on saying so until something comes',
    (code) => {
      show();
      fail(code);
      reachPast(tabId);
      expect(pastOf(viewer())).toBe('gone');
      fail(code);
      expect(pastOf(viewer())).toBe('gone');
      expect(fake.watches).toHaveLength(2);
    },
  );
});

describe('a tab whose conversation ended before the app was closed', () => {
  beforeEach(() => openTab(false));

  it.each<[ErrorCode]>([['not_found'], ['instance_not_running']])(
    'goes on telling how it ended after %s, which says no more',
    (code) => {
      show();
      expect(chat()).toBeUndefined();
      fail(code);
      expect(chat()).toBeUndefined();
      expect(fake.watches).toHaveLength(1);
      reachPast(tabId);
      answer(record('hello'));
      expect(texts()).toEqual(['hello']);
    },
  );

  it('shows what was said once that comes, over all the same', () => {
    show();
    answer(record('hello', { kept: KEPT }));
    expect(chat()).toMatchObject({ phase: 'unavailable', pane: 'chat' });
    expect(texts()).toEqual(['hello']);
    expect(viewer()?.kept).toEqual(KEPT);
  });

  it.each<[ErrorCode, string]>([
    ['codex_conversation_archived', 'archived'],
    ['codex_conversation_missing', 'missing'],
  ])('says what became of the conversation after %s', (code, why) => {
    show();
    fail(code);
    expect(pastOf(viewer())).toBe('gone');
    expect(viewer()?.status.cannotResume).toBe(why);
  });
});

it('leaves a conversation that runs in the tab to its own watch', async () => {
  const running = await openAgentTab('codex');
  showPast(running.id, running.fake as never, chatRef(), '/work');
  reachPast(running.id);
  expect(running.fake.watches).toHaveLength(1);
  expect(running.chat().phase).toBe('active');
});
