// The subagents of a conversation with Codex in the tasks panel: what each was told, by the call
// that started it, and nothing said of a command line that there is none of.
import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DesktopTask } from '@/gen/proto';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { TasksPanel } from './TasksPanel';
import { updateTasksPanel } from './tasksPanelStore';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const AT = '2026-12-20T08:00:00Z';
const TOLD = 'Find what renews the token\n\nOnly look, change nothing.';
const TOLD_NEXT = 'Do the tests cover it?';

const task = (id: string, title: string, over: Partial<DesktopTask> = {}): DesktopTask => ({
  id,
  kind: 'agent',
  title,
  detail: '',
  command: '',
  state: 'done',
  isBackground: true,
  startedAt: AT,
  endedAt: '2026-12-20T08:00:12Z',
  cliId: `thread-${id}`,
  steps: [],
  stepCount: 0,
  summary: '',
  result: 'Done.',
  isHandedBack: false,
  ...over,
});

const started = (id: string, input: unknown): DesktopTask['steps'][number] => ({
  id,
  tool: 'Agent',
  input,
  state: 'done',
  output: '',
  startedAt: AT,
  isBlocked: false,
});

/** The panel with `tasks` open, of a tab in which the call `c1` started a subagent with `input`. */
async function panel(provider: Provider, input: unknown, tasks: DesktopTask[]) {
  const tab = await openAgentTab(provider);
  tab.says((log) =>
    log.add('c1', {
      kind: 'tool',
      call: 'c1',
      name: 'Agent',
      category: 'agent',
      group: 'c1',
      state: 'done',
      isBlocked: false,
      input,
    }),
  );
  tab.shows({ tasks });
  updateTasksPanel(tab.id, (was) => ({
    ...was,
    isOpen: true,
    expanded: tasks.map(({ id }) => id),
  }));
  renderWithProviders(<TasksPanel tabId={tab.id} onClosed={() => {}} />);
  await screen.findAllByRole('listitem');
  return (title: RegExp) =>
    within(screen.getByRole('button', { name: title }).closest('li') as HTMLElement);
}

afterEach(closeAgentTabs);

describe('a subagent of Codex in the panel', () => {
  it('says what it was told, and one that it started by itself what that was told', async () => {
    const card = await panel('codex', { description: 'Find what renews the token', prompt: TOLD }, [
      task('c1', 'Find what renews the token', {
        steps: [started('s1', { description: TOLD_NEXT, prompt: TOLD_NEXT })],
      }),
      task('s1', TOLD_NEXT, { parent: 'thread-c1' }),
    ]);
    const first = card(/^Find what renews the token/);
    expect(first.getAllByText('交辦內容')[0]).toBeInTheDocument();
    expect(first.getByText(/Only look, change nothing/)).toBeInTheDocument();
    const boxes = screen.getAllByText('交辦內容').map((label) => label.parentElement?.textContent);
    expect(boxes).toEqual([`交辦內容${TOLD}`, `交辦內容${TOLD_NEXT}`]);
  });

  it('says nothing of it where nobody tells, and calls the ones it started what they are', async () => {
    const card = await panel('codex', { description: 'counter' }, [
      task('c1', 'counter', { steps: [started('s1', { description: 'tests' })] }),
      task('s1', 'tests', { parent: 'thread-c1' }),
    ]);
    expect(screen.queryByText('交辦內容')).toBeNull();
    expect(card(/^counter/).getByRole('button', { name: /^子代理：tests/ })).toBeInTheDocument();
  });

  it('names no command line where there is nothing more to show', async () => {
    await panel('codex', { description: 'counter' }, [task('c1', 'counter', { result: '' })]);
    expect(await screen.findByText('沒有其他內容。')).toBeInTheDocument();
    expect(document.body).not.toHaveTextContent('CLI');
  });
});

describe('a subagent of Claude in the panel', () => {
  it('stays as it was', async () => {
    await panel('claude', { description: 'Look', prompt: TOLD }, [
      task('c1', 'Look', { result: '' }),
    ]);
    expect(await screen.findByText('CLI 沒有提供其他內容。')).toBeInTheDocument();
    expect(screen.queryByText('交辦內容')).toBeNull();
    expect(screen.queryByText(/Only look, change nothing/)).toBeNull();
  });
});
