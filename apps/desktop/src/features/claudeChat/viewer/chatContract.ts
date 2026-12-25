// The chat contract this app speaks with the daemon (`cm-chat-proto`), and what the daemon says
// it can do beyond it (`chat.hello`).
import type { ChatCalls } from '@/ipc/chat';
import type { Capability, ChatHelloReply } from '@/ipc/types';

/** The contract this app speaks (`cm-chat-proto`'s `CHAT_PROTOCOL`). */
export const CONTRACT_PROTOCOL = 1;

/** The daemon takes a question card skipped whole (`answer.question.isSkipped`). */
export const SKIP_QUESTIONS: Capability = 'skipQuestions';

/** The daemon sends a message again that did not go in (`retry`). */
export const RETRY: Capability = 'retry';

/** The daemon starts nothing a Claude Desktop has open, unless told to (`resume.takeOver`). */
export const TAKE_OVER: Capability = 'takeOver';

/** Conversations with Codex: the daemon says it runs them only to an app that says it shows them. */
export const CODEX: Capability = 'codex';

/** What a desktop tab can do beyond the base contract. */
export const DESKTOP_CAPABILITIES: readonly Capability[] = [
  'images',
  'queue',
  'planModes',
  'fullAccess',
  'itemText',
  'history',
  'slashCommands',
  'tasks',
  'subSessions',
  'terminal',
  'desktopControls',
  SKIP_QUESTIONS,
  RETRY,
  TAKE_OVER,
  CODEX,
];

export interface ChatContract {
  /** What the daemon can do beyond the base contract. */
  capabilities: readonly string[];
}

export function contractOf(answer: ChatHelloReply): ChatContract {
  return { capabilities: answer.capabilities };
}

/** What the daemon says it can do; nothing beyond the base contract when it cannot say. */
export async function readContract(calls: Pick<ChatCalls, 'hello'>): Promise<ChatContract> {
  try {
    const answer = await calls.hello({
      protocol: CONTRACT_PROTOCOL,
      capabilities: [...DESKTOP_CAPABILITIES],
    });
    return contractOf(answer);
  } catch {
    return { capabilities: [] };
  }
}
