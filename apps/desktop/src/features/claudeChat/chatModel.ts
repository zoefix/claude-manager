// What the chat view reads of a tab's conversation (`ChatState`), made from what the daemon sends
// (`viewer/toChatState.ts`), and the shapes of its items.
import type { ModelTier, QueuedStage } from '@/gen/proto';
import type { ClaudeEngine, TerminalPrompt } from '@/ipc/types';
import type { AccountDialog } from './accountSwitch/accountDialog';
import type { PendingImage } from './composerFiles';
import type { UsageLimit } from './limit/limitModel';
import type { McpServerState } from './mcp/mcpProtocol';
import type { ModelChoice } from './modelCatalog';
import type { CompanyAnnouncements } from './org/companyAnnouncements';
import { type Attention, EMPTY_ORG_STATUS, type OrgStatus, type Settled } from './org/orgStatus';
import type { CardLine } from './permission/cardLines';
import type { PermissionSuggestion } from './permission/suggestions';
import type { PlanFollowMode } from './plan/planFollowUp';
import { promptTitle } from './promptTitle';
import type { ChatUsage, ContextCategory, PlanItem, RequestKind, SlashCommand } from './protocol';
import type { RewindPoint } from './rewind/rewindActions';
import type { AgentRun, BackgroundTask, TaskKind } from './tasks/taskModel';
import type { ToolDetail } from './toolDetail';
import type { TurnTokens } from './turnSummary';
import type { SessionWorktree, WorktreeBase, WorktreeChange } from './worktree/worktreeModel';

export type PermissionState = 'pending' | 'allowed' | 'denied' | 'moved' | 'cancelled';
export type ToolState = 'running' | 'done' | 'error' | 'stopped';

/**
 * Native permission modes of the CLI, plus the view's own bypass. In `dontAsk`, which only the
 * account's settings or a launch start, what was not allowed beforehand is refused, never asked.
 */
export type ChatMode = 'default' | 'acceptEdits' | 'plan' | 'auto' | 'bypass' | 'dontAsk';

export interface ToolChild {
  id: string;
  tool: string;
  input: unknown;
  state: ToolState;
  output: string;
  /** When the call started, for the time beside its line. */
  startedAt?: number;
  /** When it ended, for the time it took. */
  endedAt?: number;
  /** What it gave back, as the CLI typed it; only the running session's own calls have one. */
  detail?: ToolDetail;
  /** The CLI's worktree isolation refused it: something to explain, not a failure. */
  blocked?: 'worktree';
  /** The person, or a rule in their stead, turned it down: it never ran. */
  isRefused?: true;
  /**
   * It went on in the background, and is over: `state`, `output` and `endedAt` are what came of
   * it there, not the CLI's word that it was moved (`transcript/movedCalls.ts`).
   */
  isBack?: true;
}

export interface ToolItem extends ToolChild {
  kind: 'tool';
  /** It lives in the tasks panel: the conversation shows one line that leads there. */
  isTask?: true;
  /** A saved session's word on how the background task it started ended. */
  ended?: { status: string; summary: string };
  /** What the subagent it started last ran on, as its saved session says. */
  agentRun?: AgentRun;
}

export type NoticeCode =
  | 'history_failed'
  | 'history_partial'
  | 'turn_error'
  /** `detail` is how many tasks go on in the background, where any do. */
  | 'turn_stopped'
  /** The turn was cut short only to answer the person at once; it goes on after that. */
  | 'turn_stopped_for_person'
  /** The turn ended with what the conversation ran on, which was started again since. */
  | 'turn_interrupted'
  /** A message typed into the terminal started no turn; `detail` is how it begins. */
  | 'turn_not_started'
  | 'events_lost'
  | 'submit_failed'
  /** The terminal's box would not take a message: `detail` is `draft` (unsent words are there) or `dialog` (a question or menu is open). */
  | 'submit_blocked'
  | 'image_failed'
  /** A file could not be written into the account's Linux: the message was not sent. */
  | 'file_failed'
  /** The account's Linux had no room for a file: the message was not sent. */
  | 'disk_full'
  /** With its files' paths the message is longer than one may be: it was not sent. */
  | 'message_too_long'
  /** A plan was approved and the mode it was to go on in could not be set; `detail` is that mode. */
  | 'plan_mode_failed'
  /**
   * The view switched the model, or the effort, at a cost the CLI would have asked about: the next
   * request reads the whole conversation again. `detail` is the model's or the level's name.
   */
  | 'model_reread'
  | 'effort_reread'
  /** Rejoined after a while away, the bridge had kept only the latest part: what came before is the session file's. */
  | 'replay_truncated'
  /** The conversation stopped while the app was away; `detail` says why (`ChatHostEndedBy`). */
  | 'host_ended'
  /** Started again by itself, the conversation had full access no more: it went on in `detail`. */
  | 'full_access_ended'
  /** An answer reached a card that had waited too long and moved to the terminal: it was not sent. */
  | 'answer_expired'
  /** A new `claude` would not start in the mode asked for (`detail`): it went on in the one it had. */
  | 'mode_switch_failed'
  /** A new `claude` would not start with the sign-in asked for: it went on with the one it had. */
  | 'engine_switch_failed'
  /** Codex lost its connection and tries again by itself; the same notice says how that went. */
  | 'codex_retrying'
  /** An MCP server of Codex's asked for a form, or for an address to be opened: called off. */
  | 'codex_elicitation'
  /** Codex, or a subagent of its, asked for more permissions: they were denied. */
  | 'codex_permissions_refused'
  /** The person said yes to a plan of Codex's, here or in another app: the work goes on. */
  | 'codex_plan_go_ahead'
  /** `/compact` was carried out: a turn to the server, and none to the person. */
  | 'codex_compacted'
  /** What Codex itself warns of, in its own words (`detail`). */
  | 'codex_warning';

/** A message written while Claude was busy, waiting for the turn to end. */
export interface QueuedPrompt {
  id: string;
  text: string;
  images: readonly PendingImage[];
  /** Its photos could not be attached: it stays first, and nothing after it goes, until retried. */
  state: 'waiting' | 'failed';
  /** How far one the agent is to read while it works has come; the others wait for the turn. */
  stage?: QueuedStage;
}

/** Images of a saved message, which stay in Linux until shown. */
export interface SavedImages {
  session: string;
  /** The message's own id in the session file. */
  ref: string;
  count: number;
  /** How large each is drawn, null for one that does not say; absent when none does. */
  sizes?: readonly ({ width: number; height: number } | null)[];
}

/** A picture of a message, by the daemon's id for it: where it is drawn from, once it was read. */
export interface PastImage {
  id: string;
  url: string | null;
  /** The conversation it is in, where that is not the tab's own: one that is previewed. */
  session?: string;
}

export type ChatItem =
  | {
      kind: 'user';
      id: string;
      text: string;
      images: readonly string[];
      savedImages?: SavedImages;
      /** All of them in place of `images`, while one is still in the conversation's record. */
      pastImages?: readonly PastImage[];
      /** Its id in the session file, once it is there: what going back to it names. */
      ref?: string;
      /** It waited in the list until a turn ended. */
      fromQueue?: true;
      /** What sub-sessions reported back, passed on by the background service. */
      isReport?: true;
    }
  | { kind: 'assistant'; id: string; text: string }
  | { kind: 'thinking'; id: string; text: string; startedAt: number; endedAt: number }
  | { kind: 'command'; id: string; name: string; text: string }
  | ToolItem
  | {
      kind: 'request';
      id: string;
      request: RequestKind;
      tool: string;
      input: unknown;
      /** What the daemon itself says on it, by codes: said in their stead, in their language. */
      words?: readonly CardLine[];
      canRemember: boolean;
      state: PermissionState;
      /** What the person answered, in their words. */
      summary: string;
      /** The CLI's suggestions to remember the answer, a bad one null where it stood. */
      suggestions: readonly (PermissionSuggestion | null)[];
      /** The modes a plan's card offers for the work after it, where it names them. */
      thenModes?: readonly PlanFollowMode[];
      /** The mode a plan was approved to go on in. */
      planMode?: PlanFollowMode;
      /** The person allowed it here, and the hooks beneath the plugin decided otherwise. */
      settled?: Settled;
      /** Nobody answered it while the plugin's hook could wait: it moved to the terminal by itself. */
      isExpired?: true;
      /** Answered here, and still waiting: what came of it only the daemon can say. */
      isAnswering?: true;
      /** Asked while the work goes on: an answer is taken any time, and nothing waits for one. */
      isInPassing?: true;
    }
  | {
      kind: 'notice';
      id: string;
      code: NoticeCode;
      detail: string;
      /** When it happened, for the notices that tell it (epoch milliseconds). */
      at?: number;
      /** With `turn_error`: the usage limit that ended the turn. */
      limit?: UsageLimit;
      /** With what Codex alone tells (`codex_…`, or why an image failed): what it is said with. */
      params?: Readonly<Record<string, string>>;
    }
  | WorktreeItem
  /** Closes a main turn of the running session: its numbers, each null when not known. */
  | {
      kind: 'turn_summary';
      id: string;
      files: number;
      durationMs: number | null;
      tokens: TurnTokens | null;
      costUsd: number | null;
    }
  /** A background task ended, in the CLI's own word: one row per task, updated in place. */
  | {
      kind: 'task_result';
      id: string;
      taskId: string;
      taskKind: TaskKind;
      title: string;
      state: 'done' | 'failed' | 'stopped';
      /** It is over, and nobody can say how: `done` only for want of a word for that. */
      isUntold?: true;
      summary: string;
      durationMs: number | null;
      endedAt?: number;
      /** What it gave back, as far as the desktop has it. */
      output?: string;
      /** How a command on the computer left, where its output says. */
      exitCode?: number;
    };

/** The session started in a worktree, or Claude went into one or came back out of it. */
export interface WorktreeItem {
  kind: 'worktree';
  id: string;
  change: WorktreeChange;
  /** Empty when nobody said which worktree it was. */
  name: string;
  branch: string | null;
  /** What a created worktree started from; null for every other change. */
  base: WorktreeBase | null;
  defaultBranch: string | null;
}

/** Why a tab that asked for the chat view shows only the terminal. */
export type UnavailableReason =
  | 'bridge_failed'
  | 'bridge_ended'
  | 'cli_unsupported'
  | 'plugin_mismatch';

/** What fills the context, as `/context` counts it. */
export interface ChatContext {
  total: number;
  max: number;
  percent: number;
  categories: readonly ContextCategory[];
}

/** The latest word of `/effort ultracode`. It says a command finished, not what became of it. */
export interface UltracodeReply {
  serial: number;
  /** Which way it was asked to go; null when that was not reported. */
  isOn: boolean | null;
  text: string;
  /** A switch was waiting for it. Anything else is for `followUltracode` to take up. */
  isAwaited: boolean;
}

/** Fast mode or the speed, and the output style, as the CLI last said. */
export interface SessionModes {
  /** Null until the CLI has said. */
  isFast: boolean | null;
  isSwitchingFast: boolean;
  /** The style in force; null for the CLI's default. */
  outputStyle: string | null;
  outputStyles: readonly string[];
  /** The CLI listed its styles; otherwise these are the documented ones and `/config` has more. */
  isStyleListComplete: boolean;
  isStyleLocked: boolean;
  isSwitchingStyle: boolean;
  /**
   * The speeds the model of the next message may run at beside its standard one; empty where
   * speed is not chosen so.
   */
  tiers: readonly ModelTier[];
  /** The one of them the next message goes at; null for the standard speed. */
  tier: string | null;
  /** The turn that runs goes at another speed than the next message will. */
  isSwitchingTier: boolean;
}

/** The styles every CLI has, as documented; what is offered until the CLI lists its own. */
export const DOCUMENTED_STYLES: readonly string[] = [
  'default',
  'Proactive',
  'Concise',
  'Explanatory',
  'Learning',
];

export const NO_MODES: SessionModes = {
  isFast: null,
  isSwitchingFast: false,
  outputStyle: null,
  outputStyles: DOCUMENTED_STYLES,
  isStyleListComplete: false,
  isStyleLocked: false,
  isSwitchingStyle: false,
  tiers: [],
  tier: null,
  isSwitchingTier: false,
};

/** The sign-in a conversation works with (docs/engines.md). */
export interface SessionEngine {
  /** What it chose for itself; null follows the account. */
  choice: ClaudeEngine | null;
  /** What its `claude` was started with. */
  inUse: ClaudeEngine;
  /** Another was asked for: its `claude` starts again once the turn is over. */
  isSwitching: boolean;
}

export type ChatPhase = 'starting' | 'waiting' | 'active' | 'unavailable';
export type ChatPane = 'chat' | 'terminal';

export interface ChatState {
  phase: ChatPhase;
  reason: UnavailableReason | null;
  pane: ChatPane;
  cli: string | null;
  /** Which of the CLI's sessions this tab holds; null until it has said. */
  sessionId: string | null;
  /** A resumed session's past is on its way. */
  isLoadingHistory: boolean;
  /** Something is written in the box and not yet sent. */
  hasDraft: boolean;
  items: readonly ChatItem[];
  isRunning: boolean;
  /** When the running turn started, for the elapsed time beside it. */
  turnStartedAt: number | null;
  /** Output tokens of the turn's finished requests, and what the current one has streamed. */
  turnTokens: number;
  streamChars: number;
  nextId: number;
  mode: ChatMode;
  /** Whether the CLI's mode is known yet; until then `mode` stands in, never to show or to keep. */
  isModeKnown: boolean;
  /** The session's model and effort as the CLI last said: at launch, on a switch, at each request. */
  model: string | null;
  effort: string | null;
  /**
   * A mode the person picked that the session has not taken up yet: going into or out of full
   * access starts a new `claude`, which takes a few seconds. Null when none is on its way.
   */
  switchingMode: ChatMode | null;
  /** A model the person picked that the CLI has not yet confirmed; null when none is on its way. */
  switchingModel: string | null;
  /** An effort the person picked that the CLI has not yet confirmed; null when none is on its way. */
  switchingEffort: string | null;
  /**
   * The session's model as this app named it to the CLI (`--model`, or the menu's `/model`), in
   * that very spelling: the CLI reports its own (`claude-opus-5-5` for `opus[1m]`). Null when the
   * CLI picked it, or moved it some other way since. A tab started from this one starts on it.
   */
  pickedModel: string | null;
  /** Whose sign-in it works with; null until its `claude` runs. */
  engine: SessionEngine | null;
  /** It was opened without Claude Manager's tools, which did not get ready in time. */
  lacksTools: boolean;
  usage: ChatUsage | null;
  /** Good until the next turn changes what the context holds. */
  context: ChatContext | null;
  /** How the session's MCP servers last stood; null until the plugin has said. */
  mcpServers: readonly McpServerState[] | null;
  plan: readonly PlanItem[];
  tasks: readonly BackgroundTask[];
  commands: readonly SlashCommand[];
  /** What the account's Claude Code offers, earlier models last; empty until it is known. */
  modelChoices: readonly ModelChoice[];
  /** The efforts the running model takes, lowest first; null until they are known. */
  efforts: readonly string[] | null;
  /** Lasts as long as the CLI's session; set only once the CLI's own words confirm it. */
  isUltracode: boolean;
  isSwitchingUltracode: boolean;
  /** Switches the CLI has yet to answer: it runs them once idle, even after a switch gave up. */
  ultracodeUnanswered: number;
  ultracodeReply: UltracodeReply | null;
  /** Previews of images on their way, claimed by the prompt that carries them. */
  sentImages: readonly string[];
  /** Where the plugin sits in this session, and whether an organization's hooks pass it by. */
  org: OrgStatus;
  /** Claude Code waits in the terminal for something this view was not given. */
  attention: Attention | null;
  /**
   * Claude Code asks in the terminal whether to copy the conversation another account started to
   * the account it is signed in as, and the app left the choice to the person.
   */
  accountDialog: AccountDialog | null;
  /**
   * A menu of Claude Code's own that this view cannot show (`/mcp`'s, `/config`'s) holds the
   * terminal's keys: its box turned a message away while no card, question or confirmation
   * waited there. Closing it with Esc chooses nothing (`terminalMenu.ts`).
   */
  terminalMenu: boolean;
  /** What that menu shows, once the daemon read it off the screen; null while unknown. */
  terminalPrompt: TerminalPrompt | null;
  /**
   * What the CLI asks in its terminal before it begins at all, whether to trust the folder: only
   * the person answers that, and only there. Without a title it stays there at something nobody
   * could read. Null once it goes on.
   */
  startPrompt: TerminalPrompt | null;
  /** What the terminal shows under its logo from the settings' `companyAnnouncements`; null for none. */
  companyAnnouncements: CompanyAnnouncements | null;
  /** The linked worktree the session's directory is in; null in none and in the folder's own checkout. */
  worktree: SessionWorktree | null;
  /** Where the session's settings start a new worktree from; null when they do not say. */
  baseRef: WorktreeBase | null;
  /** The row that says this conversation started in a worktree has been added. */
  hasAnnouncedWorktree: boolean;
  /** Messages written while busy, oldest first; handed over when the turn ends. */
  waiting: readonly QueuedPrompt[];
  /** A prompt was handed to the CLI and its turn has not started yet. */
  awaitingTurn: boolean;
  /** That prompt came from the waiting list: the row the CLI reports for it says so. */
  isQueuedHandover: boolean;
  /**
   * Since when the CLI compacts the conversation: during a turn, or for a `/compact`, which is
   * none. Null when it does not.
   */
  compactingSince: number | null;
  /** The used-up limit messages wait for, until the person sends them; null when none waits so. */
  usageLimit: UsageLimit | null;
  /** The mode the tab was in before it went into plan mode; null if it started there. */
  modeBeforePlan: ChatMode | null;
  /** Files were handed to the terminal's `/rewind`; the conversation can follow back to here. */
  pendingRewind: RewindPoint | null;
  /** The session's directory in Linux as the plugin last reported it; null until it has. */
  sessionCwd: string | null;
  /** A turn ended and the tab has not been seen since. */
  hasUnseenEnd: boolean;
  /** What the conversation is about: its first message, until `/clear` starts another. */
  title: string | null;
  /** The first message was only pasted text with no line of words to name it by. */
  isTitlePasted: boolean;
  /** The title Claude Code itself keeps for a session (`/rename`, or one it made up). */
  cliTitle: CliTitle | null;
  modes: SessionModes;
  /** Claude Code's guess at the next prompt, offered dim in the empty box until used or dismissed. */
  suggestion: string | null;
}

/** The title Claude Code keeps in a session's file, for the session it names. */
export interface CliTitle {
  session: string;
  title: string;
  /** Given with `/rename`, rather than made up by Claude Code. */
  isCustom: boolean;
}

export const INITIAL_CHAT: ChatState = {
  title: null,
  isTitlePasted: false,
  cliTitle: null,
  phase: 'starting',
  reason: null,
  pane: 'terminal',
  cli: null,
  sessionId: null,
  isLoadingHistory: false,
  hasDraft: false,
  items: [],
  isRunning: false,
  turnStartedAt: null,
  turnTokens: 0,
  streamChars: 0,
  nextId: 1,
  mode: 'default',
  isModeKnown: true,
  model: null,
  effort: null,
  switchingMode: null,
  switchingModel: null,
  switchingEffort: null,
  pickedModel: null,
  engine: null,
  lacksTools: false,
  usage: null,
  context: null,
  mcpServers: null,
  plan: [],
  tasks: [],
  commands: [],
  modelChoices: [],
  efforts: null,
  isUltracode: false,
  isSwitchingUltracode: false,
  ultracodeUnanswered: 0,
  ultracodeReply: null,
  sentImages: [],
  org: EMPTY_ORG_STATUS,
  attention: null,
  accountDialog: null,
  terminalMenu: false,
  terminalPrompt: null,
  startPrompt: null,
  companyAnnouncements: null,
  worktree: null,
  baseRef: null,
  hasAnnouncedWorktree: false,
  waiting: [],
  awaitingTurn: false,
  isQueuedHandover: false,
  compactingSince: null,
  usageLimit: null,
  modeBeforePlan: null,
  pendingRewind: null,
  sessionCwd: null,
  hasUnseenEnd: false,
  modes: NO_MODES,
  suggestion: null,
};

/** A turn runs, a prompt was handed to the CLI and its turn has not started, or it compacts. */
export function isBusy(chat: ChatState | undefined): boolean {
  return (
    chat !== undefined && (chat.isRunning || chat.awaitingTurn || chat.compactingSince !== null)
  );
}

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

/** A card that is there to be answered. */
function isOpen(item: ChatItem): item is RequestItem {
  return item.kind === 'request' && item.state === 'pending';
}

/** A card the work stands still for: not one asked in passing. */
export function isWaitedFor(item: ChatItem): item is RequestItem {
  return isOpen(item) && !item.isInPassing;
}

/** The cards over the box, oldest first, and those the work waits for ahead of the others. */
export function openCards(items: readonly ChatItem[]): RequestItem[] {
  const open = items.filter(isOpen);
  return open.sort((a, b) => Number(isWaitedFor(b)) - Number(isWaitedFor(a)));
}

/** Nothing of the person's was said in it, nothing runs, and no message waits to go in. */
export function isUnsaid(chat: ChatState): boolean {
  return (
    !isBusy(chat) && chat.waiting.length === 0 && !chat.items.some((item) => item.kind === 'user')
  );
}

/** What a message names a conversation: its typed words, never the wrappers around them. */
export function titleOf(text: string): string | null {
  return promptTitle(text).title;
}
