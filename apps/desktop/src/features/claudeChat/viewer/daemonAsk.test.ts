import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { DaemonError } from '@/ipc/errors';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { savedImage } from '../history/useSavedImages';
import { askOnTab } from './daemonAsk';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost } from './daemonTestKit';
import { chatRef, DaemonLog, INSTANCE } from './fixtures/daemonLog';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const BEFORE = '99999999-2222-4333-8444-555555555555';
const TURN = '88888888-2222-4333-8444-555555555555';
const STAND_IN = chatRef('aaaaaaaa-2222-4333-8444-555555555555');
const OWN = chatRef('bbbbbbbb-2222-4333-8444-555555555555');

const early = () =>
  new DaemonError({ code: 'busy', message: 'not running', params: { reason: 'notReady' } });
const PICTURE = [
  { type: 'history_image_chunk', data: btoa('png') },
  { type: 'history_image_end', chunks: 1, mediaType: 'image/png' },
];

let tabId = '';
let fake: FakeChatClient;
/** Each test asks for pictures of its own: those of another are remembered. */
let session = '';
let tests = 0;

interface Asked {
  chat: { session: string };
  question: { type: string; id?: string; ref?: string; index?: number };
}
const asked = (type: string) =>
  (fake.sent('chat.ask') as Asked[]).filter(({ question }) => question.type === type);

beforeEach(async () => {
  vi.useFakeTimers();
  tests += 1;
  session = `${tests}${BEFORE.slice(1)}`;
  useChatStore.setState({ chats: {}, viewers: {} });
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: STAND_IN, host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }));
  tabId = useTerminalStore.getState().openTab(4, 'claude', '/work', { chat: true });
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
  fake.watch.watching('main:tab').push('opened', new DaemonLog(STAND_IN).opened());
});

afterEach(() => {
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
  vi.useRealTimers();
});

/** Asks for a picture of the conversation the tab goes back in; what came of it by then. */
function reading() {
  const read: { picture?: Blob | null } = {};
  void savedImage(tabId, { session, ref: TURN, count: 1 }, 0).then((picture) => {
    read.picture = picture;
  });
  return read;
}

describe('a picture a new conversation goes back to', () => {
  it('is asked for until the conversation, shown already, is up', async () => {
    let isUp = false;
    fake.answer('chat.ask', () => {
      if (!isUp) throw early();
      return { replies: PICTURE };
    });
    const read = reading();
    await vi.advanceTimersByTimeAsync(3000);
    expect(read).toEqual({});
    // Named by its agent meanwhile, it is asked under that name.
    fake.watch.push('followed', { previous: STAND_IN, chat: OWN });
    isUp = true;
    await vi.advanceTimersByTimeAsync(1000);
    expect(await read.picture?.text()).toBe('png');
    const last = asked('read_image').at(-1);
    expect(last?.chat.session).toBe(OWN.session);
    expect(last?.question).toEqual({ type: 'read_image', id: session, ref: TURN, index: 0 });
    const times = asked('read_image').length;
    await vi.advanceTimersByTimeAsync(5000);
    expect(asked('read_image')).toHaveLength(times);
  });

  it('is given up when the conversation does not come up, or has nothing of it', async () => {
    fake.answer('chat.ask', () => {
      throw early();
    });
    const late = reading();
    await vi.advanceTimersByTimeAsync(20_000);
    expect(late).toEqual({});
    await vi.advanceTimersByTimeAsync(10_000);
    expect(late).toEqual({ picture: null });
    const times = asked('read_image').length;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(asked('read_image')).toHaveLength(times);

    fake.answer('chat.ask', () => ({ replies: [{ type: 'history_failed' }] }));
    const gone = reading();
    await vi.advanceTimersByTimeAsync(0);
    expect(gone).toEqual({ picture: null });
    expect(asked('read_image')).toHaveLength(times + 1);
  });

  it('is no longer asked for once the daemon has another reason, nor is any other question', async () => {
    fake.answer('chat.ask', () => {
      throw new DaemonError({ code: 'not_found', message: 'gone', params: {} });
    });
    const read = reading();
    await vi.advanceTimersByTimeAsync(0);
    expect(read).toEqual({ picture: null });
    await vi.advanceTimersByTimeAsync(5000);
    expect(asked('read_image')).toHaveLength(1);

    fake.answer('chat.ask', () => {
      throw early();
    });
    askOnTab(tabId, { type: 'list_files', requestId: 'f-1', query: '', limit: 10 });
    await vi.advanceTimersByTimeAsync(5000);
    expect(asked('list_files')).toHaveLength(1);
  });
});
