// `chat.start` for a chat tab in the preview, as the daemon takes one: checked first, then the
// tab's host becomes the daemon's, the account starts if it must, and `claude` starts in the
// host's terminal in the mode asked for, in the worktree asked for, taking up the conversation
// asked for. It says hello a moment later; a `claude` the CLI would not start ends before that.
import { commandOf } from '@/features/accounts/accountStatus';
import { namesConversations } from '@/features/claudeChat/provider';
import type { ApiError, ChatRef, PermissionModeId, Provider, StartChat } from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import type { MockChatHosts } from '../chatHosts';
import type { ClaudeLaunch } from '../claudeLaunch';
import type { MockClaudeModels } from '../claudeModels';
import { MockCliSession } from '../cli';
import { openPlaceOf } from '../conversations';
import type { MockEngines } from '../engines';
import type { MockInstance } from '../fixtures';
import type { MockRuntime } from '../runtime';
import type { MockWorktrees } from '../worktrees';
import { ClaudeOpener, refusedClaude } from './claudeTerminal';
import { checkProvider, startCodex } from './codexStart';
import { cliModeOf, madeTabChat, type TabChat } from './tabChat';
import { NEWEST_PAGE } from './tabPast';

const COLUMNS = 100;
const ROWS = 30;

export interface StartDeps {
  runtime: MockRuntime;
  hosts: MockChatHosts;
  worktrees: MockWorktrees;
  engines: MockEngines;
  models: MockClaudeModels;
  /** Starts the account unless it runs: why it did not come up, null when it did. */
  startAccount(instance: string): Promise<ApiError | null>;
  /** The live conversation that runs `session`, if one does. */
  running(session: string): TabChat | null;
  /** `session` ended here without a word said in it: it has no past to take up. */
  isUnspoken(session: string): boolean;
  /** Whom a saved conversation is with; null for one nothing here knows. */
  savedProvider(session: string): Provider | null;
  /** Why no conversation with the account's Codex opens now; null: it does. */
  codexRefusal?(instance: string): ApiError | null;
  /** Codex goes on with the conversation `start` takes up: why it does not, null when it does. */
  openCodex(start: StartChat): ApiError | null;
  /** Its `claude` started in the tab's host. */
  claudeStarted(tab: TabChat): void;
}

/** The mode the account's settings start Claude in: `?accountMode=dontAsk`, else the CLI's own. */
function accountModeFromUrl(): PermissionModeId {
  if (typeof window === 'undefined') return 'default';
  const value = new URLSearchParams(window.location.search).get('accountMode');
  return value === 'dontAsk' ? 'dontAsk' : 'default';
}

/** What `claude --worktree` and `--resume` were asked, as the mock's git takes it. */
function launchOf(start: StartChat): ClaudeLaunch {
  const worktreeStart = start.resume ? undefined : start.worktreeStart;
  const named = worktreeStart ? (worktreeStart.name ?? null) : (start.worktree ?? null);
  const isWorktree = worktreeStart !== undefined || start.worktree !== undefined;
  const base = worktreeStart?.setsBase ? worktreeStart.base : undefined;
  return {
    worktree: isWorktree ? { name: named } : null,
    resume: start.resume?.session ?? null,
    sessionId: null,
    baseRef: base === 'fresh' || base === 'head' ? base : null,
    model: start.model ?? null,
    effort: start.effort ?? null,
  };
}

/** The worktree a new conversation starts in, by the name the CLI gave it. */
function worktreeOf(start: StartChat, launched: string | null): TabChat['worktree'] {
  const isAsked = start.worktreeStart !== undefined || start.worktree !== undefined;
  if (start.resume || !isAsked || launched === null) return null;
  return { name: launched, change: start.worktreeStart?.isExisting ? 'opened' : 'created' };
}

/** Why the daemon turns the start away; nothing when it takes it. */
function check(deps: StartDeps, start: StartChat): void {
  if (!start.host) {
    throw new DaemonError(
      apiError('invalid_request', 'the preview runs conversations in tabs only', {
        reason: 'unsupported',
      }),
    );
  }
  if (start.mode === 'bypass' && start.confirmDangerous !== true) {
    throw new DaemonError(apiError('invalid_request', 'full access needs confirmDangerous'));
  }
  const refusal = deps.hosts.refusalToAdopt(start.host);
  if (refusal) throw new DaemonError(refusal);
  checkProvider(deps, start);
  const resumed = start.resume && !start.resume.isFork ? start.resume.session : null;
  if (resumed && deps.running(resumed)) {
    throw new DaemonError(
      apiError('conversation_in_use', 'the conversation runs already', { place: 'daemon' }),
    );
  }
  const open = resumed && !start.resume?.takeOver ? openPlaceOf(deps.runtime, resumed) : undefined;
  if (open?.desktop && open.instance) {
    throw new DaemonError(
      apiError('conversation_in_use', 'Claude Desktop has this conversation open', {
        place: 'openInDesktop',
        instance: open.instance,
      }),
    );
  }
}

function accountOf(runtime: MockRuntime, entry: MockInstance) {
  const proxy = runtime.state.proxies.find(
    (candidate) => candidate.proxy.id === entry.instance.proxyId,
  );
  return {
    name: entry.instance.name,
    command: commandOf(entry),
    email: entry.status.signedInAs,
    proxyName: proxy?.proxy.name ?? null,
    exitIp: proxy?.behavior.exitIp ?? null,
  };
}

/**
 * Takes the start: the conversation made, its host the daemon's. `ready` runs once its `claude`
 * said hello.
 */
export function startTab(
  deps: StartDeps,
  start: StartChat,
  ready: (tab: TabChat) => void,
): TabChat {
  check(deps, start);
  const host = start.host as string;
  const entry = deps.runtime.findInstance(start.instance);
  const provider = deps.hosts.providerOf(host);
  const isFork = start.resume?.isFork === true;
  const session = start.resume && !isFork ? start.resume.session : crypto.randomUUID();
  // Codex keeps none that nothing was said in: it begins such a one again, under another name.
  const isNew = !start.resume || deps.isUnspoken(start.resume.session);
  const chat: ChatRef = { instance: entry.instance.id, session };
  const mode = start.mode ?? accountModeFromUrl();
  const cli = new MockCliSession();
  cli.launch(cliModeOf(mode));
  const launch = deps.worktrees.launch(start.folder, launchOf(start));
  const tab = madeTabChat({
    provider,
    chat,
    isFork: isFork || (isNew && namesConversations(provider)),
    host,
    folder: start.folder,
    mode,
    models: deps.models.offered,
    model: start.model ?? null,
    effort: start.effort ?? null,
    earlier: isNew ? null : NEWEST_PAGE,
    cli,
    launch,
    parent: start.parent ?? null,
    engine: {
      ...(start.engine ? { choice: start.engine } : {}),
      engine: deps.engines.engineFor(start.instance, start.engine),
    },
    worktree: worktreeOf(start, deps.worktrees.at(launch.cwd)?.name ?? null),
    now: deps.runtime.timestamp(),
  });
  // A tab's start leaves the first message out: the daemon takes it as empty.
  const text = start.text ?? '';
  if (text.trim() !== '') {
    tab.queue = [{ ...tabQueued(tab, start.key, text), images: [] }];
  }
  deps.hosts.adopt(host, chat);
  if (provider === 'codex') {
    startCodex(deps, tab, start, ready);
    return tab;
  }
  const size = start.size ?? { cols: COLUMNS, rows: ROWS };
  void deps.startAccount(entry.instance.id).then((failure) => {
    if (tab.isOver) return;
    if (failure) {
      deps.hosts.endUnstarted(host, failure);
      return;
    }
    // Read again in Linux just before: a sign-in that is missing fails the terminal's role.
    const refusal = deps.engines.refusal(entry.instance.id, start.engine);
    if (refusal) {
      deps.hosts.startClaude(host, refusedClaude(deps.runtime, refusal), size);
      return;
    }
    const claude = new ClaudeOpener(deps.runtime, {
      account: accountOf(deps.runtime, entry),
      cwd: launch.cwd,
      cli,
      columns: size.cols,
      failure: launch.failure,
    });
    tab.claude = claude;
    deps.hosts.startClaude(host, claude.open, size);
    deps.claudeStarted(tab);
    if (launch.failure !== null) return;
    deps.runtime.schedule(deps.runtime.options.live ? 1800 : 300, () => {
      if (!tab.isOver) ready(tab);
    });
  });
  return tab;
}

/** The first message, waiting in the queue until `claude` said hello, as the daemon's own send. */
function tabQueued(tab: TabChat, key: string, text: string) {
  return { id: `queued-first-${tab.chat.session.slice(0, 8)}`, key, text, isFailed: false };
}

/** The new `claude` a relaunch starts in the tab's host, in `mode`. */
export function relaunchedClaude(
  deps: Pick<StartDeps, 'runtime' | 'hosts'>,
  tab: TabChat,
  failure: string | null,
): void {
  const entry = deps.runtime.findInstance(tab.chat.instance);
  const cli = new MockCliSession();
  cli.launch(cliModeOf(tab.relaunch?.mode ?? 'default'));
  tab.cli = cli;
  const claude = new ClaudeOpener(deps.runtime, {
    account: accountOf(deps.runtime, entry),
    cwd: tab.launch.cwd,
    cli,
    columns: COLUMNS,
    failure,
  });
  tab.claude = claude;
  deps.hosts.relaunchWith(tab.host, claude.open);
}
