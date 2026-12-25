import { type SaidProvider, takesCommands } from '../provider';
import { isCommand } from './commandWord';

/**
 * What this app has for an agent whose program takes no commands: `/compact` alone, and `/review`
 * with whatever it is to look at. The daemon goes by the same rule (`is_command` of cm-chat's
 * `codex/slash`).
 */
const OWN = /^\s*\/(?:compact\s*$|review(?:\s|$))/;

/** Whether a conversation with `said` takes `text`, alone in its message, for a command. */
export function isAgentCommand(said: SaidProvider, text: string): boolean {
  return takesCommands(said) ? isCommand(text.trimStart()) : OWN.test(text);
}

/**
 * Whether `text` begins with one of the skills `listed`. The model is given one only as a turn
 * begins: in the middle of one it would get neither the skill nor its name.
 */
export function namesSkill(
  listed: readonly { name: string; isSkill?: boolean }[],
  text: string,
): boolean {
  const word = /^\s*\/(\S+)/.exec(text)?.[1];
  return listed.some(({ name, isSkill }) => isSkill === true && name === word);
}
