import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { useSidebarStore } from '@/features/sidebar/sidebarStore';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { parseHistoryMessage, type SessionSummary } from './historyProtocol';
import { NO_HISTORY, useHistoryStore } from './historyStore';
import { RecentSessions } from './RecentSessions';
import { PreviewBar } from './SessionPreview';

/** A first message of only a picture, which Claude Code has not named yet. */
const UNNAMED = { id: '11111111-2222-4333-8444-555555555555', title: '', prompt: '', updatedAt: 2 };
const NAMED = {
  id: '22222222-2222-4333-8444-555555555555',
  title: '登入修正',
  prompt: '登入',
  updatedAt: 1,
};

function told(sessions: readonly object[]): readonly SessionSummary[] {
  const message = parseHistoryMessage({ type: 'history_list', requestId: 'h-1', sessions });
  return message?.type === 'history_list' ? message.sessions : [];
}

function newConversation(): string {
  const cwd = '/Users/me/Developer/app';
  return useTerminalStore.getState().openTab(1, 'claude', cwd, { chat: true });
}

/** The first page's list, as the bridge told of `sessions`, under the tab that names it. */
function show(sessions: readonly object[]) {
  const tab = newConversation();
  const history = { ...NO_HISTORY, listState: 'ready' as const, sessions: told(sessions) };
  useHistoryStore.getState().update(tab, () => history);
  return renderWithProviders(<RecentSessions tabId={tab} isUnderTabs />);
}

afterEach(() => {
  useSidebarStore.setState({ showHeadless: {} });
  useChatStore.setState({ chats: {} });
  useTerminalStore.getState().closeAll();
  useHistoryStore.setState({ tabs: {} });
});

describe('a conversation nothing names yet', () => {
  it('is listed under the name of its folder, as in the sidebar', async () => {
    const tab = newConversation();
    const sessions = told([UNNAMED, NAMED]);
    useHistoryStore.getState().update(tab, () => ({ ...NO_HISTORY, listState: 'ready', sessions }));
    renderWithProviders(<RecentSessions tabId={tab} />);
    expect(await screen.findByRole('button', { name: /^app/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /^登入修正/ })).toBeInTheDocument();
  });

  it('keeps that name while it is read', async () => {
    const tab = newConversation();
    const [session] = told([UNNAMED]);
    if (!session) throw new Error('the row was dropped');
    const preview = {
      session,
      requestId: 'r',
      state: 'ready',
      items: [],
      isPartial: false,
    } as const;
    renderWithProviders(<PreviewBar tabId={tab} preview={preview} />);
    expect(await screen.findByRole('region', { name: 'app' })).toHaveTextContent('app');
  });
});

describe('a folder with nothing to list', () => {
  const NOTHING = '這個資料夾還沒有過去的對話。';

  it('says that there is none only where there is none', async () => {
    show([]);
    expect(await screen.findByText(NOTHING)).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('says so where a command ran them all, and lists them when asked', async () => {
    const { user } = show([UNNAMED, NAMED].map((session) => ({ ...session, isHeadless: true })));
    expect(await screen.findByText('這裡只有背景對話（2 段），目前隱藏。')).toBeInTheDocument();
    expect(screen.queryByText(NOTHING)).toBeNull();

    await user.click(screen.getByRole('button', { name: '顯示背景對話' }));
    expect(screen.getByRole('button', { name: /^登入修正/ })).toHaveTextContent('背景');
    expect(screen.getByRole('button', { name: /^app/ })).toBeInTheDocument();
    expect(screen.queryByText(/目前隱藏/)).toBeNull();
  });
});
