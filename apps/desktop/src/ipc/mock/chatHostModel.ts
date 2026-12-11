// One mock chat host as the background service keeps it, and how `chatHost.list` shows it.
import type { ChatEngine } from '@/gen/proto';
import type {
  ChatHost,
  ChatHostEndedBy,
  ChatHostPhone,
  ChatHostRecovery,
  ChatHostRole,
  ChatHostState,
  ChatRecord,
  ChatRef,
} from '../types';
import { MockImages } from './chatHostLimits';
import type { HeldRole } from './heldRole';

export interface MockHost {
  id: string;
  instance: string;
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
  /** Phones with its terminal open, in the order they opened it. */
  phones: ChatHostPhone[];
}

export function newHost(
  instance: string,
  cwd: string,
  record: ChatRecord,
  appVersion: string,
): MockHost {
  return {
    id: crypto.randomUUID(),
    instance,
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
    bridge: null,
    engine: host.engine,
    chat: host.chat,
    ...(host.recovery ? { recovery: host.recovery } : {}),
    ...(host.phones.length > 0 ? { phoneTerminals: host.phones } : {}),
    ...terminalFit(host),
  });
}

function terminalFit(host: MockHost): Pick<ChatHost, 'terminalFit'> {
  const fit = host.roles.terminal?.fit();
  return fit ? { terminalFit: fit } : {};
}
