import { Channel } from '@tauri-apps/api/core';
import type { LogTail } from '../client';
import type { TailLogs } from '../types';
import { isBytes, type StreamMessage, shell, toBytes } from './shell';

/** The daemon's log, line by line. Chunks may split a line; the rest waits for the next. */
export function tailLogs(params: TailLogs, onLine: (line: string) => void): LogTail {
  const decoder = new TextDecoder();
  let partial = '';
  let handle: number | null = null;
  let isClosed = false;

  const emit = (text: string) => {
    const lines = (partial + text).split('\n');
    partial = lines.pop() ?? '';
    for (const line of lines) if (line.length > 0) onLine(line);
  };

  const channel = new Channel<StreamMessage>((message) => {
    if (isClosed) return;
    if (isBytes(message)) {
      emit(decoder.decode(toBytes(message), { stream: true }));
    } else if ('exit' in message || 'error' in message) {
      emit(`${decoder.decode()}\n`);
    }
  });

  shell
    .logsOpen(params, channel)
    .then((opened) => {
      handle = opened;
      if (isClosed) void shell.logsClose(opened).catch(() => {});
    })
    .catch((error: unknown) => console.warn('Could not read the log.', error));

  return {
    close() {
      if (isClosed) return;
      isClosed = true;
      if (handle !== null) void shell.logsClose(handle).catch(() => {});
    },
  };
}
