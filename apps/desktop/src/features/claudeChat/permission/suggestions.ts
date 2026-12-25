// The "always allow" options the CLI suggests with a permission request
// (`permission_suggestions`). Each is checked as the bridge checks it, and one that fails becomes
// null where it stood, so the index the answer names always points at the CLI's own entry. Only
// options whose effect this app can state exactly are offered; anything else is left out.
import { keepsRules, providerName, type SaidProvider } from '../provider';
import { isRecord } from '../wireValues';
import { folderName } from './folderName';

const MAX_SUGGESTIONS = 8;
const MAX_SUGGESTIONS_JSON = 16 * 1024;
const MAX_RULES = 20;
const MAX_TOOL_CHARS = 256;
const MAX_RULE_CHARS = 2000;
const MAX_MODE_CHARS = 32;
const MAX_DIRECTORIES = 20;
const MAX_DIRECTORY_CHARS = 4096;

const TYPES = [
  'addRules',
  'replaceRules',
  'removeRules',
  'setMode',
  'addDirectories',
  'removeDirectories',
] as const;
const DESTINATIONS = [
  'session',
  'localSettings',
  'projectSettings',
  'userSettings',
  'cliArg',
] as const;
const BEHAVIORS = ['allow', 'deny', 'ask'] as const;

type Destination = (typeof DESTINATIONS)[number];

export interface PermissionRule {
  toolName: string;
  ruleContent?: string;
}

export type PermissionSuggestion =
  | {
      type: 'addRules' | 'replaceRules' | 'removeRules';
      rules: readonly PermissionRule[];
      behavior: 'allow' | 'deny' | 'ask';
      destination: Destination;
    }
  | { type: 'setMode'; mode: string; destination: Destination }
  | {
      type: 'addDirectories' | 'removeDirectories';
      directories: readonly string[];
      destination: Destination;
    };

export type OptionScope = 'session' | 'local' | 'project' | 'user';

export interface PermissionOption {
  /** What `answer.suggestion` names. */
  index: number;
  kind: 'rule' | 'mode' | 'directory';
  scope: OptionScope;
  /** `Bash(npm test)` or `Bash` for a whole tool; a mode id; paths, as this computer names them. */
  subjects: readonly string[];
  /** The settings file it is written to; null for this session only, or with a `keeper`. */
  file: string | null;
  /** The agent that keeps it itself, for all its conversations in the account. */
  keeper?: string;
}

/** Where an option that Claude Code would write to `file` is kept with the agent it is offered by. */
export function keptIn(
  file: string | null,
  said: SaidProvider,
): Pick<PermissionOption, 'file' | 'keeper'> {
  return file !== null && keepsRules(said) ? { file: null, keeper: providerName(said) } : { file };
}

function oneOf<T extends string>(value: unknown, allowed: readonly T[]): T | null {
  return allowed.find((item) => item === value) ?? null;
}

function sized(value: unknown, limit: number): string | null {
  return typeof value === 'string' && value.length > 0 && value.length <= limit ? value : null;
}

function parseRule(raw: unknown): PermissionRule | null {
  if (!isRecord(raw)) return null;
  const toolName = sized(raw.toolName, MAX_TOOL_CHARS);
  if (toolName === null) return null;
  if (raw.ruleContent === undefined) return { toolName };
  if (typeof raw.ruleContent !== 'string' || raw.ruleContent.length > MAX_RULE_CHARS) return null;
  return { toolName, ruleContent: raw.ruleContent };
}

/** Every item checked by `parse`, or null if any one of them fails or the count is off. */
function all<T>(raw: unknown, limit: number, parse: (item: unknown) => T | null): T[] | null {
  if (!Array.isArray(raw) || raw.length === 0 || raw.length > limit) return null;
  const parsed: T[] = [];
  for (const item of raw) {
    const value = parse(item);
    if (value === null) return null;
    parsed.push(value);
  }
  return parsed;
}

function parseSuggestion(raw: unknown): PermissionSuggestion | null {
  if (!isRecord(raw)) return null;
  const type = oneOf(raw.type, TYPES);
  const destination = oneOf(raw.destination, DESTINATIONS);
  if (type === null || destination === null) return null;
  switch (type) {
    case 'addRules':
    case 'replaceRules':
    case 'removeRules': {
      const behavior = oneOf(raw.behavior, BEHAVIORS);
      const rules = all(raw.rules, MAX_RULES, parseRule);
      return behavior === null || rules === null ? null : { type, rules, behavior, destination };
    }
    case 'setMode': {
      const mode = sized(raw.mode, MAX_MODE_CHARS);
      return mode === null ? null : { type, mode, destination };
    }
    case 'addDirectories':
    case 'removeDirectories': {
      const directories = all(raw.directories, MAX_DIRECTORIES, (item) =>
        sized(item, MAX_DIRECTORY_CHARS),
      );
      return directories === null ? null : { type, directories, destination };
    }
  }
}

/** `permission.suggestions` from the wire: at most eight, a bad one null in its place. */
export function parseSuggestions(raw: unknown): readonly (PermissionSuggestion | null)[] {
  if (!Array.isArray(raw)) return [];
  let size: number;
  try {
    size = JSON.stringify(raw).length;
  } catch {
    return [];
  }
  if (size > MAX_SUGGESTIONS_JSON) return [];
  return raw.slice(0, MAX_SUGGESTIONS).map(parseSuggestion);
}

const SCOPES: Partial<Record<Destination, { scope: OptionScope; file: string | null }>> = {
  session: { scope: 'session', file: null },
  localSettings: { scope: 'local', file: '.claude/settings.local.json' },
  projectSettings: { scope: 'project', file: '.claude/settings.json' },
  userSettings: { scope: 'user', file: '~/.claude/settings.json' },
};

/** Modes an option may switch to: what the mode menu can show. Never full access. */
const OFFERED_MODES: readonly string[] = ['acceptEdits', 'auto', 'plan', 'default'];

/** A rule as the CLI writes it: `Tool(content)`, or the bare tool for every use of it. */
export function ruleText(rule: PermissionRule): string {
  return rule.ruleContent ? `${rule.toolName}(${rule.ruleContent})` : rule.toolName;
}

function offered(
  suggestion: PermissionSuggestion,
  index: number,
  said: SaidProvider,
): PermissionOption | null {
  const known = SCOPES[suggestion.destination];
  if (!known) return null;
  const place = { scope: known.scope, ...keptIn(known.file, said) };
  switch (suggestion.type) {
    case 'addRules':
      return suggestion.behavior === 'allow'
        ? { index, kind: 'rule', ...place, subjects: suggestion.rules.map(ruleText) }
        : null;
    case 'setMode':
      return place.scope === 'session' && OFFERED_MODES.includes(suggestion.mode)
        ? { index, kind: 'mode', ...place, subjects: [suggestion.mode] }
        : null;
    case 'addDirectories':
      return {
        index,
        kind: 'directory',
        ...place,
        subjects: suggestion.directories.map(folderName),
      };
    default:
      return null;
  }
}

/** The options to offer, in the CLI's order; each names its suggestion by index. */
export function offeredOptions(
  suggestions: readonly (PermissionSuggestion | null)[],
  said?: SaidProvider,
): readonly PermissionOption[] {
  return suggestions.flatMap((suggestion, index) => {
    const option = suggestion === null ? null : offered(suggestion, index, said);
    return option === null ? [] : [option];
  });
}
