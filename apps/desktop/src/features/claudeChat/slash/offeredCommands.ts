// What the box offers after a `/`. A program that takes commands lists its own. For one that takes
// none, the daemon lists what it carries out itself and the skills; what this app answers with a
// panel of its own joins them here, and what is the app's is explained in the person's language.
import type { TFunction } from 'i18next';
import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '../chatStore';
import type { SlashCommand } from '../protocol';
import { appCommandsOf, type SaidProvider, takesCommands } from '../provider';
import { useTabProvider } from '../tabProvider';

export interface OfferedCommand extends SlashCommand {
  /** It is nothing without the words still to come after it. */
  needsWords?: true;
}

const NONE: readonly SlashCommand[] = [];
/** The app's own, as offered. Enter on a bare `/` takes the first, which changes nothing. */
const IN_ORDER = ['model', 'review', 'new', 'compact', 'skills', 'mcp', 'usage'];

const placeOf = ({ name }: SlashCommand) => {
  const [first = ''] = name.split(' ');
  const place = IN_ORDER.indexOf(first);
  return place === -1 ? IN_ORDER.length : place;
};

/** What the daemon carries out. A review is offered once for each thing it may look at. */
function ownCommand({ name, description }: SlashCommand, t: TFunction): OfferedCommand[] {
  switch (name) {
    case 'compact':
      return [{ name, description: t('codex.chat.command.compact') }];
    case 'review':
      return [
        { name, description: t('codex.chat.command.review') },
        {
          name: 'review branch',
          description: t('codex.chat.command.reviewBranch'),
          needsWords: true,
        },
        {
          name: 'review commit',
          description: t('codex.chat.command.reviewCommit'),
          needsWords: true,
        },
      ];
    default:
      return [{ name, description }];
  }
}

export function offeredCommands(
  said: SaidProvider,
  listed: readonly SlashCommand[],
  t: TFunction,
): readonly OfferedCommand[] {
  if (takesCommands(said)) return listed;
  const own = [
    ...listed.filter(({ isSkill }) => !isSkill).flatMap((command) => ownCommand(command, t)),
    ...appCommandsOf(said).map((name) => ({ name, description: t(`codex.chat.command.${name}`) })),
  ];
  own.sort((one, other) => placeOf(one) - placeOf(other));
  // A skill of the same name cannot be named here.
  const isTaken = (name: string) => own.some((command) => command.name === name);
  return [...own, ...listed.filter(({ isSkill, name }) => isSkill && !isTaken(name))];
}

export function useOfferedCommands(tabId: string): readonly OfferedCommand[] {
  const { t } = useTranslation();
  const provider = useTabProvider(tabId);
  const listed = useChatStore((state) => state.chats[tabId]?.commands ?? NONE);
  return useMemo(() => offeredCommands(provider, listed, t), [provider, listed, t]);
}
