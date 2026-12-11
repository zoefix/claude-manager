import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { ChatItem, ToolItem } from '../chatModel';
import { groupRows } from '../transcript/rows';
import { boardCallOf, boardCardKind } from './boardCall';
import { crewToolOf } from './crewTools';
import { crewStepTitle } from './crewWords';

let calls = 0;

function board(input: object, patch: Partial<ToolItem> = {}): ToolItem {
  calls += 1;
  return {
    kind: 'tool',
    id: `call-${calls}`,
    tool: 'mcp__crew__board',
    input,
    output: '',
    state: 'done',
    ...patch,
  } as ToolItem;
}

const t = i18n.t.bind(i18n);

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('駕駛員 on the board', () => {
  it('is a crew call', () => {
    expect(crewToolOf('mcp__crew__board')).toBe('board');
  });

  it('reads what it asked for and whom it reached', () => {
    const call = board(
      {
        op: 'post',
        kind: 'warning',
        to: ['t00002', 'all'],
        text: 'API 改了',
        paths: ['src/api.rs'],
      },
      {
        output: JSON.stringify({
          posted: 'p1',
          thread: 'h1abc',
          reached: [{ to: '前端' }, { to: '測試' }],
        }),
      },
    );
    expect(boardCallOf(call)).toEqual({
      op: 'post',
      kind: 'warning',
      to: ['t00002'],
      isToLead: false,
      isToAll: true,
      text: 'API 改了',
      thread: null,
      state: null,
      reached: ['前端', '測試'],
      answeredThread: 'h1abc',
      isRepeated: false,
    });
  });

  it('reads everyone and 駕駛員 as the daemon does, with or without @, in any case', () => {
    const to = (list: string[]) => boardCallOf(board({ op: 'post', kind: 'warning', to: list }));
    expect(to(['@all'])).toMatchObject({ isToAll: true, to: [] });
    expect(to(['Everyone'])).toMatchObject({ isToAll: true, to: [] });
    expect(to(['@everyone', '@後端'])).toMatchObject({ isToAll: true, to: ['後端'] });
    expect(to(['@Pilot', 'lead'])).toMatchObject({ isToLead: true, to: [] });
  });

  it('says a repeated post posted nothing', () => {
    const repeated = board(
      { op: 'post', kind: 'decision', to: ['all'], text: '用 403' },
      {
        output: JSON.stringify({
          posted: false,
          why: 'you posted the same words within 30 minutes',
        }),
      },
    );
    expect(boardCallOf(repeated).isRepeated).toBe(true);
    expect(crewStepTitle(repeated, false, t)).toBe('同樣的話 30 分鐘內貼過，沒有再送');
  });

  it('is a card when it decides, warns, asks or settles, a quiet line when it reads or answers', () => {
    const kind = (input: object) => boardCardKind(boardCallOf(board(input)));
    expect(kind({ op: 'post', kind: 'decision', text: '用 403' })).toBe('decided');
    expect(kind({ op: 'settle', thread: 'h1abc', state: 'decided', text: '用 403' })).toBe(
      'decided',
    );
    expect(kind({ op: 'settle', thread: 'h1abc', state: 'closed' })).toBe('closed');
    expect(kind({ op: 'post', kind: 'warning', text: 'x' })).toBe('warned');
    expect(kind({ op: 'post', kind: 'answer', text: 'x' })).toBeNull();
    expect(kind({ op: 'read' })).toBeNull();
    const rows = groupRows(
      [
        board({ op: 'read' }),
        board({ op: 'post', kind: 'answer', thread: 'h1abc', text: '好' }),
        board({ op: 'post', kind: 'decision', text: '用 403' }),
      ] as ChatItem[],
      true,
    );
    expect(rows.map((row) => row.kind)).toEqual(['crewSteps', 'crewCard']);
  });

  it('says what it did in plain words', () => {
    const title = (input: object, output = '') => crewStepTitle(board(input, { output }), false, t);
    expect(title({ op: 'read' })).toBe('看了討論板');
    expect(title({ op: 'post', kind: 'answer', thread: 'h1abc', text: '好' })).toBe(
      '在討論板回覆了',
    );
    expect(title({ op: 'post', kind: 'decision', text: '用 403' })).toBe('在討論板決定了');
    expect(title({ op: 'post', kind: 'warning', to: ['all'], text: 'x' })).toBe(
      '在討論板提醒了全體',
    );
    expect(
      title(
        { op: 'post', kind: 'warning', text: 'x' },
        JSON.stringify({ reached: [{ to: '前端' }, { to: '後端' }] }),
      ),
    ).toBe('在討論板提醒了 2 個任務');
    expect(
      title(
        { op: 'post', kind: 'question', to: ['t00003'], text: 'x' },
        JSON.stringify({ reached: [{ to: '後端' }] }),
      ),
    ).toBe('在討論板問了「後端」');
    expect(title({ op: 'settle', thread: 'h1abc', state: 'closed' })).toBe('收起了一串討論');
  });
});
