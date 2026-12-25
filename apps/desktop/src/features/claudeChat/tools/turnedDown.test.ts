// A call that was turned down never ran: no line of it may say that it did, or that it was stopped.
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import type { ToolChild } from '../chatModel';
import { callEnd } from '../runs/callKinds';
import { isFailed, isStopped, isTurnedDown, toolTitle } from '../toolActivity';

const t = i18n.t.bind(i18n);

const stopped = (tool: string, input: unknown): ToolChild => ({
  id: 'c1',
  tool,
  input,
  state: 'stopped',
  output: '',
});
const denied = (tool: string, input: unknown): ToolChild => ({
  ...stopped(tool, input),
  isRefused: true,
});
const EDIT = { file_path: '/w/src/a.rs', old_string: 'x', new_string: 'y' };
const PUSH = { command: 'git push origin main' };

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});
afterEach(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('a call that was turned down', () => {
  it.each<[string, unknown, string]>([
    ['Bash', PUSH, '沒有執行 git push origin main'],
    // One that only looks is no different: it did not look.
    ['Bash', { command: 'cat .env' }, '沒有執行 cat .env'],
    ['Bash', { command: 'cd /w/app && pnpm build' }, '沒有執行 pnpm build'],
    ['mcp__host__run', { command: 'rm -rf dist' }, '沒有執行 rm -rf dist'],
    ['Edit', EDIT, '沒有編輯 a.rs'],
    ['Write', { file_path: '/w/src/new.rs', content: 'x' }, '沒有建立 new.rs'],
    ['mcp__notes__add', { text: 'hi' }, '沒有使用 notes · add'],
    // Nothing of ours, or of the agent itself, goes by a name people know.
    ['mcp__crew__send', { task: 't00001', text: 'hi' }, '沒有做這一步'],
    ['mcp__task__note', { text: 'hi' }, '沒有做這一步'],
    ['Edit', {}, '沒有做這一步'],
  ])('is told by what was not done: %s %j', (tool, input, words) => {
    const call = denied(tool, input);
    expect(toolTitle(call, false, t)).toBe(words);
    expect([isTurnedDown(call), isStopped(call), isFailed(call)]).toEqual([true, false, false]);
    expect(callEnd({ kind: 'tool', ...call })).toBe('turnedDown');
  });

  it('is told so in every language', async () => {
    const said: Record<string, string[]> = {};
    for (const language of LANGUAGES) {
      await i18n.changeLanguage(language);
      const calls = [denied('Bash', PUSH), denied('Edit', EDIT), denied('mcp__notes__add', {})];
      said[language] = calls.map((call) => toolTitle(call, false, t));
    }
    expect(said).toEqual({
      'zh-TW': ['沒有執行 git push origin main', '沒有編輯 a.rs', '沒有使用 notes · add'],
      'zh-CN': ['未运行 git push origin main', '未编辑 a.rs', '未使用 notes · add'],
      en: ['Didn’t run git push origin main', 'Didn’t edit a.rs', 'Didn’t use notes · add'],
      ja: [
        'git push origin main は実行されませんでした',
        'a.rs を編集できませんでした',
        'notes · add は使用されませんでした',
      ],
    });
  });

  it('is another thing than one that was cut short', () => {
    const cut = stopped('Bash', PUSH);
    expect([isTurnedDown(cut), isStopped(cut)]).toEqual([false, true]);
    expect(toolTitle(cut, false, t)).toBe('執行了 git push origin main');
    expect(callEnd({ kind: 'tool', ...cut })).toBe('stopped');
  });

  it('is another thing than one a hook turned away, which says why and not what it was', () => {
    const away = { ...denied('Bash', undefined), output: 'Run the checks first.' };
    expect(isTurnedDown(away)).toBe(false);
    // Without a word of why there is nothing else to tell.
    expect(toolTitle(denied('Bash', undefined), false, t)).toBe('沒有做這一步');
  });
});
