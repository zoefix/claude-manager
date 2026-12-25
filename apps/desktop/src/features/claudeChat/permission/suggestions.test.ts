import { afterEach, describe, expect, it, vi } from 'vitest';
import { offeredOptions, parseSuggestions } from './suggestions';

const RULES = {
  type: 'addRules',
  rules: [{ toolName: 'Bash', ruleContent: 'npm test' }],
  behavior: 'allow',
  destination: 'localSettings',
};
const MODE = { type: 'setMode', mode: 'acceptEdits', destination: 'session' };
const DIRECTORIES = {
  type: 'addDirectories',
  directories: ['/home/u/other'],
  destination: 'session',
};

describe('parseSuggestions', () => {
  it('keeps a good list whole, and only the fields it knows', () => {
    expect(parseSuggestions([{ ...RULES, extra: 1 }, MODE, DIRECTORIES])).toEqual([
      RULES,
      MODE,
      DIRECTORIES,
    ]);
    expect(parseSuggestions([{ ...RULES, rules: [{ toolName: 'Read', other: 'x' }] }])).toEqual([
      { ...RULES, rules: [{ toolName: 'Read' }] },
    ]);
  });

  it('puts null in place of a bad entry, so indexes never shift', () => {
    const bad: unknown[] = [
      null,
      'addRules',
      { ...RULES, type: 'grantAll' },
      { ...RULES, destination: 'everywhere' },
      { ...RULES, behavior: 'maybe' },
      { ...RULES, rules: [] },
      { ...RULES, rules: Array(21).fill({ toolName: 'Bash' }) },
      { ...RULES, rules: [{ toolName: '' }] },
      { ...RULES, rules: [{ toolName: 'x'.repeat(257) }] },
      { ...RULES, rules: [{ toolName: 'Bash', ruleContent: 'x'.repeat(2001) }] },
      { ...RULES, rules: [{ toolName: 'Bash', ruleContent: 3 }] },
      { ...MODE, mode: '' },
      { ...MODE, mode: 'x'.repeat(33) },
      { ...DIRECTORIES, directories: [] },
      { ...DIRECTORIES, directories: ['x'.repeat(4097)] },
      { ...DIRECTORIES, directories: Array(21).fill('/a') },
      { ...DIRECTORIES, directories: [7] },
    ];
    for (const entry of bad) {
      expect(parseSuggestions([MODE, entry]), JSON.stringify(entry)?.slice(0, 80)).toEqual([
        MODE,
        null,
      ]);
    }
  });

  it('keeps the first eight, and nothing from an oversized or missing list', () => {
    expect(parseSuggestions(Array(9).fill(MODE))).toHaveLength(8);
    const big = { ...RULES, rules: [{ toolName: 'Bash', ruleContent: 'x'.repeat(1990) }] };
    expect(parseSuggestions(Array(8).fill(big))).toEqual([]);
    for (const raw of [undefined, null, {}, 'x', 3]) expect(parseSuggestions(raw)).toEqual([]);
  });
});

describe('offeredOptions', () => {
  afterEach(() => void vi.restoreAllMocks());

  it('offers rules in each place they can be kept, naming the file', () => {
    const at = (destination: string) =>
      offeredOptions(parseSuggestions([{ ...RULES, destination }]))[0];
    expect(at('session')).toEqual({
      index: 0,
      kind: 'rule',
      scope: 'session',
      subjects: ['Bash(npm test)'],
      file: null,
    });
    expect(at('localSettings')).toMatchObject({
      scope: 'local',
      file: '.claude/settings.local.json',
    });
    expect(at('projectSettings')).toMatchObject({
      scope: 'project',
      file: '.claude/settings.json',
    });
    expect(at('userSettings')).toMatchObject({ scope: 'user', file: '~/.claude/settings.json' });
  });

  it('writes a rule as the CLI does, a bare tool for all of it', () => {
    const [option] = offeredOptions(
      parseSuggestions([
        { ...RULES, rules: [{ toolName: 'Read' }, { toolName: 'Bash', ruleContent: 'ls:*' }] },
      ]),
    );
    expect(option?.subjects).toEqual(['Read', 'Bash(ls:*)']);
  });

  it('offers a mode for this session and directories anywhere, by their own index', () => {
    const options = offeredOptions(
      parseSuggestions([
        null,
        MODE,
        { ...DIRECTORIES, destination: 'projectSettings' },
        { ...MODE, mode: 'auto' },
        { ...MODE, mode: 'plan' },
        { ...MODE, mode: 'default' },
      ]),
    );
    expect(options.map((option) => [option.index, option.kind, option.subjects[0]])).toEqual([
      [1, 'mode', 'acceptEdits'],
      [2, 'directory', '/home/u/other'],
      [3, 'mode', 'auto'],
      [4, 'mode', 'plan'],
      [5, 'mode', 'default'],
    ]);
    expect(options[1]).toMatchObject({ scope: 'project', file: '.claude/settings.json' });
  });

  it('names a folder as the computer does, and leaves what the CLI gave as it was', () => {
    const suggestions = parseSuggestions([
      { ...DIRECTORIES, directories: ['/mnt/cm-host/c/Users/me/app', '/home/u/other'] },
      { ...RULES, rules: [{ toolName: 'Read', ruleContent: '//mnt/cm-host/c/Users/me/**' }] },
    ]);
    const subjects = () => offeredOptions(suggestions).map((option) => option.subjects);
    const rule = ['Read(//mnt/cm-host/c/Users/me/**)'];
    expect(subjects()).toEqual([['/mnt/cm-host/c/Users/me/app', '/home/u/other'], rule]);
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Windows NT 10.0');
    expect(subjects()).toEqual([['C:\\Users\\me\\app', '/home/u/other'], rule]);
  });

  it('offers nothing whose effect it cannot say exactly', () => {
    const unsupported = [
      { ...RULES, type: 'replaceRules' },
      { ...RULES, type: 'removeRules' },
      { ...RULES, behavior: 'deny' },
      { ...RULES, behavior: 'ask' },
      { ...RULES, destination: 'cliArg' },
      { ...MODE, mode: 'bypassPermissions' },
      { ...MODE, mode: 'dontAsk' },
      { ...MODE, mode: 'acceptEdits', destination: 'localSettings' },
      { ...DIRECTORIES, type: 'removeDirectories' },
      { ...DIRECTORIES, destination: 'cliArg' },
    ];
    expect(offeredOptions(parseSuggestions(unsupported))).toEqual([]);
  });
});
