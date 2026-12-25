// Where a listed conversation started is asked and said only of those that accounts share: each
// account has its own with Codex, and the daemon knows of no other place for one.
import { screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { NO_HISTORY, useHistoryStore } from './historyStore';
import { RecentSessions } from './RecentSessions';

const WITH_CLAUDE = '11111111-2222-4333-8444-555555555555';
const WITH_CODEX = '22222222-2222-4333-8444-555555555555';

/** A tab of an account that shares its conversations, whose first page has `id` among its own. */
function listing(provider: Provider, id: string): string {
  const { openTab } = useTerminalStore.getState();
  const tab = openTab(2, 'claude', '/Users/me/app', { chat: true, provider });
  const session = { id, title: provider, prompt: '', updatedAt: 1, isHeadless: false };
  const history = { ...NO_HISTORY, listState: 'ready' as const, sessions: [session] };
  useHistoryStore.getState().update(tab, () => history);
  return tab;
}

afterEach(() => {
  useTerminalStore.getState().closeAll();
  useHistoryStore.setState({ tabs: {} });
});

describe('where a recent conversation started', () => {
  it('is said of one with Claude, and not asked of one with Codex', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const tabs = [listing('codex', WITH_CODEX), listing('claude', WITH_CLAUDE)];
    renderWithProviders(
      tabs.map((tab) => <RecentSessions key={tab} tabId={tab} />),
      { connection },
    );
    const shared = await screen.findByRole('button', { name: /^claude/ });
    await waitFor(() => expect(shared).toHaveTextContent('來自 Mac'));
    expect(screen.getByRole('button', { name: /^codex/ })).not.toHaveTextContent('來自');
    const asked = call.mock.calls.filter(([method]) => method === 'conversations.origins');
    expect(asked.map(([, params]) => params)).toEqual([{ sessions: [WITH_CLAUDE] }]);
  });
});
