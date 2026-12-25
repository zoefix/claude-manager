// What a start card the daemon answered leaves in the conversation, read from the card alone: the
// row as the projection makes it from the contract's card, drawn as the transcript draws it.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { CardAsk, CardState, ItemBody } from '@/gen/proto';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import type { MockEngineCase } from '@/ipc/mock/engines';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { patchChat, showChat } from '../chatTestKit';
import { saidProvider } from '../provider';
import { ReadOnlyContext } from '../stopped/readOnly';
import { RowView } from '../transcript/RowView';
import { applyViewerInput } from '../viewer/chatViewer';
import { projectDaemonChat } from '../viewer/daemonProjection';
import { createDaemonChat } from '../viewer/daemonState';
import { chatRef, DaemonLog } from '../viewer/fixtures/daemonLog';
import { WORDS } from '../viewer/fixtures/desktopFrame';
import { activateView, INITIAL_VIEW } from '../viewer/viewState';
import { SessionRecord } from './SessionRecord';
import { REPORT_HEAD } from './subSessionModel';
import { noteAdopting, useSubSessionStore } from './subSessionStore';

const SESSION = '7c9e6679-7425-40de-944b-e07fc1f90ae7';
const ASK = { kind: 'subSession', title: 'Docs', prompt: 'Write the docs.' } as const;

/** The row the daemon's item reads as in the conversation. */
function rowOf(body: ItemBody): ChatItem {
  const log = new DaemonLog();
  log.add('request-r1', body);
  const state = createDaemonChat(chatRef(), activateView(INITIAL_VIEW));
  const viewer = applyViewerInput(state.viewer, { kind: 'opened', opened: log.opened() }).viewer;
  const [row] = projectDaemonChat({ ...state, viewer }, WORDS).items;
  if (!row) throw new Error('no row');
  return row;
}

function answered(ask: Partial<Extract<CardAsk, { kind: 'subSession' }>>, isStarted: boolean) {
  const state: CardState = {
    state: 'answered',
    answer: { kind: 'subSession', isStarted },
    by: 'unknown',
    at: '2026-12-05T00:00:00Z',
  };
  return rowOf({ kind: 'card', ask: { ...ASK, ...ask }, state });
}

function draw(
  tabId: string,
  row: ChatItem,
  { isReadOnly = false, connection }: { isReadOnly?: boolean; connection?: MockConnection } = {},
) {
  return renderWithProviders(
    <ReadOnlyContext.Provider value={isReadOnly}>
      <RowView
        tabId={tabId}
        row={row}
        isStreaming={false}
        openLink={vi.fn()}
        openPath={vi.fn()}
        copy={vi.fn()}
        onShowTerminal={vi.fn()}
      />
    </ReadOnlyContext.Provider>,
    { connection },
  );
}

const terminal = () => useTerminalStore.getState();
const tabWith = (provider: Provider, slot = 1) =>
  terminal().openTab(slot, 'claude', '/Users/me/app', { chat: true, ...saidProvider(provider) });
let parent = '';

beforeEach(() => {
  parent = terminal().openTab(1, 'claude', '/Users/me/app', { chat: true });
});

afterEach(() => {
  terminal().closeAll();
  useChatStore.setState({ chats: {} });
  useSubSessionStore.setState({ links: {}, titles: {}, adopting: {} });
});

describe('the line a start card leaves', () => {
  it('names one that started and opens its tab, found by its session, till the tab closes', async () => {
    const child = terminal().openTab(1, 'claude', '/Users/me/app', {
      chat: true,
      parent,
      isBackground: true,
      resume: SESSION,
    });
    const { user } = draw(parent, answered({ session: SESSION }, true));
    expect(await screen.findByText(/已開始子對話/)).toHaveTextContent('Docs');
    await user.click(screen.getByRole('button', { name: '開啟子對話 Docs' }));
    expect(terminal().active[1]).toBe(child);
    act(() => terminal().closeTab(child));
    expect(await screen.findByText('已關閉')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '開啟子對話 Docs' })).toBeNull();
  });

  it('says that one is being started, with nothing to press, until it has a session', async () => {
    const { unmount } = draw(tabWith('codex'), answered({ provider: 'claude' }, true));
    const line = await screen.findByText(/正在開始子對話/);
    expect(line.textContent).toBe('正在開始子對話 Docs… 交給 Claude');
    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.queryByText('已關閉')).toBeNull();
    unmount();
    // The person skipped it: no start is on its way.
    draw(parent, answered({}, false));
    expect(await screen.findByText(/已略過子對話/)).toBeInTheDocument();
  });

  it('says nothing of the tab while it is being opened', async () => {
    noteAdopting(SESSION, true);
    draw(parent, answered({ session: SESSION }, true));
    expect(await screen.findByText(/已開始子對話/)).toBeInTheDocument();
    expect(screen.queryByText('已關閉')).toBeNull();
    act(() => noteAdopting(SESSION, false));
    expect(await screen.findByText('已關閉')).toBeInTheDocument();
  });

  it('says that one waits for the person until its terminal has their answer', async () => {
    const tab = tabWith('codex');
    const child = terminal().openTab(1, 'claude', '/Users/me/app', {
      chat: true,
      parent: tab,
      isBackground: true,
      resume: SESSION,
    });
    const startPrompt = { title: 'Is this a project you created or one you trust?' };
    showChat(child, { sessionId: SESSION, phase: 'starting', pane: 'terminal', startPrompt });
    const { user } = draw(tab, answered({ provider: 'claude', session: SESSION }, true));
    const line = await screen.findByText(/子對話/);
    expect(line.textContent).toBe(
      '子對話 Docs 在等你 交給 Claude · 打開它，在終端機裡回答要不要信任這個資料夾，答完它會自己開始。',
    );
    await user.click(screen.getByRole('button', { name: '開啟子對話 Docs' }));
    expect(terminal().active[1]).toBe(child);
    act(() => patchChat(child, { phase: 'active', pane: 'chat', startPrompt: null }));
    expect(line.textContent).toBe('已開始子對話 Docs 交給 Claude');
    expect(screen.getByRole('button', { name: '開啟子對話 Docs' })).toBeInTheDocument();
    // What its terminal asks may be nothing this app can read.
    act(() => patchChat(child, { phase: 'starting', startPrompt: { title: '' } }));
    expect(line.textContent).toBe(
      '子對話 Docs 在等你 交給 Claude · 它停在終端機裡，還沒有開始。打開它，看看終端機裡問了什麼。',
    );
  });

  it('says why one could not start, Start pressed or not, and that one was skipped', async () => {
    const { unmount } = draw(parent, answered({ refusal: 'limit' }, true));
    expect(await screen.findByText(/無法開始子對話/)).toHaveTextContent(
      '這段對話開著的子對話已達上限',
    );
    unmount();
    const newer = draw(parent, answered({ refusal: 'unknown' }, false));
    expect(await screen.findByText(/無法開始子對話/)).not.toHaveTextContent('·');
    newer.unmount();
    const full = draw(parent, answered({ refusal: 'chatLimit', limit: 32 }, true));
    expect(await screen.findByText(/無法開始子對話/)).toHaveTextContent(
      '同時進行的對話已達上限：最多 32 個，已經結束的不算在內。關掉幾個不再需要、還在進行的對話分頁，就能開新的。',
    );
    full.unmount();
    draw(parent, answered({}, false));
    expect(await screen.findByText(/已略過子對話/)).toHaveTextContent('Docs');
  });

  it('names the agent a refusal is about, and when that one has room again', async () => {
    const said = async (ask: Parameters<typeof answered>[0]) => {
      const { unmount } = draw(parent, answered(ask, true));
      const words = (await screen.findByText(/無法開始子對話/)).textContent;
      unmount();
      return words;
    };
    const other = { provider: 'codex' } as const;
    expect(await said({ ...other, refusal: 'signedOut' })).toContain('這個帳號的 Codex 還沒登入。');
    expect(await said({ ...other, refusal: 'notInstalled' })).toContain(
      '這個帳號的 Codex 還沒安裝好。',
    );
    expect(await said({ ...other, refusal: 'nearLimit' })).toContain('Codex 的用量快到上限了。');
    const resetsAt = '2099-12-26T04:30:00Z';
    expect(await said({ ...other, refusal: 'nearLimit', resetsAt })).toMatch(
      /Codex 的用量快到上限了，.+ 恢復。/,
    );
    // One that names none is about this conversation's own.
    expect(await said({ refusal: 'serverFailed' })).toContain('這個帳號的 Claude 沒能啟動。');
  });

  it.each([
    ['claude', 'codex', '交給 Codex'],
    ['codex', 'claude', '交給 Claude'],
  ] as const)('says whom it was handed to, started or not: %s to %s', async (own, other, words) => {
    const tab = tabWith(own);
    const reads = async (ask: Parameters<typeof answered>[0], isStarted: boolean) => {
      const { unmount } = draw(tab, answered(ask, isStarted));
      const line = (await screen.findByText(/子對話/)).textContent;
      unmount();
      return line;
    };
    expect(await reads({ provider: other, session: SESSION }, true)).toBe(
      `已開始子對話 Docs ${words}`,
    );
    expect(await reads({ provider: other, refusal: 'folder' }, true)).toMatch(
      new RegExp(`^無法開始子對話 Docs ${words} · `),
    );
    expect(await reads({ provider: other }, false)).toBe(`已略過子對話 Docs ${words}`);
    // One with the conversation's own agent says nothing of it, named on the card or not.
    for (const same of [{}, { provider: own }]) {
      expect(await reads({ ...same, session: SESSION }, true)).toBe('已開始子對話 Docs');
    }
  });

  it('says of asking too often who asked, not whom for', async () => {
    draw(tabWith('codex'), answered({ provider: 'claude', refusal: 'rate' }, true));
    expect(await screen.findByText(/無法開始子對話/)).toHaveTextContent(
      'Codex 在這幾分鐘內要求開的子對話太多了。',
    );
  });

  describe('where the agent is not signed in', () => {
    const signedOut = (provider?: Provider) =>
      answered({ refusal: 'signedOut', ...(provider && { provider }) }, true);
    /** An account whose Codex and Claude stand as named. */
    function account(codex: MockCodexCase, claude: MockEngineCase = 'cliOnly') {
      const connection = createMockConnection({ live: false, latency: 0 });
      connection.scenarios.engines(2, claude);
      connection.scenarios.codex.play(2, codex);
      return connection;
    }

    it('leads to the sign-in of that agent', async () => {
      const { user, unmount } = draw(tabWith('claude', 2), signedOut('codex'), {
        connection: account('signedOut'),
      });
      await user.click(await screen.findByRole('button', { name: '登入 Codex' }));
      expect(await screen.findByRole('dialog', { name: /的 Codex$/ })).toBeInTheDocument();
      unmount();

      const other = draw(tabWith('codex', 2), signedOut('claude'), {
        connection: account('signedIn', 'nobody'),
      });
      await other.user.click(await screen.findByRole('button', { name: '登入 Claude' }));
      const sheet = within(await screen.findByRole('dialog'));
      expect(sheet.getByRole('heading', { name: '登入 CLI' })).toBeInTheDocument();
      other.unmount();
    });

    it('is the way of its own agent where the card names none', async () => {
      draw(tabWith('codex', 2), signedOut(), { connection: account('ended') });
      expect(await screen.findByRole('button', { name: '登入 Codex' })).toBeInTheDocument();
    });

    it('has no way there once somebody signed in, or where the conversation is only read', async () => {
      const { queryClient, unmount } = draw(tabWith('claude', 2), signedOut('codex'), {
        connection: account('signedIn', 'nobody'),
      });
      expect(await screen.findByText(/無法開始子對話/)).toHaveTextContent('Codex 還沒登入');
      await waitFor(() => expect(queryClient.isFetching()).toBe(0));
      expect(screen.queryByRole('button', { name: /登入/ })).toBeNull();
      unmount();

      const read = draw(tabWith('claude', 2), signedOut('codex'), {
        connection: account('signedOut'),
        isReadOnly: true,
      });
      expect(await screen.findByText(/無法開始子對話/)).toBeInTheDocument();
      await waitFor(() => expect(read.queryClient.isFetching()).toBe(0));
      expect(screen.queryByRole('button', { name: /登入/ })).toBeNull();
    });
  });

  it('leaves no line while it waits, nor once the turn stopped', () => {
    for (const state of [{ state: 'pending' }, { state: 'cancelled' }] as const) {
      const row = rowOf({ kind: 'card', ask: ASK, state });
      if (row.kind !== 'request') throw new Error('not a card');
      const { container, unmount } = renderWithProviders(
        <SessionRecord tabId={parent} item={row} />,
      );
      expect(container).toBeEmptyDOMElement();
      unmount();
    }
  });
});

describe('a report the daemon passes on', () => {
  it('reads as a report, not as the person’s words, with a way to the sub-session it names', async () => {
    const child = terminal().openTab(1, 'claude', '/Users/me/app', {
      chat: true,
      parent,
      isBackground: true,
      resume: SESSION,
    });
    const text = `${REPORT_HEAD}\n\n"Docs" (id ${SESSION}) finished a turn. Its last reply:\n> Done.`;
    const row = rowOf({ kind: 'user', text, images: [], fromQueue: false, isReport: true });
    expect(row).toMatchObject({ kind: 'user', isReport: true });
    const { user } = draw(parent, row);
    expect(await screen.findByText('子對話回報')).toBeInTheDocument();
    expect(screen.getByText(/Its last reply/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /^開啟/ }));
    expect(terminal().active[1]).toBe(child);
  });
});
