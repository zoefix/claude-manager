// A card as the daemon sent it: what it asks, and where its answer stands.
import type { Card, CardAnswer, CardAsk, CardState, ChatProvider, PlanDecision } from '@/gen/proto';
import { type CardLine, isDaemonsOwn, readCardLines } from '../permission/cardLines';
import { knownProvider } from '../provider';
import { REFUSALS } from '../subSession/subSessionModel';
import { isRecord } from '../wireValues';
import { bool, count, list, optional, type Raw, readMode, str, strings, word } from './decode';
import { cutUtf8, MAX_PERMISSION_OPTIONS, MAX_PLAN_BYTES, MAX_QUESTIONS } from './limits';

/**
 * A card with what the daemon says on it by codes, which the contract's bindings leave out: only
 * where the card is the daemon's own. Codex's come beside the card (`ChatDesktop.cards`).
 */
export type ReadCard = Card & { words?: readonly CardLine[] };

export function readCard(value: Raw): ReadCard | null {
  const ask = readAsk(value.ask);
  const words = readCardLines(value.words);
  return (
    ask && {
      ask,
      state: readCardState(value.state),
      ...(words && isDaemonsOwn(words) ? { words } : {}),
    }
  );
}

function readAsk(value: unknown): CardAsk | null {
  if (!isRecord(value)) return null;
  switch (value.kind) {
    case 'permission':
      return {
        kind: 'permission',
        tool: str(value.tool) ?? '',
        subject: str(value.subject) ?? '',
        ...optional('description', str(value.description)),
        options:
          list(
            value.options,
            (option) =>
              isRecord(option) && count(option.index) !== undefined
                ? {
                    index: count(option.index) ?? 0,
                    kind: word(option.kind, ['rule', 'mode', 'directory'] as const),
                    scope: word(option.scope, ['session', 'local', 'project', 'user'] as const),
                    subjects: strings(option.subjects),
                  }
                : null,
            MAX_PERMISSION_OPTIONS,
          ) ?? [],
        ...optional('detail', str(value.detail)),
        ...optional('detailTotal', count(value.detailTotal)),
      };
    case 'question':
      return {
        kind: 'question',
        questions:
          list(
            value.questions,
            (question) =>
              isRecord(question) && typeof question.text === 'string'
                ? {
                    text: question.text,
                    ...optional('header', str(question.header)),
                    options:
                      list(question.options, (option) =>
                        isRecord(option) && typeof option.label === 'string'
                          ? {
                              label: option.label,
                              ...optional('description', str(option.description)),
                            }
                          : null,
                      ) ?? [],
                    isMulti: question.isMulti === true,
                    ...(question.isSecret === true ? { isSecret: true } : {}),
                  }
                : null,
            MAX_QUESTIONS,
          ) ?? [],
        ...(value.isInPassing === true ? { isInPassing: true } : {}),
      };
    case 'planReview':
      return {
        kind: 'planReview',
        plan: cutUtf8(str(value.plan) ?? '', MAX_PLAN_BYTES),
        ...optional('planTotal', count(value.planTotal)),
        // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
        then: list(value.then, (mode) => readMode(mode)) ?? [],
      };
    case 'subSession':
      return {
        kind: 'subSession',
        title: str(value.title) ?? '',
        prompt: str(value.prompt) ?? '',
        ...optional('folder', str(value.folder)),
        ...(value.isWorktree === true ? { isWorktree: true } : {}),
        ...optional('session', str(value.session)),
        ...optional(
          'refusal',
          typeof value.refusal === 'string' ? word(value.refusal, REFUSALS) : undefined,
        ),
        ...optional('limit', count(value.limit)),
        ...optional<'provider', ChatProvider>(
          'provider',
          value.provider === undefined ? undefined : (knownProvider(value.provider) ?? 'unknown'),
        ),
        ...optional('resetsAt', str(value.resetsAt)),
      };
    default:
      return { kind: 'unknown' };
  }
}

function readCardState(value: unknown): CardState {
  if (!isRecord(value)) return { state: 'unknown' };
  switch (value.state) {
    case 'pending':
    case 'cancelled':
      return { state: value.state };
    case 'inTerminal':
      return { state: 'inTerminal', ...(value.isExpired === true ? { isExpired: true } : {}) };
    case 'answered': {
      const viewer = isRecord(value.viewer) ? str(value.viewer.id) : undefined;
      const name = isRecord(value.viewer) ? str(value.viewer.name) : undefined;
      return {
        state: 'answered',
        answer: readAnswer(value.answer),
        by: word(value.by, ['desktop', 'phone'] as const),
        at: str(value.at) ?? '',
        ...optional(
          'viewer',
          viewer === undefined ? undefined : { id: viewer, ...optional('name', name) },
        ),
        ...optional('label', str(value.label)),
      };
    }
    case 'settled':
      return {
        state: 'settled',
        answer: readAnswer(value.answer),
        outcome: word(value.outcome, ['denied', 'ask'] as const),
        reason: str(value.reason) ?? '',
      };
    default:
      return { state: 'unknown' };
  }
}

function readAnswer(value: unknown): CardAnswer {
  if (!isRecord(value)) return { kind: 'unknown' };
  switch (value.kind) {
    case 'permission':
      return {
        kind: 'permission',
        decision: word(value.decision, ['allow', 'allowSession', 'deny'] as const),
        ...optional('option', count(value.option)),
        ...optional('note', str(value.note)),
      };
    case 'question':
      return {
        kind: 'question',
        answers:
          list(value.answers, (answer) =>
            isRecord(answer)
              ? { labels: strings(answer.labels), ...optional('other', str(answer.other)) }
              : null,
          ) ?? [],
        ...(value.isSkipped === true ? { isSkipped: true } : {}),
      };
    case 'plan':
      return { kind: 'plan', decision: readPlanDecision(value.decision) };
    case 'subSession':
      return { kind: 'subSession', isStarted: bool(value.isStarted) === true };
    case 'terminal':
      return { kind: 'terminal' };
    default:
      return { kind: 'unknown' };
  }
}

function readPlanDecision(value: unknown): PlanDecision {
  if (!isRecord(value)) return { kind: 'unknown' };
  if (value.kind === 'approve') {
    // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
    return { kind: 'approve', then: readMode(value.then) };
  }
  if (value.kind === 'keepPlanning') return { kind: 'keepPlanning', note: str(value.note) ?? '' };
  return { kind: 'unknown' };
}
