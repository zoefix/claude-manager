import type { TFunction } from 'i18next';
import { beforeAll, describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import type { ToolItem } from './chatModel';
import {
  inputDiff,
  isAllRefused,
  isFailed,
  isStopped,
  paramRows,
  permissionDetail,
  toolTitle,
} from './toolActivity';

const t = i18n.t.bind(i18n);

function tool(name: string, input: unknown, state: ToolItem['state'] = 'done'): ToolItem {
  return { kind: 'tool', id: name, tool: name, input, state, output: '' };
}

describe('tool activity lines', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('names one call by what it did', () => {
    expect(toolTitle(tool('Read', { file_path: '/a/zoom.png' }), false, t)).toBe('讀取了 zoom.png');
    expect(toolTitle(tool('Read', { file_path: '/a/zoom.png' }), true, t)).toBe(
      '正在讀取 zoom.png',
    );
    expect(toolTitle(tool('Bash', { command: 'ls', description: '列出檔案' }), false, t)).toBe(
      '列出檔案',
    );
    expect(toolTitle(tool('mcp__x__y', {}), false, t)).toBe('使用了 x · y');
  });

  it('names a command on the computer by what it runs, and never as done that only began', () => {
    const run = tool('mcp__host__run', { command: 'cd /w/app && cargo test' });
    expect(toolTitle(run, true, t)).toBe('正在電腦上執行 cargo test');
    expect(toolTitle({ ...run, output: 'exit code 0 · 9 s' }, false, t)).toBe(
      '在電腦上執行了 cargo test',
    );
    const output = 'MCP tool "host/run" was moved to the background as task k1.';
    const start = tool('mcp__host__job_start', run.input);
    for (const begun of [{ ...run, output }, start]) {
      expect(toolTitle(begun, false, t)).toBe('在電腦上開始執行 cargo test');
    }
    const moved = 'Command was manually backgrounded by user with ID: b1';
    const bash = { ...tool('Bash', { command: 'cargo test' }), output: moved };
    expect(toolTitle(bash, false, t)).toBe('開始執行 cargo test');
    // It brought no command: nothing but the tool is known.
    expect(toolTitle(tool('mcp__host__run', {}), false, t)).toBe('使用了 host · run');
  });

  it('does not say a file was created, edited or read when the call failed or the person refused it', () => {
    expect(toolTitle(tool('Write', { file_path: '/w/hello.txt' }, 'error'), false, t)).toBe(
      '沒有建立 hello.txt',
    );
    expect(toolTitle(tool('Edit', { file_path: '/w/a.rs' }, 'error'), false, t)).toBe(
      '沒有編輯 a.rs',
    );
    expect(toolTitle(tool('Read', { file_path: '/a/zoom.png' }, 'error'), false, t)).toBe(
      '沒有讀取 zoom.png',
    );
    // A command that failed still ran; a stopped write keeps its usual words.
    expect(toolTitle(tool('Bash', { command: 'ls' }, 'error'), false, t)).toBe('執行了 ls');
    expect(toolTitle(tool('Write', { file_path: '/w/hello.txt' }, 'stopped'), false, t)).toBe(
      '建立了 hello.txt',
    );
  });

  it('tells a command that was turned away from one that was cut short', () => {
    const cut = { ...tool('Bash', { command: 'make' }, 'stopped'), output: 'half of it' };
    expect([toolTitle(cut, false, t), isStopped(cut)]).toEqual(['執行了 make', true]);
    const heldBack = { ...cut, input: undefined };
    expect([toolTitle(heldBack, false, t), isStopped(heldBack)]).toEqual(['擋下了指令', false]);
  });

  it('says the same in English', async () => {
    await i18n.changeLanguage('en');
    try {
      expect(toolTitle(tool('Write', { file_path: '/w/hello.txt' }, 'error'), false, t)).toBe(
        'Didn’t create hello.txt',
      );
    } finally {
      await i18n.changeLanguage('zh-TW');
    }
  });
});

describe('Claude’s own tools for its sub-sessions', () => {
  const ID = '0f8fad5b-d9cb-469f-a165-70867728950e';

  function call(name: string, input: object, output = '', state?: ToolItem['state']): ToolItem {
    return { ...tool(`mcp__cm__${name}`, input, state), output };
  }

  const said = (item: ToolItem, words: TFunction = t) =>
    toolTitle(item, item.state === 'running', words);

  /** What a call is called in each language: in none by the tool's own name, or with an id. */
  function everywhere(item: ToolItem) {
    const titles: Record<string, string> = {};
    for (const language of LANGUAGES) {
      const title = said(item, i18n.getFixedT(language));
      expect(title, language).not.toMatch(/\bcm\b|_|0f8f/);
      titles[language] = title;
    }
    return titles;
  }

  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('says that one was started, by its name, and only once it was', () => {
    const input = { title: 'Login', prompt: 'Fix the form' };
    const started = `Started the sub-session "Login" (id ${ID}) in /Users/me/app. It works`;
    expect(everywhere(call('start_session', input, started))).toEqual({
      'zh-TW': '開了子對話「Login」',
      'zh-CN': '开了子对话“Login”',
      ja: 'サブセッション「Login」を開始',
      en: 'Started the sub-session “Login”',
    });
    expect(said(call('start_session', input, '', 'running'))).toBe('正在開子對話「Login」');
    expect(said(call('start_session', input, 'It could not start.', 'error'))).toBe(
      '沒能開成子對話「Login」',
    );
    const skipped = 'The person chose Skip: the sub-session "Login" was not started. Do not';
    expect(said(call('start_session', input, skipped))).toBe('已略過子對話「Login」');
    // The turn ended before an answer, or the record has none.
    expect(said(call('start_session', input, '', 'stopped'))).toBe('要求開子對話「Login」');
    expect(said(call('start_session', {}, '', 'stopped'))).toBe('要求開一段子對話');
  });

  it('says whom a message went to, by the name in the answer and never by an id', () => {
    const input = { session: ID, message: 'Go on with the settings page' };
    const sent = 'Sent to "Login". Its reply comes back here when it finishes the turn.';
    expect(everywhere(call('send_to_session', input, sent))).toEqual({
      'zh-TW': '給子對話「Login」傳了一句話',
      'zh-CN': '给子对话“Login”传了一句话',
      ja: 'サブセッション「Login」にメッセージを送信',
      en: 'Sent a message to the sub-session “Login”',
    });
    const queued = 'Queued for "Login": it goes in as soon as that session is free, and its reply';
    expect(said(call('send_to_session', input, queued))).toBe('留言給子對話「Login」');
    expect(everywhere(call('send_to_session', input, '', 'running'))).toEqual({
      'zh-TW': '正在傳話給一段子對話',
      'zh-CN': '正在传话给一段子对话',
      ja: 'サブセッションにメッセージを送信中',
      en: 'Sending a message to a sub-session',
    });
    const refused = 'session must be an id that start_session or list_sessions gave.';
    expect(said(call('send_to_session', input, refused, 'error'))).toBe('沒能傳話給一段子對話');
    expect(said(call('send_to_session', input, '', 'stopped'))).toBe('要求傳話給一段子對話');
  });

  it('says that their progress was looked at', () => {
    const listed = `Open sub-sessions of this conversation:\n- ${ID}: "Login" — working`;
    expect(everywhere(call('list_sessions', {}, listed))).toEqual({
      'zh-TW': '看了子對話的進度',
      'zh-CN': '看了子对话的进度',
      ja: 'サブセッションの進捗を確認',
      en: 'Checked on the sub-sessions',
    });
    expect(said(call('list_sessions', {}, '', 'running'))).toBe('正在看子對話的進度');
    expect(said(call('list_sessions', {}, 'It could not be listed.', 'error'))).toBe(
      '沒能看到子對話的進度',
    );
  });
});

describe('entering and leaving a worktree', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('says what Claude is doing while the call runs', () => {
    expect(toolTitle(tool('EnterWorktree', { name: 'fix-login' }, 'running'), true, t)).toBe(
      '正在進入 worktree…',
    );
    expect(toolTitle(tool('ExitWorktree', { action: 'keep' }, 'running'), true, t)).toBe(
      '正在離開 worktree…',
    );
  });

  it('leaves a call that failed an ordinary one', () => {
    expect(toolTitle(tool('EnterWorktree', { name: 'fix-login' }, 'error'), false, t)).toBe(
      '使用了 EnterWorktree',
    );
  });
});

describe('a call the worktree’s isolation refused', () => {
  const refused = (name: string, input: unknown): ToolItem => ({
    ...tool(name, input, 'error'),
    output: 'The path is isolated in the worktree.',
    blocked: 'worktree',
  });

  it('is no failure, and stands alone only when nothing beside it got through', () => {
    const edit = refused('Edit', { file_path: '/main/a.rs', old_string: 'x', new_string: 'y' });
    expect(isFailed(edit)).toBe(false);
    expect(isAllRefused([edit, refused('Write', { file_path: '/main/b.rs' })])).toBe(true);
    expect(isAllRefused([edit, tool('Read', { file_path: '/w/a.rs' })])).toBe(false);
    expect(isAllRefused([])).toBe(false);
  });
});

describe('edits', () => {
  it('reads a change from an edit and a new file', () => {
    expect(
      inputDiff('Edit', { file_path: '/a', old_string: 'x\n', new_string: 'y\n' })?.stats,
    ).toEqual({ added: 1, removed: 1 });
    expect(inputDiff('Write', { file_path: '/a', content: 'one\ntwo\n' })?.stats).toEqual({
      added: 2,
      removed: 0,
    });
    expect(inputDiff('Bash', { command: 'x' })).toBeNull();
  });
});

describe('parameters', () => {
  it('tells sentences from code', () => {
    const rows = paramRows({ description: 'Run the tests now', command: 'cargo test | head' });
    expect(rows.map((row) => row.isProse)).toEqual([true, false]);
  });

  it('prefers the one field a permission is about', () => {
    expect(permissionDetail({ command: 'ls', description: 'x' })).toBe('ls');
    expect(permissionDetail({ other: 1 })).toContain('"other": 1');
    expect(permissionDetail(null)).toBeNull();
  });

  it('gives a permission card the whole input: the plugin bounds it, the card scrolls', () => {
    const long = { query: 'x'.repeat(5000) };
    expect(permissionDetail(long)).toBe(JSON.stringify(long, null, 2));
  });
});
