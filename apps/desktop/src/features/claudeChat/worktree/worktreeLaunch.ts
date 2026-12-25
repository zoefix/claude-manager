// Starting a conversation in a worktree. Only a launch can do it, so the first message moves to a
// new tab that starts that way, and comes back if the launch fails.

import { create } from 'zustand';
import { closeTab } from '@/features/terminal/tabActions';
import { readTerminalTail } from '@/features/terminal/terminalRegistry';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { Draft } from '../branch/branchActions';
import { leaveHandover, takeHandover } from '../branch/handover';
import { useChatStore } from '../chatStore';
import { engineOption } from '../engine/engineControl';
import { canDo, hasTerminal, makesWorktrees, saidProvider } from '../provider';
import { tabProvider, useTabProvider } from '../tabProvider';
import { isUntouchedTab, useIsUntouchedTab } from '../unusedTab';
import { modeAhead } from '../viewer/daemonControls';
import { areWordsUnderWay } from '../viewer/wordsUnderWay';
import { opensListed, type WorktreeLaunch } from './worktreeModel';
import { type NameProblem, nameProblem } from './worktreeName';
import { markBasePicked, type TabWorktrees, useWorktreeStore } from './worktreeStore';
import { withWrittenSince } from './writtenSince';

const REPO_WAIT_MS = 3000;
const PROMPT_WAIT_MS = 60_000;
const PROMPT_POLL_MS = 100;
const STARTING_MS = 60_000;
/** xterm takes a session's last output a little after the session says it ended. */
const EXIT_SETTLE_MS = 200;
const REASON_ROWS = 12;
const REASON_LINES = 3;
const MAX_REASON_CHARS = 300;

interface Launched {
  launch: WorktreeLaunch;
  /** Kept until the new tab's session has taken it, so a failed launch can hand it back. */
  draft: Draft;
  timer: number | undefined;
}

/** Tabs started in a worktree whose first message has not gone out yet. */
const launched = new Map<string, Launched>();
/** The model and effort chosen where a conversation started, for the tab it moved to. */
const choices = new Map<string, { model: string | null; effort: string | null }>();

const useStartingStore = create<{ tabs: Record<string, true> }>()(() => ({ tabs: {} }));

function setStarting(tabId: string, isStarting: boolean): void {
  useStartingStore.setState((state) => {
    if ((state.tabs[tabId] === true) === isStarting) return state;
    const { [tabId]: _ended, ...others } = state.tabs;
    return { tabs: isStarting ? { ...others, [tabId]: true } : others };
  });
}

function settle(tabId: string): Launched | undefined {
  const kept = launched.get(tabId);
  if (kept) window.clearTimeout(kept.timer);
  launched.delete(tabId);
  setStarting(tabId, false);
  return kept;
}

const sleep = (milliseconds: number) =>
  new Promise((resolve) => window.setTimeout(resolve, milliseconds));

/** Whether the tab can still start in a worktree: its agent can, and nothing became of it yet. */
function canStartInWorktree(tabId: string): boolean {
  return canDo(tabProvider(tabId), 'worktree') && isUntouchedTab(tabId);
}

/** Whether the switch is offered: the tab's agent can still be started again in a worktree. */
export function useCanStartInWorktree(tabId: string): boolean {
  const canStart = canDo(useTabProvider(tabId), 'worktree');
  const isUntouched = useIsUntouchedTab(tabId);
  return canStart && isUntouched;
}

async function repoAnswered(tabId: string): Promise<void> {
  const deadline = Date.now() + REPO_WAIT_MS;
  while (
    useWorktreeStore.getState().tabs[tabId]?.repoState === 'loading' &&
    Date.now() < deadline
  ) {
    await sleep(PROMPT_POLL_MS);
  }
}

/**
 * What sending from this tab should start: a worktree launch, a problem with the name to show
 * instead of sending, or null for an ordinary send.
 */
export async function worktreeToStart(
  tabId: string,
): Promise<{ launch: WorktreeLaunch } | { problem: NameProblem } | null> {
  const isAsked = () =>
    canStartInWorktree(tabId) && useWorktreeStore.getState().tabs[tabId]?.isOn === true;
  if (!isAsked()) return null;
  await repoAnswered(tabId);
  const worktrees = useWorktreeStore.getState().tabs[tabId];
  const chat = useChatStore.getState().chats[tabId];
  if (!isAsked() || !worktrees || !chat) return null;
  if (chat.phase !== 'active' || chat.isRunning) return null;
  // Git known to have no repository here says no. Git not answered yet (a slow shared folder)
  // keeps to the switch: the CLI makes the worktree, and says why if it can't.
  if (worktrees.repo !== null && worktrees.repo.state !== 'ready') return null;
  const name = worktrees.name.trim();
  const problem = nameProblem(name);
  if (problem) return { problem };
  return {
    launch: {
      name: name === '' ? null : name,
      base: worktrees.base,
      setsBase: worktrees.base !== (chat.baseRef ?? 'fresh'),
      isExisting: opensListed(worktrees.rows, name),
    },
  };
}

/**
 * Moves the conversation to a new tab whose agent starts in the worktree, right after this one,
 * and closes this one. The draft goes along and is sent there once the prompt can take it.
 */
export function launchInWorktree(tabId: string, launch: WorktreeLaunch, draft: Draft): boolean {
  const terminal = useTerminalStore.getState();
  const tab = terminal.tabs[tabId];
  const chat = useChatStore.getState().chats[tabId];
  if (!tab || !chat) return false;
  // Until the CLI's mode is known, the one the tab was opened in goes along.
  const mode = chat.isModeKnown ? modeAhead(tabId) : tab.mode;
  const opened = terminal.openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    after: tabId,
    ...(mode ? { mode } : {}),
    ...engineOption(tabId),
    worktree: launch,
  });
  const { text, images, files } = draft;
  leaveHandover(opened, { text, saved: null, waiting: images, files, send: true });
  carryLaunchChoice(tabId, opened);
  launched.set(opened, {
    launch,
    draft,
    // Of one this app makes it is heard, however long that takes.
    timer: makesWorktrees(tabProvider(opened))
      ? window.setTimeout(() => setStarting(opened, false), STARTING_MS)
      : undefined,
  });
  setStarting(opened, true);
  closeTab(tabId);
  return true;
}

/** Resolves to true once the tab's conversation can take a message; false if it never can. */
export async function waitForPrompt(tabId: string, timeoutMs = PROMPT_WAIT_MS): Promise<boolean> {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const phase = useTerminalStore.getState().tabs[tabId]?.phase;
    if (phase === undefined || phase === 'exited' || phase === 'failed') return false;
    if (useChatStore.getState().chats[tabId]?.phase === 'active') return true;
    if (Date.now() >= deadline) return false;
    await sleep(PROMPT_POLL_MS);
  }
}

/**
 * From the launch until its first message got through, the launch failed, or a minute passed. One
 * this app makes is awaited until it is there instead.
 */
export function useIsStartingWorktree(tabId: string): boolean {
  const isStarting = useStartingStore((state) => state.tabs[tabId] === true);
  const isGuessed = makesWorktrees(useTabProvider(tabId));
  const isThere = useChatStore((state) => state.chats[tabId]?.worktree != null);
  return isStarting && (isGuessed || !isThere);
}

/**
 * The conversation moves from tab `from` to `to`: the effort it runs at goes along, and the model
 * this app named for it, as spelled then. One the CLI chose is left to the CLI's default: it
 * reports models in its own spelling, which drops `[1m]`.
 */
export function carryLaunchChoice(from: string, to: string): void {
  const chat = useChatStore.getState().chats[from];
  if (chat) choices.set(to, { model: chat.pickedModel, effort: chat.effort });
}

/** The choice carried to this tab, left for `takeLaunchChoice`: its model starts `claude`. */
export function peekLaunchChoice(
  tabId: string,
): { model: string | null; effort: string | null } | null {
  return choices.get(tabId) ?? null;
}

/** The model and effort the person chose before the conversation moved to this tab; taken once. */
export function takeLaunchChoice(
  tabId: string,
): { model: string | null; effort: string | null } | null {
  const choice = choices.get(tabId) ?? null;
  choices.delete(tabId);
  return choice;
}

/** The session took something in: its first message got through, or the person sent their own. */
export function noteLaunchTookMessage(tabId: string): void {
  if (launched.has(tabId)) settle(tabId);
}

/** Why a launch failed, as the CLI put it: the last lines its terminal shows. */
export function failureReason(screen: string): string {
  return screen
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line !== '')
    .slice(-REASON_LINES)
    .join(' ')
    .slice(0, MAX_REASON_CHARS);
}

/** Whether the tab could not begin for its worktree, as the daemon says where no terminal does. */
function isRefused({ phase, error }: TerminalTab): boolean {
  return phase === 'failed' && error?.code === 'worktree_failed';
}

function whyFailed(tabId: string, { error }: TerminalTab): TabWorktrees['launchError'] {
  return error ? { error } : { reason: failureReason(readTerminalTail(tabId, REASON_ROWS)) };
}

function replaceFailed(tabId: string): void {
  const tab = useTerminalStore.getState().tabs[tabId];
  // Started again or closed in the meantime: the launch is no longer this one.
  if (!tab || !(tab.phase === 'exited' || isRefused(tab)) || !launched.has(tabId)) return;
  const launchError = whyFailed(tabId, tab);
  const kept = settle(tabId);
  if (!kept) return;
  takeHandover(tabId);
  const choice = takeLaunchChoice(tabId);
  const opened = useTerminalStore.getState().openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    after: tabId,
    ...saidProvider(tab.provider),
    ...(tab.mode ? { mode: tab.mode } : {}),
  });
  useWorktreeStore.getState().begin(opened, tab.cwd, {
    isOn: true,
    name: kept.launch.name ?? '',
    base: kept.launch.base,
    launchError,
  });
  markBasePicked(opened);
  if (choice) choices.set(opened, choice);
  // With no terminal to come up first, its box was there to write in all the while.
  const { text, images, files } = isRefused(tab) ? withWrittenSince(tabId, kept.draft) : kept.draft;
  if (text.trim() !== '' || images.length > 0 || files.length > 0) {
    leaveHandover(opened, { text, saved: null, waiting: images, files });
  }
  closeTab(tabId);
}

/** What is on its way to the conversation comes back to the box first. */
function replaceRefused(tabId: string): void {
  if (areWordsUnderWay(tabId)) window.setTimeout(() => replaceRefused(tabId), PROMPT_POLL_MS);
  else replaceFailed(tabId);
}

/**
 * A tab's session ended. If it was started in a worktree and its first message never got
 * through, a plain tab takes its place with that message back in the box and the reason shown.
 * Without a terminal only an end that is about the worktree does that: the tab itself says why it
 * ended for anything else, and what waits in it goes as it is tried again.
 */
export function worktreeLaunchEnded(tabId: string): void {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab || !launched.has(tabId)) return;
  if (!hasTerminal(tab.provider)) {
    // In the same breath: what the tab would say of it is never seen.
    if (isRefused(tab)) queueMicrotask(() => replaceRefused(tabId));
    return;
  }
  // An account that is stopping ends every session: that says nothing about the worktree.
  if (tab.endedByStop) return;
  window.setTimeout(() => replaceFailed(tabId), EXIT_SETTLE_MS);
}

/**
 * How a tab that starts this tab's conversation again without resuming it should launch: in the
 * same managed worktree, when the session lives in one.
 */
export function launchForSession(tabId: string): { worktree?: WorktreeLaunch } {
  const chat = useChatStore.getState().chats[tabId];
  const tab = useTerminalStore.getState().tabs[tabId];
  const current = chat?.worktree;
  if (current) {
    return current.isManaged && current.name !== '' && nameProblem(current.name) === null
      ? { worktree: { name: current.name, base: 'fresh', setsBase: false, isExisting: true } }
      : {};
  }
  // Launched in a worktree it has not reported yet: the same launch finds or makes it again.
  return tab?.worktree && chat?.hasAnnouncedWorktree !== true ? { worktree: tab.worktree } : {};
}

export function forgetLaunch(tabId: string): void {
  settle(tabId);
  choices.delete(tabId);
}
