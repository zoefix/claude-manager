import type { HeldTerminalSession, TerminalHandlers, TerminalSession } from '../client';
import { apiError } from '../errors';
import type {
  ChatHostDetachReason,
  ChatHostFit,
  ChatHostRole,
  ChatHostRoleState,
  ChatHostRoleStatus,
  StreamEvent,
  TtySize,
} from '../types';
import { TerminalLog } from './heldLog';

/** Replayed output goes out a few pieces at a time, as it would over the wire. */
const REPLAY_PIECES = 8;
const REPLAY_PAUSE_MS = 12;

type Message = { data: Uint8Array } | { event: StreamEvent };

interface Viewer {
  handlers: TerminalHandlers;
  /** Started the program (`terminal.attach` with `host`): it hears `progress` and `ready`. */
  isOpener: boolean;
  isLive: boolean;
  isGone: boolean;
  /** What came while the replay went out; it follows the replay. */
  backlog: Message[];
}

export interface RoleClock {
  /** Runs `task` later, as the mock's timers do. */
  later(milliseconds: number, task: () => void): void;
  /** The round trip a stream takes to answer. */
  latency(): number;
}

/**
 * One role of a mock chat host: its program, what it kept of the program's output, and the one
 * window watching it. The program goes on when the window leaves; only `end` stops it.
 *
 * In a host the daemon's engine runs (`isHandedOver`), the window is not told when `claude`
 * ends: it stays, to be handed to the next `claude` (`handOver`), or told of the end once none
 * follows (`finish`), as `chat_host/handover.rs` does.
 */
export class HeldRole {
  state: ChatHostRoleState = { kind: 'starting' };
  private isStoppedByAccount = false;
  private viewer: Viewer | null = null;
  /** How the program ended, kept from the window until `finish`. */
  private heldEnd: StreamEvent | null = null;
  private readonly terminalLog: TerminalLog;
  private readonly program: TerminalSession;
  /** The size the window last asked for, kept while a phone has the terminal's. */
  private windowSize: TtySize | null = null;
  /** The phone whose size the terminal has, as `chatTerminal.open` with a `size` gives it. */
  private sizeOwner: string | null = null;

  constructor(
    readonly role: ChatHostRole,
    size: TtySize | null,
    open: (handlers: TerminalHandlers) => TerminalSession,
    private readonly clock: RoleClock,
    private readonly changed: () => void,
    private readonly isHandedOver = false,
  ) {
    this.terminalLog = new TerminalLog(size ?? { cols: 80, rows: 24 });
    this.program = open({
      onEvent: (event) => this.programEvent(event),
      onData: (data) => this.programData(data),
    });
  }

  isRunning(): boolean {
    return this.state.kind === 'starting' || this.state.kind === 'running';
  }

  /** Whether it ended because its account stopped. */
  wentWithAccount(): boolean {
    return this.isStoppedByAccount;
  }

  status(): ChatHostRoleStatus {
    return {
      state: structuredClone(this.state),
      first: this.terminalLog.first,
      next: this.terminalLog.next,
      size: this.terminalLog.size,
      hasViewer: this.viewer !== null,
    };
  }

  /** The window that started the program watches it from the start. */
  openerView(handlers: TerminalHandlers): HeldTerminalSession {
    this.takeOver();
    const viewer: Viewer = { handlers, isOpener: true, isLive: true, isGone: false, backlog: [] };
    this.viewer = viewer;
    this.changed();
    return this.handleFor(viewer);
  }

  /** A window watches again: the replay from `after`, then live output. */
  attach(handlers: TerminalHandlers, after?: number): HeldTerminalSession {
    this.takeOver();
    const viewer: Viewer = { handlers, isOpener: false, isLive: false, isGone: false, backlog: [] };
    this.viewer = viewer;
    this.changed();
    this.clock.later(this.clock.latency(), () => this.replay(viewer, after));
    return this.handleFor(viewer);
  }

  /** A phone takes the terminal at its own size; the last one to ask has it. */
  phoneTakesSize(phone: string, size: TtySize): void {
    this.sizeOwner = phone;
    this.applySize(size);
    this.changed();
  }

  /** The phone lets go of the size (any phone, without `phone`): the window's size again. */
  sizeBack(phone?: string): void {
    if (this.sizeOwner === null || (phone !== undefined && phone !== this.sizeOwner)) return;
    this.sizeOwner = null;
    if (this.windowSize) this.applySize(this.windowSize);
    this.changed();
  }

  /** The phone whose size the terminal has, and that size; null while none has it. */
  fit(): ChatHostFit | null {
    const { cols, rows } = this.terminalLog.size;
    return this.sizeOwner === null ? null : { phone: this.sizeOwner, cols, rows };
  }

  /** Ends the program, as `close` and `chatHost.end` do. */
  end(): void {
    if (!this.isRunning()) return;
    this.program.close();
    this.state = { kind: 'exited', status: { signal: 'HUP' } };
    this.changed();
  }

  /** The program ends while watched, as when the daemon stops it: the window hears it exit. */
  stop(): void {
    if (!this.isRunning()) return;
    this.programEvent({ exit: { code: 1 } });
    this.program.close();
  }

  /** Tells the window watching it something of the daemon's, such as `relaunching`. */
  tell(event: StreamEvent): void {
    this.toViewer({ event });
  }

  /** The next `claude` took the role: the window watches that one now, from a clean screen. */
  handOver(): void {
    this.heldEnd = null;
    this.release('relaunched');
  }

  /** No `claude` follows the one that ended: the window hears how it ended, at last. */
  finish(): void {
    const end = this.heldEnd;
    if (!end) return;
    this.heldEnd = null;
    this.toViewer({ event: end });
    if (this.viewer) {
      this.viewer = null;
      this.changed();
    }
  }

  /** Whether it ended and the window was not told yet. */
  isEndHeld(): boolean {
    return this.heldEnd !== null;
  }

  /** The window went without a word, as on a reload: the program goes on. */
  drop(): void {
    if (!this.viewer) return;
    this.viewer.isGone = true;
    this.viewer = null;
    this.changed();
  }

  /** The background service lets the window go; the program goes on. */
  release(reason: ChatHostDetachReason): boolean {
    const viewer = this.viewer;
    if (!viewer) return false;
    this.viewer = null;
    this.changed();
    this.clock.later(0, () => {
      if (viewer.isGone) return;
      viewer.isGone = true;
      viewer.handlers.onEvent({ detached: { reason } });
    });
    return true;
  }

  /** The background service went away: its program with it, the window's stream broken. */
  kill(): void {
    const viewer = this.viewer;
    this.viewer = null;
    this.program.close();
    this.breakStream(viewer);
  }

  /** The window's connection broke: its stream with it, the program going on. */
  disconnect(): void {
    const viewer = this.viewer;
    this.viewer = null;
    if (viewer) this.changed();
    this.breakStream(viewer);
  }

  private breakStream(viewer: Viewer | null): void {
    if (viewer && !viewer.isGone) {
      viewer.isGone = true;
      viewer.handlers.onEvent({
        error: apiError('disconnected', 'the connection to the daemon was lost'),
      });
    }
  }

  /** The program takes a size the window did not ask for: the window hears it. */
  private applySize(size: TtySize): void {
    this.terminalLog.resize(size);
    this.program.resize(size.cols, size.rows);
    this.toViewer({ event: { resize: { ...size } } });
  }

  private takeOver(): void {
    if (this.viewer) this.release('taken_over');
  }

  private programData(data: Uint8Array): void {
    this.terminalLog.write(data);
    this.toViewer({ data });
  }

  private programEvent(event: StreamEvent): void {
    if ('ready' in event || 'progress' in event) {
      if ('ready' in event) {
        this.state = { kind: 'running' };
        this.changed();
      }
      // Only the window that started it hears it start; a later one would start over.
      if (this.viewer?.isOpener) this.toViewer({ event });
      return;
    }
    if ('notice' in event && event.notice.code === 'instance_stopping') {
      this.isStoppedByAccount = true;
    }
    if ('exit' in event) {
      this.state = this.isStoppedByAccount
        ? { kind: 'exited' }
        : { kind: 'exited', status: event.exit };
    } else if ('error' in event) {
      this.state = { kind: 'failed', error: event.error };
    }
    if (this.isHandedOver && ('exit' in event || 'error' in event)) {
      this.heldEnd = event;
      this.changed();
      return;
    }
    this.toViewer({ event });
    if ('exit' in event || 'error' in event) {
      this.viewer = null;
      this.changed();
    }
  }

  private toViewer(message: Message): void {
    const viewer = this.viewer;
    if (!viewer || viewer.isGone) return;
    if (viewer.isLive) deliver(viewer, message);
    else viewer.backlog.push(message);
  }

  private replay(viewer: Viewer, after: number | undefined): void {
    if (viewer.isGone) return;
    const messages: Message[] = [];
    const kept = this.terminalLog.replay(after);
    const next = this.terminalLog.next;
    messages.push({
      event: { replay: { from: kept.from, next, snapshot: kept.snapshot.byteLength } },
    });
    messages.push({ event: { resize: kept.size } });
    if (kept.snapshot.byteLength > 0) messages.push({ data: kept.snapshot });
    for (const item of kept.items) {
      messages.push('data' in item ? { data: item.data } : { event: { resize: item.size } });
    }
    this.sendPieces(viewer, messages);
  }

  private sendPieces(viewer: Viewer, messages: Message[]): void {
    if (viewer.isGone) return;
    for (const message of messages.splice(0, REPLAY_PIECES)) deliver(viewer, message);
    if (messages.length > 0) {
      this.clock.later(REPLAY_PAUSE_MS, () => this.sendPieces(viewer, messages));
      return;
    }
    // Output that came meanwhile is replayed too, in order; then the window is live.
    for (const message of viewer.backlog.splice(0)) deliver(viewer, message);
    deliver(viewer, { event: { live: { next: this.terminalLog.next } } });
    viewer.isLive = true;
    if (!this.isRunning() && this.viewer === viewer && this.heldEnd === null) {
      // Nothing more will come: the window hears how the program ended.
      deliver(viewer, { event: endOf(this.state) });
      this.viewer = null;
      this.changed();
    }
  }

  private handleFor(viewer: Viewer): HeldTerminalSession {
    const isCurrent = () => this.viewer === viewer && !viewer.isGone;
    return {
      write: (data) => {
        if (isCurrent()) this.program.write(data);
      },
      pasteImage: (png, isStillWanted) =>
        isCurrent()
          ? this.program.pasteImage(png, isStillWanted)
          : Promise.reject(apiError('invalid_request', 'the session was left')),
      captureClipboardImage: () => this.program.captureClipboardImage(),
      resize: (cols, rows) => {
        if (!isCurrent()) return;
        this.windowSize = { cols, rows };
        // A phone has the size: the window's waits for the window to take it back.
        if (this.sizeOwner !== null) return;
        this.terminalLog.resize({ cols, rows });
        this.program.resize(cols, rows);
      },
      takeSize: () => {
        if (isCurrent()) this.sizeBack();
      },
      ack: () => {
        // The mock never produces enough output to need flow control.
      },
      close: () => {
        if (!isCurrent()) return;
        viewer.isGone = true;
        this.viewer = null;
        this.end();
      },
      detach: () => {
        if (!isCurrent()) return;
        viewer.isGone = true;
        this.viewer = null;
        this.changed();
      },
    };
  }
}

function deliver(viewer: Viewer, message: Message): void {
  if (viewer.isGone) return;
  if ('data' in message) viewer.handlers.onData(message.data);
  else viewer.handlers.onEvent(message.event);
}

function endOf(state: ChatHostRoleState): StreamEvent {
  if (state.kind === 'failed') return { error: state.error };
  if (state.kind === 'exited' && state.status) return { exit: state.status };
  return { exit: { signal: 'HUP' } };
}
