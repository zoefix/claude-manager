// What a person can do in a conversation with Codex, as it reaches the daemon.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DesktopAction } from '@/gen/proto';
import type { ChatHost } from '@/ipc/types';
import { toastQueue } from '@/ui/Toast';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { sendDraft } from '../composerSend';
import { readDraft, setDraftText } from '../draft/draftStore';
import { switchTier } from '../sessionModes';
import { takeBackAll, tellNow } from './daemonQueue';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost, HELLO } from './daemonTestKit';
import { chatRef, DaemonLog, INSTANCE } from './fixtures/daemonLog';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

let tabId = '';
let fake: FakeChatClient;
let log: DaemonLog;

const desktopActions = () =>
  (fake.sent('chat.desktopCommand') as { action: DesktopAction }[]).map(({ action }) => action);

const sent = () =>
  (fake.sent('chat.command') as { action: Record<string, unknown> }[]).map(({ action }) => action);
const notOffered = () => {
  throw { code: 'invalid_request', message: 'not offered', params: { reason: 'notOffered' } };
};
/** What waits in it, as the daemon says. */
const holds = (...queue: { id: string; stage?: 'handed' | 'waiting' }[]) => {
  const entry = { text: 'words', images: [], isFailed: false };
  log.setQueue(queue.map((one) => ({ ...entry, key: `key-${one.id}`, ...one })));
  fake.watch.push('events', log.batch());
};

beforeEach(async () => {
  toastQueue.clear();
  useChatStore.setState({ chats: {}, viewers: {} });
  fake = new FakeChatClient()
    .answer('chat.hello', () => ({ ...HELLO, capabilities: [...HELLO.capabilities, 'codex'] }))
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.command', () => ({ outcome: 'done' }))
    .answer('chat.desktopCommand', () => null);
  tabId = useTerminalStore
    .getState()
    .openTab(4, 'claude', '/work', { chat: true, provider: 'codex' });
  const host: ChatHost = { ...freshHost('h1', INSTANCE), provider: 'codex' };
  await startDaemonTab(tabId, fake as never, host, {});
  log = new DaemonLog();
  fake.watch.watching('main:tab').push('opened', log.opened());
});

afterEach(() => {
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeAll();
});

describe('another speed', () => {
  it('is set once the daemon took it, during a turn too', async () => {
    log.setStatus({ state: 'replying' });
    fake.watch.push('events', log.batch());
    expect(await switchTier(tabId, 'priority')).toEqual({ status: 'done' });
    expect(desktopActions()).toEqual([{ kind: 'setTier', tier: 'priority' }]);
  });

  it('is not when the daemon would not have it', async () => {
    fake.answer('chat.desktopCommand', notOffered);
    expect(await switchTier(tabId, 'priority')).toEqual({ status: 'failed', refusal: null });
  });
});

describe('what is said while it works', () => {
  it('goes to its next step, with its photos and files, when that is asked for', async () => {
    setDraftText(tabId, 'and the tests');
    fake.answer('chat.command', () => ({ outcome: 'queued', position: 1 }));
    expect(await sendDraft(tabId, { isTold: true })).toBe('queued');
    expect(sent()).toEqual([{ kind: 'send', text: 'and the tests', images: [], when: 'nextStep' }]);
  });

  it('is told as it waits, and stays where it was when the daemon would not', async () => {
    holds({ id: 'one' });
    await tellNow(tabId);
    expect(desktopActions()).toEqual([{ kind: 'tellNow' }]);
    expect(toastQueue.visibleToasts).toEqual([]);
    fake.answer('chat.desktopCommand', notOffered);
    await tellNow(tabId);
    expect(toastQueue.visibleToasts.map(({ content }) => content.title)).toEqual([
      '沒能告訴它，訊息還在等待',
    ]);
    expect(useChatStore.getState().chats[tabId]?.waiting).toHaveLength(1);
  });

  it('comes back to the box only while Codex does not have it', () => {
    holds({ id: 'one', stage: 'handed' }, { id: 'two', stage: 'waiting' }, { id: 'three' });
    expect(takeBackAll(tabId)).toBe(2);
    expect(sent().map(({ entry }) => entry)).toEqual(['two', 'three']);
  });

  it('comes back with its photos, and a word for one that is gone', async () => {
    const photo = { mediaType: 'image/png' as const, bytes: 3, thumbnail: 'AAAA' };
    const images = ['one', 'two'].map((id) => ({ ...photo, id }));
    fake
      .answer('chat.command', () => ({ outcome: 'withdrawn', text: 'look', images }))
      .answer('chat.image', (params) => {
        if ((params as { image: string }).image === 'one') throw new Error('gone');
        return { mediaType: 'image/png', data: btoa('png') };
      });
    log.setQueue([{ id: 'q1', key: 'key-q1', text: 'look', images, isFailed: false }]);
    fake.watch.push('events', log.batch());
    expect(takeBackAll(tabId)).toBe(1);
    await vi.waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(1));
    expect(toastQueue.visibleToasts[0]?.content.title).toBe('有 1 張相片沒能取回，請重新加入。');
    expect(readDraft(tabId)).toMatchObject({ text: 'look', images: [{ ext: 'png' }] });
  });
});
