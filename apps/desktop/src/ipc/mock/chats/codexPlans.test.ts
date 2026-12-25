// A plan of Codex's on the mock daemon's engine: its turn is over when the person is asked, their
// yes is a message of its own, and whatever else goes on ends the card.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { CardAnswer, PermissionModeId } from '@/gen/proto';
import { toApiError } from '../../errors';
import { ids } from '../fixtures';
import { createMockConnection, type MockConnection } from '../index';
import { PLAN } from './tabScripts';
import { command, openTab, send, TabWatch } from './tabTestKit';

let connection: MockConnection;
let watch: TabWatch;
let tell: (action: Parameters<typeof command>[2]) => ReturnType<typeof command>;

const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  await pass(0);
  connection.scenarios.codex.play(2, 'signedIn');
  const { chat } = await openTab(connection, {
    instance: ids.personal,
    provider: 'codex',
    mode: 'plan',
  });
  watch = new TabWatch(connection, chat);
  await pass(1000);
  tell = (action) => command(connection, watch.followed ?? chat, action);
  await tell(send('fix the sign-in'));
  await pass(20_000);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

const cards = () =>
  watch.items.flatMap(({ id, body }) => (body.kind === 'card' ? [{ id, ...body }] : []));
const answers = (answer: CardAnswer) =>
  tell({ kind: 'answer', card: cards()[0]?.id ?? '', answer });
const yes = (then: PermissionModeId): CardAnswer => {
  const decision = { kind: 'approve' as const, then };
  return { kind: 'plan', decision };
};
const no = (note: string): CardAnswer => ({
  kind: 'plan',
  decision: { kind: 'keepPlanning', note },
});

it('asks once its turn is over', () => {
  const then = ['acceptEdits', 'default'];
  expect(cards()).toEqual([
    expect.objectContaining({
      ask: { kind: 'planReview', plan: PLAN, then },
      state: { state: 'pending' },
    }),
  ]);
  expect(watch.shown().slice(-2)).toEqual(['card:planReview:pending', 'turnEnd:done']);
  expect(watch.status).toMatchObject({ state: 'needsPlanReview', need: { kind: 'planReview' } });
  expect(watch.status).not.toHaveProperty('turnStartedAt');
});

it('is carried out in the mode picked with the yes', async () => {
  await answers(yes('acceptEdits'));
  expect(watch.controls?.mode).toBe('acceptEdits');
  await pass(20_000);
  expect(cards()).toMatchObject([{ ask: { kind: 'planReview' }, state: { state: 'answered' } }]);
  expect(watch.shown()).toContain('notice:codex_plan_go_ahead:');
  const goesAhead = watch.items.find(({ body }) => body.kind === 'notice')?.body;
  expect(goesAhead).toMatchObject({ params: { ref: expect.stringMatching(/^[\da-f-]{36}$/) } });
  expect(watch.items.filter(({ body }) => body.kind === 'tool')).toHaveLength(2);
  expect(watch.shown().at(-1)).toBe('turnEnd:done');
  expect(watch.status?.state).toBe('idle');
});

it('asks about each change where the mode picked with the yes does', async () => {
  await answers(yes('default'));
  await pass(1000);
  expect(watch.status?.state).toBe('needsApproval');
  expect(cards()[1]).toMatchObject({ ask: { kind: 'permission', tool: 'Edit' } });
});

it('comes to another plan with what is to change, and asks again', async () => {
  await answers(no('test it first'));
  expect(watch.controls?.mode).toBe('plan');
  await pass(20_000);
  expect(watch.shown().filter((row) => row.startsWith('user:'))).toEqual([
    'user:fix the sign-in',
    'user:test it first',
  ]);
  // The first stands as it was said.
  expect(watch.shown()).toContain(`assistant:${PLAN}`);
  expect(cards()).toMatchObject([
    { ask: { plan: `${PLAN}\n4. test it first` }, state: { state: 'pending' } },
  ]);
});

it('is put away without a word, and nothing goes on', async () => {
  await answers(no(' '));
  await pass(20_000);
  expect(cards()).toEqual([]);
  expect(watch.shown().slice(-2)).toEqual([`assistant:${PLAN}`, 'turnEnd:done']);
  expect(watch.status?.state).toBe('idle');
});

it('is passed over by whatever the person says next', async () => {
  expect(await tell(send('問我'))).toEqual({ outcome: 'done' });
  await pass(2000);
  expect(cards()).toMatchObject([{ ask: { kind: 'question' }, state: { state: 'pending' } }]);
});

it('takes no answer that is not one to a plan, nor full access along with it', async () => {
  for (const answer of [yes('bypass'), { kind: 'permission', decision: 'allow' } as const]) {
    const refusal = await answers(answer).then(() => null, toApiError);
    expect(refusal).toMatchObject({ code: 'invalid_request' });
  }
  expect(cards()).toMatchObject([{ state: { state: 'pending' } }]);
});
