// Photos for either agent: added, pasted and sent the same way. Codex tells only its model of one it
// cannot read, so with it each is tried before it goes, and one that cannot go is named.
import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DaemonError } from '@/ipc/errors';
import type { ErrorCode, Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { leaveHandover } from './branch/handover';
import { ChatView } from './ChatView';
import { readDraft } from './draft/draftStore';
import { type AgentTab, closeAgentTabs, openAgentTab } from './viewer/agentTabKit';
import { noticeBody } from './viewer/fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const AGENTS = [
  { provider: 'claude', name: 'Claude' },
  { provider: 'codex', name: 'Codex' },
] as const satisfies readonly { provider: Provider; name: string }[];

const photo = (name = 'shot.png', bytes?: number) => {
  const file = new File([name], name, { type: 'image/png' });
  if (bytes) Object.defineProperty(file, 'size', { value: bytes });
  return file;
};
const TOO_LARGE = 8 * 1024 * 1024 + 1;
const notes = () => new File(['x'], 'notes.txt', { type: 'text/plain' });
const box = () => screen.getByRole('textbox');
const paste = (...files: File[]) => fireEvent.paste(box(), { clipboardData: { files } });
const previews = () => screen.queryAllByRole('img', { name: '相片預覽' });
const toasts = () => toastQueue.visibleToasts.map((toast) => toast.content.title);
/** What each says, without the button beside the words. */
const alerts = () =>
  screen.queryAllByRole('alert').map((alert) => alert.querySelector('span')?.textContent);
const sends = (tab: AgentTab) => tab.sent().filter((action) => action.kind === 'send');

/** The daemon takes every photo, but the `nth`, which it refuses with `code`. */
function takesPhotos(tab: AgentTab, nth = 0, code: ErrorCode = 'busy'): void {
  let count = 0;
  tab.fake.answer('chat.addImage', () => {
    count += 1;
    if (count === nth) throw new DaemonError({ code, message: '' });
    const id = `img-${count}`;
    return { id, image: { id, mediaType: 'image/png', bytes: 1 } };
  });
}

/** This window cannot draw the photos whose addresses `isBroken` picks. */
function draws(isBroken: (url: string) => boolean): void {
  HTMLImageElement.prototype.decode = function decode(this: HTMLImageElement) {
    const problem = new DOMException('', 'EncodingError');
    return isBroken(this.src) ? Promise.reject(problem) : Promise.resolve();
  };
}

let sessions = 0;

/**
 * The tab goes back to a message of another session: its photos, null for one that has gone, are
 * there once `arrive` is called.
 */
function goesBackTo(tab: AgentTab, text: string, photos: readonly (string | null)[]) {
  let arrive = () => {};
  const there = new Promise<void>((resolve) => {
    arrive = resolve;
  });
  tab.fake.answer('chat.ask', async (params) => {
    const { question } = params as { question: { type: string; index: number } };
    if (question.type !== 'read_image') return { replies: [] };
    await there;
    const name = photos[question.index];
    if (!name) return { replies: [{ type: 'history_failed' }] };
    const end = { type: 'history_image_end', chunks: 1, mediaType: 'image/png' };
    return { replies: [{ type: 'history_image_chunk', data: btoa(name) }, end] };
  });
  sessions += 1;
  const saved = { session: `before-${sessions}`, ref: 'turn-1', count: photos.length };
  leaveHandover(tab.id, { text, saved, waiting: [], files: [] });
  return () => act(async () => arrive());
}

async function view(tab: AgentTab, name: string) {
  const { user } = renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
  await screen.findByRole('region', { name: `${name} 對話` });
  return user;
}

let nextUrl = 0;

beforeEach(() => {
  toastQueue.clear();
  nextUrl = 0;
  URL.createObjectURL = vi.fn(() => `blob:photo-${++nextUrl}`);
  URL.revokeObjectURL = vi.fn();
});

afterEach(() => {
  Reflect.deleteProperty(HTMLImageElement.prototype, 'decode');
  closeAgentTabs();
});

describe.each(AGENTS)('photos for $name', ({ provider, name }) => {
  it('are among what the ＋ adds', async () => {
    const tab = await openAgentTab(provider);
    const user = await view(tab, name);
    await user.click(screen.getByRole('button', { name: '新增內容' }));
    const menu = within(await screen.findByRole('menu'));
    expect(menu.getAllByRole('menuitem')[0]).toHaveAccessibleName('新增檔案或相片');
  });

  it('go into the box when pasted, beside a file', async () => {
    const tab = await openAgentTab(provider);
    await view(tab, name);
    expect(paste(photo(), notes())).toBe(false);
    await waitFor(() => expect(readDraft(tab.id).files).toHaveLength(1));
    expect(previews()).toHaveLength(1);
    expect(toasts()).toEqual([]);
  });

  it('go with their message, which waits for them', async () => {
    const tab = await openAgentTab(provider);
    takesPhotos(tab);
    const user = await view(tab, name);
    await user.type(box(), 'what is this');
    // Sent at once, while the photos are still being read.
    paste(photo('a.png'), photo('b.png'));
    fireEvent.keyDown(box(), { key: 'Enter' });
    await waitFor(() =>
      expect(sends(tab)).toEqual([
        { kind: 'send', text: 'what is this', images: ['img-1', 'img-2'], when: 'queue' },
      ]),
    );
    expect(tab.fake.sent('chat.addImage')).toMatchObject([
      { data: btoa('a.png') },
      { data: btoa('b.png') },
    ]);
    await waitFor(() => expect(box()).toHaveValue(''));
    expect(previews()).toEqual([]);
    expect(alerts()).toEqual([]);
  });

  it('go with a message gone back to, though Enter comes before they do', async () => {
    const tab = await openAgentTab(provider);
    takesPhotos(tab);
    const arrive = goesBackTo(tab, 'what is this', ['a.png', 'b.png']);
    await view(tab, name);
    await waitFor(() => expect(box()).toHaveValue('what is this'));
    fireEvent.keyDown(box(), { key: 'Enter' });
    await act(async () => {});
    expect(sends(tab)).toEqual([]);
    await arrive();
    await waitFor(() =>
      expect(sends(tab)).toEqual([
        { kind: 'send', text: 'what is this', images: ['img-1', 'img-2'], when: 'queue' },
      ]),
    );
    expect(tab.fake.sent('chat.addImage')).toMatchObject([
      { data: btoa('a.png') },
      { data: btoa('b.png') },
    ]);
    await waitFor(() => expect(box()).toHaveValue(''));
    expect(previews()).toEqual([]);
  });

  it('come back with their message though another tab shows by then, but for one told as gone', async () => {
    const tab = await openAgentTab(provider);
    const arrive = goesBackTo(tab, 'compare', ['a.png', null]);
    await view(tab, name);
    await waitFor(() => expect(box()).toHaveValue('compare'));
    cleanup();
    await arrive();
    await waitFor(() => expect(toasts()).toEqual(['有 1 張相片沒能取回，請重新加入。']));
    await view(tab, name);
    expect(box()).toHaveValue('compare');
    expect(previews()).toHaveLength(1);
  });

  it('keep their message in the box, whole, when one of them does not go', async () => {
    const tab = await openAgentTab(provider);
    takesPhotos(tab, 2);
    const user = await view(tab, name);
    await user.type(box(), 'compare');
    paste(photo('a.png'), photo('b.png'), photo('c.png'));
    fireEvent.keyDown(box(), { key: 'Enter' });
    await waitFor(() =>
      expect(alerts()).toEqual([
        provider === 'claude'
          ? '相片沒有送出，請再試一次。'
          : '這則訊息沒有送出：第 2 張相片（共 3 張）沒能存進這個帳號的沙箱。請再傳一次。',
      ]),
    );
    expect(sends(tab)).toEqual([]);
    expect(box()).toHaveValue('compare');
    expect(previews()).toHaveLength(3);
  });

  it('are refused past 8 MB as they come in, with the others taken', async () => {
    const tab = await openAgentTab(provider);
    await view(tab, name);
    paste(photo('large.png', TOO_LARGE), photo('small.png'));
    await waitFor(() => expect(previews()).toHaveLength(1));
    expect(toasts()).toEqual([
      provider === 'claude' ? '相片超過 8 MB' : '「large.png」超過 8 MB，沒有加入',
    ]);
  });
});

describe('a photo that Codex could not read', () => {
  const sendWith = async (tab: AgentTab, ...files: File[]) => {
    const user = await view(tab, 'Codex');
    await user.type(box(), 'look');
    paste(...files);
    await waitFor(() => expect(previews()).toHaveLength(files.length));
    fireEvent.keyDown(box(), { key: 'Enter' });
  };

  it('is found before anything goes, and named', async () => {
    draws((url) => url === 'blob:photo-2');
    const tab = await openAgentTab('codex');
    takesPhotos(tab);
    await sendWith(tab, photo('a.png'), photo('b.png'));
    await waitFor(() =>
      expect(alerts()).toEqual([
        '這則訊息沒有送出：Codex 讀不了第 2 張相片（共 2 張）。請換成 PNG、JPEG、GIF 或 WebP 格式的再傳。',
      ]),
    );
    expect(sends(tab)).toEqual([]);
    expect(tab.fake.sent('chat.addImage')).toEqual([]);
    expect(box()).toHaveValue('look');
    expect(previews()).toHaveLength(2);
  });

  it('needs no number where it is the only one', async () => {
    const tab = await openAgentTab('codex');
    takesPhotos(tab, 1, 'invalid_request');
    await sendWith(tab, photo());
    await waitFor(() =>
      expect(alerts()).toEqual([
        '這則訊息沒有送出：Codex 讀不了這張相片。請換成 PNG、JPEG、GIF 或 WebP 格式的再傳。',
      ]),
    );
  });

  it('is not looked into for Claude, which says so itself', async () => {
    draws(() => true);
    const tab = await openAgentTab('claude');
    takesPhotos(tab);
    const user = await view(tab, 'Claude');
    await user.type(box(), 'look');
    paste(photo());
    fireEvent.keyDown(box(), { key: 'Enter' });
    await waitFor(() => expect(sends(tab)).toHaveLength(1));
    expect(alerts()).toEqual([]);
  });
});

describe('what the daemon says of a photo that did not reach Codex', () => {
  const OF_TWO = { image: '2', images: '2' };

  it.each([
    [
      'format',
      '這則訊息沒有送出：Codex 讀不了第 2 張相片（共 2 張）。請換成 PNG、JPEG、GIF 或 WebP 格式的再傳。',
    ],
    ['size', '這則訊息沒有送出：第 2 張相片（共 2 張）超過 8 MB。請換一張小一點的再傳。'],
    ['storage', '這則訊息沒有送出：第 2 張相片（共 2 張）沒能存進這個帳號的沙箱。請再傳一次。'],
    [
      'gone',
      '這則訊息沒有送出：第 2 張相片（共 2 張）已經不在這台電腦上了。請重新加入，再傳一次。',
    ],
    ['one from later', '相片沒有送出，請再試一次。'],
  ])('is said for %s', async (reason, words) => {
    const tab = await openAgentTab('codex');
    await view(tab, 'Codex');
    tab.says((log) => log.add('told', noticeBody('image_failed', { ...OF_TWO, reason })));
    await waitFor(() => expect(alerts()).toEqual([words]));
  });

  it('is said plainly where an older one does not say why', async () => {
    const tab = await openAgentTab('codex');
    await view(tab, 'Codex');
    tab.says((log) => log.add('told', noticeBody('image_failed')));
    await waitFor(() => expect(alerts()).toEqual(['相片沒有送出，請再試一次。']));
  });
});
