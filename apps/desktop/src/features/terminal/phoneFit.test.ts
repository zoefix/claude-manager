import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { forgetHost, takeHost } from '@/features/phoneRemote/phoneTerminalStore';
import type { ChatHost } from '@/ipc/types';
import { resetChatHosts } from './chatHosts';
import {
  type FakeTerminal,
  fakeClient,
  paneSize,
  type Stream,
  targetOf,
  terminalLog,
  terminals,
} from './heldTestKit';
import { takeSizeBack } from './phoneFit';
import { entries } from './terminalEntries';
import { disposeTerminal, fitTerminal, mountTerminal, reattachTerminal } from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

vi.mock('@xterm/xterm', async () => ({ Terminal: (await import('./heldTestKit')).FakeTerminal }));
vi.mock('@xterm/addon-fit', async () => ({ FitAddon: (await import('./heldTestKit')).FakeFit }));
vi.mock('@xterm/addon-search', () => ({ SearchAddon: class {} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
vi.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss() {}
  },
}));

const HOST = 'host-1';
const PHONE = { phone: 'p1', name: '工作用 iPhone' };
const CONFIG = { fontSize: 13, theme: {}, screenReader: false };
let opened: string[] = [];

function host(change: Partial<ChatHost> = {}): ChatHost {
  return {
    id: HOST,
    instance: 'work',
    cwd: '/Users/me/app',
    record: {},
    revision: 1,
    appVersion: '1.0.0',
    state: { kind: 'live' },
    terminal: null,
    bridge: null,
    engine: 'app',
    chat: null,
    ...change,
  };
}

/** The phone opens the host's terminal: at its own size `[cols, rows]`, or only to look. */
function phoneAt(size?: [number, number]): void {
  takeHost(
    host({
      phoneTerminals: [PHONE],
      ...(size ? { terminalFit: { phone: PHONE.phone, cols: size[0], rows: size[1] } } : {}),
    }),
  );
}

/** A chat tab's terminal on screen in a 100×30 pane, watching the host's terminal live. */
async function watched() {
  const tabId = useTerminalStore.getState().openTab(1, 'claude', '/Users/me/app', { chat: true });
  opened.push(tabId);
  const container = document.createElement('div');
  document.body.append(container);
  mountTerminal(tabId, container, CONFIG);
  const { client, streams } = fakeClient();
  const attached = reattachTerminal(tabId, targetOf(client), HOST);
  const stream = streams.at(-1) as Stream;
  stream.handlers.onEvent({ replay: { from: 0, next: 0, snapshot: 0 } });
  stream.handlers.onEvent({ live: { next: 0 } });
  await attached;
  const entry = entries.get(tabId);
  if (!entry) throw new Error('no terminal');
  stream.session.resize.mockClear();
  terminalLog.length = 0;
  return {
    tabId,
    entry,
    stream,
    session: stream.session,
    terminal: terminals.at(-1) as FakeTerminal,
  };
}

const sizeOf = (terminal: FakeTerminal) => [terminal.cols, terminal.rows];
const keydown = (key: string, init: KeyboardEventInit = {}) =>
  new KeyboardEvent('keydown', { key, cancelable: true, ...init });

beforeEach(() => {
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(800);
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(600);
  terminalLog.length = 0;
});

afterEach(() => {
  forgetHost(HOST);
  for (const id of opened) disposeTerminal(id);
  opened = [];
  useTerminalStore.getState().closeAll();
  resetChatHosts();
  Object.assign(paneSize, { cols: 100, rows: 30 });
  document.body.replaceChildren();
});

describe('a held terminal a phone has at its own size', () => {
  it('takes the phone’s size, centred, and only tells the daemon the pane’s', async () => {
    const { entry, session, terminal } = await watched();
    phoneAt([46, 32]);
    expect(sizeOf(terminal)).toEqual([46, 32]);
    expect(entry.element).toHaveAttribute('data-phone-sized');
    expect(session.resize.mock.calls).toEqual([[100, 30]]);
  });

  it('never tells the daemon back a size the daemon gave it', async () => {
    const { stream, session, terminal } = await watched();
    phoneAt([46, 32]);
    session.resize.mockClear();
    // The phone turned sideways: the daemon resized the program and says so.
    stream.handlers.onEvent({ resize: { cols: 90, rows: 20 } });
    phoneAt([90, 20]);
    expect(sizeOf(terminal)).toEqual([90, 20]);
    expect(session.resize).not.toHaveBeenCalled();
  });

  it('does not fit itself to a resized pane, and tells the pane’s new size once', async () => {
    const { tabId, session, terminal } = await watched();
    phoneAt([46, 32]);
    session.resize.mockClear();
    Object.assign(paneSize, { cols: 90, rows: 28 });
    fitTerminal(tabId);
    fitTerminal(tabId);
    expect(sizeOf(terminal)).toEqual([46, 32]);
    expect(session.resize.mock.calls).toEqual([[90, 28]]);
  });

  it('takes the size back from the banner: the pane’s size goes first, then `takeSize`', async () => {
    const { tabId, session } = await watched();
    phoneAt([46, 32]);
    session.resize.mockClear();
    takeSizeBack(tabId);
    expect(session.resize.mock.calls).toEqual([[100, 30]]);
    expect(session.takeSize).toHaveBeenCalledTimes(1);
    expect(session.resize.mock.invocationCallOrder[0]).toBeLessThan(
      session.takeSize.mock.invocationCallOrder[0] ?? 0,
    );
  });

  it('fits its pane again once no phone has the size', async () => {
    const { entry, session, terminal } = await watched();
    phoneAt([46, 32]);
    session.resize.mockClear();
    phoneAt();
    expect(sizeOf(terminal)).toEqual([100, 30]);
    expect(entry.element).not.toHaveAttribute('data-phone-sized');
    expect(session.resize.mock.calls).toEqual([[100, 30]]);
  });
});

describe('a size the daemon gives a terminal the window has', () => {
  it('is taken, and not told back as the pane’s own', async () => {
    const { stream, session, terminal } = await watched();
    stream.handlers.onEvent({ resize: { cols: 120, rows: 40 } });
    expect(sizeOf(terminal)).toEqual([120, 40]);
    expect(session.resize).not.toHaveBeenCalled();
  });
});

describe('typing in a terminal a phone is at', () => {
  it('takes the size back before the key reaches the program, which still gets it', async () => {
    const { session, terminal } = await watched();
    phoneAt([46, 32]);
    expect(terminal.keyHandler?.(keydown('a'))).toBe(true);
    // xterm sends the key on.
    terminal.input('a');
    expect(session.takeSize).toHaveBeenCalledTimes(1);
    expect(session.write).toHaveBeenCalledExactlyOnceWith('a');
    expect(session.takeSize.mock.invocationCallOrder[0]).toBeLessThan(
      session.write.mock.invocationCallOrder[0] ?? 0,
    );
  });

  it('leaves it with the phone for mouse and focus reports, and the terminal’s own answers', async () => {
    const { session, terminal } = await watched();
    phoneAt([46, 32]);
    for (const report of ['\x1b[<35;12;7M', '\x1b[<64;23;16M', '\x1b[I', '\x1b[O', '\x1b[?1;2c']) {
      terminal.input(report);
    }
    expect(session.write).toHaveBeenCalledTimes(5);
    expect(session.takeSize).not.toHaveBeenCalled();
  });

  it('leaves it for a modifier alone, a shortcut, a key still composing', async () => {
    const { terminal, session } = await watched();
    phoneAt([46, 32]);
    terminal.keyHandler?.(keydown('Shift', { shiftKey: true }));
    terminal.keyHandler?.(keydown('t', { metaKey: true }));
    terminal.keyHandler?.(keydown('Process', { isComposing: true }));
    terminal.keyHandler?.(new KeyboardEvent('keyup', { key: 'a' }));
    expect(session.takeSize).not.toHaveBeenCalled();
  });

  it('takes it back before a paste, or what an input method commits', async () => {
    const { entry, session } = await watched();
    phoneAt([46, 32]);
    entry.element.dispatchEvent(new Event('paste', { bubbles: true, cancelable: true }));
    expect(session.takeSize).toHaveBeenCalledTimes(1);
    entry.element.dispatchEvent(new Event('compositionend', { bubbles: true }));
    expect(session.takeSize).toHaveBeenCalledTimes(2);
  });

  it('only says so while the window has the size and a phone only looks on', async () => {
    const { session, terminal } = await watched();
    phoneAt();
    terminal.keyHandler?.(keydown('a'));
    expect(session.takeSize).toHaveBeenCalledTimes(1);
    expect(session.resize).not.toHaveBeenCalled();
  });

  it('sends nothing more while no phone is at the terminal', async () => {
    const { session, terminal } = await watched();
    terminal.keyHandler?.(keydown('a'));
    expect(session.takeSize).not.toHaveBeenCalled();
  });
});
