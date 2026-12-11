import { Channel } from '@tauri-apps/api/core';
import type { HeldTerminalSession, TerminalHandlers, TerminalSession } from '../client';
import { toApiError } from '../errors';
import type { AttachChatHost, AttachParams, ChatHostSlot, OpenSshTerminal } from '../types';
import { isBytes, type StreamMessage, shell } from './shell';

/** Larger input (a big paste) goes out in pieces of this size. */
const WRITE_CHUNK = 64 * 1024;

type Operation =
  | { kind: 'write'; data: Uint8Array }
  | { kind: 'resize'; cols: number; rows: number }
  | { kind: 'takeSize' }
  | {
      kind: 'image';
      data: Uint8Array;
      isCurrent: () => boolean;
      resolve: (pasted: boolean) => void;
      reject: (error: unknown) => void;
    };

/** An account's terminal session through the shell. */
export function attachTerminal(params: AttachParams, handlers: TerminalHandlers): TerminalSession {
  return attachStream((channel) => shell.terminalOpen(params, channel), handlers, true);
}

/** A login shell on a registered SSH server; the same stream, without images. */
export function attachSshTerminal(
  params: OpenSshTerminal,
  handlers: TerminalHandlers,
): TerminalSession {
  return attachStream((channel) => shell.sshTerminalOpen(params, channel), handlers, false);
}

/** A chat tab's session, started as `host`'s role and held by the background service. */
export function startHeldTerminal(
  params: AttachParams,
  host: ChatHostSlot,
  handlers: TerminalHandlers,
): HeldTerminalSession {
  return attachStream(
    (channel) => shell.terminalOpen({ ...params, host }, channel),
    handlers,
    host.role === 'terminal',
  );
}

/** A held session again: its replay, then live output. Only `claude`'s terminal takes images. */
export function attachChatHost(
  params: AttachChatHost,
  handlers: TerminalHandlers,
): HeldTerminalSession {
  return attachStream(
    (channel) => shell.chatHostAttach(params, channel),
    handlers,
    params.role === 'terminal',
  );
}

/**
 * A terminal stream through the shell. Input and size changes keep their order: each waits
 * for the one before it, and keystrokes typed meanwhile go out together. Everything sent
 * before the session's handle is known waits for it, and so does leaving it.
 */
function attachStream(
  open: (channel: Channel<StreamMessage>) => Promise<number>,
  handlers: TerminalHandlers,
  allowsImages: boolean,
): HeldTerminalSession {
  const encoder = new TextEncoder();
  const queue: Operation[] = [];
  let handle: number | null = null;
  let isClosed = false;
  // A held session's program goes on when the window detaches instead of closing.
  let isDetached = false;
  let isSending = false;
  let imagePending = false;
  let rejectImage: ((error: unknown) => void) | null = null;
  let capturing = false;

  const channel = new Channel<StreamMessage>((message) => {
    if (isClosed) return;
    if (isBytes(message)) handlers.onData(new Uint8Array(message));
    else handlers.onEvent(message);
  });

  const next = (): Operation | undefined => {
    const first = queue.shift();
    if (first?.kind !== 'write') return first;
    // Merge the writes waiting behind this one, up to a chunk.
    let data = first.data;
    for (let following = queue[0]; following?.kind === 'write'; following = queue[0]) {
      if (data.length + following.data.length > WRITE_CHUNK) break;
      queue.shift();
      const merged = new Uint8Array(data.length + following.data.length);
      merged.set(data);
      merged.set(following.data, data.length);
      data = merged;
    }
    return { kind: 'write', data };
  };

  const pump = async (opened: number) => {
    if (isSending) return;
    isSending = true;
    try {
      for (let operation = next(); operation && !isClosed; operation = next()) {
        if (operation.kind === 'write') await shell.terminalWrite(opened, operation.data);
        else if (operation.kind === 'resize')
          await shell.terminalResize(opened, operation.cols, operation.rows);
        else if (operation.kind === 'takeSize') await shell.terminalTakeSize(opened);
        else {
          try {
            if (!operation.isCurrent()) {
              operation.resolve(false);
              continue;
            }
            await shell.terminalImage(opened, operation.data);
            operation.resolve(true);
          } catch (error) {
            // A rejected image is not a failed terminal; typing can continue.
            operation.reject(error);
          } finally {
            imagePending = false;
            rejectImage = null;
          }
        }
      }
    } catch {
      // The session ended; its last event already says why.
      queue.length = 0;
      rejectImage?.(toApiError({ code: 'disconnected', message: 'the terminal ended' }));
      rejectImage = null;
      imagePending = false;
    } finally {
      isSending = false;
    }
  };

  const enqueue = (operation: Operation) => {
    if (isClosed) return;
    queue.push(operation);
    if (handle !== null) void pump(handle);
  };

  const pasteImage = (data: Uint8Array, isCurrent: () => boolean): Promise<boolean> => {
    if (
      !allowsImages ||
      isClosed ||
      imagePending ||
      data.length === 0 ||
      data.length > 8 * 1024 * 1024
    ) {
      return Promise.reject(
        toApiError({
          code: 'invalid_request',
          message: 'this terminal cannot paste another image yet',
        }),
      );
    }
    imagePending = true;
    return new Promise<boolean>((resolve, reject) => {
      rejectImage = reject;
      enqueue({ kind: 'image', data: data.slice(), isCurrent, resolve, reject });
    });
  };

  const release = (opened: number) => {
    const released = isDetached ? shell.terminalDetach(opened) : shell.terminalClose(opened);
    void released.catch(() => {});
  };

  const leave = (detach: boolean) => {
    if (isClosed) return;
    isClosed = true;
    isDetached = detach;
    queue.length = 0;
    rejectImage?.(toApiError({ code: 'cancelled', message: 'the terminal closed' }));
    rejectImage = null;
    imagePending = false;
    if (handle !== null) release(handle);
  };

  open(channel)
    .then((opened) => {
      handle = opened;
      if (isClosed) release(opened);
      else void pump(opened);
    })
    .catch((error: unknown) => {
      rejectImage?.(toApiError(error));
      rejectImage = null;
      imagePending = false;
      if (!isClosed) handlers.onEvent({ error: toApiError(error) });
    });

  return {
    pasteImage: (png, isCurrent = () => true) => pasteImage(png, isCurrent).then(() => {}),
    async captureClipboardImage() {
      if (!allowsImages || isClosed || capturing || imagePending || handle === null) {
        throw toApiError({
          code: 'invalid_request',
          message: 'images need a ready Claude terminal',
        });
      }
      capturing = true;
      try {
        const bytes = new Uint8Array(await shell.terminalClipboardImage(handle));
        if (isClosed || bytes.length === 0) return null;
        if (bytes.length > 8 * 1024 * 1024)
          throw toApiError({
            code: 'invalid_request',
            message: 'the clipboard image is too large',
          });
        return bytes;
      } finally {
        capturing = false;
      }
    },
    write(data) {
      const bytes = typeof data === 'string' ? encoder.encode(data) : data;
      for (let start = 0; start < bytes.length; start += WRITE_CHUNK) {
        enqueue({ kind: 'write', data: bytes.subarray(start, start + WRITE_CHUNK) });
      }
    },
    resize(cols, rows) {
      enqueue({ kind: 'resize', cols, rows });
    },
    takeSize() {
      enqueue({ kind: 'takeSize' });
    },
    ack(bytes) {
      if (handle !== null && !isClosed && bytes > 0) {
        void shell.terminalAck(handle, bytes).catch(() => {});
      }
    },
    close: () => leave(false),
    detach: () => leave(true),
  };
}
