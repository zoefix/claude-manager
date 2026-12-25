// Telling an agent something while it works, without stopping it: only one that can be told, and
// only in a turn that takes something in. What it was given is read at its next step, and is no
// longer the person's to change or take back.
import { type ChatState, isBusy, type QueuedPrompt } from '../chatModel';
import { canDo, type SaidProvider } from '../provider';
import { isAgentCommand, namesSkill } from '../slash/agentCommand';

/** A turn runs that can be told something; a compaction takes nothing in. */
export function isTellable(chat: ChatState | undefined, provider: SaidProvider): boolean {
  return canDo(provider, 'tellNow') && isBusy(chat) && chat?.compactingSince === null;
}

/** The agent has it already, or it is on its way there. */
export function isHandedOver({ stage }: QueuedPrompt): boolean {
  return stage !== undefined && stage !== 'waiting';
}

/** Whether some of what waits can be told now: no command or skill, nor what was asked for before. */
export function hasToTell(chat: ChatState | undefined, provider: SaidProvider): boolean {
  if (!chat || !isTellable(chat, provider)) return false;
  const { waiting, commands } = chat;
  return waiting.some(
    ({ stage, text }) =>
      stage === undefined && !isAgentCommand(provider, text) && !namesSkill(commands, text),
  );
}
