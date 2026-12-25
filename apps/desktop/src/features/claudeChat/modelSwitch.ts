// The model menu's switch: the daemon runs the CLI's own `/model`, which moves the whole session
// (its system prompt, its context window, the terminal's header) from the next message on and, as
// the CLI says, keeps the model as the default for new sessions, so new tabs need no `--model`.
// The menu shows the pick at once and settles on the model the CLI then names.
import { rememberChoice } from './chatActions';
import { useChatStore } from './chatStore';
import { isModelName } from './launchMode';
import { type ModelChoice, plainId } from './modelCatalog';
import { keepsModel } from './provider';
import type { ModeSwitchResult } from './sessionModes';
import { tabProvider } from './tabProvider';
import * as daemon from './viewer/daemonChat';

/** Part of every model's id, so no alias. */
const VENDOR = 'claude';

/** The model the list says `asked` stands for; undefined for a word or an id it does not explain. */
export function listedModel(asked: string, rows: readonly ModelChoice[]): string | undefined {
  const wanted = plainId(asked);
  return rows.find((row) => plainId(row.value) === wanted)?.model;
}

/**
 * Whether the CLI's model is the one asked for: what a list offers stands for the one model its
 * row names, so an earlier one of the family is not it; an alias no row explains is a part of the
 * model's id, and any other id stands for itself.
 */
export function isModelOf(
  model: string,
  asked: string,
  rows: readonly ModelChoice[] = [],
): boolean {
  const running = plainId(model);
  const wanted = plainId(asked);
  if (running === wanted) return true;
  const named = listedModel(asked, rows);
  if (named !== undefined) return plainId(named) === running;
  return /^[a-z]+$/.test(wanted) && wanted !== VENDOR && running.split('-').includes(wanted);
}

/**
 * Switches this tab's session to `value` and says only what the CLI confirmed. With an agent that
 * keeps no pick for its new conversations, the folder does.
 */
export async function switchModel(tabId: string, value: string): Promise<ModeSwitchResult> {
  const chat = useChatStore.getState().chats[tabId];
  if (chat?.phase !== 'active' || !isModelName(value)) return { status: 'failed', refusal: null };
  const result = await daemon.switchModel(tabId, value);
  if (result.status === 'done' && !keepsModel(tabProvider(tabId))) {
    rememberChoice(tabId, { model: value });
  }
  return result;
}
