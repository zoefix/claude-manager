import lines from '@newsLines';
import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { type NewsLabel, type NewsSaid, namedCount, newsLines } from './newsLines';
import { newsSentences } from './newsWords';

const told = (...entries: string[]) => `${lines.head}\n${entries.join('\n\n')}\n`;
const clock = (at: string) => `[${at}]`;
const named = (name: string) => lines.entries.find((entry) => entry.name === name);

describe('news the daemon typed in', () => {
  it.each(lines.entries)('read back as the daemon says them: $name', (entry) => {
    const read = newsLines(told(entry.text));
    expect(read?.more).toBe(0);
    expect(read?.entries).toHaveLength(1);
    const [only] = read?.entries ?? [];
    expect(only?.said).toEqual(entry.said);
    expect(only?.parts).toEqual(entry.parts);
  });

  it('read back news from before the pilot was renamed', () => {
    const moved = named('moved_in');
    const earlier = (moved?.text ?? '').replace('The pilot of goal', 'The lead of goal');
    expect(earlier).toMatch(/^The lead of goal/);
    expect(newsLines(told(earlier))?.entries[0]?.said).toEqual(moved?.said);
  });

  it('come apart where a blank line stands outside members’ words, with how many more come', () => {
    const [question, done, stopped] = ['question', 'done', 'stopped'].map(named);
    const more = lines.more.replace('{count}', '3');
    const read = newsLines(
      `${told(question?.text ?? '', done?.text ?? '', stopped?.text ?? '')}\n${more}\n`,
    );
    expect(read?.entries.map((entry) => entry.said?.kind)).toEqual(['question', 'done', 'stopped']);
    expect(read?.more).toBe(3);
    const blank = '<data 0123456789ab>\nOne.\n\nTwo.\n</data 0123456789ab>';
    const spaced = (stopped?.text ?? '').replace(/<data[\s\S]*?<\/data 0123456789ab>/, blank);
    expect(newsLines(told(spaced))?.entries[0]?.parts).toEqual([
      { label: 'detail', text: 'One.\n\nTwo.' },
    ]);
    expect(newsLines(told(question?.text ?? '').replace(/\n/g, '\r\n'))?.entries[0]?.said).toEqual(
      question?.said,
    );
  });

  it('keep what they do not know as it came, without what is for Claude', () => {
    const read = newsLines(told('Something new happened to “登入頁” (t00001).\nNext: read it.'));
    expect(read?.entries[0]).toEqual({
      said: null,
      parts: [],
      original: 'Something new happened to “登入頁”.',
    });
    const odd = 'The person paused all work: nothing starts, merges or lands until it is resumed.';
    expect(newsLines(told(`${odd}\nA line of a newer daemon.`))?.entries[0]?.parts).toEqual([
      { label: null, text: 'A line of a newer daemon.' },
    ]);
  });

  it('keep a kind whose words changed as it came, with its new lines', () => {
    const approval = named('approval_summary')?.text ?? '';
    const changed = approval.replace('Its summary, as the person reads it first:', 'Its gist:');
    expect(newsLines(told(changed))?.entries[0]?.parts.at(-2)).toEqual({
      label: null,
      text: 'Its gist:',
    });
    const room = (named('quota_runs_out')?.text ?? '').replace('Cards with room', 'Seats free');
    const read = newsLines(told(room))?.entries[0];
    expect(read?.said).toMatchObject({ kind: 'quotaRunsOut' });
    expect(read?.said).not.toHaveProperty('room');
    expect(read?.parts).toEqual([{ label: null, text: 'Seats free now: 審查, 後端.' }]);
    const window = (named('quota_runs_out')?.text ?? '').replace(
      'its weekly usage',
      'its monthly usage',
    );
    expect(newsLines(told(window))?.entries[0]?.said).toBeNull();
  });

  it('are only what the daemon typed in', () => {
    expect(newsLines('[Collaboration update]\n\nTask t7k2a "x" — Demo1 finished.')).toBeNull();
    expect(newsLines('please read the [Crew update]\n')).toBeNull();
  });

  it('count the tasks a list names', () => {
    expect(namedCount('t00001')).toBe(1);
    expect(namedCount('t00001, t00002')).toBe(2);
    expect(namedCount('t00001, t00002 and 38 more')).toBe(40);
  });
});

describe('news in the person’s language', () => {
  const t = i18n.getFixedT('zh-TW');
  const said = (name: string) => named(name)?.said as NewsSaid;

  it.each([
    ['question', ['前端對「登入頁」有個問題']],
    ['approval', ['前端為「登入頁」請求執行指令']],
    ['approval_summary', ['前端為「登入頁」請求執行指令']],
    ['approval_script_changed', ['前端為「登入頁」請求執行指令']],
    ['approval_same', ['後端為「註冊頁」請求執行同一條指令']],
    ['done', ['後端回報「註冊頁」完成了', '第 1 版，共 2 版']],
    ['done_review', ['前端回報「部署」完成，但還沒驗證', '審查結論：修了再放行，2 則意見']],
    ['done_failed', ['前端回報「部署」做不到']],
    ['stopped', ['後端在「API 限流」停下了：同樣的錯誤連續出現三次']],
    ['stopped_other', ['後端在「API 限流」停下了：被停下了']],
    ['stuck_discarded', ['「發版」在等的 2 個任務已被捨棄']],
    [
      'resting',
      [
        'Work（前端、後端）已達用量上限，[2026-12-06T13:26:00Z] 重置',
        '它在這裡的 2 個任務會等著，之後自動接續',
      ],
    ],
    [
      'unavailable',
      ['Work（前端、後端）目前無法工作，已通知你', '它在這裡的 2 個任務會等著，之後自動接續'],
    ],
    ['member_back', ['Work（前端、後端）又可以工作了', '它在這裡的 2 個任務會自動接續']],
    ['member_back_family', ['Work 的 Claude/GPT 模型（前端）又可以工作了']],
    [
      'resting_family',
      [
        'Work 的 Claude/GPT 模型（前端、後端）已達用量上限，[2026-12-06T13:26:00Z] 重置',
        '它在這裡的 2 個任務會等著，之後自動接續',
      ],
    ],
    [
      'resting_family_others',
      [
        'Work 的 Claude/GPT 模型（前端、後端）已達用量上限，[2026-12-06T13:26:00Z] 重置',
        '它在其他模型上的卡片照常工作：審查',
        '它在這裡的 2 個任務會等著，之後自動接續',
      ],
    ],
    ['lineup_applied', ['你套用了陣容：前端、後端']],
    ['moved_in', ['目標「舊目標」的駕駛員把 2 個任務移到這個目標，現在歸這裡負責']],
    ['job_exited', ['背景工作結束了，結束碼 1']],
    ['hand_in_merged', ['專案佇列已合併「登入頁」，提交 abc1234']],
    ['hand_in_returned', ['專案佇列退回了「登入頁」的交件，已自動交回前端（第 1 次，最多 3 次）']],
    [
      'hand_in_kept_rounds',
      ['專案佇列又退回了「登入頁」的交件；已自動交回前端 3 次，這次不再交回'],
    ],
    ['hand_in_kept_gone', ['專案佇列退回了「登入頁」的交件；前端已不在專案裡，沒有交回']],
    ['silent', ['前端在「登入頁」已經 20 分鐘沒有動靜']],
    [
      'quota_held',
      [
        'Work（前端）的 5 小時額度已用了 95%，[2026-12-06T18:43:00Z] 重置',
        '新任務會等它重置後再開始',
      ],
    ],
    ['quota_weekly', ['Work（前端）的每週額度已用了 80%', '新任務仍會在它上面開始']],
    [
      'quota_runs_out',
      [
        '照目前的速度，Work（前端）的每週額度約在 [2026-12-06T16:00:00Z] 用完，比 [2026-12-07T08:43:00Z] 的重置還早',
        '現在還有餘力的卡片：審查、後端',
      ],
    ],
    [
      'quota_runs_out_named',
      [
        '照目前的速度，Antigravity (Claude/GPT)（前端）的 Claude/GPT 5 小時額度約在 [2026-12-06T16:00:00Z] 用完',
        '現在沒有卡片還有餘力',
      ],
    ],
    ['chats_busy', ['協作用的對話都在使用中，3 個任務排隊等候']],
    ['watch_met_sent', ['駕駛員在等的事發生了']],
    ['watch_again', ['駕駛員持續在等的事發生了（目前第 3 次），會繼續等']],
    ['watch_ended', ['駕駛員持續在等的事到了時限，不再等了，期間發生 1 次']],
    ['paused', ['你暫停了所有工作']],
    ['disks_low', ['工作會用到的磁碟快滿了（剩不到 20 GB，也不到一成），還沒有工作因此停下']],
    ['merges_rest', ['駕駛員的合併在背景做完了：其餘 2 個任務中有 1 個已合併']],
    ['merges_lost', ['駕駛員的合併做完了，但結果沒送到駕駛員：2 個任務中有 1 個已合併']],
    ['rule_confirmed', ['你確認了駕駛員提議的免問規則，這個目標的成員跑它涵蓋的指令不用再問']],
    ['rule_declined', ['你沒有採用駕駛員提議的免問規則']],
    ['rule_revoked', ['你撤銷了一條免問規則，它涵蓋的指令會重新問你']],
  ])('%s', (name, sentences) => {
    expect(newsSentences(said(name), t, clock)).toEqual(sentences);
  });

  it('sets a Latin name apart and steps a title’s own quotes down', () => {
    const asked: NewsSaid = { kind: 'question', member: 'Codex', title: '改「登入」頁' };
    expect(newsSentences(asked, t, clock)).toEqual(['Codex 對「改『登入』頁」有個問題']);
  });

  // SRPTGR5E: a watch sends the pilot's words as it holds; the person reads where they went.
  it('names each kind of words that came with the news in every language', () => {
    const labels = new Set(
      lines.entries.flatMap((entry) =>
        entry.parts.flatMap((part) => (part.label ? [part.label as NewsLabel] : [])),
      ),
    );
    expect(labels).toContain('sentTo');
    expect(labels).toContain('notSent');
    for (const language of ['en', 'zh-TW', 'zh-CN', 'ja']) {
      const each = i18n.getFixedT(language);
      for (const label of labels) {
        expect(each(`crew.news.label.${label}`), `${language} ${label}`).not.toMatch(/crew\.news/);
      }
    }
  });

  it('has a sentence for every kind the daemon says', () => {
    for (const language of ['en', 'zh-TW', 'zh-CN', 'ja']) {
      const each = i18n.getFixedT(language);
      for (const entry of lines.entries) {
        for (const sentence of newsSentences(entry.said as NewsSaid, each, clock)) {
          expect(sentence, `${language} ${entry.name}`).not.toMatch(/crew\.news|\{|^$/);
        }
      }
    }
  });
});
