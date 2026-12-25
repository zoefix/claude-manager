// What Codex does with a chat tab's message in the preview, step by step, by the words in it:
// 「權限」 waits on the card of a command, 「限制」 on that of one its own limits stopped, 「改檔」 on
// that of a file, 「多檔」 on that of several, 「兩張」 on two cards at once, 「問我」 on a subagent's
// question and 「密碼」 on one for a secret; 「順便」 asks something in passing. 「工具」 runs what needs
// no asking, 「伺服器」 a command that goes on after the turn, and some of what 「拒絕」 tries is turned
// down without a card. The connection drops with 「斷線」, there is none for a while with 「斷網」,
// 「失敗」 ends in an error and 「太長」 in a conversation that is too long; with 「額度」 the five hours
// are used up, with 「方案」 the person's plan has no Codex, and either keeps what waits. 「提醒」 has
// Codex warn of something. What is asked for with 「表單」, 「網址」 and 「更多權限」 nobody can give here
// yet. The rest gets a reply, as Claude gives it, or in plan mode a plan. With 「存不進去」 the last of a
// message's photos keeps it back, and `/compact` alone is no message at all. 「子代理」 sends out a
// subagent and waits for it, and 「背景子代理」 leaves it at work.
import type { PermissionModeId } from '@/gen/proto';
import {
  type AskedCard,
  askedAgain,
  askedBySubagent,
  askedForSecret,
  askedTest,
  type CodexCall,
  edited,
  editedMany,
  ran,
  toolCalls,
} from './codexCards';
import { turnedDownSteps } from './codexTurnedDown';
import { hoursAhead } from './desktopFrame';
import { scriptFor } from './tabScripts';

export type Step =
  | { kind: 'think'; text: string }
  | { kind: 'run'; call: CodexCall }
  /** Each call waits on a card of its own, all of them at once. */
  | { kind: 'ask'; calls: CodexCall[] }
  | { kind: 'question'; asked: AskedCard }
  /** It asks, and works on. */
  | { kind: 'inPassing' }
  /** The command goes on once the turn is over. */
  | { kind: 'leave'; call: CodexCall }
  /** A subagent goes to work; the turn waits for it, but for one that `isLeft` to itself. */
  | { kind: 'sendOut'; isLeft: boolean }
  /** A rule says no in the person's stead, to all of them at once. */
  | { kind: 'turnDown'; calls: CodexCall[] }
  /** What the daemon tells by a code: what it called off itself, or what Codex warns of. */
  | { kind: 'tell'; code: string; params?: Record<string, string> }
  /** The connection drops, after `half` of a reply where there is one: what each try is told with. */
  | { kind: 'drop'; half?: string; tries: readonly string[] }
  | { kind: 'say'; text: string; durationMs?: number }
  /** What it says last is a plan. */
  | { kind: 'plan'; text: string; durationMs?: number }
  /** `limit`: for want of quota, by the window that ran out where it is one. */
  | { kind: 'fail'; detail: string; limit?: { window?: string; resetsAt?: string } };

const THINK: Step = { kind: 'think', text: '先看 `src/auth.rs` 怎麼更新 token，再決定改哪裡。' };
const LOOKING = '我先看 `src/auth.rs` 怎麼更新 token，再決定改哪裡。';
const OFFLINE = 'Reconnecting... waiting for network';
const WARNING =
  'Codex is ignoring 1 unrecognized configuration setting.\n  config.toml: `model_speed`';
const TOO_LONG =
  "Prompt is too long · Codex ran out of room in the model's context window. Start a new thread.";

/** What it asks for that nobody can give here yet, by the words in the message. */
function refusedIn(text: string): Step | null {
  if (/表單|\bform\b/i.test(text)) {
    return { kind: 'tell', code: 'codex_elicitation', params: { server: 'notes', mode: 'form' } };
  }
  if (/網址|\baddress\b/i.test(text)) {
    return { kind: 'tell', code: 'codex_elicitation', params: { mode: 'url' } };
  }
  if (/更多權限|\bmore permissions\b/i.test(text)) {
    return { kind: 'tell', code: 'codex_permissions_refused', params: { agent: 'Ada' } };
  }
  return null;
}

/** Which of `count` photos finds no room in Linux with a message of these words; 0 for none. */
export function photoWithoutRoom(text: string, count: number): number {
  return /存不進去|\bno room\b/i.test(text) ? count : 0;
}

/** What carrying out a plan takes; where each change is asked about, that waits on its card. */
export function planSteps(mode: PermissionModeId | undefined, folder: string): Step[] {
  const change = edited(folder);
  return [
    mode === 'acceptEdits' ? { kind: 'run', call: change } : { kind: 'ask', calls: [change] },
    { kind: 'run', call: askedTest },
  ];
}

/** `plan` is what a message comes to in plan mode, where it is no word for something else. */
export function stepsFor(text: string, folder: string, plan: string | null = null): Step[] {
  if (/兩張|\btwo cards\b/i.test(text)) {
    return [THINK, { kind: 'ask', calls: [askedTest, edited(folder)] }];
  }
  if (/改檔|\bedit\b/i.test(text)) return [THINK, { kind: 'ask', calls: [edited(folder)] }];
  if (/多檔|\bmany files\b/i.test(text)) {
    return [THINK, { kind: 'ask', calls: [editedMany(folder)] }];
  }
  if (/限制|\blimits\b/i.test(text)) return [THINK, { kind: 'ask', calls: [askedAgain] }];
  if (/拒絕|\bturned down\b/i.test(text)) return [THINK, ...turnedDownSteps(folder)];
  if (/提醒|\bwarning\b/i.test(text)) {
    return [
      { kind: 'tell', code: 'codex_warning', params: { detail: WARNING } },
      { kind: 'say', text: LOOKING },
    ];
  }
  if (/太長|\btoo long\b/i.test(text)) return [THINK, { kind: 'fail', detail: TOO_LONG }];
  if (/失敗|\bfail\b/i.test(text)) {
    return [THINK, { kind: 'fail', detail: 'stream disconnected before completion' }];
  }
  if (/額度|\busage limit\b/i.test(text)) {
    const detail = 'You’ve hit your usage limit. Try again later.';
    return [
      THINK,
      { kind: 'fail', detail, limit: { window: 'five_hour', resetsAt: hoursAhead(3) } },
    ];
  }
  if (/方案|\bno plan\b/i.test(text)) {
    const detail =
      'To use Codex with your ChatGPT plan, upgrade to Plus: https://example.com/plus.';
    return [{ kind: 'fail', detail, limit: {} }];
  }
  if (/斷線|\bdrop\b/i.test(text)) {
    const tries = [1, 2, 3].map((count) => `Reconnecting... ${count}/5`);
    return [
      { kind: 'drop', half: LOOKING.slice(0, 18), tries },
      { kind: 'say', text: LOOKING },
    ];
  }
  if (/斷網|\boffline\b/i.test(text)) {
    return [
      { kind: 'drop', tries: Array(8).fill(OFFLINE) },
      { kind: 'say', text: LOOKING },
    ];
  }
  if (/子代理|\bsubagent\b/i.test(text)) {
    const isLeft = /背景|\bbackground\b/i.test(text);
    const words = isLeft
      ? '我找了一個子代理去看，它會自己做下去。'
      : '子代理看完了：有兩個地方會更新 token，測試還沒有蓋到「快到期」的情況。';
    return [THINK, { kind: 'sendOut', isLeft }, { kind: 'say', text: words }];
  }
  if (/伺服器|\bserver\b/i.test(text)) {
    return [
      { kind: 'leave', call: ran('npm run dev', '') },
      { kind: 'say', text: '開發伺服器跑起來了，會一直開著：<http://localhost:5173/>。' },
    ];
  }
  if (/順便|\bin passing\b/i.test(text)) {
    return [
      THINK,
      { kind: 'inPassing' },
      { kind: 'run', call: askedTest },
      { kind: 'say', text: '登入的部分做好了，測試也都過了。顏色和字等你決定，再補上去。' },
    ];
  }
  if (/密碼|\bsecret\b/i.test(text)) return [THINK, { kind: 'question', asked: askedForSecret() }];
  const refused = refusedIn(text);
  if (refused) return [refused, { kind: 'say', text: '那就先不用，我改用別的做法。' }];
  const script = scriptFor(text);
  switch (script.kind) {
    case 'permission':
      return [THINK, { kind: 'ask', calls: [askedTest] }];
    case 'question':
      return [THINK, { kind: 'question', asked: askedBySubagent('Ada') }];
    case 'tools':
      return [THINK, ...toolCalls(folder).map((call): Step => ({ kind: 'run', call }))];
    case 'reply':
      if (plan !== null) return [THINK, { ...script, kind: 'plan', text: plan }];
      return script.durationMs ? [THINK, { ...script, kind: 'say' }] : [{ ...script, kind: 'say' }];
    default:
      if (plan !== null) return [THINK, { kind: 'plan', text: plan }];
      return [{ kind: 'say', text: '收到。我先看過專案，再說明要改哪裡。' }];
  }
}
