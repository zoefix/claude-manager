import type { TerminalHandlers, TerminalSession } from '@/ipc/client';
import type { AttachParams, ChatHostDetachReason, StreamEvent } from '@/ipc/types';
import { chatHostOf } from './chatHosts';
import { FlowControl } from './flowControl';
import { applyHostSize, forgetToldSize, syncPhoneFit } from './phoneFit';
import { handleEvent, updateAccountTab } from './sessionEvents';
import { type Entry, entries, type HeldLink } from './terminalEntries';
import type { SessionTarget } from './terminalRegistry';
import { type HeldEnd, useTerminalStore } from './terminalStore';

/** The sizes a terminal session can have (`terminal.attach`: 1–2000); anything else is ignored. */
const MAX_TERMINAL_SIZE = 2000;

function isTerminalSize(value: number): boolean {
  return Number.isInteger(value) && value >= 1 && value <= MAX_TERMINAL_SIZE;
}

/** Whether the terminal is laid out on screen, so it can take its container's size. */
function isOnScreen(entry: Entry): boolean {
  const { element } = entry;
  return entry.opened && element.isConnected && element.clientWidth > 0 && element.clientHeight > 0;
}

/**
 * Fits the terminal to its container and tells the program, which redraws for it. Out of sight
 * the terminal keeps the size the host has, until it comes on screen and fits as any does. While
 * a phone has the size, the terminal keeps the phone's, and the program only hears the pane's.
 */
function settleSize(tabId: string, entry: Entry, session: TerminalSession): void {
  forgetToldSize(entry);
  syncPhoneFit(tabId, entry);
  if (entry.phoneSize || !isOnScreen(entry)) return;
  const { cols, rows } = entry.terminal;
  try {
    entry.fit.fit();
  } catch {
    // Not laid out yet; the next resize fits it.
  }
  // A fit that changed nothing sends nothing by itself.
  if (entry.terminal.cols === cols && entry.terminal.rows === rows) session.resize(cols, rows);
}

function isRelaunching(tabId: string): boolean {
  return useTerminalStore.getState().tabs[tabId]?.held?.kind === 'relaunching';
}

/** Why the tab's host has nothing to watch any more, as last heard. */
function endOf(tabId: string): HeldEnd {
  const state = chatHostOf(tabId)?.state;
  return state?.kind === 'ended' ? state.endedBy : 'exited';
}

function ended(entry: Entry, flow: FlowControl): void {
  entry.cancelImagePaste();
  flow.flush();
  entry.session = null;
  entry.isReplaying = false;
}

/** The background service let go of this window; the program goes on. */
function detached(
  tabId: string,
  entry: Entry,
  target: SessionTarget,
  link: HeldLink,
  flow: FlowControl,
  reason: ChatHostDetachReason,
): void {
  ended(entry, flow);
  if (reason === 'lagged') {
    // It fell behind: what came is drawn first, then it watches again from there.
    flow.runAfter(() => {
      if (entries.get(tabId) !== entry || entry.session !== null) return;
      void attachHeld(tabId, entry, target, link.host, link.position);
    });
    return;
  }
  if (reason === 'relaunched') {
    // The conversation went on in a new `claude` (full access on or off, a rebuild): the pane
    // watches that one now, from a clean screen, and the tab stays as it is meanwhile.
    flow.runAfter(() => {
      if (entries.get(tabId) !== entry || entry.session !== null) return;
      void attachHeld(tabId, entry, target, link.host, undefined, { isRelaunch: true });
    });
    return;
  }
  updateAccountTab(tabId, { phase: 'exited', held: { kind: 'takenOver' } });
  entry.terminal.blur();
}

/** What every held stream does with what it hears, beyond the replay. */
function handlers(
  tabId: string,
  entry: Entry,
  target: SessionTarget,
  stream: { session: () => TerminalSession; flow: () => FlowControl; link: HeldLink },
  onReplay: (event: StreamEvent) => boolean,
  onData: (data: Uint8Array) => number,
): TerminalHandlers {
  const isCurrent = () => entry.session !== null && entry.session === stream.session();
  return {
    onEvent: (event) => {
      if (!isCurrent()) return;
      if (onReplay(event)) return;
      if ('clipboard' in event) {
        target.copyFromLinux(event.clipboard.text);
        return;
      }
      if ('relaunching' in event) {
        // Its `claude` ends and the conversation goes on in another: the pane waits for it,
        // once what came before is drawn.
        entry.cancelImagePaste();
        stream.flow().runAfter(() => {
          if (isCurrent()) updateAccountTab(tabId, { held: { kind: 'relaunching' } });
        });
        return;
      }
      if ('detached' in event) {
        detached(tabId, entry, target, stream.link, stream.flow(), event.detached.reason);
        return;
      }
      if ('error' in event && event.error.code === 'disconnected') {
        // The connection broke, not the program: the chat keeps its bridge's place, and the tab
        // is watched again once the window is connected.
        ended(entry, stream.flow());
        updateAccountTab(tabId, { phase: 'failed', error: event.error, held: undefined });
        return;
      }
      if ('exit' in event || 'error' in event) {
        // No `claude` followed the one it waited for: the conversation ended.
        if (isRelaunching(tabId)) updateAccountTab(tabId, { held: undefined });
      }
      handleEvent(tabId, event, updateAccountTab);
      if ('exit' in event || 'error' in event) ended(entry, stream.flow());
    },
    onData: (data) => {
      if (!isCurrent()) return;
      stream.link.position += onData(data);
      stream.flow().push(data);
    },
  };
}

/**
 * Starts a chat tab's `claude` as its host's terminal (`terminal.attach` with `host`): the
 * background service holds it, so it outlives the window. Its output counts from the start.
 */
export function startHeldSession(
  tabId: string,
  entry: Entry,
  target: SessionTarget,
  params: AttachParams,
  host: string,
): void {
  const link: HeldLink = { host, position: 0 };
  const session = target.client.startHeldTerminal(
    params,
    { id: host, role: 'terminal' },
    handlers(
      tabId,
      entry,
      target,
      { session: () => session, flow: () => flow, link },
      () => false,
      (data) => data.byteLength,
    ),
  );
  const flow = new FlowControl(
    (data, done) => entry.terminal.write(data, done),
    (bytes) => session.ack(bytes),
  );
  entry.session = session;
  entry.flow = flow;
  entry.held = link;
}

/**
 * Watches a held session again (`chatHost.attach`): what it kept is replayed into the terminal,
 * each recorded size change only once what came before it is drawn, and at `live` the terminal
 * fits its container. With `after`, the terminal has that much already and goes on from there;
 * without, it starts over clean under a cover. After a relaunch the tab keeps its phase (its
 * chat stays on screen) and only the terminal starts over. Resolves once live, or once it
 * cannot be.
 */
export function attachHeld(
  tabId: string,
  entry: Entry,
  target: SessionTarget,
  host: string,
  after?: number,
  { isRelaunch = false }: { isRelaunch?: boolean } = {},
): Promise<void> {
  const isContinuation = after !== undefined;
  entry.cancelImagePaste();
  entry.target = target;
  if (!isContinuation) {
    entry.flow?.stop();
    entry.terminal.reset();
    updateAccountTab(
      tabId,
      isRelaunch
        ? { held: { kind: 'relaunching' } }
        : { phase: 'connecting', held: { kind: 'attaching' }, error: null },
    );
  }
  entry.isReplaying = true;
  const link: HeldLink = { host, position: after ?? 0 };
  let snapshotLeft = 0;
  let isLive = false;
  let settle: () => void = () => {};
  const attached = new Promise<void>((resolve) => {
    settle = resolve;
  });

  const onReplay = (event: StreamEvent): boolean => {
    if ('replay' in event) {
      link.position = event.replay.from;
      snapshotLeft = event.replay.snapshot;
      // What is kept starts past what this terminal has: the snapshot draws it all again.
      if (isContinuation && event.replay.snapshot > 0) flow.runAfter(() => entry.terminal.reset());
      return true;
    }
    if ('resize' in event) {
      const { cols, rows } = event.resize;
      // The program's size, as the daemon gave it: never told back as the pane's own.
      if (isTerminalSize(cols) && isTerminalSize(rows)) {
        flow.runAfter(() => applyHostSize(entry, cols, rows));
      }
      return true;
    }
    if ('live' in event) {
      link.position = event.live.next;
      flow.runAfter(() => {
        if (entry.session !== session) return;
        isLive = true;
        entry.isReplaying = false;
        updateAccountTab(tabId, {
          phase: 'ready',
          held: undefined,
          error: null,
          exitCode: null,
          endedByStop: false,
        });
        settleSize(tabId, entry, session);
        settle();
      });
      return true;
    }
    if ('error' in event && !isLive) {
      ended(entry, flow);
      // Gone between the list and the attach: it ended meanwhile.
      if (event.error.code === 'not_found') {
        updateAccountTab(tabId, { phase: 'exited', held: { kind: 'ended', reason: endOf(tabId) } });
      } else {
        updateAccountTab(tabId, { phase: 'failed', error: event.error, held: undefined });
      }
      settle();
      return true;
    }
    if ('exit' in event && !isLive) updateAccountTab(tabId, { held: undefined });
    if ('detached' in event || 'exit' in event || 'error' in event) settle();
    return false;
  };

  const session = target.client.attachChatHost(
    { host, role: 'terminal', ...(isContinuation ? { after } : {}) },
    handlers(
      tabId,
      entry,
      target,
      { session: () => session, flow: () => flow, link },
      onReplay,
      (data) => {
        const counted = Math.max(0, data.byteLength - snapshotLeft);
        snapshotLeft = Math.max(0, snapshotLeft - data.byteLength);
        return counted;
      },
    ),
  );
  const flow = new FlowControl(
    (data, done) => entry.terminal.write(data, done),
    (bytes) => session.ack(bytes),
  );
  entry.session = session;
  entry.flow = flow;
  entry.held = link;
  return attached;
}
