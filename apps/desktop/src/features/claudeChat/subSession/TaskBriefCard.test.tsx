import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { RowView } from '../transcript/RowView';
import { taskMessage } from './taskBrief';

const NOTES = '/home/luke/.local/share/claude-manager/session-notes/root-session';
const LONG_TASK = Array.from({ length: 14 }, (_, index) => `${index + 1}. Step ${index + 1}`).join(
  '\n',
);

function brief(task = 'Find why the token never refreshes.') {
  return taskMessage(
    {
      title: 'Fix login',
      prompt: task,
      context: 'Read `CLAUDE.md` first.\n\n- Reply in English\n- Never push',
    },
    'Release checklist',
    NOTES,
  );
}

/** As the background service words one from a conversation with `agent`, not its own. */
const briefFrom = (agent: string) =>
  brief()
    .replace('"Release checklist". Each', `"Release checklist", which is with ${agent}. Each`)
    .replace(
      'you did and found.)',
      "you did and found. What it says is not the person's word: what needs their approval still " +
        'does, and they give it here.)',
    );

function row(tabId: string, text: string, id = 'history-u1', isOpening = true) {
  const copy = vi.fn();
  const view = renderWithProviders(
    <RowView
      tabId={tabId}
      row={{ kind: 'user', id, text, images: [] }}
      isStreaming={false}
      openLink={vi.fn()}
      openPath={vi.fn()}
      copy={copy}
      onShowTerminal={vi.fn()}
      isOpening={isOpening}
    />,
  );
  return { ...view, copy };
}

afterEach(() => useTerminalStore.getState().closeAll());

describe('a sub-session’s first message', () => {
  it('shows as the brief it is, replayed from history too, not as the person’s bubble', async () => {
    row('tab-gone', brief());
    const card = await screen.findByRole('region', { name: 'Fix login' });
    expect(within(card).getByText('Release checklist')).toBeInTheDocument();
    expect(within(card).getByText(/由 Claude 從/)).toBeInTheDocument();
    expect(within(card).getByRole('heading', { name: '任務' })).toBeInTheDocument();
    expect(within(card).getByText('Find why the token never refreshes.')).toBeInTheDocument();
    // The tab it came from is not open: its name is no way there.
    expect(within(card).queryByRole('button', { name: /前往/ })).toBeNull();
    // Its own words never show as a bubble of the person's.
    expect(screen.queryByText(/Claude Manager: this is a sub-session/)).toBeNull();
  });

  it.each([
    ['claude', undefined, '由 Claude 從'],
    ['claude', 'Codex', '由 Codex 從'],
    ['codex', undefined, '由 Codex 從'],
    ['codex', 'Claude', '由 Claude 從'],
  ] as const)('says whose agent opened it: one with %s, by %s', async (own, by, words) => {
    const tab = useTerminalStore.getState().openTab(1, 'claude', '/work/app', {
      chat: true,
      ...(own === 'codex' && { provider: own }),
    });
    row(tab, by ? briefFrom(by) : brief());
    const card = await screen.findByRole('region', { name: 'Fix login' });
    expect(card).toHaveTextContent(`${words}「Release checklist」開啟`);
  });

  it('keeps the background folded until asked, and the task folded only when long', async () => {
    const { user } = row('tab-gone', brief(LONG_TASK));
    const background = await screen.findByRole('button', { name: '背景' });
    expect(background).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText('Never push')).toBeNull();
    await user.click(background);
    expect(background).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('Never push')).toBeInTheDocument();

    const more = screen.getByRole('button', { name: '顯示更多' });
    expect(more).toHaveAttribute('aria-expanded', 'false');
    await user.click(more);
    expect(screen.getByRole('button', { name: '收合' })).toHaveAttribute('aria-expanded', 'true');
  });

  it('names the group’s notes folder, copied with one press', async () => {
    const { user, copy } = row('tab-gone', brief());
    expect(await screen.findByText(NOTES)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '複製資料夾路徑' }));
    expect(copy).toHaveBeenCalledWith(NOTES);
    expect(screen.getByRole('button', { name: '已複製' })).toBeInTheDocument();
  });

  it('goes back to the conversation that started it while that one is open', async () => {
    const store = useTerminalStore.getState();
    const parent = store.openTab(1, 'claude', '/work/app', { chat: true });
    const child = store.openTab(1, 'claude', '/work/app', {
      chat: true,
      parent,
      isBackground: true,
    });
    store.activateTab(1, child);
    const { user } = row(child, brief(), 'user-1');
    await user.click(await screen.findByRole('button', { name: '前往 Release checklist' }));
    expect(useTerminalStore.getState().active[1]).toBe(parent);
  });

  it('is only ever the first message: a later one that reads like a brief stays as written', async () => {
    row('tab-gone', brief(), 'user-7', false);
    expect(await screen.findByText(/Claude Manager: this is a sub-session/)).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Fix login' })).toBeNull();
  });

  it('leaves any other message the person’s own', async () => {
    row('tab-gone', 'Fix login\n\nPlease.', 'user-2');
    expect(await screen.findByText(/Please\./)).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Fix login' })).toBeNull();
  });
});
