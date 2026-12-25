// The menus' switches on a tab on the daemon's engine: mode, model, effort, Ultracode, fast mode,
// output style, a background task's stop, an MCP server's reconnect and the refreshes. The daemon
// drives the terminal for each; a switch counts as done once what the daemon sends shows it.
import type { DesktopRefresh } from '@/gen/proto';
import { type ChatMode, type ChatState, isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import type { SwitchResult } from '../modeControl';
import { plainId } from '../modelCatalog';
import { isModelOf, listedModel } from '../modelSwitch';
import { switchesWithNextMessage } from '../provider';
import type { ModeSwitchResult } from '../sessionModes';
import { tabProvider } from '../tabProvider';
import type { StopResult } from '../tasks/taskStop';
import type { UltracodeResult } from '../ultracodeControl';
import { desktopCommand, sendDesktop, setEffort, setMode, setModel } from './daemonCommands';
import { daemonChatOf } from './daemonStore';
import { outcomeOf } from './toDesktopState';

/**
 * A switch waits this long for the daemon to show it; the CLI may hold it until it is idle. The
 * daemon itself gives up after 30 s (`ANSWER_WAIT_MS` of cm-chat): this has to be over before, or
 * a switch still on its way would look like one that was refused.
 */
const CONFIRM_MS = 28_000;
const STOP_MS = 10_000;
/** A relaunch and the one back to the mode before, which the daemon gives a minute each. */
const RELAUNCH_MS = 150_000;
/** Each may first wait ten minutes for the account's conversations, still moved to this computer. */
const RECORDS_MS = 2 * 600_000;
/** Past the 60 s the daemon gives the CLI's answer (`ANSWER_WAIT_MS` of `mcp_reconnect.rs`). */
const RECONNECT_MS = 75_000;
/** A turn that holds a reconnect back is waited for this long at most. */
const TURN_MS = 6 * 60 * 60_000;

type Settled =
  | { status: 'done' }
  | { status: 'unconfirmed' }
  | { status: 'failed'; reason: string | null };

/**
 * What became of the desktop command sent under `key`: what the CLI said of it, as the desktop's
 * frame tells (`outcomes`), or done once `isSo` shows it; unconfirmed at `timeoutMs`.
 */
async function settledBy(
  tabId: string,
  key: string,
  isSo: (chat: ChatState) => boolean,
  timeoutMs = CONFIRM_MS,
): Promise<Settled> {
  let said: Settled | null = null;
  const hasSaid = (chat: ChatState) => {
    const outcome = outcomeOf(daemonChatOf(tabId)?.viewer.desktop ?? null, key);
    if (outcome?.result === 'failed') said = { status: 'failed', reason: outcome.reason };
    else if (outcome?.result === 'unconfirmed') said = { status: 'unconfirmed' };
    else if (outcome?.result === 'done' || isSo(chat)) said = { status: 'done' };
    return said !== null;
  };
  return (await until(tabId, hasSaid, timeoutMs)) && said ? said : { status: 'unconfirmed' };
}

const switched = (settled: Settled): ModeSwitchResult =>
  settled.status === 'failed' ? { status: 'failed', refusal: settled.reason } : settled;

/** Resolves true once `isSo` holds for the tab's chat, false at `timeoutMs` or once it is gone. */
function until(
  tabId: string,
  isSo: (chat: ChatState) => boolean,
  timeoutMs = CONFIRM_MS,
): Promise<boolean> {
  const now = useChatStore.getState().chats[tabId];
  if (!now) return Promise.resolve(false);
  if (isSo(now)) return Promise.resolve(true);
  return new Promise((resolve) => {
    const finish = (isDone: boolean) => {
      clearTimeout(timer);
      stop();
      resolve(isDone);
    };
    const stop = useChatStore.subscribe((state) => {
      const chat = state.chats[tabId];
      if (!chat) finish(false);
      else if (isSo(chat)) finish(true);
    });
    const timer = setTimeout(() => finish(false), timeoutMs);
  });
}

const refused: ModeSwitchResult = { status: 'failed', refusal: null };

/** An agent whose next message goes with what is picked: once the daemon took it, it is so. */
const isSetByTaking = (tabId: string) => switchesWithNextMessage(tabProvider(tabId));

/** The mode the tab's next message goes with. */
export function nextModeOf(tabId: string): ChatMode | undefined {
  const chat = useChatStore.getState().chats[tabId];
  return (isSetByTaking(tabId) ? chat?.switchingMode : null) ?? chat?.mode;
}

/** What each tab was last asked to switch to, until that switch is over. */
const asked = new Map<string, { target: ChatMode }>();

/** The mode a tab is on its way to: a key pressed again steps on from it, as in the CLI. */
export function modeAhead(tabId: string): ChatMode {
  const chat = useChatStore.getState().chats[tabId];
  return asked.get(tabId)?.target ?? chat?.switchingMode ?? chat?.mode ?? 'default';
}

const REFUSALS: Partial<Record<string, SwitchResult>> = {
  inTerminal: 'asking',
  working: 'busy',
  switching: 'switching',
};

/**
 * Switches the permission mode; into or out of full access the daemon starts `claude` again,
 * which may take a while and, failing, goes back to the mode before, and takes no other switch
 * meanwhile. A walk of the CLI's cycle goes on to a mode asked for after it, whose own call
 * then says how it went. Done once the switch is over and the mode is `target`; with an agent
 * whose next message goes with it, once that is so.
 */
export async function switchMode(tabId: string, target: ChatMode): Promise<SwitchResult> {
  const chat = useChatStore.getState().chats[tabId];
  const isSet = isSetByTaking(tabId);
  const ahead = asked.get(tabId)?.target ?? chat?.switchingMode;
  if (!isSet && ahead && [chat?.mode, ahead, target].includes('bypass')) return 'switching';
  const mine = { target };
  asked.set(tabId, mine);
  const refusal = await setMode(tabId, target);
  if (refusal) {
    // Not back to an earlier call's target, which may be over: `switchingMode` names any left.
    if (asked.get(tabId) === mine) asked.delete(tabId);
    return REFUSALS[refusal.params?.reason ?? ''] ?? 'failed';
  }
  let isUnderway = false;
  const isSettled = (now: ChatState) => {
    // A later request took the walk over: it says how it went.
    if (asked.get(tabId) !== mine) return true;
    if (isSet) return nextModeOf(tabId) === target;
    if (now.switchingMode === target) isUnderway = true;
    return now.switchingMode === null && (now.mode === target || isUnderway);
  };
  const isOver =
    (await until(tabId, isSettled, RELAUNCH_MS)) ||
    // The daemon still shows it: what holds it back is not over.
    (isUnderway && (await until(tabId, isSettled, RECORDS_MS)));
  if (asked.get(tabId) !== mine) return 'done';
  asked.delete(tabId);
  return isOver && nextModeOf(tabId) === target ? 'done' : 'failed';
}

/**
 * How a model's or an effort's switch went: done once what was asked for is in force, `over` once
 * the CLI answered without it (`asking` names no switch any more), unconfirmed until either.
 */
async function answered(
  tabId: string,
  isInForce: (chat: ChatState) => boolean,
  asking: (chat: ChatState) => string | null,
): Promise<'done' | 'over' | 'unconfirmed'> {
  let isUnderway = false;
  let isDone = false;
  const isOver = await until(tabId, (chat) => {
    isDone = isInForce(chat);
    const isAsking = asking(chat) !== null;
    isUnderway ||= isAsking;
    return isDone || (isUnderway && !isAsking);
  });
  if (isDone) return 'done';
  return isOver ? 'over' : 'unconfirmed';
}

const taken = (isTaken: boolean): ModeSwitchResult => (isTaken ? { status: 'done' } : refused);

/** Opus while it plans and Sonnet otherwise: which of the two runs does not say it was taken. */
const PLAN_ALIAS = 'opusplan';

/**
 * Switches the model. A word may stand for a model no list names (`default`, `best`), the one that
 * runs already too: it was taken when the switch brought another model, or the daemon then holds
 * it for the pick. One that did neither was refused, as an id `/model` does not know. One the list
 * explains is held in vain while its model does not run: a Claude Code older than the list takes
 * the word for an earlier model. For `opusplan` only the pick counts.
 */
export async function switchModel(tabId: string, value: string): Promise<ModeSwitchResult> {
  if (isSetByTaking(tabId)) return taken(await setModel(tabId, value));
  const before = useChatStore.getState().chats[tabId];
  if (before?.switchingModel) return { status: 'busy' };
  if (!(await setModel(tabId, value))) return refused;
  const isPlanAlias = plainId(value) === PLAN_ALIAS;
  const isInForce = ({ model, modelChoices, pickedModel }: ChatState) =>
    isPlanAlias ? pickedModel === value : model !== null && isModelOf(model, value, modelChoices);
  const end = await answered(tabId, isInForce, (chat) => chat.switchingModel);
  if (end !== 'over') return { status: end };
  if (isPlanAlias) return refused;
  const now = useChatStore.getState().chats[tabId];
  const isAnother = Boolean(now?.model) && now?.model !== before?.model;
  const isHeld = now?.pickedModel === value && !listedModel(value, now.modelChoices);
  return isAnother || isHeld ? { status: 'done' } : refused;
}

/** Switches the effort; refused once the CLI answered and another level is in force. */
export async function switchEffort(tabId: string, level: string): Promise<ModeSwitchResult> {
  if (isSetByTaking(tabId)) return taken(await setEffort(tabId, level));
  if (useChatStore.getState().chats[tabId]?.switchingEffort) return { status: 'busy' };
  if (!(await setEffort(tabId, level))) return refused;
  const end = await answered(
    tabId,
    (chat) => chat.effort === level,
    (chat) => chat.switchingEffort,
  );
  return end === 'over' ? refused : { status: end };
}

export async function switchUltracode(tabId: string, isOn: boolean): Promise<UltracodeResult> {
  if (useChatStore.getState().chats[tabId]?.isSwitchingUltracode) return { status: 'busy' };
  const key = await sendDesktop(tabId, 'ultracode', { kind: 'setUltracode', isOn });
  if (key === null) return refused;
  return switched(await settledBy(tabId, key, (chat) => chat.isUltracode === isOn));
}

export async function switchFast(tabId: string, isOn: boolean): Promise<ModeSwitchResult> {
  if (useChatStore.getState().chats[tabId]?.modes.isSwitchingFast) return { status: 'busy' };
  const key = await sendDesktop(tabId, 'fast', { kind: 'setFast', isOn });
  if (key === null) return refused;
  return switched(await settledBy(tabId, key, (chat) => chat.modes.isFast === isOn));
}

/** Sets the speed the next message goes at, `STANDARD_TIER` too: once taken, it is so. */
export async function switchTier(tabId: string, tier: string): Promise<ModeSwitchResult> {
  return taken((await sendDesktop(tabId, 'tier', { kind: 'setTier', tier })) !== null);
}

export async function switchOutputStyle(tabId: string, name: string): Promise<ModeSwitchResult> {
  if (useChatStore.getState().chats[tabId]?.modes.isSwitchingStyle) return { status: 'busy' };
  const key = await sendDesktop(tabId, 'style', { kind: 'setOutputStyle', name });
  if (key === null) return refused;
  const wanted = name.toLowerCase();
  return switched(
    await settledBy(
      tabId,
      key,
      (chat) => (chat.modes.outputStyle ?? 'default').toLowerCase() === wanted,
    ),
  );
}

/** `id`: the task's in the panel, by which the daemon finds it too; never the CLI's own. */
export async function stopTask(tabId: string, id: string): Promise<StopResult> {
  const key = await sendDesktop(tabId, 'task', { kind: 'stopTask', task: id });
  if (key === null) return { status: 'failed', reason: '' };
  const settled = await settledBy(
    tabId,
    key,
    (chat) => !chat.tasks.some((task) => task.id === id && task.state === 'running'),
    STOP_MS,
  );
  if (settled.status === 'failed') return { status: 'failed', reason: settled.reason ?? '' };
  return settled.status === 'done' ? settled : { status: 'unanswered' };
}

/**
 * Has the CLI reconnect `server` once the session is idle; rejects when it did not: where nothing
 * ran that held it back, one wait without an answer says so. How the server then stands comes with
 * the desktop's next frame.
 */
export async function reconnectMcp(tabId: string, server: string): Promise<null> {
  const ended = lastTurnEnd(tabId);
  let hasWorked = isBusy(useChatStore.getState().chats[tabId]);
  const key = await sendDesktop(tabId, 'mcp', { kind: 'reconnectMcp', server });
  if (key === null) throw new Error('the reconnect did not go');
  const noteWork = (chat: ChatState) => {
    hasWorked ||= isBusy(chat);
    return false;
  };
  const { status } = await settledBy(tabId, key, noteWork, RECONNECT_MS);
  if (status === 'done') return null;
  // A turn that ran while the connection was away shows by its end alone.
  hasWorked ||= lastTurnEnd(tabId) !== ended;
  if (status === 'unconfirmed' && hasWorked) {
    // A turn may outlast the daemon's wait, or end so late in it that the CLI, which reconnects
    // only then, is still at it: what it says of it comes after.
    const isHeldBack = isRunning(tabId);
    const said = await saidAfterTurns(tabId, key);
    if (said === 'done' || (said === null && isHeldBack)) return null;
  }
  throw new Error(`the reconnect is ${status}`);
}

const isRunning = (tabId: string) => useChatStore.getState().chats[tabId]?.isRunning === true;

const lastTurnEnd = (tabId: string) =>
  daemonChatOf(tabId)?.viewer.entries.findLast(({ item }) => item.body.kind === 'turnEnd')?.item.id;

/** What the CLI said under `key` once no turn held it back any more; null when it did not. */
async function saidAfterTurns(tabId: string, key: string): Promise<'done' | 'failed' | null> {
  const said = () => {
    const result = outcomeOf(daemonChatOf(tabId)?.viewer.desktop ?? null, key)?.result;
    return result === 'done' || result === 'failed' ? result : null;
  };
  do {
    await until(tabId, (chat) => !chat.isRunning || said() !== null, TURN_MS);
    await until(tabId, () => said() !== null, RECONNECT_MS);
    // One more turn may have come first: what was waiting to be sent goes at once.
  } while (said() === null && isRunning(tabId));
  return said();
}

export function refresh(tabId: string, what: DesktopRefresh): void {
  void desktopCommand(tabId, 'refresh', { kind: 'refresh', what });
}
