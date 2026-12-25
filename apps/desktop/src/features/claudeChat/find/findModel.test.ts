import { describe, expect, it } from 'vitest';
import type { ChatItem, NoticeCode } from '../chatModel';
import { NOT_KEPT } from '../viewer/attachmentsNotKept';
import { findMatches, findTargets, MAX_FIND_MATCHES } from './findModel';

const target = (itemId: string, text: string) => ({ itemId, text });

describe('findMatches', () => {
  it('matches literally, ignoring case, left to right, without overlaps', () => {
    const { matches, isCapped } = findMatches(
      [target('a', 'Needle needle NEEDLE'), target('b', 'aaaa'), target('c', 'a.b a+b')],
      'needle',
    );
    expect(matches).toEqual([
      { itemId: 'a', index: 0 },
      { itemId: 'a', index: 1 },
      { itemId: 'a', index: 2 },
    ]);
    expect(isCapped).toBe(false);
    expect(findMatches([target('b', 'aaaa')], 'aa').matches).toHaveLength(2);
    expect(findMatches([target('c', 'a.b a+b')], 'a+b').matches).toEqual([
      { itemId: 'c', index: 0 },
    ]);
  });

  it('matches nothing for a query of whitespace only', () => {
    expect(findMatches([target('a', '   ')], '  ')).toEqual({ matches: [], isCapped: false });
    expect(findMatches([target('a', 'x')], '')).toEqual({ matches: [], isCapped: false });
  });

  it('keeps 2000 matches and says there were more', () => {
    const many = findMatches([target('a', 'x'.repeat(MAX_FIND_MATCHES + 5))], 'x');
    expect(many.matches).toHaveLength(MAX_FIND_MATCHES);
    expect(many.isCapped).toBe(true);
    const exact = findMatches([target('a', 'x'.repeat(MAX_FIND_MATCHES))], 'x');
    expect(exact.isCapped).toBe(false);
  });
});

describe('findTargets', () => {
  const tool = (over: Partial<Extract<ChatItem, { kind: 'tool' }>>): ChatItem => ({
    kind: 'tool',
    id: 'tool-1',
    tool: 'Bash',
    input: { command: 'cargo test', options: { nested: ['deep'] }, count: 3 },
    state: 'done',
    output: 'test result: ok',
    ...over,
  });

  it('gives each kind of row its words, folded parts included', () => {
    const items: ChatItem[] = [
      { kind: 'user', id: 'u', text: 'find the needle', images: [] },
      { kind: 'assistant', id: 'a', text: '**bold** answer' },
      { kind: 'thinking', id: 't', text: 'pondering', startedAt: 0, endedAt: 1 },
      { kind: 'command', id: 'c', name: 'compact', text: 'Compacted.' },
      tool({
        detail: {
          kind: 'bash',
          stdout: 'line one',
          stderr: 'warn',
          isInterrupted: false,
          note: '',
          cutChars: 0,
        },
      }),
      {
        kind: 'request',
        id: 'r',
        request: 'plan',
        tool: 'ExitPlanMode',
        input: { plan: 'Step one' },
        canRemember: false,
        state: 'allowed',
        summary: 'Approved',
        suggestions: [],
      },
      { kind: 'notice', id: 'n', code: 'turn_error', detail: 'weekly limit' },
      {
        kind: 'task_result',
        id: 'tr',
        taskId: 'x',
        taskKind: 'shell',
        title: 'npm run build',
        state: 'done',
        summary: 'Background command completed',
        durationMs: 10,
      },
      {
        kind: 'worktree',
        id: 'w',
        change: 'created',
        name: 'fix-login',
        branch: 'worktree-fix-login',
        base: null,
        defaultBranch: 'main',
      },
    ];
    expect(findTargets(items)).toEqual([
      { itemId: 'u', text: 'find the needle' },
      { itemId: 'a', text: '**bold** answer' },
      { itemId: 't', text: 'pondering' },
      { itemId: 'c', text: '/compact\nCompacted.' },
      { itemId: 'tool-1', text: 'cargo test\ndeep\ntest result: ok\nline one\nwarn' },
      { itemId: 'r', text: 'Approved\nStep one' },
      { itemId: 'n', text: 'weekly limit' },
      { itemId: 'tr', text: 'npm run build' },
      { itemId: 'w', text: 'fix-login\nworktree-fix-login\nmain' },
    ]);
  });

  it('searches a notice for the words it shows, never for a code it stands for', () => {
    const notice = (code: NoticeCode, detail: string): ChatItem => ({
      kind: 'notice',
      id: `${code}-${detail}`,
      code,
      detail,
    });
    const shown = [
      notice('submit_failed', 'the CLI’s own words'),
      notice('file_failed', 'notes.txt'),
      notice('disk_full', '/dev/vda1'),
    ];
    expect(findTargets(shown).map((target) => target.text)).toEqual([
      'the CLI’s own words',
      'notes.txt',
      '/dev/vda1',
    ]);
    expect(
      findTargets([
        notice('full_access_ended', 'default'),
        notice('mode_switch_failed', 'plan'),
        notice('submit_failed', 'accountStopped'),
        notice('file_failed', NOT_KEPT),
      ]),
    ).toEqual([]);
  });

  it('searches a diff’s lines and a search’s sources', () => {
    const patch = tool({
      id: 'p',
      tool: 'Edit',
      input: { file_path: '/a.rs' },
      output: '',
      detail: {
        kind: 'patch',
        path: '/a.rs',
        hunks: [{ oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: ['-old', '+new'] }],
        isNewFile: false,
        cutLines: 0,
      },
    });
    const search = tool({
      id: 's',
      tool: 'WebSearch',
      input: { query: 'tauri' },
      output: '',
      detail: { kind: 'sources', query: 'tauri', sources: [{ title: 'Docs', url: 'https://x' }] },
    });
    expect(findTargets([patch, search])).toEqual([
      { itemId: 'p', text: '/a.rs\n/a.rs\n-old\n+new' },
      { itemId: 's', text: 'tauri\ntauri\nDocs\nhttps://x' },
    ]);
  });

  it('leaves out waiting cards and summary lines', () => {
    const items: ChatItem[] = [
      {
        kind: 'request',
        id: 'r',
        request: 'permission',
        tool: 'Bash',
        input: { command: 'rm -rf' },
        canRemember: false,
        state: 'pending',
        summary: '',
        suggestions: [],
      },
      { kind: 'turn_summary', id: 's', files: 1, durationMs: 1, tokens: null, costUsd: null },
      { kind: 'assistant', id: 'a', text: '' },
    ];
    expect(findTargets(items)).toEqual([]);
  });

  it('searches a message’s files by name, not by where they are kept', () => {
    const path = `/home/leah/.cache/cm/attachments/${'a'.repeat(32)}/report.pdf`;
    const items: ChatItem[] = [{ kind: 'user', id: 'u', text: `read it\n- ${path}`, images: [] }];
    expect(findTargets(items)).toEqual([{ itemId: 'u', text: 'report.pdf\nread it' }]);
  });

  it('searches a report by whose it is and what it said, not by what only its agent was told', () => {
    const text = [
      '[Sub-session update]',
      '"Docs" (id s-1), with Codex, finished a turn. Its last reply:\n> The needle.',
      '"Keys" (id s-2) took a rest.',
    ].join('\n\n');
    const words = 'Docs\n> The needle.\n"Keys" (id s-2) took a rest.';
    for (const said of [{ isReport: true }, {}] as const) {
      const items: ChatItem[] = [{ kind: 'user', id: 'u', text, images: [], ...said }];
      expect(findTargets(items)).toEqual([{ itemId: 'u', text: words }]);
    }
  });

  it('cuts a row’s words at 256 KiB', () => {
    const [only] = findTargets([{ kind: 'assistant', id: 'a', text: 'y'.repeat(300 * 1024) }]);
    expect(only?.text).toHaveLength(256 * 1024);
  });

  it('works a row out once while it stays the same', () => {
    const item: ChatItem = { kind: 'assistant', id: 'a', text: 'same' };
    expect(findTargets([item])[0]).toBe(findTargets([item])[0]);
  });
});
