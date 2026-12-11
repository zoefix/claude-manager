import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { ToolItem } from '../chatModel';
import { startedTasks } from './crewTools';
import { startVerifyLines } from './startVerify';

const t = i18n.t.bind(i18n);

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

function start(input: unknown, output?: unknown): ToolItem {
  return {
    kind: 'tool',
    id: 'call-start',
    tool: 'mcp__crew__start',
    input,
    output: output === undefined ? '' : JSON.stringify(output),
    state: output === undefined ? 'running' : 'done',
  } as ToolItem;
}

describe('who verifies a started task', () => {
  it('is the card 駕駛員 named, for one task or the whole call, until the answer says', () => {
    const asked = start({
      verify: '測試',
      tasks: [
        { title: '登入頁', member: '前端' },
        { title: '權杖', member: '後端', verify: false },
      ],
    });
    expect(startedTasks(asked).map((task) => task.verify)).toEqual([
      { kind: 'by', name: '測試', isDefault: false },
      { kind: 'none', reason: 'declined' },
    ]);
  });

  it('is what the answer says: the default verifier, or none and why', () => {
    const answered = start(
      {
        tasks: [
          { title: '登入頁', member: '前端' },
          { title: '審查登入頁', member: '審查' },
        ],
      },
      {
        tasks: [
          {
            id: 't00001',
            verification: { state: 'pending', memberName: '驗證員', chosen: 'default' },
          },
          { id: 't00002', verification: { state: 'skipped', skip: 'review' } },
        ],
      },
    );
    expect(startedTasks(answered).map((task) => task.verify)).toEqual([
      { kind: 'by', name: '驗證員', isDefault: true },
      { kind: 'none', reason: 'review' },
    ]);
    // Not said at all: nothing is claimed.
    expect(startedTasks(start({ title: '文件', member: '文件' }))[0]?.verify).toBeNull();
  });

  it('is said once for all the tasks that share it, else task by task', () => {
    const by = { kind: 'by', name: '測試', isDefault: false } as const;
    expect(
      startVerifyLines(
        [
          { title: '登入頁', verify: by },
          { title: '權杖', verify: by },
        ],
        t,
      ),
    ).toEqual(['驗證：測試']);
    expect(startVerifyLines([{ title: '登入頁', verify: { ...by, isDefault: true } }], t)).toEqual([
      '驗證：測試（專案預設）',
    ]);
    expect(
      startVerifyLines(
        [
          { title: '登入頁', verify: by },
          { title: '「舊」程式', verify: { kind: 'none', reason: 'no_branch' } },
          { title: '文件', verify: null },
        ],
        t,
      ),
    ).toEqual(['「登入頁」由「測試」驗證', '「『舊』程式」不驗證：它沒有自己的分支']);
    expect(
      startVerifyLines([{ title: '登入頁', verify: { kind: 'none', reason: null } }], t),
    ).toEqual(['不驗證']);
    expect(startVerifyLines([{ title: '登入頁', verify: null }], t)).toEqual([]);
  });
});
