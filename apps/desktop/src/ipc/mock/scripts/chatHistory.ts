// Past sessions for the browser mock: the answers `guest/claude-gui/history.py` gives in Linux, as
// the daemon passes them on.
import { readWorktreeSession } from './chatWorktreeHistory';

const IMAGE_MESSAGE = '00000000-0000-4000-8000-00000000abcd';
const IMAGE_FOLLOW_UP = '00000000-0000-4000-8000-00000000abce';
const HOUR = 3600_000;
const DAY = 24 * HOUR;

interface MockSession {
  id: string;
  title: string;
  prompt: string;
  /** How long ago it last changed. */
  ago: number;
  items: () => unknown[];
  /** It only ever ran with `claude -p`, as a script or a task another account handed out. */
  isHeadless?: boolean;
}

export function mockSessionId(index: number): string {
  return `00000000-0000-4000-8000-${String(index).padStart(12, '0')}`;
}

const LOGIN_FIX = () => [
  { k: 'user', text: '登入後過一陣子就被登出，幫我查一下原因', images: 0 },
  { k: 'thinking', text: '先看 auth.rs 怎麼處理 token 更新。' },
  { k: 'text', text: '我先看看 token 更新的流程。' },
  {
    k: 'tool',
    id: 'h-read',
    name: 'Read',
    input: { file_path: '/Users/me/project/src/auth.rs' },
    isError: false,
    output: 'fn refresh(token: Token) -> Result<Token> { … }',
  },
  {
    k: 'tool',
    id: 'h-grep',
    name: 'Grep',
    input: { pattern: 'is_expired' },
    isError: false,
    output: '3 matches',
  },
  {
    k: 'tool',
    id: 'h-agent',
    name: 'Agent',
    input: { description: '找出所有呼叫 refresh 的地方', subagent_type: 'Explore' },
    isError: false,
    output: '共 3 處：`auth.rs`、`session.rs`、`client.rs`。',
    agentRun: { model: 'claude-haiku-5-5', effort: 'medium' },
  },
  {
    k: 'text',
    text: '找到了：**token 到期前沒有更新**，到期後第一個請求才發現，所以被登出。\n\n修正方式：\n\n```rust\nif token.expires_in() < 60 {\n    token = refresh(token).await?;\n}\n```',
  },
  { k: 'user', text: '好，直接修，順便補測試', images: 0 },
  {
    k: 'tool',
    id: 'h-edit',
    name: 'Edit',
    input: {
      file_path: '/Users/me/project/src/auth.rs',
      old_string: 'if token.is_expired() {',
      new_string: 'if token.expires_in() < 60 {',
    },
    isError: false,
    output: 'Updated',
  },
  {
    k: 'tool',
    id: 'h-test',
    name: 'Bash',
    input: { command: 'cargo test --package auth', description: '執行 auth 測試' },
    isError: false,
    output: 'test result: ok. 42 passed; 0 failed',
  },
  { k: 'text', text: '改好了，42 個測試全部通過。到期前 60 秒就會先更新，不會再被登出。' },
];

/** Of every picture `readMockImage` answers with. */
const SIZE = [1600, 1000];

const SCREENSHOT = () => [
  {
    k: 'user',
    text: '這個按鈕在深色模式看不清楚',
    images: 2,
    ref: IMAGE_MESSAGE,
    sizes: [SIZE, SIZE],
  },
  { k: 'text', text: '對比確實不夠。我把按鈕文字改用 `--color-text`，兩種模式都看得清楚。' },
  {
    k: 'user',
    text: '改好之後是這樣，可以嗎？',
    images: 1,
    ref: IMAGE_FOLLOW_UP,
    sizes: [SIZE],
  },
  {
    k: 'text',
    text: [
      '可以，按鈕文字和底色的對比現在足夠了。改動在 `src/ui/Button.module.css:18`，說明寫在 docs/ui/buttons.md，',
      '規範見 [Glass 指南](docs/ux/visual-style.md)。開 http://localhost:5173/buttons 就能預覽。',
      '',
      '舊的筆記在 `~/notes.md`，已經刪掉的 docs/missing.md 不用再看。',
    ].join('\n'),
  },
  { k: 'stopped' },
];

const LONG = () =>
  Array.from({ length: 420 }, (_, index) =>
    index % 2 === 0
      ? { k: 'user', text: `第 ${index / 2 + 1} 個問題：這一段要怎麼改？`, images: 0 }
      : { k: 'text', text: `第 ${(index + 1) / 2} 個回答：這樣改就可以了，一併看過相關的測試。` },
  );

const SESSIONS: readonly MockSession[] = [
  {
    id: mockSessionId(1),
    title: '修正登入後 token 過期被登出的問題',
    prompt: '登入後過一陣子就被登出，幫我查一下原因',
    ago: 0.4 * HOUR,
    items: LOGIN_FIX,
  },
  {
    id: mockSessionId(2),
    title: '深色模式按鈕對比不足',
    prompt: '這個按鈕在深色模式看不清楚',
    ago: 3 * HOUR,
    items: SCREENSHOT,
  },
  {
    id: mockSessionId(3),
    title:
      '很長的對話：把整個付款流程從頭到尾重新整理一次，並補上每一個回呼的簽章驗證與重複入帳防護',
    prompt: '付款流程太亂了，從頭整理',
    ago: 5 * HOUR,
    items: LONG,
  },
  {
    id: mockSessionId(4),
    title: '整理 README 的安裝步驟',
    prompt: 'README 的安裝步驟過時了',
    ago: 1.1 * DAY,
    items: LOGIN_FIX,
  },
  {
    id: mockSessionId(5),
    title: 'Refactor the settings store',
    prompt: 'settings store 太大了，拆開來',
    ago: 1.2 * DAY,
    items: LOGIN_FIX,
  },
  {
    id: mockSessionId(6),
    title: '讀不到內容的對話（模擬錯誤）',
    prompt: '這段讀取時會失敗',
    ago: 3 * DAY,
    items: () => {
      throw new Error('unreadable');
    },
  },
  {
    id: mockSessionId(7),
    title: '升級 Tauri 到新版',
    prompt: 'Tauri 要升級',
    ago: 9 * DAY,
    items: SCREENSHOT,
  },
  {
    id: mockSessionId(8),
    title: '資料庫索引調整',
    prompt: '查詢很慢，看一下索引',
    ago: 40 * DAY,
    items: LOGIN_FIX,
  },
  {
    id: mockSessionId(10),
    title: 'Call the tool mcp__team__delegate exactly once with exactly these arguments',
    prompt: 'Call the tool mcp__team__delegate exactly once with exactly these arguments (JSON)',
    ago: 0.2 * HOUR,
    items: SCREENSHOT,
    isHeadless: true,
  },
  {
    id: mockSessionId(9),
    title: '去年的舊對話',
    prompt: '整理一下去年的待辦',
    ago: 400 * DAY,
    items: SCREENSHOT,
  },
];

export function listMockSessions(now: number) {
  return SESSIONS.map(({ id, title, prompt, ago, isHeadless }) => ({
    id,
    title,
    prompt,
    updatedAt: now - ago,
    ...(isHeadless ? { isHeadless } : {}),
  }));
}

/** The title Claude Code made up for a sample session; the live one has none yet. */
export function readMockTitle(id: string): string | null {
  return SESSIONS.find((session) => session.id === id)?.title ?? null;
}

const copies = new Map<string, unknown[]>();

/** A session the mock made from part of the live one: what it held up to the prompt gone back to. */
export function rememberMockCopy(id: string, items: unknown[]): void {
  copies.set(id, items);
}

/** The session's items, or null when it can't be read. */
export function readMockSession(id: string): unknown[] | null {
  try {
    return (
      copies.get(id) ??
      readWorktreeSession(id) ??
      SESSIONS.find((session) => session.id === id)?.items() ??
      null
    );
  } catch {
    return null;
  }
}

/** A picture big enough to zoom and pan: 1600×1000, a plain SVG turned into a PNG by the page. */
export async function readMockImage(index: number): Promise<string | null> {
  const canvas = document.createElement('canvas');
  canvas.width = 1600;
  canvas.height = 1000;
  const context = canvas.getContext('2d');
  if (!context) return null;
  const gradient = context.createLinearGradient(0, 0, 1600, 1000);
  gradient.addColorStop(0, index === 0 ? '#2a78d6' : '#d97757');
  gradient.addColorStop(1, index === 0 ? '#1baf7a' : '#6250d6');
  context.fillStyle = gradient;
  context.fillRect(0, 0, 1600, 1000);
  context.fillStyle = 'rgba(255,255,255,0.9)';
  context.font = '64px sans-serif';
  context.fillText(`Mock image ${index + 1}`, 80, 140);
  const url = canvas.toDataURL('image/png');
  return url.slice(url.indexOf(',') + 1);
}
