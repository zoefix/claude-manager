// A card of the contract as the `request` row the app's cards draw. The contract gives what a
// card asks in its own words; a waiting permission card's own input comes in the desktop's frame
// (`ChatDesktop.cards`, by the card's id), often a frame after the card. Until then, and once the
// card was answered, the input the card reads is made again from its words; what cannot be made
// again is listed in `knownDifferences.ts`.
import type { CardAnswer, CardAsk, CardState, PermissionOption as Offered } from '@/gen/proto';
import type { PermissionState, ChatItem as ShownItem } from '../chatModel';
import { askerLine, type CardLine } from '../permission/cardLines';
import { folderName } from '../permission/folderName';
import {
  keptIn,
  type PermissionOption,
  type PermissionSuggestion,
} from '../permission/suggestions';
import type { PlanFollowMode } from '../plan/planFollowUp';
import { type SaidProvider, saysWhoAsks } from '../provider';
import { toolTarget } from '../toolSummary';
import { isRecord } from '../wireValues';
import type { ReadCard } from './decodeCard';
import { MAX_PERMISSION_OPTIONS } from './limits';
import type { CardInput } from './toDesktopState';

/** `planFollowUp.ts`'s, which brings the terminal along with it. */
const PLAN_FOLLOW_MODES: readonly PlanFollowMode[] = ['auto', 'acceptEdits', 'default'];

export type RequestItem = Extract<ShownItem, { kind: 'request' }>;

/** Words the projection cannot make itself. */
export interface ProjectionWords {
  /** What choosing a permission option reads as afterwards, as `optionLabel` words it. */
  optionLabel(option: PermissionOption): string;
  /** What stands for an answer that is a secret. */
  secretAnswer(): string;
}

/** The bridge's tools for the cards that are not a tool's permission. */
export const QUESTION_TOOL = 'AskUserQuestion';
export const PLAN_TOOL = 'ExitPlanMode';
export const START_SESSION_TOOL = 'mcp__cm__start_session';

/** Fields `fullInput` shows first, as they are. */
const LEAD_FIELDS = ['command', 'file_path', 'url', 'path'] as const;

const FILES: Record<PermissionOption['scope'], string | null> = {
  session: null,
  local: '.claude/settings.local.json',
  project: '.claude/settings.json',
  user: '~/.claude/settings.json',
};
const DESTINATIONS = {
  session: 'session',
  local: 'localSettings',
  project: 'projectSettings',
  user: 'userSettings',
} as const;

/**
 * An input whose card reads as the contract's: its title from `subject`, the `description`, and
 * `detail` whole under them. The detail is the bridge's input as `fullInput` showed it, so it goes
 * back under the field whose first line names the subject. An input the plugin cut is as it was,
 * and one the engine cut reads the same way, so the card says that not all of it is shown.
 */
export function permissionInput(
  ask: Extract<CardAsk, { kind: 'permission' }>,
  given?: CardInput,
): unknown {
  // The tool's own input, once the desktop's frame has it: an edit's card can show its diff.
  if (given?.input !== undefined && given.input !== null && typeof given.input === 'object') {
    return given.input;
  }
  const detail = ask.detail ?? '';
  const described = ask.description ? { description: ask.description } : {};
  if (detail === '') return described;
  const isCut = ask.detailTotal !== undefined;
  if (isCut || (ask.subject === '' && detail.startsWith('{'))) return { truncated: detail };
  const first = detail.split('\n', 1)[0] ?? '';
  const lead = LEAD_FIELDS.find((field) => toolTarget({ [field]: first }).short === ask.subject);
  return { [lead ?? 'command']: detail, ...described };
}

/**
 * The same where the card's lines say what is said of the request (`words`): it stands at the
 * start of an input that was cut, and is not said twice.
 */
function wordedInput(ask: Extract<CardAsk, { kind: 'permission' }>, given?: CardInput): unknown {
  const input = permissionInput(ask, given);
  const said = given?.words && ask.description ? `${ask.description}\n\n` : null;
  if (said === null || !isRecord(input) || typeof input.truncated !== 'string') return input;
  const { truncated } = input;
  return truncated.startsWith(said) ? { ...input, truncated: truncated.slice(said.length) } : input;
}

function parseRule(subject: string) {
  const match = /^([^()]+)\((.*)\)$/s.exec(subject);
  return match?.[1] && match[2]
    ? { toolName: match[1], ruleContent: match[2] }
    : { toolName: subject };
}

/** The CLI's suggestions as far as the options state them, each at its index. */
export function suggestionsOf(
  options: readonly (Omit<Offered, 'subjects'> & { subjects: readonly string[] })[],
): (PermissionSuggestion | null)[] {
  const suggestions: (PermissionSuggestion | null)[] = [];
  for (const option of options) {
    if (option.index >= MAX_PERMISSION_OPTIONS || option.scope === 'unknown') continue;
    const destination = DESTINATIONS[option.scope];
    const suggestion: PermissionSuggestion | null =
      option.kind === 'rule'
        ? {
            type: 'addRules',
            rules: option.subjects.map(parseRule),
            behavior: 'allow',
            destination,
          }
        : option.kind === 'mode'
          ? { type: 'setMode', mode: option.subjects[0] ?? '', destination }
          : option.kind === 'directory'
            ? { type: 'addDirectories', directories: option.subjects, destination }
            : null;
    if (!suggestion) continue;
    while (suggestions.length < option.index) suggestions.push(null);
    suggestions[option.index] = suggestion;
  }
  return suggestions;
}

function offeredOption(option: Offered, provider: SaidProvider): PermissionOption | null {
  const { kind, scope, subjects } = option;
  if (kind === 'unknown' || scope === 'unknown') return null;
  return {
    index: option.index,
    kind,
    scope,
    subjects: kind === 'directory' ? subjects.map(folderName) : subjects,
    ...keptIn(FILES[scope], provider),
  };
}

/** A question's answer as its agent took it, and the answers in the card's words. */
function questionSummary(
  ask: CardAsk,
  answer: Extract<CardAnswer, { kind: 'question' }>,
  words: ProjectionWords,
) {
  if (answer.isSkipped) return '';
  const questions = ask.kind === 'question' ? ask.questions : [];
  // To what was asked in passing all that was said is the answer, an option and words of one's own.
  const isAllTaken = ask.kind === 'question' && ask.isInPassing === true;
  return answer.answers
    .map((given, index) => {
      if (questions[index]?.isSecret) return words.secretAnswer();
      const other = given.other?.trim() ?? '';
      if (isAllTaken || questions[index]?.isMulti) {
        return [...given.labels, ...(other ? [other] : [])].join(', ');
      }
      return other || (given.labels[0] ?? '');
    })
    .join('、');
}

function summaryOf(
  ask: CardAsk,
  answer: CardAnswer,
  words: ProjectionWords,
  provider: SaidProvider,
): string {
  if (answer.kind === 'question') return questionSummary(ask, answer, words);
  if (answer.kind === 'plan') {
    return answer.decision.kind === 'keepPlanning' ? answer.decision.note.trim() : '';
  }
  if (answer.kind !== 'permission' || answer.decision !== 'allow' || answer.option === undefined)
    return '';
  const offered = ask.kind === 'permission' ? ask.options : [];
  const option = offered.find((entry) => entry.index === answer.option);
  const known = option && offeredOption(option, provider);
  return known ? words.optionLabel(known) : '';
}

function answeredState(answer: CardAnswer): PermissionState {
  switch (answer.kind) {
    case 'permission':
      if (answer.decision === 'deny') return 'denied';
      return answer.decision === 'unknown' ? 'cancelled' : 'allowed';
    case 'question':
      // Skipped whole: Claude heard that the person would not answer, as a refusal reads.
      return answer.isSkipped ? 'denied' : 'allowed';
    case 'plan':
      if (answer.decision.kind === 'keepPlanning') return 'denied';
      return answer.decision.kind === 'approve' ? 'allowed' : 'cancelled';
    case 'subSession':
      return answer.isStarted ? 'allowed' : 'denied';
    case 'terminal':
      return 'moved';
    default:
      return 'cancelled';
  }
}

function stateOf(ask: CardAsk, state: CardState): PermissionState {
  switch (state.state) {
    case 'pending':
      return 'pending';
    case 'answered':
      // Start may still have been refused; with no session yet either, it is on its way.
      if (ask.kind === 'subSession' && ask.refusal !== undefined) return 'denied';
      return answeredState(state.answer);
    case 'settled':
      return 'allowed';
    case 'inTerminal':
      return 'moved';
    default:
      return 'cancelled';
  }
}

function planModeOf(answer: CardAnswer | null): PlanFollowMode | undefined {
  if (answer?.kind !== 'plan' || answer.decision.kind !== 'approve') return undefined;
  const { then } = answer.decision;
  return PLAN_FOLLOW_MODES.find((mode) => mode === then);
}

function askedOf(ask: CardAsk, given: CardInput | undefined) {
  switch (ask.kind) {
    case 'permission':
      return {
        request: 'permission' as const,
        tool: ask.tool,
        input: wordedInput(ask, given),
        suggestions: suggestionsOf(ask.options),
      };
    case 'question':
      return {
        request: 'question' as const,
        tool: QUESTION_TOOL,
        input: {
          questions: ask.questions.map((question) => ({
            question: question.text,
            ...(question.header === undefined ? {} : { header: question.header }),
            multiSelect: question.isMulti,
            ...(question.isSecret ? { isSecret: true } : {}),
            options: question.options.map((option) => ({
              label: option.label,
              ...(option.description === undefined ? {} : { description: option.description }),
            })),
          })),
        },
        suggestions: [],
        ...(ask.isInPassing ? { isInPassing: true as const } : {}),
      };
    case 'planReview':
      return {
        request: 'plan' as const,
        tool: PLAN_TOOL,
        input: { plan: ask.plan },
        suggestions: [],
        thenModes: PLAN_FOLLOW_MODES.filter((mode) => ask.then.includes(mode)),
      };
    case 'subSession':
      // As `subSession/subSessionModel.ts` reads it back.
      return {
        request: 'session' as const,
        tool: START_SESSION_TOOL,
        input: {
          title: ask.title,
          prompt: ask.prompt,
          folder: ask.folder ?? null,
          worktree: ask.isWorktree === true,
          ...(ask.session === undefined ? {} : { session: ask.session }),
          ...(ask.refusal === undefined ? {} : { refusal: ask.refusal }),
          ...(ask.limit === undefined ? {} : { limit: ask.limit }),
          ...(ask.provider === undefined ? {} : { provider: ask.provider }),
          ...(ask.resetsAt === undefined ? {} : { resetsAt: ask.resetsAt }),
        },
        suggestions: [],
      };
    default:
      return null;
  }
}

/** The daemon's own words on a card, by codes: on one that waits, and ahead of a question later. */
function linesOf(
  { ask, words }: ReadCard,
  given: CardInput | undefined,
  provider: SaidProvider,
): { words?: readonly CardLine[] } {
  if (given?.words) return { words: given.words };
  if (words) return { words };
  const first = ask.kind === 'question' && saysWhoAsks(provider) ? ask.questions[0] : undefined;
  const line = first ? askerLine(first.text) : null;
  return line ? { words: [line] } : {};
}

/**
 * The row a card is; null for a card of a kind this app cannot draw. `given` is what the desktop's
 * frame says the card's tool was given, while it waits, and `provider` whose agent it is that asks.
 */
export function toRequest(
  id: string,
  card: ReadCard,
  words: ProjectionWords,
  given?: CardInput,
  provider?: SaidProvider,
): RequestItem | null {
  const asked = askedOf(card.ask, given);
  if (!asked) return null;
  const { state } = card;
  const answer = state.state === 'answered' || state.state === 'settled' ? state.answer : null;
  const planMode = planModeOf(answer);
  // An answer the daemon learned only in words (a replay of the bridge's log) reads as them.
  const label = state.state === 'answered' ? (state.label ?? '') : '';
  return {
    kind: 'request',
    id,
    ...asked,
    ...linesOf(card, given, provider),
    canRemember: given?.canRemember === true,
    state: stateOf(card.ask, state),
    summary: (answer ? summaryOf(card.ask, answer, words, provider) : '') || label,
    ...(planMode ? { planMode } : {}),
    ...(state.state === 'inTerminal' && state.isExpired ? { isExpired: true as const } : {}),
    ...(state.state === 'settled'
      ? { settled: { outcome: state.outcome === 'ask' ? 'ask' : 'denied', reason: state.reason } }
      : {}),
  };
}
