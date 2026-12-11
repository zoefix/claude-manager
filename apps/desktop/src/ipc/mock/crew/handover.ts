// A goal's handover page as the mock's 協作 puts it together (docs/crew.md〈駕駛員對話〉): its open
// tasks, its lead's watches and its members' waits, the jobs that run and what waits for the
// person come from the state; what its leads wrote and planned, and the asks settled, live here.
import type {
  CrewAsk,
  CrewHandover,
  CrewHandoverAnswer,
  CrewHandoverMerge,
  CrewHandoverNote,
  CrewHandoverPlan,
} from '../../types';
import { goalIds } from './samples';
import type { CrewState } from './state';

const MINUTE = 60_000;
/** As many notes as the daemon keeps of a goal. */
const MAX_NOTES = 5;

/** What a goal's page holds that the rest of the state does not. */
export interface HandoverKept {
  /** Newest first. */
  notes: CrewHandoverNote[];
  /** Asks the person answered or dismissed, newest first. */
  answered: CrewHandoverAnswer[];
  planned?: CrewHandoverPlan;
}

export function sampleHandovers(now: number): Map<string, HandoverKept> {
  const at = (minutes: number) => new Date(now + minutes * MINUTE).toISOString();
  const signIn: HandoverKept = {
    notes: [
      {
        text: '在做：登入頁改版。表單樣式和失敗次數限制做完了；「登入狀態與權杖更新」在等 CI，綠了就合併。\n答應過使用者：鎖定時間照客服規定，定案前先問他。\n接下來：權杖更新合併後，派「登入流程測試」。\n留意：權杖更新和表單樣式改到同一個檔案，合併前先看衝突；「第三方登入」還在試做法，不要催。',
        by: '駕駛員',
        at: at(-48),
        cause: 'record_too_large',
      },
      {
        text: '忘記密碼流程做到一半，在等使用者決定重設連結用信件還是簡訊。\n下一步：決定後讓前端接著做，再補測試。',
        by: '備援駕駛員',
        at: at(-100),
        cause: 'nearly_full',
      },
    ],
    answered: [
      { id: 'k00091', kind: 'report', text: '舊的登入頁先留一週，確認沒問題再刪。', at: at(-25) },
      {
        id: 'k00090',
        kind: 'question',
        text: '第三方登入先做 Google 還是 GitHub？',
        answer: '先做 Google',
        at: at(-40),
      },
    ],
    planned: {
      cause: 'nearly_full',
      since: at(-3),
      isAsked: false,
      until: at(12),
      to: '備援駕駛員',
    },
  };
  return new Map([[goalIds.signIn, signIn]]);
}

const newestFirst =
  <T>(at: (item: T) => string) =>
  (first: T, second: T) =>
    at(second).localeCompare(at(first));

function startOfDay(now: number): string {
  const day = new Date(now);
  day.setHours(0, 0, 0, 0);
  return day.toISOString();
}

export function handoverOf(crew: CrewState, id: string): CrewHandover {
  const goal = crew.goal(id);
  const kept = crew.handovers.get(id);
  const today = startOfDay(crew.runtime.now());
  const mine = crew.tasks.filter((task) => task.goal === id);
  const merged = mine.flatMap((task): CrewHandoverMerge[] =>
    task.closed?.how === 'merged' && task.closed.at >= today
      ? [{ task: task.id, title: task.title, memberName: task.memberName, at: task.closed.at }]
      : [],
  );
  const pending = crew.watches
    .filter((watch) => watch.goal === id && watch.state === 'pending')
    .sort((first, second) => first.deadline.localeCompare(second.deadline));
  const waits = pending.filter((watch) => watch.task);
  return structuredClone({
    goal: id,
    at: crew.runtime.timestamp(),
    tasks: mine.filter((task) => task.state !== 'closed').sort(newestFirst((task) => task.since)),
    watches: pending.filter((watch) => !watch.task),
    ...(waits.length > 0 ? { waits } : {}),
    jobs: crew.jobs
      .filter((job) => job.goal === id && job.state === 'running')
      .sort(newestFirst((job) => job.startedAt)),
    asks: [...(goal.asks ?? [])].sort(newestFirst((ask) => ask.at)),
    answered: (kept?.answered ?? []).filter((answer) => answer.at >= today),
    merged: merged.sort(newestFirst((merge) => merge.at)),
    notes: (kept?.notes ?? []).slice(0, MAX_NOTES),
    ...(kept?.planned ? { planned: kept.planned } : {}),
  });
}

/** An ask the person settled, which the page lists for the rest of the day; no answer: dismissed. */
export function keepAnswer(crew: CrewState, ask: CrewAsk, answer?: string): void {
  const kept = crew.handovers.get(ask.goal) ?? { notes: [], answered: [] };
  kept.answered.unshift({
    id: ask.id,
    kind: ask.kind,
    text: ask.text,
    ...(answer === undefined ? {} : { answer }),
    at: crew.runtime.timestamp(),
  });
  crew.handovers.set(ask.goal, kept);
}
