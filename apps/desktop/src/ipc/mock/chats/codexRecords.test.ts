// The conversations with Codex that no tab runs, on the mock daemon: listed, read without anything
// started for it, copied, and gone on with, unless Codex has them no more.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatItem, ChatRef, StartChat } from '@/gen/proto';
import { toApiError } from '../../errors';
import { personalConversation } from '../conversationIndex';
import { ids } from '../fixtures';
import { createMockConnection, type MockConnection } from '../index';
import { NEWEST_PAGE } from './tabPast';
import { APP, command, openTab, send, TabWatch } from './tabTestKit';

/** One of the samples, which nobody has open. */
const SAVED: ChatRef = { instance: ids.personal, session: personalConversation(10) };
const FIRST = '登入逾時的時候只寫「出錯了」，要說清楚原因';
const SECOND = '改好以後長這樣，和設計稿比一下';
const THIRD = '還有哪些地方會動到登入？分頭找人看一下';
const FOURTH = '好，按鈕的字改成 14 px';

let connection: MockConnection;

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  await vi.advanceTimersByTimeAsync(0);
  connection.scenarios.codex.play(2, 'signedIn');
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);
const refusalOf = (promise: Promise<unknown>) =>
  promise.then(
    () => null,
    (error: unknown) => toApiError(error),
  );

/** What was asked for, given the time that reading a record takes. */
async function soon<T>(asked: Promise<T>): Promise<T> {
  asked.catch(() => {});
  await pass(2000);
  return asked;
}

const pageOf = (chat: ChatRef, cursor: string) =>
  soon(connection.client.call('chat.items', { chat, cursor }));

async function watched(chat: ChatRef) {
  const watch = new TabWatch(connection, chat);
  await pass(2000);
  return watch;
}

async function readyTab(options: Partial<StartChat> = {}) {
  const tab = await openTab(connection, {
    instance: ids.personal,
    provider: 'codex',
    ...options,
  });
  const watch = new TabWatch(connection, tab.chat);
  await pass(1000);
  const chat = watch.followed ?? tab.chat;
  return {
    host: tab.host,
    chat,
    watch,
    say: async (words: string) => {
      await command(connection, chat, send(words));
      await pass(10_000);
    },
    ask: async (question: object) => {
      const asked = connection.client.call('chat.ask', { chat, question: question as never });
      return (await soon(asked)).replies[0];
    },
  };
}

type ReadyTab = Awaited<ReturnType<typeof readyTab>>;

const goOn = (more: { isFork?: boolean; unarchive?: boolean } = {}) =>
  readyTab({ resume: { session: SAVED.session, isFork: false, ...more } });
const close = ({ host }: ReadyTab) => connection.client.call('chatHost.end', { host });
const hostOf = async ({ host }: ReadyTab) =>
  (await connection.client.call('chatHost.list', {})).find(({ id }) => id === host);

async function stopAccount() {
  const stopping = connection.chatHosts.stopAccounts([ids.personal]);
  await pass(500);
  await stopping;
}

const isStopped = async () => {
  const { status } = await connection.client.call('instance.get', { instance: ids.personal });
  return status.state.kind === 'stopped';
};

/** The account's conversations with Codex, as the sidebar is given them. */
async function listed() {
  const index = await connection.client.call('conversations.index', { instance: ids.personal });
  return index.conversations.filter(({ provider }) => provider === 'codex');
}

const wordsOf = (items: readonly ChatItem[]) =>
  items.flatMap(({ body }) => (body.kind === 'user' ? [body.text] : []));

/** The place of the turn that `words` began. */
function placeOf(items: readonly ChatItem[], words: string): string {
  const bodies = items.map(({ body }) => body);
  const found = bodies.find((body) => body.kind === 'user' && body.text === words);
  return (found?.kind === 'user' && found.ref) || '';
}

describe('a conversation with Codex once its tab is closed', () => {
  it('is in the list where something was said in it, and reads as it was said', async () => {
    const before = await listed();
    await close(await readyTab());
    expect(await listed()).toEqual(before);

    const tab = await readyTab();
    await tab.say('hello');
    expect((await listed())[0]).toMatchObject({
      session: tab.chat.session,
      project: APP,
      prompt: 'hello',
      isOpen: false,
    });
    const said = tab.watch.shown();
    await close(tab);
    const again = await watched(tab.chat);
    expect(again.shown()).toEqual(said);
    expect(again.status).toEqual({
      state: 'finished',
      isLive: false,
      turnTokens: 0,
      cannotSend: 'notRunning',
    });
    expect(again.kept).toBeUndefined();
  });

  it('keeps its place in the list when it was gone on with and nothing was said', async () => {
    const before = await listed();
    const tab = await goOn();
    await pass(60_000);
    await close(tab);
    expect(await listed()).toEqual(before);
  });

  it('keeps what was said before it was gone on with, for its tab and after it', async () => {
    const tab = await goOn();
    expect(tab.watch.earlier).toBe(NEWEST_PAGE);
    await tab.say('hello');
    const before = await pageOf(tab.chat, NEWEST_PAGE);
    expect(wordsOf(before.items)).toEqual([THIRD, FOURTH]);
    await close(tab);
    expect(await pageOf(tab.chat, NEWEST_PAGE)).toEqual(before);

    const again = await watched(tab.chat);
    expect(wordsOf(again.items)).toEqual([FOURTH, 'hello']);
    const older = await pageOf(tab.chat, again.earlier ?? '');
    expect(wordsOf(older.items)).toEqual([SECOND, THIRD]);
    // Under the name it had there.
    expect((await listed())[0]).toMatchObject({
      session: SAVED.session,
      title: '登入逾時的錯誤訊息',
      prompt: '登入逾時的時候要說清楚原因',
    });
  });

  it('is found by whoever takes it up for Claude’s, and refused', async () => {
    const resume = { session: SAVED.session, isFork: false };
    const mixed = openTab(connection, { instance: ids.personal, resume });
    expect(await refusalOf(mixed)).toMatchObject({ code: 'conflict' });
  });
});

describe('a conversation with Codex that nobody has open', () => {
  it('is read a page at a time from its end', async () => {
    const newest = await watched(SAVED);
    expect(wordsOf(newest.items)).toEqual([THIRD, FOURTH]);
    const older = await pageOf(SAVED, newest.earlier ?? '');
    expect(wordsOf(older.items)).toEqual([FIRST, SECOND]);
    expect(older.earlier).toBeUndefined();
    expect(await pageOf(SAVED, 'hb.nobody')).toEqual({ items: [] });
    expect(await refusalOf(pageOf(SAVED, 'o7'))).toMatchObject({ code: 'invalid_request' });
    const unknown = { instance: ids.personal, session: crypto.randomUUID() };
    expect(await refusalOf(pageOf(unknown, NEWEST_PAGE))).toMatchObject({ code: 'not_found' });
    expect((await watched(unknown)).endedWith).toMatchObject({ code: 'not_found' });
  });

  it('is read out of what this computer kept while its account is stopped', async () => {
    const until = (await listed()).find(({ session }) => session === SAVED.session)?.updatedAt;
    await stopAccount();
    const newest = await watched(SAVED);
    expect(wordsOf(newest.items)).toEqual([THIRD, FOURTH]);
    expect(newest.kept).toEqual({ until });
    const older = await pageOf(SAVED, newest.earlier ?? '');
    expect(wordsOf(older.items)).toEqual([FIRST, SECOND]);
    expect(older.kept).toEqual({ until });
    // Nothing was started for it.
    expect(await isStopped()).toBe(true);
    expect(await connection.client.call('chatHost.list', {})).toEqual([]);
  });

  it('keeps back what this computer did not keep until its account runs', async () => {
    connection.scenarios.codex.pastIs('cut');
    expect((await watched(SAVED)).kept).toBeUndefined();
    await stopAccount();
    const newest = await watched(SAVED);
    expect(newest.kept).toMatchObject({ isCut: true });
    const stopped = { code: 'instance_not_running', params: { account: 'claude2' } };
    expect(await refusalOf(pageOf(SAVED, newest.earlier ?? ''))).toMatchObject(stopped);

    connection.scenarios.codex.pastIs('unkept');
    const nothing = await watched(SAVED);
    expect(nothing.endedWith).toMatchObject(stopped);
    expect(nothing.items).toEqual([]);
  });

  it('ends its watch with the connection, and says nothing more', async () => {
    const watch = new TabWatch(connection, SAVED);
    await pass(500);
    connection.chatHosts.breakConnection(10);
    expect(watch.endedWith).toMatchObject({ code: 'disconnected' });
    await pass(3000);
    expect(watch.items).toEqual([]);
  });
});

describe('a conversation that Codex took off its list, or has no more', () => {
  it('is still read, and goes on once it is brought back', async () => {
    connection.scenarios.codex.pastIs('archived');
    const kept = await watched(SAVED);
    expect(wordsOf(kept.items)).toEqual([THIRD, FOURTH]);
    expect(kept.status).toMatchObject({ state: 'finished', cannotResume: 'archived' });
    // Codex still has it in its own history.
    expect(kept.kept).toBeUndefined();

    const refused = await goOn();
    expect(await hostOf(refused)).toMatchObject({
      state: { kind: 'ended' },
      bridge: { state: { kind: 'failed', error: { code: 'codex_conversation_archived' } } },
    });
    const back = await goOn({ unarchive: true });
    expect(await hostOf(back)).toMatchObject({ state: { kind: 'live' } });
    await back.say('hello');
    await close(back);
    const again = await watched(SAVED);
    expect(again.status?.cannotResume).toBeUndefined();
    expect(wordsOf(again.items)).toEqual([FOURTH, 'hello']);
    expect(await hostOf(await goOn())).toMatchObject({ state: { kind: 'live' } });
  });

  it.each(['archived', 'missing'] as const)(
    'is said to be %s with what this computer kept of it, too',
    async (cannotResume) => {
      connection.scenarios.codex.pastIs(cannotResume);
      await stopAccount();
      const kept = await watched(SAVED);
      expect(wordsOf(kept.items)).toEqual([THIRD, FOURTH]);
      expect(kept.status).toMatchObject({ state: 'finished', cannotResume });
      expect(kept.kept).toEqual({ until: expect.any(String) });
    },
  );

  it('is read, and never gone on with, once it is gone altogether', async () => {
    connection.scenarios.codex.pastIs('missing');
    const kept = await watched(SAVED);
    expect(wordsOf(kept.items)).toEqual([THIRD, FOURTH]);
    expect(kept.status?.cannotResume).toBe('missing');
    expect(kept.kept).toBeDefined();
    for (const unarchive of [false, true]) {
      expect(await hostOf(await goOn({ unarchive }))).toMatchObject({
        state: { kind: 'ended' },
        bridge: { state: { kind: 'failed', error: { code: 'codex_conversation_missing' } } },
      });
    }
  });
});

describe('the pictures of a conversation with Codex that nobody has open', () => {
  const NOT_RUNNING = { code: 'instance_not_running', params: { account: 'claude2' } };
  const read = async (image = '') => {
    const reading = connection.client.call('chat.image', { chat: SAVED, image, offset: 0 });
    return (await soon(reading)).mediaType;
  };

  /** The ids of those that came with one of its messages, a page back. */
  async function pictures(): Promise<string[]> {
    const { earlier } = await watched(SAVED);
    const { items } = await pageOf(SAVED, earlier ?? '');
    return items.flatMap(({ body }) =>
      body.kind === 'user' && body.text === SECOND ? body.images.map(({ id }) => id) : [],
    );
  }

  it.each(['whole', 'archived'] as const)('are read while its account runs: %s', async (past) => {
    connection.scenarios.codex.pastIs(past);
    const [first, second, lost] = await pictures();
    expect([await read(first), await read(second)]).toEqual(['image/png', 'image/png']);
    expect(await refusalOf(read(lost))).toMatchObject({ code: 'not_found' });
  });

  it('start no account that is stopped, nor come out of what this computer kept', async () => {
    await stopAccount();
    const [first] = await pictures();
    expect(first).toBeDefined();
    expect(await refusalOf(read(first))).toMatchObject(NOT_RUNNING);
    expect(await isStopped()).toBe(true);
  });

  it('are gone with the conversation where Codex has it no more', async () => {
    connection.scenarios.codex.pastIs('missing');
    const [first] = await pictures();
    expect(await refusalOf(read(first))).toMatchObject({ code: 'not_found' });
    await stopAccount();
    expect(await refusalOf(read(first))).toMatchObject(NOT_RUNNING);
  });

  it('are read with a tab that goes on with it, and as before once that is closed', async () => {
    const [first] = await pictures();
    const tab = await goOn();
    expect(await read(first)).toBe('image/png');
    await close(tab);
    expect(await read(first)).toBe('image/png');
    await stopAccount();
    expect(await refusalOf(read(first))).toMatchObject(NOT_RUNNING);
  });
});

describe('a copy of a conversation with Codex', () => {
  const copyOf = (tab: ReadyTab, at: string | null) =>
    tab.ask({ type: 'copy_session', id: tab.chat.session, at, mode: at ? 'before' : 'all' });

  it('ends before the message it was made from, also while a turn runs', async () => {
    const tab = await goOn();
    await command(connection, tab.chat, send('很慢'));
    const { items, earlier } = await pageOf(tab.chat, NEWEST_PAGE);
    const oldest = await pageOf(tab.chat, earlier ?? '');
    expect(tab.watch.status?.state).toBe('replying');

    const before = await copyOf(tab, placeOf(items, FOURTH));
    const id = expect.any(String);
    expect(before).toEqual({ type: 'session_copied', id, prompt: FOURTH, images: 0 });
    const chat = { instance: ids.personal, session: String(before?.id) };
    expect((await listed())[0]).toMatchObject({ session: chat.session, prompt: FIRST });
    expect(wordsOf((await watched(chat)).items)).toEqual([SECOND, THIRD]);

    const whole = await copyOf(tab, null);
    expect(whole).toEqual({ type: 'session_copied', id, prompt: '', images: 0 });
    const all = await watched({ ...chat, session: String(whole?.id) });
    expect(wordsOf(all.items)).toEqual([FOURTH, '很慢']);

    // Nothing came before it: a new conversation is begun instead.
    const none = await copyOf(tab, placeOf(oldest.items, FIRST));
    expect(none).toEqual({ type: 'session_copied', id: null, prompt: FIRST, images: 1 });
    expect(await copyOf(tab, 'nowhere')).toEqual({ type: 'history_failed' });
  });

  it('goes by the name the other one had by then, the person’s own first', async () => {
    const tab = await goOn();
    const nameOf = async (session: unknown) =>
      (await listed()).find((one) => one.session === session)?.title;
    const first = await copyOf(tab, null);
    expect(await nameOf(first?.id)).toBe('登入逾時的錯誤訊息');

    await connection.client.call('conversations.rename', { ...SAVED, title: 'Timeouts' });
    const second = await copyOf(tab, null);
    expect(await nameOf(second?.id)).toBe('Timeouts');
    expect(await nameOf(first?.id)).toBe('登入逾時的錯誤訊息');
    const taken = await goOn({ isFork: true });
    expect(await nameOf(taken.chat.session)).toBe('Timeouts');
  });

  it('is a conversation of its own, which Codex keeps the other one for', async () => {
    const copy = await goOn({ isFork: true });
    expect(copy.chat.session).not.toBe(SAVED.session);
    expect((await listed())[0]).toMatchObject({ session: copy.chat.session, prompt: FIRST });
    await copy.say('hello');
    expect(wordsOf((await watched(SAVED)).items)).toEqual([THIRD, FOURTH]);
    await close(copy);

    const remove = (session: string) => {
      const target = { instance: ids.personal, session, stop: false };
      return connection.client.call('conversations.delete', target);
    };
    expect(await remove(SAVED.session)).toEqual({ removed: 3, isKeptForForks: true });
    expect((await listed()).map(({ session }) => session)).not.toContain(SAVED.session);
    expect(wordsOf((await watched(copy.chat)).items)).toEqual([FOURTH, 'hello']);
    expect(await remove(copy.chat.session)).toEqual({ removed: 3 });
  });
});

describe('the past conversations of a folder', () => {
  it('are Codex’s own, the last spoken in first', async () => {
    const tab = await readyTab();
    await tab.say('hello');
    const list = await tab.ask({ type: 'list_sessions' });
    const updatedAt = expect.any(Number);
    expect(list).toEqual({
      type: 'history_list',
      sessions: [
        { id: tab.chat.session, title: 'hello', prompt: 'hello', updatedAt, provider: 'codex' },
        {
          id: SAVED.session,
          title: '登入逾時的錯誤訊息',
          prompt: '登入逾時的時候要說清楚原因',
          updatedAt,
          provider: 'codex',
        },
      ],
      isPartial: false,
    });
  });
});
