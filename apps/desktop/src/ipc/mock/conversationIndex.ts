import { saidProvider } from '@/features/claudeChat/provider';
import type { Methods } from '../methods';
import type {
  ConversationIndex,
  ConversationStart,
  IndexedConversation,
  IndexedProject,
  InstanceId,
} from '../types';
import { HOME, ids } from './fixtures';
import type { MockRuntime } from './runtime';
import { mockSessionId, rememberMockCopy } from './scripts/chatHistory';

// Every conversation of each sample account, as `conversations.index` answers it: many projects,
// sub-sessions a few levels deep, worktrees, conversations other accounts and this computer
// started, a project that lives only in Linux, and two folders with the same name.

type Handlers = {
  [M in 'conversations.index' | 'conversations.arrangeProjects' | 'conversations.link']: (
    params: Methods[M]['params'],
  ) => Methods[M]['result'];
};

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const SESSION_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const MAX_ARRANGED = 500;

interface Sample {
  session: string;
  project: string;
  title?: string;
  prompt: string;
  ago: number;
  worktree?: string;
  isTitleCustom?: boolean;
  parent?: string;
  givenTitle?: string;
  origin?: ConversationStart;
  isOpen?: boolean;
  isPasteOnly?: boolean;
  /** Ran with `claude -p` only, as a script or a task another account handed out. */
  isHeadless?: boolean;
  /** With the account's Codex: listed only while it has one. */
  provider?: 'codex';
  /** Copied from this one, which Codex keeps for as long as the copy is there. */
  forkedFrom?: string;
}

const sampleId = (account: number, index: number) =>
  `0192f7a0-0006-7000-8${String(account).padStart(3, '0')}-${String(index).padStart(12, '0')}`;

/** One of Work's sample conversations, by its number in the list below. */
export const workConversation = (index: number) => sampleId(1, index);
/** One of Personal's; 10 and 11 are with Codex. */
export const personalConversation = (index: number) => sampleId(2, index);

const APP = `${HOME}/Developer/app`;
const WEBSITE = `${HOME}/Developer/website`;
const LEGACY = `${HOME}/Developer/legacy-api`;
const CLIENT_APP = `${HOME}/Clients/acme/app`;
const PAPERS = `${HOME}/Research/papers`;
const DOTFILES = `${HOME}/Developer/dotfiles`;
const DESIGN = `${HOME}/Developer/design-system`;
const INFRA = `${HOME}/Developer/infra`;
const MOBILE = `${HOME}/Developer/mobile-app`;
const OWN = `${HOME}/Claude Manager/Work`;
const SCRATCH = '/home/claude/scratch';

function workSamples(): Sample[] {
  const w = (index: number) => sampleId(1, index);
  const personal: ConversationStart = { kind: 'account', instance: ids.personal };
  const research: ConversationStart = { kind: 'account', instance: ids.research };
  const computer: ConversationStart = { kind: 'computer' };
  return [
    {
      session: mockSessionId(1),
      project: APP,
      title: '修正登入後 token 過期被登出的問題',
      prompt: '登入後過一陣子就被登出，幫我查一下原因',
      ago: 0.4 * HOUR,
    },
    {
      session: w(1),
      project: APP,
      title: '寫 token 更新的單元測試',
      prompt: '替 refresh 寫測試',
      givenTitle: '寫 token 更新的單元測試',
      parent: mockSessionId(1),
      ago: 0.5 * HOUR,
    },
    {
      session: w(2),
      project: APP,
      title: '檢查其他呼叫 refresh 的地方',
      prompt: '找出所有呼叫 refresh 的地方',
      parent: mockSessionId(1),
      ago: 0.6 * HOUR,
    },
    {
      session: w(3),
      project: APP,
      title: '補 session.rs 的邊界情況',
      prompt: 'session.rs 也要處理過期',
      parent: w(2),
      ago: 0.7 * HOUR,
    },
    {
      session: mockSessionId(2),
      project: APP,
      title: '深色模式按鈕對比不足',
      prompt: '這個按鈕在深色模式看不清楚',
      origin: personal,
      ago: 3 * HOUR,
      isOpen: true,
    },
    {
      session: mockSessionId(3),
      project: APP,
      prompt: '付款流程太亂了，從頭整理',
      origin: computer,
      ago: 5 * HOUR,
    },
    {
      session: w(4),
      project: APP,
      title: '登入頁改用新的表單元件',
      prompt: '把登入頁換成新的表單元件',
      worktree: 'login-form',
      ago: 7 * HOUR,
    },
    {
      session: mockSessionId(4),
      project: APP,
      title: '整理 README 的安裝步驟',
      prompt: 'README 的安裝步驟過時了',
      ago: 1.1 * DAY,
    },
    {
      session: mockSessionId(5),
      project: APP,
      title: 'Refactor the settings store',
      prompt: 'settings store 太大了，拆開來',
      origin: research,
      ago: 1.2 * DAY,
    },
    {
      session: w(5),
      project: APP,
      title: '首頁載入速度',
      isTitleCustom: true,
      prompt: '首頁要 3 秒才出來',
      ago: 2 * DAY,
    },
    {
      session: w(6),
      project: APP,
      prompt: '',
      isPasteOnly: true,
      ago: 2.5 * DAY,
    },
    {
      session: mockSessionId(7),
      project: APP,
      title: '升級 Tauri 到新版',
      prompt: 'Tauri 要升級',
      ago: 9 * DAY,
    },
    {
      session: w(7),
      project: APP,
      title: '加上匯出 CSV 的功能',
      prompt: '報表要能匯出 CSV',
      worktree: 'export-csv',
      ago: 12 * DAY,
    },
    {
      session: mockSessionId(8),
      project: APP,
      title: '資料庫索引調整',
      prompt: '查詢很慢，看一下索引',
      ago: 40 * DAY,
    },
    {
      session: w(8),
      project: APP,
      title: '整理 CI 的快取設定',
      prompt: 'CI 每次都重新下載套件',
      ago: 52 * DAY,
    },
    {
      session: mockSessionId(9),
      project: APP,
      title: '去年的舊對話',
      prompt: '整理一下去年的待辦',
      ago: 400 * DAY,
    },
    {
      session: w(10),
      project: WEBSITE,
      title: '部落格文章列表分頁',
      prompt: '文章太多了，列表要分頁',
      ago: 1.5 * HOUR,
    },
    {
      session: w(11),
      project: WEBSITE,
      title: '修正 RSS 的日期格式',
      prompt: 'RSS 的日期格式不對',
      ago: 4 * DAY,
    },
    {
      session: w(12),
      project: WEBSITE,
      title: '換成新的字型',
      prompt: '標題字型換成 Inter',
      ago: 20 * DAY,
    },
    {
      session: w(20),
      project: CLIENT_APP,
      title: '客戶的 app：推播通知',
      prompt: '加上推播通知',
      ago: 6 * HOUR,
    },
    {
      session: w(21),
      project: CLIENT_APP,
      title: '推播的權限詢問時機',
      prompt: '什麼時候問推播權限比較好',
      ago: 8 * DAY,
    },
    {
      session: w(30),
      project: OWN,
      title: '查一下這台 Mac 為什麼變慢',
      prompt: '電腦最近很慢',
      ago: 26 * HOUR,
    },
    {
      session: w(31),
      project: OWN,
      title: '把照片依日期整理到資料夾',
      prompt: '幫我整理桌面上的照片',
      ago: 3 * DAY,
    },
    {
      session: w(40),
      project: LEGACY,
      title: '舊 API 的 v1 端點下線計畫',
      prompt: 'v1 端點要下線',
      ago: 2 * DAY,
    },
    {
      session: w(41),
      project: LEGACY,
      title: '修正分頁參數',
      prompt: 'page=0 會壞掉',
      ago: 15 * DAY,
    },
    {
      session: w(50),
      project: PAPERS,
      title: '整理論文的參考文獻',
      prompt: 'bibtex 有重複的條目',
      origin: research,
      ago: 5 * DAY,
    },
    {
      session: w(60),
      project: DOTFILES,
      title: 'zsh 啟動太慢',
      prompt: 'zsh 開新視窗要 2 秒',
      ago: 30 * DAY,
    },
    {
      session: w(70),
      project: DESIGN,
      title: '按鈕的焦點樣式',
      prompt: '鍵盤焦點看不出來',
      ago: 10 * DAY,
    },
    {
      session: w(71),
      project: DESIGN,
      title: '色彩 token 的命名',
      prompt: 'token 名稱太亂',
      ago: 11 * DAY,
    },
    {
      session: w(80),
      project: INFRA,
      title: 'Terraform 升級到 1.9',
      prompt: 'Terraform 要升級',
      ago: 45 * DAY,
    },
    {
      session: w(90),
      project: MOBILE,
      title: 'iOS 的深色模式圖示',
      prompt: '深色模式的 app 圖示',
      ago: 60 * DAY,
    },
    {
      session: w(96),
      project: APP,
      prompt: 'Call the tool mcp__team__delegate exactly once with exactly these arguments (JSON)',
      isHeadless: true,
      ago: 1.6 * HOUR,
    },
    {
      session: w(97),
      project: APP,
      title: '每晚的相依套件檢查',
      prompt: '檢查 package.json 有沒有過期的套件，列出來就好',
      isHeadless: true,
      ago: 2 * HOUR,
    },
    {
      session: w(95),
      project: SCRATCH,
      title: '在沙箱裡試 Rust 的 async',
      prompt: '寫個 tokio 的小例子',
      ago: 14 * DAY,
    },
  ];
}

function personalSamples(): Sample[] {
  const p = (index: number) => sampleId(2, index);
  return [
    {
      session: mockSessionId(2),
      project: APP,
      title: '深色模式按鈕對比不足',
      prompt: '這個按鈕在深色模式看不清楚',
      ago: 3 * HOUR,
      isOpen: true,
    },
    {
      session: mockSessionId(1),
      project: APP,
      title: '修正登入後 token 過期被登出的問題',
      prompt: '登入後過一陣子就被登出，幫我查一下原因',
      origin: { kind: 'account', instance: ids.work },
      ago: 0.4 * HOUR,
    },
    {
      session: p(1),
      project: `${HOME}/Documents/notes`,
      title: '整理這週的會議記錄',
      prompt: '把會議記錄整理成重點',
      ago: 2 * HOUR,
    },
    {
      session: p(2),
      project: `${HOME}/Documents/notes`,
      title: '旅行清單',
      prompt: '幫我列去京都要帶的東西',
      ago: 6 * DAY,
    },
    {
      session: p(10),
      project: APP,
      title: '登入逾時的錯誤訊息',
      isTitleCustom: true,
      prompt: '登入逾時的時候要說清楚原因',
      provider: 'codex',
      ago: 1 * HOUR,
    },
    {
      session: p(11),
      project: DOTFILES,
      title: 'fish 的補全設定',
      isTitleCustom: true,
      prompt: '幫我整理 fish 的補全',
      provider: 'codex',
      ago: 3 * DAY,
    },
  ];
}

function researchSamples(): Sample[] {
  const r = (index: number) => sampleId(4, index);
  return [
    {
      session: r(1),
      project: PAPERS,
      title: '整理論文的參考文獻',
      prompt: 'bibtex 有重複的條目',
      ago: 5 * DAY,
    },
    {
      session: r(2),
      project: PAPERS,
      title: '第三章的圖表重畫',
      prompt: '圖表的字太小',
      ago: 9 * DAY,
    },
    // Open in this computer's own Claude Code (the mock's `conversations.inUse`).
    {
      session: mockSessionId(3),
      project: PAPERS,
      title: '在這台 Mac 開著的對話',
      prompt: '付款流程太亂了，從頭整理',
      origin: { kind: 'computer' },
      ago: 10 * DAY,
    },
  ];
}

const SAMPLES: Record<string, () => Sample[]> = {
  [ids.work]: workSamples,
  [ids.personal]: personalSamples,
  [ids.research]: researchSamples,
};

/** Pinned in the sample: the label store keeps pins, so these start pinned once. */
export const SAMPLE_PINS: Readonly<Record<string, readonly string[]>> = {
  [ids.work]: [sampleId(1, 10), sampleId(1, 30)],
};

interface IndexState {
  conversations: Map<InstanceId, Sample[]>;
  order: Map<InstanceId, string[]>;
  links: Map<InstanceId, Map<string, { parent: string; title: string | null }>>;
  /** Deleted: what a tab still says of one does not bring it back. */
  deleted: Set<string>;
  /** When the sample was made: ages count from here, so the list does not drift. */
  start: number;
}

const STATES = new WeakMap<MockRuntime, IndexState>();

function stateOf(runtime: MockRuntime): IndexState {
  const known = STATES.get(runtime);
  if (known) return known;
  const state: IndexState = {
    conversations: new Map(),
    order: new Map(),
    links: new Map(),
    deleted: new Set(),
    start: runtime.now(),
  };
  const samples = runtime.options.sampleConversations === false ? {} : SAMPLES;
  for (const [instance, sampled] of Object.entries(samples)) {
    const list = sampled();
    state.conversations.set(instance, list);
    for (const sample of list) {
      rememberMockCopy(sample.session, [
        { k: 'user', text: sample.prompt || sample.title || '…', images: 0 },
        { k: 'text', text: '（模擬的回覆）' },
      ]);
    }
  }
  STATES.set(runtime, state);
  return state;
}

/** One spoken in just now is in the account's list, under the name it had there. */
export function noteSpoken(
  runtime: MockRuntime,
  instance: InstanceId,
  spoken: Omit<Sample, 'ago'>,
): void {
  const state = stateOf(runtime);
  if (state.deleted.has(spoken.session)) return;
  const list = state.conversations.get(instance) ?? [];
  const known = list.find(({ session }) => session === spoken.session);
  const others = list.filter((sample) => sample !== known);
  const ago = state.start - runtime.now();
  state.conversations.set(instance, [...others, { ...spoken, ...known, ago }]);
  runtime.emit({ event: 'conversations.indexChanged', data: { instance } });
}

/** Whether copies of the conversation are in the list, which need it to be kept. */
export function hasForks(runtime: MockRuntime, instance: InstanceId, session: string): boolean {
  const list = stateOf(runtime).conversations.get(instance) ?? [];
  return list.some(({ forkedFrom }) => forkedFrom === session);
}

/** Forgets a deleted conversation and every link to or from it. */
export function forgetIndexed(runtime: MockRuntime, instance: InstanceId, session: string): void {
  const state = stateOf(runtime);
  state.deleted.add(session);
  const list = state.conversations.get(instance);
  if (list) {
    state.conversations.set(
      instance,
      list.filter((sample) => sample.session !== session),
    );
  }
  const links = state.links.get(instance);
  if (links) {
    for (const [child, link] of [...links]) {
      if (child === session || link.parent === session) links.delete(child);
    }
  }
  runtime.emit({ event: 'conversations.indexChanged', data: { instance } });
}

function toIndexed(sample: Sample, now: number, start: number, open: boolean): IndexedConversation {
  const updated = start - sample.ago;
  const repository = sample.project;
  return {
    session: sample.session,
    project: repository,
    cwd: sample.worktree ? `${repository}/.claude/worktrees/${sample.worktree}` : repository,
    ...(sample.worktree ? { worktree: sample.worktree } : {}),
    ...(sample.title ? { title: sample.title } : {}),
    isTitleCustom: sample.isTitleCustom === true,
    ...(sample.prompt ? { prompt: sample.prompt } : {}),
    isPasteOnly: sample.isPasteOnly === true,
    createdAt: new Date(Math.min(updated, now) - 20 * MINUTE).toISOString(),
    updatedAt: new Date(Math.min(updated, now)).toISOString(),
    ...(sample.parent ? { parent: sample.parent } : {}),
    ...(sample.givenTitle ? { givenTitle: sample.givenTitle } : {}),
    ...(sample.origin ? { origin: sample.origin } : {}),
    isOpen: open && sample.isOpen === true,
    isHeadless: sample.isHeadless === true,
    ...saidProvider(sample.provider),
  };
}

/** The account's list, as the daemon answers it. */
export function indexOf(runtime: MockRuntime, instance: InstanceId): ConversationIndex {
  const state = stateOf(runtime);
  const entry = runtime.findInstance(instance);
  const id = entry.instance.id;
  const now = runtime.now();
  const isRunning = entry.status.state.kind === 'running';
  const samples =
    state.conversations.get(id) ?? (runtime.options.sampleConversations === false ? [] : null);
  // Client A keeps its conversations in its own Linux, which has not run yet.
  if (!samples) {
    return {
      instance: id,
      source: 'unknown',
      projects: [],
      conversations: [],
      isArranged: false,
      isPartial: false,
      readAt: new Date(now).toISOString(),
    };
  }
  const links = state.links.get(id) ?? new Map();
  const { hasClaude, hasCodex } = entry.instance;
  const conversations = samples
    .filter(({ provider }) => (provider ? hasCodex === true : hasClaude !== false))
    .map((sample) => {
      const link = links.get(sample.session);
      const linked: Sample = link
        ? { ...sample, parent: link.parent, ...(link.title ? { givenTitle: link.title } : {}) }
        : sample;
      return toIndexed(linked, now, state.start, isRunning);
    })
    .sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt));
  const byPath = new Map<string, IndexedProject>();
  for (const conversation of conversations) {
    const known = byPath.get(conversation.project);
    if (known) {
      known.conversations += 1;
      continue;
    }
    byPath.set(conversation.project, {
      path: conversation.project,
      isLinuxOnly: conversation.project.startsWith('/home/'),
      updatedAt: conversation.updatedAt,
      conversations: 1,
    });
  }
  const saved = state.order.get(id) ?? [];
  const recent = [...byPath.values()].filter((project) => !saved.includes(project.path));
  const placed = saved.flatMap((path) => byPath.get(path) ?? []);
  return {
    instance: id,
    source: 'live',
    projects: [...recent, ...placed],
    conversations,
    isArranged: saved.length > 0,
    isPartial: false,
    readAt: new Date(now).toISOString(),
  };
}

export function conversationIndexHandlers(runtime: MockRuntime): Handlers {
  return {
    'conversations.index': ({ instance }) => indexOf(runtime, instance),
    'conversations.arrangeProjects': ({ instance, projects }) => {
      const id = runtime.findInstance(instance).instance.id;
      if (projects.length > MAX_ARRANGED || new Set(projects).size !== projects.length) {
        runtime.fail('invalid_request', 'not an order of projects', { projects: 'invalid' });
      }
      stateOf(runtime).order.set(id, [...projects]);
      runtime.emit({ event: 'conversations.indexChanged', data: { instance: id } });
      return null;
    },
    'conversations.link': ({ instance, session, parent, title }) => {
      const id = runtime.findInstance(instance).instance.id;
      if (!SESSION_ID.test(session) || (parent && !SESSION_ID.test(parent))) {
        runtime.fail('invalid_request', 'not a conversation id', { session: 'invalid' });
      }
      const state = stateOf(runtime);
      const links = state.links.get(id) ?? new Map();
      state.links.set(id, links);
      const known = links.get(session);
      if (!parent) {
        if (!known) return null;
        links.delete(session);
      } else {
        if (known?.parent === parent && known.title === (title ?? null)) return null;
        links.set(session, { parent, title: title ?? null });
      }
      runtime.emit({ event: 'conversations.indexChanged', data: { instance: id } });
      return null;
    },
  };
}
