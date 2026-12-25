// The subagents of the preview's conversations with Codex: tasks of the panel while they work, and
// what the record has of those of an old page.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatRef, DesktopTask, StartChat } from '@/gen/proto';
import { toApiError } from '../../errors';
import { personalConversation } from '../conversationIndex';
import { ids } from '../fixtures';
import { createMockConnection, type MockConnection } from '../index';
import { NEWEST_PAGE } from './tabPast';
import { command, openTab, send, TabWatch } from './tabTestKit';

/** One of the samples, which nobody has open. */
const SAVED: ChatRef = { instance: ids.personal, session: personalConversation(10) };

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

/** What `chat.ask` answers about item `item` of `chat`, or the code it fails with. */
async function askedOf(chat: ChatRef, item: string): Promise<DesktopTask | null | string> {
  const question = { type: 'read_subagent' as const, item };
  const answer = connection.client.call('chat.ask', { chat, question }).then(
    ({ replies }) => replies[0]?.task as DesktopTask | null,
    (error: unknown) => toApiError(error).code,
  );
  await pass(2000);
  return answer;
}

/** A conversation that takes messages, with what its panel and its watch show. */
async function readyTab(options: Partial<StartChat> = {}) {
  const { client } = connection;
  const tab = await openTab(connection, {
    instance: ids.personal,
    provider: 'codex',
    ...options,
  });
  const watch = new TabWatch(connection, tab.chat);
  await pass(1000);
  const chat = () => watch.followed ?? tab.chat;
  let stops = 0;
  return {
    ...tab,
    watch,
    chat,
    tell: (action: Parameters<typeof command>[2]) => command(connection, chat(), action),
    tasks: async () => (await client.call('chat.desktop', { chat: chat() })).tasks,
    stop: (task: string) => {
      stops += 1;
      const action = { kind: 'stopTask' as const, task };
      return client.call('chat.desktopCommand', { chat: chat(), action, key: `stop-${stops}` });
    },
    did: (item: string) => askedOf(chat(), item),
  };
}

/** `SAVED`, taken up again. */
async function takenUp() {
  const tab = await readyTab({ resume: { session: SAVED.session, isFork: false } });
  const reading = connection.client.call('chat.items', { chat: tab.chat(), cursor: NEWEST_PAGE });
  await pass(2000);
  const { items } = await reading;
  const agents = items.flatMap(({ id, body }) =>
    body.kind === 'tool' && body.name === 'Agent' ? [id] : [],
  );
  return { ...tab, agents };
}

const agentRow = ({ watch }: Awaited<ReturnType<typeof readyTab>>) =>
  watch.items.find(({ body }) => body.kind === 'tool' && body.name === 'Agent');

describe('a subagent that a turn sends out', () => {
  it('works on its own, sends out another, and the turn goes on once it is over', async () => {
    const tab = await readyTab();
    await tab.tell(send('找個子代理去看'));
    await pass(3000);
    const row = agentRow(tab);
    expect(row?.body).toMatchObject({ kind: 'tool', state: 'done', category: 'agent' });
    const [first] = await tab.tasks();
    expect(first).toMatchObject({ id: row?.id, kind: 'agent', state: 'running' });
    expect(tab.watch.status?.state).toBe('replying');

    await pass(20_000);
    const [outer, inner] = await tab.tasks();
    expect(outer).toMatchObject({ state: 'done', stepCount: 4 });
    expect(inner).toMatchObject({ id: outer?.steps[2]?.id, parent: outer?.cliId, state: 'done' });
    expect(outer?.steps.map((step) => step.isRefused === true)).toEqual([
      false,
      false,
      false,
      true,
    ]);
    expect(outer?.result).toContain('src/auth.rs');
    expect(tab.watch.shown().at(-1)).toBe('turnEnd:done');
  });

  it('can go on after its turn, until it is stopped with what it sent out', async () => {
    const tab = await readyTab();
    await tab.tell(send('背景子代理'));
    await pass(4000);
    const states = async () => (await tab.tasks()).map(({ state }) => state);
    while ((await states()).length < 2) await pass(500);
    expect(tab.watch.shown().at(-1)).toBe('turnEnd:done');
    expect(await states()).toEqual(['running', 'running']);
    await tab.stop(agentRow(tab)?.id ?? '');
    await pass(1000);
    expect(await states()).toEqual(['stopped', 'stopped']);
    await pass(10_000);
    expect(await states()).toEqual(['stopped', 'stopped']);
  });

  it('is stopped with its turn', async () => {
    const tab = await readyTab();
    await tab.tell(send('找個子代理去看'));
    await pass(3000);
    await tab.tell({ kind: 'stop' });
    expect(await tab.tasks()).toEqual([expect.objectContaining({ state: 'stopped' })]);
    expect(tab.watch.items.at(-2)?.body).toMatchObject({ code: 'turn_stopped', params: {} });
    await pass(10_000);
    expect(tab.watch.shown().at(-1)).toBe('turnEnd:stopped');
  });
});

describe('the subagents of an old page', () => {
  it('are read out of the record, but the one it has lost', async () => {
    const { agents, tasks, did } = await takenUp();
    expect(agents).toHaveLength(3);
    expect(await tasks()).toEqual([]);
    const [kept = '', lost = '', slow = ''] = agents;
    expect(await did(kept)).toMatchObject({ id: kept, kind: 'agent', state: 'done', stepCount: 4 });
    expect(await did(lost)).toBe('codex_conversation_missing');
    expect(await did(slow)).toBe('internal');
    expect(await did(slow)).toMatchObject({ id: slow, title: 'release_notes' });
    expect(await did('u-3')).toBeNull();
  });

  it('are read only while the account runs', async () => {
    const { agents, did } = await takenUp();
    const { client } = connection;
    const stopping = client.call('instance.stop', { instance: ids.personal, force: true });
    await pass(10_000);
    await stopping;
    expect(await did(agents[0] ?? '')).toBe('instance_not_running');
  });

  it('are read where nobody has the conversation open, for as long as Codex has it', async () => {
    const [kept, slow] = ['c-4.25', 'c-4.5'];
    expect(await askedOf(SAVED, kept)).toMatchObject({ id: kept, state: 'done', stepCount: 4 });
    expect(await askedOf(SAVED, slow)).toBe('internal');
    expect(await askedOf(SAVED, slow)).toMatchObject({ id: slow });
    connection.scenarios.codex.pastIs('archived');
    expect(await askedOf(SAVED, kept)).toMatchObject({ id: kept });
    connection.scenarios.codex.pastIs('missing');
    expect(await askedOf(SAVED, kept)).toBe('codex_conversation_missing');
    const unknown = { ...SAVED, session: crypto.randomUUID() };
    expect(await askedOf(unknown, kept)).toBe('not_found');
  });

  it('are no question for Claude', async () => {
    const { client } = connection;
    const { chat } = await openTab(connection, { instance: ids.personal });
    await pass(1000);
    const question = { type: 'read_subagent' as const, item: 'c-4.25' };
    const asked = client.call('chat.ask', { chat, question }).catch(toApiError);
    await pass(2000);
    expect(await asked).toMatchObject({ code: 'invalid_request' });
  });
});
