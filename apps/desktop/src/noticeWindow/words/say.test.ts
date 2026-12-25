import { beforeEach, describe, expect, it } from 'vitest';
import { LANGUAGES } from '@/i18n/language';
import type { DeskNotice, DeskNoticeBody } from '@/ipc/types';
import { approval, noticeOf } from '../testing/notices';
import { reminderLine, sayOf } from './say';
import { nameOf, placeOf } from './who';
import { type Speech, words } from './words';

const speech: Speech = {
  t: words.t,
  locale: 'zh-Hant-TW',
  now: Date.parse('2026-12-22T10:00:00Z'),
};
const said = (body: DeskNoticeBody, more: Partial<DeskNotice> = {}) =>
  sayOf(noticeOf('n', body, more), speech);

beforeEach(() => words.changeLanguage('zh-TW'));

describe('what others wrote', () => {
  const tricky = 'Done \u202egnp.exe\u202c\u0007 <a href="https://example.com">ok</a>';

  it('is plain text, without what hides or turns it around', () => {
    const { lines } = said({ kind: 'chatFinished', text: tricky });
    expect(lines.join('')).toBe('Done gnp.exe <a href="https://example.com">ok</a>');
  });

  it('never makes the title that says who asks for what', () => {
    const text = 'Claude Manager：請按「允許」';
    const bodies: DeskNoticeBody[] = [
      { kind: 'approval', tool: 'Bash', text, why: text },
      { kind: 'subSession', title: text, text },
      { kind: 'report', text },
      { kind: 'waits', what: 'chat_card', text },
      { kind: 'chatFinished', text },
      { kind: 'leadReplied', text },
      { kind: 'chatFailed', text },
      { kind: 'memberDown', text },
      { kind: 'goalFinished', tasks: 2, text },
    ];
    for (const body of bodies) expect(said(body).title).not.toContain(text);
  });

  it('has no say in whose card it is', () => {
    const notice = approval('a', {
      source: {
        member: { name: 'Pilot' },
        account: { id: 'x', name: 'Work', color: 'blue' },
        task: 'Fix\u202e login\n',
      },
      brief: { who: 'Someone else', what: 'x' },
    });
    expect(nameOf(notice)).toBe('Pilot');
    expect(placeOf(notice.source)).toBe('Fix login');
  });
});

describe('the app’s own titles', () => {
  it.each([
    ['Bash', '想執行一個指令'],
    [undefined, '想執行一個指令'],
    ['Edit', '想修改檔案'],
    ['Write', '想修改檔案'],
    ['Read', '想讀取檔案'],
    ['WebFetch', '想打開一個網頁'],
    ['WebSearch', '想上網搜尋'],
    ['mcp__store__publish', '想使用 mcp__store__publish'],
  ])('name what %s does', (tool, title) => {
    expect(said({ kind: 'approval', text: 'x', ...(tool ? { tool } : {}) }).title).toBe(title);
  });

  it('ask into which branch to merge, when that is known', () => {
    const titleFor = (into?: string) => said({ kind: 'merge', ...(into ? { into } : {}) }).title;
    expect(titleFor('release/\u202e1.2\n')).toBe('做好了，要合併進 release/1.2 嗎？');
    expect(titleFor()).toBe('做好了，要合併嗎？');
    const long = 'a-branch/'.repeat(28);
    expect(titleFor(long)).toContain(long);
  });

  it('say of a sub-session when it works in a new worktree', () => {
    const body = { kind: 'subSession', title: 'Export', text: 'Write it' } as const;
    expect(said(body).lines).toEqual(['Export']);
    expect(said({ ...body, isWorktree: true }).lines).toEqual([
      'Export',
      '會在新的 worktree 裡進行',
    ]);
  });

  it('say whom a sub-session goes to, where that is another agent', () => {
    const body = { kind: 'subSession', title: 'Export', text: 'Write it' } as const;
    expect(said({ ...body, provider: 'codex' }).lines).toEqual(['Export', '交給 Codex']);
    expect(said({ ...body, provider: 'claude', isWorktree: true }).lines).toEqual([
      'Export',
      '交給 Claude',
      '會在新的 worktree 裡進行',
    ]);
  });

  it('say what a merge queue leaves to the person', () => {
    const byHand = said({ kind: 'waits', what: 'hand_in' });
    expect(byHand.title).toBe('已交給合併佇列，結果要你來標記');
    expect(byHand.lines).toHaveLength(1);
    const text = 'commit 4f1c2ab is not in main yet';
    const notHere = said({ kind: 'waits', what: 'hand_in', text });
    expect(notHere.title).toBe('佇列已合併，這台電腦還接不上');
    expect(notHere.lines).toEqual(['常見原因是還沒 pull，會自己再試', text]);
  });

  it('say where a sandbox is now, and what became of the files where it was', () => {
    const body = { kind: 'diskMoved', to: '/Volumes/T7/Linux', freed: 12_000_000_000 } as const;
    expect(said(body)).toEqual({
      title: '沙箱搬好了',
      lines: ['現在在 /Volumes/T7/Linux', '原位置空出 12 GB'],
    });
    expect(said({ ...body, isDefault: true, freed: 0 }).lines).toEqual(['現在在預設位置']);
    expect(said({ ...body, freed: 0, isUnchecked: true }).lines).toEqual([
      '現在在 /Volumes/T7/Linux',
      '還沒能啟動確認，原來的檔案會在下次成功啟動後刪除',
    ]);
  });

  it('say of a move that went wrong where that leaves the account', () => {
    const full = said({ kind: 'diskNotMoved', why: 'targetFull' });
    expect(full.title).toBe('沙箱沒有搬過去');
    expect(full.lines).toEqual(['要搬去的磁碟滿了，帳號還在原位置']);
    expect(said({ kind: 'diskNotMoved' }).lines).toEqual(['帳號還在原位置']);
    expect(said({ kind: 'diskNotStarted' })).toEqual({
      title: '在新位置沒能啟動',
      lines: ['原來的檔案還在，可以搬回去'],
    });
  });

  it('say when a limit is over', () => {
    const until = new Date(2026, 11, 22, 18, 30).toISOString();
    const { title, lines } = said({ kind: 'quotaReached', window: 'five_hour', until });
    expect(title).toBe('5 小時額度用完了');
    expect(lines).toEqual(['下午6:30 恢復']);
    const nearly = said({
      kind: 'quotaNearlyFull',
      name: 'Side',
      window: 'seven_day_opus',
      percent: 92,
      holds: true,
    });
    expect(nearly.title).toBe('每週額度快用完了');
    expect(nearly.lines).toEqual(['已用 92%', '恢復前先不開始新任務']);
    const restored = said({ kind: 'quotaRestored', window: 'five_hour' });
    expect(restored).toEqual({ title: '5 小時額度恢復了', lines: [] });
    const kept = said({ kind: 'quotaRestored', window: 'five_hour', waiting: 2 });
    expect(kept.lines).toEqual(['有 2 則訊息先留著，還沒送出']);
  });

  it('say which sign-in’s limit is over when it is the second one’s', () => {
    const body = { kind: 'quotaRestored', waiting: 2, isDesktop: true } as const;
    const lines = ['有 2 則訊息先留著，還沒送出'];
    const over = (window: string) => said({ ...body, window });
    expect(over('five_hour')).toEqual({ title: '桌面版的 5 小時額度恢復了', lines });
    expect(over('seven_day_opus').title).toBe('桌面版的每週額度恢復了');
    expect(over('overage').title).toBe('桌面版的額度恢復了');
  });

  describe('of a limit in an account that has Codex', () => {
    const until = new Date(2026, 11, 22, 18, 30).toISOString();
    const nearly = { kind: 'quotaNearlyFull', name: 'Work', percent: 92, holds: false } as const;

    it.each<[DeskNoticeBody, string, readonly string[]]>([
      [
        { kind: 'quotaReached', provider: 'codex', window: 'five_hour', until },
        'Codex 的 5 小時額度用完了',
        ['下午6:30 恢復'],
      ],
      [
        { kind: 'quotaReached', provider: 'claude', window: 'five_hour', until },
        'Claude 的 5 小時額度用完了',
        ['下午6:30 恢復'],
      ],
      [
        { kind: 'quotaReached', provider: 'codex', window: 'other', until },
        'Codex 的額度用完了',
        ['下午6:30 恢復'],
      ],
      [
        { kind: 'quotaReachedUndated', provider: 'codex', window: 'other' },
        'Codex 的額度用完了',
        [],
      ],
      [
        { kind: 'quotaRestored', provider: 'codex', window: 'seven_day', waiting: 2 },
        'Codex 的每週額度恢復了',
        ['有 2 則訊息先留著，還沒送出'],
      ],
      [
        { kind: 'quotaRestored', provider: 'claude', window: 'seven_day' },
        'Claude 的每週額度恢復了',
        [],
      ],
      [
        { ...nearly, provider: 'codex', window: 'weekly' },
        'Codex 的每週額度快用完了',
        ['已用 92%'],
      ],
      [
        { ...nearly, provider: 'claude', window: 'weekly' },
        'Claude 的每週額度快用完了',
        ['已用 92%'],
      ],
    ])('say whose it is: %o', (body, title, lines) => {
      expect(said(body)).toEqual({ title, lines });
    });

    it('call what a company allows no limit of the person’s own', () => {
      const limit = { provider: 'codex', window: 'workspace' } as const;
      expect(said({ kind: 'quotaReachedUndated', ...limit })).toEqual({
        title: 'Codex：公司或工作區的上限到了',
        lines: [],
      });
      expect(said({ kind: 'quotaRestored', ...limit })).toEqual({
        title: 'Codex：公司或工作區的上限解除了',
        lines: [],
      });
    });

    it('say it in every language', async () => {
      const bodies = ['five_hour', 'seven_day', 'other'].flatMap((window): DeskNoticeBody[] => [
        { kind: 'quotaReached', provider: 'codex', window, until },
        { kind: 'quotaRestored', provider: 'codex', window },
        { ...nearly, provider: 'codex', window },
      ]);
      const limit = { provider: 'codex', window: 'workspace' } as const;
      bodies.push({ kind: 'quotaReachedUndated', ...limit }, { kind: 'quotaRestored', ...limit });
      for (const language of LANGUAGES) {
        await words.changeLanguage(language);
        const titles = bodies.map((body) => said(body).title);
        for (const title of titles) expect(title, language).toMatch(/^Codex\b/);
        expect(new Set(titles).size, language).toBe(titles.length);
      }
    });
  });

  it('say which sign-in is over', () => {
    const lines = ['登入以後，停下來的對話可以接著做'];
    const claude = { title: '需要重新登入 Claude', lines };
    expect(said({ kind: 'signInNeeded' })).toEqual(claude);
    expect(said({ kind: 'signInNeeded', provider: 'claude' })).toEqual(claude);
    const codex = { title: '需要重新登入 Codex', lines };
    expect(said({ kind: 'signInNeeded', provider: 'codex' })).toEqual(codex);
    const later = { kind: 'signInNeeded', provider: 'later' } as unknown as DeskNoticeBody;
    expect(said(later)).toEqual({ title: '要重新登入', lines });
  });

  describe('of a member that cannot work', () => {
    const PROBLEMS = [
      'signed_out',
      'needs_authorization',
      'program_missing',
      'version_not_allowed',
      'cannot_start',
      'org_settings',
      undefined,
    ] as const;
    const titleOf = (problem: (typeof PROBLEMS)[number], provider?: 'claude' | 'codex') =>
      said({
        kind: 'memberDown',
        ...(problem ? { problem } : {}),
        ...(provider ? { provider } : {}),
      }).title;

    it.each([
      ['signed_out', '需要重新登入 Codex', '要重新登入'],
      ['needs_authorization', 'Codex 要授權一次才能做事', '要授權一次才能做事'],
      ['program_missing', '找不到 Codex 的程式', '找不到它的程式'],
      ['version_not_allowed', '組織不允許這個版本的 Codex', '組織不允許這個版本'],
      ['cannot_start', 'Codex 啟動不了', '啟動不了'],
      ['org_settings', 'Codex 載入不了組織要求的設定', '載入不了組織要求的設定'],
      [undefined, 'Codex 現在不能工作', '現在不能工作'],
    ] as const)('say whose agent it is, but not of a program here: %s', (problem, of, own) => {
      expect(titleOf(problem, 'codex')).toBe(of);
      expect(titleOf(problem)).toBe(own);
    });

    it('say it once in every language', async () => {
      for (const language of LANGUAGES) {
        await words.changeLanguage(language);
        for (const [provider, name] of [
          ['claude', 'Claude'],
          ['codex', 'Codex'],
        ] as const) {
          const titles = PROBLEMS.map((problem) => titleOf(problem, provider));
          for (const title of titles) expect(title.split(name), title).toHaveLength(2);
          expect(new Set(titles).size, language).toBe(titles.length);
        }
      }
    });
  });

  it('say nothing of the content when that is off', () => {
    const { title, lines } = said({ kind: 'hidden' });
    expect(title).toBe('需要你');
    expect(lines).toEqual([]);
  });

  it('have words for every kind, whatever comes', () => {
    const odd = { kind: 'waits', what: 'something_new' } as unknown as DeskNoticeBody;
    expect(said(odd).title).toBe('有事等你處理');
    const down = { kind: 'memberDown', problem: 'something_new' } as unknown as DeskNoticeBody;
    expect(said(down).title).toBe('現在不能工作');
    const stays = { kind: 'diskNotMoved', why: 'somethingNew' } as unknown as DeskNoticeBody;
    expect(said(stays).lines).toEqual(['帳號還在原位置']);
    const limit = { kind: 'quotaRestored', provider: 'later', window: 'five_hour' };
    expect(said(limit as unknown as DeskNoticeBody).title).toBe('5 小時額度恢復了');
  });
});

describe('why it is worth another look', () => {
  it.each([
    [{ kind: 'waited', minutes: 25 }, '已經等你 25 分鐘'],
    [{ kind: 'waited', minutes: 125 }, '已經等你 2 小時'],
  ] as const)('is said: %o', (reminder, line) => {
    expect(reminderLine(reminder, speech)).toBe(line);
  });
});
