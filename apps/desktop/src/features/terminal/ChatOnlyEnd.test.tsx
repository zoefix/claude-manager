// A tab with Codex on screen: what it says while it starts, and once it is over. It has no
// terminal, so an empty one is never to be seen.
import { fireEvent, screen, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { type ChatPhase, INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { restartTab } from '@/features/claudeChat/chatStart';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { apiError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { CodexSetup, Provider } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { resetChatHosts } from './chatHosts';
import { TabContent } from './TabContent';
import { closeTabByPerson as closeTab } from './tabActions';
import { type TerminalTab, useTerminalStore } from './terminalStore';

// Pressing it stands for the keyboard that comes to the tab, which TerminalView passes on.
vi.mock('./TerminalView', () => ({
  TerminalView: ({ onFocus }: { onFocus?: () => void }) => (
    <button type="button" data-testid="terminal" onClick={onFocus} />
  ),
}));
vi.mock('@/features/claudeChat/ChatView', () => ({
  ChatView: ({ stopped }: { stopped?: ReactNode }) => <div data-testid="chat">{stopped}</div>,
}));
vi.mock('./terminalRegistry', () => ({
  fitTerminal: vi.fn(),
  focusTerminal: vi.fn(),
  reconnectTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
  inputTerminal: vi.fn(),
}));
vi.mock('./tabActions', async (original) => ({
  ...(await original<typeof import('./tabActions')>()),
  closeTabByPerson: vi.fn(),
}));
vi.mock('@/features/claudeChat/chatStart', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/chatStart')>()),
  restartTab: vi.fn(async () => {}),
}));

const SESSION = '0f8fad5b-d9cb-469f-a165-70867728950e';
const store = () => useTerminalStore.getState();

function show(
  patch: Partial<TerminalTab>,
  {
    provider = 'codex',
    chat,
    setup,
    connection,
  }: {
    provider?: Provider;
    chat?: ChatPhase;
    setup?: CodexSetup;
    connection?: MockConnection;
  } = {},
) {
  const id = store().openTab(1, 'claude', '/Users/me/Developer/app', {
    chat: true,
    provider,
    resume: SESSION,
  });
  store().updateTab(id, patch);
  if (chat) {
    useChatStore.setState({ chats: { [id]: { ...INITIAL_CHAT, phase: chat, pane: 'chat' } } });
  }
  const work = sampleInstance('work');
  const view = {
    ...work,
    status: {
      ...work.status,
      state: { kind: 'running' as const },
      ...(setup ? { codex: { setup, signIn: { kind: 'unread' as const } } } : {}),
    },
  };
  const tab = store().tabs[id] as TerminalTab;
  return { id, ...renderWithProviders(<TabContent tab={tab} view={view} />, { connection }) };
}

afterEach(() => {
  store().closeAll();
  resetChatHosts();
  useChatStore.setState({ chats: {}, viewers: {} });
  vi.mocked(restartTab).mockClear();
  vi.mocked(closeTab).mockClear();
});

describe('a tab with Codex that starts', () => {
  it.each<[string, CodexSetup | undefined, string]>([
    ['only connects while Codex is there', { kind: 'ready' }, '正在連線…'],
    ['says that Codex is being installed', { kind: 'installing' }, '正在安裝 Codex…'],
    ['says how far that is', { kind: 'installing', percent: 42 }, '正在安裝 Codex… 42%'],
  ])('%s', async (_name, setup, said) => {
    show({ phase: 'connecting' }, { setup });
    const line = await screen.findByText(said);
    expect(line.parentElement).toHaveAttribute('role', 'status');
  });

  it('does not wait for Claude Code, which a tab with Claude does', async () => {
    const work = sampleInstance('work');
    const setup = { kind: 'running' as const, step: 'claudeCode' as const };
    const status = { ...work.status, state: { kind: 'running' as const }, setup };
    const { waitingFor } = await import('./TabContent');
    const tab = { kind: 'claude' as const, phase: 'connecting' as const };
    expect(waitingFor(tab, status)).toBe('setup');
    expect(waitingFor({ ...tab, provider: 'codex' }, status)).toBe('connecting');
  });

  it('stays covered until its conversation is there, however long that takes', async () => {
    show({ phase: 'ready' }, { chat: 'waiting' });
    expect(await screen.findByText('正在連線…')).toBeInTheDocument();
    expect(screen.getByTestId('terminal').parentElement).toHaveAttribute('data-overlaid');
  });

  it.each<[string, Partial<TerminalTab>, ChatPhase | undefined]>([
    ['is made', { phase: 'connecting' }, undefined],
    ['has yet to show its conversation', { phase: 'ready' }, 'waiting'],
  ])('keeps the keyboard out of a terminal it never had while it %s', async (_, patch, chat) => {
    const { unmount } = show(patch, { chat });
    expect(await screen.findByRole('status')).toHaveFocus();
    expect(screen.getByTestId('terminal').parentElement).toHaveAttribute('data-covered');
    unmount();
    show({ phase: 'connecting' }, { provider: 'claude' });
    expect(await screen.findByRole('status')).not.toHaveAttribute('tabindex');
    expect(document.body).toHaveFocus();
    expect(screen.getByTestId('terminal').parentElement).not.toHaveAttribute('data-covered');
  });

  it('takes the keyboard that comes to it from elsewhere onto the line it shows', async () => {
    show({ phase: 'connecting' });
    const line = await screen.findByRole('status');
    line.blur();
    expect(line).not.toHaveFocus();
    fireEvent.click(screen.getByTestId('terminal'));
    expect(line).toHaveFocus();
  });
});

describe('a tab with Codex that is over', () => {
  it('says so in place of a terminal it never had, and goes on when asked', async () => {
    const { id, user } = show({
      phase: 'exited',
      held: { kind: 'ended', reason: 'daemon_restarted' },
    });
    expect(await screen.findByRole('heading', { name: '已停止' })).toBeInTheDocument();
    expect(screen.getByText('已中斷：背景服務重新啟動了')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '繼續' }));
    await vi.waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(closeTab).toHaveBeenCalledExactlyOnceWith(id);
  });

  it('keeps the terminal it never had out of reach, and leaves one with Claude in it', async () => {
    const { unmount } = show({ phase: 'exited' });
    await screen.findByRole('heading');
    expect(screen.getByTestId('terminal').parentElement).toHaveAttribute('data-covered');
    unmount();
    show({ phase: 'exited', exitCode: 0 }, { provider: 'claude' });
    await screen.findByRole('button', { name: '重新開啟' });
    expect(screen.getByTestId('terminal').parentElement).not.toHaveAttribute('data-covered');
  });

  it('says what its conversation was refused for, beneath what was said in it', async () => {
    const error = apiError('worktree_failed', 'no', { reason: 'no_git' });
    show({ phase: 'exited', error }, { chat: 'active' });
    const chat = await screen.findByTestId('chat');
    expect(within(chat).getByRole('status')).toHaveTextContent('沙箱沒有安裝 git');
  });

  it('shows its conversation, with nothing said in it either, while that is here', async () => {
    show({ phase: 'exited' }, { chat: 'unavailable' });
    expect(await screen.findByTestId('chat')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: '已停止' })).toBeNull();
  });

  it('leaves a tab with Claude to the last screen of its terminal', async () => {
    show({ phase: 'exited', exitCode: 0 }, { provider: 'claude' });
    expect(await screen.findByRole('button', { name: '重新開啟' })).toBeInTheDocument();
    expect(screen.queryByRole('heading')).toBeNull();
  });
});

describe('what was said in one that runs nowhere', () => {
  const watched = (connection: MockConnection) => vi.spyOn(connection.client, 'watchChat');

  it('is read as it comes on screen, over the way to go on with it', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const watch = watched(connection);
    show({ phase: 'exited', isPast: true }, { connection });
    const bar = within(await screen.findByTestId('chat')).getByRole('region');
    expect(bar).toHaveAccessibleName('這段對話沒有在進行');
    expect(within(bar).getByRole('button', { name: '繼續' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: '已停止' })).toBeNull();
    const chat = { instance: sampleInstance('work').instance.id, session: SESSION };
    expect(watch).toHaveBeenCalledExactlyOnceWith({ chat, place: 'tab' }, expect.anything());
    expect(restartTab).not.toHaveBeenCalled();
  });

  it('is left to the last screen of its terminal with Claude', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const watch = watched(connection);
    show({ phase: 'exited', exitCode: 0 }, { provider: 'claude', connection });
    await screen.findByRole('button', { name: '重新開啟' });
    expect(watch).not.toHaveBeenCalled();
  });
});

describe('a tab that could not open, tried again', () => {
  it.each<[Provider, string, number]>([
    ['codex', 'starts at once', 0],
    ['claude', 'first looks whether its conversation is open elsewhere', 1],
  ])('with %s %s', async (provider, _what, looks) => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const failed = { phase: 'failed', error: apiError('internal', 'no') } as const;
    const { user } = show(failed, { provider, connection });
    await user.click(await screen.findByRole('button', { name: '重試' }));
    await vi.waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    const looked = call.mock.calls.filter(([method]) => method === 'conversations.inUse');
    expect(looked).toHaveLength(looks);
  });
});
