import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { resetChatHosts } from '@/features/terminal/chatHosts';
import { fakeClient, type Stream, targetOf } from '@/features/terminal/heldTestKit';
import {
  disposeTerminal,
  mountTerminal,
  reattachTerminal,
} from '@/features/terminal/terminalRegistry';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { LANGUAGES } from '@/i18n';
import { resources } from '@/i18n/resources';
import type { ChatHost } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { forgetHost, takeHost } from './phoneTerminalStore';
import { TerminalFitBanner } from './TerminalFitBanner';

vi.mock('@xterm/xterm', async () => ({
  Terminal: (await import('@/features/terminal/heldTestKit')).FakeTerminal,
}));
vi.mock('@xterm/addon-fit', async () => ({
  FitAddon: (await import('@/features/terminal/heldTestKit')).FakeFit,
}));
vi.mock('@xterm/addon-search', () => ({ SearchAddon: class {} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
vi.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss() {}
  },
}));

const HOST = 'h1';
const PHONE = { phone: 'p1', name: '工作用 iPhone' };
const MESSAGE = '手機正在使用這個終端機，寬度跟著手機';
let opened: string[] = [];

function host(withFit: boolean): ChatHost {
  return {
    id: HOST,
    instance: 'work',
    cwd: '/Users/me/app',
    record: {},
    revision: 1,
    appVersion: '0.1.60',
    state: { kind: 'live' },
    terminal: null,
    bridge: null,
    engine: 'daemon',
    chat: null,
    phoneTerminals: [PHONE],
    ...(withFit ? { terminalFit: { phone: PHONE.phone, cols: 46, rows: 32 } } : {}),
  };
}

/** A terminal on screen in a 100×30 pane watching the host's terminal live, and its stream. */
async function watched(): Promise<{ tabId: string; stream: Stream }> {
  const tabId = useTerminalStore.getState().openTab(1, 'claude', '/Users/me/app', { chat: true });
  opened.push(tabId);
  const container = document.createElement('div');
  document.body.append(container);
  mountTerminal(tabId, container, { fontSize: 13, theme: {}, screenReader: false });
  const { client, streams } = fakeClient();
  const attached = reattachTerminal(tabId, targetOf(client), HOST);
  const stream = streams.at(-1) as Stream;
  stream.handlers.onEvent({ replay: { from: 0, next: 0, snapshot: 0 } });
  stream.handlers.onEvent({ live: { next: 0 } });
  await attached;
  stream.session.resize.mockClear();
  return { tabId, stream };
}

beforeEach(() => {
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(800);
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(600);
});

afterEach(() => {
  forgetHost(HOST);
  for (const id of opened) disposeTerminal(id);
  opened = [];
  useTerminalStore.getState().closeAll();
  resetChatHosts();
});

describe('the banner over a terminal a phone has at its own width', () => {
  it('shows nothing while the phone only looks on, or nothing is there', async () => {
    takeHost(host(false));
    const { unmount } = renderWithProviders(
      <>
        <p>tab</p>
        <TerminalFitBanner host={HOST} terminal="t1" />
        <TerminalFitBanner host={null} terminal="t2" />
      </>,
    );
    expect(await screen.findByText('tab')).toBeInTheDocument();
    expect(screen.queryByRole('status')).toBeNull();
    expect(screen.queryByRole('button')).toBeNull();
    unmount();
  });

  it('says so in a status a screen reader hears, and goes once the width is back', async () => {
    takeHost(host(true));
    const { unmount } = renderWithProviders(<TerminalFitBanner host={HOST} terminal="t1" />);
    expect(await screen.findByRole('status')).toHaveTextContent(MESSAGE);
    expect(screen.getByRole('button', { name: '改回電腦寬度' })).toBeInTheDocument();
    act(() => takeHost(host(false)));
    expect(screen.queryByRole('status')).toBeNull();
    unmount();
  });

  it('is reached with the keyboard, and takes the width back: the pane’s size, then `takeSize`', async () => {
    const { tabId, stream } = await watched();
    takeHost(host(true));
    stream.session.resize.mockClear();
    const { user, unmount } = renderWithProviders(
      <TerminalFitBanner host={HOST} terminal={tabId} />,
    );
    const button = await screen.findByRole('button', { name: '改回電腦寬度' });
    await user.tab();
    expect(button).toHaveFocus();
    await user.keyboard('{Enter}');
    const { resize, takeSize } = stream.session;
    expect(resize.mock.calls).toEqual([[100, 30]]);
    expect(takeSize).toHaveBeenCalledTimes(1);
    expect(resize.mock.invocationCallOrder[0]).toBeLessThan(
      takeSize.mock.invocationCallOrder[0] ?? 0,
    );
    unmount();
  });

  it('is written in every language', () => {
    for (const language of LANGUAGES) {
      const { phones } = resources[language].translation.chat;
      expect(phones.fitWidth.trim(), language).not.toBe('');
      expect(phones.takeWidth.trim(), language).not.toBe('');
    }
  });
});
