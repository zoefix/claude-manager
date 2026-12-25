// Test support: a chat tab with either agent and its conversation, opened from a log the test
// writes, so that what a view shows of one can be held against the other. A test that imports
// this mocks `@/features/terminal/terminalRegistry`. Only tests import this.
import { act } from '@testing-library/react';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatDesktop } from '@/gen/proto';
import type { ChatHost, Provider } from '@/ipc/types';
import type { ChatState } from '../chatModel';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { saidProvider } from '../provider';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost } from './daemonTestKit';
import { CONTROLS, chatRef, DaemonLog, INSTANCE } from './fixtures/daemonLog';
import { DESKTOP } from './fixtures/desktopFrame';

export const FOLDER = '/work';

/** What each says of a conversation that just opened. */
const FIRST: Record<Provider, Partial<typeof CONTROLS>> = {
  claude: {},
  codex: {
    modes: ['default', 'acceptEdits', 'plan', 'bypass'],
    model: 'gpt-lab',
    models: [
      { id: 'gpt-lab', label: 'GPT Lab' },
      { id: 'gpt-lab-mini', label: 'GPT Lab mini' },
    ],
    effort: 'medium',
    efforts: ['low', 'medium', 'high'],
  },
};

export interface AgentTab {
  id: string;
  fake: FakeChatClient;
  log: DaemonLog;
  chat(): ChatState;
  /** What the daemon says next: the change the test makes to the log. */
  says(change: (log: DaemonLog) => void): void;
  /** The desktop's frame, with `parts` in it. */
  shows(parts: Partial<ChatDesktop>): void;
  /** What went to the daemon as `chat.command`. */
  sent(): readonly Record<string, unknown>[];
}

const opened: string[] = [];

/** A tab with `provider` whose conversation is open and idle, or as `before` left its log. */
export async function openAgentTab(
  provider: Provider,
  options: Partial<TerminalTab> = {},
  before?: (log: DaemonLog) => void,
): Promise<AgentTab> {
  const fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.command', () => ({ outcome: 'done' }));
  const said = saidProvider(provider);
  const { openTab, updateTab } = useTerminalStore.getState();
  const id = openTab(4, 'claude', FOLDER, { chat: true, ...said, ...options });
  opened.push(id);
  const host: ChatHost = { ...freshHost('h1', INSTANCE), ...said };
  const log = new DaemonLog();
  log.controls = { ...CONTROLS, ...FIRST[provider] };
  before?.(log);
  await act(async () => {
    await startDaemonTab(id, fake as never, host, {});
    updateTab(id, { phase: 'ready' });
    fake.watch.watching('main:tab').push('opened', { ...log.opened(), ...said });
  });
  const push = (frame: 'events' | 'desktop', value: unknown) =>
    act(() => void fake.watch.push(frame, value));
  return {
    id,
    fake,
    log,
    chat: () => useChatStore.getState().chats[id] as ChatState,
    says(change) {
      change(log);
      push('events', log.batch());
    },
    shows: (parts) => push('desktop', { ...DESKTOP, ...parts }),
    sent: () =>
      fake
        .sent('chat.command')
        .map((command) => (command as { action: Record<string, unknown> }).action),
  };
}

/** After each test: the tabs it opened are gone, with all that was held of them. */
export function closeAgentTabs(): void {
  for (const id of opened.splice(0)) {
    forgetChat(id);
    releaseChatHost(id);
    useTerminalStore.getState().closeTab(id);
  }
  useChatStore.setState({ chats: {}, viewers: {} });
}
