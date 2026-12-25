// What the preview's Codex leaves in a conversation where not all goes through: calls that were
// turned down, a warning, and a conversation that is too long.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { ChatAction, ItemBody } from '@/gen/proto';
import { ids } from '../fixtures';
import { createMockConnection, type MockConnection } from '../index';
import { command, openTab, send, TabWatch } from './tabTestKit';

let connection: MockConnection;
let watch: TabWatch;
let tell: (action: ChatAction) => Promise<unknown>;

const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);
const callsIn = ({ items }: TabWatch) =>
  items.flatMap(({ body }) => (body.kind === 'tool' ? [body] : []));
/** What became of each call. */
const told = (call: Extract<ItemBody, { kind: 'tool' }>) =>
  `${call.target}: ${call.isRefused ? 'refused, ' : ''}${call.state}`;

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  await pass(0);
  connection.scenarios.codex.play(2, 'signedIn');
  const { chat } = await openTab(connection, { instance: ids.personal, provider: 'codex' });
  watch = new TabWatch(connection, chat);
  await pass(1000);
  tell = (action) => command(connection, watch.followed ?? chat, action);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

it('turns some calls down without a card, and goes on with the others', async () => {
  await tell(send('拒絕'));
  await pass(20_000);
  const calls = callsIn(watch);
  expect(calls.map(told)).toEqual([
    'auth.rs: done',
    'release.yml: refused, stopped',
    'RELEASING.md: refused, stopped',
    'npm test -- --run src/auth: done',
    'git push origin main: refused, stopped',
    'add_note: refused, stopped',
  ]);
  // Nothing came of them, and what each was to do is there to read.
  for (const call of calls.filter(({ isRefused }) => isRefused)) {
    expect([call.output, call.detail, call.fileChange]).toEqual([undefined, undefined, undefined]);
    expect(Object.keys(call.input as object)).not.toEqual([]);
  }
  expect(watch.items.some(({ body }) => body.kind === 'card')).toBe(false);
  expect(watch.shown().at(-1)).toBe('turnEnd:done');
});

it('leaves a call refused where its card was denied', async () => {
  await tell(send('權限'));
  await pass(1000);
  const card = watch.items.find(({ body }) => body.kind === 'card')?.id ?? '';
  await tell({ kind: 'answer', card, answer: { kind: 'permission', decision: 'deny' } });
  await pass(10_000);
  expect(callsIn(watch).map(told)).toEqual(['npm test -- --run src/auth: refused, stopped']);
});

it('only stops what runs when the person stops it', async () => {
  await tell(send('工具'));
  await pass(700);
  await tell({ kind: 'stop' });
  const [last] = callsIn(watch).slice(-1);
  expect(last?.state).toBe('stopped');
  expect(last?.isRefused).toBeUndefined();
});

it('passes on what Codex warns of, and goes on', async () => {
  await tell(send('提醒'));
  await pass(10_000);
  expect(watch.shown().slice(1)).toEqual([
    'notice:codex_warning:Codex is ignoring 1 unrecognized configuration setting.\n  config.toml: `model_speed`',
    expect.stringMatching(/^assistant:/),
    'turnEnd:done',
  ]);
});

it('ends in an error where the conversation is too long', async () => {
  await tell(send('太長'));
  await pass(3000);
  expect(watch.shown().slice(-2)).toEqual([
    expect.stringMatching(/^notice:turn_error:Prompt is too long · /),
    'turnEnd:error',
  ]);
  expect(watch.status?.state).toBe('idle');
});
