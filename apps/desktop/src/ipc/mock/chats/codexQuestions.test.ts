// What Codex asks in passing on the mock daemon's engine: its turn goes on and ends with the card
// still there, an answer is a message of the person's, and what else they say next ends the card.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { QuestionAnswer } from '@/gen/proto';
import { toApiError } from '../../errors';
import { ids } from '../fixtures';
import { createMockConnection, type MockConnection } from '../index';
import { command, openTab, send, TabWatch } from './tabTestKit';

let connection: MockConnection;
let watch: TabWatch;
let host: string;
let tell: (action: Parameters<typeof command>[2]) => ReturnType<typeof command>;

const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);
/** Long enough for a turn to come to its end. */
const TURN_MS = 20_000;

const GREEN: QuestionAnswer = { labels: ['綠色'] };
const START: QuestionAnswer = { labels: [], other: '開始' };
const WORDS = '登入頁的主色要用哪一種？\n- 藍色\n- 綠色\n\n按鈕上要寫什麼？';
const SAID = '登入頁的主色要用哪一種？\n綠色\n\n按鈕上要寫什麼？\n開始';

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  await pass(0);
  connection.scenarios.codex.play(2, 'signedIn');
  const tab = await openTab(connection, { instance: ids.personal, provider: 'codex' });
  host = tab.host;
  watch = new TabWatch(connection, tab.chat);
  await pass(1000);
  tell = (action) => command(connection, watch.followed ?? tab.chat, action);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

/** It asks, and works on. */
async function asks() {
  await tell(send('順便'));
  await pass(700);
  expect(watch.shown().at(-1)).toBe('card:question:pending');
}
const card = () => watch.items.find(({ body }) => body.kind === 'card');
const answers = (...given: QuestionAnswer[]) =>
  tell({
    kind: 'answer',
    card: card()?.id ?? '',
    answer: { kind: 'question', answers: given },
  });
const users = () => watch.shown().filter((row) => row.startsWith('user:'));

it('goes on with its turn, and ends it with the card still there', async () => {
  await asks();
  expect(watch.status?.state).toBe('replying');
  await pass(TURN_MS);
  expect(watch.shown().at(-1)).toBe('turnEnd:done');
  expect(watch.status).toMatchObject({ state: 'idle' });
  expect(watch.status).not.toHaveProperty('need');
  expect(card()?.body).toMatchObject({ ask: { isInPassing: true }, state: { state: 'pending' } });
});

it('reads an answer at the next step of the turn that runs, ahead of what waits', async () => {
  await asks();
  await tell(send('再補測試'));
  expect(await answers(GREEN, START)).toEqual({ outcome: 'done' });
  expect(watch.queue.map(({ text }) => text)).toEqual([SAID, '再補測試']);
  await pass(700);
  expect(users()).toEqual(['user:順便', `user:${SAID}`]);
  expect(watch.queue.map(({ text }) => text)).toEqual(['再補測試']);
  expect(card()?.body).toMatchObject({ state: { state: 'answered', by: 'desktop' } });
});

it('begins a turn with an answer where none runs', async () => {
  await asks();
  await pass(TURN_MS);
  await answers(GREEN, START);
  expect(watch.status?.state).toBe('replying');
  expect(users().at(-1)).toBe(`user:${SAID}`);
  await pass(TURN_MS);
  expect(watch.shown().at(-1)).toBe('turnEnd:done');
});

it('takes no answer that does not fit, and one alone', async () => {
  await asks();
  const refusal = await answers(GREEN).then(() => null, toApiError);
  expect(refusal).toMatchObject({ code: 'invalid_request' });
  expect(card()?.body).toMatchObject({ state: { state: 'pending' } });
  await answers(GREEN, START);
  expect(await answers(START, START)).toMatchObject({ outcome: 'alreadyAnswered' });
});

it('is put away as what was said, and nothing goes to Codex', async () => {
  await asks();
  const skipped = { kind: 'question' as const, answers: [], isSkipped: true };
  await tell({ kind: 'answer', card: card()?.id ?? '', answer: skipped });
  expect(card()).toBeUndefined();
  expect(watch.shown()).toContain(`assistant:${WORDS}`);
  await pass(TURN_MS);
  expect(users()).toEqual(['user:順便']);
});

it('is ended by what the person says from then on, and not by what they said before', async () => {
  await tell(send('順便'));
  await tell(send('hello'));
  await pass(TURN_MS);
  // 「hello」 was in the queue before the card came, and has had its turn by now.
  expect(users()).toEqual(['user:順便', 'user:hello']);
  expect(watch.status?.state).toBe('idle');
  expect(card()?.body).toMatchObject({ state: { state: 'pending' } });

  await tell(send('都用藍色'));
  expect(card()).toBeUndefined();
  expect(watch.shown()).toContain(`assistant:${WORDS}`);
});

it('outlives a stop, and not the conversation', async () => {
  await asks();
  await tell({ kind: 'stop' });
  expect(watch.shown().at(-1)).toBe('turnEnd:stopped');
  expect(card()?.body).toMatchObject({ state: { state: 'pending' } });
  await connection.client.call('chatHost.end', { host });
  expect(watch.ended).toBe('exited');
  expect(card()).toBeUndefined();
  expect(watch.shown()).toContain(`assistant:${WORDS}`);
});
