import type { HeldTerminalSession, TerminalHandlers, TerminalSession } from '../client';
import { apiError } from '../errors';
import type { MethodName } from '../methods';
import type {
  ApiError,
  AttachChatHost,
  AttachParams,
  ChatHost,
  ChatHostDetachReason,
  ChatHostEndedBy,
  ChatHostPhone,
  ChatHostRecovery,
  ChatHostSlot,
  ChatRecoveryCause,
  ChatRef,
  Provider,
  TtySize,
} from '../types';
import { chatHostHandlers } from './chatHostHandlers';
import { hostState, hostView, type MockHost } from './chatHostModel';
import { HeldRole } from './heldRole';
import type { MockRuntime } from './runtime';

type AnyHandler = (params: unknown) => unknown;

/** How long a rebuild takes in the preview, until the new `claude` says hello. */
const REBUILD_MS = 8_000;
/** Rebuilds in a row the daemon allows before it stops (`max_rebuilds`). */
const MAX_REBUILDS = 3;

/** Opens a mock program's session, as `terminal.attach` without a host does. */
export type OpenSession = (params: AttachParams, handlers: TerminalHandlers) => TerminalSession;

/** The `claude` the daemon starts in a host's terminal role. */
export type OpenProgram = (handlers: TerminalHandlers) => TerminalSession;

/** What broke under a host's conversation, when nobody says. */
const brokenIn = ({ provider }: MockHost): ChatRecoveryCause =>
  provider === 'codex' ? 'bridgeEnded' : 'claudeEnded';

/** How the daemon's conversation in a host came to its end: its programs ended, or all went. */
export type DaemonHostEnd = 'exited' | 'gone';

/**
 * The mock's chat hosts (`chatHost.*`): each Claude chat tab's terminal, held across the window
 * coming and going, with what it wrote kept for the next window to replay. A host the daemon's
 * engine took (`adopt`) runs its `claude`, and starts it again on a switch into or out of full
 * access (`beginRelaunch`, `relaunchWith`, `endRelaunch`).
 */
export class MockChatHosts {
  private readonly hosts = new Map<string, MockHost>();
  private readonly endListeners = new Set<(host: string, end: DaemonHostEnd) => void>();

  constructor(
    private readonly runtime: MockRuntime,
    private readonly open: OpenSession,
    private readonly appVersion: () => string,
  ) {}

  handlers(): Partial<Record<MethodName, AnyHandler>> {
    return chatHostHandlers(this.runtime, {
      hosts: this.hosts,
      appVersion: this.appVersion,
      find: (id) => this.find(id),
      changed: (host) => this.changed(host),
      end: (host) => {
        for (const role of Object.values(host.roles)) role?.end();
        this.endCodex(host, 'exited');
        this.daemonOver(host, 'exited');
      },
    });
  }

  /** `terminal.attach` with `host`: a new program in that role, the caller watching it. */
  startHeld(
    params: AttachParams,
    slot: ChatHostSlot,
    handlers: TerminalHandlers,
  ): HeldTerminalSession {
    const host = this.hosts.get(slot.id);
    if (!host || hostState(host).kind === 'ended') {
      return this.refused(handlers, apiError('not_found', `chat host ${slot.id} is not there`));
    }
    // The daemon starts the programs of a host its engine runs, and nothing runs a bridge here.
    if (host.engine === 'daemon' || slot.role !== 'terminal' || host.provider === 'codex') {
      return this.refused(handlers, apiError('invalid_request', 'the daemon runs this host'));
    }
    // A new program in a role ends the one it had.
    host.roles[slot.role]?.end();
    const role = new HeldRole(
      slot.role,
      params.tty ? { cols: params.tty.cols, rows: params.tty.rows } : null,
      (inner) => this.open(params, inner),
      this.clock(),
      () => this.changed(host),
    );
    host.roles[slot.role] = role;
    return role.openerView(handlers);
  }

  /** `chatHost.attach`: watches a held role again, from its replay. */
  attach(params: AttachChatHost, handlers: TerminalHandlers): HeldTerminalSession {
    const host = this.hosts.get(params.host);
    const role = host?.roles[params.role];
    if (!host || !role || hostState(host).kind === 'ended') {
      return this.refused(handlers, apiError('not_found', `chat host ${params.host} is not there`));
    }
    return role.attach(handlers, params.after);
  }

  // ── The daemon's engine ──

  /** Why `chat.start` may not run a conversation in the host; null when it may. */
  refusalToAdopt(id: string): ApiError | null {
    const host = this.hosts.get(id);
    if (!host || hostState(host).kind === 'ended') {
      return apiError('not_found', `chat host ${id} was not found`, { reference: id });
    }
    const hasStarted = host.engine === 'daemon' || Object.keys(host.roles).length > 0;
    return hasStarted ? apiError('invalid_request', 'the chat host runs a session already') : null;
  }

  /** `chat.start` with `host`: the daemon's engine runs `chat` there. */
  adopt(id: string, chat: ChatRef): void {
    const host = this.find(id);
    host.engine = 'daemon';
    host.chat = chat;
    this.changed(host);
  }

  /** Whom the host's conversation is with. */
  providerOf(id: string): Provider {
    return this.find(id).provider;
  }

  /** The host's link with Codex is made now: the account runs, and has its Codex. */
  linking(id: string): void {
    const host = this.hosts.get(id);
    if (!host || host.isDaemonOver) return;
    host.bridge = { kind: 'starting' };
    this.changed(host);
  }

  /** The host's link with Codex is up. */
  linked(id: string): void {
    const host = this.hosts.get(id);
    if (host?.bridge?.kind !== 'starting') return;
    host.bridge = { kind: 'running' };
    this.changed(host);
  }

  /** The host's account stops, and its link with Codex with it. */
  endWithAccount(id: string): void {
    const host = this.hosts.get(id);
    if (host) this.endCodex(host, 'instance_stopping');
  }

  /** The daemon starts the conversation's `claude` in the host's terminal role. */
  startClaude(id: string, open: OpenProgram, size: TtySize | null): void {
    const host = this.hosts.get(id);
    if (host?.engine !== 'daemon' || host.isDaemonOver) return;
    host.roles.terminal = this.daemonRole(host, open, size);
    this.changed(host);
  }

  /** The conversation in the host goes by `chat` now, as once a fork is named. */
  rename(id: string, chat: ChatRef): void {
    const host = this.hosts.get(id);
    if (!host) return;
    host.chat = chat;
    this.changed(host);
  }

  /** Whether the host's `claude` runs. */
  isClaudeRunning(id: string): boolean {
    return this.hosts.get(id)?.roles.terminal?.isRunning() === true;
  }

  /** `claude` is to be started again: the window watching hears so, and the old one ends. */
  beginRelaunch(id: string): void {
    const host = this.hosts.get(id);
    if (!host) return;
    host.isRelaunching = true;
    const role = host.roles.terminal;
    role?.tell({ relaunching: {} });
    role?.end();
    this.changed(host);
  }

  /** The next `claude` takes the terminal role, and the window watching is handed to it. */
  relaunchWith(id: string, open: OpenProgram): void {
    const host = this.hosts.get(id);
    if (!host?.isRelaunching) return;
    const old = host.roles.terminal;
    host.roles.terminal = this.daemonRole(host, open, old?.status().size ?? null);
    old?.handOver();
    this.changed(host);
  }

  /** The new `claude` said hello, or none came: the host goes by its programs again. */
  endRelaunch(id: string): void {
    const host = this.hosts.get(id);
    if (!host?.isRelaunching) return;
    host.isRelaunching = false;
    this.changed(host);
    const role = host.roles.terminal;
    if (role) this.roleChanged(host, role);
  }

  /** The conversation that ended in the host was a new one, with nothing said nor waiting. */
  endedBlank(id: string): void {
    const host = this.hosts.get(id);
    if (host) host.isBlank = true;
  }

  /** Hears when the daemon's conversation in a host is over. */
  onDaemonEnd(listener: (host: string, end: DaemonHostEnd) => void): () => void {
    this.endListeners.add(listener);
    return () => void this.endListeners.delete(listener);
  }

  // ── Controls for development and tests ──

  /** Every window lets go without a word, as when the page reloads: the programs go on. */
  dropViewers(): void {
    for (const host of this.hosts.values()) {
      for (const role of Object.values(host.roles)) role?.drop();
    }
  }

  /** The window's connection broke: each stream it watched with breaks, the programs go on. */
  breakViewers(): void {
    for (const host of this.hosts.values()) {
      for (const role of Object.values(host.roles)) role?.disconnect();
    }
  }

  /** Another window takes every watched chat over. */
  takeOver(): number {
    return this.release('taken_over');
  }

  /** Every watching terminal fell behind and is let go, to attach again from where it was. */
  lag(): number {
    return this.release('lagged');
  }

  /**
   * The account was deleted, or all data removed (`instance` null): its hosts end, with their
   * records and pictures, as the background service deletes them.
   */
  removeAccount(instance: string | null): void {
    for (const host of [...this.hosts.values()]) {
      if (instance !== null && host.instance !== instance) continue;
      for (const role of Object.values(host.roles)) role?.end();
      this.daemonOver(host, 'exited');
      this.hosts.delete(host.id);
      this.runtime.emit({ event: 'chatHost.removed', data: { id: host.id } });
    }
  }

  /**
   * The background service restarted: every program and conversation is gone, the records stay,
   * and with them why one had ended before.
   */
  daemonRestarted(): void {
    for (const host of this.hosts.values()) {
      const state = hostState(host);
      const before = state.kind === 'ended' ? state.endedBy : 'daemon_restarted';
      for (const role of Object.values(host.roles)) role?.kill();
      host.roles = {};
      host.bridge = null;
      host.endedBy = before === 'claude_desktop' ? 'exited' : before;
      host.isRelaunching = false;
      this.daemonOver(host, 'gone');
    }
  }

  /**
   * Ends a live host's programs, as when its conversation goes over to Claude Desktop: the
   * window watching them hears it.
   */
  end(id: string): void {
    const host = this.hosts.get(id);
    if (!host || hostState(host).kind === 'ended') return;
    for (const role of Object.values(host.roles)) role?.stop({ signal: 'HUP' });
    this.endCodex(host, 'exited');
    this.daemonOver(host, 'exited');
  }

  /** The account did not start for its conversation: it ends before any `claude` ran there. */
  endUnstarted(id: string, error: ApiError): void {
    const host = this.hosts.get(id);
    if (!host) return;
    host.bridgeFailure = error;
    host.endedBy = 'exited';
    this.changed(host);
    this.daemonOver(host, 'exited');
  }

  /** The account's Claude Desktop has `session` now: its hosts that ended say so. */
  wentToDesktop(session: string): void {
    for (const host of this.hosts.values()) {
      if (host.chat?.session !== session || hostState(host).kind !== 'ended') continue;
      host.endedBy = 'claude_desktop';
      this.changed(host);
    }
  }

  /** Ends every live host's programs while nobody watches, for `reason`. */
  endAll(reason: 'idle' | 'exited'): void {
    for (const host of this.hosts.values()) {
      if (hostState(host).kind === 'ended' || this.endCodex(host, reason)) continue;
      for (const role of Object.values(host.roles)) {
        role?.drop();
        role?.end();
      }
      if (reason === 'idle') host.endedBy = 'idle';
      this.changed(host);
      this.daemonOver(host, 'exited');
    }
  }

  /**
   * The daemon rebuilds every live host's conversation after what ran it broke, as the host
   * says until the new `claude` says hello; each rebuild in a row counts.
   */
  rebuild(cause?: ChatRecoveryCause): void {
    for (const host of this.hosts.values()) {
      if (hostState(host).kind === 'ended') continue;
      const attempt = Math.min((host.recovery?.attempt ?? 0) + 1, MAX_REBUILDS);
      const recovery: ChatHostRecovery = {
        state: 'rebuilding',
        cause: cause ?? brokenIn(host),
        attempt,
        at: this.runtime.timestamp(),
      };
      host.recovery = recovery;
      if (host.bridge) host.bridge = { kind: 'starting' };
      this.changed(host);
      this.runtime.schedule(this.runtime.options.live ? REBUILD_MS : 0, () => {
        if (host.recovery !== recovery) return;
        host.recovery = null;
        if (host.bridge?.kind === 'starting') host.bridge = { kind: 'running' };
        this.changed(host);
      });
    }
  }

  /**
   * It broke too often in a short while: the daemon stops rebuilding, ends the programs, and
   * the host ends with them until the person continues.
   */
  stopRebuilding(cause?: ChatRecoveryCause): void {
    for (const host of this.hosts.values()) {
      if (hostState(host).kind === 'ended') continue;
      host.recovery = {
        state: 'stopped',
        cause: cause ?? brokenIn(host),
        attempt: MAX_REBUILDS,
        at: this.runtime.timestamp(),
      };
      this.changed(host);
      host.roles.terminal?.stop();
      this.endCodex(host, 'exited');
    }
  }

  /** The hosts were opened by another version of the app. */
  fromOtherVersion(version = '0.0.1'): void {
    for (const host of this.hosts.values()) {
      host.appVersion = version;
      this.changed(host);
    }
  }

  /** The hosts as `chatHost.list` has them. */
  list(): ChatHost[] {
    return [...this.hosts.values()].map(hostView);
  }

  /** The live hosts whose terminal runs, which a phone could open. */
  terminalHosts(): string[] {
    return [...this.hosts.values()]
      .filter((host) => hostState(host).kind === 'live' && host.roles.terminal?.isRunning())
      .map((host) => host.id);
  }

  /** Which phones have a host's terminal open now; the window hears it as `chatHost.changed`. */
  setPhones(id: string, phones: readonly ChatHostPhone[]): void {
    const host = this.hosts.get(id);
    if (!host) return;
    host.phones = [...phones];
    this.changed(host);
  }

  /** A phone takes a host's terminal at its own size, or lets the size go (`size` null). */
  fitPhone(id: string, phone: string, size: TtySize | null): void {
    const role = this.hosts.get(id)?.roles.terminal;
    if (size) role?.phoneTakesSize(phone, size);
    else role?.sizeBack(phone);
  }

  phonesOf(id: string): readonly ChatHostPhone[] {
    return this.hosts.get(id)?.phones ?? [];
  }

  /** Lets the windows watching the terminals go; counts the ones it let go. */
  private release(reason: ChatHostDetachReason): number {
    let count = 0;
    for (const host of this.hosts.values()) {
      if (host.roles.terminal?.release(reason)) count += 1;
    }
    return count;
  }

  private daemonRole(host: MockHost, open: OpenProgram, size: TtySize | null): HeldRole {
    // The role says it changed while it is being made, before it is the host's.
    let made: HeldRole | null = null;
    made = new HeldRole(
      'terminal',
      size,
      open,
      this.clock(),
      () => {
        this.changed(host);
        if (made) this.roleChanged(host, made);
      },
      true,
    );
    return made;
  }

  /** The daemon's `claude` ended with no other to follow: the window hears it, the end is told. */
  private roleChanged(host: MockHost, role: HeldRole): void {
    const isCurrent = host.roles.terminal === role;
    if (!isCurrent || host.isRelaunching || role.isRunning()) return;
    role.finish();
    this.daemonOver(host, 'exited');
  }

  /** No terminal ends to say that a host with Codex is over; false for one with Claude. */
  private endCodex(host: MockHost, endedBy: ChatHostEndedBy): boolean {
    if (host.provider !== 'codex') return false;
    if (host.endedBy) return true;
    host.endedBy = endedBy;
    if (host.bridge) {
      const isStopped = endedBy === 'instance_stopping';
      host.bridge = { kind: 'exited', ...(isStopped ? {} : { status: { signal: 'HUP' } }) };
    }
    this.changed(host);
    this.daemonOver(host, 'exited');
    return true;
  }

  private daemonOver(host: MockHost, end: DaemonHostEnd): void {
    if (host.engine !== 'daemon' || host.isDaemonOver) return;
    host.isDaemonOver = true;
    for (const listener of [...this.endListeners]) listener(host.id, end);
  }

  private clock() {
    return {
      later: (milliseconds: number, task: () => void) => {
        this.runtime.schedule(milliseconds, task);
      },
      latency: () => Math.max(40, this.runtime.options.latency),
    };
  }

  private refused(handlers: TerminalHandlers, error: ApiError): HeldTerminalSession {
    let isClosed = false;
    this.runtime.schedule(0, () => {
      if (!isClosed) handlers.onEvent({ error });
    });
    const leave = () => {
      isClosed = true;
    };
    return {
      write: () => {},
      pasteImage: () => Promise.reject(apiError('not_found', 'no session')),
      captureClipboardImage: () => Promise.resolve(null),
      resize: () => {},
      takeSize: () => {},
      ack: () => {},
      close: leave,
      detach: leave,
    };
  }

  private find(id: string): MockHost {
    return (
      this.hosts.get(id) ??
      this.runtime.fail('not_found', `chat host ${id} was not found`, { reference: id })
    );
  }

  private changed(host: MockHost): void {
    if (this.hosts.get(host.id) !== host) return;
    this.runtime.emit({ event: 'chatHost.changed', data: hostView(host) });
  }
}
