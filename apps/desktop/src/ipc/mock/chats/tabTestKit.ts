// Test support for the chat tabs' conversations in the mock: opens a tab the way the app does (a
// host, then `chat.start`), watches its conversation and folds what it hears into what the view
// would show, and watches its terminal the way the pane does, attaching again after a relaunch.
import { saidProvider } from '@/features/claudeChat/provider';
import type {
  ChatAction,
  ChatControls,
  ChatEvent,
  ChatItem,
  ChatRef,
  ChatStatus,
  KeptCopy,
  QueuedMessage,
  StartChat,
  StreamEvent,
} from '@/gen/proto';
import type { ApiError } from '../../types';
import { HOME, ids } from '../fixtures';
import type { MockConnection } from '../index';

export const APP = `${HOME}/Developer/app`;

let count = 0;
const nextKey = (what: string) => {
  count += 1;
  return `${what}-${count}`;
};

export interface OpenedTab {
  host: string;
  chat: ChatRef;
}

/** Opens a chat tab: its host, then the daemon's start of its conversation there. */
export async function openTab(
  connection: MockConnection,
  options: Partial<Omit<StartChat, 'host' | 'key'>> = {},
): Promise<OpenedTab> {
  const { client } = connection;
  const instance = options.instance ?? ids.work;
  const folder = options.folder ?? APP;
  const host = await client.call('chatHost.create', {
    instance,
    cwd: folder,
    record: { v: 2, tab: { id: nextKey('tab'), order: 0, title: 'app' } },
    ...saidProvider(options.provider),
  });
  const started = await client.call('chat.start', {
    instance,
    folder,
    text: '',
    images: [],
    ...options,
    key: nextKey('start'),
    host: host.id,
  });
  return { host: host.id, chat: started.chat };
}

/** What one watch of a conversation heard, and the conversation as it stands from that. */
export class TabWatch {
  epoch = '';
  items: ChatItem[] = [];
  status: ChatStatus | null = null;
  controls: ChatControls | null = null;
  queue: QueuedMessage[] = [];
  earlier: string | undefined;
  /** What it shows comes from what the computer kept of the conversation. */
  kept: KeptCopy | undefined;
  viewer: string | null = null;
  desktops = 0;
  cli: string | undefined;
  ended: string | null = null;
  endedWith: ApiError | null = null;
  followed: ChatRef | null = null;
  readonly events: ChatEvent[] = [];
  readonly close: () => void;

  constructor(connection: MockConnection, chat: ChatRef) {
    const watch = connection.client.watchChat(
      { chat, place: 'tab' },
      {
        onWatching: (viewer) => {
          this.viewer = viewer;
        },
        onOpened: (opened) => {
          if (opened.kind === 'snapshot') {
            this.epoch = opened.epoch;
            this.items = opened.items;
            this.status = opened.status;
            this.controls = opened.controls;
            this.queue = opened.queue;
            this.earlier = opened.earlier;
            this.kept = opened.kept;
          } else if (opened.kind === 'events') {
            for (const event of opened.events) this.take(event);
          }
        },
        onEvents: (batch) => {
          for (const event of batch.events) this.take(event);
        },
        onDesktop: (desktop) => {
          this.desktops += 1;
          this.cli = desktop.cli;
        },
        onFollowed: ({ chat: own }) => {
          this.followed = own;
        },
        onEnd: (error) => {
          this.endedWith = error;
        },
      },
    );
    this.close = () => watch.close();
  }

  /** The items by kind, a text's or a notice's words after a colon. */
  shown(): string[] {
    return this.items.map(({ body }) => {
      if (body.kind === 'user' || body.kind === 'assistant') return `${body.kind}:${body.text}`;
      if (body.kind === 'notice') return `notice:${body.code}:${body.params.detail ?? ''}`;
      if (body.kind === 'card') return `card:${body.ask.kind}:${body.state.state}`;
      if (body.kind === 'turnEnd') return `turnEnd:${body.reason}`;
      return body.kind;
    });
  }

  private take(event: ChatEvent): void {
    this.events.push(event);
    const { body } = event;
    switch (body.kind) {
      case 'itemAdded':
        this.items = [...this.items, body.item];
        break;
      case 'itemChanged':
        this.items = this.items.map((item) => (item.id === body.item.id ? body.item : item));
        break;
      case 'textAppended':
        this.items = this.items.map((item) =>
          item.id === body.id && item.body.kind === 'assistant'
            ? { ...item, body: { ...item.body, text: item.body.text + body.text } }
            : item,
        );
        break;
      case 'statusChanged':
        this.status = body.status;
        break;
      case 'controlsChanged':
        this.controls = body.controls;
        break;
      case 'queueChanged':
        this.queue = body.queue;
        break;
      case 'ended':
        this.ended = body.reason;
        break;
      default:
        break;
    }
  }
}

/** A command to the conversation, a fresh key each time. */
export function command(connection: MockConnection, chat: ChatRef, action: ChatAction) {
  return connection.client.call('chat.command', { chat, key: nextKey('command'), action });
}

export const send = (text: string): ChatAction => ({
  kind: 'send',
  text,
  images: [],
  when: 'queue',
});

/** The terminal pane of a tab: what it heard, attaching again to the next `claude` as it does. */
export class PaneWatch {
  readonly heard: (string | StreamEvent)[] = [];
  attaches = 0;
  private readonly decoder = new TextDecoder();

  constructor(
    private readonly connection: MockConnection,
    private readonly host: string,
  ) {
    this.attach();
  }

  /** What it heard by kind: `text`, or the event's name. */
  kinds(): string[] {
    return this.heard.map((item) =>
      typeof item === 'string' ? 'text' : (Object.keys(item)[0] ?? ''),
    );
  }

  text(): string {
    return this.heard.filter((item): item is string => typeof item === 'string').join('');
  }

  private attach(): void {
    this.attaches += 1;
    this.connection.client.attachChatHost(
      { host: this.host, role: 'terminal' },
      {
        onEvent: (event) => {
          this.heard.push(event);
          if ('detached' in event && event.detached.reason === 'relaunched') this.attach();
        },
        onData: (data) => this.heard.push(this.decoder.decode(data)),
      },
    );
  }
}
