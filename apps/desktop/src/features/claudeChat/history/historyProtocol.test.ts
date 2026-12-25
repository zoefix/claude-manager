import { describe, expect, it } from 'vitest';
import { withAttachments } from '../attachmentNote';
import { parseBridgeLine } from '../protocol';
import { historyChatItems, parseHistoryMessage, parseSessionId } from './historyProtocol';

const ID = '11111111-2222-4333-8444-555555555555';

describe('parseSessionId', () => {
  it('takes only an id, since it ends up on a command line', () => {
    expect(parseSessionId(ID)).toBe(ID);
    for (const bad of ['--dangerously-skip-permissions', `${ID} --x`, '../x', '', 1, null]) {
      expect(parseSessionId(bad)).toBeNull();
    }
  });
});

describe('parseHistoryMessage', () => {
  it('marks a session that only ran headless, and nothing else', () => {
    const message = parseHistoryMessage({
      type: 'history_list',
      requestId: 'h-2',
      isPartial: false,
      sessions: [
        { id: ID, title: 'Script', prompt: 'Run', updatedAt: 5, headless: true },
        { id: ID, title: 'Typed', prompt: 'Hi', updatedAt: 4, headless: 'yes' },
      ],
    });
    const sessions = message?.type === 'history_list' ? message.sessions : [];
    expect(sessions.map((session) => session.isHeadless)).toEqual([true, undefined]);
  });

  it('marks one as the daemon passes it on, too', () => {
    const row = { id: ID, title: 'Script', prompt: 'Run', updatedAt: 5 };
    const message = parseHistoryMessage({
      type: 'history_list',
      requestId: 'h-2',
      sessions: [{ ...row, isHeadless: true }, { ...row, isHeadless: 'yes' }, row],
    });
    const sessions = message?.type === 'history_list' ? message.sessions : [];
    expect(sessions.map((session) => session.isHeadless)).toEqual([true, undefined, undefined]);
  });

  it('reads a list and drops rows it cannot trust', () => {
    const message = parseHistoryMessage({
      type: 'history_list',
      requestId: 'h-1',
      isPartial: true,
      sessions: [
        { id: ID, title: 'Title', prompt: 'First', updatedAt: 5 },
        { id: '--resume', title: 'Bad id', updatedAt: 5 },
        { id: ID, title: 7, updatedAt: 5 },
        { id: ID, title: 'No time' },
        'junk',
      ],
    });
    expect(message).toEqual({
      type: 'history_list',
      requestId: 'h-1',
      isPartial: true,
      sessions: [{ id: ID, title: 'Title', prompt: 'First', updatedAt: 5 }],
    });
  });

  it('keeps a session nothing names yet', () => {
    const message = parseHistoryMessage({
      type: 'history_list',
      requestId: 'h-1',
      sessions: [{ id: ID, title: '', prompt: '', updatedAt: 5 }],
    });
    expect(message).toMatchObject({
      sessions: [{ id: ID, title: '', prompt: '', updatedAt: 5 }],
    });
  });

  it('cuts long titles and many rows', () => {
    const row = { id: ID, title: 'x'.repeat(500), updatedAt: 1 };
    const message = parseHistoryMessage({
      type: 'history_list',
      requestId: 'h-1',
      sessions: Array.from({ length: 500 }, () => row),
    });
    expect(message?.type === 'history_list' && message.sessions.length).toBe(200);
    expect(message?.type === 'history_list' && message.sessions[0]?.title.length).toBe(200);
  });

  it('needs a request id', () => {
    expect(parseHistoryMessage({ type: 'history_failed' })).toBeNull();
    expect(parseHistoryMessage({ type: 'something', requestId: 'h-1' })).toBeNull();
  });

  it('reads the items of a chunk', () => {
    const message = parseHistoryMessage({
      type: 'history_chunk',
      requestId: 'h-1',
      items: [
        { k: 'user', text: 'hi', images: 2.5 },
        { k: 'text', text: '' },
        { k: 'tool', id: 't', name: 'Read', input: { a: 1 }, output: 'o', isError: true },
        { k: 'tool', name: 'NoId' },
        { k: 'stopped' },
        { k: 'unknown' },
      ],
    });
    expect(message?.type === 'history_chunk' && message.items).toEqual([
      { k: 'user', text: 'hi', images: 2, ref: null },
      {
        k: 'tool',
        id: 't',
        name: 'Read',
        input: { a: 1 },
        output: 'o',
        isError: true,
        isOpen: false,
        ended: null,
        agentRun: null,
      },
      { k: 'stopped' },
    ]);
  });

  it('reads what a saved subagent ran on, and nothing when the model is missing or unsound', () => {
    const agent = { k: 'tool', id: 't', name: 'Agent', input: {}, output: '' };
    const runs = (items: object[]) => {
      const message = parseHistoryMessage({ type: 'history_chunk', requestId: 'h-1', items });
      return message?.type === 'history_chunk'
        ? message.items.map((item) => (item.k === 'tool' ? item.agentRun : undefined))
        : [];
    };
    expect(
      runs([
        { ...agent, agentModel: 'claude-opus-5-5', agentEffort: 'high' },
        { ...agent, agentModel: 'claude-haiku-5-5' },
        { ...agent, agentModel: 'claude-haiku-5-5', agentEffort: 'x'.repeat(300) },
        { ...agent, agentEffort: 'high' },
        { ...agent, agentModel: 'm'.repeat(300), agentEffort: 'high' },
        { ...agent, agentModel: 7 },
      ]),
    ).toEqual([
      { model: 'claude-opus-5-5', effort: 'high' },
      { model: 'claude-haiku-5-5', effort: null },
      { model: 'claude-haiku-5-5', effort: null },
      null,
      null,
      null,
    ]);
  });

  it('reads it as the daemon passes it on, too', () => {
    const agent = { k: 'tool', id: 't', name: 'Agent', input: {}, output: '' };
    const items = [
      { ...agent, agentRun: { model: 'claude-opus-5-5', effort: 'high' } },
      { ...agent, agentRun: { model: 'claude-haiku-5-5', effort: null } },
      { ...agent, agentRun: { effort: 'high' } },
      { ...agent, agentRun: null },
      { ...agent, agentRun: 'claude-opus-5-5' },
    ];
    const message = parseHistoryMessage({ type: 'history_chunk', requestId: 'h-1', items });
    const read = message?.type === 'history_chunk' ? message.items : [];
    expect(read.map((item) => (item.k === 'tool' ? item.agentRun : undefined))).toEqual([
      { model: 'claude-opus-5-5', effort: 'high' },
      { model: 'claude-haiku-5-5', effort: null },
      null,
      null,
      null,
    ]);
  });

  it('reads how large each image is drawn, and nothing it cannot trust', () => {
    const sizesOf = (images: number, sizes: unknown) => {
      const items = [{ k: 'user', text: 'look', images, sizes }];
      const message = parseHistoryMessage({ type: 'history_chunk', requestId: 'h-1', items });
      const [item] = message?.type === 'history_chunk' ? message.items : [];
      return item?.k === 'user' ? item.sizes : null;
    };
    const wide = { width: 1600, height: 1000 };
    expect(sizesOf(2, [[1600, 1000], null])).toEqual([wide, null]);
    const unsound = [
      [0, 10],
      [10, -1],
      [10.5, 10],
      [65_536, 10],
      ['1600', 1000],
      [1600],
      [1600, 1000, 1],
      { width: 1600, height: 1000 },
      'auto',
    ];
    for (const size of unsound) expect(sizesOf(2, [[1600, 1000], size])).toEqual([wide, null]);
    // Which is whose goes by their order alone, so there is one for each or none.
    for (const sizes of [[[1600, 1000]], [[1600, 1000], null, null], [null, null], {}, 'x', null]) {
      expect(sizesOf(2, sizes)).toBeUndefined();
    }
    const many = Array.from({ length: 100 }, () => [1600, 1000]);
    expect(sizesOf(105, many)).toHaveLength(100);
    expect(sizesOf(0, [])).toBeUndefined();
  });

  it('comes through the same door as every other line', () => {
    const line = JSON.stringify({ type: 'history_end', requestId: 'h-1', chunks: 2 });
    expect(parseBridgeLine(line)).toEqual({
      type: 'history_end',
      requestId: 'h-1',
      chunks: 2,
      isPartial: false,
    });
  });
});

describe('historyChatItems', () => {
  it('becomes the rows a live conversation uses', () => {
    const tool = { k: 'tool', id: 't', name: 'Bash', input: {}, output: 'x' } as const;
    expect(
      historyChatItems(
        [
          { k: 'user', text: 'hi', images: 1, ref: ID },
          { k: 'text', text: 'hello' },
          { k: 'thinking', text: 'hm' },
          { ...tool, isError: false, isOpen: false, ended: null, agentRun: null },
          { ...tool, isError: true, isOpen: false, ended: null, agentRun: null },
          { ...tool, isError: false, isOpen: true, ended: null, agentRun: null },
          { k: 'stopped' },
        ],
        ID,
      ).map((item) => (item.kind === 'tool' ? `tool:${item.state}` : item.kind)),
    ).toEqual([
      'user',
      'assistant',
      'thinking',
      'tool:done',
      'tool:error',
      'tool:stopped',
      'notice',
    ]);
  });

  it('hands a saved subagent’s model on to its row, and nothing when there is none', () => {
    const tool = { k: 'tool', id: 't', name: 'Agent', input: {}, output: '' } as const;
    const [named, unnamed] = historyChatItems(
      [
        {
          ...tool,
          isError: false,
          isOpen: false,
          ended: null,
          agentRun: { model: 'claude-opus-5-5', effort: 'max' },
        },
        { ...tool, isError: false, isOpen: false, ended: null, agentRun: null },
      ],
      ID,
    );
    expect(named).toMatchObject({ agentRun: { model: 'claude-opus-5-5', effort: 'max' } });
    expect(unnamed).not.toHaveProperty('agentRun');
  });

  it('points a saved message at its images, and only with an id to find them by', () => {
    const [found, lost] = historyChatItems(
      [
        { k: 'user', text: 'a', images: 2, ref: 'ref-1' },
        { k: 'user', text: 'b', images: 2, ref: null },
      ],
      ID,
    );
    expect(found).toMatchObject({ savedImages: { session: ID, ref: 'ref-1', count: 2 } });
    expect(lost).not.toHaveProperty('savedImages');
  });

  it('says how large a saved message’s images are when its session does', () => {
    const sizes = [{ width: 1600, height: 1000 }, null];
    const [told, untold] = historyChatItems(
      [
        { k: 'user', text: 'a', images: 2, ref: 'ref-1', sizes },
        { k: 'user', text: 'b', images: 2, ref: 'ref-2' },
      ],
      ID,
    );
    expect(told).toMatchObject({ savedImages: { ref: 'ref-1', count: 2, sizes } });
    expect(untold).toMatchObject({ savedImages: { ref: 'ref-2', count: 2 } });
    expect(untold).not.toHaveProperty('savedImages.sizes');
  });

  it('shows Claude’s own moves into and out of a worktree as the rows a live session shows', () => {
    const call = { k: 'tool', isError: false, isOpen: false, ended: null, agentRun: null } as const;
    const tool = (id: string, name: string, input: unknown) =>
      ({ ...call, id, name, input, output: 'done' }) as const;
    expect(
      historyChatItems(
        [
          tool('a', 'EnterWorktree', { name: 'fix-login' }),
          tool('b', 'EnterWorktree', { path: '/repo/.claude/worktrees/by-path' }),
          tool('c', 'EnterWorktree', {}),
          tool('d', 'ExitWorktree', { action: 'keep' }),
        ],
        ID,
      ),
    ).toEqual(
      [
        { kind: 'worktree', id: 'history-0', change: 'entered', name: 'fix-login' },
        { kind: 'worktree', id: 'history-1', change: 'entered', name: 'by-path' },
        { kind: 'worktree', id: 'history-2', change: 'entered', name: '' },
        { kind: 'worktree', id: 'history-3', change: 'left', name: '' },
      ].map((row) => ({ ...row, branch: null, base: null, defaultBranch: null })),
    );
  });

  it('leaves a failed or unfinished move the tool row it was', () => {
    const call = { k: 'tool', id: 't', name: 'EnterWorktree', input: { name: 'x' }, output: '' };
    const rest = { ended: null, agentRun: null } as const;
    const [failed, open] = historyChatItems(
      [
        { ...call, ...rest, k: 'tool', isError: true, isOpen: false },
        { ...call, ...rest, k: 'tool', isError: false, isOpen: true },
      ],
      ID,
    );
    expect(failed).toMatchObject({ kind: 'tool', tool: 'EnterWorktree', state: 'error' });
    expect(open).toMatchObject({ kind: 'tool', tool: 'EnterWorktree', state: 'stopped' });
  });
});

describe('image messages', () => {
  it('fails an oversized chunk rather than cut it, which would draw half an image', () => {
    const data = 'A'.repeat(1024 * 1024 + 1);
    expect(parseHistoryMessage({ type: 'history_image_chunk', requestId: 'h-1', data })).toEqual({
      type: 'history_failed',
      requestId: 'h-1',
    });
  });

  it('takes the kinds a browser draws without running anything', () => {
    for (const mediaType of ['image/png', 'image/jpeg', 'image/gif', 'image/webp']) {
      expect(
        parseHistoryMessage({ type: 'history_image_end', requestId: 'h-1', chunks: 1, mediaType }),
      ).toEqual({ type: 'history_image_end', requestId: 'h-1', chunks: 1, mediaType });
    }
  });

  it('treats anything else as a failure', () => {
    for (const mediaType of ['image/svg+xml', 'text/html', '', 1]) {
      expect(
        parseHistoryMessage({ type: 'history_image_end', requestId: 'h-1', chunks: 1, mediaType }),
      ).toEqual({ type: 'history_failed', requestId: 'h-1' });
    }
  });
});

describe('a message that carried files', () => {
  const path = '/home/claude/.cache/cm/attachments/a.pdf';
  const sent = withAttachments('look', [path]);

  it('comes back without its note, in the past conversation and for the box of a copy', () => {
    const [row] = historyChatItems([{ k: 'user', text: sent, images: 0, ref: null }], ID);
    expect(row).toMatchObject({ kind: 'user', text: `look\n- ${path}` });
    const copied = parseHistoryMessage({
      type: 'session_copied',
      requestId: 'h-1',
      id: ID,
      prompt: sent,
      images: 0,
    });
    expect(copied).toMatchObject({ prompt: `look\n- ${path}` });
  });
});
