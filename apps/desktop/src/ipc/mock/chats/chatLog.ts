// A conversation the preview's daemon runs, as its engine's log keeps it: the items, the numbered
// events, and what every watcher hears of each change. The 駕駛員 conversations and the chat tabs
// both keep theirs here.
import type { ChatEvent, ChatEventBody, ChatItem, ChatStatus, QueuedMessage } from '@/gen/proto';
import type { ChatWatchHandlers } from '../../client';
import type { ChatRef } from '../../types';
import type { MockRuntime } from '../runtime';

export const IDLE: ChatStatus = { state: 'idle', isLive: true, turnTokens: 0 };
/** It is over: only its record is left to read. */
export const ENDED: ChatStatus = {
  state: 'finished',
  isLive: false,
  turnTokens: 0,
  cannotSend: 'notRunning',
};

/** Events kept for a watch that opens again after the last one it had. */
const KEPT_EVENTS = 500;

export interface ChatWatcher {
  chat: ChatRef;
  handlers: ChatWatchHandlers;
}

export interface LoggedChat {
  epoch: string;
  items: ChatItem[];
  events: ChatEvent[];
  status: ChatStatus;
  /** What waits for the turn to end, or for Claude Code to start. */
  queue: QueuedMessage[];
  watchers: Set<ChatWatcher>;
}

export function loggedChat(epoch: string, items: ChatItem[] = []): LoggedChat {
  return { epoch, items, events: [], status: IDLE, queue: [], watchers: new Set() };
}

const randomPart = () => Math.random().toString(36).slice(2, 7);

export class ChatLog {
  /** `prefix` starts the ids of the items it adds. */
  constructor(
    private readonly runtime: MockRuntime,
    private readonly prefix: string,
  ) {}

  next(chat: LoggedChat): number {
    return (chat.events.at(-1)?.seq ?? 0) + 1;
  }

  emit(chat: LoggedChat, body: ChatEventBody): void {
    const event: ChatEvent = {
      seq: this.next(chat),
      at: this.runtime.timestamp(),
      body: structuredClone(body),
    };
    chat.events.push(event);
    if (chat.events.length > KEPT_EVENTS) chat.events.shift();
    for (const watcher of chat.watchers) {
      watcher.handlers.onEvents({
        chat: watcher.chat,
        epoch: chat.epoch,
        events: [event],
        next: this.next(chat),
      });
    }
  }

  add(chat: LoggedChat, body: ChatItem['body']): ChatItem {
    const item: ChatItem = {
      id: `${this.prefix}-${chat.items.length}-${randomPart()}`,
      order: (chat.items.at(-1)?.order ?? 0) + 1,
      at: this.runtime.timestamp(),
      body,
    };
    chat.items.push(item);
    this.emit(chat, { kind: 'itemAdded', item });
    return item;
  }

  /** More of a streaming item's text: a snapshot taken now holds all of it so far. */
  append(chat: LoggedChat, id: string, text: string): void {
    chat.items = chat.items.map((one) =>
      one.id === id && 'text' in one.body
        ? { ...one, body: { ...one.body, text: one.body.text + text } }
        : one,
    );
    this.emit(chat, { kind: 'textAppended', id, text });
  }

  change(chat: LoggedChat, item: ChatItem): void {
    chat.items = chat.items.map((one) => (one.id === item.id ? item : one));
    this.emit(chat, { kind: 'itemChanged', item });
  }

  setStatus(chat: LoggedChat, status: ChatStatus): void {
    chat.status = status;
    this.emit(chat, { kind: 'statusChanged', status });
  }

  setQueue(chat: LoggedChat, queue: QueuedMessage[]): void {
    chat.queue = queue;
    this.emit(chat, { kind: 'queueChanged', queue: structuredClone(queue) });
  }

  queued(chat: LoggedChat, key: string, text: string): QueuedMessage {
    return {
      id: `queued-${chat.items.length}-${randomPart()}`,
      key,
      text,
      images: [],
      isFailed: false,
    };
  }
}
