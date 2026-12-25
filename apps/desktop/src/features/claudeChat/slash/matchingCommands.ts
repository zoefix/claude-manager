import type { SlashCommand } from '../protocol';

/** The name itself, then one that starts with what is typed, then a `plugin:name` whose name does. */
function rankOf(name: string, typed: string): 0 | 1 | 2 | null {
  // A space typed after the name is where a longer one may go on.
  if (name === typed.trimEnd()) return 0;
  if (name.startsWith(typed)) return 1;
  return name.includes(`:${typed}`) ? 2 : null;
}

/** The commands the typed name could be, best first, each kind in the order Claude Code lists it. */
export function matchingCommands<Command extends SlashCommand>(
  commands: readonly Command[],
  typed: string,
): readonly Command[] {
  const wanted = typed.toLowerCase();
  const ranked: [Command[], Command[], Command[]] = [[], [], []];
  for (const command of commands) {
    const rank = rankOf(command.name.toLowerCase(), wanted);
    if (rank !== null) ranked[rank].push(command);
  }
  return ranked.flat();
}
