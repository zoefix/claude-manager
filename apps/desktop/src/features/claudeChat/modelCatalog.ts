// The models and efforts of Claude Code, as each account's own says them (`claude.models`, a
// conversation's controls). Nothing here knows a model or a version: one that comes out later
// shows by the same rules.
import type { TFunction } from 'i18next';
import type { ModelChoice as ListedModel, ModelTier } from '@/gen/proto';

export interface ModelChoice {
  /** What the CLI takes: an alias it lists, or a full id. */
  value: string;
  name: string;
  /** What Claude Code says it is for. */
  description?: string;
  /** The full id `value` stands for now. */
  model?: string;
  /** The efforts it takes, lowest first: empty for none, absent when Claude Code did not say. */
  efforts?: readonly string[];
  /** The effort it goes at where nobody chose one; absent when its agent did not say. */
  defaultEffort?: string;
  /** Whether it has fast mode; absent when Claude Code did not say. */
  hasFast?: boolean;
  /** The speeds it may run at beside its standard one, where its agent lists any. */
  tiers?: readonly ModelTier[];
  /** An earlier model: it goes under 「更多模型」. */
  isOlder?: boolean;
}

export const NO_ROWS: readonly ModelChoice[] = [];

/** The efforts with words of their own under `chat.effort`, lowest first. */
export const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'] as const;
type NamedEffort = (typeof EFFORTS)[number];

/** One lower-case word, as `is_effort_word` of cm-proto; which ones a model takes is its own. */
const EFFORT_WORD = /^[a-z][a-z0-9_-]{0,19}$/;
/** Hands the choice back to the model: no effort of its own. */
const AUTO_EFFORT = 'auto';

/** Whether Claude Code may call an effort so, in this version or a later one; `auto` too. */
export function isEffortWord(value: unknown): value is string {
  return typeof value === 'string' && EFFORT_WORD.test(value);
}

/** Whether a session may be asked for this effort, known to this app or not. */
export function isEffort(value: string | null | undefined): value is string {
  return isEffortWord(value) && value !== AUTO_EFFORT;
}

const isNamed = (effort: string): effort is NamedEffort =>
  (EFFORTS as readonly string[]).includes(effort);

/** An effort in words; one this app has none for reads as the CLI spells it: `ultra`, Ultra. */
export function effortName(effort: string, t: TFunction): string {
  return isNamed(effort) ? t(`chat.effort.${effort}`) : capitalized(effort);
}

/**
 * The effort a model runs at when `wanted` is asked for: that one where it takes it, or did not
 * say what it takes; else the nearest below, else its lowest. Null for a model that takes none.
 */
export function fittingEffort(
  wanted: string,
  efforts: readonly string[] | undefined,
  rows: readonly ModelChoice[] = [],
): string | null {
  if (!efforts || efforts.includes(wanted)) return wanted;
  const scales: readonly (readonly string[])[] = [EFFORTS, ...rows.map((row) => row.efforts ?? [])];
  const scale = scales.find((levels) => levels.includes(wanted));
  // One no list has comes from a newer model: above all that this one takes.
  const lower = scale ? scale.slice(0, scale.indexOf(wanted)) : efforts;
  return efforts.findLast((level) => lower.includes(level)) ?? efforts[0] ?? null;
}

/** Every effort the rows name, for a model that did not say which ones it takes. */
export function offeredEfforts(rows: readonly ModelChoice[]): readonly string[] {
  const named = [...new Set(rows.flatMap((row) => row.efforts ?? []))];
  return named.length > 0 ? named : EFFORTS;
}

export function capitalized(word: string): string {
  return `${word.charAt(0).toUpperCase()}${word.slice(1)}`;
}

const PREFIX = 'claude-';
/** Parts of a version at most: more digits are something else. */
const MAX_VERSION_PARTS = 3;
/** Words that leave the choice to the CLI. */
const NO_MODEL: ReadonlySet<string> = new Set(['default', 'auto', 'inherit']);
/** The end of an id that asks for the long context of the same model. */
const LONG_CONTEXT = '[1m]';

/**
 * What a person calls a model: `claude-opus-5-6` is Opus 5.6 and the alias `haiku` is Haiku,
 * whatever follows (a date, a provider's own version, `[1m]`). Null for a name not built so. The
 * same rule as cm-proto's `claude_model_name`, held to one fixture.
 */
export function modelName(id: string): string | null {
  const [plain = ''] = id.trim().toLowerCase().split(/[[@:]/);
  const at = plain.indexOf(PREFIX);
  if (at === -1) return /^[a-z]+$/.test(plain) && !NO_MODEL.has(plain) ? capitalized(plain) : null;
  const words: string[] = [];
  const version: string[] = [];
  const after: string[] = [];
  for (const part of plain.slice(at + PREFIX.length).split('-')) {
    if (/^[a-z]+$/.test(part)) {
      if (part !== 'latest') (version.length === 0 ? words : after).push(capitalized(part));
    } else if (/^\d{1,2}$/.test(part) && version.length < MAX_VERSION_PARTS) {
      version.push(part);
    } else {
      break;
    }
  }
  // `claude-3-5-sonnet` has them the other way round.
  const family = words.length > 0 ? words : after.splice(0);
  if (family.length === 0) return null;
  return [...family, ...(version.length > 0 ? [version.join('.')] : []), ...after].join(' ');
}

/**
 * Whether a row is a model to choose. The daemon leaves out the CLI's own default and the
 * long-context variants; an earlier one, as another computer's may be, can list them too.
 */
const isChoice = ({ id }: ListedModel): boolean =>
  !NO_MODEL.has(id.toLowerCase()) && !id.endsWith(LONG_CONTEXT);

/** The rows of a list the daemon gave, in its order; one that is only an id is named by it. */
export function modelRows(listed: readonly ListedModel[]): ModelChoice[] {
  return listed
    .filter(isChoice)
    .map(({ id, label, description, model, efforts, defaultEffort, hasFast, tiers, isOlder }) => ({
      value: id,
      name: label && label !== id ? label : (modelName(id) ?? id),
      ...(description ? { description } : {}),
      ...(model ? { model } : {}),
      ...(efforts ? { efforts } : {}),
      ...(defaultEffort ? { defaultEffort } : {}),
      ...(hasFast === undefined ? {} : { hasFast }),
      ...(tiers && tiers.length > 0 ? { tiers } : {}),
      ...(isOlder ? { isOlder } : {}),
    }));
}

export const isMain = (row: ModelChoice): boolean => row.isOlder !== true;
export const isOlder = (row: ModelChoice): boolean => row.isOlder === true;

/** Without what the CLI adds in brackets (`sonnet[1m]`), for comparing. */
export const plainId = (model: string) => model.replace(/\[.*$/, '').toLowerCase();

/** The row a model belongs to, however it is spelled: `sonnet`, `claude-sonnet-5-6[1m]`. */
export function rowOf<Row extends ModelChoice>(
  model: string | null | undefined,
  rows: readonly Row[],
): Row | undefined {
  if (!model) return undefined;
  const id = plainId(model);
  return (
    rows.find((row) => plainId(row.value) === id) ??
    rows.find((row) => row.model !== undefined && plainId(row.model) === id) ??
    rows.find((row) => row.name === modelName(id))
  );
}

export function modelLabel(
  model: string | null | undefined,
  rows: readonly ModelChoice[] = [],
): string {
  if (!model) return '';
  return rowOf(model, rows)?.name ?? modelName(model) ?? model.replace(/\[.*$/, '');
}
