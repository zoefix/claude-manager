// A chat tab's turns as the preview's daemon runs them: a message goes in when nothing holds it
// back and waits in the queue otherwise; Claude replies as `tabScripts.ts` says, or waits on a
// card until it is answered; `stop` ends the turn where it is, and the queue's head goes next.
import type {
  CardAnswer,
  ChatAction,
  ChatCommandResult,
  ChatImage,
  PermissionModeId,
  QueuedMessage,
} from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import type { MockRuntime } from '../runtime';
import { type ChatLog, IDLE } from './chatLog';
import { settledReply, streamReply } from './chatReply';
import { CodexAgents } from './codexAgents';
import { answeredState, fitsCodexCard, keptAnswer } from './codexCards';
import { needsOwnTurn, orderIn } from './codexOrders';
import { CodexPlans, goAhead } from './codexPlans';
import { CodexQuestions } from './codexQuestions';
import { CodexTurns } from './codexScripts';
import { photoWithoutRoom } from './codexSteps';
import { CodexTasks } from './codexTasks';
import { CodexTold, isTaken } from './codexTold';
import { cliModeOf, type TabChat, type Turn } from './tabChat';
import * as scripts from './tabScripts';

type Send = Extract<ChatAction, { kind: 'send' }>;

/** Claude takes a moment before it asks, or before its next tool. */
const STEP_MS = 600;

export interface TurnHooks {
  /** What the list shows of the conversation changed. */
  listChanged(tab: TabChat): void;
  /** A turn came to its end, however. */
  turnEnded(tab: TabChat): void;
  /** Images `chat.addImage` took, for a message. */
  images(ids: readonly string[]): ChatImage[];
  /** Types a command into the conversation's terminal, as the daemon does. */
  type(tab: TabChat, text: string): void;
  /** The desktop's frame has something new to say: other cards wait, or a command goes on. */
  frameChanged(tab: TabChat): void;
  /** The conversation with Codex goes on in `mode`. */
  setMode(tab: TabChat, mode: PermissionModeId): void;
}

export class TabTurns {
  private readonly codex: CodexTurns;
  private readonly agents: CodexAgents;
  private readonly plans: CodexPlans;
  private readonly questions: CodexQuestions;
  private readonly told: CodexTold;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly log: ChatLog,
    private readonly hooks: TurnHooks,
  ) {
    const tasks = new CodexTasks(runtime, (tab) => hooks.frameChanged(tab));
    this.agents = new CodexAgents(runtime, (tab) => hooks.frameChanged(tab));
    this.codex = new CodexTurns(runtime, log, {
      reply: (tab, turn, text, durationMs) => this.reply(tab, turn, text, durationMs),
      ended: (tab) => this.ended(tab),
      cardsChanged: (tab) => {
        hooks.frameChanged(tab);
        hooks.listChanged(tab);
      },
      askInPassing: (tab) => this.questions.ask(tab),
      goesOn: (tab, id, command) => tasks.begin(tab, id, command),
      sendsOut: (tab, item, over) => this.agents.sendOut(tab, item, over),
    });
    this.told = new CodexTold(runtime, log);
    this.questions = new CodexQuestions(runtime, log, (tab, words) => this.tell(tab, words));
    this.plans = new CodexPlans(runtime, log, {
      carryOut: (tab, mode) => {
        hooks.setMode(tab, mode);
        log.add(tab, goAhead());
        this.codex.carryOut(tab, this.open(tab));
      },
      say: (tab, words) => this.begin(tab, words, []),
    });
  }

  send(tab: TabChat, action: Send, key: string): ChatCommandResult {
    if (tab.provider !== 'codex' && action.text.startsWith('/') && action.images.length === 0) {
      this.hooks.type(tab, action.text);
      this.log.add(tab, {
        kind: 'command',
        name: action.text.slice(1).split(/\s/)[0] ?? '',
        text: '',
      });
      return { outcome: 'done' };
    }
    // 「立即送出」: the turn ends where it is, and this one goes in its place.
    const isNow = action.when === 'now' && tab.turn !== null && tab.isReady && !tab.relaunch;
    if (isNow) this.interrupt(tab);
    if (!isNow && (this.isHeld(tab) || tab.queue.length > 0)) {
      const entry = {
        ...this.log.queued(tab, key, action.text),
        images: this.hooks.images(action.images),
      };
      const isTold = action.when === 'nextStep' && this.canBeTold(tab, entry);
      if (isTold) this.told.tell(tab, [entry]);
      else this.log.setQueue(tab, [...tab.queue, entry]);
      return { outcome: 'queued', position: tab.queue.length };
    }
    const images = this.hooks.images(action.images);
    const unstored = tab.provider === 'codex' ? photoWithoutRoom(action.text, images.length) : 0;
    if (unstored > 0) return this.keepBack(tab, key, action.text, images, unstored);
    this.begin(tab, action.text, images);
    return { outcome: 'done' };
  }

  /** The `nth` of its images did not get into Linux: it waits for the person, with all of them. */
  private keepBack(
    tab: TabChat,
    key: string,
    text: string,
    images: ChatImage[],
    nth: number,
  ): ChatCommandResult {
    const params = { image: String(nth), images: String(images.length), reason: 'storage' };
    this.log.add(tab, { kind: 'notice', code: 'image_failed', params });
    this.log.setQueue(tab, [{ ...this.log.queued(tab, key, text), images, isFailed: true }]);
    return { outcome: 'queued', position: 1 };
  }

  /** The queue's head goes in when nothing holds it back. */
  sendNext(tab: TabChat): void {
    if (this.isHeld(tab)) return;
    const [next, ...rest] = tab.queue;
    if (!next || next.isFailed) return;
    this.log.setQueue(tab, rest);
    this.begin(tab, next.text, next.images, next.id);
  }

  /** What waits is read while the turn goes on; a command waits for its end. */
  tellNow(tab: TabChat): void {
    const entries = tab.queue.filter((entry) => !isTaken(entry) && this.canBeTold(tab, entry));
    this.told.tell(tab, entries);
    this.sendNext(tab);
  }

  private canBeTold({ provider }: TabChat, { text, images }: QueuedMessage): boolean {
    return provider === 'codex' && !needsOwnTurn(text, images.length);
  }

  unqueue(tab: TabChat, entry: string, isBackToBox: boolean): ChatCommandResult {
    const found = tab.queue.find((one) => one.id === entry);
    if (!found || isTaken(found)) {
      throw new DaemonError(apiError('not_found', 'no such entry in the queue'));
    }
    this.log.setQueue(
      tab,
      tab.queue.filter((one) => one.id !== entry),
    );
    return isBackToBox
      ? { outcome: 'withdrawn', text: found.text, images: found.images }
      : { outcome: 'done' };
  }

  /** A head that did not go in goes again, at once or when the turn ends. */
  retry(tab: TabChat): ChatCommandResult {
    const [head, ...rest] = tab.queue;
    if (head?.isFailed) {
      this.log.setQueue(tab, [{ ...head, isFailed: false }, ...rest]);
      this.sendNext(tab);
    }
    return { outcome: 'done' };
  }

  /** Ends the turn where it is; what was written stays. */
  stop(tab: TabChat): ChatCommandResult {
    if (this.interrupt(tab)) this.sendNext(tab);
    return { outcome: 'done' };
  }

  /** The turn ends as stopped, nothing sent after it; false when none ran. */
  interrupt(tab: TabChat): boolean {
    const turn = tab.turn;
    if (!turn) return false;
    tab.turn = null;
    if (turn.reply) this.log.change(tab, settledReply(turn.reply));
    const card = tab.items.find((item) => item.id === tab.asking);
    if (card?.body.kind === 'card') {
      this.log.change(tab, { ...card, body: { ...card.body, state: { state: 'cancelled' } } });
    }
    tab.asking = null;
    this.settle(tab);
    if (tab.provider === 'codex') this.codex.tellStopped(tab);
    this.log.add(tab, { kind: 'turnEnd', reason: 'stopped', files: [] });
    this.log.setStatus(tab, IDLE);
    this.hooks.turnEnded(tab);
    return true;
  }

  /** With Codex, what was on its way when its turn or the conversation ended is over too. */
  private settle(tab: TabChat): void {
    if (tab.provider !== 'codex') return;
    this.codex.settle(tab);
    this.agents.stopAll(tab);
    this.plans.pass(tab);
  }

  /** The conversation ends here: nothing in it is on its way any more, or waits. */
  end(tab: TabChat): void {
    this.settle(tab);
    this.questions.pass(tab);
  }

  answer(tab: TabChat, card: string, given: CardAnswer, viewer?: string): ChatCommandResult {
    const item = tab.items.find((one) => one.id === card);
    if (item?.body.kind !== 'card') {
      throw new DaemonError(apiError('not_found', 'no such card'));
    }
    if (item.body.state.state !== 'pending') return { outcome: 'alreadyAnswered', item };
    if (this.plans.isAskedIn(tab, card)) return this.plans.answer(tab, item, given, viewer);
    const taken = this.questions.answer(tab, item, given, viewer);
    if (taken) return taken;
    const turn = tab.turn;
    const isAsked = tab.asking === card || this.codex.isAsking(card);
    if (!isAsked || !turn) throw new DaemonError(apiError('not_found', 'no such card'));
    if (tab.provider === 'codex' && !fitsCodexCard(item.body.ask, given)) {
      throw new DaemonError(apiError('invalid_request', 'the answer does not fit'));
    }
    tab.asking = null;
    const kept = keptAnswer(item.body.ask, given);
    const state = answeredState(kept, this.runtime.timestamp(), viewer);
    this.log.change(tab, { ...item, body: { ...item.body, state } });
    if (tab.provider === 'codex') {
      this.codex.answered(tab, card, given);
      return { outcome: 'done' };
    }
    const { need: _answered, ...status } = tab.status;
    this.log.setStatus(tab, { ...status, state: 'replying' });
    this.reply(tab, turn, this.followUp(tab, item.body.ask.kind, given));
    return { outcome: 'done' };
  }

  /** Every queued message goes after the turn; nothing holds this one back. */
  isHeld(tab: TabChat): boolean {
    const isAtRest = tab.status.state === 'idle' || this.plans.isAsking(tab);
    return !tab.isReady || tab.isOver || tab.relaunch !== null || !isAtRest;
  }

  /** A turn begins on `text`, as typed at the terminal, or as `entry` of the queue. */
  begin(tab: TabChat, text: string, images: ChatImage[], entry?: string): void {
    this.plans.pass(tab);
    this.questions.pass(tab, entry);
    const order = tab.provider === 'codex' ? orderIn(text, images.length) : null;
    if (order === 'compact') {
      this.compact(tab);
      return;
    }
    const fromQueue = entry !== undefined;
    // Its place in Claude Code's record, which going back to it names.
    this.log.add(tab, { kind: 'user', text, images, fromQueue, ref: crypto.randomUUID() });
    if (tab.title === '') tab.title = text.slice(0, 60);
    const turn = this.open(tab);
    if (tab.provider === 'codex') {
      if (order) turn.order = order;
      this.codex.begin(tab, turn, text);
      return;
    }
    const script = scripts.scriptFor(text);
    switch (script.kind) {
      case 'reply':
        this.reply(tab, turn, script.text, script.durationMs);
        return;
      case 'tools':
        this.runTools(tab, turn);
        return;
      default:
        this.later(turn, tab, () => this.ask(tab, script.kind));
    }
  }

  /** `/compact` alone: a turn that says nothing, and no message of the person's. */
  private compact(tab: TabChat): void {
    const turn = this.open(tab);
    turn.order = 'compact';
    this.hooks.frameChanged(tab);
    this.codex.compact(tab, turn);
  }

  /** An answer nothing waited for: the turn that runs reads it at its next step, else it opens one. */
  private tell(tab: TabChat, words: string): void {
    if (this.isHeld(tab)) {
      this.told.tell(tab, [this.log.queued(tab, crypto.randomUUID(), words)]);
    } else this.begin(tab, words, []);
  }

  /** From here on a turn runs. */
  private open(tab: TabChat): Turn {
    const { tier } = tab.settings;
    const turn: Turn = tab.provider === 'codex' ? { reply: null, tier } : { reply: null };
    tab.turn = turn;
    this.log.setStatus(tab, {
      state: 'replying',
      isLive: true,
      turnStartedAt: this.runtime.timestamp(),
      turnTokens: 0,
    });
    this.hooks.listChanged(tab);
    return turn;
  }

  private ask(tab: TabChat, kind: 'permission' | 'question' | 'plan'): void {
    const card =
      kind === 'permission'
        ? scripts.permissionCard()
        : kind === 'question'
          ? scripts.questionCard()
          : scripts.planCard();
    const item = this.log.add(tab, { kind: 'card', ...card });
    tab.asking = item.id;
    const status =
      kind === 'permission'
        ? {
            state: 'needsApproval' as const,
            need: { kind: 'approval' as const, tool: 'Bash', subject: 'npm test' },
          }
        : kind === 'question'
          ? { state: 'needsAnswer' as const, need: { kind: 'questions' as const, count: 1 } }
          : { state: 'needsPlanReview' as const, need: { kind: 'planReview' as const } };
    this.log.setStatus(tab, { ...tab.status, ...status, turnTokens: 420 });
    this.hooks.listChanged(tab);
  }

  /** What Claude says once its card was answered, and what the answer changed meanwhile. */
  private followUp(tab: TabChat, kind: string, given: CardAnswer): string {
    if (given.kind === 'permission') {
      const isAllowed = given.decision === 'allow' || given.decision === 'allowSession';
      if (isAllowed) {
        const [, , , test] = scripts.toolCalls(tab.folder);
        if (test) this.log.add(tab, test);
      }
      return scripts.afterPermission(isAllowed);
    }
    if (given.kind === 'question') {
      const first = given.answers[0];
      return scripts.afterQuestion(
        given.isSkipped ? '你的判斷' : (first?.labels[0] ?? first?.other ?? '—'),
      );
    }
    if (given.kind === 'plan' && given.decision.kind === 'approve') {
      const then = given.decision.then;
      tab.cli.setMode(cliModeOf(then));
      tab.controls = { ...tab.controls, mode: then };
      this.log.emit(tab, { kind: 'controlsChanged', controls: tab.controls });
      return scripts.afterPlan(true, '');
    }
    if (given.kind === 'plan' && given.decision.kind === 'keepPlanning') {
      return scripts.afterPlan(false, given.decision.note);
    }
    return kind === 'permission' ? scripts.afterPermission(true) : scripts.AFTER_TOOLS;
  }

  private runTools(tab: TabChat, turn: Turn): void {
    const calls = scripts.toolCalls(tab.folder);
    calls.forEach((call, index) => {
      this.runtime.schedule(STEP_MS * (index + 1), () => {
        if (tab.turn === turn) this.log.add(tab, call);
      });
    });
    this.runtime.schedule(STEP_MS * (calls.length + 1), () => {
      if (tab.turn === turn) this.reply(tab, turn, scripts.AFTER_TOOLS);
    });
  }

  private reply(tab: TabChat, turn: Turn, text: string, durationMs?: number): void {
    turn.reply = streamReply(this.runtime, this.log, tab, text, {
      isGoing: () => tab.turn === turn,
      onDone: () => this.ended(tab),
      ...(durationMs ? { durationMs } : {}),
    });
  }

  /** The turn ended by itself: what waits goes in, else the person is asked about its plan. */
  private ended(tab: TabChat): void {
    const plan = tab.turn?.isPlan ? tab.turn.reply?.item.id : undefined;
    tab.turn = null;
    this.hooks.turnEnded(tab);
    this.sendNext(tab);
    if (plan === undefined || tab.turn) return;
    this.plans.ask(tab, plan);
    this.hooks.listChanged(tab);
  }

  private later(turn: Turn, tab: TabChat, task: () => void): void {
    this.runtime.schedule(STEP_MS, () => {
      if (tab.turn === turn) task();
    });
  }
}
