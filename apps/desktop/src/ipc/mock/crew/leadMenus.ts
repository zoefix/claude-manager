// What the preview's 駕駛員 conversations do with their terminals, as the daemon does: a menu open
// there turns messages away (the `submit_blocked` notice, the message failed at the queue's
// head, `ChatNeed::Terminal` with reason `menu`), `closeMenu` presses Esc and sends it again, and
// the goal is told once the menu has held the terminal a while. Also the desktop's own commands
// the lead page uses: the MCP panel's refresh and reconnect.
import type { ChatDesktop, ChatDesktopCommand, ChatStatus } from '@/gen/proto';
import type { HeldTerminalSession, TerminalHandlers } from '../../client';
import { apiError, DaemonError } from '../../errors';
import type { ChatRef } from '../../types';
import { type ChatLog, IDLE } from '../chats/chatLog';
import { codexFrame, readyFrame } from '../chats/desktopFrame';
import type { MockRuntime } from '../runtime';
import { LEAD_USAGE, leadMcpServers, MENU_TOLD_MS } from './leadDesktop';
import type { Conversation } from './leadLog';
import { LeadTerminal, leadHostOf } from './leadTerminals';
import { FOLDER } from './samples';

/** A menu of Claude Code's own holds the terminal: nothing goes in until it closes. */
const IN_MENU: ChatStatus = {
  state: 'needsAnswer',
  need: { kind: 'terminal', reason: 'menu' },
  isLive: true,
  turnTokens: 0,
  cannotSend: 'inTerminal',
};
/** The daemon sends what the menu turned away again this long after Esc. */
const RESEND_MS = 600;

export class LeadMenus {
  private readonly listeners = new Set<(session: string) => void>();

  constructor(
    private readonly runtime: MockRuntime,
    private readonly log: ChatLog,
    /** The queue's head goes in when nothing holds it back. */
    private readonly sendNext: (conversation: Conversation) => void,
  ) {}

  /** Hears whenever a menu starts or stops holding a conversation's terminal. */
  onChange(listener: (session: string) => void): () => void {
    this.listeners.add(listener);
    return () => void this.listeners.delete(listener);
  }

  terminalOf(conversation: Conversation): LeadTerminal {
    conversation.terminal ??= new LeadTerminal(this.runtime, 'Personal');
    return conversation.terminal;
  }

  /** `chatHost.attach` of a lead's terminal; null for a host of no lead's. */
  attach(
    conversations: Iterable<Conversation>,
    host: string,
    handlers: TerminalHandlers,
  ): HeldTerminalSession | null {
    const conversation = [...conversations].find((one) => leadHostOf(one.session) === host);
    return conversation ? this.terminalOf(conversation).attach(handlers) : null;
  }

  /** Keys typed in as the daemon types a command: the text, then Enter. */
  type(conversation: Conversation, text: string): void {
    const terminal = this.terminalOf(conversation);
    terminal.type(text);
    terminal.type('\r');
  }

  /**
   * As in the owner's report: 駕駛員 told the person to type `/mcp`, its menu opened in the terminal
   * and holds it, and the message sent since was turned away `minutesAgo` minutes ago.
   */
  hold(conversation: Conversation, minutesAgo: number): void {
    this.type(conversation, '/mcp');
    const at = new Date(this.runtime.now() - minutesAgo * 60_000).toISOString();
    this.log.add(conversation, {
      kind: 'user',
      text: 'Figma 的 MCP 又斷了，幫我接回來',
      images: [],
      fromQueue: false,
    });
    this.log.add(conversation, {
      kind: 'assistant',
      text: '在輸入框輸入 `/mcp`，選 figma 再按 Reconnect，就能重新連上。',
      isStreaming: false,
    });
    this.log.add(conversation, { kind: 'command', name: 'mcp', text: '' });
    this.turnAway(conversation, '好了，接著做吧', at);
  }

  /** The box refused a message for the menu: it waits at the queue's head, failed. */
  turnAway(conversation: Conversation, text: string, at = this.runtime.timestamp()): void {
    this.log.add(conversation, {
      kind: 'notice',
      code: 'submit_blocked',
      params: { detail: 'dialog' },
    });
    const key = `send-${Math.random().toString(36).slice(2, 9)}`;
    this.log.setQueue(conversation, [
      { ...this.log.queued(conversation, key, text), isFailed: true },
      ...conversation.queue,
    ]);
    conversation.menuSince ??= at;
    this.log.setStatus(conversation, IN_MENU);
    this.changed(conversation);
  }

  /** `chat.desktopCommand` for a lead's conversation. */
  command({ action }: ChatDesktopCommand, conversation: Conversation): null {
    // What these bring is Claude Code's, and there is no terminal with a menu.
    if (conversation.provider === 'codex') return null;
    switch (action.kind) {
      case 'closeMenu':
        this.close(conversation);
        break;
      case 'refresh':
        if (action.what === 'mcp') {
          this.show(conversation, { mcpServers: leadMcpServers(conversation.isFigmaBack) });
        }
        if (action.what === 'usage' || action.what === 'context') {
          this.show(conversation, { usage: LEAD_USAGE });
        }
        break;
      case 'reconnectMcp':
        this.runtime.schedule(900, () => {
          conversation.isFigmaBack = true;
          this.show(conversation, { mcpServers: leadMcpServers(true) });
        });
        break;
      default:
        break;
    }
    return null;
  }

  /** The desktop frame a watcher of `conversation` gets. */
  frame(conversation: Conversation, chat: ChatRef): ChatDesktop {
    if (conversation.provider === 'codex') {
      return codexFrame(chat, FOLDER, {}, { cards: [], tasks: [], outcomes: [] });
    }
    return { ...readyFrame(chat), ...conversation.desktop };
  }

  /** `closeMenu`: Esc into the terminal, then what the menu turned away goes again. */
  private close(conversation: Conversation): void {
    const { need } = conversation.status;
    if (need?.kind !== 'terminal' || need.reason !== 'menu') {
      throw new DaemonError(apiError('not_found', 'no menu holds the terminal'));
    }
    conversation.terminal?.type('\x1b');
    conversation.menuSince = null;
    this.log.setStatus(conversation, IDLE);
    this.changed(conversation);
    this.runtime.schedule(RESEND_MS, () => {
      const [head, ...rest] = conversation.queue;
      if (!head?.isFailed || conversation.status.state !== 'idle') return;
      conversation.queue = [{ ...head, isFailed: false }, ...rest];
      this.sendNext(conversation);
    });
  }

  private show(conversation: Conversation, patch: Partial<ChatDesktop>): void {
    conversation.desktop = { ...conversation.desktop, ...patch };
    for (const watcher of conversation.watchers) {
      watcher.handlers.onDesktop?.(this.frame(conversation, watcher.chat));
    }
  }

  private changed(conversation: Conversation): void {
    this.tell(conversation);
    const since = conversation.menuSince;
    if (since === null) return;
    // The daemon tells the goal once the menu has held the terminal a while.
    const left = Date.parse(since) + MENU_TOLD_MS - this.runtime.now();
    if (left <= 0) return;
    this.runtime.schedule(left, () => {
      if (conversation.menuSince === since) this.tell(conversation);
    });
  }

  private tell(conversation: Conversation): void {
    for (const listener of [...this.listeners]) listener(conversation.session);
  }
}
