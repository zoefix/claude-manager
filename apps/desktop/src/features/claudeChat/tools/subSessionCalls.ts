// Claude's own tools for its sub-sessions in plain words, by name where the call has one: 「開了
// 子對話「登入頁」」. The view of a running conversation with Claude gets none of these calls, only
// the start card; one opened again has them all, and one with Codex always does. What they answered
// is the app's own English (`hooks/sessions.ts`), and no line says more was done than that does.
import type { TFunction } from 'i18next';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';
import { field } from '../runs/commandWords';
import { unique } from '../runs/unique';

type Step = 'start' | 'send' | 'list';

const STEPS: Readonly<Record<string, Step>> = {
  mcp__cm__start_session: 'start',
  mcp__cm__send_to_session: 'send',
  mcp__cm__list_sessions: 'list',
};

/** A call that opens a sub-session, writes to one or looks at them. */
export function isSubSessionCall(tool: string): boolean {
  return Object.hasOwn(STEPS, tool);
}

const MAX_LINE_CHARS = 200;

/** How an answer that got somewhere begins, what that came to, and the sub-session's name. */
const ANSWERS = [
  ['done', /^Started the sub-session "(.*)" \(id /],
  ['skipped', /^The person chose Skip: the sub-session "(.*)" was not started\./],
  ['done', /^Sent to "(.*)"\. Its reply /],
  ['left', /^Queued for "(.*)": it goes in /],
] as const;

function cameOf({ output }: ToolChild) {
  for (const [came, words] of ANSWERS) {
    const name = words.exec(output.trimStart())?.[1];
    if (name !== undefined) return { came, name };
  }
  // No answer came, or none that reads so: only what was asked is known.
  return { came: 'asked', name: '' } as const;
}

function wordsOf(item: ToolChild, step: Step, isLive: boolean, name: string, t: TFunction): string {
  const wrapper = wrapperIn(t('chat.subSessions.named', { title: '' }));
  const which = name
    ? t('chat.subSessions.named', { title: nestQuotes(name, wrapper) })
    : t('chat.subSessions.one');
  if (isLive || item.state === 'running') return t(`chat.subSessions.live.${step}`, { which });
  if (item.state === 'error') return t(`chat.subSessions.failed.${step}`, { which });
  if (step === 'list') return t('chat.subSessions.done.list');
  const { came } = cameOf(item);
  if (came === 'skipped' || came === 'left') return t(`chat.subSessions.${came}`, { which });
  return t(`chat.subSessions.${came}.${step}`, { which });
}

/** 「開了子對話「登入頁」」, 「看了子對話的進度」; null for a call of another tool. */
export function subSessionCallTitle(item: ToolChild, isLive: boolean, t: TFunction): string | null {
  const step = STEPS[item.tool];
  if (!step) return null;
  const name = cameOf(item).name || field(item.input, 'title').trim();
  return wordsOf(item, step, isLive, name, t);
}

/** What several of one tool in one line came to, each said once; null for calls of another tool. */
export function subSessionCallPhrases(
  items: readonly ToolChild[],
  t: TFunction,
): { text: string; count: number }[] | null {
  const step = STEPS[items[0]?.tool ?? ''];
  if (!step) return null;
  const texts = items.map((item) => wordsOf(item, step, false, '', t));
  return unique(texts).map((text) => ({
    text,
    count: texts.filter((each) => each === text).length,
  }));
}

/** The first line of a message to a sub-session, whose id alone tells a person nothing. */
export function subSessionMessage(item: ToolChild): string | null {
  if (STEPS[item.tool] !== 'send') return null;
  const [line = ''] = field(item.input, 'message').trim().split('\n', 1);
  return line.slice(0, MAX_LINE_CHARS);
}
