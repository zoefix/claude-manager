import { afterEach, describe, expect, it, vi } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import {
  askedWords,
  type CardLine,
  isDaemonsOwn,
  lineText,
  readCardLines,
  ruleWords,
  saidLines,
  subjectWords,
  withLines,
} from './cardLines';
import { cardWords } from './ownLines';

const t = i18n.getFixedT('zh-TW');
const english = i18n.getFixedT('en');

const THEIRS = '引擎自己的句子';
/** A line as the daemon gives it; its own words are ones that no translation holds. */
const line = (code: string, params = {}, place: CardLine['place'] = 'said'): CardLine => ({
  code,
  params,
  text: THEIRS,
  place,
});
const says = (code: string, params = {}) => lineText(line(code, params), t);

const FILES = { files: ['a.txt', 'b.txt'], count: 2 };
const MANY = { files: ['a', 'b', 'c', 'd', 'e'], count: 7 };
/** Every code the daemon has, its values, and what of them it must say. */
const EVERY: readonly [code: string, params: Record<string, unknown>, said: string[]][] = [
  ['codex_card_runs', { agent: 'Ada' }, ['Ada']],
  ['codex_card_types', {}, ['Codex']],
  ['codex_card_types', { command: 'node' }, ['Codex', 'node']],
  ['codex_card_connects', { host: 'example.com' }, ['Codex', 'example.com']],
  ['codex_card_connects', { host: 'example.com', protocol: 'https' }, ['example.com', 'https']],
  ['codex_card_outside_sandbox', {}, ['Codex']],
  ['codex_card_more_permissions', {}, []],
  ['codex_card_command_unknown', {}, []],
  ['codex_card_reason', { reason: 'May I?' }, ['Codex', 'May I?']],
  // The whole script is on the card already.
  ['codex_card_rule_same', { command: 'cd a && npm test' }, ['Codex']],
  ['codex_card_rule_prefix', { command: 'npm test' }, ['Codex', 'npm test']],
  ['codex_card_edits', { agent: '' }, []],
  ['codex_card_changes_unknown', {}, []],
  ['codex_card_deletes', FILES, ['a.txt', 'b.txt']],
  ['codex_card_moves', { files: ['a.txt → /work/b.txt'], count: 1 }, ['a.txt → /work/b.txt']],
  ['codex_card_opens_folder', { folder: '/work' }, ['/work']],
  ['codex_card_uses_tool', { agent: 'Ada' }, ['Ada']],
  ['codex_card_files', MANY, ['a', 'b', 'c', 'd', 'e', '7']],
  ['codex_card_file_added', { path: '/work/a.txt' }, ['/work/a.txt\n']],
  ['codex_card_file_deleted', { path: '/work/a.txt' }, ['/work/a.txt\n']],
  ['codex_card_file_moved', { path: '/work/a.txt', to: '/b.txt' }, ['/work/a.txt\n', '/b.txt']],
];

describe('what the daemon says on a card', () => {
  it('is said in every language, with the values it came with', () => {
    for (const language of LANGUAGES) {
      const fixed = i18n.getFixedT(language);
      for (const [code, params, said] of EVERY) {
        const text = lineText(line(code, params), fixed);
        expect(text, `${language} ${code}`).not.toMatch(/引擎自己的句子|codex\.chat|[{}]/);
        for (const value of said) expect(text, `${language} ${code}`).toContain(value);
      }
    }
  });

  it('names who asks: a subagent by its name, or Codex itself', () => {
    expect(says('codex_card_connects', { host: 'example.com', protocol: 'https' })).toBe(
      'Codex 要連到 example.com（https）。',
    );
    expect(says('codex_card_connects', { host: 'example.com', agent: '' })).toBe(
      '子代理要連到 example.com。',
    );
    expect(says('codex_card_runs', { agent: 'Ada' })).toBe('子代理「Ada」要執行一條指令。');
    expect(lineText(line('codex_card_runs', { agent: 'Ada' }), english)).toBe(
      'The subagent “Ada” wants to run a command.',
    );
  });

  it('says what a yes brings about, never calling Codex’s own limits a sandbox', () => {
    expect(says('codex_card_outside_sandbox')).toBe(
      '這條指令被 Codex 自己的限制擋住了，沒有執行成功。這次會不受限制地再執行一次：能改這個帳號能改的任何檔案，也能連網。',
    );
    expect(says('codex_card_rule_prefix', { command: 'npm test' })).toBe(
      '如果選「之後都允許」：以後開頭是「npm test」的指令都不再詢問，也不受 Codex 自己的限制（能改這個帳號能改的任何檔案，也能連網），對這個帳號的所有 Codex 對話都有效。',
    );
    for (const language of LANGUAGES) {
      const fixed = i18n.getFixedT(language);
      for (const [code, params] of EVERY) {
        expect(lineText(line(code, params), fixed)).not.toMatch(
          /沙箱|沙盒|sandbox|サンドボックス/i,
        );
      }
    }
  });

  it('counts the files it does not name', () => {
    expect(says('codex_card_deletes', MANY)).toBe('會刪除 a、b、c、d、e 等 7 個檔案。');
    expect(says('codex_card_deletes', FILES)).toBe('會刪除 a.txt、b.txt。');
    expect(lineText(line('codex_card_files', MANY), english)).toBe(
      'a, b, c, d, e and others, 7 files in all',
    );
  });

  it('keeps the daemon’s own words for a code or values this version does not know', () => {
    expect(says('codex_card_something_new', { agent: 'Ada' })).toBe(THEIRS);
    expect(says('constructor')).toBe(THEIRS);
    expect(says('codex_card_reason')).toBe(THEIRS);
    expect(says('codex_card_connects', { protocol: 'https' })).toBe(THEIRS);
    expect(says('codex_card_deletes', { files: ['a', 3], count: 2 })).toBe(THEIRS);
    expect(says('codex_card_file_moved', { path: '/work/a.txt' })).toBe(THEIRS);
    expect(lineText({ params: {}, text: 'Saves one note.', place: 'said' }, t)).toBe(
      'Saves one note.',
    );
  });
});

describe('a folder it would open', () => {
  const says = (folder: string) =>
    saidLines([line('codex_card_opens_folder', { folder })], english)[0]?.text;

  afterEach(() => void vi.restoreAllMocks());

  it('is named as Windows names it, where that is the computer', () => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Windows NT 10.0');
    expect(says('/mnt/cm-host/c/Users/me/app')).toContain('“C:\\Users\\me\\app”');
    expect(says('/mnt/cm-host/d/notes')).toContain('“D:\\notes”');
    // One that only Linux has.
    expect(says('/home/u/other')).toContain('“/home/u/other”');
  });

  it('keeps its name on the Mac', () => {
    for (const folder of ['/Users/me/app', '/mnt/cm-host/c/Users/me/app']) {
      expect(says(folder)).toContain(`“${folder}”`);
    }
  });
});

describe('the lines of a card', () => {
  const read = (value: unknown) => readCardLines(value) ?? [];
  const given = [
    { code: 'codex_card_deletes', params: { files: ['a.txt'], count: 1 }, text: '会删除 a.txt。' },
    { code: 'codex_card_reason', params: { reason: 'Tidy up' }, text: 'Codex 说：「Tidy up」' },
    { code: 'codex_card_rule_prefix', params: { command: 'npm' }, text: '…' },
    { code: 'codex_card_files', params: FILES, text: 'a.txt、b.txt', in: 'subject' },
    {
      code: 'codex_card_file_added',
      params: { path: '/work/b.txt' },
      text: '/work/b.txt\n（新文件）',
      in: 'detail',
    },
    {
      code: 'codex_card_file_deleted',
      params: { path: '/work/a.txt' },
      text: '/work/a.txt\n（删除这个文件）',
      in: 'detail',
    },
  ];

  it('are split into what is said of it, what an always means and what it is about', () => {
    const lines = read(given);
    expect(saidLines(lines, t)).toEqual([
      { text: '會刪除 a.txt。', isTelling: true },
      { text: 'Codex 說：「Tidy up」', isTelling: false },
    ]);
    expect(ruleWords(lines, t)).toMatch(/^如果選「之後都允許」/);
    expect(subjectWords(lines, english)).toBe('a.txt, b.txt');
    expect(subjectWords(read(given.slice(0, 2)), t)).toBeNull();
  });

  it('take the place of their own words in what is shown of it, and of nothing else', () => {
    const detail = [
      'a.txt、b.txt',
      // Words of a file that read as the daemon's are left as they are.
      '/work/b.txt\n（新文件）\n+/work/a.txt（删除这个文件）',
      '/work/a.txt\n（删除这个文件）\n-gone',
    ].join('\n\n');
    expect(withLines(detail, read(given), english)).toBe(
      [
        'a.txt, b.txt',
        '/work/b.txt\n(new file)\n+/work/a.txt（删除这个文件）',
        '/work/a.txt\n(this file is deleted)\n-gone',
      ].join('\n\n'),
    );
    // Cut short of the last of them.
    expect(withLines(detail.slice(0, 40), read(given), english)).toMatch(/^a\.txt, b\.txt\n\n/);
    expect(withLines('ls\n\ncwd: /work', read(given), t)).toBe('ls\n\ncwd: /work');
  });

  it('are none at all when one of them cannot be read', () => {
    expect(readCardLines([...given, { code: 'codex_card_runs' }])).toBeNull();
    expect(readCardLines([{ text: 'x', in: 'elsewhere' }])).toBeNull();
    expect(readCardLines([])).toBeNull();
    expect(readCardLines({ text: 'x' })).toBeNull();
  });

  it('say who asks a question, ahead of it', () => {
    const asks = { code: 'codex_card_asks', params: { agent: 'Ada' }, text: '子代理「Ada」问：' };
    const lines = read([asks]);
    expect(askedWords('子代理「Ada」问：Which colour?', lines, english)).toBe(
      'The subagent “Ada” asks: Which colour?',
    );
    expect(askedWords('Which colour?', lines, english)).toBe('Which colour?');
  });
});

describe('a question the daemon itself asks', () => {
  const ASKED = 'Claude 和 Codex 在「Docs」里已经来回 10 次，中间没有人说话，所以先停下来了。';
  const PAIR = { count: 10, from: 'claude', to: 'codex', title: 'Docs' };
  const given = [
    { code: 'sub_session_exchanges', params: PAIR, text: ASKED },
    { code: 'sub_session_go_on', params: {}, text: '继续' },
    { code: 'sub_session_go_on_about', params: { count: 10 }, text: '再让它们来回 10 次' },
    { code: 'sub_session_stop_here', params: {}, text: '停在这里' },
    { code: 'sub_session_stop_here_about', params: {}, text: '还没送出的那一句先留着' },
  ];
  const lines = readCardLines(given) ?? [];

  it('is said in every language, with the values it came with', () => {
    for (const language of LANGUAGES) {
      const fixed = i18n.getFixedT(language);
      for (const each of given) {
        const words = cardWords(each.text, lines, fixed);
        expect(words, `${language} ${each.code}`).not.toMatch(/exchanges|[{}]/);
        if ('count' in each.params) expect(words, `${language} ${each.code}`).toContain('10');
      }
      const asked = askedWords(ASKED, lines, fixed);
      for (const value of ['Claude', 'Codex', 'Docs']) expect(asked, language).toContain(value);
    }
    expect(askedWords(ASKED, lines, t)).toBe(
      'Claude 和 Codex 在「Docs」裡已經來回 10 次，中間沒有人說話，所以先停下來了。要讓它們繼續嗎？',
    );
    expect(cardWords('继续', lines, english)).toBe('Go on');
  });

  it('is told from one of the agent’s by its codes, all of them', () => {
    expect(isDaemonsOwn(lines)).toBe(true);
    expect(isDaemonsOwn([])).toBe(false);
    expect(isDaemonsOwn([...lines, line('codex_card_asks', { agent: 'Ada' })])).toBe(false);
    expect(isDaemonsOwn([{ params: {}, text: '继续', place: 'said' }])).toBe(false);
  });

  it('leaves the words of an agent’s question alone, and those it has no values for', () => {
    expect(cardWords('Blue', lines, t)).toBe('Blue');
    expect(cardWords('继续', [], t)).toBe('继续');
    expect(cardWords(THEIRS, [line('codex_card_runs', { agent: 'Ada' })], t)).toBe(THEIRS);
    for (const params of [
      {},
      { ...PAIR, to: 'later' },
      { ...PAIR, count: '10' },
      { ...PAIR, title: '' },
    ]) {
      expect(cardWords(THEIRS, [line('sub_session_exchanges', params)], t)).toBe(THEIRS);
    }
  });
});
