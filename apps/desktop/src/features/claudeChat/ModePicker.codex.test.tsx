// The permission mode of a conversation with Codex: the ones it has, in the words of what Codex
// does in them. One picked is in force from the person's next message on, whatever runs now.
import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatControls } from '@/gen/proto';
import type { ChatHost } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useChatStore } from './chatStore';
import { forgetChat } from './chatTabs';
import { cycleMode, ModePicker } from './ModePicker';
import { forgetFolderPrefs, readFolderPrefs } from './prefs/folderPrefs';
import { startDaemonTab } from './viewer/daemonStart';
import { FakeChatClient, freshHost, settle } from './viewer/daemonTestKit';
import { chatRef, DaemonLog, INSTANCE, iso, START_MS } from './viewer/fixtures/daemonLog';
import { userBody } from './viewer/fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const FOLDER = '/work';
const HOST: ChatHost = { ...freshHost('h1', INSTANCE), provider: 'codex' };

let tabId = '';
let fake: FakeChatClient;
let log: DaemonLog;
/** What the next `chat.command` is refused with. */
let refusal: unknown = null;

const push = () => fake.watch.push('events', log.batch());
const kept = () => readFolderPrefs(INSTANCE, FOLDER, 'codex').mode;
const asked = () => fake.sent('chat.command').map((sent) => (sent as { action: unknown }).action);

/** The daemon says what the conversation is in, and what it goes on in. */
function stand(controls: Partial<ChatControls>): void {
  act(() => {
    log.setControls({ switching: undefined, ...controls });
    push();
  });
}

/** The person's message goes in, and its turn runs. */
function say(id: string): void {
  act(() => {
    log.add(id, userBody('go on'));
    log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
    push();
  });
}

function turnEnds(): void {
  act(() => {
    log.setStatus({ state: 'idle' }, ['turnStartedAt']);
    push();
  });
}

function Picker() {
  const [isOpen, setIsOpen] = useState(false);
  return <ModePicker tabId={tabId} isOpen={isOpen} onOpenChange={setIsOpen} />;
}

type User = ReturnType<typeof renderWithProviders>['user'];

async function open(user: User) {
  await user.click(await screen.findByRole('button'));
  return screen.findByRole('menu');
}
/** A row reads as its name with what the mode does after it. */
const row = (name: string) => screen.getByRole('menuitemradio', { name: new RegExp(`^${name}`) });

beforeEach(async () => {
  useChatStore.setState({ chats: {}, viewers: {} });
  toastQueue.clear();
  refusal = null;
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.command', () => {
      if (refusal) throw refusal;
      return { outcome: 'done' };
    });
  const { openTab, updateTab } = useTerminalStore.getState();
  tabId = openTab(4, 'claude', FOLDER, { chat: true, provider: 'codex' });
  await startDaemonTab(tabId, fake as never, HOST, {});
  updateTab(tabId, { phase: 'ready' });
  log = new DaemonLog();
  log.setControls({ mode: 'default', modes: ['default', 'acceptEdits', 'plan', 'bypass'] });
  fake.watch.watching('main:tab').push('opened', log.opened());
});

afterEach(() => {
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
  forgetFolderPrefs();
});

describe('the modes of a conversation with Codex', () => {
  it('are the ones it has, each with what Codex does in it', async () => {
    const { user } = renderWithProviders(<Picker />);
    const menu = await open(user);
    expect(within(menu).getAllByRole('menuitemradio')).toHaveLength(4);
    expect(row('手動核准')).toBeChecked();
    expect(row('手動核准')).toHaveTextContent('可以直接查看檔案');
    expect(row('自動接受編輯')).toHaveTextContent('用 git 提交');
    expect(row('規劃模式')).toHaveTextContent('先給計畫，你同意了才動手');
    expect(row('完整訪問權限')).toBeInTheDocument();
    // Nothing runs that would go on in another mode.
    expect(within(menu).queryByText('權限模式 · 下一則訊息起生效')).toBeNull();
  });

  it('are walked with Shift+Tab, those alone and never into full access', async () => {
    renderWithProviders(<Picker />);
    for (const mode of ['acceptEdits', 'plan', 'default'] as const) {
      const pressed = cycleMode(tabId);
      await settle();
      expect(asked().at(-1)).toMatchObject({ kind: 'setMode', mode });
      stand({ mode });
      expect(await pressed).toBeNull();
    }
  });
});

describe('a mode picked while Codex works', () => {
  beforeEach(() => say('user-1'));

  it('waits for the next message, says so, and can be picked over', async () => {
    const { user } = renderWithProviders(<Picker />);
    const menu = await open(user);
    expect(within(menu).getByText('權限模式 · 下一則訊息起生效')).toBeVisible();
    await user.click(row('自動接受編輯'));
    stand({ switching: { mode: 'acceptEdits' } });
    const button = await screen.findByRole('button', { name: '自動接受編輯 · 下則訊息起' });
    expect(button).toBeEnabled();
    expect(button).not.toHaveAttribute('aria-busy');
    // Apart from the mode, as in a narrow box a clock stands for it.
    expect(within(button).getByText('自動接受編輯')).toBeVisible();
    expect(within(button).getByText('· 下則訊息起')).toBeVisible();
    await waitFor(() => expect(kept()).toBe('acceptEdits'));
    expect(useTerminalStore.getState().tabs[tabId]?.mode).toBe('acceptEdits');

    await user.hover(button);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(
      '這一輪仍是「手動核准」，下一則訊息起改為「自動接受編輯」。',
    );
    await open(user);
    expect(row('自動接受編輯')).toBeChecked();
    await user.click(row('手動核准'));
    expect(asked().at(-1)).toMatchObject({ kind: 'setMode', mode: 'default' });
    stand({});
    expect(await screen.findByRole('button', { name: '手動核准' })).toBeEnabled();

    turnEnds();
    expect(toastQueue.visibleToasts).toEqual([]);
  });

  it('is kept for the folder with Shift+Tab once a message went out in it', async () => {
    renderWithProviders(<Picker />);
    const pressed = cycleMode(tabId);
    await settle();
    stand({ switching: { mode: 'acceptEdits' } });
    expect(await pressed).toBeNull();
    turnEnds();
    stand({ mode: 'acceptEdits' });
    expect(kept()).toBeNull();
    say('user-2');
    expect(kept()).toBe('acceptEdits');
  });

  it('leaves full access marked for as long as it is in force', async () => {
    stand({ mode: 'bypass', switching: { mode: 'default' } });
    renderWithProviders(<Picker />);
    const button = await screen.findByRole('button', { name: '手動核准 · 下則訊息起' });
    expect(button).toHaveAttribute('data-danger');
    stand({ mode: 'default' });
    expect(button).not.toHaveAttribute('data-danger');
  });
});

describe('full access for Codex', () => {
  it('is confirmed first, with what Codex does and nothing of a restart', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(row('完整訪問權限'));
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('Codex 可以不經確認就修改檔案');
    expect(dialog).toHaveTextContent('rm -rf');
    expect(dialog).not.toHaveTextContent(/重新啟動|Claude/);
    expect(asked()).toEqual([]);
    await user.click(within(dialog).getByRole('button', { name: '開啟完整訪問權限' }));
    expect(asked()).toEqual([
      expect.objectContaining({ kind: 'setMode', mode: 'bypass', confirmDangerous: true }),
    ]);
  });

  it('is left at once: nothing starts again, so no task stops', async () => {
    stand({ mode: 'bypass' });
    act(() => {
      useChatStore.setState(({ chats }) => {
        const chat = chats[tabId];
        const task = { id: 't1', kind: 'shell', state: 'running', isBackground: true } as never;
        return chat ? { chats: { ...chats, [tabId]: { ...chat, tasks: [task] } } } : {};
      });
    });
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(row('手動核准'));
    expect(asked()).toEqual([expect.objectContaining({ kind: 'setMode', mode: 'default' })]);
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });
});

it('says a switch failed without sending anybody to a terminal', async () => {
  refusal = { code: 'internal', message: 'no', params: {} };
  const { user } = renderWithProviders(<Picker />);
  await open(user);
  await user.click(row('自動接受編輯'));
  expect(await screen.findByText('無法切換模式，請稍後再試。')).toBeVisible();
  expect(screen.queryByText(/終端機/)).toBeNull();
});
