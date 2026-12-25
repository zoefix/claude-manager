// Reading what the daemon sends, one value at a time (`protocol.md`, 版本相容): whatever does not
// have the shape of its kind reads as null, or as `unknown` for an item's body, and nothing here
// throws. What the viewer keeps is always of the generated types.
import type {
  ChatControls,
  ChatEndReason,
  ChatNeed,
  ChatRef,
  ChatStatus,
  KeptCopy,
  ModelChoice,
  ModelTier,
  PermissionModeId,
  QueuedMessage,
  QueuedStage,
  Switching,
  TerminalOption,
  TerminalPrompt,
} from '@/gen/proto';
import { isRecord } from '../wireValues';
import { MAX_PERMISSION_OPTIONS } from './limits';

export type Raw = Record<string, unknown>;

export function str(value: unknown): string | undefined {
  return typeof value === 'string' ? value : undefined;
}

export function num(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined;
}

/** A whole number of zero or more. */
export function count(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : undefined;
}

export function bool(value: unknown): boolean | undefined {
  return typeof value === 'boolean' ? value : undefined;
}

/** One of `allowed`, or `unknown` for any other word, as the contract's lenient enums read. */
export function word<T extends string>(value: unknown, allowed: readonly T[]): T | 'unknown' {
  return allowed.find((entry) => entry === value) ?? 'unknown';
}

/** Each entry `read` makes something of; null when `value` is no list. */
export function list<T>(value: unknown, read: (entry: unknown) => T | null, limit = Infinity) {
  if (!Array.isArray(value)) return null;
  const kept: T[] = [];
  for (const entry of value) {
    if (kept.length >= limit) break;
    const each = read(entry);
    if (each !== null) kept.push(each);
  }
  return kept;
}

export function strings(value: unknown): string[] {
  return list(value, (entry) => str(entry) ?? null) ?? [];
}

/** An optional field: absent stays absent, so a value reads back as it was sent. */
export function optional<K extends string, V>(key: K, value: V | undefined): { [P in K]?: V } {
  return (value === undefined ? {} : { [key]: value }) as { [P in K]?: V };
}

/** Milliseconds since the epoch of a timestamp; null for one that does not read as a time. */
export function millis(value: unknown): number | null {
  if (typeof value !== 'string') return null;
  const at = Date.parse(value);
  return Number.isFinite(at) ? at : null;
}

export function readChatRef(value: unknown): ChatRef | null {
  if (!isRecord(value)) return null;
  const instance = str(value.instance);
  const session = str(value.session);
  return instance && session ? { instance, session } : null;
}

export function isSameChat(a: ChatRef | null, b: ChatRef | null): boolean {
  return (
    a !== null &&
    b !== null &&
    a.instance.toLowerCase() === b.instance.toLowerCase() &&
    a.session.toLowerCase() === b.session.toLowerCase()
  );
}

const MODES = ['default', 'acceptEdits', 'plan', 'auto', 'bypass', 'dontAsk'] as const;
const STATES = [
  'needsApproval',
  'needsAnswer',
  'needsPlanReview',
  'replying',
  'idle',
  'finished',
  'failed',
] as const;
const REASONS = ['question', 'plan', 'permission', 'elicitation', 'dialog', 'menu'] as const;
const CANNOT_RESUME = [
  'noRecord',
  'folderGone',
  'engineOff',
  'enginePaused',
  'archived',
  'missing',
] as const;

export function readMode(value: unknown): PermissionModeId {
  return word(value, MODES);
}

function readMenuOption(value: unknown): TerminalOption | null {
  if (!isRecord(value)) return null;
  const number = count(value.number);
  const text = str(value.text);
  if (number === undefined || text === undefined) return null;
  return { number, text, ...(value.isSelected === true ? { isSelected: true } : {}) };
}

/** What a menu of the CLI's own shows, as the daemon read it off the screen. */
function readPrompt(value: unknown): TerminalPrompt | undefined {
  if (!isRecord(value)) return undefined;
  const title = str(value.title);
  if (title === undefined) return undefined;
  const options = list(value.options, readMenuOption, MAX_PERMISSION_OPTIONS) ?? [];
  return { title, ...(options.length > 0 ? { options } : {}) };
}

function readNeed(value: unknown): ChatNeed | undefined {
  if (!isRecord(value)) return undefined;
  switch (value.kind) {
    case 'approval':
      return { kind: 'approval', tool: str(value.tool) ?? '', subject: str(value.subject) ?? '' };
    case 'questions':
      return { kind: 'questions', count: count(value.count) ?? 0 };
    case 'planReview':
      return { kind: 'planReview' };
    case 'terminal':
      return {
        kind: 'terminal',
        reason: word(value.reason, REASONS),
        ...(value.isExpired === true ? { isExpired: true } : {}),
        ...optional('prompt', readPrompt(value.prompt)),
      };
    default:
      return { kind: 'unknown' };
  }
}

export function readStatus(value: unknown): ChatStatus | null {
  if (!isRecord(value)) return null;
  const isLive = bool(value.isLive);
  if (isLive === undefined) return null;
  const turnStartedAt = millis(value.turnStartedAt) === null ? undefined : str(value.turnStartedAt);
  const cannotSend =
    value.cannotSend === undefined
      ? undefined
      : word(value.cannotSend, ['inTerminal', 'queueFull', 'inUse', 'notRunning'] as const);
  const cannotResume =
    value.cannotResume === undefined ? undefined : word(value.cannotResume, CANNOT_RESUME);
  return {
    state: word(value.state, STATES),
    ...optional('need', readNeed(value.need)),
    isLive,
    ...optional('turnStartedAt', turnStartedAt),
    turnTokens: count(value.turnTokens) ?? 0,
    ...optional('cannotSend', cannotSend),
    ...optional('cannotResume', cannotResume),
    ...optional('isUnseen', bool(value.isUnseen)),
  };
}

/** What it says of a copy it comes from; null for what comes from the record itself. */
export function readKept(value: unknown): KeptCopy | null {
  if (!isRecord(value) || millis(value.until) === null) return null;
  return {
    until: str(value.until) ?? '',
    ...(value.isCut === true ? { isCut: true } : {}),
  };
}

/** The speeds a model or a conversation lists; one with no id is none. */
export function readTiers(value: unknown): ModelTier[] {
  return (
    list(value, (entry) => {
      if (!isRecord(entry)) return null;
      const id = str(entry.id);
      if (!id) return null;
      return {
        id,
        label: str(entry.label) || id,
        ...optional('description', str(entry.description)),
      };
    }) ?? []
  );
}

function readChoice(value: unknown): ModelChoice | null {
  if (!isRecord(value)) return null;
  const id = str(value.id);
  if (!id) return null;
  return {
    id,
    label: str(value.label) ?? id,
    ...optional('description', str(value.description)),
    ...optional('model', str(value.model)),
    ...optional('efforts', Array.isArray(value.efforts) ? strings(value.efforts) : undefined),
    ...optional('defaultEffort', str(value.defaultEffort)),
    ...optional('hasFast', bool(value.hasFast)),
    ...optional('tiers', value.tiers === undefined ? undefined : readTiers(value.tiers)),
    ...(value.isOlder === true ? { isOlder: true } : {}),
  };
}

function readSwitching(value: unknown): Switching | undefined {
  if (!isRecord(value)) return undefined;
  return {
    ...optional('mode', value.mode === undefined ? undefined : readMode(value.mode)),
    ...optional('model', str(value.model)),
    ...optional('effort', str(value.effort)),
  };
}

export function readControls(value: unknown): ChatControls | null {
  if (!isRecord(value)) return null;
  return {
    ...optional('mode', value.mode === undefined ? undefined : readMode(value.mode)),
    modes: list(value.modes, (entry) => readMode(entry)) ?? [],
    ...optional('model', str(value.model)),
    models: list(value.models, readChoice) ?? [],
    ...optional('effort', str(value.effort)),
    efforts: strings(value.efforts),
    ...optional('switching', readSwitching(value.switching)),
    ...optional('pickedModel', str(value.pickedModel)),
    ...optional(
      'modelOptions',
      value.modelOptions === undefined ? undefined : strings(value.modelOptions),
    ),
  };
}

/** Whole: more than a `send` may queue waits once what was going in came back to a full queue. */
export function readQueue(value: unknown): QueuedMessage[] | null {
  return list(value, readQueued);
}

function readQueued(value: unknown): QueuedMessage | null {
  if (!isRecord(value)) return null;
  const id = str(value.id);
  if (!id) return null;
  return {
    id,
    key: str(value.key) ?? '',
    text: str(value.text) ?? '',
    images: readImages(value.images),
    isFailed: value.isFailed === true,
    ...optional('stage', readStage(value.stage)),
  };
}

const STAGES = ['waiting', 'handed', 'backgrounding', 'interrupting', 'compacting'] as const;

/** Where a message for Claude's next step is; a word of a newer daemon's is `unknown`. */
function readStage(value: unknown): QueuedStage | undefined {
  if (typeof value !== 'string') return undefined;
  return STAGES.find((stage) => stage === value) ?? 'unknown';
}

const IMAGE_TYPES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp'] as const;

export function readImages(value: unknown) {
  return (
    list(value, (entry) => {
      if (!isRecord(entry)) return null;
      const id = str(entry.id);
      if (!id) return null;
      return {
        id,
        mediaType: word(entry.mediaType, IMAGE_TYPES),
        bytes: count(entry.bytes) ?? 0,
        ...optional('thumbnail', str(entry.thumbnail)),
      };
    }) ?? []
  );
}

export function readEndReason(value: unknown): ChatEndReason {
  return word(value, ['exited', 'failed', 'unsupported']);
}
