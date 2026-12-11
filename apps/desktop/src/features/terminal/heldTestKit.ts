// Test doubles for the held-terminal tests: a terminal that writes down what it is asked to do,
// and a client that keeps every stream a test opens. Only tests import this.
import { type Mock, vi } from 'vitest';
import type { DaemonClient, HeldTerminalSession, TerminalHandlers } from '@/ipc/client';
import type { AttachChatHost, AttachParams, ChatHost, ChatHostSlot } from '@/ipc/types';
import type { SessionTarget } from './terminalRegistry';

/** What every fake terminal did, in order: `reset`, `resize 90x30`, `write text`. */
export const terminalLog: string[] = [];
export const terminals: FakeTerminal[] = [];
const decoder = new TextDecoder();

export class FakeTerminal {
  options = {};
  cols = 80;
  rows = 24;
  unicode = { activeVersion: '' };
  buffer = { active: { baseY: 0, getLine: () => undefined } };
  /** Everything written since the last reset, as text. */
  screen = '';
  /** What the terminal asks before it handles a key itself. */
  keyHandler: ((event: KeyboardEvent) => boolean) | null = null;
  private readonly onResizeListeners: ((size: { cols: number; rows: number }) => void)[] = [];
  private onDataListener: ((data: string) => void) | null = null;
  private readonly screenDecoder = new TextDecoder();

  constructor() {
    terminals.push(this);
  }

  attachCustomKeyEventHandler(handler: (event: KeyboardEvent) => boolean) {
    this.keyHandler = handler;
  }
  onData(listener: (data: string) => void) {
    this.onDataListener = listener;
    return { dispose() {} };
  }
  onBinary() {
    return { dispose() {} };
  }
  onResize(listener: (size: { cols: number; rows: number }) => void) {
    this.onResizeListeners.push(listener);
    return { dispose() {} };
  }
  onWriteParsed() {
    return { dispose() {} };
  }
  onRender() {
    return { dispose() {} };
  }
  loadAddon(addon: { activate?: (terminal: FakeTerminal) => void }) {
    addon.activate?.(this);
  }
  open() {}
  write(data: Uint8Array | string, done?: () => void) {
    terminalLog.push(`write ${typeof data === 'string' ? data : decoder.decode(data)}`);
    this.screen +=
      typeof data === 'string' ? data : this.screenDecoder.decode(data, { stream: true });
    done?.();
  }
  resize(cols: number, rows: number) {
    if (cols === this.cols && rows === this.rows) return;
    this.cols = cols;
    this.rows = rows;
    terminalLog.push(`resize ${cols}x${rows}`);
    for (const listener of this.onResizeListeners) listener({ cols, rows });
  }
  reset() {
    terminalLog.push('reset');
    this.screen = '';
  }
  /** What the terminal answers by itself, as it does to a query in the output. */
  input(data: string) {
    this.onDataListener?.(data);
  }
  refresh() {}
  focus() {}
  blur() {}
  dispose() {}
  clear() {}
  paste() {}
  hasSelection() {
    return false;
  }
  getSelection() {
    return '';
  }
  clearSelection() {}
}

/** The size a container gives every terminal; 100×30 unless a test changes it. */
export const paneSize = { cols: 100, rows: 30 };

/** Fits every terminal to `paneSize`, as a container of that size would. */
export class FakeFit {
  private terminal: FakeTerminal | null = null;
  activate(terminal: FakeTerminal) {
    this.terminal = terminal;
  }
  fit() {
    this.terminal?.resize(paneSize.cols, paneSize.rows);
  }
  proposeDimensions() {
    return { ...paneSize };
  }
}

export interface FakeSession extends HeldTerminalSession {
  write: Mock<HeldTerminalSession['write']>;
  resize: Mock<HeldTerminalSession['resize']>;
  close: Mock<() => void>;
  detach: Mock<() => void>;
  takeSize: Mock<() => void>;
}

export interface Stream {
  kind: 'plain' | 'held' | 'attach';
  params: AttachParams | AttachChatHost;
  slot?: ChatHostSlot;
  handlers: TerminalHandlers;
  session: FakeSession;
}

function fakeSession(): FakeSession {
  return {
    write: vi.fn<HeldTerminalSession['write']>(),
    resize: vi.fn<HeldTerminalSession['resize']>(),
    ack: vi.fn(),
    close: vi.fn<() => void>(),
    detach: vi.fn<() => void>(),
    takeSize: vi.fn<() => void>(),
    pasteImage: vi.fn<HeldTerminalSession['pasteImage']>().mockResolvedValue(undefined),
    captureClipboardImage: vi
      .fn<HeldTerminalSession['captureClipboardImage']>()
      .mockResolvedValue(null),
  };
}

/** A client that keeps every stream opened through it; calls go to `call`. */
export function fakeClient(call: (method: string, params: unknown) => unknown = () => null) {
  const streams: Stream[] = [];
  const open = (stream: Omit<Stream, 'session'>) => {
    const session = fakeSession();
    streams.push({ ...stream, session });
    return session;
  };
  const client = {
    call: vi.fn(async (method: string, params: unknown) => call(method, params)),
    attachTerminal: (params: AttachParams, handlers: TerminalHandlers) =>
      open({ kind: 'plain', params, handlers }),
    startHeldTerminal: (params: AttachParams, slot: ChatHostSlot, handlers: TerminalHandlers) =>
      open({ kind: 'held', params, slot, handlers }),
    attachChatHost: (params: AttachChatHost, handlers: TerminalHandlers) =>
      open({ kind: 'attach', params, handlers }),
  } as unknown as DaemonClient & { call: ReturnType<typeof vi.fn> };
  return { client, streams };
}

export function targetOf(client: DaemonClient, instance = 'work'): SessionTarget {
  return {
    client,
    instance,
    appVersion: '1.0.0',
    openLink: () => {},
    copyText: () => {},
    copyFromLinux: () => {},
  };
}

/** A live host of version 1.0.0 whose `claude` runs, for the tab `tab`. */
export function liveHost(
  tab: Record<string, unknown> & { id: string },
  change: Partial<ChatHost> = {},
): ChatHost {
  return {
    id: `host-${tab.id}`,
    instance: 'work',
    cwd: '/Users/me/Developer/app',
    record: { v: 1, tab: { order: 0, title: 'app', ...tab } },
    revision: 1,
    appVersion: '1.0.0',
    state: { kind: 'live' },
    terminal: {
      state: { kind: 'running' },
      first: 0,
      next: 0,
      size: { cols: 80, rows: 24 },
      hasViewer: false,
    },
    bridge: null,
    engine: 'app',
    chat: null,
    ...change,
  };
}

export const encode = (text: string) => new TextEncoder().encode(text);
