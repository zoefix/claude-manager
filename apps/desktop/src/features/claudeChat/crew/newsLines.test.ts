import lines from '@newsLines';
import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { type NewsSaid, namedCount, newsLines, postLines } from './newsLines';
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

  it.each(lines.posts)('read Claude Manager’s board posts as it writes them: $name', (post) => {
    const read = postLines(post.text);
    expect(read.said).toEqual(post.said);
    expect(read.parts).toEqual(post.parts);
    expect(read.original).not.toMatch(/ \(t0000/);
  });

  it('read the tails of long lists in board posts', () => {
    const landed = postLines(
      'Goal “x” landed on main, changing `a.rs` and 3 more, which you change too. Merge main into your branch before you report.',
    );
    expect(landed.said).toEqual({
      kind: 'postLanded',
      goal: 'x',
      into: 'main',
      files: ['a.rs'],
      moreFiles: 3,
    });
    const merged = newsLines(
      told(
        "Board: Merging “x” (t00001) changed files that open tasks change too: “a” (t00002) (`a.rs`); and 4 more. Each was told to take the goal's branch in.",
      ),
    );
    expect(merged?.entries[0]?.said).toEqual({ kind: 'boardMerged', title: 'x', count: 5 });
    const back = postLines(
      '“x” (t00001) went back to its author with 9 comments of review t00002 (審查), round 1 of 3:\n1. a.rs: long…\n… and 8 more',
    );
    expect(back.said).toMatchObject({ kind: 'reviewSentBack', comments: 9 });
    expect(back.parts.at(-1)).toEqual({ label: null, text: '… and 8 more' });
  });

  it('keep a board post they do not know as it came', () => {
    expect(postLines('Something new on the board.')).toEqual({
      said: null,
      parts: [],
      original: 'Something new on the board.',
    });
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
    ['paused', ['你暫停了所有工作']],
    ['disks_low', ['工作會用到的磁碟快滿了（剩不到 20 GB，也不到一成），還沒有工作因此停下']],
  ])('%s', (name, sentences) => {
    expect(newsSentences(said(name), t, clock)).toEqual(sentences);
  });

  it('sets a Latin name apart and steps a title’s own quotes down', () => {
    const asked: NewsSaid = { kind: 'question', member: 'Codex', title: '改「登入」頁' };
    expect(newsSentences(asked, t, clock)).toEqual(['Codex 對「改『登入』頁」有個問題']);
  });

  it.each([
    ['board_question_cannot', ['前端在討論板上問駕駛員', '原本問的是文件，但它現在沒辦法回答']],
    [
      'board_post_left',
      [
        '介面設計在討論板上發了一則只給駕駛員的貼文',
        '還有 3 位相關路徑的負責人沒收到：一則貼文最多送給六位',
      ],
    ],
    ['board_question_person', ['你在討論板上問駕駛員', '原本問的是文件，但它現在沒辦法回答']],
    ['verify_sent_back', ['審查把「登入頁表單樣式」連同意見退回給前端（第 2 輪，最多 3 輪）']],
    ['verify_waiting', ['「登入頁表單樣式」在等審查驗證，它目前沒有空位']],
    ['verify_passed', ['審查驗證「登入頁表單樣式」通過']],
    ['verify_to_lead', ['審查對「登入頁表單樣式」的驗證需要駕駛員判斷']],
    ['no_progress', ['後端在「第三方登入」連續 3 輪沒有改檔、提交或回報']],
    ['board_post_system', ['系統在討論板上發了一則只給駕駛員的貼文']],
    ['board_question_from_text', ['前端在討論板上問駕駛員', '從文字讀出']],
    ['board_post_from_text', ['後端在討論板上發了一則只給駕駛員的貼文', '從文字讀出']],
    [
      'board_braked',
      ['這一小時討論板已引起 20 次回合，到了上限：[2026-12-10T15:00:00Z] 前成員的貼文只送給駕駛員'],
    ],
    [
      'board_line_overlap',
      [
        '「登入頁表單樣式」和「登入狀態與權杖更新」都改到 apps/desktop/src/features/auth/、src/auth/session.ts，分工由駕駛員決定',
      ],
    ],
  ])('board: %s', (name, sentences) => {
    expect(newsSentences(said(name), t, clock)).toEqual(sentences);
  });

  it('word Claude Manager’s board posts', () => {
    const post = (name: string) => lines.posts.find((each) => each.name === name)?.said as NewsSaid;
    expect(newsSentences(post('post_landed'), t, clock)).toEqual([
      '目標「桌面版捲動卡頓」已合入 main，改到這個任務也在改的 apps/desktop/src/ui/Button.tsx、apps/desktop/src/ui/List.tsx；交件前要先把 main 合進來',
    ]);
    expect(newsSentences(post('review_no_verdict'), t, clock)).toEqual([
      '「登入頁表單樣式」的審查結論（審查）：沒有結論（第 2 輪，最多 3 輪）',
    ]);
  });

  it('has a sentence for every kind the daemon says', () => {
    for (const language of ['en', 'zh-TW', 'zh-CN', 'ja']) {
      const each = i18n.getFixedT(language);
      for (const entry of [...lines.entries, ...lines.posts]) {
        for (const sentence of newsSentences(entry.said as NewsSaid, each, clock)) {
          expect(sentence, `${language} ${entry.name}`).not.toMatch(/crew\.news|\{|^$/);
        }
      }
    }
  });
});
