import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatDesktop } from '@/gen/proto';
import { renderWithProviders } from '@/test/renderWithProviders';
import { send } from '../chatRoute';
import { forgetChat } from '../chatTabs';
import { settle } from '../viewer/daemonTestKit';
import { iso, START_MS } from '../viewer/fixtures/daemonLog';
import { openPlayedChat, type PlayedChat } from '../viewer/fixtures/playedChat';
import { TasksPanel } from './TasksPanel';
import { updateTasksPanel } from './tasksPanelStore';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const NOT_YET = '還沒有輸出。';
const UNREADABLE = '現在讀不到它的輸出。';
const BUILD: ChatDesktop['tasks'][number] = {
  id: 'call-1',
  kind: 'shell',
  title: '建置網站',
  detail: '',
  command: 'npm run build',
  state: 'running',
  isBackground: true,
  startedAt: iso(START_MS),
  cliId: 'bash_7',
  steps: [],
  stepCount: 0,
  summary: '',
  result: '',
  isHandedBack: false,
};

let chat: PlayedChat;

/** What the bridge answers each look at the command's output with, from now on. */
function answer(event: { text: string; isUnreadable?: true }) {
  const line = { type: 'event', event: { kind: 'task_output', task: 'bash_7', ...event } };
  chat.fake.answer('chat.ask', () => ({ replies: [line] }));
}

/** Looks again, as the open row does every two seconds. */
async function look() {
  await act(async () => {
    send(chat.tabId, { type: 'read_task_output', task: 'bash_7' });
    await settle();
  });
}

const shown = () => document.body.textContent ?? '';

beforeEach(async () => {
  chat = await openPlayedChat();
  chat.desktop({ tasks: [BUILD] });
  updateTasksPanel(chat.tabId, (panel) => ({ ...panel, isOpen: true, expanded: ['call-1'] }));
});

afterEach(() => {
  forgetChat(chat.tabId);
  releaseChatHost(chat.tabId);
  useTerminalStore.getState().closeTab(chat.tabId);
});

describe('an open command’s output', () => {
  it('that cannot be read is said to be so, not to be none yet', async () => {
    answer({ text: '', isUnreadable: true });
    renderWithProviders(<TasksPanel tabId={chat.tabId} onClosed={() => {}} />);
    expect(await screen.findByText(UNREADABLE)).toBeInTheDocument();
    expect(shown()).not.toContain(NOT_YET);
  });

  it('keeps what was read before, and says that it is older until it can be read again', async () => {
    answer({ text: 'step 1' });
    renderWithProviders(<TasksPanel tabId={chat.tabId} onClosed={() => {}} />);
    expect(await screen.findByText('step 1')).toBeInTheDocument();
    expect(shown()).not.toContain(UNREADABLE);

    answer({ text: '', isUnreadable: true });
    await look();
    expect(screen.getByText('step 1')).toBeInTheDocument();
    expect(screen.getByText(UNREADABLE)).toBeInTheDocument();

    answer({ text: 'step 1, step 2' });
    await look();
    expect(screen.getByText('step 1, step 2')).toBeInTheDocument();
    expect(shown()).not.toContain(UNREADABLE);
  });

  it('gives way to the last lines once the command ended, which no look had read', async () => {
    answer({ text: 'step 1 of 2' });
    renderWithProviders(<TasksPanel tabId={chat.tabId} onClosed={() => {}} />);
    expect(await screen.findByText('step 1 of 2')).toBeInTheDocument();
    answer({ text: '', isUnreadable: true });
    await look();
    act(() =>
      chat.desktop({
        tasks: [
          {
            ...BUILD,
            state: 'failed',
            endedAt: iso(START_MS + 9000),
            result: 'step 1 of 2\nstep 2 of 2: failed',
          },
        ],
      }),
    );
    expect(await screen.findByText(/step 2 of 2: failed/)).toBeInTheDocument();
    expect(shown()).not.toContain(UNREADABLE);
  });
});
