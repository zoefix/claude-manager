// What a conversation with Codex can do here and what it cannot, held against one with Claude: for
// what it cannot there is nothing to press.
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { queryKeys } from '@/ipc/queryKeys';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from './ChatView';
import { type AgentTab, closeAgentTabs, openAgentTab } from './viewer/agentTabKit';
import { CLI } from './viewer/fixtures/desktopFrame';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const AGENTS = [
  { provider: 'claude', name: 'Claude' },
  { provider: 'codex', name: 'Codex' },
] as const satisfies readonly { provider: Provider; name: string }[];

const box = () => screen.getByRole('textbox');

async function view(tab: AgentTab, name: string) {
  const { queryClient } = renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
  const chat = await screen.findByRole('region', { name: `${name} 對話` });
  // What the account offers is known by now.
  await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
  return { chat };
}

/** Two turns that are over. */
function talk(tab: AgentTab): void {
  tab.says((log) => {
    for (const turn of ['1', '2']) {
      const said = `ask ${turn}`;
      log.add(`p${turn}`, {
        kind: 'user',
        text: said,
        images: [],
        fromQueue: false,
        ref: `ref-${turn}`,
      });
      log.add(`a${turn}`, { kind: 'assistant', text: `answer ${turn}`, isStreaming: false });
      log.add(`e${turn}`, { kind: 'turnEnd', reason: 'done', files: [], durationMs: 1000 });
    }
  });
}

afterEach(closeAgentTabs);

describe.each(AGENTS)('with $name', ({ provider, name }) => {
  const isClaude = provider === 'claude';

  it('goes back to a message, and on in a copy from one', async () => {
    const tab = await openAgentTab(provider);
    talk(tab);
    // Which program runs, as the daemon says of Claude Code alone.
    tab.shows(isClaude ? { cli: CLI } : {});
    const { chat } = await view(tab, name);
    await within(chat).findByText('answer 2');
    expect(within(chat).getAllByRole('button', { name: '複製' }).length).toBeGreaterThan(1);
    for (const action of ['編輯後重送', '倒回到這裡', '從這裡分出新對話']) {
      expect(within(chat).getAllByRole('button', { name: action }).length).toBeGreaterThan(0);
    }
  });

  it('↑ brings back what was sent to the same agent', async () => {
    const tab = await openAgentTab(provider);
    tab.fake.answer('chat.promptHistory', () => ({ prompts: ['from the terminal'] }));
    talk(tab);
    tab.says((log) => {
      log.add('r', {
        kind: 'user',
        text: 'a report',
        images: [],
        fromQueue: false,
        isReport: true,
      });
    });
    await view(tab, name);
    const up = () => fireEvent.keyDown(box(), { key: 'ArrowUp' });
    act(() => void up());
    await waitFor(() => expect(box()).toHaveValue(isClaude ? 'from the terminal' : 'ask 2'));
    expect(tab.fake.sent('chat.promptHistory')).toHaveLength(isClaude ? 1 : 0);
    if (isClaude) return;
    act(() => void up());
    expect(box()).toHaveValue('ask 1');
    act(() => void up());
    expect(box()).toHaveValue('ask 1');
    for (const expected of ['ask 2', '']) {
      act(() => void fireEvent.keyDown(box(), { key: 'ArrowDown' }));
      expect(box()).toHaveValue(expected);
    }
  });
});
