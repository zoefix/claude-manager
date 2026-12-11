// What a waiting task waits for beyond its reason (docs/crew.md): the registered condition, its
// place in the queue, who holds what it needs and a rough time it starts.
import type { TFunction } from 'i18next';
import type { CrewCondition, CrewWait } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import type { Clock } from './words';

export function conditionWords(
  condition: CrewCondition | undefined,
  clock: Clock,
  t: TFunction,
): string {
  switch (condition?.kind) {
    case 'time':
      return t('crewRail.wait.time', { time: clock(condition.at) });
    case 'file':
      return t('crewRail.wait.file', { name: baseName(condition.path) });
    case 'files': {
      const [first, ...others] = condition.paths;
      if (first === undefined) return t('crewRail.wait.condition');
      const name = baseName(first);
      return others.length === 0
        ? t('crewRail.wait.file', { name })
        : t('crewRail.wait.files', { name, count: others.length });
    }
    case 'log': {
      const name = baseName(condition.path);
      const wrapper = wrapperIn(t('crewRail.wait.log', { name: '', text: '' }));
      return t('crewRail.wait.log', { name, text: nestQuotes(condition.contains, wrapper) });
    }
    case 'process':
      return t('crewRail.wait.process');
    case 'job':
      return t('crewRail.wait.job');
    case 'answer':
      return t('crew.board.waitAnswerBare');
    case undefined:
      return t('crewRail.wait.condition');
  }
}

/** Its place in the queue and when it may start, the parts there are, in reading order. */
export function queueParts(wait: CrewWait, clock: Clock, t: TFunction): string[] {
  const { position, queue, eta } = wait;
  const parts: string[] = [];
  if (position !== undefined) {
    parts.push(
      queue !== undefined && queue > 1
        ? t('crewRail.wait.positionOf', { position, queue })
        : t('crewRail.wait.position', { position }),
    );
  }
  if (eta !== undefined) parts.push(t('crewRail.wait.eta', { time: clock(eta) }));
  return parts;
}

/** The tasks that hold what it waits for, by title; undefined when none is known. */
export function holderWords(
  wait: CrewWait,
  titleOf: (task: string) => string | undefined,
  t: TFunction,
): string | undefined {
  const titles = (wait.holders ?? []).flatMap((id) => titleOf(id) ?? []);
  if (titles.length === 0) return undefined;
  const wrapper = wrapperIn(t('crewRail.quoted', { title: '' }));
  const named = titles.map((title) => t('crewRail.quoted', { title: nestQuotes(title, wrapper) }));
  return t('crewRail.wait.holders', { titles: named.join(t('common.listSeparator')) });
}
