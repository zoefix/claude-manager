// A turn of Codex's in the preview, taken through its steps (`codexSteps.ts`): what it adds to the
// conversation, the cards it waits on, and what becomes of both when the turn is stopped.
import type { CardAnswer, CardAsk, ChatItem, ChatStatus, ItemBody } from '@/gen/proto';
import type { MockRuntime } from '../runtime';
import { type ChatLog, IDLE } from './chatLog';
import { sentOut } from './codexAgents';
import { type AskedCard, type CodexCall, cardOf, keptAnswer, waitingCard } from './codexCards';
import { reviewSteps } from './codexOrders';
import { planFor } from './codexPlans';
import { planSteps, type Step, stepsFor } from './codexSteps';
import type { TabChat, Turn } from './tabChat';

type ToolBody = Extract<ItemBody, { kind: 'tool' }>;

/** Codex takes a moment over each step. */
const STEP_MS = 600;
const COMPACT_MS = 3000;

function lastWords(done: readonly string[]): string {
  if (done.length === 0) return '好，都先不做。需要時再跟我說。';
  return `做好了：${done.map((one) => `\`${one}\``).join('、')}。`;
}

/** What it says to `given`, which it never repeats where that is a secret. */
function wordsAfter(ask: CardAsk, given: CardAnswer): string {
  const kept = keptAnswer(ask, given);
  if (kept.kind !== 'question' || kept.isSkipped) return '好，先照舊。';
  const [answer] = kept.answers;
  const chosen = answer?.other ?? answer?.labels[0];
  return chosen ? `好，就「${chosen}」。` : '收到，我接著做。';
}

/** The group a call joins: that of the calls just before it, thinking between them. */
function groupOf(items: readonly ChatItem[], call: string): string {
  const before = items.findLast(({ body }) => body.kind !== 'thinking')?.body;
  return before?.kind === 'tool' ? before.group : call;
}

function settled(body: ItemBody, endedAt: string): ItemBody {
  if (body.kind === 'tool' && body.state === 'running') {
    return { ...body, state: 'stopped', endedAt };
  }
  if (body.kind === 'thinking' && body.isStreaming) return { ...body, isStreaming: false, endedAt };
  if (body.kind === 'card' && body.state.state === 'pending') {
    // What is asked in passing outlives the turn.
    const isInPassing = body.ask.kind === 'question' && body.ask.isInPassing;
    return isInPassing ? body : { ...body, state: { state: 'cancelled' } };
  }
  if (body.kind === 'notice' && body.params.state === 'retrying') {
    return { ...body, params: { ...body.params, state: 'over' } };
  }
  return body;
}

/** What a card that waits makes of the status. */
function needOf(body: ItemBody | undefined): Pick<ChatStatus, 'state' | 'need'> {
  if (body?.kind !== 'card') return { state: 'replying' };
  const { ask } = body;
  if (ask.kind === 'question') {
    return { state: 'needsAnswer', need: { kind: 'questions', count: ask.questions.length } };
  }
  if (ask.kind !== 'permission') return { state: 'replying' };
  const { tool, subject } = ask;
  return { state: 'needsApproval', need: { kind: 'approval', tool, subject } };
}

interface Run {
  tab: TabChat;
  turn: Turn;
  steps: Step[];
  /** What its calls did, each by its target. */
  done: string[];
  /** Calls of the step it is on that are not over. */
  open: number;
}

interface Started {
  run: Run;
  call: CodexCall;
  item: ChatItem;
  body: ToolBody;
}

export interface CodexTurnHooks {
  /** Streams `text` as the turn's last words. */
  reply(tab: TabChat, turn: Turn, text: string, durationMs?: number): void;
  /** The turn ended by itself without any. */
  ended(tab: TabChat): void;
  /** Other cards wait than before. */
  cardsChanged(tab: TabChat): void;
  /** It asks something that nothing waits for. */
  askInPassing(tab: TabChat): void;
  /** `command`, which the call `id` began, goes on without its turn. */
  goesOn(tab: TabChat, id: string, command: string): void;
  /** Item `item` started a subagent; `over` is called once that is at its end, however. */
  sendsOut(tab: TabChat, item: string, over: () => void): void;
}

/** Takes a turn through its steps, one after the other, for as long as it is the conversation's. */
export class CodexTurns {
  /** What an answer to each card that waits brings about. */
  private readonly waiting = new Map<string, (given: CardAnswer) => void>();
  private calls = 0;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly log: ChatLog,
    private readonly hooks: CodexTurnHooks,
  ) {}

  begin(tab: TabChat, turn: Turn, text: string): void {
    const plan = tab.controls.mode === 'plan' ? planFor(tab.items, text) : null;
    const isReview = turn.order === 'review';
    const steps = isReview ? reviewSteps() : stepsFor(text, tab.folder, plan);
    this.next({ tab, turn, steps, done: [], open: 0 });
  }

  /** The person said yes to its plan: this turn carries it out. */
  carryOut(tab: TabChat, turn: Turn): void {
    this.next({ tab, turn, steps: planSteps(tab.controls.mode, tab.folder), done: [], open: 0 });
  }

  /** All this turn does is to make the conversation shorter: it says nothing, and leaves a line. */
  compact(tab: TabChat, turn: Turn): void {
    this.runtime.schedule(COMPACT_MS, () => {
      if (tab.turn !== turn) return;
      this.log.add(tab, { kind: 'notice', code: 'codex_compacted', params: {} });
      this.log.setStatus(tab, IDLE);
      this.hooks.ended(tab);
    });
  }

  isAsking(card: string): boolean {
    return this.waiting.has(card);
  }

  /** One of its cards was answered. */
  answered(tab: TabChat, card: string, given: CardAnswer): void {
    const goOn = this.waiting.get(card);
    if (!goOn) return;
    this.waiting.delete(card);
    tab.cards = tab.cards.filter((one) => one.card !== card);
    this.cardsChanged(tab);
    goOn(given);
  }

  /** The turn ends where it is: what runs is stopped, and nobody answers what waits. */
  settle(tab: TabChat): void {
    const endedAt = this.runtime.timestamp();
    for (const item of tab.items) {
      const body = settled(item.body, endedAt);
      if (body !== item.body) this.log.change(tab, { ...item, body });
    }
    for (const { card } of tab.cards) this.waiting.delete(card);
    if (tab.cards.length === 0) return;
    tab.cards = [];
    this.hooks.cardsChanged(tab);
  }

  /** The turn stopped, and how many of the commands it and those before it left go on. */
  tellStopped(tab: TabChat): void {
    const left = tab.tasks.filter(({ state }) => state === 'running').length;
    const params: Record<string, string> = left > 0 ? { tasks: String(left) } : {};
    this.log.add(tab, { kind: 'notice', code: 'turn_stopped', params });
  }

  private next(run: Run): void {
    const { tab, turn } = run;
    const step = run.steps.shift();
    switch (step?.kind) {
      case 'think':
        this.think(run, step.text);
        return;
      case 'run': {
        const started = this.start(run, step.call);
        this.later(run, () => this.end(started, true));
        return;
      }
      case 'ask':
        this.ask(run, step.calls);
        return;
      case 'question':
        this.askQuestion(run, step.asked);
        return;
      case 'inPassing':
        this.hooks.askInPassing(tab);
        this.later(run, () => this.next(run));
        return;
      case 'leave':
        this.leave(run, step.call);
        return;
      case 'sendOut':
        this.sendOut(run, step.isLeft);
        return;
      case 'turnDown':
        this.turnDown(run, step.calls);
        return;
      case 'tell':
        this.log.add(tab, { kind: 'notice', code: step.code, params: step.params ?? {} });
        this.later(run, () => this.next(run));
        return;
      case 'drop':
        this.drop(run, step.half, step.tries);
        return;
      case 'plan':
        turn.isPlan = true;
        this.hooks.reply(tab, turn, step.text, step.durationMs);
        return;
      case 'say':
        this.hooks.reply(tab, turn, step.text, step.durationMs);
        return;
      case 'fail':
        this.later(run, () => this.fail(tab, step));
        return;
      default:
        this.hooks.reply(tab, turn, lastWords(run.done));
    }
  }

  private think(run: Run, text: string): void {
    const item = this.log.add(run.tab, { kind: 'thinking', text, isStreaming: true });
    this.later(run, () => {
      this.log.change(run.tab, { ...item, body: settled(item.body, this.runtime.timestamp()) });
      this.next(run);
    });
  }

  private start(run: Run, call: CodexCall): Started {
    this.calls += 1;
    const id = `mock-codex-call-${this.calls}`;
    const { name, category, target, input } = call;
    const body: ToolBody = {
      kind: 'tool',
      call: id,
      name,
      category,
      group: groupOf(run.tab.items, id),
      target,
      state: 'running',
      isBlocked: false,
      input,
    };
    run.open += 1;
    return { run, call, item: this.log.add(run.tab, body), body };
  }

  /** The call is over, done or turned down; the step with the last of its calls. */
  private end({ run, call, item, body }: Started, isAllowed: boolean): void {
    const { isFailed, output, detail, fileChange } = call;
    const came: Partial<ToolBody> = isAllowed
      ? {
          state: isFailed ? 'error' : 'done',
          output,
          ...(detail ? { detail } : {}),
          ...(fileChange ? { fileChange } : {}),
        }
      : { state: 'stopped', isRefused: true };
    const endedAt = this.runtime.timestamp();
    this.log.change(run.tab, { ...item, body: { ...body, ...came, endedAt } });
    if (isAllowed && !isFailed) run.done.push(call.target);
    run.open -= 1;
    if (run.open === 0) this.next(run);
  }

  private turnDown(run: Run, calls: readonly CodexCall[]): void {
    const started = calls.map((call) => this.start(run, call));
    this.later(run, () => {
      for (const one of started) this.end(one, false);
    });
  }

  /** Its row is done, as nothing waits for it any more. */
  private leave(run: Run, call: CodexCall): void {
    const { item, body } = this.start(run, call);
    this.later(run, () => {
      run.open -= 1;
      this.log.change(run.tab, { ...item, body: { ...body, state: 'done' } });
      this.hooks.goesOn(run.tab, body.call, call.target);
      this.next(run);
    });
  }

  /** The call is over once the subagent has begun; the turn waits for what that comes to. */
  private sendOut(run: Run, isLeft: boolean): void {
    const { item, body } = this.start(run, sentOut);
    this.later(run, () => {
      run.open -= 1;
      const endedAt = this.runtime.timestamp();
      this.log.change(run.tab, { ...item, body: { ...body, state: 'done', output: '', endedAt } });
      this.hooks.sendsOut(run.tab, item.id, () => {
        if (!isLeft) this.later(run, () => this.next(run));
      });
      if (isLeft) this.next(run);
    });
  }

  /** One row says how trying again goes, until the connection is back. */
  private drop(run: Run, half: string | undefined, tries: readonly string[]): void {
    const { tab } = run;
    if (half) this.log.add(tab, { kind: 'assistant', text: half, isStreaming: false });
    const told = (detail: string, state: string): ItemBody => ({
      kind: 'notice',
      code: 'codex_retrying',
      params: { detail, state, ...(half ? { half_said: 'true' } : {}) },
    });
    const [first = '', ...rest] = tries;
    const item = this.log.add(tab, told(first, 'retrying'));
    const goOn = (left: readonly string[], last: string) => {
      const [detail, ...later] = left;
      this.later(run, () => {
        const isBack = detail === undefined;
        this.log.change(tab, {
          ...item,
          body: isBack ? told(last, 'recovered') : told(detail, 'retrying'),
        });
        if (isBack) this.next(run);
        else goOn(later, detail);
      });
    };
    goOn(rest, first);
  }

  /** Each goes on once its card is answered, or is called off. */
  private ask(run: Run, calls: readonly CodexCall[]): void {
    const { tab } = run;
    for (const call of calls) {
      const started = this.start(run, call);
      const { id } = this.log.add(tab, { kind: 'card', ...cardOf(call) });
      tab.cards = [...tab.cards, waitingCard(id, call, tab.folder)];
      this.waiting.set(id, (given) => {
        const isAllowed = given.kind === 'permission' && given.decision !== 'deny';
        if (isAllowed) this.later(run, () => this.end(started, true));
        else this.end(started, false);
      });
    }
    this.cardsChanged(tab);
  }

  private askQuestion(run: Run, { card, words }: AskedCard): void {
    const { tab } = run;
    const { id } = this.log.add(tab, { kind: 'card', ...card });
    tab.cards = [...tab.cards, { card: id, canRemember: false, ...(words ? { words } : {}) }];
    this.waiting.set(id, (given) => {
      run.steps.unshift({ kind: 'say', text: wordsAfter(card.ask, given) });
      this.next(run);
    });
    this.cardsChanged(tab);
  }

  private fail(tab: TabChat, { detail, limit }: Extract<Step, { kind: 'fail' }>): void {
    const params = { detail, ...(limit ? { kind: 'usage_limit', ...limit } : {}) };
    this.log.add(tab, { kind: 'notice', code: 'turn_error', params });
    if (limit)
      this.log.setQueue(
        tab,
        tab.queue.map((entry) => ({ ...entry, isFailed: true })),
      );
    this.log.add(tab, { kind: 'turnEnd', reason: 'error', files: [] });
    this.log.setStatus(tab, IDLE);
    this.hooks.ended(tab);
  }

  /** The status says what the oldest card that waits is about. */
  private cardsChanged(tab: TabChat): void {
    const { need: _before, ...status } = tab.status;
    const oldest = tab.items.find(({ id }) => id === tab.cards[0]?.card)?.body;
    this.log.setStatus(tab, { ...status, ...needOf(oldest) });
    this.hooks.cardsChanged(tab);
  }

  private later({ tab, turn }: Run, task: () => void): void {
    this.runtime.schedule(STEP_MS, () => {
      if (tab.turn === turn) task();
    });
  }
}
