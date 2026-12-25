import { FitAddon } from '@xterm/addon-fit';
import { SearchAddon } from '@xterm/addon-search';
import { Unicode11Addon } from '@xterm/addon-unicode11';
import { type ITheme, Terminal } from '@xterm/xterm';
import { forgetChat } from '@/features/claudeChat/chatTabs';
import { isSubSessionTab } from '@/features/claudeChat/subSession/subSessionStore';
import { detachedPortSettled } from '@/features/claudeChat/viewer/daemonAsk';
import { isDaemonTab } from '@/features/claudeChat/viewer/daemonTabs';
import type { DaemonClient, HeldTerminalSession } from '@/ipc/client';
import type { AttachParams, StreamEvent } from '@/ipc/types';
import { chatHostOf, isHostUsable } from './chatHosts';
import { attachWhenStarted, forgetDaemonTerminal } from './daemonTerminal';
import { FlowControl } from './flowControl';
import { attachHeld, startHeldSession } from './heldTerminal';
import { followPhoneFits, paneSizeOf, tellPaneSize } from './phoneFit';
import { screenTail } from './screenTail';
import { handleEvent, isChatTab, type TabPatch, updateAccountTab } from './sessionEvents';
import { syncCells } from './terminalCells';
import { revealTerminal } from './terminalCover';
import { type Entry, entries } from './terminalEntries';
import { requestTerminalFocus } from './terminalFocus';
import { wireInput } from './terminalInput';
import { minimumContrast, terminalOptions } from './terminalOptions';
import { syncRenderer } from './terminalRenderer';
import { useTerminalStore } from './terminalStore';
import { FONT_SIZE } from './theme';

export type { TabPatch } from './sessionEvents';

// Terminals live outside React so their sessions survive navigation: leaving the
// workspace detaches the element, and coming back reattaches the same terminal.

export interface TerminalConfig {
  fontSize: number;
  theme: ITheme;
  screenReader: boolean;
  /**
   * A wallpaper shows through: the theme's background is see-through and names the worst color
   * behind the text, which every color keeps its contrast against; the DOM renderer draws it.
   */
  overWallpaper?: boolean;
  /** The theme's own solid background, which programs' cell colors become tints relative to. */
  ownBackground?: string;
}

export interface SessionTarget {
  client: DaemonClient;
  /** Account reference sent to the daemon; unused by SSH sessions. */
  instance: string;
  appVersion: string;
  openLink: (url: string) => void;
  copyText: (text: string) => void;
  /** Text a program in Linux copied (OSC 52), already allowed by the daemon. */
  copyFromLinux: (text: string) => void;
  imageError?: (error: unknown) => void;
  /** Where the tab keeps its phase; an account's tabs by default. */
  updateTab?: (tabId: string, patch: TabPatch) => void;
}

/** How a terminal attached out of sight looks until a view shows it with the person's own. */
const OFFSTAGE_CONFIG: TerminalConfig = {
  fontSize: FONT_SIZE.default,
  theme: {},
  screenReader: false,
};

function create(tabId: string, config: TerminalConfig): Entry {
  const terminal = new Terminal(terminalOptions(config));
  const fit = new FitAddon();
  const search = new SearchAddon();
  const unicode = new Unicode11Addon();
  terminal.loadAddon(fit);
  terminal.loadAddon(search);
  terminal.loadAddon(unicode);
  terminal.unicode.activeVersion = '11';

  const element = document.createElement('div');
  element.className = 'cm-terminal-host';
  element.dataset.tab = tabId;

  const entry: Entry = {
    terminal,
    fit,
    search,
    element,
    opened: false,
    session: null,
    flow: null,
    target: null,
    pendingConnect: null,
    disposeInput: () => {},
    cancelImagePaste: () => {},
    cells: null,
    isReplaying: false,
    held: null,
    phoneSize: null,
    isHostSizing: false,
  };
  entry.disposeInput = wireInput(tabId, entry);
  entries.set(tabId, entry);
  followPhoneFits();
  return entry;
}

export type TerminalProgram =
  | {
      kind: 'claude' | 'shell';
      cwd: string;
      /** Extra arguments for `claude`. */
      args?: readonly string[];
      /** What a shell's tab runs in place of a login shell. */
      command?: readonly string[];
    }
  /** A login shell on a registered SSH server. */
  | { kind: 'ssh'; server: string };

/** Whether the terminal has been laid out, so a program can start at its real size. */
function hasRealSize(entry: Entry): boolean {
  return entry.opened && entry.element.clientWidth > 0 && entry.element.clientHeight > 0;
}

/** The size the tab's terminal takes in its box, once it is laid out; null before. */
export function terminalSizeOf(tabId: string): { cols: number; rows: number } | null {
  const entry = entries.get(tabId);
  if (!entry || !hasRealSize(entry)) return null;
  // A phone has its size: the pane's own is only told.
  if (entry.phoneSize) return paneSizeOf(entry);
  try {
    entry.fit.fit();
  } catch {
    // Not laid out after all: the size it has.
  }
  return { cols: entry.terminal.cols, rows: entry.terminal.rows };
}

function ensure(tabId: string, config: TerminalConfig): Entry {
  return entries.get(tabId) ?? create(tabId, config);
}

/** Shows the tab's terminal inside `container`, creating it on first use. */
export function mountTerminal(tabId: string, container: HTMLElement, config: TerminalConfig): void {
  const entry = ensure(tabId, config);
  container.appendChild(entry.element);
  if (!entry.opened) {
    entry.terminal.open(entry.element);
    entry.opened = true;
  }
  configureTerminal(tabId, config);
  fitTerminal(tabId);
  entry.terminal.refresh(0, entry.terminal.rows - 1);
  revealTerminal(entry);
}

/** Hides the terminal without ending its session. */
export function unmountTerminal(tabId: string): void {
  const entry = entries.get(tabId);
  entry?.cancelImagePaste();
  entry?.element.remove();
}

export function configureTerminal(tabId: string, config: TerminalConfig): void {
  const entry = entries.get(tabId);
  if (!entry) return;
  const { options } = entry.terminal;
  if (options.fontSize !== config.fontSize) options.fontSize = config.fontSize;
  if (options.screenReaderMode !== config.screenReader)
    options.screenReaderMode = config.screenReader;
  const contrast = minimumContrast(config);
  if (options.minimumContrastRatio !== contrast) options.minimumContrastRatio = contrast;
  if (options.theme !== config.theme) options.theme = config.theme;
  if (entry.opened) {
    syncRenderer(
      entry.terminal,
      config.overWallpaper ?? false,
      () => entries.get(tabId) === entry,
      () => fitTerminal(tabId),
    );
    syncCells(entry, config);
  }
}

export function fitTerminal(tabId: string): void {
  const entry = entries.get(tabId);
  // A replay sets the sizes it went through; the terminal fits once it is live.
  if (!entry?.opened || !entry.element.isConnected || entry.isReplaying) return;
  if (entry.phoneSize) {
    // A phone has its size: the terminal keeps it, and the daemon hears the pane's for later.
    tellPaneSize(tabId, entry);
  } else {
    try {
      entry.fit.fit();
    } catch {
      // The element has no size yet; the next resize fits it.
    }
  }
  const pending = entry.pendingConnect;
  if (pending && hasRealSize(entry)) {
    entry.pendingConnect = null;
    pending();
  }
}

function attachParams(
  target: SessionTarget,
  program: Exclude<TerminalProgram, { kind: 'ssh' }>,
  entry: Entry,
  isSubSession: boolean,
): AttachParams {
  return {
    instance: target.instance,
    program:
      program.kind === 'claude'
        ? { claude: { args: [...(program.args ?? [])] } }
        : { shell: { argv: program.command ? [...program.command] : null } },
    cwd: program.cwd,
    tty: { cols: entry.terminal.cols, rows: entry.terminal.rows, term: 'xterm-256color' },
    env: {
      colorterm: 'truecolor',
      termProgram: 'ClaudeManager',
      termProgramVersion: target.appVersion,
    },
    origin: 'Claude Manager',
    clipboard: true,
    ...(isSubSession ? { subSession: true } : {}),
  };
}

/**
 * Starts the tab's session once; later calls do nothing while one is open. A chat tab with a
 * host starts its `claude` there, held by the background service.
 */
export function connectTerminal(
  tabId: string,
  target: SessionTarget,
  program: TerminalProgram,
): void {
  const entry = entries.get(tabId);
  if (!entry || entry.session) return;
  if (!hasRealSize(entry)) {
    // Starting now would size the program for an empty box; the first real fit starts it.
    entry.pendingConnect = () => connectTerminal(tabId, target, program);
    return;
  }
  entry.pendingConnect = null;
  entry.target = target;
  const { terminal } = entry;
  const update = target.updateTab ?? updateAccountTab;
  const tab = useTerminalStore.getState().tabs[tabId];
  // A `claude` Claude started holds a place in the account's task limit while it runs.
  const isSubSession = program.kind === 'claude' && tab !== undefined && isSubSessionTab(tab);
  const host = program.kind === 'claude' && isChatTab(tabId) ? chatHostOf(tabId) : null;
  if (host && isDaemonTab(tabId)) {
    // The daemon starts this tab's `claude` itself: the tab only watches its terminal.
    void attachWhenStarted(tabId, target, host.id);
    return;
  }
  if (program.kind !== 'ssh' && host && isHostUsable(host, target.appVersion)) {
    // The background service holds a chat tab's `claude`, so it outlives the window.
    startHeldSession(
      tabId,
      entry,
      target,
      attachParams(target, program, entry, isSubSession),
      host.id,
    );
    return;
  }
  entry.held = null;
  const handlers = {
    onEvent: (event: StreamEvent) => {
      if (entry.session !== session) return;
      if ('clipboard' in event) {
        target.copyFromLinux(event.clipboard.text);
        return;
      }
      handleEvent(tabId, event, update);
      if ('exit' in event || 'error' in event) {
        entry.cancelImagePaste();
        flow.flush();
        entry.session = null;
      }
    },
    onData: (data: Uint8Array) => {
      if (entry.session === session) flow.push(data);
    },
  };
  const session =
    program.kind === 'ssh'
      ? target.client.attachSshTerminal(
          { server: program.server, tty: { cols: terminal.cols, rows: terminal.rows } },
          handlers,
        )
      : target.client.attachTerminal(attachParams(target, program, entry, isSubSession), handlers);
  const flow = new FlowControl(
    (data, done) => terminal.write(data, done),
    (bytes) => session.ack(bytes),
  );
  entry.session = session;
  entry.flow = flow;
}

/**
 * Ends the current session (if any) and starts a fresh one in a cleared terminal. A tab put back
 * that has shown none yet (it said why it ended instead) gets one here, out of sight; one closed
 * meanwhile stays closed.
 */
export function reconnectTerminal(
  tabId: string,
  target: SessionTarget,
  program: TerminalProgram,
): void {
  const isOpen = useTerminalStore.getState().tabs[tabId] !== undefined;
  const entry = entries.get(tabId) ?? (isOpen ? create(tabId, OFFSTAGE_CONFIG) : null);
  if (!entry) return;
  const origin = document.activeElement;
  entry.cancelImagePaste();
  entry.session?.close();
  entry.session = null;
  // Output of the old session that has not been shown yet would land in the cleared terminal.
  entry.flow?.stop();
  entry.flow = null;
  entry.terminal.reset();
  const { held, isPast } = useTerminalStore.getState().tabs[tabId] ?? {};
  (target.updateTab ?? updateAccountTab)(tabId, {
    phase: 'connecting',
    error: null,
    exitCode: null,
    endedByStop: false,
    ...(entry.held || held ? { held: undefined } : {}),
    ...(isPast ? { isPast: undefined } : {}),
  });
  connectTerminal(tabId, target, program);
  requestTerminalFocus(tabId, origin);
}

/**
 * Watches a chat tab's held `claude` again: after the app came back, or from another window.
 * Its terminal starts over with the replay, under a cover until live; one out of sight is made
 * here and attaches without a view. Resolves once live, or once it cannot be.
 */
export function reattachTerminal(
  tabId: string,
  target: SessionTarget,
  host: string,
): Promise<void> {
  const entry = entries.get(tabId) ?? create(tabId, OFFSTAGE_CONFIG);
  if (entry.session) return Promise.resolve();
  entry.pendingConnect = null;
  return attachHeld(tabId, entry, target, host);
}

/** Closes the session and frees the terminal. */
export function disposeTerminal(tabId: string): void {
  const isRemoving = detachedPortSettled(tabId) !== null;
  forgetChat(tabId);
  forgetDaemonTerminal(tabId);
  const entry = entries.get(tabId);
  if (!entry) return;
  entries.delete(tabId);
  const { session } = entry;
  // A held `claude` ends with its host (`hostEnd.ts`), unless the phone goes on with it. A
  // worktree being removed or let go waits for the `claude` alone to end: the host answers first.
  if (session && entry.held && !isRemoving) (session as HeldTerminalSession).detach();
  else session?.close();
  entry.flow?.stop();
  entry.disposeInput();
  entry.cells?.stop();
  entry.element.remove();
  entry.terminal.dispose();
}

export function focusTerminal(tabId: string): void {
  entries.get(tabId)?.terminal.focus();
}

/** Sends `data` the way typing does: through the terminal's input to its session. */
export function inputTerminal(tabId: string, data: string): void {
  entries.get(tabId)?.terminal.input(data);
}

/** The last rows of text the terminal shows: where Claude Code draws its footer. */
export function readTerminalTail(tabId: string, rows: number): string {
  const terminal = entries.get(tabId)?.terminal;
  if (!terminal) return '';
  const { active } = terminal.buffer;
  const screen: string[] = [];
  for (let row = active.baseY; row < active.baseY + terminal.rows; row += 1) {
    screen.push(active.getLine(row)?.translateToString(true) ?? '');
  }
  return screenTail(screen, rows);
}

export function clearTerminal(tabId: string): void {
  entries.get(tabId)?.terminal.clear();
}

export function hasSelection(tabId: string): boolean {
  return entries.get(tabId)?.terminal.hasSelection() ?? false;
}
