import { beforeAll, describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import type { ChatItem, ToolItem } from '../chatModel';
import { groupRows } from '../transcript/rows';
import {
  adviceOf,
  answerWent,
  approvesAlways,
  crewToolOf,
  decisionsOf,
  landedAs,
  lineupOfCall,
  mergedTasks,
  refusalIn,
  ruleOfCall,
  startedTasks,
  tasksOfCall,
  titleInAnswer,
  updatedTask,
} from './crewTools';
import { crewStepTitle } from './crewWords';

function tool(name: string, patch: Partial<ToolItem> = {}): ToolItem {
  return {
    kind: 'tool',
    id: `call-${name}`,
    tool: `mcp__crew__${name}`,
    input: {},
    output: '',
    state: 'done',
    ...patch,
  } as ToolItem;
}

const t = i18n.t.bind(i18n);

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('a crew call', () => {
  it('is known by its name, whichever way its conversation reached the tools', () => {
    expect(crewToolOf('mcp__crew__start')).toBe('start');
    expect(crewToolOf('mcp__plugin_cm-desktop_crew__merge')).toBe('merge');
    expect(crewToolOf('mcp__crew__brand_new')).toBe('unknown');
    expect(crewToolOf('mcp__team__delegate')).toBeNull();
    expect(crewToolOf('Bash')).toBeNull();
  });

  it('reads the tasks it handed out, and the ones it did not', () => {
    const input = {
      tasks: [
        { title: '登入頁', member: '前端' },
        { title: '權杖', member: '後端' },
      ],
    };
    expect(startedTasks(tool('start', { input, state: 'running' }))).toEqual([
      { id: null, title: '登入頁', member: '前端', problem: null },
      { id: null, title: '權杖', member: '後端', problem: null },
    ]);
    const output = JSON.stringify({ tasks: [{ id: 't00001' }, { error: '沒有這位成員' }] });
    expect(startedTasks(tool('start', { input, output }))).toEqual([
      { id: 't00001', title: '登入頁', member: '前端', problem: null },
      { id: null, title: '權杖', member: '後端', problem: '沒有這位成員' },
    ]);
  });

  it('reads what a merge did to each task', () => {
    const output = JSON.stringify({
      results: [
        { task: { id: 't00001', title: '登入頁' }, result: 'merged' },
        { task: 't00002', result: 'conflict', files: ['a.rs', 7] },
        { task: 't00003', result: 'made up' },
      ],
    });
    expect(mergedTasks(tool('merge', { output }))).toEqual([
      { id: 't00001', title: '登入頁', result: 'merged', files: [], reason: '' },
      { id: 't00002', title: '', result: 'conflict', files: ['a.rs'], reason: '' },
    ]);
    expect(mergedTasks(tool('merge', { output: 'not JSON' }))).toEqual([]);
  });

  it('keeps what its own answer called a task', () => {
    const task = { id: 't00001', title: '登入「新」頁', state: 'closed' };
    const named = (output: string, patch: Partial<ToolItem> = {}) =>
      titleInAnswer(tool('send', { output, ...patch }), 't00001');
    const whole = JSON.stringify({ next: 'x', sent: 'resumes', task });
    expect(named(whole)).toBe('登入「新」頁');
    expect(named(JSON.stringify({ results: [{ task, result: 'merged' }] }))).toBe('登入「新」頁');
    expect(named(JSON.stringify({ tasks: [{ id: 't00002', title: 'x' }, task] }))).toBe(
      '登入「新」頁',
    );
    // Cut short by the conversation.
    expect(
      named(`{"last_words":"…","task":{"id":"t00001","state":"done","title":"登入 \\"新\\" 頁"`),
    ).toBe('登入 "新" 頁');
    expect(named(whole, { state: 'error' })).toBeUndefined();
    expect(titleInAnswer(tool('send', { output: whole }), 't00009')).toBeUndefined();
    expect(titleInAnswer(tool('send', { output: whole }), '(t[')).toBeUndefined();
  });

  it('reads what an update changes, and leaves the rest', () => {
    const input = { task: 't00001', depends_on: ['t00002', 7], first: true };
    expect(updatedTask(tool('update', { input }))).toEqual({
      dependsOn: ['t00002'],
      uses: null,
      isFirst: true,
    });
    expect(updatedTask(tool('update', { input: 'no object' }))).toEqual({
      dependsOn: null,
      uses: null,
      isFirst: null,
    });
  });

  it('reads a landing and a lineup, or nothing', () => {
    const landed = tool('land', { output: '{"state":"landed","into":"main"}' });
    expect(landedAs(landed)).toEqual({ isLanded: true, into: 'main', problem: '' });
    expect(landedAs(tool('land', { output: 'ok' }))).toBeNull();
    const lineup = tool('propose_lineup', { output: '{"lineup":"l4k2az"}' });
    expect(lineupOfCall(lineup)).toBe('l4k2az');
    expect(lineupOfCall(tool('propose_lineup', { output: '{"lineup":"../x"}' }))).toBeNull();
  });

  it('that was turned down says why in its first line', () => {
    const refused = tool('start', { state: 'error', output: '{"error":"每分鐘 60 次\\n再試"}' });
    expect(refusalIn(refused)).toBe('每分鐘 60 次');
    expect(crewStepTitle(refused, false, t)).toBe('沒有成功：派出任務');
  });
});

describe('a crew call in words', () => {
  const titleOf = (id: string) => (id === 't00001' ? '登入頁' : undefined);

  it('names tasks by title, never by id, and never its own tool', () => {
    const words = (name: string, input: unknown) =>
      crewStepTitle(tool(name, { input }), false, t, titleOf);
    expect(words('stop', { task: 't00001' })).toBe('停下了「登入頁」');
    expect(words('send', { task: 't99999', text: 'hi' })).toBe('傳話給一個任務');
    expect(words('move', { task: 't00001', member: '前端' })).toBe('把「登入頁」交給前端');
    expect(words('update', { task: 't00001', first: true })).toBe('調整了「登入頁」要等什麼');
    expect(words('members', {})).toBe('看了成員');
    expect(words('notes', {})).toBe('看了專案手冊');
    expect(words('brand_new', { task: 't00001' })).toBe('安排了協作');
  });

  it('gives the goals, watch, ask_user and machines tools words of their own', () => {
    const said = (name: string, patch: Partial<ToolItem> = {}) => [
      crewStepTitle(tool(name, { state: 'running', ...patch }), true, t, titleOf),
      crewStepTitle(tool(name, patch), false, t, titleOf),
    ];
    expect(said('goals')).toEqual(['正在查看目標', '看過了目標']);
    expect(said('watch', { input: { files: ['a'] } })).toEqual([
      '正在設定要等的事',
      '設好了要等的事',
    ]);
    expect(said('ask_user', { input: { question: '哪一個？' } })).toEqual(['正在問你', '問了你']);
    expect(said('machines')).toEqual(['正在查看機器', '看過了機器']);
    const turnedDown = tool('ask_user', { state: 'error', output: '{"error":"太多了"}' });
    expect(crewStepTitle(turnedDown, false, t)).toBe('沒有成功：問你');
    for (const language of LANGUAGES) {
      const words = i18n.getFixedT(language);
      for (const name of ['goals', 'watch', 'ask_user', 'machines']) {
        for (const live of [true, false]) {
          const call = tool(name, { state: live ? 'running' : 'done' });
          expect(crewStepTitle(call, live, words)).not.toBe(
            crewStepTitle(tool('brand_new'), live, words),
          );
        }
      }
    }
  });

  it('says an answer with no question open went as a message, or decided nothing', () => {
    const answered = (output: unknown) =>
      tool('answer', { input: { task: 't00001', answer: '8080' }, output: JSON.stringify(output) });
    const asMessage = answered({ answered: false, as: 'message', sent: 'next_step' });
    const nothing = answered({ answered: false, why: '…' });
    const plain = answered({ task: { id: 't00001' } });
    expect([asMessage, nothing, plain].map(answerWent)).toEqual(['message', 'nothing', 'answered']);
    expect(answerWent(tool('answer', { state: 'running' }))).toBe('answered');
    expect(crewStepTitle(asMessage, false, t, titleOf)).toBe('傳話給「登入頁」');
    expect(crewStepTitle(nothing, false, t, titleOf)).toBe('「登入頁」沒有待回答的問題');
    expect(crewStepTitle(plain, false, t, titleOf)).toBe('回答了「登入頁」');
    expect(refusalIn(asMessage)).toBeNull();
  });

  it('tells a command approved, turned down or passed on to the person with its advice', () => {
    const decided = (input: object, output: object = { task: { id: 't00001' } }) =>
      tool('answer', {
        input: { task: 't00001', question: 'q2', ...input },
        output: JSON.stringify(output),
      });
    const approved = decided({ approve: true, always: true });
    const denied = decided({ approve: false, answer: '先別部署' });
    const passed = decided(
      { to_person: true, approve: false, answer: '會動到正式站' },
      { task: { id: 't00001' }, passed_on: true, next: '…' },
    );
    expect([approved, denied, passed].map(answerWent)).toEqual(['approved', 'denied', 'passed_on']);
    expect(approvesAlways(approved)).toBe(true);
    expect(approvesAlways(decided({ approve: false, always: true }))).toBe(false);
    expect(adviceOf(passed)).toBe(false);
    expect(crewStepTitle(approved, false, t, titleOf)).toBe('核准了「登入頁」的指令');
    expect(crewStepTitle(denied, false, t, titleOf)).toBe('沒有核准「登入頁」的指令');
    expect(crewStepTitle(passed, false, t, titleOf)).toBe('把「登入頁」的指令交給你決定');
    expect(crewStepTitle(passed, true, t, titleOf)).toBe('正在把「登入頁」的指令交給你決定');
  });

  it('reads several commands decided at once, each task once, and what became of each', () => {
    const input = {
      decisions: [
        { task: 't00001', question: 'q1', approve: true, always: true },
        { task: 't00002', question: 'q4', approve: false, answer: '不要動正式站' },
        { task: 't00003', question: 'q5', approve: true, to_person: true },
        { task: 't00001', question: 'q9', approve: true, always: true },
      ],
    };
    const running = tool('answer', { input, state: 'running' });
    expect(tasksOfCall(running)).toEqual(['t00001', 't00002', 't00003']);
    expect(crewStepTitle(running, true, t, titleOf)).toBe('正在決定 4 條指令');
    const results = [
      { task: { id: 't00001', title: '登入頁' }, question: 'q1', result: 'approved' },
      { task: { id: 't00002', title: '權杖' }, question: 'q4', result: 'denied' },
      { task: { id: 't00003', title: '報表' }, question: 'q5', result: 'passed_on' },
      { task: { id: 't00001' }, question: 'q9', result: 'refused', reason: '已經決定過了' },
    ];
    const done = tool('answer', { input, output: JSON.stringify({ results, next: '…' }) });
    expect(decisionsOf(done)).toEqual([
      { id: 't00001', title: '登入頁', result: 'approved', reason: '', isStanding: true },
      { id: 't00002', title: '權杖', result: 'denied', reason: '', isStanding: false },
      { id: 't00003', title: '報表', result: 'passed_on', reason: '', isStanding: false },
      { id: 't00001', title: '', result: 'refused', reason: '已經決定過了', isStanding: false },
    ]);
    expect(titleInAnswer(done, 't00002')).toBe('權杖');
    expect(crewStepTitle(done, false, t, titleOf)).toBe('決定了 3 條指令');
    expect(decisionsOf(tool('answer', { input: { task: 't00001', approve: true } }))).toBeNull();
  });

  it('tells a rule 駕駛員 proposed for its goal from its rules listed', () => {
    const proposed = tool('answer', {
      input: { rule: 'prefix: pnpm --filter desktop vitest run', answer: '測試只會讀檔案' },
      output: JSON.stringify({ proposed: { id: 'r1a2b3c4d5e6f', state: 'proposed' }, next: '…' }),
    });
    expect(ruleOfCall(proposed)).toEqual({
      kind: 'propose',
      rule: { kind: 'prefix', value: 'pnpm --filter desktop vitest run' },
    });
    expect(crewStepTitle(proposed, false, t, titleOf)).toBe(
      '提議了免問規則：指令開頭 pnpm --filter desktop vitest run',
    );
    expect(crewStepTitle(proposed, true, t, titleOf)).toBe('正在提議免問規則');
    const long = tool('answer', { input: { rule: `exact:${'a'.repeat(80)}` } });
    expect(crewStepTitle(long, false, t, titleOf)).toBe(
      `提議了免問規則：整條指令 ${'a'.repeat(60)}…`,
    );
    const odd = tool('answer', { input: { rule: 'anything' } });
    expect(ruleOfCall(odd)).toEqual({ kind: 'propose', rule: null });
    expect(crewStepTitle(odd, false, t, titleOf)).toBe('提議了免問規則');

    const listed = tool('answer', { input: { rule: ' ' }, output: '{"rules":[],"hits":[]}' });
    expect(ruleOfCall(listed)).toEqual({ kind: 'list' });
    expect(crewStepTitle(listed, false, t, titleOf)).toBe('列出了免問規則');
    expect(crewStepTitle(listed, true, t, titleOf)).toBe('正在列出免問規則');
    expect(ruleOfCall(tool('answer', { input: { task: 't00001', answer: '8080' } }))).toBeNull();

    const refused = tool('answer', {
      state: 'error',
      input: { rule: 'prefix:bash -c' },
      output: '{"error":"a prefix rule never starts a shell"}',
    });
    expect(refusalIn(refused)).toBe('a prefix rule never starts a shell');
    expect(crewStepTitle(refused, false, t, titleOf)).toBe('沒有成功：提議免問規則');
  });

  it('tells words left without waking a task from a message that wakes it', () => {
    const left = tool('send', { input: { task: 't00001', text: 'later', wake: false } });
    expect(crewStepTitle(left, false, t, titleOf)).toBe('留言給「登入頁」');
    expect(crewStepTitle(left, true, t, titleOf)).toBe('正在留言給「登入頁」');
    const sent = tool('send', { input: { task: 't00001', text: 'now', wake: true } });
    expect(crewStepTitle(sent, false, t, titleOf)).toBe('傳話給「登入頁」');
  });
});

describe('crew calls among the rows', () => {
  const items = [tool('members'), tool('tasks'), tool('start'), tool('read')] as ChatItem[];

  it('stand as cards or share a quiet line on the 協作 page', () => {
    expect(groupRows(items, true).map((row) => row.kind)).toEqual([
      'crewSteps',
      'crewCard',
      'crewSteps',
    ]);
  });

  it('are tools like any other elsewhere', () => {
    expect(groupRows(items).map((row) => row.kind)).toEqual(['tools']);
  });
});
