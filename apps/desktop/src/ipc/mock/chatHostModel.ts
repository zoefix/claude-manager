// One mock chat host as the background service keeps it, and how `chatHost.list` shows it.
import type { ChatEngine } from '@/gen/proto';
import type {
  ApiError,
  ChatHost,
  ChatHostEndedBy,
  ChatHostPhone,
  ChatHostRecovery,
  ChatHostRole,
  ChatHostRoleState,
  ChatHostState,
  ChatRecord,
  ChatRef,
  Provider,
} from '../types';
import { MockImages } from './chatHostLimits';
import type { HeldRole } from './heldRole';

export interface MockHost {
  id: string;
  instance: string;
  /** Whom its conversation is with: one with Codex never has a terminal, only `bridge`. */
  provider: Provider;
  /** The link with Codex, null until Codex is there to link with; always null for Claude. */
  bridge: ChatHostRoleState | null;
  cwd: string;
  record: ChatRecord;
  revision: number;
  appVersion: string;
  roles: Partial<Record<ChatHostRole, HeldRole>>;
  /** Why it ended, when its programs do not say: the service restarted, or it sat idle. */
  endedBy: ChatHostEndedBy | null;
  images: MockImages;
  /** The daemon rebuilding its conversation, or stopped after too many. */
  recovery: ChatHostRecovery | null;
  /** `daemon` once a `chat.start` named it: the daemon's engine runs `chat` in it. */
  engine: ChatEngine;
  chat: ChatRef | null;
  /** The daemon starts `claude` again in it: it stays live meanwhile. */
  isRelaunching: boolean;
  /** The daemon's conversation in it is over, and was said to be. */
  isDaemonOver: boolean;
  /** Why the daemon could not start its bridge, so nothing ran in it. */
  bridgeFailure: ApiError | null;
  /** That one was new, and ended with nothing said in it nor waiting there. */
  isBlank: boolean;
  /** Phones with its terminal open, in the order they opened it. */
  phones: ChatHostPhone[];
}

export function newHost(
  instance: string,
  cwd: string,
  record: ChatRecord,
  appVersion: string,
  provider: Provider = 'claude',
): MockHost {
  return {
    id: crypto.randomUUID(),
    instance,
    provider,
    bridge: null,
    cwd,
    record,
    revision: 1,
    appVersion,
    roles: {},
    endedBy: null,
    images: new MockImages(),
    recovery: null,
    engine: 'app',
    chat: null,
    isRelaunching: false,
    isDaemonOver: false,
    bridgeFailure: null,
    isBlank: false,
    phones: [],
  };
}

export function hostState(host: MockHost): ChatHostState {
  if (host.endedBy) return { kind: 'ended', endedBy: host.endedBy };
  if (host.isRelaunching) return { kind: 'live' };
  const roles = Object.values(host.roles).filter((role) => role !== undefined);
  if (roles.length === 0 || roles.some((role) => role.isRunning())) return { kind: 'live' };
  const endedBy = roles.some((role) => role.wentWithAccount()) ? 'instance_stopping' : 'exited';
  return { kind: 'ended', endedBy };
}

export function hostView(host: MockHost): ChatHost {
  return structuredClone({
    id: host.id,
    instance: host.instance,
    cwd: host.cwd,
    record: host.record,
    revision: host.revision,
    appVersion: host.appVersion,
    state: hostState(host),
    terminal: host.roles.terminal?.status() ?? null,
    bridge: host.bridgeFailure && {
      state: { kind: 'failed', error: host.bridgeFailure },
      first: 1,
      next: 1,
      size: null,
      hasViewer: false,
    },
    ...codexFields(host),
    engine: host.engine,
    chat: host.chat,
    ...(host.recovery ? { recovery: host.recovery } : {}),
    ...(host.phones.length > 0 ? { phoneTerminals: host.phones } : {}),
    ...terminalFit(host),
  });
}

/** What a host says of a conversation with Codex: whom it is with, and how its link stands. */
function codexFields(host: MockHost): Partial<Pick<ChatHost, 'provider' | 'bridge'>> {
  if (host.provider !== 'codex') return {};
  if (!host.bridge || host.bridgeFailure) return { provider: 'codex' };
  const bridge = { state: host.bridge, first: 1, next: 1, size: null, hasViewer: false };
  return { provider: 'codex', bridge };
}

function terminalFit(host: MockHost): Pick<ChatHost, 'terminalFit'> {
  const fit = host.roles.terminal?.fit();
  return fit ? { terminalFit: fit } : {};
}
