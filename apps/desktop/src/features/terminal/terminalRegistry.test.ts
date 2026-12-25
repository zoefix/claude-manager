import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DaemonClient, TerminalHandlers } from '@/ipc/client';
import type { AttachParams } from '@/ipc/types';
import { pretendPlatform } from '@/test/fixtures';
import { pressChord } from '@/test/keys';
import { SHIFT_ENTER_SEQUENCE } from './keyboard';
import { entries } from './terminalEntries';
import {
  connectTerminal,
  disposeTerminal,
  mountTerminal,
  reconnectTerminal,
  type SessionTarget,
} from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

const launch = vi.hoisted(() => ({ ended: vi.fn() }));

vi.mock('@/features/claudeChat/worktree/worktreeLaunch', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/features/claudeChat/worktree/worktreeLaunch')>()),
  worktreeLaunchEnded: launch.ended,
}));

const xterm = vi.hoisted(() => ({
  onKey: null as ((event: KeyboardEvent) => boolean) | null,
  onData: null as ((data: string) => void) | null,
  input: null as HTMLTextAreaElement | null,
  selection: '',
  paste: vi.fn(),
}));

vi.mock('@xterm/xterm', () => ({
  Terminal: class {
    options = {};
    cols = 80;
    rows = 24;
    unicode = { activeVersion: '' };
    attachCustomKeyEventHandler(handler: (event: KeyboardEvent) => boolean) {
      xterm.onKey = handler;
    }
    onData(handler: (data: string) => void) {
      xterm.onData = handler;
      return { dispose() {} };
    }
    onBinary = () => ({ dispose() {} });
    onResize = () => ({ dispose() {} });
    onWriteParsed = () => ({ dispose() {} });
    onRender = () => ({ dispose() {} });
    loadAddon() {}
    open(element: HTMLElement) {
      xterm.input = document.createElement('textarea');
      element.append(xterm.input);
    }
    paste = xterm.paste;
    reset() {}
    refresh() {}
    focus() {}
    blur() {}
    dispose() {}
    hasSelection = () => xterm.selection !== '';
    getSelection = () => xterm.selection;
    clearSelection = vi.fn(() => {
      xterm.selection = '';
    });
  },
}));
vi.mock('@xterm/addon-fit', () => ({
  FitAddon: class {
    fit() {}
  },
}));
vi.mock('@xterm/addon-search', () => ({ SearchAddon: class {} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
vi.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss() {}
  },
}));

const session = {
  write: vi.fn(),
  resize: vi.fn(),
  ack: vi.fn(),
  close: vi.fn(),
  pasteImage: vi.fn().mockResolvedValue(undefined),
  captureClipboardImage: vi.fn().mockResolvedValue(Uint8Array.of(1, 2, 3)),
};
const copyText = vi.fn();
const copyFromLinux = vi.fn();
const CONFIG = { fontSize: 13, theme: {}, screenReader: false };
let attached: { params: AttachParams; handlers: TerminalHandlers } | null = null;
let tabId = '';
let container: HTMLDivElement;

/** The terminal's answer to a key: true lets xterm send it to the program. */
function press(chord: string, patch: Partial<KeyboardEvent> = {}) {
  const event = new KeyboardEvent('keydown', { cancelable: true, ...pressChord(chord, patch) });
  const handler = xterm.onKey;
  if (!handler) throw new Error('no terminal');
  return { toProgram: handler(event), isPrevented: event.defaultPrevented };
}

function target(): SessionTarget {
  const client = {
    attachTerminal: (params: AttachParams, handlers: TerminalHandlers) => {
      attached = { params, handlers };
      return session;
    },
  } as unknown as DaemonClient;
  return {
    client,
    instance: 'work',
    appVersion: '1.0.0',
    openLink: () => {},
    copyText,
    copyFromLinux,
  };
}

function connect(
  kind: 'claude' | 'shell',
  options?: { parent?: string },
  command?: readonly string[],
) {
  tabId = useTerminalStore.getState().openTab(1, kind, '/', options);
  container = document.createElement('div');
  document.body.append(container);
  mountTerminal(tabId, container, CONFIG);
  connectTerminal(tabId, target(), { kind, cwd: '/', ...(command ? { command } : {}) });
}

function reconnect(
  kind: 'claude' | 'shell',
  options?: { parent?: string },
  command?: readonly string[],
) {
  disposeTerminal(tabId);
  useTerminalStore.getState().closeTab(tabId);
  container.remove();
  connect(kind, options, command);
}

function readyClaude() {
  reconnect('claude');
  useTerminalStore.getState().updateTab(tabId, { phase: 'ready' });
  xterm.input?.focus();
}

beforeEach(() => {
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(800);
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(600);
  session.write.mockClear();
  session.pasteImage.mockClear();
  session.captureClipboardImage.mockReset().mockResolvedValue(Uint8Array.of(1, 2, 3));
  copyText.mockClear();
  copyFromLinux.mockClear();
  launch.ended.mockClear();
  xterm.paste.mockClear();
  xterm.selection = '';
  connect('shell');
});

afterEach(() => {
  disposeTerminal(tabId);
  useTerminalStore.getState().closeTab(tabId);
  container.remove();
});

describe('keys in a terminal on Windows', () => {
  it('copy the selection with Ctrl+C and clear it, so the next Ctrl+C interrupts', () => {
    pretendPlatform('windows');
    xterm.selection = 'npm test';
    expect(press('Ctrl+C')).toEqual({ toProgram: false, isPrevented: true });
    expect(copyText).toHaveBeenCalledWith('npm test');
    expect(session.write).not.toHaveBeenCalled();
    expect(press('Ctrl+C')).toEqual({ toProgram: true, isPrevented: false });
    expect(copyText).toHaveBeenCalledTimes(1);
  });

  it('copy with Ctrl+Shift+C and leave pasting to the webview', () => {
    pretendPlatform('windows');
    expect(press('Ctrl+Shift+C')).toEqual({ toProgram: false, isPrevented: true });
    expect(copyText).not.toHaveBeenCalled();
    xterm.selection = 'ls';
    press('Ctrl+Shift+C');
    expect(copyText).toHaveBeenCalledWith('ls');
    expect(press('Ctrl+V')).toEqual({ toProgram: false, isPrevented: false });
    expect(press('Ctrl+Shift+V')).toEqual({ toProgram: false, isPrevented: false });
  });

  it('reach the program with Ctrl and a letter, and the app with its shortcuts', () => {
    pretendPlatform('windows');
    for (const chord of ['Ctrl+T', 'Ctrl+W', 'Ctrl+R', 'Ctrl+D', 'Ctrl+L', 'Ctrl+Z', 'F3']) {
      expect(press(chord).toProgram, chord).toBe(true);
    }
    // The app's listener on the window runs these.
    expect(press('Ctrl+Shift+T')).toEqual({ toProgram: false, isPrevented: false });
    expect(press('Ctrl+Tab')).toEqual({ toProgram: false, isPrevented: false });
    press('Enter', { shiftKey: true });
    expect(session.write).toHaveBeenCalledWith(SHIFT_ENTER_SEQUENCE);
  });
});

describe('copies from Linux', () => {
  it('are asked for when the session opens, and go to the clipboard', () => {
    expect(attached?.params.clipboard).toBe(true);
    attached?.handlers.onEvent({ clipboard: { text: '第一行\nline 2' } });
    expect(copyFromLinux).toHaveBeenCalledWith('第一行\nline 2');
    expect(copyText).not.toHaveBeenCalled();
  });

  it('stop with the session', () => {
    attached?.handlers.onEvent({ exit: { code: 0 } });
    attached?.handlers.onEvent({ clipboard: { text: 'late' } });
    expect(copyFromLinux).not.toHaveBeenCalled();
  });
});

describe('a sub-session’s `claude`', () => {
  it('is said to be one, so the account’s task limit counts it while it runs', () => {
    const parent = useTerminalStore.getState().openTab(1, 'claude', '/', { chat: true });
    reconnect('claude', { parent });
    expect(attached?.params.subSession).toBe(true);
    useTerminalStore.getState().closeTab(parent);
  });

  it('is the only one: a tab the person opened, or a shell, is not', () => {
    reconnect('claude');
    expect(attached?.params).not.toHaveProperty('subSession');
    const parent = useTerminalStore.getState().openTab(1, 'claude', '/', { chat: true });
    reconnect('shell', { parent });
    expect(attached?.params).not.toHaveProperty('subSession');
    useTerminalStore.getState().closeTab(parent);
  });
});

describe('what a shell’s tab runs', () => {
  it('is a login shell, or the command it was opened for', () => {
    expect(attached?.params.program).toEqual({ shell: { argv: null } });
    reconnect('shell', undefined, ['codex', 'resume', 'some-session']);
    expect(attached?.params.program).toEqual({
      shell: { argv: ['codex', 'resume', 'some-session'] },
    });
  });
});

describe('a session that ends', () => {
  it('tells the worktree launch, which may have the tab’s first message to give back', () => {
    attached?.handlers.onEvent({ exit: { code: 1 } });
    expect(useTerminalStore.getState().tabs[tabId]).toMatchObject({ phase: 'exited', exitCode: 1 });
    expect(launch.ended).toHaveBeenCalledExactlyOnceWith(tabId);
  });

  it('says nothing of a session that could not be opened: no `claude` ran', () => {
    attached?.handlers.onEvent({
      error: { code: 'instance_not_running', message: '', detail: null },
    } as Parameters<TerminalHandlers['onEvent']>[0]);
    expect(useTerminalStore.getState().tabs[tabId]?.phase).toBe('failed');
    expect(launch.ended).not.toHaveBeenCalled();
  });
});

describe('a tab put back that has shown no terminal yet, started again', () => {
  const program = { kind: 'claude', cwd: '/' } as const;
  let id = '';

  beforeEach(() => {
    attached = null;
    const store = useTerminalStore.getState();
    id = store.openTab(1, 'claude', '/');
    store.updateTab(id, { phase: 'exited', held: { kind: 'ended', reason: 'exited' } });
  });

  afterEach(() => {
    disposeTerminal(id);
    useTerminalStore.getState().closeTab(id);
  });

  it('says it starts, and does once its terminal shows', () => {
    reconnectTerminal(id, target(), program);
    const tab = useTerminalStore.getState().tabs[id];
    expect(tab?.phase).toBe('connecting');
    expect(tab?.held).toBeUndefined();
    expect(attached).toBeNull();
    mountTerminal(id, container, CONFIG);
    expect(attached).not.toBeNull();
  });

  it('is no longer one that only shows what was said', () => {
    useTerminalStore.getState().updateTab(id, { held: undefined, isPast: true });
    reconnectTerminal(id, target(), program);
    expect(useTerminalStore.getState().tabs[id]).toMatchObject({ phase: 'connecting' });
    expect(useTerminalStore.getState().tabs[id]?.isPast).toBeUndefined();
  });

  it('stays closed when it was closed meanwhile', () => {
    useTerminalStore.getState().closeTab(id);
    reconnectTerminal(id, target(), program);
    expect(entries.has(id)).toBe(false);
    expect(useTerminalStore.getState().tabs[id]).toBeUndefined();
  });
});

describe('keys in a terminal on macOS', () => {
  it('leave ⌘ to the app and the menu, Control to the program', () => {
    pretendPlatform('mac');
    xterm.selection = 'npm test';
    expect(press('⌘C')).toEqual({ toProgram: false, isPrevented: false });
    expect(press('⌃C').toProgram).toBe(true);
    expect(copyText).not.toHaveBeenCalled();
    expect(xterm.selection).toBe('npm test');
  });

  it('routes an IME Control V through native image capture before terminal.write', async () => {
    pretendPlatform('mac');
    readyClaude();
    xterm.onData?.('\x16');
    await vi.waitFor(() => expect(session.pasteImage).toHaveBeenCalledTimes(1));
    expect(session.captureClipboardImage).toHaveBeenCalledTimes(1);
    expect(session.write).not.toHaveBeenCalled();
  });

  it('does not forward keypress or duplicate data after a physical Control V', async () => {
    pretendPlatform('mac');
    readyClaude();
    expect(press('⌃V', { key: 'м' }).toProgram).toBe(false);
    expect(press('⌃V', { type: 'keypress', key: '\x16' }).toProgram).toBe(false);
    xterm.onData?.('\x16');
    await vi.waitFor(() => expect(session.pasteImage).toHaveBeenCalledTimes(1));
    expect(session.captureClipboardImage).toHaveBeenCalledTimes(1);
    expect(session.write).not.toHaveBeenCalled();
  });

  it('keeps Control V in Shell and before the Claude terminal is ready', () => {
    pretendPlatform('mac');
    xterm.input?.focus();
    xterm.onData?.('\x16');
    expect(session.write).toHaveBeenCalledExactlyOnceWith('\x16');
    readyClaude();
    useTerminalStore.getState().updateTab(tabId, { phase: 'starting' });
    xterm.onData?.('\x16');
    expect(session.write).toHaveBeenCalledTimes(2);
    expect(session.captureClipboardImage).not.toHaveBeenCalled();
  });

  it('uses xterm.paste for file URL fallback without bypassing bracketed paste', async () => {
    pretendPlatform('mac');
    readyClaude();
    session.captureClipboardImage.mockResolvedValue(null);
    const event = new Event('paste', { bubbles: true, cancelable: true });
    const text = 'file:///private/tmp/owned-note.txt';
    Object.defineProperty(event, 'clipboardData', {
      value: { items: [], types: ['text/plain', 'text/uri-list'], getData: () => text },
    });
    xterm.input?.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    await vi.waitFor(() => expect(xterm.paste).toHaveBeenCalledExactlyOnceWith(text));
    expect(session.write).not.toHaveBeenCalled();
  });
});
