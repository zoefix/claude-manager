// What Codex asks in passing in the preview's conversations, as the daemon's engine has it
// (`cm-chat`'s `codex/in_passing.rs`): it works on, and the card stays past the end of its turn.
// An answer goes to it as a message of the person's, and whatever else they say from then on
// leaves the questions as they were said.
import { unanswered } from '@/features/claudeChat/viewer/unanswered';
import type {
  Card,
  CardAnswer,
  ChatCommandResult,
  ChatItem,
  Question,
  QuestionAnswer,
} from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import type { MockRuntime } from '../runtime';
import type { ChatLog } from './chatLog';
import { answeredState } from './codexCards';
import type { TabChat } from './tabChat';

const QUESTIONS: Question[] = [
  {
    text: '登入頁的主色要用哪一種？',
    options: [{ label: '藍色' }, { label: '綠色' }],
    isMulti: false,
  },
  { text: '按鈕上要寫什麼？', options: [], isMulti: false },
];

type AskedItem = ChatItem & { body: { kind: 'card' } & Card };

function isOpen(item: ChatItem): item is AskedItem {
  if (item.body.kind !== 'card') return false;
  const { ask, state } = item.body;
  return ask.kind === 'question' && ask.isInPassing === true && state.state === 'pending';
}

/** What was answered as people read it: under its question where there are several. */
function wordsOf(questions: readonly Question[], answers: readonly QuestionAnswer[]): string {
  const said = answers.map(({ labels, other }) =>
    [...labels, ...(other ? [other] : [])].join('\n'),
  );
  if (said.length === 1) return said[0] ?? '';
  return questions.map(({ text }, at) => `${text}\n${said[at]}`).join('\n\n');
}

export class CodexQuestions {
  /** Of each card that waits, what was in the queue as it came: none of that goes past it. */
  private readonly older = new Map<string, ReadonlySet<string>>();

  constructor(
    private readonly runtime: MockRuntime,
    private readonly log: ChatLog,
    /** What the person answered goes to the conversation. */
    private readonly tell: (tab: TabChat, words: string) => void,
  ) {}

  ask(tab: TabChat): void {
    const ask = { kind: 'question' as const, questions: QUESTIONS, isInPassing: true };
    const { id } = this.log.add(tab, { kind: 'card', ask, state: { state: 'pending' } });
    this.older.set(id, new Set(tab.queue.map((entry) => entry.id)));
  }

  /** The person went on without an answer: `entry` is what they said, where that had waited. */
  pass(tab: TabChat, entry?: string): void {
    for (const item of tab.items.filter(isOpen)) {
      const isOlder = entry !== undefined && this.older.get(item.id)?.has(entry);
      if (!isOlder) this.putAway(tab, item);
    }
  }

  /** How `given` was taken; null for a card that is not one of these. */
  answer(
    tab: TabChat,
    item: ChatItem,
    given: CardAnswer,
    viewer?: string,
  ): ChatCommandResult | null {
    if (!isOpen(item) || item.body.ask.kind !== 'question') return null;
    const { questions } = item.body.ask;
    const isFitting =
      given.kind === 'question' && (given.isSkipped || given.answers.length === questions.length);
    if (!isFitting) throw new DaemonError(apiError('invalid_request', 'the answer does not fit'));
    if (given.isSkipped) {
      this.putAway(tab, item);
      return { outcome: 'done' };
    }
    const state = answeredState(given, this.runtime.timestamp(), viewer);
    this.older.delete(item.id);
    this.log.change(tab, { ...item, body: { ...item.body, state } });
    this.tell(tab, wordsOf(questions, given.answers));
    return { outcome: 'done' };
  }

  private putAway(tab: TabChat, item: AskedItem): void {
    this.older.delete(item.id);
    this.log.change(tab, { ...item, body: unanswered(item.body) });
  }
}
