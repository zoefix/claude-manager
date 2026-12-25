import type { TextAt } from '../mention/useMentionMenu';
import { commandWordAt, withCommand } from './commandWord';
import type { OfferedCommand } from './offeredCommands';

/** A command being typed at the start of the box. */
export interface TypedCommand {
  /** What there is of its name; a space may be the last of it, where names go on after one. */
  word: string;
  /** Those it may be. */
  among: readonly OfferedCommand[];
  /** Its name is over, and other words follow. */
  hasMore: boolean;
  /** One that is taken waits in the box for what else there is to say. */
  isPicking: boolean;
  /** What the box holds once the command of this name is taken. */
  take(name: string): TextAt;
}

/** With this in the box the menu lists the skills alone. */
export const SKILLS_LISTED = '/skills ';
/** What follows it: a part of a skill's name. */
const AFTER_SKILLS = /^\/skills\s+(\S*)$/i;

const alone = (name: string): TextAt => ({ text: `/${name} `, caret: name.length + 2 });

/**
 * The command the caret is in: the first word of the text, a name of more words than one (`review
 * branch`), or a skill looked for behind `/skills`. Null for any other text.
 */
export function typedCommandAt(
  text: string,
  caret: number | null,
  offered: readonly OfferedCommand[],
): TypedCommand | null {
  const word = commandWordAt(text, caret);
  if (word !== null) {
    const hasMore = text.length > word.length + 1;
    const take = (name: string) => withCommand(text, name);
    return { word, among: offered, hasMore, isPicking: false, take };
  }
  // Past the first word only what is typed at the end is a name still.
  if (!text.startsWith('/') || caret !== text.length) return null;
  const rest = { hasMore: false, take: alone };
  const skills = offered.filter(({ isSkill }) => isSkill);
  const skill = AFTER_SKILLS.exec(text)?.[1];
  if (skill !== undefined && skills.length > 0) {
    return { word: skill, among: skills, isPicking: true, ...rest };
  }
  const typed = text.slice(1).replace(/\s+/g, ' ').toLowerCase();
  const isNamed = offered.some(
    ({ name }) => name.includes(' ') && (name.startsWith(typed) || name === typed.trimEnd()),
  );
  return isNamed ? { word: typed, among: offered, isPicking: false, ...rest } : null;
}
