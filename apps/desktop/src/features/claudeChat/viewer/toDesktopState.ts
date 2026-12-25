// What only the desktop shows of a conversation (`chat.desktop`), as the fields of `ChatState`
// the app's own reducer keeps for it. The frame comes from the daemon whole each time; anything
// in it of the wrong shape reads as what the reducer starts with.
import type { DesktopTask } from '@/gen/proto';
import { accountDialogOf } from '../accountSwitch/accountDialog';
import {
  type ChatContext,
  type ChatState,
  DOCUMENTED_STYLES,
  NO_MODES,
  type SessionEngine,
  type SessionModes,
  type ToolChild,
  type UltracodeReply,
} from '../chatModel';
import { readLimit } from '../limit/limitModel';
import type { McpServerState, McpSource, McpStatus } from '../mcp/mcpProtocol';
import { EMPTY_ORG_STATUS, type OrgStatus } from '../org/orgStatus';
import { type CardLine, readCardLines } from '../permission/cardLines';
import type { ChatUsage, PlanItem, SlashCommand } from '../protocol';
import type { BackgroundTask, TaskKind, TaskState } from '../tasks/taskModel';
import { isRecord } from '../wireValues';
import { bool, count, list, millis, num, type Raw, readTiers, str, strings } from './decode';

export type DesktopFields = Pick<
  ChatState,
  | 'usage'
  | 'context'
  | 'mcpServers'
  | 'plan'
  | 'commands'
  | 'suggestion'
  | 'sessionCwd'
  | 'modes'
  | 'isUltracode'
  | 'isSwitchingUltracode'
  | 'ultracodeUnanswered'
  | 'ultracodeReply'
  | 'companyAnnouncements'
  | 'org'
  | 'attention'
  | 'accountDialog'
  | 'baseRef'
  | 'streamChars'
  | 'compactingSince'
  | 'usageLimit'
  | 'engine'
  | 'lacksTools'
>;

function oneOf<T extends string>(value: unknown, allowed: readonly T[]): T | null {
  return allowed.find((entry) => entry === value) ?? null;
}

const raw = (value: unknown): Raw => (isRecord(value) ? value : {});

function usageOf(value: unknown): ChatUsage | null {
  if (!isRecord(value)) return null;
  return {
    contextTokens: num(value.contextTokens) ?? null,
    contextWindow: num(value.contextWindow) ?? null,
    contextPercent: num(value.contextPercent) ?? null,
    rateLimits:
      list(value.rateLimits, (limit) =>
        isRecord(limit) && typeof limit.kind === 'string'
          ? {
              kind: limit.kind,
              percentUsed: num(limit.percentUsed) ?? 0,
              resetsAt: str(limit.resetsAt) ?? null,
            }
          : null,
      ) ?? [],
    costUsd: num(value.costUsd) ?? null,
  };
}

function contextOf(value: unknown): ChatContext | null {
  if (!isRecord(value)) return null;
  return {
    total: num(value.total) ?? 0,
    max: num(value.max) ?? 0,
    percent: num(value.percent) ?? 0,
    categories:
      list(value.categories, (category) =>
        isRecord(category)
          ? {
              name: str(category.name) ?? '',
              tokens: num(category.tokens) ?? 0,
              kind: str(category.kind) ?? '',
            }
          : null,
      ) ?? [],
  };
}

const MCP_STATUS: Record<string, McpStatus> = {
  failed: 'failed',
  needsAuth: 'needs_auth',
  blocked: 'blocked',
  unapproved: 'unapproved',
  pending: 'pending',
  connected: 'connected',
  disabled: 'disabled',
};
const MCP_SOURCES: readonly McpSource[] = [
  'cm',
  'host',
  'user',
  'local',
  'project',
  'session',
  'plugin',
  'claudeai',
];

function mcpOf(value: unknown): McpServerState[] | null {
  return list(value, (server) => {
    if (!isRecord(server) || typeof server.name !== 'string') return null;
    // A status this app has no words for reads as one still on its way.
    const status = MCP_STATUS[String(server.status)] ?? 'pending';
    return {
      name: server.name,
      status,
      source: oneOf(server.source, MCP_SOURCES),
      tools: count(server.tools) ?? null,
      error: str(server.error) ?? '',
    };
  });
}

const PLAN_STATUS: Record<string, PlanItem['status']> = {
  pending: 'pending',
  inProgress: 'in_progress',
  completed: 'completed',
};

function planOf(value: unknown): PlanItem[] {
  return (
    list(value, (item) =>
      isRecord(item) && typeof item.content === 'string'
        ? { content: item.content, status: PLAN_STATUS[String(item.status)] ?? 'pending' }
        : null,
    ) ?? []
  );
}

function commandsOf(value: unknown): SlashCommand[] {
  return (
    list(value, (command) =>
      isRecord(command) && typeof command.name === 'string'
        ? {
            name: command.name,
            description: str(command.description) ?? '',
            ...(command.isSkill === true ? { isSkill: true as const } : {}),
          }
        : null,
    ) ?? []
  );
}

function modesOf(value: unknown): SessionModes {
  if (!isRecord(value)) return NO_MODES;
  const styles = strings(value.outputStyles);
  return {
    isFast: bool(value.isFast) ?? null,
    isSwitchingFast: value.isSwitchingFast === true,
    outputStyle: str(value.outputStyle) ?? null,
    outputStyles: styles.length > 0 ? styles : DOCUMENTED_STYLES,
    isStyleListComplete: value.isStyleListComplete === true && styles.length > 0,
    isStyleLocked: value.isStyleLocked === true,
    isSwitchingStyle: value.isSwitchingStyle === true,
    tiers: readTiers(value.tiers),
    tier: str(value.tier) ?? null,
    isSwitchingTier: value.isSwitchingTier === true,
  };
}

function replyOf(value: unknown): UltracodeReply | null {
  if (!isRecord(value)) return null;
  return {
    serial: count(value.serial) ?? 0,
    isOn: bool(value.isOn) ?? null,
    text: str(value.text) ?? '',
    isAwaited: value.isAwaited === true,
  };
}

function orgOf(value: unknown): OrgStatus {
  if (!isRecord(value)) return EMPTY_ORG_STATUS;
  return {
    pluginVersion: str(value.pluginVersion) ?? null,
    tier: oneOf(value.tier, ['prepend', 'user', 'append', 'builtin'] as const),
    isManaged: bool(value.isManaged) ?? null,
    marketplace: oneOf(value.marketplace, [
      'installed',
      'current',
      'repaired',
      'unavailable',
    ] as const),
    usesPluginDir: value.usesPluginDir !== false,
    hasSkippedPrompt: value.hasSkippedPrompt === true,
  };
}

const ENGINES = ['cli', 'desktop'] as const;

function engineOf(value: unknown): SessionEngine | null {
  if (!isRecord(value)) return null;
  const inUse = oneOf(value.engine, ENGINES);
  if (!inUse) return null;
  return {
    choice: oneOf(value.choice, ENGINES),
    inUse,
    isSwitching: value.isSwitching === true,
  };
}

/** Today's tab knows four reasons; the CLI's other dialogs read as a question to answer there. */
const ATTENTION = ['question', 'plan', 'permission', 'elicitation'] as const;

/** The desktop's fields of `ChatState` from a `chat.desktop` frame; null before one came. */
export function toDesktopFields(desktop: unknown): DesktopFields {
  const frame = raw(desktop);
  const ultracode = raw(frame.ultracode);
  const announcements = raw(frame.announcements);
  const texts = strings(announcements.texts);
  const attention = isRecord(frame.attention) ? frame.attention : null;
  return {
    usage: usageOf(frame.usage),
    context: contextOf(frame.context),
    mcpServers: mcpOf(frame.mcpServers),
    plan: planOf(frame.plan),
    commands: commandsOf(frame.commands),
    suggestion: str(frame.suggestion) ?? null,
    sessionCwd: str(frame.sessionCwd) ?? null,
    modes: modesOf(frame.modes),
    isUltracode: ultracode.isOn === true,
    isSwitchingUltracode: ultracode.isSwitching === true,
    ultracodeUnanswered: count(ultracode.unanswered) ?? 0,
    ultracodeReply: replyOf(ultracode.reply),
    companyAnnouncements:
      texts.length > 0
        ? { texts, isFromOrganization: announcements.isFromOrganization === true }
        : null,
    org: orgOf(frame.org),
    attention: attention && {
      reason: oneOf(attention.reason, ATTENTION) ?? 'question',
      message: str(attention.message) ?? '',
      ...(attention.isExpired === true ? { isExpired: true as const } : {}),
    },
    accountDialog: accountDialogOf(frame.accountDialog),
    baseRef: oneOf(frame.baseRef, ['fresh', 'head'] as const),
    streamChars: count(frame.streamChars) ?? 0,
    compactingSince: millis(frame.compactingSince),
    usageLimit: readLimit(frame.usageLimit),
    engine: engineOf(frame.engine),
    lacksTools: frame.lacksTools === true,
  };
}

const TASK_KINDS: readonly TaskKind[] = ['agent', 'shell', 'monitor', 'workflow', 'other'];
const TASK_STATES: readonly TaskState[] = ['running', 'done', 'failed', 'stopped'];
const STEP_STATES: readonly ToolChild['state'][] = ['running', 'done', 'error', 'stopped'];

/** The desktop's tasks, well formed, oldest first. */
export function desktopTasks(desktop: unknown): DesktopTask[] {
  return (list(raw(desktop).tasks, (task) =>
    isRecord(task) && typeof task.id === 'string' ? (task as unknown as DesktopTask) : null,
  ) ?? []) as DesktopTask[];
}

function stepOf(value: unknown): ToolChild | null {
  if (!isRecord(value) || typeof value.id !== 'string') return null;
  const startedAt = millis(value.startedAt);
  const endedAt = millis(value.endedAt);
  return {
    id: value.id,
    tool: str(value.tool) ?? '',
    input: value.input,
    state: oneOf(value.state, STEP_STATES) ?? 'stopped',
    output: str(value.output) ?? '',
    ...(startedAt === null ? {} : { startedAt }),
    ...(endedAt === null ? {} : { endedAt }),
    ...(value.isBlocked === true ? { blocked: 'worktree' as const } : {}),
    ...(value.isRefused === true ? { isRefused: true as const } : {}),
  };
}

/** A task of the panel; `isCleared` is this window's, as the person cleared it here. */
export function toTask(task: DesktopTask, cleared: readonly string[]): BackgroundTask {
  const value = task as unknown as Raw;
  return {
    id: task.id,
    kind: oneOf(value.kind, TASK_KINDS) ?? 'other',
    title: str(value.title) ?? '',
    detail: str(value.detail) ?? '',
    command: str(value.command) ?? '',
    state: oneOf(value.state, TASK_STATES) ?? 'stopped',
    isBackground: value.isBackground === true,
    startedAt: millis(value.startedAt),
    endedAt: millis(value.endedAt),
    cliId: str(value.cliId) ?? null,
    steps: list(value.steps, stepOf) ?? [],
    summary: str(value.summary) ?? '',
    result: str(value.result) ?? '',
    isHandedBack: value.isHandedBack === true,
    isCleared: cleared.includes(task.id),
    model: str(value.model) ?? null,
    effort: str(value.effort) ?? null,
    branch: str(value.branch) ?? null,
    ...(str(value.parent) ? { parent: str(value.parent) } : {}),
    // Another window, or a phone, may have asked: the row waits for the CLI's answer too.
    ...(value.isStopping === true ? { isStopping: true as const } : {}),
  };
}

/** What a waiting card was given, from the frame's `cards`, by the card's id. */
export interface CardInput {
  input?: unknown;
  canRemember: boolean;
  /** What the daemon itself says on it, by codes. */
  words?: readonly CardLine[];
}

const NO_CARDS: ReadonlyMap<string, CardInput> = new Map();
/** After a card's id, in an entry of its own: what the daemon says on it. */
const WORDS = '/words';

/** Each card with the words of the entry that is only about them. */
function withWords(cards: readonly (readonly [string, CardInput])[]): Map<string, CardInput> {
  const all = new Map(cards);
  for (const [id, { input }] of cards) {
    const card = id.endsWith(WORDS) ? id.slice(0, -WORDS.length) : null;
    const words = card === null ? null : readCardLines(input);
    if (card !== null && words) all.set(card, { canRemember: false, ...all.get(card), words });
  }
  return all;
}

/** The frame's `cards`: what each waiting permission card's tool was given. */
export function cardInputsOf(desktop: unknown): ReadonlyMap<string, CardInput> {
  const cards = list(raw(desktop).cards, (entry) =>
    isRecord(entry) && typeof entry.card === 'string'
      ? ([
          entry.card,
          {
            ...(entry.input === undefined ? {} : { input: entry.input }),
            canRemember: entry.canRemember === true,
          },
        ] as const)
      : null,
  );
  return cards && cards.length > 0 ? withWords(cards) : NO_CARDS;
}

/** `ChatDesktop.cli`: the version of Claude Code the conversation runs, which going back needs. */
export function cliOf(desktop: unknown): string | null {
  return str(raw(desktop).cli) ?? null;
}

/** `/clear` ran, and the conversation that goes on has no session id yet. */
export function isClearingOf(desktop: unknown): boolean {
  return raw(desktop).isClearing === true;
}

export type OutcomeResult = 'done' | 'unconfirmed' | 'failed';

/** What became of the desktop command sent under `key`, once the CLI said; null until then. */
export function outcomeOf(
  desktop: unknown,
  key: string,
): { result: OutcomeResult; reason: string | null } | null {
  const outcomes = list(raw(desktop).outcomes, (entry) => (isRecord(entry) ? entry : null)) ?? [];
  const found = outcomes.find((entry) => entry.key === key);
  const result = found && oneOf(found.result, ['done', 'unconfirmed', 'failed'] as const);
  return result ? { result, reason: str(found.reason) ?? null } : null;
}
