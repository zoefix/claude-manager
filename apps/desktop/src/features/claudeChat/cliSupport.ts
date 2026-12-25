// The plugin API is marked early access and changes between releases, and the CLI inside each
// Linux updates itself. The range below is what has been tried; a CLI outside it gets the
// terminal. Inside it, the plugin's own hello decides: no hello means the terminal stays.
import { copiesConversations, type SaidProvider } from './provider';

export const CHAT_PROTOCOL = 2;
const TESTED_MAJOR = 2;
const TESTED_MINOR = 1;
const OLDEST_TESTED_PATCH = 325;

/**
 * Going back to a message, or forking from it, copies part of the CLI's session file: its shape is
 * the CLI's own and may change, so only versions it was tried with get the buttons. An agent that
 * makes the copy itself is not asked for its version.
 */
const OLDEST_BRANCHING_PATCH = 318;

export function canBranchSessions(version: string | null, said?: SaidProvider): boolean {
  if (copiesConversations(said)) return true;
  const match = version?.match(/^(\d+)\.(\d+)\.(\d+)/);
  return (
    isSupportedCli(version) &&
    match !== null &&
    match !== undefined &&
    Number(match[3]) >= OLDEST_BRANCHING_PATCH
  );
}

export function isSupportedCli(version: string | null): boolean {
  const match = version?.match(/^(\d+)\.(\d+)\.(\d+)/);
  if (!match) return false;
  return (
    Number(match[1]) === TESTED_MAJOR &&
    Number(match[2]) === TESTED_MINOR &&
    Number(match[3]) >= OLDEST_TESTED_PATCH
  );
}
