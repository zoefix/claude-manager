import { useTranslation } from 'react-i18next';
import { providerName } from '@/features/claudeChat/provider';
import type { Provider } from '@/ipc/types';
import type { AwayFolder } from '../awayFolder';
import type { BulkAction, ProjectFacts } from '../sidebarMenuItems';
import type { ProjectGroup } from '../sidebarTree';
import type { BulkCounts } from './bulkRules';
import type { ProjectBulk } from './useProjectBulk';

interface BulkRow {
  name: string;
  /** How many it is about, at the row's end. */
  figure: string;
  /** Its name with that in it, for a screen reader. */
  label: string;
  run(): void;
}

/** All of them, or those with one agent alone. */
export interface BulkChoice extends BulkRow {
  /** Null for all of them. */
  provider: Provider | null;
}

export interface BulkItem extends BulkRow {
  /** Why it is greyed out, where it can be. */
  reason?: string | undefined;
  /** What to choose from first, where they are with more than one agent. */
  choices?: readonly BulkChoice[] | undefined;
}

/**
 * What a folder's menu says of opening and closing all of its conversations, in an account that
 * has `providers`.
 */
export function useBulkMenu(
  project: ProjectGroup,
  bulk: ProjectBulk,
  away: AwayFolder | null,
  providers: readonly Provider[],
): {
  facts: Pick<ProjectFacts, 'openable' | 'closable' | 'opening'>;
  items: Record<BulkAction, BulkItem>;
} {
  const { t } = useTranslation();
  const { run } = bulk;
  const { openable, closable, running } = bulk.countsOf(project);
  const { done, total } = run ?? { done: 0, total: 0 };
  const whyNotOpen = () => {
    if (project.isLinuxOnly) return away?.state ?? t('sidebar.project.linuxOnlyShort');
    if (openable === 0) return t(`sidebar.bulk.why.${running > 0 ? 'allOpen' : 'cannotOpen'}`);
    return run ? t('sidebar.bulk.why.opening', { name: run.name }) : undefined;
  };
  const choicesOf = (
    words: 'open' | 'close',
    total: number,
    countOf: (counts: BulkCounts) => number,
    act: (project: string, agent?: Provider) => void,
  ): readonly BulkChoice[] | undefined => {
    const each = providers
      .map((provider) => ({ provider, count: countOf(bulk.countsOf(project, provider)) }))
      .filter(({ count }) => count > 0);
    if (each.length < 2) return undefined;
    const all: BulkChoice = {
      provider: null,
      name: t('sidebar.bulk.all'),
      figure: `${total}`,
      label: t(`sidebar.bulk.${words}Count`, { count: total }),
      run: () => act(project.key),
    };
    return [
      all,
      ...each.map(({ provider, count }) => ({
        provider,
        name: providerName(provider),
        figure: `${count}`,
        label: t(`sidebar.bulk.${words}With`, { name: providerName(provider), count }),
        run: () => act(project.key, provider),
      })),
    ];
  };
  return {
    facts: {
      openable,
      closable,
      opening: run === null ? null : run.project === project.key ? 'here' : 'elsewhere',
    },
    items: {
      openAll: {
        name: t('sidebar.bulk.open'),
        figure: `${openable}`,
        label: t('sidebar.bulk.openCount', { count: openable }),
        reason: whyNotOpen(),
        choices: choicesOf('open', openable, (counts) => counts.openable, bulk.openAll),
        run: () => bulk.openAll(project.key),
      },
      stopOpening: {
        name: t('sidebar.bulk.stop'),
        figure: `${done}/${total}`,
        label: t('sidebar.bulk.stopCount', { done, total }),
        run: bulk.stop,
      },
      closeAll: {
        name: t('sidebar.bulk.close'),
        figure: `${closable}`,
        label: t('sidebar.bulk.closeCount', { count: closable }),
        reason: t('sidebar.bulk.why.noneOpen'),
        choices: choicesOf('close', closable, (counts) => counts.closable, bulk.closeAll),
        run: () => bulk.closeAll(project.key),
      },
    },
  };
}
