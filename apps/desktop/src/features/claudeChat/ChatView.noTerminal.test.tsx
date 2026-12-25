// A conversation that has no terminal, held against one that does: nothing in it leads to one or
// speaks of one, and a `/command`, which only a program in a terminal carries out, is plain words.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ItemBody } from '@/gen/proto';
import { i18n } from '@/i18n';
import { createMockConnection } from '@/ipc/mock';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { ChatView } from './ChatView';
import { setDraftText } from './draft/draftStore';
import { ChatFindBar } from './find/ChatFindBar';
import { McpServers } from './mcp/McpServers';
import { ReadTab } from './stopped/EndedPast';
import { stopFromPanel } from './tasks/tasksActions';
import { BashOutput } from './tools/BashOutput';
import { type AgentTab, closeAgentTabs, openAgentTab } from './viewer/agentTabKit';
import { changeDaemonChat } from './viewer/daemonStore';
import type { ChatViewer } from './viewer/viewerTypes';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const AGENTS = [
  { provider: 'claude', name: 'Claude' },
  { provider: 'codex', name: 'Codex' },
] as const satisfies readonly { provider: Provider; name: string }[];

const says = (tab: AgentTab, body: ItemBody) => tab.says((log) => log.add('item-1', body));
const notice =
  (code: string, detail = '') =>
  (tab: AgentTab) =>
    says(tab, { kind: 'notice', code, params: { detail } });
const holds = (tab: AgentTab, viewer: Partial<ChatViewer>) =>
  act(() =>
    changeDaemonChat(tab.id, (state) => ({ ...state, viewer: { ...state.viewer, ...viewer } })),
  );
/** The part before what is held is out of reach. */
const cut = (tab: AgentTab) => holds(tab, { earlier: null, isCut: true });
/** What was said before does not come, however often it is asked for. */
const unread = (tab: AgentTab) =>
  holds(tab, { earlier: 'older', pastProblem: 'unread', pastMisses: 9 });
const empty = (tab: AgentTab) => holds(tab, { earlier: 'older', pastProblem: 'nothing' });

async function view(tab: AgentTab, name: string) {
  const { user } = renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
  return { user, chat: await screen.findByRole('region', { name: `${name} 對話` }) };
}

afterEach(() => {
  closeAgentTabs();
  for (const { key } of toastQueue.visibleToasts) toastQueue.close(key);
});

describe.each(AGENTS)('with $name', ({ provider, name }) => {
  const isClaude = provider === 'claude';

  it.each([
    ['a message that did not go', notice('submit_failed', 'held by a hook'), '到終端機看'],
    ['trouble this app has no words for', notice('turn_error', 'something odd'), '到終端機看'],
    [
      'a command that draws nothing here',
      (tab: AgentTab) => says(tab, { kind: 'command', name: 'doctor', text: '' }),
      '到終端機看',
    ],
    ['a past that cannot be read', unread, '到終端機看'],
    [
      'a shell command in the box',
      (tab: AgentTab) => act(() => setDraftText(tab.id, '!ls')),
      '開啟終端機',
    ],
  ] as const)('%s leads to the terminal only where there is one', async (_, comes, button) => {
    const tab = await openAgentTab(provider);
    comes(tab);
    const { user, chat } = await view(tab, name);
    if (!isClaude) {
      expect(within(chat).queryByRole('button', { name: /終端機/ })).toBeNull();
      return;
    }
    await user.click(await within(chat).findByRole('button', { name: button }));
    expect(tab.chat().pane).toBe('terminal');
  });

  it('a sign-in that ended is mended where the agent signs in', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.codex.play(4, 'signedOut');
    const tab = await openAgentTab(provider);
    notice('turn_error', 'API Error: 401 · signed out')(tab);
    const { user } = renderWithProviders(<ChatView tabId={tab.id} folder="work" />, { connection });
    if (isClaude) {
      expect(await screen.findByRole('button', { name: '到終端機看' })).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: '登入' })).toBeNull();
      return;
    }
    await user.click(await screen.findByRole('button', { name: '登入' }));
    expect(await screen.findByRole('dialog', { name: /的 Codex$/ })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /終端機/ })).toBeNull();
  });

  it.each([
    ['what did not reach the view', notice('events_lost')],
    ['a past that cannot be read', unread],
    ['a past that is not there', empty],
    [
      'a conversation longer than the view holds',
      (tab: AgentTab) => {
        says(tab, { kind: 'user', text: 'hi', images: [], fromQueue: false });
        cut(tab);
      },
    ],
  ])('%s is told without a terminal where there is none', async (_, comes) => {
    const tab = await openAgentTab(provider);
    comes(tab);
    const { chat } = await view(tab, name);
    if (isClaude) expect(chat).toHaveTextContent('終端機');
    else expect(chat).not.toHaveTextContent('終端機');
  });

  it('a long output cut short', async () => {
    const tab = await openAgentTab(provider);
    renderWithProviders(
      <ReadTab.Provider value={tab.id}>
        <BashOutput
          detail={{
            kind: 'bash',
            stdout: 'a',
            stderr: '',
            isInterrupted: false,
            note: '',
            cutChars: 9,
          }}
        />
      </ReadTab.Provider>,
    );
    const said = await screen.findByText(/後面還有 9 個字元沒有顯示/);
    expect(said.textContent?.includes('終端機')).toBe(isClaude);
  });

  it('finding, with a part out of reach', async () => {
    const tab = await openAgentTab(provider);
    says(tab, { kind: 'user', text: 'hi', images: [], fromQueue: false });
    cut(tab);
    const { user } = renderWithProviders(
      <>
        <ChatView tabId={tab.id} folder="work" />
        <ChatFindBar tabId={tab.id} onClose={() => {}} />
      </>,
    );
    await user.type(await screen.findByRole('textbox', { name: '在對話中尋找' }), 'needle');
    const said = await screen.findByText(/^更早的內容沒有找/);
    expect(said.textContent?.includes('終端機')).toBe(isClaude);
  });

  it('an MCP server that waits on a sign-in', async () => {
    const tab = await openAgentTab(provider);
    const server = { name: 'docs', status: 'needsAuth', error: '' } as const;
    tab.shows({ mcpServers: [server] });
    renderWithProviders(<McpServers tabId={tab.id} onClose={() => {}} />);
    expect(await screen.findByText(/^需要登入：/)).toHaveTextContent(
      isClaude ? '在終端機執行 /mcp' : 'codex mcp login docs',
    );
    expect(screen.queryAllByRole('button', { name: '開啟終端機' })).toHaveLength(isClaude ? 1 : 0);
    expect(screen.getByRole('button', { name: '重新連線' })).toBeEnabled();
  });

  it('a task that would not stop', async () => {
    const tab = await openAgentTab(provider);
    await act(() => stopFromPanel(tab.id, 'gone', i18n.getFixedT('zh-TW')));
    const [toast] = toastQueue.visibleToasts;
    expect(toast?.content.title).toBe('無法停止這個任務');
    expect(toast?.content.description).toBe(
      isClaude ? '可以到終端機用 /tasks 停止它。' : '請再試一次。',
    );
    expect(toast?.content.action?.label).toBe(isClaude ? '到終端機' : undefined);
  });

  it('the ＋ offers files and commands', async () => {
    const tab = await openAgentTab(provider);
    const { user } = await view(tab, name);
    await user.click(screen.getByRole('button', { name: '新增內容' }));
    expect(await screen.findByRole('menuitem', { name: '提及檔案' })).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: '斜線指令' })).toBeInTheDocument();
  });

  it('a command the app answers itself', async () => {
    const tab = await openAgentTab(provider);
    const { user } = await view(tab, name);
    await user.type(screen.getByRole('textbox'), '/usage{Enter}');
    expect(await screen.findByRole('dialog', { name: '用量' })).toBeInTheDocument();
    expect(tab.sent()).toEqual([]);
  });

  it('a command that opens a screen in the terminal', async () => {
    const tab = await openAgentTab(provider);
    const { user } = await view(tab, name);
    await user.type(screen.getByRole('textbox'), '/config{Enter}');
    await waitFor(() => expect(tab.sent()).toMatchObject([{ kind: 'send', text: '/config' }]));
    await waitFor(() => expect(tab.chat().pane).toBe(isClaude ? 'terminal' : 'chat'));
  });
});
