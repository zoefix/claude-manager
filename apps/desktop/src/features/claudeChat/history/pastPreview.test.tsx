// A past conversation with Codex, looked at from the recent list of a new tab: the daemon says what
// it holds of it, once. Nothing is started for it or followed, and the tab's own stays apart.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatItemsPage, ChatSnapshot, ChatStatus, ItemBody } from '@/gen/proto';
import type { ErrorCode } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from '../ChatView';
import { type AgentTab, closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { dropLink } from '../viewer/daemonLink';
import { daemonChatOf } from '../viewer/daemonStore';
import { settle } from '../viewer/daemonTestKit';
import { chatRef, DaemonLog, iso, NEXT_SESSION, START_MS } from '../viewer/fixtures/daemonLog';
import { noticeBody, toolBody } from '../viewer/fixtures/messages';
import { previewSession } from './historyActions';
import type { SessionSummary } from './historyProtocol';
import { useHistoryStore } from './historyStore';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const WORDS = 'Look at the login';
const REPLY = 'It times out too soon.';
const PAST: SessionSummary = {
  id: NEXT_SESSION,
  title: 'A past talk',
  prompt: WORDS,
  updatedAt: START_MS,
};
const OTHER = '55555555-2222-4333-8444-555555555555';
const OVER: ChatStatus = {
  state: 'finished',
  isLive: false,
  turnTokens: 0,
  cannotSend: 'notRunning',
};
const KEPT = { until: iso(START_MS) };
const LOST = 'Codex 那邊已經沒有這段對話的紀錄';
const BACK = { name: '返回' };
const GO_ON = { name: '繼續這段對話' };
const PNG = { mediaType: 'image/png', data: btoa('png') };

type Said = (log: DaemonLog) => void;

const asks = (text: string, ...pictures: string[]): ItemBody => ({
  kind: 'user',
  text,
  images: pictures.map((id) => ({ id, mediaType: 'image/png', bytes: 0 })),
  fromQueue: false,
  ref: `before ${text}`,
});

const TALK: Said = (log) => {
  log.add('u1', asks(WORDS));
  log.add('a1', { kind: 'assistant', text: REPLY, isStreaming: false });
};
const ASIDE: Said = (log) => {
  log.add('n1', noticeBody('codex_compacted'));
};

const pageOf = (said: Said, earlier: string): ChatItemsPage => {
  const log = new DaemonLog(chatRef(NEXT_SESSION), 'record', 1);
  said(log);
  return { items: [...log.allItems()], earlier };
};

/** The past one, picked in a new tab with Codex; `own` is what was said in that tab before. */
async function look(said: Said = TALK, own?: Said) {
  const tab = await openAgentTab('codex');
  const { user } = renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
  await screen.findByRole('textbox');
  if (own) tab.says(own);
  const log = new DaemonLog(chatRef(NEXT_SESSION), 'record', 1);
  log.status = OVER;
  said(log);
  act(() => previewSession(tab.id, PAST));
  return {
    tab,
    user,
    log,
    preview: () => useHistoryStore.getState().tabs[tab.id]?.preview,
    /** The daemon opens it: as `log` has it, with what `more` adds. */
    opens: (more: Partial<ChatSnapshot> = {}) =>
      act(async () => {
        tab.fake.watch.push('opened', { ...log.opened(), provider: 'codex', ...more });
        await settle(40);
      }),
    refuses: (code: ErrorCode) =>
      act(async () => {
        tab.fake.watch.end({ code, message: '' });
        await settle(40);
      }),
  };
}

/** The calls that name the past one, its watch aside. */
const askedOf = ({ fake }: AgentTab) =>
  fake.calls.filter(({ params }) => JSON.stringify(params ?? null).includes(NEXT_SESSION));

const words = () => within(screen.getByRole('log'));
const bar = () => within(screen.getByRole('region', { name: 'A past talk' }));
const pictures = () => [...screen.getByRole('log').querySelectorAll('img')].map(({ src }) => src);

afterEach(closeAgentTabs);

describe('a past conversation with Codex, looked at in a new tab', () => {
  it('is what the daemon holds of it, with nothing started, asked or followed', async () => {
    const { tab, opens } = await look();
    const [own, past] = tab.fake.watches;
    expect(past?.params).toEqual({ chat: chatRef(NEXT_SESSION), place: 'preview' });
    expect(screen.getByRole('status', { name: '正在讀取對話' })).toBeInTheDocument();
    expect(bar().getByRole('button', GO_ON)).toBeDisabled();

    await opens();
    expect(words().getByText(WORDS)).toBeInTheDocument();
    expect(words().getByText(REPLY)).toBeInTheDocument();
    expect(bar().getByRole('button', GO_ON)).toBeEnabled();
    expect(bar().queryByRole('status')).toBeNull();
    expect([own?.isClosed, past?.isClosed]).toEqual([false, true]);
    expect(tab.fake.watches).toHaveLength(2);
    expect(askedOf(tab)).toEqual([]);
  });

  it('offers only to copy what was said in it', async () => {
    const { opens } = await look();
    await opens();
    const buttons = words().getAllByRole('button');
    const names = buttons.map((button) => button.getAttribute('aria-label') ?? button.textContent);
    expect([...new Set(names)]).toEqual(['複製']);
  });

  it('shows nothing of it as going on, where it runs in another tab', async () => {
    const { log, preview, opens } = await look();
    log.status = { state: 'replying', isLive: true, turnTokens: 0, turnStartedAt: iso(START_MS) };
    log.add('n1', noticeBody('turn_stopped', { tasks: '2' }));
    log.add('t1', toolBody('t1', 'Bash', 'command', { command: 'npm test' }));
    await opens();
    expect(preview()?.items.slice(-2)).toMatchObject([
      { kind: 'notice', code: 'turn_stopped', detail: '' },
      { kind: 'tool', tool: 'Bash', state: 'stopped' },
    ]);
  });

  it('goes back to what was said, where it was only just taken up again', async () => {
    const { tab, opens } = await look(ASIDE);
    const pages: Record<string, ChatItemsPage> = {
      hn: pageOf(ASIDE, 'h2'),
      h2: pageOf(TALK, 'h3'),
    };
    tab.fake.answer('chat.items', (params) => pages[(params as { cursor: string }).cursor]);
    await opens({ earlier: 'hn' });
    expect(await words().findByText(WORDS)).toBeInTheDocument();
    const chat = chatRef(NEXT_SESSION);
    expect(tab.fake.sent('chat.items')).toEqual([
      { chat, cursor: 'hn' },
      { chat, cursor: 'h2' },
    ]);
  });

  it.each<[string, () => ChatItemsPage]>([
    ['a page does not come', () => Promise.reject(new Error('away')) as never],
    ['no page of many has a word in it', () => pageOf(ASIDE, crypto.randomUUID())],
  ])('cannot be read where %s, and asks no further by itself', async (_, answer) => {
    const { tab, preview, opens } = await look(ASIDE);
    tab.fake.answer('chat.items', answer);
    await opens({ earlier: 'hn' });
    await waitFor(() => expect(preview()?.state).toBe('failed'));
    expect(screen.getByText('讀不到這段對話的內容。')).toBeInTheDocument();
    const asked = tab.fake.sent('chat.items').length;
    expect(asked).toBeLessThan(5);
    await act(() => settle(40));
    expect(tab.fake.sent('chat.items')).toHaveLength(asked);
  });

  it.each<[string, Partial<ChatSnapshot>]>([
    ['more was said before', { earlier: 'h1' }],
    ['what was kept on this computer begins later', { kept: { ...KEPT, isCut: true } }],
  ])('is called the latest part of it where %s', async (_, more) => {
    const { tab, opens } = await look();
    await opens(more);
    expect(screen.getByText('這段對話很長，這裡只顯示最近的部分。')).toBeInTheDocument();
    expect(tab.fake.sent('chat.items')).toEqual([]);
  });

  it('says up to when it goes, where it is what this computer kept', async () => {
    const { opens } = await look();
    await opens({ kept: KEPT });
    expect(screen.queryByText(/只顯示最近的部分/)).toBeNull();
    const note = bar().getByRole('status');
    expect(note).toHaveTextContent(/^看到的是留在這台電腦上的內容，到 .+ 為止$/);
    expect(bar().getByRole('button', GO_ON)).toBeEnabled();
  });

  it('can still be read where Codex has it no more, but not gone on with', async () => {
    const { log, opens } = await look();
    log.status = { ...OVER, cannotResume: 'missing' };
    await opens({ kept: KEPT });
    expect(words().getByText(WORDS)).toBeInTheDocument();
    expect(bar().getByRole('status')).toHaveTextContent(LOST);
    expect(bar().queryByRole('button', GO_ON)).toBeNull();
  });

  it('says so where nothing was kept of one that Codex has no more', async () => {
    const { refuses } = await look();
    await refuses('codex_conversation_missing');
    expect(screen.getByText('這台電腦上沒有留下這段對話的內容。')).toBeInTheDocument();
    expect(bar().getByRole('status')).toHaveTextContent(LOST);
    expect(screen.queryByRole('button', { name: '再試一次' })).toBeNull();
    expect(bar().queryByRole('button', GO_ON)).toBeNull();
  });

  it('is asked for again when it did not come', async () => {
    const { tab, user, opens, refuses } = await look();
    await refuses('internal');
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(tab.fake.watches).toHaveLength(3);
    await opens();
    expect(words().getByText(WORDS)).toBeInTheDocument();
  });

  it('is waited for no more once the person goes back, or picks another', async () => {
    const { tab, user, preview, opens } = await look();
    const first = tab.fake.watch;
    await act(async () => previewSession(tab.id, { ...PAST, id: OTHER }));
    const second = tab.fake.watch;
    expect(second.params).toMatchObject({ chat: chatRef(OTHER) });
    expect([first.isClosed, second.isClosed]).toEqual([true, false]);
    await user.click(bar().getByRole('button', BACK));
    expect(second.isClosed).toBe(true);
    await opens();
    expect(preview()).toBeNull();
  });

  it('cannot be read through a tab that has let go of its conversation', async () => {
    const tab = await openAgentTab('codex');
    dropLink(tab.id);
    previewSession(tab.id, PAST);
    expect(useHistoryStore.getState().tabs[tab.id]?.preview?.state).toBe('failed');
    expect(tab.fake.watches).toHaveLength(1);
  });

  it('shows a subagent as any other call: what it did is read in its own tab alone', async () => {
    const told = { description: 'Find what renews the token', prompt: 'Only look around.' };
    const { tab, user, log, opens } = await look();
    log.add('c1', { ...toolBody('c1', 'Agent', 'agent', told), state: 'done' });
    await opens();
    const line = words().getByRole('button', { name: /Find what renews the token/ });
    expect(line).not.toHaveAccessibleName(/^子代理：/);
    await user.click(line);
    expect(words().getByText(/Only look around/)).toBeInTheDocument();
    expect(askedOf(tab)).toEqual([]);
  });
});

describe('the pictures of one', () => {
  const PICTURE: Said = (log) => {
    log.add('p1', asks('see this', 'i-1'));
  };

  beforeEach(() => {
    let next = 0;
    URL.createObjectURL = vi.fn(() => `blob:${next++}`);
    URL.revokeObjectURL = vi.fn();
  });

  it('are read by its name, apart from the tab’s own of the same id, and go with it', async () => {
    const { tab, user, opens } = await look(PICTURE, PICTURE);
    tab.fake.answer('chat.image', () => PNG);
    await opens();
    await waitFor(() => expect(pictures()).toEqual(['blob:0']));
    const image = { image: 'i-1', offset: 0 };
    expect(tab.fake.sent('chat.image').at(-1)).toEqual({ chat: chatRef(NEXT_SESSION), ...image });
    expect(daemonChatOf(tab.id)?.view.sentImages).toEqual({});

    await user.click(bar().getByRole('button', BACK));
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:0');
    await waitFor(() => expect(pictures()).toEqual(['blob:1']));
    expect(tab.fake.sent('chat.image').at(-1)).toEqual({ chat: chatRef(), ...image });
  });

  it('are let go at once where they come after the person went back', async () => {
    const { tab, user, preview, opens } = await look(PICTURE);
    let come = (_image: unknown) => {};
    const image = new Promise((resolve) => {
      come = resolve;
    });
    tab.fake.answer('chat.image', () => image);
    await opens();
    await waitFor(() => expect(tab.fake.sent('chat.image')).toHaveLength(1));
    await user.click(bar().getByRole('button', BACK));
    await act(async () => {
      come(PNG);
      await settle(40);
    });
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:0');
    expect(preview()).toBeNull();
  });
});
