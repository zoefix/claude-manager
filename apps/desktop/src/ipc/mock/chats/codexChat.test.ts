// A conversation with an account's Codex on the mock daemon's engine: it never has a terminal,
// Codex names it as soon as they are linked, and several of its cards may wait at once.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatHost, QuestionAnswer, StartChat } from '@/gen/proto';
import { toApiError } from '../../errors';
import { MOCK_CODEX_MODELS } from '../codex/models';
import { personalConversation } from '../conversationIndex';
import { ids } from '../fixtures';
import { createMockConnection, type MockConnection } from '../index';
import { NEWEST_PAGE } from './tabPast';
import { APP, command, openTab, send, TabWatch } from './tabTestKit';

let connection: MockConnection;

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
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
const open = (options: Partial<StartChat> = {}) =>
  openTab(connection, { instance: ids.personal, provider: 'codex', ...options });
const hostOf = async (id: string) =>
  (await connection.client.call('chatHost.list', {})).find((host) => host.id === id) as ChatHost;
const liveOnes = async () =>
  (await connection.client.call('chat.list', { instance: ids.personal })).live;

/** One that takes messages, watched by its view. */
async function readyTab(options: Partial<StartChat> = {}) {
  const tab = await open(options);
  const watch = new TabWatch(connection, tab.chat);
  await pass(1000);
  return {
    ...tab,
    watch,
    tell: (action: Parameters<typeof command>[2]) =>
      command(connection, watch.followed ?? tab.chat, action),
  };
}

type ReadyTab = Awaited<ReturnType<typeof readyTab>>;

const cardsOf = ({ watch }: ReadyTab) => watch.items.filter(({ body }) => body.kind === 'card');
const answer = (tab: ReadyTab, card: string, decision: 'allow' | 'deny', option?: number) =>
  tab.tell({
    kind: 'answer',
    card,
    answer: { kind: 'permission', decision, ...(option === undefined ? {} : { option }) },
  });

describe('a conversation with Codex', () => {
  it('runs without a terminal, and is found in the lists once Codex named it', async () => {
    const tab = await open();
    expect(await hostOf(tab.host)).toMatchObject({
      provider: 'codex',
      engine: 'daemon',
      chat: tab.chat,
      terminal: null,
    });
    const watch = new TabWatch(connection, tab.chat);
    expect(await liveOnes()).toEqual([]);
    await pass(1000);
    const named = watch.followed;
    expect(named?.session).not.toBe(tab.chat.session);
    expect(await hostOf(tab.host)).toMatchObject({
      state: { kind: 'live' },
      chat: named,
      terminal: null,
      bridge: { state: { kind: 'running' } },
    });
    expect(watch.controls).toMatchObject({
      mode: 'default',
      modes: ['default', 'acceptEdits', 'plan', 'bypass'],
      model: MOCK_CODEX_MODELS[0]?.id,
      models: MOCK_CODEX_MODELS,
    });
    expect(await liveOnes()).toEqual([expect.objectContaining({ chat: named, title: '' })]);

    await command(connection, tab.chat, send('hello'));
    await pass(10_000);
    expect(watch.followed).toEqual(named);
    expect(await liveOnes()).toEqual([
      expect.objectContaining({ chat: named, provider: 'codex', title: 'hello' }),
    ]);
    expect(watch.shown()).toEqual(['user:hello', expect.stringContaining('hello'), 'turnEnd:done']);
  });

  it('waits for Codex to be installed, without a link until then', async () => {
    connection.scenarios.codex.play(2, 'installing');
    const tab = await open();
    await pass(300_000);
    expect(await hostOf(tab.host)).toMatchObject({ state: { kind: 'live' }, bridge: null });
    connection.scenarios.codex.play(2, 'signedIn');
    await pass(50);
    expect((await hostOf(tab.host)).bridge?.state).toEqual({ kind: 'starting' });
    await pass(1000);
    expect((await hostOf(tab.host)).bridge?.state).toEqual({ kind: 'running' });
  });

  it('answers about files, copies of its own and its folder’s past ones, but reads none', async () => {
    const tab = await readyTab();
    const ask = (question: object) => {
      const chat = tab.watch.followed ?? tab.chat;
      return connection.client.call('chat.ask', { chat, question: question as never });
    };
    const id = crypto.randomUUID();
    for (const question of [
      { type: 'read_session', id },
      { type: 'read_title', id },
    ]) {
      expect(await refusalOf(ask(question))).toMatchObject({ params: { reason: 'unsupported' } });
    }
    const files = ask({ type: 'list_files', query: 'auth', limit: 5 });
    const sessions = ask({ type: 'list_sessions' });
    await pass(500);
    expect((await files).replies[0]).toMatchObject({ type: 'files' });
    expect((await sessions).replies[0]).toMatchObject({ type: 'history_list', sessions: [] });
  });

  it('sends its first message once the link is up', async () => {
    const tab = await open({ text: 'first words' });
    const watch = new TabWatch(connection, tab.chat);
    await pass(10);
    expect(watch.queue.map(({ text }) => text)).toEqual(['first words']);
    await pass(10_000);
    expect(watch.queue).toEqual([]);
    expect(watch.shown()[0]).toBe('user:first words');
  });

  it('asks before a command, and keeps what it was told to remember', async () => {
    const tab = await readyTab();
    await tab.tell(send('權限'));
    await pass(1000);
    const [card] = cardsOf(tab);
    expect(card?.body).toMatchObject({
      ask: { kind: 'permission', options: [{ index: 0, kind: 'rule' }] },
      state: { state: 'pending' },
    });
    expect(tab.watch.status).toMatchObject({ state: 'needsApproval', need: { kind: 'approval' } });
    expect(await refusalOf(answer(tab, card?.id ?? '', 'allow', 7))).toMatchObject({
      code: 'invalid_request',
    });
    await answer(tab, card?.id ?? '', 'allow', 0);
    await pass(10_000);
    const call = tab.watch.items.find(({ body }) => body.kind === 'tool')?.body;
    expect(call).toMatchObject({ state: 'done', target: 'npm test -- --run src/auth' });
    expect(tab.watch.shown().at(-1)).toBe('turnEnd:done');
  });

  it('asks about a file with nothing to remember, and leaves it alone when told no', async () => {
    const tab = await readyTab();
    await tab.tell(send('改檔'));
    await pass(1000);
    const [card] = cardsOf(tab);
    expect(card?.body).toMatchObject({ ask: { kind: 'permission', options: [] } });
    await answer(tab, card?.id ?? '', 'deny');
    await pass(10_000);
    const call = tab.watch.items.find(({ body }) => body.kind === 'tool')?.body;
    expect(call).toMatchObject({ state: 'stopped' });
    expect(tab.watch.shown().at(-1)).toBe('turnEnd:done');
  });

  it('may wait on two cards at once, and goes on when both are answered', async () => {
    const tab = await readyTab();
    await tab.tell(send('兩張'));
    await pass(1000);
    const [first, second] = cardsOf(tab);
    await answer(tab, second?.id ?? '', 'allow');
    await pass(2000);
    expect(tab.watch.status?.state).toBe('needsApproval');
    await answer(tab, first?.id ?? '', 'allow');
    await pass(10_000);
    expect(tab.watch.status?.state).toBe('idle');
    expect(tab.watch.shown().at(-1)).toBe('turnEnd:done');
  });

  it('calls off what waits when it is stopped', async () => {
    const tab = await readyTab();
    await tab.tell(send('兩張'));
    await pass(1000);
    await tab.tell({ kind: 'stop' });
    expect(cardsOf(tab).map(({ body }) => body)).toEqual([
      expect.objectContaining({ state: { state: 'cancelled' } }),
      expect.objectContaining({ state: { state: 'cancelled' } }),
    ]);
    expect(tab.watch.shown().slice(-2)).toEqual(['notice:turn_stopped:', 'turnEnd:stopped']);
    await tab.tell(send('hello'));
    await pass(10_000);
    expect(tab.watch.shown().at(-1)).toBe('turnEnd:done');
  });

  it('says what went wrong, and takes the next message', async () => {
    const tab = await readyTab();
    await tab.tell(send('失敗'));
    await pass(3000);
    expect(tab.watch.shown().slice(-2)).toEqual([
      'notice:turn_error:stream disconnected before completion',
      'turnEnd:error',
    ]);
    expect(tab.watch.status?.state).toBe('idle');
  });

  it.each([
    ['額度', { kind: 'usage_limit', window: 'five_hour', resetsAt: expect.any(String) }],
    ['方案', { kind: 'usage_limit' }],
  ])('keeps what waits once there is no quota left: %s', async (words, limit) => {
    const tab = await readyTab();
    await tab.tell(send(words));
    await tab.tell(send('hello'));
    await pass(10_000);
    const [notice, end] = tab.watch.items.slice(-2).map(({ body }) => body);
    expect(notice).toMatchObject({ kind: 'notice', code: 'turn_error', params: limit });
    expect(end).toMatchObject({ kind: 'turnEnd', reason: 'error' });
    expect(tab.watch.queue).toMatchObject([{ text: 'hello', isFailed: true }]);
  });

  it('tells of a connection that dropped in one row, and says again what was cut short', async () => {
    const tab = await readyTab();
    const told = () =>
      tab.watch.items.flatMap(({ body }) =>
        body.kind === 'notice' && body.code === 'codex_retrying'
          ? [`${body.params.detail} ${body.params.state}`]
          : [],
      );
    await tab.tell(send('斷線'));
    await pass(100);
    expect(told()).toEqual(['Reconnecting... 1/5 retrying']);
    await pass(700);
    expect(told()).toEqual(['Reconnecting... 2/5 retrying']);
    await pass(10_000);
    expect(told()).toEqual(['Reconnecting... 3/5 recovered']);
    const [, cut, , whole, end] = tab.watch.shown();
    expect(whole?.startsWith(cut ?? '?')).toBe(true);
    expect(end).toBe('turnEnd:done');

    await tab.tell(send('斷網'));
    await pass(1000);
    await tab.tell({ kind: 'stop' });
    expect(told().at(-1)).toBe('Reconnecting... waiting for network over');
  });

  it('says what it was asked for that nobody can give here, and goes on', async () => {
    const tab = await readyTab();
    for (const words of ['表單', '網址', '更多權限']) {
      await tab.tell(send(words));
      await pass(10_000);
    }
    const told = tab.watch.items.flatMap(({ body }) => (body.kind === 'notice' ? [body] : []));
    expect(told).toEqual([
      { kind: 'notice', code: 'codex_elicitation', params: { server: 'notes', mode: 'form' } },
      { kind: 'notice', code: 'codex_elicitation', params: { mode: 'url' } },
      { kind: 'notice', code: 'codex_permissions_refused', params: { agent: 'Ada' } },
    ]);
    expect(tab.watch.status?.state).toBe('idle');
  });

  it('asks for a secret, goes on with it, and says it nowhere', async () => {
    const tab = await readyTab();
    const given = async (answers: QuestionAnswer[], isSkipped = false) => {
      await tab.tell(send('密碼'));
      await pass(1000);
      const card = cardsOf(tab).at(-1);
      expect(card?.body).toMatchObject({
        ask: { kind: 'question', questions: [{ isSecret: true }] },
        state: { state: 'pending' },
      });
      expect(tab.watch.status).toMatchObject({ state: 'needsAnswer' });
      const skipped = isSkipped ? { isSkipped } : {};
      await tab.tell({
        kind: 'answer',
        card: card?.id ?? '',
        answer: { kind: 'question', answers, ...skipped },
      });
      await pass(10_000);
      expect(tab.watch.shown().at(-1)).toBe('turnEnd:done');
      return cardsOf(tab).at(-1)?.body;
    };
    const blank = { state: 'answered', answer: { answers: [{ labels: [] }] } };
    expect(await given([{ labels: [], other: 'open sesame' }])).toMatchObject({ state: blank });
    expect(await given([{ labels: ['先跳過'] }])).toMatchObject({ state: blank });
    expect(JSON.stringify(tab.watch.items)).not.toContain('open sesame');
    expect(tab.watch.shown()).toContain('assistant:收到，我接著做。');
    await given([], true);
    expect(tab.watch.shown()).toContain('assistant:好，先照舊。');
  });

  it('leaves a command running after its turn, which writes on until it is stopped', async () => {
    const tab = await readyTab();
    const { client } = connection;
    const chat = tab.watch.followed ?? tab.chat;
    const task = async () => (await client.call('chat.desktop', { chat })).tasks[0];
    const stop = (id: string, key: string) =>
      client.call('chat.desktopCommand', { chat, action: { kind: 'stopTask', task: id }, key });
    await tab.tell(send('伺服器'));
    await pass(10_000);
    expect(tab.watch.shown().at(-1)).toBe('turnEnd:done');
    const first = await task();
    expect(first).toMatchObject({ kind: 'shell', title: 'npm run dev', state: 'running' });
    await pass(5000);
    expect((await task())?.result.length).toBeGreaterThan(first?.result.length ?? 0);

    // A later turn that is stopped leaves it alone, and says so.
    await tab.tell(send('很慢'));
    await pass(1000);
    await tab.tell({ kind: 'stop' });
    expect(tab.watch.items.at(-2)?.body).toEqual({
      kind: 'notice',
      code: 'turn_stopped',
      params: { tasks: '1' },
    });
    expect(await task()).toMatchObject({ state: 'running' });

    await stop(first?.id ?? '', 'stop-1');
    await pass(1000);
    const { tasks, outcomes } = await client.call('chat.desktop', { chat });
    expect(tasks).toEqual([expect.objectContaining({ id: first?.id, state: 'stopped' })]);
    expect(outcomes).toEqual([{ key: 'stop-1', action: 'stopTask', result: 'done' }]);
    expect(await refusalOf(stop(first?.id ?? '', 'stop-2'))).toMatchObject({ code: 'not_found' });
  });

  it('takes any of its modes without starting again, and models only of its own', async () => {
    const tab = await readyTab();
    const setMode = (mode: 'bypass' | 'auto', confirmDangerous = true) =>
      tab.tell({ kind: 'setMode', mode, confirmDangerous });
    expect(await refusalOf(setMode('bypass', false))).toMatchObject({ code: 'invalid_request' });
    await setMode('bypass');
    expect(tab.watch.controls?.mode).toBe('bypass');
    expect(tab.watch.status?.state).toBe('idle');
    expect((await hostOf(tab.host)).bridge?.state).toEqual({ kind: 'running' });
    expect(await refusalOf(setMode('auto'))).toMatchObject({ params: { reason: 'notOffered' } });

    const [, other] = MOCK_CODEX_MODELS;
    await tab.tell({ kind: 'setModel', model: other?.id ?? '' });
    expect(tab.watch.controls).toMatchObject({ model: other?.id, efforts: other?.efforts });
    expect(await refusalOf(tab.tell({ kind: 'setModel', model: 'opus' }))).toMatchObject({
      params: { reason: 'notOffered' },
    });
  });

  it('ends a turn as it began, and goes on with what was picked meanwhile', async () => {
    const tab = await readyTab();
    const [first, other] = MOCK_CODEX_MODELS;
    const setMode = (mode: 'default' | 'acceptEdits') =>
      tab.tell({ kind: 'setMode', mode, confirmDangerous: false });
    await tab.tell(send('權限'));
    await pass(1000);
    await tab.tell({ kind: 'setModel', model: other?.id ?? '' });
    await tab.tell({ kind: 'setEffort', level: 'low' });
    await setMode('acceptEdits');
    expect(tab.watch.controls).toMatchObject({
      mode: 'default',
      model: first?.id,
      effort: 'medium',
      efforts: other?.efforts,
      switching: { mode: 'acceptEdits', model: other?.id, effort: 'low' },
    });
    await setMode('default');
    expect(tab.watch.controls?.switching).toEqual({ model: other?.id, effort: 'low' });

    await answer(tab, cardsOf(tab)[0]?.id ?? '', 'allow');
    await pass(10_000);
    expect(tab.watch.controls).toMatchObject({
      mode: 'default',
      model: other?.id,
      pickedModel: other?.id,
      effort: 'low',
    });
    expect(tab.watch.controls).not.toHaveProperty('switching');
  });

  it('keeps a message back when a photo of it finds no room, until it is sent again', async () => {
    const tab = await readyTab();
    const add = async () => {
      const added = await connection.client.call('chat.addImage', {
        instance: ids.personal,
        data: btoa('\x89PNG\r\n\x1a\n'),
      });
      return added.id;
    };
    const images = [await add(), await add()];
    await tab.tell({ kind: 'send', text: '存不進去', images, when: 'queue' });
    expect(tab.watch.items.map(({ body }) => body)).toEqual([
      {
        kind: 'notice',
        code: 'image_failed',
        params: { image: '2', images: '2', reason: 'storage' },
      },
    ]);
    expect(tab.watch.queue).toMatchObject([{ text: '存不進去', isFailed: true }]);
    expect(tab.watch.queue[0]?.images.map(({ id }) => id)).toEqual(images);

    await tab.tell({ kind: 'retry' });
    await pass(10_000);
    expect(tab.watch.queue).toEqual([]);
    expect(tab.watch.shown().slice(1)).toEqual([
      'user:存不進去',
      expect.any(String),
      'turnEnd:done',
    ]);
  });

  it('takes a slash as words, but for a command of its own', async () => {
    const tab = await readyTab();
    await tab.tell(send('/clear'));
    await pass(10_000);
    expect(tab.watch.shown()[0]).toBe('user:/clear');
  });
});

describe('a conversation with Codex that does not start', () => {
  it('ends its host, which says why', async () => {
    connection.scenarios.codex.failChats('serverFailed');
    const tab = await open();
    const watch = new TabWatch(connection, tab.chat);
    await pass(1000);
    expect(await hostOf(tab.host)).toMatchObject({
      state: { kind: 'ended', endedBy: 'exited' },
      terminal: null,
      bridge: { state: { kind: 'failed', error: { code: 'codex_server_failed' } } },
    });
    expect(watch.status).toMatchObject({ state: 'failed', isLive: false });
  });

  it('is refused where the account has none, or the host is for another', async () => {
    expect(await refusalOf(open({ instance: ids.work }))).toMatchObject({
      code: 'provider_missing',
      params: { provider: 'Codex' },
    });
    const { client } = connection;
    const record = { v: 2, tab: { id: 'other', order: 0, title: 'app' } };
    const own = { instance: ids.personal, cwd: APP, record };
    const claude = await client.call('chatHost.create', own);
    const start = { instance: ids.personal, folder: APP, text: '', images: [], key: 'one' };
    const mixed = client.call('chat.start', { ...start, host: claude.id, provider: 'codex' });
    expect(await refusalOf(mixed)).toMatchObject({ code: 'conflict' });
  });
});

describe('a conversation with Codex that ended', () => {
  it('begins again under another name where nothing was said in it', async () => {
    const tab = await readyTab();
    const { session } = tab.watch.followed ?? tab.chat;
    await connection.client.call('chatHost.end', { host: tab.host });
    const again = await readyTab({ resume: { session, isFork: false } });
    expect(again.watch.followed?.session).toEqual(expect.any(String));
    expect(again.watch.followed?.session).not.toBe(session);
    expect(again.watch.earlier).toBeUndefined();
  });

  it('goes on with Codex where it was taken up again, and with nobody else', async () => {
    const tab = await readyTab();
    await tab.tell(send('hello'));
    await pass(10_000);
    const { session } = tab.watch.followed ?? tab.chat;
    await connection.client.call('chatHost.end', { host: tab.host });
    expect(tab.watch.ended).toBe('exited');

    const resume = { session, isFork: false };
    expect(await refusalOf(open({ provider: undefined, resume }))).toMatchObject({
      code: 'conflict',
    });
    const again = await readyTab({ resume });
    expect(again.chat.session).toBe(session);
    expect(again.watch.followed).toBeNull();
    expect(await hostOf(again.host)).toMatchObject({ provider: 'codex', terminal: null });
  });

  it('has the pictures of its past, but one that Codex no longer finds', async () => {
    const session = personalConversation(10);
    const { chat } = await readyTab({ resume: { session, isFork: false } });
    const soon = async <T>(promise: Promise<T>) => {
      await pass(2000);
      return promise;
    };
    const { client } = connection;
    const pageOf = (cursor = '') => soon(client.call('chat.items', { chat, cursor }));
    const { items } = await pageOf((await pageOf(NEWEST_PAGE)).earlier);
    const images = items.flatMap(({ body }) => (body.kind === 'user' ? body.images : []));
    expect(images).toHaveLength(4);
    const read: string[] = [];
    for (const { id: image } of images) {
      const reading = client.call('chat.image', { chat, image, offset: 0 });
      const came = reading.then(
        ({ mediaType }) => mediaType,
        (error: unknown) => toApiError(error).code,
      );
      read.push(await soon(came));
    }
    expect(read).toEqual(['image/png', 'image/png', 'image/png', 'not_found']);
  });

  it('ends with its account', async () => {
    const tab = await readyTab();
    const stopping = connection.chatHosts.stopAccounts([ids.personal]);
    await pass(500);
    await stopping;
    expect(tab.watch.ended).toBe('exited');
    expect((await hostOf(tab.host)).state).toEqual({
      kind: 'ended',
      endedBy: 'instance_stopping',
    });
  });

  it('is gone with a daemon that restarted', async () => {
    const tab = await readyTab();
    connection.chatHosts.hosts.daemonRestarted();
    expect(await hostOf(tab.host)).toMatchObject({
      provider: 'codex',
      state: { kind: 'ended', endedBy: 'daemon_restarted' },
      bridge: null,
    });
  });
});
