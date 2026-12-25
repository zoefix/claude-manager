// What is said to Codex while it works, on the mock daemon: it goes in at the turn's next step, and
// after the turn where that takes nothing more; `/compact` and `/review` are carried out.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { ChatDesktop, DesktopAction } from '@/gen/proto';
import { toApiError } from '../../errors';
import { ids } from '../fixtures';
import { createMockConnection, type MockConnection } from '../index';
import { command, openTab, TabWatch } from './tabTestKit';

let connection: MockConnection;
let watch: TabWatch;
let first: Awaited<ReturnType<typeof openTab>>['chat'];

const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);
/** Long enough for a turn to come to its end. */
const TURN_MS = 20_000;
const chat = () => watch.followed ?? first;
const tell = (action: Parameters<typeof command>[2]) => command(connection, chat(), action);
const say = (text: string, when: 'queue' | 'nextStep' = 'queue') =>
  tell({ kind: 'send', text, images: [], when });
const act = (action: DesktopAction) =>
  connection.client.call('chat.desktopCommand', { chat: chat(), key: crypto.randomUUID(), action });
const frame = (): Promise<ChatDesktop> => connection.client.call('chat.desktop', { chat: chat() });
const users = () => watch.shown().filter((row) => row.startsWith('user:'));
const waiting = () => watch.queue.map(({ text, stage }) => [text, stage]);

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  await pass(0);
  connection.scenarios.codex.play(2, 'signedIn');
  const tab = await openTab(connection, { instance: ids.personal, provider: 'codex' });
  first = tab.chat;
  watch = new TabWatch(connection, tab.chat);
  await pass(1000);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

it('reads at its next step what it is told, ahead of what waits', async () => {
  await say('工具');
  await say('later');
  expect(await say('now', 'nextStep')).toMatchObject({ outcome: 'queued' });
  expect(waiting()).toEqual([
    ['now', 'waiting'],
    ['later', undefined],
  ]);
  await pass(200);
  expect(waiting()[0]).toEqual(['now', 'handed']);
  // The server has it, and gives nothing back.
  const id = watch.queue[0]?.id ?? '';
  const refusal = await tell({ kind: 'unqueue', entry: id, isBackToBox: true }).catch(toApiError);
  expect(refusal).toMatchObject({ code: 'not_found' });
  await pass(500);
  expect(users()).toEqual(['user:工具', 'user:now']);
  expect(watch.status?.state).toBe('replying');
  expect(waiting()).toEqual([['later', undefined]]);
});

it('is told what waits, but for a command or a skill', async () => {
  await say('工具');
  await say('one');
  await say('/compact');
  await say('/changelog since 2.3', 'nextStep');
  await act({ kind: 'tellNow' });
  expect(waiting()).toEqual([
    ['one', 'waiting'],
    ['/compact', undefined],
    ['/changelog since 2.3', undefined],
  ]);
  await pass(700);
  expect(users()).toEqual(['user:工具', 'user:one']);
});

it('has what it did not read after its last words, and begins a turn when told alone', async () => {
  await say('hello', 'nextStep');
  expect(users()).toEqual(['user:hello']);
  await say('too late', 'nextStep');
  await pass(700);
  expect(waiting()).toEqual([['too late', 'waiting']]);
  await pass(TURN_MS);
  expect(users()).toEqual(['user:hello', 'user:too late']);
  expect(waiting()).toEqual([]);
});

it('compacts without a word, takes nothing in meanwhile, and leaves a line', async () => {
  await say('hello');
  await pass(TURN_MS);
  const before = watch.shown().length;
  await say('/compact');
  expect((await frame()).compactingSince).toBeDefined();
  await say('meanwhile', 'nextStep');
  await pass(1000);
  expect(waiting()).toEqual([['meanwhile', 'waiting']]);
  await pass(TURN_MS);
  expect((await frame()).compactingSince).toBeUndefined();
  expect(watch.shown().slice(before, before + 2)).toEqual([
    'notice:codex_compacted:',
    'user:meanwhile',
  ]);
});

it('reviews in a turn of its own, which takes nothing in', async () => {
  await say('/review branch main');
  await say('meanwhile', 'nextStep');
  await pass(1000);
  expect(users()).toEqual(['user:/review branch main']);
  expect(waiting()).toEqual([['meanwhile', 'waiting']]);
  await pass(TURN_MS);
  expect(watch.shown().join('\n')).toContain('有兩個地方要先處理');
  expect(users().at(-1)).toBe('user:meanwhile');
});
