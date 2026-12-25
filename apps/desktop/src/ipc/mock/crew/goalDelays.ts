// What an answer of a goal's 駕駛員 waits for (`CrewGoal.delay`): its Linux, its Claude Code, another
// lead, the conversation being compacted; and the preview's leads that are busy as it opens.
import { accountOf } from '@/features/crew/model/workers';
import type {
  CrewGoal,
  CrewGoalDelayReason,
  CrewShortage,
  CrewTask,
  CrewWaitingMessage,
  TeamLeadChange,
} from '../../types';
import { ids } from '../fixtures';
import type { MockRuntime } from '../runtime';
import { leadChatsOf } from './leadChats';
import { account } from './samples';

/** How long an idle goal's lead takes to be there, in the preview. */
const TAKE_UP_MS = { linux: 7000, claude: 10_000 } as const;
const DELAYS = ['linux', 'claude', 'handover', 'compacting'] as const;
const SHORTAGES = ['computer', 'linux', 'connections', 'files'] as const;

export class GoalDelays {
  constructor(
    private readonly runtime: MockRuntime,
    private readonly changed: (goal: CrewGoal) => void,
  ) {}

  /**
   * `?leadBusy`: 「登入頁改版」's lead runs a command, 「桌面版捲動卡頓」's thinks long.
   * `?leadWaits`: 「登入頁改版」 waits for a lead that rests, two messages with it.
   * `?leadShort=computer`, `linux`, `connections`: 「登入頁改版」 and one waiting task wait for that;
   * `files`: the task alone, which is an agent's.
   * `?leadNews`: 「登入頁改版」's news waits for the person's word.
   * `?leadRecord`: 「登入頁改版」's record is large; `?leadStuck`: its lead could not get ready;
   * `?leadStuck=busy`: in a sandbox with too much to do, and is tried again by itself.
   * `?leadDelay=linux`, `claude`, `handover`, `compacting`: 「登入頁改版」 as it waits for that.
   * `?leadAgain`: its lead's last turn failed, and it goes on by itself in a few minutes;
   * `?leadStopped`: the person stopped it while it waited for a lead.
   */
  fromUrl(goals: readonly CrewGoal[], tasks: readonly CrewTask[]): void {
    if (typeof window === 'undefined') return;
    const params = new URLSearchParams(window.location.search);
    const [signIn, scroll] = goals;
    const chats = leadChatsOf(this.runtime);
    if (params.has('leadBusy')) {
      if (signIn?.session) chats.keepBusy(signIn.session, 'command');
      if (scroll?.session) chats.keepBusy(scroll.session, 'thinking');
    }
    if (signIn && params.has('leadWaits')) {
      this.wait(signIn);
      this.keep(signIn, 'w1', '忘記密碼改用簡訊');
      this.keep(signIn, 'w2', '登出也補一個測試');
    }
    const short = SHORTAGES.find((each) => each === params.get('leadShort'));
    if (signIn && short) {
      if (short !== 'files') this.shortOf(signIn, short);
      const task = tasks.find((each) => each.wait?.reason === 'seat');
      if (task) task.wait = { reason: 'memory', short };
    }
    if (signIn && params.has('leadNews')) signIn.newsWaits = true;
    if (signIn && params.has('leadRecord')) signIn.record = { bytes: 620e6, limit: 1e9 };
    if (signIn && params.has('leadStuck')) this.stuck(signIn);
    if (signIn?.waiting && params.get('leadStuck') === 'busy') {
      signIn.waiting.until = new Date(this.runtime.now() + 2 * 60_000).toISOString();
    }
    const reason = DELAYS.find((each) => each === params.get('leadDelay'));
    if (signIn && reason) this.begin(signIn, reason);
    if (signIn && params.has('leadAgain')) {
      signIn.goesOnAt = new Date(this.runtime.now() + 4 * 60_000).toISOString();
    }
    if (signIn && params.has('leadStopped')) {
      this.wait(signIn);
      delete signIn.waiting;
    }
  }

  /** `goal` waits for that from now on. */
  begin(goal: CrewGoal, reason: CrewGoalDelayReason): void {
    const left = reason === 'handover' ? account(ids.work) : goal.lead;
    goal.delay = {
      reason,
      since: this.runtime.timestamp(),
      ...(left ? { worker: left } : {}),
      ...(reason === 'handover' ? { cause: 'five_hour_limit' as const } : {}),
    };
    if (!goal.session) return;
    if (reason === 'compacting') {
      leadChatsOf(this.runtime).keepBusy(goal.session, 'compacting');
      return;
    }
    goal.state = 'starting';
    leadChatsOf(this.runtime).restart(goal.session);
  }

  end(goal: CrewGoal): void {
    delete goal.delay;
    goal.state = 'running';
    if (goal.session) leadChatsOf(this.runtime).ready(goal.session);
  }

  /** The person's words for a goal in no conversation: the goal holds them, and says so. */
  keep(goal: CrewGoal, key: string, text: string, images: readonly string[] = []): void {
    const message: CrewWaitingMessage = {
      key,
      text: text.slice(0, 500),
      ...(images.length > 0 ? { images: images.length } : {}),
      at: this.runtime.timestamp(),
    };
    goal.waitingMessages = [...(goal.waitingMessages ?? []), message];
  }

  /** `goal` waits for a lead that rests, with words the person said meanwhile. */
  wait(goal: CrewGoal): void {
    goal.state = 'waiting';
    goal.waiting = {
      reason: 'resting',
      ...(goal.lead ? { worker: goal.lead } : {}),
      until: new Date(this.runtime.now() + 100 * 60_000).toISOString(),
    };
    delete goal.chat;
  }

  /** The person stopped `goal` while it waited for a lead: it waits for them. */
  isStopped(goal: CrewGoal): boolean {
    return goal.state === 'waiting' && goal.waiting === undefined;
  }

  /** `goal` waits for room to start its lead in. */
  shortOf(goal: CrewGoal, short: CrewShortage): void {
    this.wait(goal);
    goal.waiting = {
      reason: 'memory',
      short,
      ...(goal.lead ? { worker: goal.lead } : {}),
    };
  }

  /** `goal`'s lead could not get ready on its conversation, whose record grew far too large. */
  stuck(goal: CrewGoal): void {
    this.wait(goal);
    goal.waiting = {
      reason: 'claude_not_ready',
      why: 'timed_out',
      ...(goal.lead ? { worker: goal.lead } : {}),
    };
    goal.record = { bytes: 3.6e9, limit: 1e9 };
  }

  /** `goal`'s lead goes on in a new conversation, as the person asked. */
  takeOver(goal: CrewGoal): void {
    if (!goal.lead || !goal.session) return;
    const change: TeamLeadChange = {
      from: goal.lead,
      to: goal.lead,
      cause: 'started_anew',
      contextLost: true,
      at: this.runtime.timestamp(),
    };
    goal.leadChanges = [...(goal.leadChanges ?? []), change];
    delete goal.record;
    delete goal.waiting;
    goal.state = 'idle';
    this.takeUp(goal);
  }

  /** A lead took it up: what waited goes into the conversation it runs in now. */
  resume(goal: CrewGoal): void {
    delete goal.waiting;
    const waited = goal.waitingMessages ?? [];
    delete goal.waitingMessages;
    this.takeUp(goal);
    for (const { text } of waited) {
      if (goal.session) leadChatsOf(this.runtime).hear(goal.session, text);
    }
  }

  /** An idle goal's lead takes it up: its Linux first, then its Claude Code. */
  takeUp(goal: CrewGoal): void {
    const instance = goal.lead && accountOf(goal.lead.worker);
    if (!instance || !goal.session) return;
    goal.chat = { instance, session: goal.session };
    if (!this.runtime.options.live) {
      goal.state = 'running';
      return;
    }
    this.begin(goal, 'linux');
    this.runtime.schedule(TAKE_UP_MS.linux, () => {
      this.begin(goal, 'claude');
      this.changed(goal);
    });
    this.runtime.schedule(TAKE_UP_MS.claude, () => {
      this.end(goal);
      this.changed(goal);
    });
  }
}
