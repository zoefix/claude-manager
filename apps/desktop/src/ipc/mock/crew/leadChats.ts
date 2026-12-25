// The 駕駛員 main conversations on the daemon's chat engine (docs/crew.md, 協作頁怎麼看): a
// goal's `chat` is watched with `chat.watch` and talked to with `chat.command`, the same session
// on whichever lead runs it. A message gets a reply streamed a few words at a time; one sent while
// a turn runs is read in it (`leadReach.ts`). As the daemon does, what it sends itself (key
// `lead-…`: a goal's first message, the person's of `crew.sendGoal`) waits in the conversation's
// queue until its Claude Code said hello, which the desktop frame shows as the plugin's version. Each runs in a terminal of its own, where a menu turns
// messages away until it closes (`leadMenus.ts`); a message that tells 駕駛員 to ask something gets
// a question card (AskUserQuestion), and the turn waits on it.
import { leadNotesOf } from '@/features/claudeChat/crew/leadNotes';
import { takesCommands } from '@/features/claudeChat/provider';
import type {
  CardAnswer,
  ChatDesktopCommand,
  ChatImage,
  ChatItem,
  ChatStatus,
  Provider,
} from '@/gen/proto';
import type {
  ChatWatch,
  ChatWatchHandlers,
  HeldTerminalSession,
  TerminalHandlers,
} from '../../client';
import { apiError, DaemonError } from '../../errors';
import type { MethodName } from '../../methods';
import type { ChatCommand, ChatRef, WatchChatParams } from '../../types';
import { ChatLog, IDLE } from '../chats/chatLog';
import { streamReply } from '../chats/chatReply';
import { openWatch } from '../chats/chatWatch';
import { sayingProvider } from '../chats/codexStart';
import { TabImages } from '../chats/tabImages';
import type { MockRuntime } from '../runtime';
import { rankFiles } from '../scripts/chatFiles';
import { askAnswered, askCard, isAskRequest } from './leadDesktop';
import { type Conversation, madeConversation } from './leadLog';
import { LeadMenus } from './leadMenus';
import { type Busy, LeadReach } from './leadReach';

type AnyHandler = (params: unknown) => unknown;

/** How long a new goal's Claude Code takes to start: long enough to see in the preview. */
const START_MS = { live: 2500, quiet: 400 } as const;

/** What 駕駛員 answers the person in the preview: it repeats their words, never the daemon's own. */
function leadReply(text: string): string {
  const asked = leadNotesOf(text).said.trim().split('\n')[0]?.slice(0, 40);
  return `${asked ? `收到「${asked}」。` : '收到。'}我先看看成員手上的工作，再決定要不要拆成新的任務；有需要你決定的地方會直接問你。\n\n目前後端和前端都有事在做，測試要等它們做完。我會先把不互相影響的部分派出去，其餘排在後面，做完一併驗證再合起來。`;
}

export class MockLeadChats {
  /** What `crew.addImage` took for a goal's messages. */
  readonly images = new TabImages();
  private readonly conversations = new Map<string, Conversation>();
  private readonly answerListeners = new Set<(session: string) => void>();
  private readonly log: ChatLog;
  private readonly menus: LeadMenus;
  private readonly reach: LeadReach;

  constructor(private readonly runtime: MockRuntime) {
    this.log = new ChatLog(runtime, 'lead-new');
    this.reach = new LeadReach(runtime, this.log, (conversation, text, isNewTurn) => {
      if (isNewTurn) this.begin(conversation);
      this.answerTo(conversation, text);
    });
    this.menus = new LeadMenus(runtime, this.log, (conversation) => this.sendNext(conversation));
  }

  private find(session: string): Conversation | undefined {
    return this.conversations.get(session.toLowerCase());
  }

  /** Since when a menu has held the conversation's terminal, for its goal's `menuSince`. */
  menuSinceOf(session: string): string | undefined {
    return this.find(session)?.menuSince ?? undefined;
  }

  /** Hears whenever a menu starts or stops holding a conversation's terminal. */
  onMenuChange(listener: (session: string) => void): () => void {
    return this.menus.onChange(listener);
  }

  /** Hears whenever the person answered the card a conversation's turn waited on. */
  onAnswered(listener: (session: string) => void): () => void {
    this.answerListeners.add(listener);
    return () => void this.answerListeners.delete(listener);
  }

  /** `chatHost.attach` of a lead's terminal; null for a host of no lead's. */
  attachTerminal(host: string, handlers: TerminalHandlers): HeldTerminalSession | null {
    return this.menus.attach(this.conversations.values(), host, handlers);
  }

  /** The owner's report: `/mcp`'s menu holds the terminal since `minutesAgo` minutes. */
  holdInMenu(session: string, minutesAgo = 4): void {
    const conversation = this.find(session);
    if (conversation) this.menus.hold(conversation, minutesAgo);
  }

  /**
   * A goal just started with `text`: its first message waits in the queue, as the daemon's own
   * send, until the lead's Claude Code is up; then it goes in and 駕駛員 answers.
   */
  start(session: string, text: string, images?: readonly string[], provider?: Provider): void {
    const conversation = madeConversation(session, [], provider);
    conversation.isReady = false;
    this.conversations.set(session, conversation);
    this.hear(session, text, images);
    const wait = this.runtime.options.live ? START_MS.live : START_MS.quiet;
    this.runtime.schedule(wait, () => this.becomeReady(conversation));
  }

  /** Its lead's Claude Code starts again: what is said waits until `ready`. */
  restart(session: string): void {
    const conversation = this.find(session);
    if (!conversation) return;
    conversation.isReady = false;
    this.log.setStatus(conversation, IDLE);
  }

  ready(session: string): void {
    const conversation = this.find(session);
    if (conversation) this.becomeReady(conversation);
  }

  /** The person's words for the goal (`crew.sendGoal`), under a key of the daemon's own. */
  hear(session: string, text: string, images?: readonly string[], said = 'first'): void {
    const conversation = this.find(session);
    if (!conversation) return;
    if (conversation.terminal?.isHeld()) this.menus.turnAway(conversation, text);
    else
      this.take(
        conversation,
        `lead-${crypto.randomUUID().slice(0, 12)}-${said}`,
        text,
        this.images.take(images ?? []),
      );
  }

  /** For the preview and the tests: what its lead is at, which keeps it from its next step. */
  keepBusy(session: string, busy: Busy): void {
    const conversation = this.find(session);
    if (conversation) this.reach.keepBusy(conversation, busy);
  }

  /** A conversation the preview holds beside the goals' own, such as a crew task's. */
  put(session: string, items: ChatItem[], status?: ChatStatus, provider?: Provider): void {
    const conversation = madeConversation(session, items, provider);
    const waiting = items.find(
      ({ body }) => body.kind === 'card' && body.state.state === 'pending',
    );
    conversation.asking = waiting?.id ?? null;
    if (status) {
      conversation.status = status;
      conversation.isMember = true;
    }
    this.conversations.set(session.toLowerCase(), conversation);
  }

  /** The person's words reach it outside its own box (`crew.send`), and it answers. */
  tell(session: string, text: string): void {
    const conversation = this.find(session);
    if (conversation) this.say(conversation, text);
  }

  /** Its turn is interrupted (`crew.stopGoal`). */
  interrupt(session: string): void {
    const conversation = this.find(session);
    if (conversation) this.log.setStatus(conversation, IDLE);
  }

  /** Its Claude Code said hello: watchers get the desktop frame, and what waited goes in. */
  becomeReady(conversation: Conversation): void {
    conversation.isReady = true;
    for (const watcher of conversation.watchers) {
      watcher.handlers.onDesktop?.(this.menus.frame(conversation, watcher.chat));
    }
    this.sendNext(conversation);
  }

  /** The queue's head goes in when nothing holds it back; a failed one waits to be sent. */
  private sendNext(conversation: Conversation): void {
    if (!conversation.isReady || conversation.status.state !== 'idle') return;
    const [next, ...rest] = conversation.queue;
    if (!next || next.isFailed) return;
    this.log.setQueue(conversation, rest);
    this.say(conversation, next.text, next.images, true);
    for (const entry of rest) this.reach.hand(conversation, entry);
  }

  /** A message goes in at once: said when nothing runs, else handed; held until the hello. */
  private take(
    conversation: Conversation,
    key: string,
    text: string,
    images: ChatImage[] = [],
  ): number {
    const isBusy = conversation.status.state !== 'idle';
    if (conversation.isReady && !isBusy && conversation.queue.length === 0) {
      this.say(conversation, text, images);
      return 0;
    }
    const queued = this.log.queued(conversation, key, text);
    const entry = { ...queued, images, stage: 'waiting' as const };
    this.log.setQueue(conversation, [...conversation.queue, entry]);
    if (conversation.isReady && isBusy) this.reach.hand(conversation, entry);
    return conversation.queue.length;
  }

  isLead(chat: ChatRef | undefined): boolean {
    return chat !== undefined && this.find(chat.session) !== undefined;
  }

  watch(params: WatchChatParams, handlers: ChatWatchHandlers): ChatWatch | null {
    const conversation = this.find(params.chat.session);
    if (!conversation) return null;
    const saying = sayingProvider(conversation.provider, handlers);
    return openWatch(this.runtime, conversation, this.log, params, saying, {
      viewer: 'main:team',
      chat: () => params.chat,
      title: () => '',
      cwd: () => '',
      controls: () => ({ modes: [], models: [], efforts: [] }),
      earlier: () => undefined,
      desktop: (chat) => (conversation.isReady ? this.menus.frame(conversation, chat) : null),
    });
  }

  handlers(base: Partial<Record<MethodName, AnyHandler>>): Partial<Record<MethodName, AnyHandler>> {
    const passOn = (method: MethodName, params: unknown) => {
      const handler = base[method];
      if (!handler) throw new DaemonError(apiError('invalid_request', method));
      return handler(params);
    };
    const own = (params: unknown) => this.find((params as { chat?: ChatRef }).chat?.session ?? '');
    return {
      'chat.command': (params) => {
        const conversation = own(params);
        if (!conversation) return passOn('chat.command', params);
        return this.command(conversation, params as ChatCommand);
      },
      // The lead's bridge lists its folder for `@`, as an account chat's does.
      'chat.ask': (params) => {
        if (!own(params)) return passOn('chat.ask', params);
        const { question } = params as { question: { type?: unknown; query?: unknown } };
        if (question.type !== 'list_files') {
          throw new DaemonError(
            apiError('invalid_request', 'not in this conversation', { reason: 'unsupported' }),
          );
        }
        const query = typeof question.query === 'string' ? question.query.slice(0, 200) : '';
        return { replies: [{ type: 'files', entries: rankFiles(query, 24), isPartial: false }] };
      },
      'chat.desktopCommand': (params) => {
        const conversation = own(params);
        if (!conversation) return passOn('chat.desktopCommand', params);
        return this.menus.command(params as ChatDesktopCommand, conversation);
      },
      'chat.image': (params) => {
        if (!own(params)) return passOn('chat.image', params);
        return this.images.read((params as { image: string }).image);
      },
      'chat.seen': (params) => (own(params) ? null : passOn('chat.seen', params)),
      'chat.items': (params) => (own(params) ? { items: [] } : passOn('chat.items', params)),
    };
  }

  private command(conversation: Conversation, { action, key }: ChatCommand) {
    switch (action.kind) {
      case 'send': {
        // Commands are typed into the terminal, as the daemon types them.
        if (takesCommands(conversation.provider) && action.text.startsWith('/')) {
          this.menus.type(conversation, action.text);
          return { outcome: 'done' };
        }
        if (conversation.terminal?.isHeld()) {
          this.menus.turnAway(conversation, action.text);
          return { outcome: 'done' };
        }
        const position = this.take(conversation, key, action.text);
        return position > 0 ? { outcome: 'queued', position } : { outcome: 'done' };
      }
      case 'answer':
        this.answer(conversation, action.card, action.answer);
        return { outcome: 'done' };
      case 'unqueue': {
        const entry = conversation.queue.find((one) => one.id === action.entry);
        if (!entry) {
          throw new DaemonError(
            apiError('invalid_request', 'no such entry in the queue', { reason: 'noEntry' }),
          );
        }
        this.log.setQueue(
          conversation,
          conversation.queue.filter((one) => one.id !== action.entry),
        );
        return action.isBackToBox
          ? { outcome: 'withdrawn', text: entry.text, images: entry.images }
          : { outcome: 'done' };
      }
      case 'stop':
        if (conversation.isMember || !this.reach.interrupt(conversation)) {
          this.log.setStatus(conversation, IDLE);
          this.sendNext(conversation);
        }
        return { outcome: 'done' };
      default:
        throw new DaemonError(
          apiError('invalid_request', 'not in this conversation', { reason: 'unsupported' }),
        );
    }
  }

  /** The person's message, then 駕駛員's reply coming a few words at a time. */
  private say(
    conversation: Conversation,
    text: string,
    images: ChatImage[] = [],
    fromQueue = false,
  ): void {
    this.log.add(conversation, { kind: 'user', text, images, fromQueue });
    this.begin(conversation);
    this.answerTo(conversation, text);
  }

  private begin(conversation: Conversation): void {
    conversation.turn += 1;
    this.log.setStatus(conversation, {
      state: 'replying',
      isLive: true,
      turnStartedAt: this.runtime.timestamp(),
      turnTokens: 0,
    });
  }

  private answerTo(conversation: Conversation, text: string): void {
    if (!isAskRequest(text)) {
      this.reply(conversation, leadReply(text));
      return;
    }
    // AskUserQuestion: the turn waits on the card until the person answers it.
    this.runtime.schedule(600, () => {
      const card = this.log.add(conversation, askCard());
      conversation.asking = card.id;
      this.log.setStatus(conversation, {
        ...conversation.status,
        state: 'needsAnswer',
        need: { kind: 'questions', count: 1 },
        turnTokens: 420,
      });
    });
  }

  /** The person answered the card the turn waits on: 駕駛員 goes on with it. */
  private answer(conversation: Conversation, card: string, given: CardAnswer): void {
    const item = conversation.items.find((one) => one.id === card);
    if (!item || conversation.asking !== card || item.body.kind !== 'card') {
      throw new DaemonError(apiError('not_found', 'no such card'));
    }
    conversation.asking = null;
    const at = this.runtime.timestamp();
    this.log.change(conversation, {
      ...item,
      body: { ...item.body, state: { state: 'answered', answer: given, by: 'desktop', at } },
    });
    const { need: _answered, ...status } = conversation.status;
    this.log.setStatus(conversation, { ...status, state: 'replying' });
    for (const listener of this.answerListeners) listener(conversation.session);
    const first = given.kind === 'question' ? given.answers[0] : undefined;
    this.reply(conversation, askAnswered(first?.labels[0] ?? first?.other ?? '—'));
  }

  /** 駕駛員's words, a few at a time, and the turn's end. */
  private reply(conversation: Conversation, text: string): void {
    const turn = conversation.turn;
    conversation.reply = streamReply(this.runtime, this.log, conversation, text, {
      isGoing: () => conversation.status.state === 'replying' && conversation.turn === turn,
      onDone: () => {
        conversation.reply = null;
        this.sendNext(conversation);
      },
    });
  }
}

const kept = new WeakMap<MockRuntime, MockLeadChats>();

export function leadChatsOf(runtime: MockRuntime): MockLeadChats {
  let chats = kept.get(runtime);
  if (!chats) {
    chats = new MockLeadChats(runtime);
    kept.set(runtime, chats);
  }
  return chats;
}
