import { type AppCommand, appCommandsOf, type SaidProvider } from '../provider';

/**
 * The command of this app's own that `typed`, alone in the box, is for a conversation with `said`;
 * null for what is to be sent. Its name is all of it: with words after it, it is words.
 */
export function appCommandOf(said: SaidProvider, typed: string): AppCommand | null {
  const name = typed.trim().toLowerCase();
  return appCommandsOf(said).find((command) => name === `/${command}`) ?? null;
}
