import { act, fireEvent, renderHook, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useOpenedTab } from '@/features/workspace/currentFolder';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { showChat, TEST_SESSION } from '../chatTestKit';
import { RequestCard } from '../PermissionCard';
import { namedIds, ReportRow } from './ReportRow';
import { SessionRecord } from './SessionRecord';
import { skipAsked, startAsked } from './subSessionActions';
import { REPORT_HEAD } from './subSessionModel';
import { keepLink, nameSubSession, useSubSessionStore } from './subSessionStore';

vi.mock('./subSessionActions', async (original) => ({
  ...(await original<typeof import('./subSessionActions')>()),
  startAsked: vi.fn(),
  skipAsked: vi.fn(),
}));

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

const INPUT = {
  title: 'Fix login',
  prompt: 'Fix the token refresh in src/auth.rs.\nThen run the tests.',
  worktree: true,
  folder: null,
  isAsked: false,
};

function item(overrides: Partial<RequestItem> = {}): RequestItem {
  return {
    kind: 'request',
    id: 'request-4',
    request: 'session',
    tool: 'mcp__cm__start_session',
    input: INPUT,
    canRemember: false,
    state: 'pending',
    summary: '',
    suggestions: [],
    ...overrides,
  };
}

let parent = '';

beforeEach(() => {
  parent = useTerminalStore.getState().openTab(1, 'claude', '/Users/me/app', { chat: true });
  vi.mocked(startAsked).mockClear();
  vi.mocked(skipAsked).mockClear();
});

afterEach(() => {
  useTerminalStore.getState().closeAll();
  useSubSessionStore.setState({ links: {}, titles: {}, adopting: {} });
});

describe('the start card', () => {
  it('shows what would start, where, and its task, and starts it with the primary keys', async () => {
    const { user } = renderWithProviders(
      <RequestCard tabId={parent} item={item()} position={1} total={1} onLink={vi.fn()} />,
    );
    expect(await screen.findByRole('region', { name: '開始子對話？' })).toBeInTheDocument();
    expect(screen.getByText('Fix login')).toBeInTheDocument();
    expect(screen.getByText('~/app')).toBeInTheDocument();
    expect(screen.getByText('在新的 worktree 中')).toBeInTheDocument();
    expect(screen.getByRole('group', { name: '任務' })).toHaveTextContent('Then run the tests.');
    fireEvent.keyDown(window, { key: 'Enter', metaKey: true, ctrlKey: true });
    expect(startAsked).toHaveBeenCalledWith(parent, 'request-4');
    await user.click(screen.getByRole('button', { name: '略過' }));
    expect(skipAsked).toHaveBeenCalledWith(parent, 'request-4');
  });
});

describe('the start card of a sub-session with another agent', () => {
  const draw = (own: 'claude' | 'codex', provider?: 'claude' | 'codex') => {
    const tab = useTerminalStore.getState().openTab(1, 'claude', '/Users/me/app', {
      chat: true,
      ...(own === 'codex' && { provider: own }),
    });
    const input = { ...INPUT, ...(provider && { provider }) };
    return renderWithProviders(
      <RequestCard tabId={tab} item={item({ input })} position={1} total={1} onLink={vi.fn()} />,
    );
  };

  it.each([
    ['claude', 'codex', 'Claude 想把這件事交給一段新的對話。', '交給 Codex'],
    ['codex', 'claude', 'Codex 想把這件事交給一段新的對話。', '交給 Claude'],
  ] as const)('says who asks, and whom it goes to: %s to %s', async (own, other, lead, words) => {
    const { unmount } = draw(own, other);
    const card = await screen.findByRole('region', { name: '開始子對話？' });
    expect(card).toHaveTextContent(lead);
    expect(within(card).getByText(words)).toBeInTheDocument();
    unmount();
    // One with its own agent names nobody else.
    for (const same of [undefined, own]) {
      const view = draw(own, same);
      const plain = await screen.findByRole('region', { name: '開始子對話？' });
      expect(plain).toHaveTextContent(lead);
      expect(within(plain).queryByText(/^交給/)).toBeNull();
      view.unmount();
    }
  });
});

describe('what a start leaves in the conversation', () => {
  it('names the sub-session and opens it, unfolding the list down to it', async () => {
    const child = useTerminalStore.getState().openTab(1, 'claude', '/Users/me/app', {
      chat: true,
      parent,
      isBackground: true,
    });
    const session = useTerminalStore.getState().tabs[child]?.newSession;
    const { user } = renderWithProviders(
      <SessionRecord
        tabId={parent}
        item={item({ state: 'allowed', input: { ...INPUT, session } })}
      />,
    );
    expect(await screen.findByText('Fix login')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '開啟子對話 Fix login' }));
    expect(useTerminalStore.getState().active[1]).toBe(child);
    expect(renderHook(() => useOpenedTab(1)).result.current).toBe(child);
  });

  it('says why one could not start, and that one was skipped', async () => {
    const { unmount } = renderWithProviders(
      <SessionRecord
        tabId={parent}
        item={item({ state: 'denied', input: { ...INPUT, refusal: 'folder' } })}
      />,
    );
    expect(await screen.findByText(/無法開始子對話/)).toHaveTextContent(
      '這個資料夾沒有分享給這個帳號',
    );
    unmount();
    renderWithProviders(<SessionRecord tabId={parent} item={item({ state: 'denied' })} />);
    expect(await screen.findByText(/已略過子對話/)).toBeInTheDocument();
  });

  it('says when the account was already at the limit the person set', async () => {
    renderWithProviders(
      <SessionRecord
        tabId={parent}
        item={item({ state: 'denied', input: { ...INPUT, refusal: 'busy' } })}
      />,
    );
    expect(await screen.findByText(/無法開始子對話/)).toHaveTextContent(
      '這個帳號同時進行的任務已達你設定的上限',
    );
  });
});

describe('a report in the parent', () => {
  const store = () => useTerminalStore.getState();
  /** The session a sub-session was started under, and the one a `/clear` moves it to. */
  const SESSION = '7c9e6679-7425-40de-944b-e07fc1f90ae7';
  const CLEARED = '7c9e6679-7425-40de-944b-e07fc1f90ae8';

  /** A sub-session of `under` started by the daemon, its tab opened on the session it runs. */
  function openOn(session: string, under: string | null = parent, slot = 1): string {
    return store().openTab(slot, 'claude', '/Users/me/app', {
      chat: true,
      resume: session,
      isBackground: true,
      ...(under ? { parent: under } : {}),
    });
  }

  /** As the daemon words it: by the session a sub-session was started under, never by a tab. */
  const reportOf = (title: string, session: string) =>
    `${REPORT_HEAD}\n\n"${title}" (id ${session}) finished a turn. Its last reply:\n> Done.`;

  const draw = (text: string) =>
    renderWithProviders(<ReportRow tabId={parent} itemId="user-9" text={text} onLink={vi.fn()} />);

  const links = () => screen.queryAllByRole('button', { name: /開啟/ });

  it('reads as a report, not as the person’s words, with a way to each sub-session', async () => {
    const child = openOn(SESSION);
    nameSubSession(child, 'Fix login');
    const { user } = draw(reportOf('Fix login', SESSION));
    expect(await screen.findByText('子對話回報')).toBeInTheDocument();
    expect(screen.getByText(/Its last reply/)).toBeInTheDocument();
    expect(store().active[1]).toBe(parent);
    await user.click(screen.getByRole('button', { name: '開啟 Fix login' }));
    expect(store().active[1]).toBe(child);
  });

  it('opens only this conversation’s own sub-sessions, never one a quoted reply names', async () => {
    const id = (last: number) => `7c9e6679-7425-40de-944b-00000000000${last}`;
    openOn(id(1));
    openOn(id(2));
    openOn(id(3), null);
    openOn(id(4), null, 2);
    const text = [
      REPORT_HEAD,
      `"Fix login" (id ${id(1)}) finished a turn. Its last reply:`,
      `> Also see (id ${id(2)}).`,
      `"Docs" (id ${id(3)}) finished a turn.`,
      `"Keys" (id ${id(4)}) finished a turn.`,
    ].join('\n\n');
    draw(text);
    expect(await screen.findByText('子對話回報')).toBeInTheDocument();
    expect(links()).toHaveLength(1);
    expect(namedIds(text.slice(REPORT_HEAD.length))).toEqual([id(1), id(3), id(4)]);
  });

  it('has the way there only while the tab is open, and by what it goes by now', async () => {
    draw(reportOf('Fix login', SESSION));
    expect(await screen.findByText('子對話回報')).toBeInTheDocument();
    expect(links()).toEqual([]);
    let child = '';
    act(() => {
      child = openOn(SESSION);
    });
    expect(links()).toHaveLength(1);
    act(() => nameSubSession(child, 'Fix login'));
    expect(links()[0]).toHaveAccessibleName('開啟 Fix login');
    act(() => store().closeTab(child));
    expect(links()).toEqual([]);
  });

  it('still finds one that went on in another session since, as after /clear', async () => {
    const child = openOn(SESSION);
    keepLink(CLEARED, { parent: TEST_SESSION, title: 'Fix login', at: 1, id: SESSION });
    showChat(child, { sessionId: CLEARED });
    const { user } = draw(reportOf('Fix login', SESSION));
    expect(await screen.findByText('子對話回報')).toBeInTheDocument();
    const [link] = links();
    if (!link) throw new Error('no way there');
    await user.click(link);
    expect(store().active[1]).toBe(child);
    act(() => useChatStore.getState().remove(child));
  });
});

describe('where the card says it starts', () => {
  it('is where the conversation works now, as a worktree it moved into', async () => {
    showChat(parent, { sessionCwd: '/Users/me/app/.claude/worktrees/fix' });
    renderWithProviders(
      <RequestCard
        tabId={parent}
        item={item({ input: { ...INPUT, worktree: false } })}
        position={1}
        total={1}
        onLink={vi.fn()}
      />,
    );
    expect(await screen.findByText('~/app/.claude/worktrees/fix')).toBeInTheDocument();
    useChatStore.getState().remove(parent);
  });
});
