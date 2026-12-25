// The subagents of the preview's conversations with Codex: one that a turn sends out, which works
// a step at a time and sends out another of its own, and those of a page that is read again. Of
// these the record has one, has lost another, and gives the last when it is asked a second time.
import type { ChatItem, DesktopTask, DesktopTaskStep, ItemBody } from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import type { MockRuntime } from '../runtime';
import { type CodexCall, ran } from './codexCards';
import { changeTask, endTask, runningTask } from './codexTasks';
import { answered, recorded, said } from './pastItems';
import type { TabChat } from './tabChat';

/** What one is sent out for, and what it does about it. */
interface Errand {
  /** What it goes by where nobody tells what it was asked, as with the newer kind. */
  name?: string;
  prompt: string;
  moves: readonly Move[];
  answer: string;
  effort: string;
}

/** A command it runs, one it may not run, or a subagent of its own. */
type Move = { runs: CodexCall } | { mayNot: CodexCall } | { sendsOut: Errand };

const MOVE_MS = 1200;
const MODEL = 'gpt-mock-codex-mini';

const COVERAGE: Errand = {
  prompt: '查一下測試有沒有蓋到 token「快到期」的情況，有的話是哪幾個。',
  moves: [
    { runs: ran('rg -n expires_in tests', 'tests/auth_test.rs:31:    let token = expired();\n') },
    { runs: ran('sed -n 1,80p tests/auth_test.rs', '#[test]\nfn renews_an_expired_token() {\n') },
  ],
  answer: '沒有。現有的 14 個測試只有「還沒到期」和「已經過期」兩種。',
  effort: 'low',
};

const RENEWALS: Errand = {
  prompt:
    '看看這個專案有哪些地方會更新 token，列出檔案和行號。\n\n只看，不要改任何檔案。順便確認測試有沒有蓋到「快到期」的情況，再和官方文件核對一次。',
  moves: [
    {
      runs: ran(
        'rg -n refresh_token src',
        'src/auth.rs:42:    self.refresh_token().await?;\nsrc/jobs/keep_alive.rs:18:    auth.refresh_token().await?;\n',
      ),
    },
    { runs: ran('sed -n 30,60p src/auth.rs', 'if token.is_expired() {\n') },
    { sendsOut: COVERAGE },
    { mayNot: ran('curl -s https://example.com/oauth/spec', '') },
  ],
  answer: `有 **兩個地方** 會更新 token：

- \`src/auth.rs:42\`，每次請求之前
- \`src/jobs/keep_alive.rs:18\`，每 10 分鐘一次

測試沒有蓋到「快到期」的情況。官方文件沒有獲准下載，所以還沒有核對。`,
  effort: 'medium',
};

const OLD_APPS: Errand = {
  prompt: '查一下舊版 App 還在用哪幾種登入方式。',
  moves: [],
  answer: '',
  effort: 'medium',
};

const RELEASES: Errand = {
  name: 'release_notes',
  prompt: '',
  moves: [{ runs: ran('git log --oneline -5 -- CHANGELOG.md', '4f1c2aa 2.4.0\n9b07e35 2.3.1\n') }],
  answer: '更新說明寫到 2.4.0，還沒有提到登入。',
  effort: 'low',
};

interface PastAgent {
  /** Its place in the record, between two of the other items (`codexPast.ts`). */
  at: number;
  errand: Errand;
  /** Nothing is left of it, or it cannot be read the first time. */
  trouble?: 'gone' | 'once';
}

const PAST: readonly PastAgent[] = [
  { at: 4.25, errand: RENEWALS },
  { at: 4.375, errand: OLD_APPS, trouble: 'gone' },
  { at: 4.5, errand: RELEASES, trouble: 'once' },
];

/** What the conversation shows of it: its name, or how what it was told begins, and all of that. */
function given({ name, prompt }: Errand): { description: string; prompt?: string } {
  return name ? { description: name } : { description: prompt.split('\n')[0] ?? '', prompt };
}

const callFor = (errand: Errand): CodexCall => ({
  name: 'Agent',
  category: 'agent',
  target: '',
  input: given(errand),
  output: '',
});

/** The call with which a turn sends one out. */
export const sentOut = callFor(RENEWALS);

function stepOf(id: string, move: Move, startedAt: string): DesktopTaskStep {
  const call = 'runs' in move ? move.runs : 'mayNot' in move ? move.mayNot : callFor(move.sendsOut);
  const { name: tool, input } = call;
  return { id, tool, input, state: 'running', output: '', startedAt, isBlocked: false };
}

function ended(step: DesktopTaskStep, move: Move, endedAt: string): DesktopTaskStep {
  if ('mayNot' in move) return { ...step, state: 'stopped', isRefused: true, endedAt };
  return { ...step, state: 'done', output: 'runs' in move ? move.runs.output : '', endedAt };
}

function taskOf(id: string, errand: Errand, cliId: string, startedAt: string): DesktopTask {
  return {
    id,
    kind: 'agent',
    title: given(errand).description,
    detail: '',
    command: '',
    state: 'running',
    isBackground: true,
    startedAt,
    cliId,
    steps: [],
    stepCount: 0,
    summary: '',
    result: '',
    isHandedBack: false,
    model: MODEL,
    effort: errand.effort,
  };
}

function withStep(task: DesktopTask, step: DesktopTaskStep): DesktopTask {
  const steps = [...task.steps.filter(({ id }) => id !== step.id), step];
  return { ...task, steps, stepCount: steps.length };
}

export class CodexAgents {
  private count = 0;

  constructor(
    private readonly runtime: MockRuntime,
    /** The desktop's frame has something new to say. */
    private readonly changed: (tab: TabChat) => void,
  ) {}

  /** The one that item `item` started goes to work; `over` hears that it ended, however. */
  sendOut(tab: TabChat, item: string, over: () => void): void {
    this.begin(tab, item, RENEWALS, undefined, over);
  }

  /** Those that work are stopped, with what each of them sent out. */
  stopAll(tab: TabChat): void {
    const working = tab.tasks.filter(({ kind, state }) => kind === 'agent' && state === 'running');
    for (const { id } of working) {
      const task = runningTask(tab, id);
      if (task) endTask(tab, task, this.runtime.timestamp());
    }
    if (working.length > 0) this.changed(tab);
  }

  private begin(
    tab: TabChat,
    id: string,
    errand: Errand,
    parent: string | undefined,
    over: () => void,
  ): void {
    this.count += 1;
    const task = taskOf(id, errand, `mock-agent-${this.count}`, this.runtime.timestamp());
    tab.tasks = [...tab.tasks, parent === undefined ? task : { ...task, parent }];
    this.changed(tab);
    this.next(tab, id, errand, 0, over);
  }

  /** Its move at `at`, and those after it, for as long as nobody stops it. */
  private next(tab: TabChat, id: string, errand: Errand, at: number, over: () => void): void {
    const task = tab.isOver ? null : runningTask(tab, id);
    if (!task) {
      over();
      return;
    }
    const now = this.runtime.timestamp();
    const move = errand.moves[at];
    if (!move) {
      changeTask(tab, { ...task, state: 'done', result: errand.answer, endedAt: now });
      this.changed(tab);
      over();
      return;
    }
    const step = stepOf(`${id}-${at}`, move, now);
    changeTask(tab, withStep(task, step));
    this.changed(tab);
    this.runtime.schedule(MOVE_MS, () => {
      const goOn = () => this.next(tab, id, errand, at + 1, over);
      const working = runningTask(tab, id);
      if (working) {
        changeTask(tab, withStep(working, ended(step, move, this.runtime.timestamp())));
        this.changed(tab);
      }
      if (working && 'sendsOut' in move) {
        this.begin(tab, step.id, move.sendsOut, working.cliId, goOn);
      } else goOn();
    });
  }
}

/** The id `recorded` gives its row. */
const rowOf = ({ at }: PastAgent) => `c-${at}`;

function saidBefore(past: PastAgent): ItemBody {
  const id = rowOf(past);
  const { name, category, target, input, output } = callFor(past.errand);
  return {
    kind: 'tool',
    call: id,
    name,
    category,
    group: id,
    target,
    state: 'done',
    isBlocked: false,
    input,
    output,
  };
}

/** A turn that is over long since: what three subagents were sent out for, and what came of it. */
export function pastAgentItems(): ChatItem[] {
  return [
    recorded(4.125, 'u', said('還有哪些地方會動到登入？分頭找人看一下')),
    ...PAST.map((past) => recorded(past.at, 'c', saidBefore(past))),
    recorded(4.75, 'a', answered('除了登入頁，還有 `src/jobs/keep_alive.rs` 會更新 token。')),
  ];
}

/** What the record has of the one item `item` started, asked for the `nth` time. */
export function recordedAgent(item: string, nth: number): DesktopTask | null {
  const past = PAST.find((one) => rowOf(one) === item);
  if (!past) return null;
  const { at, errand, trouble } = past;
  if (trouble === 'gone') {
    throw new DaemonError(apiError('codex_conversation_missing', 'no such conversation'));
  }
  if (trouble === 'once' && nth === 1) {
    throw new DaemonError(apiError('internal', 'the record could not be read'));
  }
  const began = Date.parse(recorded(at, 'c', said('')).at);
  const when = (count: number) => new Date(began + count * 9_000).toISOString();
  const steps = errand.moves.map((move, nr) =>
    ended(stepOf(`${item}-${nr}`, move, when(nr)), move, when(nr + 1)),
  );
  return {
    ...taskOf(item, errand, `mock-agent-${at}`, when(0)),
    state: 'done',
    steps,
    stepCount: steps.length,
    result: errand.answer,
    endedAt: when(steps.length + 1),
  };
}
