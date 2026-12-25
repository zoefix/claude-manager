import { hasCommand, PROVIDERS, providersOf } from '@/features/claudeChat/provider';
import type { InstanceView, Provider } from '@/ipc/types';
import type { Format } from '@/lib/useFormat';

/** What opens one agent of an account from this computer's terminal. */
export interface AccountCommand {
  provider: Provider;
  /** Such as `claude2`. */
  command: string;
}

function commandOf(provider: Provider, slot: number): string {
  return `${provider}${slot}`;
}

/** The commands an account has, in the order its agents are always listed in. */
export function commandsOf({
  instance,
}: Pick<InstanceView, 'instance'>): readonly AccountCommand[] {
  return providersOf(instance)
    .filter(hasCommand)
    .map((provider) => ({ provider, command: commandOf(provider, instance.slot) }));
}

/** What fills a sentence that names them all. */
export function commandWords(view: Pick<InstanceView, 'instance'>, list: Format['list']) {
  const commands = commandsOf(view).map(({ command }) => command);
  return { count: commands.length, commands: list(commands) };
}

/** Those of a first account that has every agent, for a sentence that gives an example. */
export function exampleCommands(): readonly string[] {
  return PROVIDERS.filter(hasCommand).map((provider) => commandOf(provider, 1));
}
