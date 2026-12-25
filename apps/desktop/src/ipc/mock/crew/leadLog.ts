// One 駕駛員 conversation of the preview as the daemon's log keeps it (`chats/chatLog.ts`), with
// what the 協作 page's lead adds: its terminal, a menu holding it, the question its turn waits on.
import type { ChatDesktop, ChatItem, Provider } from '@/gen/proto';
import { type LoggedChat, loggedChat } from '../chats/chatLog';
import type { Reply } from '../chats/chatReply';
import type { Busy } from './leadReach';
import type { LeadTerminal } from './leadTerminals';

export interface Conversation extends LoggedChat {
  session: string;
  /** Whose agent it is with. */
  provider: Provider;
  /** Its Claude Code said hello: messages go in. */
  isReady: boolean;
  /** Made once something watches or types into it. */
  terminal: LeadTerminal | null;
  /** Since when a menu has held its terminal, as the daemon tells the goal; null for none. */
  menuSince: string | null;
  /** The question card its turn waits on. */
  asking: string | null;
  /** What the desktop frame says beyond the plugin's hello. */
  desktop: Partial<ChatDesktop>;
  /** `/mcp reconnect` brought the failed server back. */
  isFigmaBack: boolean;
  /** A task's member's, whose turn is never stopped for a message. */
  isMember: boolean;
  /** Counts the turns, and the times a message was read in one: what wrote before goes quiet. */
  turn: number;
  /** What keeps its turn from its next step, with the command's row (`leadReach.ts`). */
  busy: Busy | null;
  command: ChatItem | null;
  /** The answer being written. */
  reply: Reply | null;
}

export function madeConversation(
  session: string,
  items: ChatItem[],
  provider: Provider = 'claude',
): Conversation {
  return {
    ...loggedChat(`mock-lead-${session.slice(-4)}`, items),
    session,
    provider,
    isReady: true,
    terminal: null,
    menuSince: null,
    asking: null,
    desktop: {},
    isFigmaBack: false,
    isMember: false,
    turn: 0,
    busy: null,
    command: null,
    reply: null,
  };
}
