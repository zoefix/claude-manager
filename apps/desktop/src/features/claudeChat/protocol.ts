// The wire between this app and the bridge in Linux (guest/claude-gui/bridge.py): JSON lines
// over one SSH channel. Linux is untrusted, so every line is checked and bounded here and
// anything else is dropped. Nothing received ever runs: it is only drawn, as text.

import {
  type HistoryMessage,
  parseHistoryMessage,
  parseSessionId,
} from './history/historyProtocol';
import { type McpEvent, parseMcpEvent } from './mcp/mcpProtocol';
import type { FileEntry } from './mention/fileList';
import { isEffortWord } from './modelCatalog';
import { parseCompanyAnnouncements } from './org/companyAnnouncements';
import type { AttentionReason, MarketplaceState, PluginTier, Settled } from './org/orgStatus';
import { type PermissionSuggestion, parseSuggestions } from './permission/suggestions';
import type { InFlightTask, LaunchedTask } from './tasks/taskModel';
import { parseToolDetail, type ToolDetail } from './toolDetail';
import type { TurnNumbers } from './turnSummary';
import { isRecord, MAX_NAME_CHARS, name, number, text } from './wireValues';
import type { WorktreeBase } from './worktree/worktreeModel';
import {
  parseBaseRef,
  parseBranch,
  parseGuestPath,
  parseWorktreeMessage,
  parseWorktreeRef,
  type WorktreeMessage,
} from './worktree/worktreeProtocol';

const MAX_ARGS_CHARS = 100;
const MAX_TASK_LINE_CHARS = 2000;
const MAX_TASK_TEXT_CHARS = 64 * 1024;
const MAX_IN_FLIGHT = 200;
const MAX_PLUGIN_VERSION_CHARS = 32;
const MAX_NOTE_CHARS = 300;
const MAX_FILE_ENTRIES = 50;
const MAX_FILE_PATH_CHARS = 1024;
const MAX_STYLES = 60;
const MAX_STYLE_CHARS = 100;
const MAX_STOP_TEXT_CHARS = 300;
const MAX_MODE_TEXT_CHARS = 500;
const MAX_SUGGESTION_CHARS = 500;
const REQUEST_ID = /^[0-9a-z-]{1,40}$/;
const CONTROL = /\p{Cc}/u;

export interface ReadyMessage {
  type: 'ready';
  /** Null when the organization seats the plugin: `claude` then starts without `--plugin-dir`. */
  pluginDir: string | null;
  rendezvous: string;
  cli: string | null;
  /** What became of the plugin's copy in the managed directory; null when the bridge did not say. */
  marketplace: MarketplaceState | null;
  /** The CLI already wrote the conversation `init` named as `claim`: it is taken up, not started. */
  claimed?: boolean;
}

export interface PlanItem {
  content: string;
  status: 'pending' | 'in_progress' | 'completed';
}

export interface RateLimit {
  kind: string;
  percentUsed: number;
  resetsAt: string | null;
}

export interface ChatUsage {
  contextTokens: number | null;
  contextWindow: number | null;
  contextPercent: number | null;
  rateLimits: RateLimit[];
  costUsd: number | null;
}

export interface ContextCategory {
  name: string;
  tokens: number;
  kind: string;
}

export interface SlashCommand {
  name: string;
  description: string;
  /** A skill of the person's or the project's, where the agent tells those from its commands. */
  isSkill?: true;
}

export type ChatEvent =
  | { kind: 'user'; text: string; origin: string; images: number }
  | { kind: 'turn_start'; turn: string; session?: string | null }
  | { kind: 'text'; turn: string; block: string; text: string }
  | { kind: 'thinking'; turn: string; block: string; text: string }
  | { kind: 'step'; model: string; effort: string | null }
  | { kind: 'tokens'; output: number }
  | { kind: 'usage'; usage: ChatUsage }
  | { kind: 'plan'; items: PlanItem[] }
  | { kind: 'commands'; list: SlashCommand[] }
  | { kind: 'models'; options: string[] }
  | { kind: 'tool_start'; id: string; tool: string; input: unknown; agent: string | null }
  | {
      kind: 'tool_end';
      id: string;
      isError: boolean;
      text: string;
      agent: string | null;
      /** The call only started something that goes on in the background. */
      task: LaunchedTask | null;
      /** The worktree a call entered, left, or had its subagent work in. */
      worktree: { path: string; branch: string | null } | null;
      /** What a main-loop call that ended well gave back, typed; absent for every other call. */
      detail?: ToolDetail;
    }
  | {
      kind: 'agent_start';
      tool: string | null;
      agent: string;
      description: string;
      type: string;
      isBackground: boolean;
      /** The agent whose loop spawned it; null or absent from the main loop and older plugins. */
      parent?: string | null;
    }
  | { kind: 'agent_end'; agent: string; reason: string; answer: string }
  /** What a subagent's latest request ran on; sent again only when that changes. */
  | { kind: 'agent_step'; agent: string; model: string; effort: string | null }
  | {
      kind: 'task_end';
      task: string | null;
      tool: string | null;
      status: string;
      summary: string;
      result: string;
    }
  /** `isUnreadable`: nothing is left to read, and the empty text says nothing of the task. */
  | { kind: 'task_output'; task: string; text: string; isUnreadable?: true }
  /** A person's prompt is now in the session file, under this id. */
  | { kind: 'user_ref'; ref: string; text: string }
  | { kind: 'tasks_inflight'; tasks: InFlightTask[] }
  | { kind: 'command_output'; name: string; args: string; text: string }
  | { kind: 'ultracode'; isOn: boolean; text: string }
  | {
      kind: 'context';
      model: string;
      total: number;
      max: number;
      percent: number;
      categories: ContextCategory[];
    }
  /** A main turn ended; the numbers come only when the CLI gave them. */
  | ({ kind: 'turn_end'; turn: string; reason: string; detail: string } & TurnNumbers)
  /** What became of a `fill_prompt`; `refusal` is null when it filled the box. */
  | { kind: 'prompt_filled'; requestId: string; isFilled: boolean; refusal: FillRefusal | null }
  | { kind: 'task_stop'; requestId: string; task: string; ok: boolean; text: string }
  /**
   * `/fast` ran: `requestId` null when the person typed it, and then `isOn` null when its
   * arguments did not say. `setting`: the merged `fastMode` afterwards; null when unreadable.
   */
  | {
      kind: 'fast';
      requestId: string | null;
      isOn: boolean | null;
      text: string;
      setting: boolean | null;
    }
  /** `/output-style` ran for the view: `current` is the style in force, null for the default. */
  | { kind: 'output_style'; requestId: string; name: string; current: string | null; text: string }
  /**
   * The session's model: the answer to the view's `/model` (`requestId`), or a switch made
   * anywhere else (null). `model` is null when it could not be read; `text` is the CLI's words.
   */
  | {
      kind: 'model';
      requestId: string | null;
      model: string | null;
      text: string;
      /** The switch let the prompt cache go: the next request reads the whole conversation. */
      isCacheWarm?: true;
    }
  /**
   * The CLI set the session's effort: the answer to the view's `/effort` (`requestId`), or one
   * typed in the terminal (null). `level` is the CLI's own word, null when it set none; `auto`
   * leaves it to the model. `text` is the CLI's words.
   */
  | { kind: 'effort'; requestId: string | null; level: string | null; text: string }
  | {
      kind: 'modes';
      fast: boolean | null;
      outputStyle: string | null;
      outputStyles: string[];
      isStyleListComplete: boolean;
      isStyleLocked: boolean;
    }
  /** The person allowed request `id` here, and the hooks beneath the plugin decided otherwise. */
  | { kind: 'permission_settled'; id: string; outcome: Settled['outcome']; reason: string }
  /** Claude Code waits in the terminal for something this view was not given. */
  | {
      kind: 'attention';
      reason: AttentionReason;
      message: string;
      /** The plugin's own hook for the prompt never ran: another plugin sent it past. */
      skipped: boolean;
    }
  | { kind: 'notice'; code: string; detail: string }
  /** The main session's directory, whenever it is not the one last reported. */
  | { kind: 'cwd'; cwd: string }
  /** What the settings' `companyAnnouncements` hold now: at the start, and on each change. */
  | { kind: 'company_announcements'; texts: string[]; isFromOrganization: boolean }
  /** A subagent works in a directory of its own. */
  | { kind: 'agent_worktree'; agent: string; path: string; branch: string | null }
  | { kind: 'gap'; lost: number }
  /** Claude Code's guess at the next prompt, which the terminal's empty box now shows dim. */
  | { kind: 'suggestion'; text: string }
  /** How the session's MCP servers stand, and what the CLI said to a reconnect. */
  | McpEvent;

/** What a card asks; `session` is a sub-session Claude wants to start (subSession/). */
export type RequestKind = 'permission' | 'question' | 'plan' | 'session';

/**
 * Why the bridge withdrew a request: a stop (`aborted`), nobody answered while the plugin's hook
 * could wait (`expired`), or a hand-over to the CLI's own dialog (`terminal`, also any reason this
 * version does not know).
 */
export type CancelReason = 'aborted' | 'expired' | 'terminal';

/** What Claude asks of the app itself about its sub-sessions, answered without a card. */
export type AppRequestKind = 'sessions' | 'session_message';

/** Why the plugin did not fill the terminal's box: a dialog, no box, text already in it, or else. */
export type FillRefusal = 'dialog' | 'no_composer' | 'draft' | 'unknown';

/** What the app answers an open request; `terminal` hands it to the CLI's own dialog. */
export type AnswerDecision = 'allow' | 'allow_session' | 'deny' | 'terminal';

/** The most of a card's answer, in the person's words, that the bridge carries back. */
export const MAX_ANSWER_LABEL_CHARS = 2000;

export type BridgeMessage =
  | ReadyMessage
  | HistoryMessage
  | WorktreeMessage
  | { type: 'failed'; reason: string }
  | {
      type: 'hello';
      protocol: number;
      cli: string;
      model: string | null;
      effort: string | null;
      session: string | null;
      /** The plugin's own version. */
      plugin: string | null;
      /** Where the plugin sits among Claude Code's plugins; null when it cannot tell. */
      tier: PluginTier | null;
      /** Whether an organization's managed settings govern the session; null when it cannot tell. */
      managed: boolean | null;
      /** Where the session's settings start a new worktree from; null when they do not say. */
      baseRef: WorktreeBase | null;
    }
  | {
      type: 'permission';
      id: string;
      kind: RequestKind;
      tool: string;
      input: unknown;
      canRemember: boolean;
      /** The CLI's `permission_suggestions`, a bad one null where it stood. */
      suggestions?: readonly (PermissionSuggestion | null)[];
    }
  /** Withdrawn: by a stop, because nobody answered while the hook could wait, or to the terminal. */
  | { type: 'permission_cancel'; id: string; reason: CancelReason }
  /** An answer came for a request that expired: the bridge did not take it, nobody got it. */
  | { type: 'answer_refused'; id: string }
  /**
   * The bridge took an answer to request `id`, card or app request alike; `label` is how the
   * card's answer read, when the app gave one. A replay of the bridge's log keeps it answered.
   */
  | { type: 'answered'; id: string; decision: AnswerDecision; label: string | null }
  /** Answered like a card, with `answer`, but by the app: the person sees nothing of it. */
  | { type: 'app_request'; id: string; kind: AppRequestKind; input: unknown }
  | { type: 'image_saved'; id: string; path: string }
  | { type: 'image_failed'; id: string; reason: string }
  /** The session folder's files that match a `list_files`, best first. */
  | { type: 'files'; requestId: string; entries: FileEntry[]; isPartial: boolean }
  | { type: 'files_failed'; requestId: string }
  /** The shared notes folder of a group of sessions, made if it was not there (`notes_folder`). */
  | { type: 'notes_folder'; requestId: string; path: string }
  | { type: 'notes_failed'; requestId: string }
  | { type: 'event'; event: ChatEvent };

export type BridgeCommand =
  | { type: 'view'; view: 'chat' | 'terminal' }
  | { type: 'abort' }
  | {
      type: 'answer';
      id: string;
      decision: AnswerDecision;
      /** A question's answers by its text; what the app says of a sub-session's request. */
      answers?: Record<string, unknown>;
      /** Why the person said no, for the model to read. */
      message?: string;
      /** With `allow`: the index of the CLI's suggestion to apply as well. */
      suggestion?: number;
      /** How the answer reads on its card; `answered` carries it back. */
      label?: string;
    }
  /** Runs the CLI's own `/effort`, which sets the session's effort from the next message on. */
  | { type: 'switch_effort'; requestId: string; level: string }
  /** Runs the CLI's own `/model`, which moves the whole session and is kept for new ones. */
  | { type: 'switch_model'; requestId: string; model: string }
  | { type: 'set_ultracode'; isOn: boolean }
  | { type: 'usage' }
  | { type: 'context' }
  | { type: 'list_commands' }
  | { type: 'list_models' }
  | { type: 'list_sessions'; requestId: string }
  | { type: 'read_session'; requestId: string; id: string }
  | { type: 'read_title'; requestId: string; id: string }
  | { type: 'read_image'; requestId: string; id: string; ref: string; index: number }
  | { type: 'read_task_output'; task: string }
  | {
      type: 'copy_session';
      requestId: string;
      id: string;
      /** The prompt to go back to; null with `all`, which copies the whole conversation. */
      at: string | null;
      mode: 'before' | 'all';
    }
  | { type: 'image'; id: string; ext: string; data: string }
  | { type: 'repo_info'; requestId: string }
  /** `detail` counts each worktree's changes and commits, which takes git a while. */
  | { type: 'list_worktrees'; requestId: string; detail: boolean }
  /** `detail` counts the worktree's changes and commits as well, which takes git a while. */
  | { type: 'worktree_status'; requestId: string; path: string; detail: boolean }
  | {
      type: 'worktree_remove';
      requestId: string;
      path: string;
      force: boolean;
      /** Wait for the tab's `claude` to be gone first. */
      wait: boolean;
    }
  | { type: 'worktree_ignore'; requestId: string }
  /** Takes off the lock the tab's own `claude` left on its worktree, once it is gone; no other. */
  | { type: 'worktree_release'; requestId: string; path: string; wait: boolean }
  /** The bridge lists the folder itself; `root` absent means the folder it runs in. */
  | { type: 'list_files'; requestId: string; query: string; root?: string; limit: number }
  /** The notes folder of the group whose root conversation's session is `group`. */
  | { type: 'notes_folder'; requestId: string; group: string }
  /** A session of the group: its folder stays while any of them does. */
  | { type: 'notes_member'; group: string; session: string }
  /** Writes the terminal's box, as the person would type it. */
  | { type: 'fill_prompt'; requestId: string; text: string; mode: 'replace' | 'append' }
  | { type: 'stop_task'; requestId: string; task: string }
  | { type: 'set_fast'; requestId: string; isOn: boolean }
  | { type: 'set_output_style'; requestId: string; name: string }
  | { type: 'read_modes' }
  /** The bridge adds what the configuration names; the plugin answers with `mcp`. */
  | { type: 'read_mcp' }
  /** Runs the CLI's own `/mcp reconnect` for a server the session knows, or `all`. */
  | { type: 'reconnect_mcp'; requestId: string; server: string };

function parseUsage(raw: Record<string, unknown>): ChatUsage {
  const context = isRecord(raw.context) ? raw.context : {};
  const limits = Array.isArray(raw.rateLimits) ? raw.rateLimits.slice(0, 8) : [];
  return {
    contextTokens: number(context.tokens),
    contextWindow: number(context.window),
    contextPercent: number(context.percent),
    rateLimits: limits.flatMap((limit): RateLimit[] => {
      if (!isRecord(limit)) return [];
      const kind = name(limit.kind);
      const percentUsed = number(limit.percentUsed);
      if (kind === null || percentUsed === null) return [];
      return [{ kind, percentUsed, resetsAt: name(limit.resetsAt) }];
    }),
    costUsd: isRecord(raw.cost) ? number(raw.cost.usd) : null,
  };
}

function parseLaunch(raw: unknown): LaunchedTask | null {
  if (!isRecord(raw)) return null;
  const id = name(raw.id);
  return id === null ? null : { id, name: text(raw.name, MAX_NAME_CHARS) ?? '' };
}

function parseInFlight(raw: unknown): InFlightTask[] {
  if (!Array.isArray(raw)) return [];
  return raw.slice(0, MAX_IN_FLIGHT).flatMap((item): InFlightTask[] => {
    if (!isRecord(item)) return [];
    const id = name(item.id);
    return id === null
      ? []
      : [
          {
            id,
            type: name(item.type) ?? '',
            description: text(item.description, MAX_TASK_LINE_CHARS) ?? '',
            command: text(item.command, MAX_TASK_LINE_CHARS) ?? '',
            detail: name(item.detail) ?? '',
          },
        ];
  });
}

const PLAN_STATUSES: readonly string[] = ['pending', 'in_progress', 'completed'];

function parsePlan(raw: unknown): PlanItem[] {
  if (!Array.isArray(raw)) return [];
  return raw.slice(0, 100).flatMap((item): PlanItem[] => {
    if (!isRecord(item)) return [];
    const content = text(item.content, 500);
    if (!content || !PLAN_STATUSES.includes(String(item.status))) return [];
    return [{ content, status: item.status as PlanItem['status'] }];
  });
}

function parseCommands(raw: unknown): SlashCommand[] {
  if (!Array.isArray(raw)) return [];
  return raw.slice(0, 200).flatMap((item): SlashCommand[] => {
    if (!isRecord(item)) return [];
    const commandName = name(item.name);
    return commandName === null
      ? []
      : [{ name: commandName, description: text(item.description, 200) ?? '' }];
  });
}

const PLUGIN_TIERS: readonly PluginTier[] = ['prepend', 'user', 'append', 'builtin'];
const MARKETPLACE_STATES: readonly MarketplaceState[] = [
  'installed',
  'current',
  'repaired',
  'unavailable',
];
const ATTENTION_REASONS: readonly AttentionReason[] = [
  'question',
  'plan',
  'permission',
  'elicitation',
];
const SETTLED_OUTCOMES: readonly Settled['outcome'][] = ['denied', 'ask'];
const CARD_KINDS: readonly RequestKind[] = ['question', 'plan', 'session'];
const DECISIONS: readonly AnswerDecision[] = ['allow', 'allow_session', 'deny', 'terminal'];
const APP_REQUEST_KINDS: readonly AppRequestKind[] = ['sessions', 'session_message'];

function oneOf<T extends string>(value: unknown, allowed: readonly T[]): T | null {
  return allowed.find((item) => item === value) ?? null;
}

function cancelReason(value: unknown): CancelReason {
  return value === 'aborted' || value === 'expired' ? value : 'terminal';
}

function pluginVersion(value: unknown): string | null {
  const version = name(value);
  return version !== null && version.length <= MAX_PLUGIN_VERSION_CHARS ? version : null;
}

function requestId(value: unknown): string | null {
  return typeof value === 'string' && REQUEST_ID.test(value) ? value : null;
}

function count(value: unknown): number | null {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : null;
}

/** A style's name: 1–100 characters, none of them a control character. */
function styleName(value: unknown): string | null {
  return typeof value === 'string' &&
    value !== '' &&
    value.length <= MAX_STYLE_CHARS &&
    !CONTROL.test(value)
    ? value
    : null;
}

/** JSON null, or absent, reads as null; anything else must be a name. */
function nullableStyle(value: unknown): string | null | undefined {
  return value === null || value === undefined ? null : (styleName(value) ?? undefined);
}

function nullableBoolean(value: unknown): boolean | null | undefined {
  if (value === null || value === undefined) return null;
  return typeof value === 'boolean' ? value : undefined;
}

/** What the plugin adds to a turn's end. A number out of bounds is left out, never the end. */
function parseTurnNumbers(raw: Record<string, unknown>): TurnNumbers {
  const durationMs = count(raw.durationMs);
  const usage = isRecord(raw.usage) ? raw.usage : null;
  const tokens = usage && {
    input: count(usage.input),
    output: count(usage.output),
    cacheRead: count(usage.cacheRead),
    cacheWrite: count(usage.cacheWrite),
  };
  const costUsd = number(raw.costUsd);
  return {
    ...(durationMs === null ? {} : { durationMs }),
    ...(tokens &&
    tokens.input !== null &&
    tokens.output !== null &&
    tokens.cacheRead !== null &&
    tokens.cacheWrite !== null
      ? {
          usage: {
            input: tokens.input,
            output: tokens.output,
            cacheRead: tokens.cacheRead,
            cacheWrite: tokens.cacheWrite,
          },
        }
      : {}),
    ...(costUsd !== null && costUsd >= 0 ? { costUsd } : {}),
  };
}

const FILL_REFUSALS: readonly FillRefusal[] = ['dialog', 'no_composer', 'draft', 'unknown'];

/** The answers to the view's own requests, and what the plugin says of the session's modes. */
function parseModeEvent(raw: Record<string, unknown>): ChatEvent | null {
  switch (raw.kind) {
    case 'prompt_filled': {
      const id = requestId(raw.requestId);
      const refusal = raw.refusal === null ? null : oneOf(raw.refusal, FILL_REFUSALS);
      if (id === null || typeof raw.isFilled !== 'boolean') return null;
      if (refusal === null && raw.refusal !== null) return null;
      return { kind: 'prompt_filled', requestId: id, isFilled: raw.isFilled, refusal };
    }
    case 'task_stop': {
      const id = requestId(raw.requestId);
      const task = typeof raw.task === 'string' ? raw.task : '';
      if (id === null || task === '' || task.length > MAX_NAME_CHARS || CONTROL.test(task)) {
        return null;
      }
      return typeof raw.ok === 'boolean'
        ? {
            kind: 'task_stop',
            requestId: id,
            task,
            ok: raw.ok,
            text: text(raw.text, MAX_STOP_TEXT_CHARS) ?? '',
          }
        : null;
    }
    case 'fast': {
      const id = raw.requestId === null ? null : requestId(raw.requestId);
      const isOn = nullableBoolean(raw.isOn);
      const setting = nullableBoolean(raw.setting);
      if ((id === null && raw.requestId !== null) || isOn === undefined || setting === undefined) {
        return null;
      }
      return {
        kind: 'fast',
        requestId: id,
        isOn,
        text: text(raw.text, MAX_MODE_TEXT_CHARS) ?? '',
        setting,
      };
    }
    case 'output_style': {
      const id = requestId(raw.requestId);
      const styleAsked = styleName(raw.name);
      const current = nullableStyle(raw.current);
      return id === null || styleAsked === null || current === undefined
        ? null
        : {
            kind: 'output_style',
            requestId: id,
            name: styleAsked,
            current,
            text: text(raw.text, MAX_MODE_TEXT_CHARS) ?? '',
          };
    }
    case 'effort': {
      const id = raw.requestId === null ? null : requestId(raw.requestId);
      const level = isEffortWord(raw.level) ? raw.level : null;
      if ((id === null && raw.requestId !== null) || (level === null && raw.level !== null)) {
        return null;
      }
      return {
        kind: 'effort',
        requestId: id,
        level,
        text: text(raw.text, MAX_MODE_TEXT_CHARS) ?? '',
      };
    }
    case 'model': {
      const id = raw.requestId === null ? null : requestId(raw.requestId);
      const model = raw.model === null ? null : name(raw.model);
      if ((id === null && raw.requestId !== null) || (model === null && raw.model !== null)) {
        return null;
      }
      return {
        kind: 'model',
        requestId: id,
        model,
        text: text(raw.text, MAX_MODE_TEXT_CHARS) ?? '',
        ...(raw.isCacheWarm === true ? { isCacheWarm: true as const } : {}),
      };
    }
    case 'modes': {
      const fast = nullableBoolean(raw.fast);
      const outputStyle = nullableStyle(raw.outputStyle);
      if (fast === undefined || outputStyle === undefined || !Array.isArray(raw.outputStyles)) {
        return null;
      }
      return {
        kind: 'modes',
        fast,
        outputStyle,
        outputStyles: raw.outputStyles
          .slice(0, MAX_STYLES)
          .flatMap((item) => styleName(item) ?? []),
        isStyleListComplete: raw.isStyleListComplete === true,
        isStyleLocked: raw.isStyleLocked === true,
      };
    }
    default:
      return null;
  }
}

/** A listed path: relative, `/` between segments, no `.` or `..`, and a folder's ends in `/`. */
function fileEntry(raw: unknown): FileEntry | null {
  if (!isRecord(raw) || typeof raw.path !== 'string' || typeof raw.isDir !== 'boolean') return null;
  const { path, isDir } = raw;
  if (path === '' || path.length > MAX_FILE_PATH_CHARS || path.startsWith('/')) return null;
  if (CONTROL.test(path) || path.endsWith('/') !== isDir) return null;
  const segments = (isDir ? path.slice(0, -1) : path).split('/');
  return segments.every((segment) => segment !== '' && segment !== '.' && segment !== '..')
    ? { path, isDir }
    : null;
}

function parseEvent(raw: unknown): ChatEvent | null {
  if (!isRecord(raw)) return null;
  switch (raw.kind) {
    case 'user': {
      const body = text(raw.text);
      return body === null
        ? null
        : {
            kind: 'user',
            text: body,
            origin: name(raw.origin) ?? '',
            images: typeof raw.images === 'number' ? Math.max(0, raw.images) : 0,
          };
    }
    case 'turn_start': {
      const turn = name(raw.turn);
      return turn === null
        ? null
        : { kind: 'turn_start', turn, session: parseSessionId(raw.session) };
    }
    case 'text': {
      const turn = name(raw.turn);
      const block = name(raw.block);
      const body = text(raw.text);
      return turn === null || block === null || body === null
        ? null
        : { kind: 'text', turn, block, text: body };
    }
    case 'thinking': {
      const turn = name(raw.turn);
      const block = name(raw.block);
      const body = text(raw.text);
      return turn === null || block === null || body === null
        ? null
        : { kind: 'thinking', turn, block, text: body };
    }
    case 'step': {
      const model = name(raw.model);
      return model === null ? null : { kind: 'step', model, effort: name(raw.effort) };
    }
    case 'tokens':
      return typeof raw.output === 'number' && Number.isFinite(raw.output) && raw.output >= 0
        ? { kind: 'tokens', output: raw.output }
        : null;
    case 'usage':
      return { kind: 'usage', usage: parseUsage(raw) };
    case 'plan':
      return { kind: 'plan', items: parsePlan(raw.items) };
    case 'commands':
      return { kind: 'commands', list: parseCommands(raw.list) };
    case 'models':
      return {
        kind: 'models',
        options: Array.isArray(raw.options)
          ? raw.options.slice(0, 40).flatMap((option) => name(option) ?? [])
          : [],
      };
    case 'tool_start': {
      const id = name(raw.id);
      const tool = name(raw.tool);
      return id === null || tool === null
        ? null
        : { kind: 'tool_start', id, tool, input: raw.input, agent: name(raw.agent) };
    }
    case 'tool_end': {
      const id = name(raw.id);
      if (id === null) return null;
      const isError = raw.isError === true;
      const agent = name(raw.agent);
      // Only the main loop's own calls that ended well carry details, as the plugin sends them.
      const detail = isError || agent !== null ? null : parseToolDetail(raw.detail);
      return {
        kind: 'tool_end',
        id,
        isError,
        text: text(raw.text) ?? '',
        agent,
        task: parseLaunch(raw.task),
        worktree: parseWorktreeRef(raw.worktree),
        ...(detail ? { detail } : {}),
      };
    }
    case 'agent_start': {
      const agent = name(raw.agent);
      return agent === null
        ? null
        : {
            kind: 'agent_start',
            tool: name(raw.tool),
            agent,
            description: text(raw.description, MAX_NAME_CHARS) ?? '',
            type: name(raw.type) ?? '',
            isBackground: raw.isBackground === true,
            parent: name(raw.parent),
          };
    }
    case 'agent_end': {
      const agent = name(raw.agent);
      return agent === null
        ? null
        : {
            kind: 'agent_end',
            agent,
            reason: name(raw.reason) ?? '',
            answer: text(raw.answer, MAX_TASK_TEXT_CHARS) ?? '',
          };
    }
    case 'agent_step': {
      const agent = name(raw.agent);
      const model = name(raw.model);
      return agent === null || model === null
        ? null
        : { kind: 'agent_step', agent, model, effort: name(raw.effort) };
    }
    case 'task_end': {
      const task = name(raw.task);
      const tool = name(raw.tool);
      const status = name(raw.status);
      return status === null || (task === null && tool === null)
        ? null
        : {
            kind: 'task_end',
            task,
            tool,
            status,
            summary: text(raw.summary, MAX_TASK_LINE_CHARS) ?? '',
            result: text(raw.result, MAX_TASK_TEXT_CHARS) ?? '',
          };
    }
    case 'task_output': {
      const task = name(raw.task);
      return task === null
        ? null
        : {
            kind: 'task_output',
            task,
            text: text(raw.text, MAX_TASK_TEXT_CHARS) ?? '',
            ...(raw.isUnreadable === true ? { isUnreadable: true as const } : {}),
          };
    }
    case 'user_ref': {
      const ref = parseSessionId(raw.ref);
      return ref === null
        ? null
        : { kind: 'user_ref', ref, text: text(raw.text, MAX_TASK_LINE_CHARS) ?? '' };
    }
    case 'tasks_inflight':
      return Array.isArray(raw.tasks)
        ? { kind: 'tasks_inflight', tasks: parseInFlight(raw.tasks) }
        : null;
    case 'context': {
      const total = number(raw.total);
      const max = number(raw.max);
      if (total === null || max === null || !Array.isArray(raw.categories)) return null;
      return {
        kind: 'context',
        model: name(raw.model) ?? '',
        total,
        max,
        percent: number(raw.percent) ?? 0,
        categories: raw.categories.slice(0, 40).flatMap((item): ContextCategory[] => {
          if (!isRecord(item)) return [];
          const category = name(item.name);
          const tokens = number(item.tokens);
          return category === null || tokens === null
            ? []
            : [{ name: category, tokens, kind: name(item.kind) ?? '' }];
        }),
      };
    }
    case 'command_output': {
      const command = name(raw.name);
      return command === null
        ? null
        : {
            kind: 'command_output',
            name: command,
            args: text(raw.args, MAX_ARGS_CHARS) ?? '',
            text: text(raw.text) ?? '',
          };
    }
    case 'ultracode':
      return typeof raw.isOn === 'boolean'
        ? { kind: 'ultracode', isOn: raw.isOn, text: text(raw.text, 500) ?? '' }
        : null;
    case 'turn_end': {
      const turn = name(raw.turn);
      const reason = name(raw.reason);
      return turn === null || reason === null
        ? null
        : {
            kind: 'turn_end',
            turn,
            reason,
            detail: text(raw.detail, 2000) ?? '',
            ...parseTurnNumbers(raw),
          };
    }
    case 'permission_settled': {
      const id = name(raw.id);
      const outcome = oneOf(raw.outcome, SETTLED_OUTCOMES);
      return id === null || outcome === null
        ? null
        : {
            kind: 'permission_settled',
            id,
            outcome,
            reason: text(raw.reason, MAX_NOTE_CHARS) ?? '',
          };
    }
    case 'attention': {
      const reason = oneOf(raw.reason, ATTENTION_REASONS);
      const skipped = raw.skipped === undefined ? false : raw.skipped;
      return reason === null || typeof skipped !== 'boolean'
        ? null
        : {
            kind: 'attention',
            reason,
            message: text(raw.message, MAX_NOTE_CHARS) ?? '',
            skipped,
          };
    }
    case 'notice': {
      const code = name(raw.code);
      return code === null ? null : { kind: 'notice', code, detail: text(raw.detail, 2000) ?? '' };
    }
    case 'cwd': {
      const cwd = parseGuestPath(raw.cwd);
      return cwd === null ? null : { kind: 'cwd', cwd };
    }
    case 'company_announcements': {
      const told = parseCompanyAnnouncements(raw);
      return told === null ? null : { kind: 'company_announcements', ...told };
    }
    case 'agent_worktree': {
      const agent = name(raw.agent);
      const path = parseGuestPath(raw.path);
      return agent === null || path === null
        ? null
        : { kind: 'agent_worktree', agent, path, branch: parseBranch(raw.branch) };
    }
    case 'gap':
      return typeof raw.lost === 'number' ? { kind: 'gap', lost: raw.lost } : null;
    case 'suggestion': {
      // Drawn on one line: whatever separates words there becomes a space.
      const line = text(raw.text, MAX_SUGGESTION_CHARS)
        ?.replace(/[\p{Cc}\s]+/gu, ' ')
        .trim();
      return line ? { kind: 'suggestion', text: line } : null;
    }
    default:
      return parseModeEvent(raw) ?? parseMcpEvent(raw);
  }
}

/** One line from the bridge, or null for anything that is not a message this app knows. */
export function parseBridgeLine(line: string): BridgeMessage | null {
  let raw: unknown;
  try {
    raw = JSON.parse(line);
  } catch {
    return null;
  }
  if (!isRecord(raw)) return null;
  switch (raw.type) {
    case 'ready': {
      const pluginDir = name(raw.pluginDir);
      const rendezvous = name(raw.rendezvous);
      // Only JSON null says the organization seats the plugin: a missing directory is a bad line.
      if ((pluginDir === null && raw.pluginDir !== null) || rendezvous === null) return null;
      return {
        type: 'ready',
        pluginDir,
        rendezvous,
        cli: name(raw.cli),
        marketplace: oneOf(raw.marketplace, MARKETPLACE_STATES),
        ...(raw.claimed === true ? { claimed: true } : {}),
      };
    }
    case 'failed':
      return { type: 'failed', reason: text(raw.reason, 300) ?? '' };
    case 'hello': {
      const cli = name(raw.cli);
      return cli === null || typeof raw.protocol !== 'number'
        ? null
        : {
            type: 'hello',
            protocol: raw.protocol,
            cli,
            model: name(raw.model),
            effort: name(raw.effort),
            session: parseSessionId(raw.session),
            plugin: pluginVersion(raw.plugin),
            tier: oneOf(raw.tier, PLUGIN_TIERS),
            managed: typeof raw.managed === 'boolean' ? raw.managed : null,
            baseRef: parseBaseRef(raw.baseRef),
          };
    }
    case 'permission': {
      const id = name(raw.id);
      const tool = name(raw.tool);
      if (id === null || tool === null) return null;
      const asked = oneOf(raw.kind, APP_REQUEST_KINDS);
      if (asked) return { type: 'app_request', id, kind: asked, input: raw.input };
      const kind = oneOf(raw.kind, CARD_KINDS) ?? 'permission';
      return {
        type: 'permission',
        id,
        kind,
        tool,
        input: raw.input,
        canRemember: raw.canRemember === true,
        suggestions: kind === 'permission' ? parseSuggestions(raw.suggestions) : [],
      };
    }
    case 'image_saved': {
      const id = name(raw.id);
      const path = name(raw.path);
      return id === null || path === null || !/^\/[\w./-]+$/.test(path)
        ? null
        : { type: 'image_saved', id, path };
    }
    case 'image_failed': {
      const id = name(raw.id);
      return id === null ? null : { type: 'image_failed', id, reason: text(raw.reason, 300) ?? '' };
    }
    case 'permission_cancel': {
      const id = name(raw.id);
      return id === null
        ? null
        : { type: 'permission_cancel', id, reason: cancelReason(raw.reason) };
    }
    case 'answer_refused': {
      const id = name(raw.id);
      return id === null ? null : { type: 'answer_refused', id };
    }
    case 'answered': {
      const id = name(raw.id);
      const decision = oneOf(raw.decision, DECISIONS);
      if (id === null || decision === null) return null;
      const label = text(raw.label, MAX_ANSWER_LABEL_CHARS);
      return { type: 'answered', id, decision, label: label === '' ? null : label };
    }
    case 'files': {
      const id = requestId(raw.requestId);
      return id === null || !Array.isArray(raw.entries)
        ? null
        : {
            type: 'files',
            requestId: id,
            entries: raw.entries
              .slice(0, MAX_FILE_ENTRIES)
              .flatMap((entry) => fileEntry(entry) ?? []),
            isPartial: raw.isPartial === true,
          };
    }
    case 'files_failed': {
      const id = requestId(raw.requestId);
      return id === null ? null : { type: 'files_failed', requestId: id };
    }
    case 'notes_folder': {
      const id = requestId(raw.requestId);
      if (id === null) return null;
      const path = name(raw.path);
      const isPlain = path !== null && /^\/[\w./-]+$/.test(path) && !path.split('/').includes('..');
      // A path the app would not name to Claude is no folder: whoever asked hears so at once.
      return path !== null && isPlain
        ? { type: 'notes_folder', requestId: id, path }
        : { type: 'notes_failed', requestId: id };
    }
    case 'notes_failed': {
      const id = requestId(raw.requestId);
      return id === null ? null : { type: 'notes_failed', requestId: id };
    }
    case 'event': {
      const event = parseEvent(raw.event);
      return event === null ? null : { type: 'event', event };
    }
    default:
      return parseHistoryMessage(raw) ?? parseWorktreeMessage(raw);
  }
}

/** Splits bytes into whole lines, dropping any line longer than the limit. */
export class LineSplitter {
  private readonly decoder = new TextDecoder();
  private partial = '';
  private isSkipping = false;

  constructor(private readonly limit = 2 * 1024 * 1024) {}

  push(bytes: Uint8Array): string[] {
    const lines = `${this.partial}${this.decoder.decode(bytes, { stream: true })}`.split('\n');
    this.partial = lines.pop() ?? '';
    const complete: string[] = [];
    for (const line of lines) {
      if (this.isSkipping) this.isSkipping = false;
      else if (line.length <= this.limit) complete.push(line);
    }
    if (this.partial.length > this.limit) {
      this.partial = '';
      this.isSkipping = true;
    }
    return complete;
  }
}
