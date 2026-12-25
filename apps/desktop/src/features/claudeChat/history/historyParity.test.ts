// The daemon passes on what the bridge answers about past sessions in names of its own
// (`crates/cm-chat/src/wire/history.rs`). `crates/cm-chat/tests/fixtures/past_sessions.json` has
// each answer as the bridge gives it and as the daemon passes it on, which the daemon's tests
// check: this page reads the same out of both, and nothing that is not in there.
// The app's types leave Node out (`tsconfig.json`): what this needs of it comes in untyped.
// @ts-expect-error
import { readFileSync } from 'node:fs';
// @ts-expect-error
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { parseHistoryMessage } from './historyProtocol';

type Line = Record<string, unknown>;

interface Answer {
  name: string;
  bridge: Line;
  daemon: Line;
}

// Vitest runs in the app's folder.
// @ts-expect-error
const FILE = resolve(process.cwd(), '../../crates/cm-chat/tests/fixtures/past_sessions.json');
const { cases }: { cases: Answer[] } = JSON.parse(readFileSync(FILE, 'utf8'));

const passedOn = cases.map(({ daemon }) => parseHistoryMessage(daemon));

/** `value` as it is, noting in `reads` each field that is read of it, and whether it is there. */
function watched<T>(value: T, at: string, reads: Map<string, boolean>): T {
  if (typeof value !== 'object' || value === null) return value;
  return new Proxy(value, {
    get(target, key) {
      const found: unknown = Reflect.get(target, key);
      if (typeof key !== 'string') return found;
      if (Array.isArray(target)) return watched(found, at, reads);
      const kind = 'k' in target ? `.${target.k}` : '';
      const field = `${at}${kind}.${key}`;
      reads.set(field, reads.get(field) === true || key in target);
      return watched(found, field, reads);
    },
  });
}

describe('an answer about past sessions, as the daemon passes it on', () => {
  it.each(cases)('reads as the bridge’s own: $name', ({ bridge, daemon }) => {
    const read = parseHistoryMessage(daemon);
    expect(read).not.toBeNull();
    expect(read).toEqual(parseHistoryMessage(bridge));
  });

  it('has every field the page reads, but for those only the bridge calls so', () => {
    const reads = new Map<string, boolean>();
    for (const { daemon } of cases) {
      parseHistoryMessage(watched(daemon, String(daemon.type), reads));
    }
    const missing = [...reads].filter(([, isThere]) => !isThere).map(([field]) => field);
    expect(missing.sort()).toEqual([
      'history_chunk.items.tool.agentEffort',
      'history_chunk.items.tool.agentModel',
      'history_list.sessions.headless',
    ]);
  });

  it('says which only ever ran by a command, and leaves none out that nothing names', () => {
    const lists = passedOn.filter((message) => message?.type === 'history_list');
    const sessions = lists.flatMap((message) => message.sessions);
    expect(sessions.map(({ title, isHeadless }) => [title, isHeadless === true])).toEqual([
      ['Fix the login', false],
      ['Nightly report', true],
      ['', false],
    ]);
  });

  it('says what a subagent ran on', () => {
    const chunks = passedOn.filter((message) => message?.type === 'history_chunk');
    const calls = chunks.flatMap(({ items }) => items).filter((item) => item.k === 'tool');
    expect(calls.map(({ agentRun }) => agentRun)).toEqual([
      { model: 'claude-haiku-5-5', effort: 'medium' },
      null,
      null,
    ]);
  });
});
