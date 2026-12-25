import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { type ChatState, INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { SessionWorktree } from '@/features/claudeChat/worktree/worktreeModel';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { workConversation } from '@/ipc/mock/conversationIndex';
import { mockSessionId } from '@/ipc/mock/scripts/chatHistory';
import { useConversationIndex } from '@/ipc/queries';
import type { SessionKind } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ConversationHeading } from './ConversationHeading';
import { type TerminalTab, useTerminalStore } from './terminalStore';

const FOLDER = '/Users/me/Developer/app';

function Heading({ tabId }: { tabId: string }) {
  const tab = useTerminalStore((state) => state.tabs[tabId]);
  return tab ? <ConversationHeading id="heading" tab={tab} /> : null;
}

function show(
  options: {
    kind?: SessionKind;
    cwd?: string;
    title?: string | null;
    worktree?: SessionWorktree;
    connection?: MockConnection;
  } = {},
) {
  const { kind = 'claude', cwd = FOLDER, title = '修正登入錯誤', worktree, connection } = options;
  const tabId = useTerminalStore.getState().openTab(1, kind, cwd);
  if (kind === 'claude') {
    const chat = { ...INITIAL_CHAT, phase: 'active' as const, title, worktree: worktree ?? null };
    useChatStore.setState({ chats: { [tabId]: chat } });
  }
  return renderWithProviders(<Heading tabId={tabId} />, { connection });
}

/** Where the conversation works, beside its heading: the element with the folder's full path. */
function place(name: string): HTMLElement {
  const element = screen.getByText(name).closest<HTMLElement>('.place');
  expect(element).not.toBeNull();
  return element as HTMLElement;
}

afterEach(() => {
  useChatStore.setState({ chats: {} });
  useTerminalStore.getState().closeAll();
});

describe('the conversation’s heading', () => {
  it('names the conversation, then where it works, beside the heading rather than in it', async () => {
    const { unmount } = show();
    const heading = await screen.findByRole('heading', { level: 2, name: '修正登入錯誤' });
    const where = place('app');
    expect(heading).not.toContainElement(where);
    expect(where).toHaveAttribute('title', '~/Developer/app');
    expect(where.querySelector('svg.lucide-folder')).toHaveAttribute('aria-hidden', 'true');
    unmount();
  });

  it('puts the title and the place on one wrapping line, so the place can go whole', async () => {
    const { unmount } = show();
    const heading = await screen.findByRole('heading', { level: 2, name: '修正登入錯誤' });
    expect(heading).toHaveClass('title');
    const line = heading.parentElement;
    expect(line).toHaveClass('heading');
    // Its icon and name go together: the place is one item of the line, right after the title.
    const where = place('app');
    expect(heading.nextElementSibling).toBe(where);
    expect(where.parentElement).toBe(line);
    expect(screen.getByText('app')).toHaveClass('placeName');
    expect(where.children).toHaveLength(2);
    unmount();
  });

  it('shows a worktree’s name with a branch', async () => {
    const worktree = {
      path: `${FOLDER}/.claude/worktrees/fix-login`,
      name: 'fix-login',
      branch: 'worktree-fix-login',
      isManaged: true,
    } as SessionWorktree;
    const { unmount } = show({ worktree });
    await screen.findByRole('heading', { level: 2, name: '修正登入錯誤' });
    expect(place('fix-login').querySelector('svg.lucide-git-branch')).not.toBeNull();
    unmount();
  });

  it('says “This computer” with a laptop for a conversation that needs no project', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const folder = await connection.client.call('folder.workspace', {
      instance: sampleInstance('work').instance.id,
    });
    const { unmount } = show({ cwd: folder.path, connection });
    await screen.findByRole('heading', { level: 2, name: '修正登入錯誤' });
    expect((await screen.findByText('這臺電腦')).closest('.place')).not.toBeNull();
    expect(place('這臺電腦').querySelector('svg.lucide-laptop')).not.toBeNull();
    unmount();
  });

  it('is named by its folder until it has a title, with no place beside it', async () => {
    const { unmount } = show({ title: null });
    expect(await screen.findByRole('heading', { level: 2, name: 'app' })).toBeInTheDocument();
    expect(document.querySelector('.place')).toBeNull();
    unmount();
  });

  it('names a shell by its folder, saying it is a shell to a screen reader only', async () => {
    const { unmount } = show({ kind: 'shell' });
    const heading = await screen.findByRole('heading', { level: 2, name: 'Shell，app' });
    expect(heading).toHaveTextContent(/^Shell，app$/);
    expect(screen.getByText('Shell，')).toHaveClass('visually-hidden');
    expect(document.querySelector('.place')).toBeNull();
    unmount();
  });
});

describe('whose agent the conversation on screen is with', () => {
  const NAME = '修正登入錯誤';
  const line = (heading: HTMLElement) => heading.closest('.heading')?.textContent;

  function showWith(has: 'signedIn' | null, tab: Partial<TerminalTab>) {
    const connection = createMockConnection({ live: false, latency: 0 });
    if (has) connection.scenarios.codex.play(1, has);
    const rendered = show({ connection });
    const [tabId = ''] = useTerminalStore.getState().order[1] ?? [];
    act(() => useTerminalStore.getState().updateTab(tabId, tab));
    return rendered;
  }

  it.each([
    ['Codex', 'codex'],
    ['Claude', undefined],
  ] as const)('is said after the title where the account has both: %s', async (name, provider) => {
    const { unmount } = showWith('signedIn', { provider });
    const tag = await screen.findByText(name);
    const heading = screen.getByRole('heading', { level: 2, name: NAME });
    expect(heading.nextElementSibling).toBe(tag);
    expect(line(heading)).toBe(`${NAME}${name}app`);
    unmount();
  });

  it.each([
    ['in an account with one of them', null, { provider: 'codex' }, `${NAME}app`],
    ['of a shell, which is nobody’s', 'signedIn', { kind: 'shell' }, /^Shell，/],
  ] as const)('goes unsaid %s', async (_, has, tab, said) => {
    const { queryClient, unmount } = showWith(has, tab);
    await screen.findByRole('heading', { level: 2 });
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    const words = line(screen.getByRole('heading', { level: 2 }));
    expect(words).toMatch(said);
    expect(words).not.toMatch(/Claude|Codex/);
    unmount();
  });
});

describe('a terminal in which a conversation goes on', () => {
  const continues = { provider: 'codex', session: 'the-session', folder: FOLDER } as const;

  function showTerminal(hasChat: boolean) {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.codex.play(1, 'signedIn');
    const store = useTerminalStore.getState();
    if (hasChat) {
      const chat = store.openTab(1, 'claude', FOLDER, { chat: true, provider: 'codex' });
      store.updateTab(chat, { phase: 'ready' });
      const said = { sessionId: continues.session, title: '修正登入錯誤' };
      useChatStore.setState({ chats: { [chat]: { ...INITIAL_CHAT, phase: 'active', ...said } } });
    }
    const terminal = store.openTab(1, 'shell', FOLDER, { continues });
    return renderWithProviders(<Heading tabId={terminal} />, { connection });
  }

  it('is named as its chat, saying it is the terminal to a screen reader only', async () => {
    const { unmount } = showTerminal(true);
    const agent = await screen.findByText('Codex');
    const heading = screen.getByRole('heading', { level: 2, name: '終端機，修正登入錯誤' });
    expect(screen.getByText('終端機，')).toHaveClass('visually-hidden');
    expect(heading.nextElementSibling).toBe(agent);
    expect(place('app')).toBeInTheDocument();
    unmount();
  });

  it('goes by its folder while neither a chat nor the list has a name for it', async () => {
    const { unmount } = showTerminal(false);
    expect(
      await screen.findByRole('heading', { level: 2, name: '終端機，app' }),
    ).toBeInTheDocument();
    expect(await screen.findByText('Codex')).toBeInTheDocument();
    unmount();
  });
});

/** In place of the list, which reads the account's conversations while it shows them. */
function List() {
  useConversationIndex(ids.work);
  return null;
}

describe('the heading of a conversation the list knows', () => {
  const SPEED = workConversation(5);
  const connect = () =>
    createMockConnection({ live: false, latency: 0, sampleConversations: true });

  function open(resume: string, tab: Pick<TerminalTab, 'phase' | 'fork'>, chat?: ChatState) {
    const store = useTerminalStore.getState();
    const { phase, fork } = tab;
    const tabId = store.openTab(1, 'claude', FOLDER, { chat: true, resume, fork });
    store.updateTab(tabId, { phase });
    if (chat) useChatStore.setState({ chats: { [tabId]: chat } });
    return tabId;
  }

  function showListed(tabId: string) {
    const both = (
      <>
        <List />
        <Heading tabId={tabId} />
      </>
    );
    return renderWithProviders(both, { connection: connect() });
  }

  const cases: readonly [string, Pick<TerminalTab, 'phase' | 'fork'>, ChatState?][] = [
    ['one that ended, with no chat here', { phase: 'exited' }],
    ['one just taken up, its chat not read yet', { phase: 'connecting' }, INITIAL_CHAT],
    ['a copy nothing was said in, by the one it was made from', { phase: 'exited', fork: true }],
  ];
  it.each(cases)('has the list’s title: %s', async (_, tab, chat) => {
    const { unmount } = showListed(open(SPEED, tab, chat));
    const heading = await screen.findByRole('heading', { level: 2, name: '首頁載入速度' });
    expect(heading.nextElementSibling).toBe(place('app'));
    unmount();
  });

  it('goes by the first message of all, not the first its chat has read', async () => {
    const session = mockSessionId(3);
    const chat = { ...INITIAL_CHAT, phase: 'active' as const, sessionId: session };
    const tabId = open(session, { phase: 'ready' }, { ...chat, title: '那先拆成兩步' });
    const { unmount } = showListed(tabId);
    expect(
      await screen.findByRole('heading', { level: 2, name: '付款流程太亂了，從頭整理' }),
    ).toBeInTheDocument();
    unmount();
  });

  it('only looks at what the list has read, and asks for nothing itself', async () => {
    const connection = connect();
    const call = vi.spyOn(connection.client, 'call');
    const asked = () => call.mock.calls.map(([method]) => method);
    const tabId = open(SPEED, { phase: 'exited' });
    const { unmount } = renderWithProviders(<Heading tabId={tabId} />, { connection });
    // Its labels are asked for once the account is known, as the list would be.
    await waitFor(() => expect(asked()).toContain('conversations.labels'));
    expect(asked()).not.toContain('conversations.index');
    expect(screen.getByRole('heading', { level: 2, name: 'app' })).toBeInTheDocument();
    unmount();
  });
});
