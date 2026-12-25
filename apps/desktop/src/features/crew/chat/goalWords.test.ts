import { afterAll, afterEach, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { CrewGoalWaiting, CrewGoalWaitReason, CrewGoalWaitWhy } from '@/ipc/types';
import { delayWords, goalWaitDetail, goalWaitWords } from './goalWords';

const t = i18n.t.bind(i18n);
const clock = () => '14:30';

const WHYS: Record<CrewGoalWaitWhy, CrewGoalWaitReason> = {
  trust_prompt: 'claude_not_ready',
  code_mode: 'claude_not_ready',
  timed_out: 'claude_not_ready',
  gone: 'unavailable',
  wider_folder: 'folder_not_shared',
  not_the_projects: 'folder_not_shared',
  not_shared: 'folder_not_shared',
  records_not_mounted: 'claude_not_ready',
  record_not_found: 'claude_not_ready',
  records_account_stopped: 'claude_not_ready',
};

function waiting(why?: CrewGoalWaitWhy): CrewGoalWaiting {
  return {
    reason: why ? WHYS[why] : 'unavailable',
    worker: { worker: { account: '1' }, name: 'Work' },
    detail: 'in plain English',
    ...(why ? { why } : {}),
  };
}

describe('what a goal’s wait comes to', () => {
  afterAll(() => i18n.changeLanguage('zh-TW'));

  it.each(['zh-TW', 'zh-CN', 'en', 'ja'])('is worded in %s', async (language) => {
    await i18n.changeLanguage(language);
    const said = (Object.keys(WHYS) as CrewGoalWaitWhy[]).map((why) =>
      goalWaitDetail(waiting(why), clock, t),
    );
    for (const words of said) {
      expect(words).not.toContain('in plain English');
      expect(words).not.toMatch(/[{}]|goalWait/);
    }
    expect(new Set(said).size).toBe(said.length);
  });

  it('is what the programs said where that is all there is', () => {
    expect(goalWaitDetail(waiting(), clock, t)).toBe('in plain English');
    expect(goalWaitDetail(undefined, clock, t)).toBeUndefined();
  });
});

describe('a goal whose lead’s sandbox was too busy to start it', () => {
  afterAll(() => i18n.changeLanguage('zh-TW'));

  it.each([
    [
      'zh-TW',
      'Work 的沙箱很忙，稍後自動重試',
      'Claude Code 啟動得太慢。14:30 會再試一次，不用你做什麼。',
    ],
    [
      'zh-CN',
      'Work 的沙箱很忙，稍后自动重试',
      'Claude Code 启动得太慢。14:30 会再试一次，不用你做什么。',
    ],
    [
      'en',
      'Work’s sandbox is busy, trying again later',
      'Claude Code was too slow to get ready. It’s tried again at 14:30; you don’t need to do anything.',
    ],
    [
      'ja',
      'Work のサンドボックスが混み合っているため、あとで再試行します',
      'Claude Code の起動に時間がかかり、準備が間に合いませんでした。14:30 にもう一度試します。操作は必要ありません。',
    ],
  ])('says that and when it is tried again in %s', async (language, title, detail) => {
    await i18n.changeLanguage(language);
    const busy = { ...waiting('timed_out'), until: '2026-12-23T05:30:00Z' };
    expect(goalWaitWords(busy, clock, t)).toBe(title);
    expect(goalWaitDetail(busy, clock, t)).toBe(detail);
  });
});

describe('a goal an account’s Codex leads', () => {
  const codex = { worker: { codex: '1' }, name: 'Work · Codex' };
  const starts = { reason: 'claude' as const, since: '2026-12-05T10:00:00Z' };
  afterEach(() => i18n.changeLanguage('zh-TW'));

  it.each(['zh-TW', 'zh-CN', 'en', 'ja'])('says nothing of Claude in %s', async (language) => {
    await i18n.changeLanguage(language);
    const slow = { ...waiting('timed_out'), worker: codex };
    for (const words of [
      goalWaitWords(slow, clock, t),
      goalWaitDetail(slow, clock, t),
      goalWaitDetail({ ...slow, why: 'record_not_found' }, clock, t),
      goalWaitDetail({ ...slow, until: '2026-12-23T05:30:00Z' }, clock, t),
      delayWords({ delay: starts, lead: codex }, t),
    ]) {
      expect(words).toContain('Codex');
      expect(words).not.toMatch(/Claude|[{}]/);
    }
  });

  it('names the program that starts: its lead’s, or that of who takes over', () => {
    const claude = { worker: { account: '1' }, name: 'Work' };
    expect(delayWords({ delay: starts, lead: codex }, t)).toBe('Codex 正在啟動…');
    expect(delayWords({ delay: { ...starts, worker: codex }, lead: claude }, t)).toBe(
      'Codex 正在啟動…',
    );
    expect(delayWords({ delay: starts, lead: claude }, t)).toBe('Claude Code 正在啟動…');
    expect(delayWords({ delay: starts }, t)).toBe('Claude Code 正在啟動…');
  });
});

describe('a goal whose lead cannot work', () => {
  afterEach(() => i18n.changeLanguage('zh-TW'));

  it.each([
    ['zh-TW', 'Work 的 Claude 要重新登入', 'Work 的 Codex 要重新登入', '駕駛員要重新登入'],
    ['zh-CN', 'Work 的 Claude 要重新登录', 'Work 的 Codex 要重新登录', '驾驶员要重新登录'],
    [
      'ja',
      'Work の Claude は再サインインが必要です',
      'Work の Codex は再サインインが必要です',
      'パイロットは再サインインが必要です',
    ],
    [
      'en',
      'Claude in Work needs to sign in again',
      'Codex in Work needs to sign in again',
      'Pilot needs to sign in again',
    ],
  ])('says in %s which of its account’s two has to sign in', async (language, ...words) => {
    await i18n.changeLanguage(language);
    const signedOut = (worker: CrewGoalWaiting['worker']) =>
      goalWaitWords({ reason: 'signed_out', ...(worker ? { worker } : {}) }, clock, t);
    expect([
      signedOut({ worker: { account: '1' }, name: 'Work' }),
      signedOut({ worker: { codex: '1' }, name: 'Work · Codex' }),
      signedOut(undefined),
    ]).toEqual(words);
  });
});

describe('a goal handed over ahead of its lead’s limit', () => {
  afterAll(() => i18n.changeLanguage('zh-TW'));

  it.each([
    ['zh-TW', 'Work 額度快用完，正在換 Personal 接手…'],
    ['zh-CN', 'Work 额度快用完，正在换 Personal 接手…'],
    ['en', 'Work had nearly used up its usage; Personal is taking over…'],
    ['ja', 'Work が利用枠をほぼ使い切ったため、Personal に引き継いでいます…'],
  ])('says why in %s', async (language, said) => {
    await i18n.changeLanguage(language);
    const delay = {
      reason: 'handover' as const,
      since: '2026-12-05T10:00:00Z',
      worker: { worker: { account: '1' }, name: 'Work' },
      cause: 'nearly_full' as const,
    };
    const lead = { worker: { account: '2' }, name: 'Personal' };
    expect(delayWords({ delay, lead }, t)).toBe(said);
  });
});

describe('a goal whose conversation has no record any more', () => {
  const work = { worker: { account: '1' }, name: 'Work' };
  const delay = {
    reason: 'handover' as const,
    since: '2026-12-05T10:00:00Z',
    worker: work,
    cause: 'record_missing' as const,
  };

  it('says its lead goes on in a new one, or who takes over', () => {
    expect(delayWords({ delay, lead: work }, t)).toBe('正在開新對話接手…');
    const lead = { worker: { account: '2' }, name: 'Personal' };
    expect(delayWords({ delay, lead }, t)).toBe('Work 對話紀錄不在了，正在換 Personal 接手…');
  });
});

describe('a goal that waits while all work is paused', () => {
  it('names the plugin that paused it, else says only that all is paused', () => {
    const paused: CrewGoalWaiting = { reason: 'paused' };
    const plugin = { id: 'p1', slug: 'tidy', name: 'Tidy' };
    expect(goalWaitWords(paused, clock, t)).toBe('全部暫停中');
    expect(goalWaitWords(paused, clock, t, plugin)).toBe('插件「Tidy」暫停了全部工作');
  });
});
