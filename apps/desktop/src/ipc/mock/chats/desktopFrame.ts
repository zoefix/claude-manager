// The desktop frame (`ChatDesktop`) of a conversation the preview's daemon runs, once its Claude
// Code said hello, and what a chat tab's frame adds: the CLI's version, usage as the account is
// billed, fast mode and output styles as the developer page's switches have them.
import type {
  ChatDesktop,
  ChatRef,
  DesktopMcpServer,
  DesktopModes,
  DesktopOutcome,
  DesktopSlashCommand,
} from '@/gen/proto';
import type { MockChatSwitchState } from '../chatSwitches';
import { accountDialogFromUrl } from '../crossAccount';

/** The styles Claude Code has built in, by the names `/config` gives them. */
export const BUILT_IN_STYLES = ['default', 'Proactive', 'Concise', 'Explanatory', 'Learning'];
/** A style of the person's own, in `~/.claude/output-styles`. */
export const OWN_STYLE = 'Diagrams first';
export const FAST_REFUSAL = 'Fast mode requires usage credits';
export const STYLE_LOCKED = 'Output style is managed by your organization.';

/** Newest outcomes a frame keeps (`limits::DESKTOP_OUTCOMES`). */
const KEPT_OUTCOMES = 8;
const HOUR_MS = 3_600_000;

/** The frame of a conversation whose plugin said hello (its version named). */
export function readyFrame(chat: ChatRef): ChatDesktop {
  return {
    chat,
    org: { usesPluginDir: true, pluginVersion: '0.1.3', tier: 'user', hasSkippedPrompt: false },
    plan: [],
    commands: [],
    modes: {
      isSwitchingFast: false,
      outputStyles: [],
      isStyleListComplete: false,
      isStyleLocked: false,
      isSwitchingStyle: false,
    },
    ultracode: { isOn: false, isSwitching: false, unanswered: 0 },
    streamChars: 0,
    tasks: [],
  };
}

/** What a chat tab's session has set, beyond what the switches say. */
export interface TabSettings {
  isFast: boolean;
  /** Null for the CLI's default. */
  outputStyle: string | null;
  isUltracode: boolean;
  /** With Codex, the speed its next message goes at; null for the standard one. */
  tier: string | null;
  outcomes: DesktopOutcome[];
}

export function freshSettings(): TabSettings {
  return { isFast: false, outputStyle: null, isUltracode: false, tier: null, outcomes: [] };
}

export function outputStylesOf(switches: MockChatSwitchState): string[] {
  return switches.outputStyles === 'partial' ? BUILT_IN_STYLES : [...BUILT_IN_STYLES, OWN_STYLE];
}

export function noteOutcome(settings: TabSettings, outcome: DesktopOutcome): void {
  settings.outcomes = [...settings.outcomes, outcome].slice(-KEPT_OUTCOMES);
}

const COMMANDS: DesktopSlashCommand[] = [
  { name: 'compact', description: 'Clear conversation history but keep a summary in context' },
  { name: 'context', description: 'Visualize current context usage as a colored grid' },
  { name: 'review', description: 'Review a pull request' },
  { name: 'mcp', description: 'Manage MCP servers' },
];

/** What goes as a message does, which the view has words for, then the skills of the folder. */
export const CODEX_COMMANDS: DesktopSlashCommand[] = [
  { name: 'compact', description: '' },
  { name: 'review', description: '' },
  { name: 'changelog', description: 'Writes the entry for what changed', isSkill: true },
  { name: 'release-check', description: 'Goes through all a release needs', isSkill: true },
];

const MCP_SERVERS: DesktopMcpServer[] = [
  { name: 'github', status: 'connected', source: 'user', tools: 38, error: '' },
  { name: 'cm-feedback', status: 'connected', source: 'cm', tools: 1, error: '' },
];

function modesOf(settings: TabSettings, switches: MockChatSwitchState): DesktopModes {
  return {
    isFast: settings.isFast,
    isSwitchingFast: false,
    ...(settings.outputStyle ? { outputStyle: settings.outputStyle } : {}),
    outputStyles: outputStylesOf(switches),
    isStyleListComplete: switches.outputStyles !== 'partial',
    isStyleLocked: switches.outputStyles === 'locked',
    isSwitchingStyle: false,
  };
}

/** A chat tab's whole frame; `isResumed`: it took a saved conversation up. */
export function tabFrame(
  chat: ChatRef,
  cli: string,
  settings: TabSettings,
  switches: MockChatSwitchState,
  isResumed = false,
): ChatDesktop {
  const usage: NonNullable<ChatDesktop['usage']> = switches.isBilledByUsage
    ? { contextTokens: 38_400, contextWindow: 200_000, contextPercent: 19, rateLimits: [] }
    : {
        contextTokens: 38_400,
        contextWindow: 200_000,
        contextPercent: 19,
        rateLimits: [
          { kind: 'five_hour', percentUsed: 23 },
          { kind: 'seven_day', percentUsed: 8 },
        ],
      };
  return {
    ...readyFrame(chat),
    cli,
    usage: switches.isBilledByUsage ? { ...usage, costUsd: 0.42 } : usage,
    commands: COMMANDS,
    mcpServers: MCP_SERVERS,
    modes: modesOf(settings, switches),
    ultracode: { isOn: settings.isUltracode, isSwitching: false, unanswered: 0 },
    ...(settings.outcomes.length > 0 ? { outcomes: settings.outcomes } : {}),
    ...(isResumed ? accountDialogOf() : {}),
  };
}

/** The full hour so many hours ahead. */
export function hoursAhead(count: number): string {
  return new Date((Math.floor(Date.now() / HOUR_MS) + count) * HOUR_MS).toISOString();
}

/** With Codex no command reaches a terminal, and there is no sign-in, style or fast mode. */
export function codexFrame(
  chat: ChatRef,
  cwd: string,
  speeds: Pick<DesktopModes, 'tiers' | 'tier' | 'isSwitchingTier'>,
  { cards, tasks, outcomes }: Required<Pick<ChatDesktop, 'cards' | 'tasks' | 'outcomes'>>,
): ChatDesktop {
  const ready = readyFrame(chat);
  return {
    ...ready,
    org: { usesPluginDir: false, hasSkippedPrompt: false },
    commands: CODEX_COMMANDS,
    modes: { ...ready.modes, ...speeds },
    usage: {
      contextTokens: 24_500,
      contextWindow: 272_000,
      contextPercent: 9,
      rateLimits: [
        { kind: 'five_hour', percentUsed: 64, resetsAt: hoursAhead(3) },
        { kind: 'seven_day', percentUsed: 41, resetsAt: hoursAhead(75) },
      ],
    },
    mcpServers: MCP_SERVERS.slice(0, 1),
    sessionCwd: cwd,
    tasks,
    ...(outcomes.length > 0 ? { outcomes } : {}),
    ...(cards.length > 0 ? { cards } : {}),
  };
}

/** Only a conversation taken up again can be another account's. */
function accountDialogOf(): Pick<ChatDesktop, 'accountDialog'> {
  const accountDialog = accountDialogFromUrl();
  return accountDialog ? { accountDialog } : {};
}
