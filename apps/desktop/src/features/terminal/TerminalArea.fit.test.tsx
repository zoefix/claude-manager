// What gives way in the card's bar where the title of its conversation has too little room.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { createMockConnection } from '@/ipc/mock';
import type { Provider } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TerminalArea } from './TerminalArea';
import { useTerminalStore } from './terminalStore';

vi.mock('./TabContent', () => ({ TabContent: () => <div data-testid="content" /> }));

const TITLE = '修正登入後 token 過期被登出的問題';

/** How many of the bar's parts have to step back before the title has its room. */
let toFold = 0;
let resized = () => {};

const bar = () => document.querySelector<HTMLElement>('.bar');

beforeEach(() => {
  toFold = 0;
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const { style, dataset } = this as HTMLElement;
    const folded = dataset.folded?.split(' ').length ?? 0;
    const isShort = style.width === 'max-content' && folded < toFold;
    return new DOMRect(0, 0, isShort ? 500 : 400, 44);
  });
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(private readonly told: () => void) {}
      observe(element: Element) {
        if (element === bar()) resized = this.told;
      }
      unobserve() {}
      disconnect() {}
    },
  );
});

afterEach(() => {
  act(() => useTerminalStore.getState().closeAll());
  useChatStore.setState({ chats: {} });
  resized = () => {};
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function narrow(count: number) {
  toFold = count;
  act(() => resized());
}

it.each([
  ['Claude', 'claude'],
  ['Codex', 'codex'],
] as const)(
  'the name of the agent goes first, then those of the views, all of them still read out: %s',
  async (name, provider: Provider) => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.codex.play(1, 'signedIn');
    const tab = useTerminalStore
      .getState()
      .openTab(1, 'claude', '/Users/me/Developer/app', { chat: true, provider });
    useTerminalStore.getState().updateTab(tab, { phase: 'ready' });
    useChatStore.setState({
      chats: { [tab]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', title: TITLE } },
    });
    const { unmount } = renderWithProviders(<TerminalArea view={sampleInstance('work')} />, {
      connection,
    });
    await screen.findByRole('heading', { level: 2, name: TITLE });
    const row = bar() as HTMLElement;
    const tag = await within(row).findByTitle(name);
    await waitFor(() => expect(within(row).queryAllByRole('button').length).toBeGreaterThan(0));
    const named = () =>
      [...within(row).queryAllByRole('button'), ...within(row).queryAllByRole('radio')].map(
        (each) => each.getAttribute('aria-label') ?? each.textContent,
      );
    const before = named();
    expect(row).not.toHaveAttribute('data-folded');
    narrow(1);
    expect(row).toHaveAttribute('data-folded', 'agent');
    narrow(2);
    expect(row).toHaveAttribute('data-folded', 'agent panes');
    expect(tag).toHaveTextContent(name);
    expect(named()).toEqual(before);
    narrow(0);
    expect(row).not.toHaveAttribute('data-folded');
    unmount();
  },
);
