import { describe, expect, it } from 'vitest';
import type { ChatItem, ToolItem } from '@/features/claudeChat/chatModel';
import { segmentRows } from '@/features/claudeChat/transcript/rows';
import type { TeamJobEvent, TeamJobItem } from '@/ipc/types';
import { codexChanges, type Entry, isLiveRow, type LiveOwn, readTranscript } from './liveModel';
import { keepUnchanged, liveRows } from './liveRows';

/** Events numbered from 1, a second apart. */
function events(...items: TeamJobItem[]): TeamJobEvent[] {
  return items.map((item, index) => ({
    seq: index + 1,
    at: new Date(Date.UTC(2026, 10, 17, 8, 0, index)).toISOString(),
    item,
  }));
}

function read(items: TeamJobItem[], isRunning = true) {
  const transcript = readTranscript(events(...items), isRunning);
  return { ...transcript, rows: liveRows(transcript.entries) };
}

function own<K extends LiveOwn['kind']>(entries: readonly Entry[], kind: K) {
  return entries.flatMap((entry) =>
    entry.kind === 'own' && entry.live.kind === kind
      ? [entry.live as Extract<LiveOwn, { kind: K }>]
      : [],
  );
}

function chat<K extends ChatItem['kind']>(entries: readonly Entry[], kind: K) {
  return entries.filter((entry): entry is Extract<ChatItem, { kind: K }> => entry.kind === kind);
}

const tool = (id: string, name: string, input: unknown, parent?: string): TeamJobItem => ({
  kind: 'tool',
  id,
  name,
  input,
  ...(parent ? { parent } : {}),
});
const result = (id: string, output: string, isError = false): TeamJobItem => ({
  kind: 'toolResult',
  id,
  output,
  isError,
});

describe('a helper’s words', () => {
  it('join pieces of one streamed message and keep other messages apart', () => {
    const { entries } = read([
      { kind: 'text', text: 'Hel', group: 'm1' },
      { kind: 'text', text: 'lo', group: 'm1' },
      { kind: 'text', text: 'Next', group: 'm2' },
      { kind: 'text', text: 'Plain' },
      { kind: 'text', text: 'Again' },
    ]);
    expect(chat(entries, 'assistant').map((item) => item.text)).toEqual([
      'Hello',
      'Next',
      'Plain',
      'Again',
    ]);
  });

  it('take thinking as the chat’s own thinking rows', () => {
    const { rows } = read([
      { kind: 'thinking', text: 'Let me ' },
      { kind: 'thinking', text: 'look.' },
      { kind: 'text', text: 'Done.' },
    ]);
    expect(rows.map((row) => row.kind)).toEqual(['thinking', 'assistant']);
    expect(rows[0]?.kind === 'thinking' && rows[0].text).toBe('Let me look.');
  });
});

describe('a helper’s calls', () => {
  it('pair each call with its result and group them as the chat does', () => {
    const { rows } = read([
      tool('t1', 'Read', { file_path: '/repo/a.ts' }),
      result('t1', 'line 1'),
      tool('t2', 'Bash', { command: 'npm test', description: 'Run the tests' }),
      result('t2', 'failed', true),
      { kind: 'text', text: 'Fixing.' },
    ]);
    expect(rows.map((row) => row.kind)).toEqual(['tools', 'assistant']);
    const group = rows[0];
    if (group?.kind !== 'tools') throw new Error('expected a group');
    expect(group.tools.map((call) => [call.tool, call.state, call.output])).toEqual([
      ['Read', 'done', 'line 1'],
      ['Bash', 'error', 'failed'],
    ]);
  });

  it('keep a call without a result running while the task runs, and stopped after', () => {
    const items = [tool('t1', 'Bash', { command: 'sleep 99' })];
    expect(chat(read(items, true).entries, 'tool')[0]?.state).toBe('running');
    expect(chat(read(items, false).entries, 'tool')[0]?.state).toBe('stopped');
  });

  it('pair a result with the latest call of its id, as a later run uses ids again', () => {
    const { entries } = read([
      { kind: 'started' },
      tool('item_0', 'Bash', { command: 'ls' }),
      result('item_0', 'a'),
      { kind: 'started' },
      tool('item_0', 'Bash', { command: 'pwd' }),
      result('item_0', '/repo'),
    ]);
    expect(chat(entries, 'tool').map((call) => [call.state, call.output])).toEqual([
      ['done', 'a'],
      ['done', '/repo'],
    ]);
  });

  it('list the files of a change that came without its text (Codex)', () => {
    const input = {
      file_path: '/repo/a.ts',
      changes: [
        { path: '/repo/a.ts', kind: 'update' },
        { path: '/repo/b.ts', kind: 'add' },
        { path: '/repo/c.ts', kind: 'delete' },
      ],
    };
    const { entries } = read([tool('c1', 'Edit', input), result('c1', '')]);
    expect(chat(entries, 'tool')).toEqual([]);
    const [files] = own(entries, 'files');
    expect(files?.files).toEqual([
      { path: '/repo/a.ts', kind: 'update' },
      { path: '/repo/b.ts', kind: 'add' },
      { path: '/repo/c.ts', kind: 'delete' },
    ]);
    expect(files?.call.state).toBe('done');
  });

  it('draw an edit with its text as an edit', () => {
    const input = { file_path: '/repo/a.ts', old_string: 'a', new_string: 'b' };
    expect(codexChanges('Edit', input)).toBeNull();
    expect(codexChanges('Edit', { file_path: '/repo/a.ts', changes: [] })).toEqual([
      { path: '/repo/a.ts', kind: 'update' },
    ]);
    expect(chat(read([tool('e1', 'Edit', input)]).entries, 'tool')).toHaveLength(1);
  });
});

describe('messages to and from the helper', () => {
  it('say who wrote them and open a turn each', () => {
    const { rows } = read([
      { kind: 'message', from: 'leader', text: 'Fix the login form.', images: [] },
      { kind: 'text', text: 'On it.' },
      { kind: 'message', from: 'user', text: 'Also the footer.', images: [], id: 'm1' },
      { kind: 'text', text: 'Sure.' },
    ]);
    const messages = rows.filter(isLiveRow);
    expect(messages.map((row) => row.isPrompt)).toEqual([true, true]);
    expect(messages.map((row) => row.live.kind === 'message' && row.live.from)).toEqual([
      'leader',
      'user',
    ]);
    expect(segmentRows(rows).map((segment) => segment.kind)).toEqual([
      'prompt',
      'turn',
      'prompt',
      'turn',
    ]);
  });

  it('keep the helper’s word to the main account inside its turn, not as a prompt', () => {
    const { rows, entries } = read([
      { kind: 'message', from: 'leader', text: 'Fix the login form.', images: [] },
      { kind: 'text', text: 'On it.' },
      { kind: 'message', from: 'helper', text: 'Add a strength meter too?', images: [] },
      tool('e1', 'Edit', { file_path: '/repo/a.ts', old_string: 'a', new_string: 'b' }),
      result('e1', 'ok'),
      { kind: 'finished', isError: false, text: 'Done.' },
    ]);
    const words = own(entries, 'message');
    expect(words.map((each) => [each.from, each.delivery])).toEqual([
      ['leader', null],
      ['helper', null],
    ]);
    expect(rows.filter(isLiveRow).map((row) => row.isPrompt === true)).toEqual([true, false]);
    expect(segmentRows(rows).map((segment) => segment.kind)).toEqual(['prompt', 'turn']);
    // The turn it sits in still counts the file it changed after it.
    expect(chat(entries, 'turn_summary')[0]?.files).toBe(1);
  });

  it('fold how far a message got into it, the later word winning', () => {
    const message: TeamJobItem = {
      kind: 'message',
      from: 'user',
      text: 'Stop',
      images: [],
      id: 'm1',
    };
    const leader: TeamJobItem = { kind: 'message', from: 'leader', text: 'Task', images: [] };
    const states = (more: TeamJobItem[]) =>
      own(read([leader, message, ...more]).entries, 'message').map((each) => each.delivery);
    expect(states([])).toEqual([null, { state: 'pending', reason: null }]);
    expect(
      states([
        { kind: 'delivery', id: 'm1', state: 'queued' },
        { kind: 'delivery', id: 'm1', state: 'sent' },
        { kind: 'delivery', id: 'm1', state: 'delivered' },
      ])[1],
    ).toEqual({ state: 'delivered', reason: null });
    expect(
      states([{ kind: 'delivery', id: 'm1', state: 'failed', reason: 'The run ended.' }])[1],
    ).toEqual({ state: 'failed', reason: 'The run ended.' });
    expect(states([{ kind: 'delivery', id: 'other', state: 'sent' }])[1]?.state).toBe('pending');
  });
});

describe('a program’s output', () => {
  it('runs together in one block until something else comes', () => {
    const { rows } = read([
      { kind: 'output', stream: 'stdout', text: 'one' },
      { kind: 'output', stream: 'stderr', text: 'two' },
      { kind: 'todos', items: [] },
      { kind: 'output', stream: 'stdout', text: 'three' },
      { kind: 'notice', text: 'Retrying', isError: false },
      { kind: 'output', stream: 'stdout', text: 'four' },
    ]);
    const blocks = rows.filter(isLiveRow).map((row) => row.live);
    expect(blocks.map((live) => live.kind)).toEqual(['output', 'notice', 'output']);
    const [first] = blocks;
    expect(first?.kind === 'output' && first.chunks.map((chunk) => chunk.text)).toEqual([
      'one',
      'two',
      'three',
    ]);
  });
});

describe('the end of a turn', () => {
  it('closes the turn with its numbers and does not repeat the last words', () => {
    const { rows } = read([
      { kind: 'message', from: 'leader', text: 'Task', images: [] },
      tool('t1', 'Edit', { file_path: '/repo/a.ts', old_string: 'a', new_string: 'b' }),
      result('t1', 'ok'),
      { kind: 'text', text: 'All done.\n\nThe form validates now.', group: 'g' },
      {
        kind: 'finished',
        isError: false,
        text: 'All done. The form validates now.',
        durationMs: 61_000,
        inputTokens: 1200,
        outputTokens: 300,
      },
    ]);
    expect(rows.filter((row) => row.kind === 'assistant')).toHaveLength(1);
    const summary = rows[rows.length - 1];
    expect(summary).toMatchObject({
      kind: 'turn_summary',
      files: 1,
      durationMs: 61_000,
      tokens: { input: 1200, output: 300, cacheRead: 0, cacheWrite: 0 },
      costUsd: null,
    });
  });

  it('shows a report the helper did not say before, and an error as an error', () => {
    const report = read([
      { kind: 'output', stream: 'stdout', text: 'working' },
      { kind: 'finished', isError: false, text: 'Report: all green.' },
    ]);
    expect(chat(report.entries, 'assistant').map((item) => item.text)).toEqual([
      'Report: all green.',
    ]);
    const failed = read([
      tool('t1', 'Bash', { command: 'make' }),
      { kind: 'finished', isError: true, text: 'Out of credits' },
    ]);
    expect(own(failed.entries, 'failed')).toEqual([{ kind: 'failed', text: 'Out of credits' }]);
    expect(chat(failed.entries, 'tool')[0]?.state).toBe('stopped');
    expect(chat(failed.entries, 'assistant')).toEqual([]);
  });

  it('marks each run, and stops what the run before left open', () => {
    const { entries } = read([
      { kind: 'started', model: 'claude-opus' },
      tool('t1', 'Bash', { command: 'sleep 99' }),
      { kind: 'started' },
    ]);
    expect(own(entries, 'run')).toEqual([
      { kind: 'run', run: 1, model: 'claude-opus' },
      { kind: 'run', run: 2, model: null },
    ]);
    expect(chat(entries, 'tool')[0]?.state).toBe('stopped');
  });
});

describe('subagents', () => {
  it('keep their steps under their own row, out of the main run of calls', () => {
    const { rows } = read([
      tool('t1', 'Read', { file_path: '/repo/a.ts' }),
      result('t1', 'x'),
      tool('agent', 'Task', { description: 'Explore the repo', prompt: 'Find the form' }),
      tool('s1', 'Grep', { pattern: 'form' }, 'agent'),
      { kind: 'text', text: 'Found it', parent: 'agent' },
      result('s1', 'a.ts'),
      tool('t2', 'Read', { file_path: '/repo/b.ts' }),
      result('agent', 'The form is in a.ts'),
    ]);
    expect(rows.map((row) => (isLiveRow(row) ? row.live.kind : row.kind))).toEqual([
      'tools',
      'subagent',
      'tools',
    ]);
    const subagent = rows.find(isLiveRow)?.live;
    if (subagent?.kind !== 'subagent') throw new Error('expected a subagent');
    expect(subagent.call).toMatchObject({ state: 'done', output: 'The form is in a.ts' });
    expect(
      subagent.steps.map((step) => (step.kind === 'call' ? step.call.state : step.text)),
    ).toEqual(['done', 'Found it']);
  });

  it('get a row of their own when their call came before what was read', () => {
    const { rows } = read([
      tool('s1', 'Grep', { pattern: 'x' }, 'gone'),
      { kind: 'thinking', text: 'Hmm', parent: 'gone' },
    ]);
    expect(rows).toHaveLength(1);
    const subagent = rows.find(isLiveRow)?.live;
    expect(subagent?.kind === 'subagent' && subagent.steps.map((step) => step.kind)).toEqual([
      'call',
      'thinking',
    ]);
  });
});

describe('the task list', () => {
  it('is the latest one the helper wrote', () => {
    const { todos, rows } = read([
      { kind: 'todos', items: [{ content: 'One', status: 'pending' }] },
      {
        kind: 'todos',
        items: [
          { content: 'One', status: 'completed' },
          { content: 'Two', status: 'in_progress', activeForm: 'Doing two' },
        ],
      },
    ]);
    expect(todos.map((todo) => todo.status)).toEqual(['completed', 'in_progress']);
    expect(rows).toEqual([]);
  });

  it('belongs to the turn that wrote it: the next one has none until it writes its own', () => {
    const unfinished: TeamJobItem = {
      kind: 'todos',
      items: [
        { content: 'One', status: 'in_progress' },
        { content: 'Two', status: 'pending' },
      ],
    };
    const finished: TeamJobItem = { kind: 'finished', isError: false, text: 'Paused.' };
    expect(read([{ kind: 'started' }, unfinished, finished]).todos).toEqual([]);
    expect(read([{ kind: 'started' }, unfinished, finished, { kind: 'started' }]).todos).toEqual(
      [],
    );
    // Codex starts its thread once: a turn after another begins where that one finished.
    expect(read([{ kind: 'started' }, unfinished, finished, unfinished]).todos).toHaveLength(2);
  });
});

describe('reading again', () => {
  it('keeps the items that did not change', () => {
    const call = tool('t1', 'Read', { file_path: '/a' });
    const first = readTranscript(events(call), true);
    const kept = keepUnchanged(first.entries, new Map());
    const again = readTranscript(events(call, { kind: 'text', text: 'x' }), true);
    const next = keepUnchanged(again.entries, kept.items);
    expect(next.entries[0]).not.toBe(again.entries[0]);
    expect(next.entries[0]).toBe(kept.entries[0]);
    const done = readTranscript(events(call, result('t1', 'ok')), true);
    const changed = keepUnchanged(done.entries, next.items).entries[0] as ToolItem;
    expect(changed).not.toBe(kept.entries[0]);
    expect(changed.state).toBe('done');
  });
});
