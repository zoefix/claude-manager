import { type Channel, type InvokeArgs, type InvokeOptions, invoke } from '@tauri-apps/api/core';
import { DaemonError, toApiError } from '../errors';
import type {
  ApiError,
  AttachChatHost,
  AttachTerminal,
  ChatAppRequest,
  ChatDesktop,
  ChatEventBatch,
  ChatOpened,
  ChatRef,
  DaemonEvent,
  OpenSshTerminal,
  StreamEvent,
  TailLogs,
  WatchChatParams,
} from '../types';

// The shell's commands (src-tauri/src/commands), one typed function each. Every failure
// becomes a DaemonError, like a daemon error, so the interface handles both the same way.

/** `connection_state` and the `cm://connection` event. */
export interface ShellConnectionState {
  state: 'connecting' | 'connected' | 'reconnecting' | 'incompatible' | 'waitingForKeychain';
  daemonVersion?: string;
}

/** A stream's output: raw bytes (ArrayBuffer, or byte array after postMessage fallback), or a control message. */
export type StreamMessage = ArrayBuffer | number[] | StreamEvent;

/**
 * What a chat watch's Channel carries (`streams/chat.rs`): `watching` first, `error` last. The
 * window acknowledges every message with `chatWatchAck` once it handled it.
 */
export type ChatWatchMessage =
  | { watching: { viewer: string } }
  | { opened: ChatOpened }
  | { events: ChatEventBatch }
  | { desktop: ChatDesktop }
  | { appRequest: ChatAppRequest }
  | { followed: { previous: ChatRef; chat: ChatRef } }
  | { error: ApiError };

/** Whether a stream message is output; accepts both ArrayBuffer and postMessage byte arrays. */
export function isBytes(message: StreamMessage): message is ArrayBuffer | number[] {
  return (
    Object.prototype.toString.call(message) === '[object ArrayBuffer]' || Array.isArray(message)
  );
}

/** Turns a binary IPC response (`ArrayBuffer`, or `number[]` after postMessage fallback) into bytes. */
export function toBytes(value: ArrayBuffer | number[]): Uint8Array<ArrayBuffer> {
  if (Array.isArray(value)) return Uint8Array.from(value);
  return new Uint8Array(value);
}

async function command<T>(name: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  try {
    return await invoke<T>(name, args, options);
  } catch (error) {
    throw new DaemonError(toApiError(error));
  }
}

export const shell = {
  rpc: (method: string, params: unknown) => command<unknown>('rpc', { method, params }),
  subscribe: (channel: Channel<DaemonEvent>) => command<void>('events_subscribe', { channel }),
  connectionState: () => command<ShellConnectionState>('connection_state'),

  /** With `request.host`, the background service holds the session for that chat host. */
  terminalOpen: (request: AttachTerminal, channel: Channel<StreamMessage>) =>
    command<number>('terminal_open', { request, channel }),
  /** A held session again; its handle takes the same commands as an account's. */
  chatHostAttach: (chatHost: AttachChatHost, channel: Channel<StreamMessage>) =>
    command<number>('terminal_open', { chatHost, channel }),
  /** Its handle takes the same write, resize, ack and close commands as an account's. */
  sshTerminalOpen: (request: OpenSshTerminal, channel: Channel<StreamMessage>) =>
    command<number>('ssh_terminal_open', { request, channel }),
  terminalWrite: (handle: number, data: Uint8Array) =>
    command<void>('terminal_write', data, { headers: { 'cm-terminal': String(handle) } }),
  terminalImage: (handle: number, data: Uint8Array) =>
    command<void>('terminal_image', data, { headers: { 'cm-terminal': String(handle) } }),
  terminalClipboardImage: (handle: number) =>
    command<ArrayBuffer | number[]>('terminal_clipboard_image', { handle }),

  terminalResize: (handle: number, cols: number, rows: number) =>
    command<void>('terminal_resize', { handle, cols, rows }),
  /** A held session's size back from the phone that has it, before any input sent after. */
  terminalTakeSize: (handle: number) => command<void>('terminal_take_size', { handle }),
  terminalAck: (handle: number, bytes: number) => command<void>('terminal_ack', { handle, bytes }),
  terminalClose: (handle: number) => command<void>('terminal_close', { handle }),
  /** Leaves a held session running; any other session ends as with `terminalClose`. */
  terminalDetach: (handle: number) => command<void>('terminal_close', { handle, detach: true }),

  logsOpen: (request: TailLogs, channel: Channel<StreamMessage>) =>
    command<number>('logs_open', { request, channel }),
  logsClose: (handle: number) => command<void>('logs_close', { handle }),

  /** `chat.watch` from one place of this window; the shell names the window. */
  chatWatchOpen: (request: WatchChatParams, channel: Channel<ChatWatchMessage>) =>
    command<number>('chat_watch_open', { request, channel }),
  chatWatchAck: (handle: number, messages: number) =>
    command<void>('chat_watch_ack', { handle, messages }),
  chatWatchClose: (handle: number) => command<void>('chat_watch_close', { handle }),
};
