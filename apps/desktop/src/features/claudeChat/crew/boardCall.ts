// 駕駛員's `board` calls (docs/crew-board.md〈駕駛員〉) as its conversation holds them: what it asked
// for, whom it reached and what the daemon made of it. Whatever does not read as expected is
// left out, so a call never breaks its row.
import type { ToolChild } from '../chatModel';
import { answerOf } from './answer';

type Fields = Record<string, unknown>;

const MAX_TEXT = 400;

function record(value: unknown): Fields | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Fields)
    : null;
}

function text(value: unknown): string {
  return typeof value === 'string' ? value.trim().slice(0, MAX_TEXT) : '';
}

export interface BoardCall {
  op: 'read' | 'post' | 'settle' | null;
  kind: 'question' | 'answer' | 'warning' | 'decision' | null;
  /** Task ids or member names, as 駕駛員 gave them. */
  to: string[];
  isToLead: boolean;
  isToAll: boolean;
  text: string;
  thread: string | null;
  state: 'decided' | 'closed' | 'open' | null;
  /** Whom the post reached, by name, once it answered. */
  reached: string[];
  /** The thread it answered with. */
  answeredThread: string | null;
  /** The same words within half an hour: the daemon sent nothing again. */
  isRepeated: boolean;
}

const BOARD_OPS = ['read', 'post', 'settle'] as const;
const BOARD_KINDS = ['question', 'answer', 'warning', 'decision'] as const;
const BOARD_STATES = ['decided', 'closed', 'open'] as const;
const THREAD_ID = /^[a-z0-9]{1,16}$/;

/** `to` as the daemon reads it: `@` aside and any case, `lead`/`pilot` and `all`/`everyone`. */
function addressOf(to: string): 'lead' | 'all' | null {
  const word = to.trim().replace(/^@+/, '').toLowerCase();
  if (word === 'lead' || word === 'pilot') return 'lead';
  return word === 'all' || word === 'everyone' ? 'all' : null;
}

/** What a `board` call asked for and, once answered, what came of it. */
export function boardCallOf(item: Pick<ToolChild, 'input' | 'output'>): BoardCall {
  const fields = record(item.input) ?? {};
  const answer = item.output ? answerOf(item.output) : null;
  const list = (value: unknown) =>
    Array.isArray(value) ? value.map(text).filter((one) => one !== '') : [];
  const to = list(fields.to);
  const reached = Array.isArray(answer?.reached)
    ? answer.reached.flatMap((one) => {
        const name = text(record(one)?.to);
        return name ? [name] : [];
      })
    : [];
  const thread = text(fields.thread);
  const answered = text(answer?.thread);
  return {
    op: BOARD_OPS.find((one) => one === fields.op) ?? null,
    kind: BOARD_KINDS.find((one) => one === fields.kind) ?? null,
    to: to.filter((one) => addressOf(one) === null).map((one) => one.replace(/^@+/, '')),
    isToLead: to.some((one) => addressOf(one) === 'lead'),
    isToAll: to.some((one) => addressOf(one) === 'all'),
    text: text(fields.text),
    thread: THREAD_ID.test(thread) ? thread : null,
    state: BOARD_STATES.find((one) => one === fields.state) ?? null,
    reached,
    answeredThread: THREAD_ID.test(answered) ? answered : null,
    isRepeated: answer?.posted === false,
  };
}

/** What a board call's card says it did; null for one that shares the quiet line. */
export function boardCardKind(
  call: BoardCall,
): 'decided' | 'warned' | 'asked' | 'closed' | 'opened' | null {
  if (call.op === 'settle') {
    if (call.state === 'decided') return 'decided';
    return call.state === 'closed' ? 'closed' : call.state === 'open' ? 'opened' : null;
  }
  if (call.op !== 'post') return null;
  if (call.kind === 'decision') return 'decided';
  if (call.kind === 'warning') return 'warned';
  return call.kind === 'question' ? 'asked' : null;
}
