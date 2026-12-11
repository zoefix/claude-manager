// What the board's tests share: a goal's board of the sample project in every kind and state, and
// a mock daemon that answers the board's methods from it and keeps what was asked.
import type { MockConnection } from '@/ipc/mock';
import type {
  CrewBoard,
  CrewInboxItem,
  CrewPost,
  CrewPoster,
  CrewPostKind,
  CrewThread,
  CrewThreadState,
} from '@/ipc/types';

type BoardMethod =
  | 'crew.board'
  | 'crew.thread'
  | 'crew.boardPost'
  | 'crew.boardSettle'
  | 'crew.boardWake';

export const PROJECT = 'g1cmdv';
export const GOAL = 'o1role';
const NOW = Date.parse('2026-12-10T06:00:00Z');
const at = (minutesAgo: number) => new Date(NOW - minutesAgo * 60_000).toISOString();

export const poster = {
  front: { kind: 'task', task: 't00002', member: 'm4frnt', name: '前端' },
  forgot: { kind: 'task', task: 't00001', member: 'm4frnt', name: '前端' },
  back: { kind: 'task', task: 't00003', member: 'm3back', name: '後端' },
  thirdParty: { kind: 'task', task: 't00004', member: 'm3back', name: '後端' },
  done: { kind: 'task', task: 't00006', member: 'm3back', name: '後端' },
  lead: { kind: 'lead' },
  you: { kind: 'you' },
  system: { kind: 'system' },
} satisfies Record<string, CrewPoster>;

function post(
  id: string,
  thread: string,
  kind: CrewPostKind,
  by: CrewPoster,
  text: string,
  minutesAgo: number,
  more: Partial<CrewPost> = {},
): CrewPost {
  return { id, thread, kind, by, text, at: at(minutesAgo), ...more };
}

function thread(
  id: string,
  state: CrewThreadState,
  posts: CrewPost[],
  more: Partial<CrewThread> = {},
): CrewThread {
  const [first] = posts;
  return {
    id,
    project: PROJECT,
    goal: GOAL,
    kind: first?.kind ?? 'question',
    state,
    posts,
    at: first?.at ?? at(0),
    updatedAt: posts.at(-1)?.at ?? at(0),
    ...more,
  };
}

const decision = post(
  'p40',
  'h4dec',
  'decision',
  poster.lead,
  'API 一律回傳 ISO 8601 時間字串。',
  50,
  {
    isToAll: true,
  },
);

/** The sample goal's threads, the latest active first. */
export function sampleThreads(): CrewThread[] {
  return [
    thread('h1ask', 'open', [
      post(
        'p10',
        'h1ask',
        'question',
        poster.front,
        '登入 API 的錯誤碼要沿用 401 還是改 403？',
        3,
        {
          to: [{ who: poster.back, stage: 'delivered' }],
          paths: ['src/api/login.ts:42'],
        },
      ),
    ]),
    thread('h2warn', 'open', [
      post(
        'p20',
        'h2warn',
        'warning',
        poster.back,
        '權杖欄位改名為 accessToken，前端記得跟著改。',
        8,
        {
          to: [
            { who: poster.front, stage: 'read' },
            { who: poster.forgot, stage: 'later' },
          ],
          paths: ['src/auth/token.rs', 'src/api/'],
        },
      ),
    ]),
    thread(
      'h3wake',
      'with_lead',
      [
        post(
          'p30',
          'h3wake',
          'question',
          poster.thirdParty,
          '失敗次數的上限是寫死還是讀設定？',
          12,
          {
            to: [
              { who: poster.done, stage: 'later' },
              { who: poster.lead, stage: 'pending' },
            ],
          },
        ),
      ],
      { passedUp: 'cannot_answer', isForYou: true, canWake: 't00006' },
    ),
    thread('h5sys', 'open', [
      post('p50', 'h5sys', 'system', poster.system, '你和「後端」都改到 src/api/。', 20, {
        to: [
          { who: poster.front, stage: 'read' },
          { who: poster.back, stage: 'delivered' },
        ],
        paths: ['src/api/'],
        fact: { kind: 'overlap', task: 't00003', title: '登入狀態與權杖更新' },
      }),
    ]),
    thread('h6done', 'answered', [
      post('p60', 'h6done', 'question', poster.forgot, '重設信的連結有效多久？', 40, {
        to: [{ who: poster.back, stage: 'read' }],
      }),
      post('p61', 'h6done', 'answer', poster.back, '30 分鐘，寫在 src/auth/reset.rs:18。', 35, {
        to: [{ who: poster.forgot, stage: 'read' }],
        paths: ['src/auth/reset.rs:18'],
      }),
    ]),
    thread('h4dec', 'decided', [decision]),
    thread('h7closed', 'closed', [
      post('p70', 'h7closed', 'warning', poster.front, '別動 SignIn.module.css 的顏色變數。', 90, {
        to: [{ who: poster.back, stage: 'read' }],
      }),
    ]),
  ];
}

export function sampleBoard(threads = sampleThreads()): CrewBoard {
  return {
    project: PROJECT,
    goal: GOAL,
    threads,
    decisions: [decision],
    budget: { turns: 4, limit: 20, mode: 'on' },
  };
}

export interface BoardCall {
  method: BoardMethod;
  params: Record<string, unknown>;
}

/** The latest call of `method`: reading the board again may come after it. */
export function last(calls: readonly BoardCall[], method: BoardMethod): BoardCall | undefined {
  return calls.findLast((call) => call.method === method);
}

/**
 * Answers the board's methods from `board` (the filter applied as the daemon would) and keeps
 * every call; everything else goes to the mock as before.
 */
export function withBoard(
  connection: MockConnection,
  board: CrewBoard = sampleBoard(),
  inbox: readonly CrewInboxItem[] = [],
) {
  const calls: BoardCall[] = [];
  const original = connection.client.call.bind(connection.client);
  const byId = new Map(board.threads.map((one) => [one.id, one]));
  const answer = (method: BoardMethod, params: Record<string, unknown>): unknown => {
    switch (method) {
      case 'crew.board': {
        const filter = (params.filter ?? {}) as { kind?: CrewPostKind; member?: string };
        const threads = board.threads.filter(
          (one) =>
            (!filter.kind || one.kind === filter.kind) &&
            (!filter.member ||
              one.posts.some(
                (each) =>
                  each.by.member === filter.member ||
                  (each.to ?? []).some((to) => to.who.member === filter.member),
              )),
        );
        return { ...board, threads };
      }
      case 'crew.thread':
      case 'crew.boardPost':
      case 'crew.boardSettle':
      case 'crew.boardWake': {
        const found = byId.get(String(params.thread ?? ''));
        if (!found) throw new Error('no such thread');
        return found;
      }
    }
  };
  const passOn = original as (name: string, given: unknown) => Promise<unknown>;
  const call = (method: string, params: unknown) => {
    if (method === 'crew.inbox' && inbox.length > 0) {
      return passOn(method, params).then((read) => {
        const got = read as { project: string; items: CrewInboxItem[] };
        return { ...got, items: [...got.items, ...inbox] };
      });
    }
    if (!method.startsWith('crew.board') && method !== 'crew.thread') return passOn(method, params);
    const given = (params ?? {}) as Record<string, unknown>;
    calls.push({ method: method as BoardMethod, params: given });
    try {
      return Promise.resolve(answer(method as BoardMethod, given));
    } catch (error) {
      return Promise.reject(error);
    }
  };
  connection.client.call = call as typeof connection.client.call;
  return { calls };
}

/** The inbox's word that a thread waits for the person (`thread`). */
export function threadItem(thread = 'h3wake'): CrewInboxItem {
  return {
    key: `thread:${thread}`,
    kind: 'thread',
    goal: GOAL,
    id: thread,
    task: 't00004',
    title: '登入頁改版並補測試',
    text: '失敗次數的上限是寫死還是讀設定？',
    at: at(12),
  };
}
