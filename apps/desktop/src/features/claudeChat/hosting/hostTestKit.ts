// Test support for held chat tabs: a small stand-in for the daemon's chat hosts (each bridge's
// numbered log, its replay to a viewer, the pictures it keeps) and for the seam the tab side
// installs. Only tests use it; the shared mock daemon does not hold chats.
import type { DaemonClient, HeldTerminalSession, TerminalHandlers } from '@/ipc/client';
import type { ParamsOf } from '@/ipc/methods';
import type {
  AttachChatHost,
  AttachParams,
  ChatHost,
  ChatHostSlot,
  StreamEvent,
} from '@/ipc/types';
import type { HostSeam } from '../hostSeam';
import type { BridgeCommand } from '../protocol';

interface Viewer {
  handlers: TerminalHandlers;
  after: number | undefined;
  isLive: boolean;
  isGone: boolean;
}

interface HeldBridge {
  /** Line n is at index n - 1. */
  lines: string[];
  /** The oldest line still kept. */
  first: number;
  viewer: Viewer | null;
  /** What the app wrote to the bridge's stdin, as it wrote it. */
  input: string[];
  closes: number;
}

const encoder = new TextEncoder();

export function heldDaemon() {
  const bridges = new Map<string, HeldBridge>();
  const images = new Map<string, { host: string; mediaType: string; data: string }>();
  const plain: { params: AttachParams; handlers: TerminalHandlers; input: string[] }[] = [];
  const started: { params: AttachParams; slot: ChatHostSlot }[] = [];
  const attached: AttachChatHost[] = [];
  let nextImage = 1;

  const bridgeOf = (host: string): HeldBridge => {
    const known = bridges.get(host);
    if (known) return known;
    const fresh: HeldBridge = { lines: [], first: 1, viewer: null, input: [], closes: 0 };
    bridges.set(host, fresh);
    return fresh;
  };
  const watch = (host: string, viewer: Viewer): HeldTerminalSession => {
    const bridge = bridgeOf(host);
    const before = bridge.viewer;
    bridge.viewer = viewer;
    if (before && !before.isGone) {
      before.isGone = true;
      before.handlers.onEvent({ detached: { reason: 'taken_over' } });
    }
    return {
      write: (data) => {
        if (!viewer.isGone) bridge.input.push(String(data));
      },
      pasteImage: async () => {},
      captureClipboardImage: async () => null,
      resize() {},
      takeSize() {},
      ack() {},
      close: () => {
        viewer.isGone = true;
        bridge.closes += 1;
      },
      detach: () => {
        viewer.isGone = true;
      },
    };
  };
  const deliver = (viewer: Viewer, line: string) =>
    viewer.handlers.onData(encoder.encode(`${line}\n`));
  const event = (host: string, sent: StreamEvent) => {
    const viewer = bridgeOf(host).viewer;
    if (viewer && !viewer.isGone) viewer.handlers.onEvent(sent);
  };

  const client = {
    attachTerminal(params: AttachParams, handlers: TerminalHandlers) {
      const input: string[] = [];
      plain.push({ params, handlers, input });
      return {
        write: (data: string | Uint8Array) => input.push(String(data)),
        pasteImage: async () => {},
        captureClipboardImage: async () => null,
        resize() {},
        ack() {},
        close() {},
      };
    },
    startHeldTerminal(params: AttachParams, slot: ChatHostSlot, handlers: TerminalHandlers) {
      started.push({ params, slot });
      return watch(slot.id, { handlers, after: undefined, isLive: true, isGone: false });
    },
    attachChatHost(params: AttachChatHost, handlers: TerminalHandlers) {
      attached.push(params);
      return watch(params.host, { handlers, after: params.after, isLive: false, isGone: false });
    },
    call: (async (method: string, params: unknown) => {
      if (method === 'chatHost.putImage') {
        const { host, data } = params as ParamsOf<'chatHost.putImage'>;
        const id = `img${nextImage++}`;
        images.set(id, { host, mediaType: 'image/png', data });
        return { id, mediaType: 'image/png' };
      }
      const { image } = params as ParamsOf<'chatHost.image'>;
      if (method === 'chatHost.dropImage') {
        images.delete(image);
        return null;
      }
      const kept = images.get(image);
      if (method !== 'chatHost.image' || !kept) throw new Error('not_found');
      return { id: image, mediaType: kept.mediaType, data: kept.data };
    }) as DaemonClient['call'],
  };

  return {
    client,
    plain,
    started,
    attached,
    images,
    /** The started bridge's session is open: it reads its program and `init` now. */
    open(host: string) {
      event(host, { ready: {} });
    },
    /** The bridge writes a line: kept, and heard at once by a viewer that is live. */
    say(host: string, message: unknown) {
      const line = JSON.stringify(message);
      const bridge = bridgeOf(host);
      bridge.lines.push(line);
      const { viewer } = bridge;
      if (viewer?.isLive && !viewer.isGone) deliver(viewer, line);
    },
    /** Replays the kept lines after the viewer's `after` (or from the oldest), then goes live. */
    replay(host: string) {
      const bridge = bridgeOf(host);
      const { viewer } = bridge;
      if (!viewer || viewer.isGone) throw new Error(`nobody watches ${host}`);
      const from = Math.max(bridge.first, (viewer.after ?? 0) + 1);
      const next = bridge.lines.length + 1;
      viewer.handlers.onEvent({ replay: { from, next, snapshot: 0 } });
      for (let seq = from; seq < next; seq += 1) deliver(viewer, bridge.lines[seq - 1] ?? '');
      viewer.isLive = true;
      viewer.handlers.onEvent({ live: { next } });
    },
    /** Keeps only the lines from `first` on, as a log that went past its limit. */
    cut(host: string, first: number) {
      bridgeOf(host).first = first;
    },
    lag(host: string) {
      const viewer = bridgeOf(host).viewer;
      if (!viewer) return;
      viewer.isGone = true;
      viewer.handlers.onEvent({ detached: { reason: 'lagged' } });
    },
    /** What the app wrote to the bridge, each line parsed; the program's source is a string. */
    written(host: string): BridgeCommand[] {
      return bridgeOf(host).input.map((line) => JSON.parse(line));
    },
    clearWritten(host: string) {
      bridgeOf(host).input.length = 0;
    },
    closes: (host: string) => bridgeOf(host).closes,
    lineCount: (host: string) => bridgeOf(host).lines.length,
  };
}

export type HeldDaemon = ReturnType<typeof heldDaemon>;

/** A host as `chatHost.list` gives it; both roles run unless `patch` says otherwise. */
export function chatHostOf(id: string, patch: Partial<ChatHost> = {}): ChatHost {
  const running = {
    state: { kind: 'running' as const },
    first: 1,
    next: 1,
    size: null,
    hasViewer: false,
  };
  return {
    id,
    instance: 'account',
    cwd: '/work',
    record: {},
    revision: 1,
    appVersion: '1.0.0',
    state: { kind: 'live' },
    terminal: { ...running, size: { cols: 80, rows: 24 } },
    bridge: running,
    engine: 'app',
    chat: null,
    ...patch,
  };
}

/** The seam the tab side installs, keeping each tab's chat part as the host would. */
export function fakeSeam(client: HostSeam['client'], appVersion = '1.0.0') {
  const records = new Map<string, unknown>();
  const patches: { tabId: string; value: unknown; isImmediate: boolean }[] = [];
  const hosts = new Map<string, string>();
  const listeners = new Set<(tabId: string, host: ChatHost) => void>();
  const seam: HostSeam = {
    recordOf: (tabId) => records.get(tabId),
    patchRecord: (tabId, value, options) => {
      records.set(tabId, value);
      patches.push({ tabId, value, isImmediate: options?.immediate === true });
    },
    onHostRestored: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    hostOf: (tabId) => hosts.get(tabId) ?? null,
    client,
    appVersion,
  };
  return {
    seam,
    records,
    patches,
    hosts,
    restore(tabId: string, host: ChatHost) {
      for (const listener of listeners) listener(tabId, host);
    },
  };
}
