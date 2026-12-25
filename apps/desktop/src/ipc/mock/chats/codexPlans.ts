// A plan in the preview's conversations with Codex, as the daemon's engine has it (`cm-chat`'s
// `codex/conversation/plan.rs`): Codex waits for nobody's word on one. Its turn is over, and the
// row that holds the plan asks; the person's yes goes as a message of its own, and whatever else
// goes on from there leaves the plan standing as it was said.
import type {
  CardAnswer,
  CardAsk,
  ChatCommandResult,
  ChatItem,
  ItemBody,
  PermissionModeId,
} from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import type { MockRuntime } from '../runtime';
import { type ChatLog, IDLE } from './chatLog';
import { answeredState } from './codexCards';
import type { TabChat } from './tabChat';
import { PLAN } from './tabScripts';

/** The modes the work may go on in: full access is never picked along with a plan. */
const THEN: readonly PermissionModeId[] = ['acceptEdits', 'default'];

/** What stands in the conversation for the person's yes; its turn has a place as any other. */
export function goAhead(): ItemBody {
  return { kind: 'notice', code: 'codex_plan_go_ahead', params: { ref: crypto.randomUUID() } };
}

/** The plan a message comes to: one asked for again takes up what the person wants changed. */
export function planFor(items: readonly ChatItem[], text: string): string {
  const isAgain = items.some(({ body }) => body.kind === 'assistant' && body.text.startsWith(PLAN));
  return isAgain ? `${PLAN}\n4. ${text}` : PLAN;
}

export interface PlanHooks {
  /** The work goes on in `mode`, in a turn that opens with the yes. */
  carryOut(tab: TabChat, mode: PermissionModeId): void;
  /** What the person wants changed goes as if they had typed it. */
  say(tab: TabChat, words: string): void;
}

const misfit = () => new DaemonError(apiError('invalid_request', 'the answer does not fit'));

export class CodexPlans {
  /** The card that waits in each conversation. */
  private readonly asked = new WeakMap<TabChat, string>();

  constructor(
    private readonly runtime: MockRuntime,
    private readonly log: ChatLog,
    private readonly hooks: PlanHooks,
  ) {}

  isAsking(tab: TabChat): boolean {
    return this.asked.has(tab);
  }

  isAskedIn(tab: TabChat, card: string): boolean {
    return this.asked.get(tab) === card;
  }

  /** The turn that wrote the plan in `row` is over, and nothing goes on from it yet. */
  ask(tab: TabChat, row: string): void {
    const item = tab.items.find(({ id }) => id === row);
    if (item?.body.kind !== 'assistant') return;
    const then = [...THEN];
    const ask: CardAsk = { kind: 'planReview', plan: item.body.text, then };
    this.log.change(tab, { ...item, body: { kind: 'card', ask, state: { state: 'pending' } } });
    this.asked.set(tab, row);
    this.log.setStatus(tab, { ...IDLE, state: 'needsPlanReview', need: { kind: 'planReview' } });
  }

  /** Nobody is asked any more: the plan stands again as it was said. */
  pass(tab: TabChat): void {
    const row = this.asked.get(tab);
    const item = tab.items.find(({ id }) => id === row);
    this.asked.delete(tab);
    if (item?.body.kind !== 'card' || item.body.ask.kind !== 'planReview') return;
    const { plan } = item.body.ask;
    this.log.change(tab, { ...item, body: { kind: 'assistant', text: plan, isStreaming: false } });
    this.log.setStatus(tab, IDLE);
  }

  answer(tab: TabChat, item: ChatItem, given: CardAnswer, viewer?: string): ChatCommandResult {
    if (item.body.kind !== 'card' || given.kind !== 'plan') throw misfit();
    const { decision } = given;
    if (decision.kind === 'keepPlanning') {
      this.pass(tab);
      const words = decision.note.trim();
      if (words) this.hooks.say(tab, words);
      return { outcome: 'done' };
    }
    if (decision.kind !== 'approve' || !THEN.includes(decision.then)) throw misfit();
    this.asked.delete(tab);
    const state = answeredState(given, this.runtime.timestamp(), viewer);
    this.log.change(tab, { ...item, body: { ...item.body, state } });
    this.hooks.carryOut(tab, decision.then);
    return { outcome: 'done' };
  }
}
