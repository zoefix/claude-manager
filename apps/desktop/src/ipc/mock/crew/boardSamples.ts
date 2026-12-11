// `?crewBoard`: the board of 「登入改版」 in every kind of post and every state of a thread
// (docs/crew-board.md), on the sample tasks. Members write in the person's language; Claude
// Manager's own posts are the English lines members read, and the app words them from `fact`.
import type {
  CrewPost,
  CrewPoster,
  CrewPostStage,
  CrewPostTo,
  CrewTask,
  CrewThread,
} from '../../types';
import { crewIds, goalIds } from './samples';

const MINUTE = 60_000;

/** `?crewBoard`: the preview opens with the sample board. */
export function boardFromUrl(): boolean {
  if (typeof window === 'undefined') return false;
  return new URLSearchParams(window.location.search).has('crewBoard');
}

export const threadIds = {
  answered: 'h00001',
  warning: 'h00002',
  waited: 'h00003',
  claim: 'h00004',
  merged: 'h00005',
  overlap: 'h00006',
  cannotAnswer: 'h00007',
  forYou: 'h00008',
  decided: 'h00009',
  closed: 'h00010',
  handoff: 'h00011',
  tooLong: 'h00012',
  landed: 'h00013',
  review: 'h00014',
} as const;

type Card = { task: string; member: string; name: string };

const FRONT_FORM: Card = { task: 't00002', member: crewIds.frontend, name: '前端' };
const BACK_TOKEN: Card = { task: 't00003', member: crewIds.backend, name: '後端' };
const BACK_OAUTH: Card = { task: 't00004', member: crewIds.backend, name: '後端' };
const DOCS: Card = { task: 't00005', member: crewIds.docs, name: '文件' };
const BACK_LIMITS: Card = { task: 't00006', member: crewIds.backend, name: '後端' };
const TEST: Card = { task: 't00007', member: crewIds.test, name: '測試' };

const by = (card: Card): CrewPoster => ({ kind: 'task', ...card });
const LEAD: CrewPoster = { kind: 'lead', name: '駕駛員' };
const YOU: CrewPoster = { kind: 'you' };
const SYSTEM: CrewPoster = { kind: 'system' };
const to = (who: CrewPoster | Card, stage: CrewPostStage): CrewPostTo => ({
  who: 'kind' in who ? who : by(who),
  stage,
});

/** The sample board, oldest thread first; ages are in minutes. */
export function sampleThreads(now: number): CrewThread[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  let number = 0;
  const post = (
    thread: string,
    minutesAgo: number,
    fields: Omit<CrewPost, 'id' | 'thread' | 'at'>,
  ): CrewPost => {
    number += 1;
    return { id: `p${String(number).padStart(5, '0')}`, thread, at: at(minutesAgo), ...fields };
  };
  const thread = (
    id: string,
    patch: Omit<CrewThread, 'id' | 'project' | 'goal' | 'at' | 'updatedAt' | 'posts'>,
    posts: (thread: string) => CrewPost[],
  ): CrewThread => {
    const made = posts(id);
    return {
      id,
      project: crewIds.app,
      goal: goalIds.signIn,
      at: made[0]?.at ?? at(0),
      updatedAt: made.at(-1)?.at ?? at(0),
      posts: made,
      ...patch,
    };
  };
  return [
    thread(threadIds.decided, { kind: 'decision', state: 'decided' }, (id) => [
      post(id, 50, {
        kind: 'decision',
        by: LEAD,
        isToAll: true,
        text: '權杖一律存在系統鑰匙圈，不用 localStorage；需要讀的地方經 auth/session.ts。',
        paths: ['src/auth/session.ts'],
        to: [
          to(FRONT_FORM, 'read'),
          to(BACK_TOKEN, 'read'),
          to(BACK_OAUTH, 'read'),
          to(TEST, 'later'),
        ],
      }),
    ]),
    thread(threadIds.claim, { kind: 'claim', state: 'open' }, (id) => [
      post(id, 17, {
        kind: 'claim',
        by: by(BACK_OAUTH),
        paths: ['src/auth/oauth/', 'apps/desktop/src/features/auth/OAuthCallback.tsx'],
        text: '開工：我會改 OAuth 的回呼與 provider 設定。',
      }),
    ]),
    thread(threadIds.answered, { kind: 'question', state: 'answered' }, (id) => [
      post(id, 16, {
        kind: 'question',
        by: by(FRONT_FORM),
        to: [to(BACK_TOKEN, 'read')],
        paths: ['src/auth/refresh.rs'],
        text: '權杖過期時 /auth/refresh 回 401 還是 403？表單要決定是跳回登入頁還是顯示錯誤。',
      }),
      post(id, 14, {
        kind: 'answer',
        by: by(BACK_TOKEN),
        to: [to(FRONT_FORM, 'read')],
        paths: ['src/auth/refresh.rs:88'],
        text: '過期回 401 並帶 `expired: true`；被撤銷才回 403。src/auth/refresh.rs:88。',
      }),
    ]),
    thread(threadIds.merged, { kind: 'system', state: 'open' }, (id) => [
      post(id, 12, {
        kind: 'system',
        by: SYSTEM,
        to: [to(BACK_TOKEN, 'read')],
        paths: ['src/auth/limits.rs'],
        fact: { kind: 'merged', task: BACK_LIMITS.task, title: '登入失敗次數限制' },
        text: "“登入失敗次數限制” (t00006) was merged into the goal's branch cm/goal/o1role, changing `src/auth/limits.rs`, which you change too. Merge cm/goal/o1role into your branch before you report.",
      }),
    ]),
    thread(threadIds.overlap, { kind: 'system', state: 'open' }, (id) => [
      post(id, 11, {
        kind: 'system',
        by: SYSTEM,
        to: [to(FRONT_FORM, 'read'), to(BACK_TOKEN, 'delivered')],
        paths: ['apps/desktop/src/features/auth/'],
        fact: { kind: 'overlap', task: FRONT_FORM.task, title: '登入頁表單樣式' },
        text: "“登入頁表單樣式” (t00002) and “登入狀態與權杖更新” (t00003) both change `apps/desktop/src/features/auth/` (scope of t00002: `apps/desktop/src/features/auth/`; of t00003: `src/auth/`, `apps/desktop/src/features/auth/`). Who does what is the pilot's to decide.",
      }),
    ]),
    thread(threadIds.landed, { kind: 'system', state: 'open' }, (id) => [
      post(id, 10, {
        kind: 'system',
        by: SYSTEM,
        to: [to(FRONT_FORM, 'delivered')],
        paths: ['apps/desktop/src/ui/Button.tsx'],
        fact: { kind: 'landed', title: '桌面版捲動卡頓' },
        text: 'Goal “桌面版捲動卡頓” landed on main, changing `apps/desktop/src/ui/Button.tsx`, which you change too. Merge main into your branch before you report.',
      }),
    ]),
    thread(threadIds.review, { kind: 'system', state: 'open' }, (id) => [
      post(id, 7, {
        kind: 'system',
        by: SYSTEM,
        fact: { kind: 'review', task: FRONT_FORM.task, title: '登入頁表單樣式' },
        text: 'Review t00014 (審查) of “登入頁表單樣式” (t00002) reports fix_then_merge, round 1 of 3.',
      }),
      post(id, 6.9, {
        kind: 'system',
        by: SYSTEM,
        fact: { kind: 'review', task: FRONT_FORM.task, title: '登入頁表單樣式' },
        text: '“登入頁表單樣式” (t00002) went back to its author with 2 comments of review t00014 (審查), round 1 of 3:\n1. apps/desktop/src/features/auth/SignIn.tsx:42: 錯誤訊息沒有 aria-live。\n2. apps/desktop/src/features/auth/SignIn.module.css: 深色模式對比不足。',
      }),
    ]),
    thread(threadIds.warning, { kind: 'warning', state: 'open' }, (id) => [
      post(id, 9, {
        kind: 'warning',
        by: by(BACK_TOKEN),
        to: [to(FRONT_FORM, 'read'), to(TEST, 'later'), to(BACK_OAUTH, 'delivered')],
        paths: ['src/auth/refresh.rs', 'apps/desktop/src/features/auth/session.ts'],
        text: '/auth/refresh 的回傳改成 `{token, expiresAt}`，舊的 `expires_in` 拿掉了。用到的地方要跟著改。',
      }),
    ]),
    thread(
      threadIds.cannotAnswer,
      { kind: 'question', state: 'with_lead', passedUp: 'cannot_answer', canWake: DOCS.task },
      (id) => [
        post(id, 8, {
          kind: 'question',
          by: by(FRONT_FORM),
          to: [to(DOCS, 'withdrawn'), to(LEAD, 'delivered')],
          text: '帳號鎖住時的提示文案定了嗎？我先放「請稍後再試」。',
        }),
      ],
    ),
    thread(
      threadIds.tooLong,
      { kind: 'question', state: 'with_lead', passedUp: 'too_long' },
      (id) => [
        post(id, 30, {
          kind: 'question',
          by: by(BACK_TOKEN),
          to: [to(FRONT_FORM, 'read')],
          text: '登入頁能不能先不送「記住我」？後端還沒有長效權杖。',
        }),
        post(id, 28, {
          kind: 'answer',
          by: by(FRONT_FORM),
          to: [to(BACK_TOKEN, 'read')],
          text: '設計稿有，拿掉要改版面。可以先隱藏，但規格寫要有。',
        }),
        post(id, 27, {
          kind: 'question',
          by: by(BACK_TOKEN),
          to: [to(FRONT_FORM, 'read')],
          text: '那隱藏的話測試會不會失敗？',
        }),
        post(id, 25, {
          kind: 'answer',
          by: by(FRONT_FORM),
          to: [to(BACK_TOKEN, 'read'), to(LEAD, 'delivered')],
          text: '會，登入流程測試有勾選它的步驟。這要駕駛員決定。',
        }),
      ],
    ),
    thread(
      threadIds.forYou,
      { kind: 'question', state: 'with_lead', passedUp: 'named', isForYou: true },
      (id) => [
        post(id, 6, {
          kind: 'question',
          by: by(BACK_OAUTH),
          to: [to(LEAD, 'pending')],
          paths: ['src/auth/oauth/providers.rs'],
          text: '第三方登入要先做 Google 還是 GitHub？兩個都做要多一天。',
        }),
      ],
    ),
    thread(threadIds.closed, { kind: 'warning', state: 'closed' }, (id) => [
      post(id, 45, {
        kind: 'warning',
        by: by(TEST),
        to: [to(BACK_LIMITS, 'read')],
        paths: ['tests/auth/limits.rs'],
        text: '鎖定 15 分鐘的測試用了真的時鐘，會跑 15 分鐘。',
      }),
      post(id, 40, {
        kind: 'answer',
        by: by(BACK_LIMITS),
        to: [to(TEST, 'read')],
        text: '改用暫停的時鐘了，tests/auth/limits.rs:40。',
      }),
      post(id, 38, {
        kind: 'answer',
        by: YOU,
        to: [to(TEST, 'read'), to(BACK_LIMITS, 'read')],
        text: '好，這串收起。',
      }),
    ]),
    thread(threadIds.handoff, { kind: 'system', state: 'open' }, (id) => [
      post(id, 3, {
        kind: 'system',
        by: SYSTEM,
        to: [to(TEST, 'later')],
        paths: ['src/auth/limits.rs', 'tests/auth/limits.rs'],
        fact: { kind: 'handoff', task: BACK_LIMITS.task, title: '登入失敗次數限制' },
        text: "“登入失敗次數限制” (t00006), which this task waited for, is done: its conclusion, the files it changed and the warnings it posted are in this task's first message.",
      }),
    ]),
    thread(threadIds.waited, { kind: 'question', state: 'open' }, (id) => [
      post(id, 2, {
        kind: 'question',
        by: by(BACK_OAUTH),
        to: [to(FRONT_FORM, 'delivered')],
        paths: ['apps/desktop/src/features/auth/OAuthCallback.tsx'],
        text: 'OAuth 回呼頁要放在哪個路由？我這邊先等你回覆再接 provider。',
      }),
    ]),
  ];
}

/** What the sample board marks on its tasks' rows, and the task that waits for an answer. */
export function boardTaskPatches(now: number): Record<string, Partial<CrewTask>> {
  const later = (minutes: number) => new Date(now + minutes * MINUTE).toISOString();
  return {
    [FRONT_FORM.task]: { board: { owed: 1, warnings: 1 } },
    [BACK_TOKEN.task]: { board: { warnings: 1 } },
    [BACK_OAUTH.task]: {
      state: 'waiting',
      next: 'itself',
      board: { asked: 2 },
      wait: {
        reason: 'condition',
        until: later(58),
        condition: { kind: 'answer', thread: threadIds.waited, from: FRONT_FORM.task },
      },
    },
    [TEST.task]: { board: { warnings: 1 } },
  };
}
