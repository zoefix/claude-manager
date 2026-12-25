// What an account's card says of its quotas: for each of its agents that was read, the windows
// that reading gives and no other, and whatever else is used up.
import { providersOf } from '@/features/claudeChat/provider';
import { barOf, type QuotaBar } from '@/features/quota/quotaBars';
import type {
  CodexQuotaWindow,
  Instance,
  InstanceQuota,
  Provider,
  TeamQuotaWindow,
} from '@/ipc/types';

/**
 * A limit that none of the windows is: the one a company or a workspace sets its people, or one
 * nobody named.
 */
export type BareLimit = 'workspace' | 'unnamed';

export interface QuotaGroup {
  provider: Provider;
  bars: QuotaBar[];
  limit: BareLimit | null;
  /** When it was read. */
  readAt: number | null;
}

type Reading = Omit<QuotaGroup, 'provider'>;

const DAY_MINUTES = 1440;
const NOTHING: Reading = { bars: [], limit: null, readAt: null };

const timeOf = (at: string | null | undefined): number | null => (at ? Date.parse(at) : null);

function claudeReading({ fiveHour, weekly, readAt }: InstanceQuota, now: number): Reading {
  const barsOf = (window: TeamQuotaWindow, read: InstanceQuota['weekly']): QuotaBar[] =>
    read
      ? [
          barOf(
            {
              window,
              usedPercent: read.percent,
              ...(read.resetsAt ? { resetsAt: read.resetsAt } : {}),
              observedAt: readAt ?? '',
            },
            now,
          ),
        ]
      : [];
  return {
    bars: [...barsOf('five_hour', fiveHour), ...barsOf('weekly', weekly)],
    limit: null,
    readAt: timeOf(readAt),
  };
}

function codexBar(window: CodexQuotaWindow, observedAt: string, now: number): QuotaBar {
  const { minutes, percent, resetsAt } = window;
  const isShort = window.kind === 'fiveHour' || (minutes !== undefined && minutes <= DAY_MINUTES);
  const bar = barOf(
    {
      window: isShort ? 'five_hour' : 'weekly',
      usedPercent: percent,
      ...(minutes === undefined ? {} : { minutes }),
      ...(resetsAt ? { resetsAt } : {}),
      observedAt,
    },
    now,
  );
  return minutes === undefined && window.kind === 'other'
    ? { ...bar, key: 'other', span: { kind: 'other' } }
    : bar;
}

function codexReading({ codex }: InstanceQuota, now: number): Reading {
  if (!codex) return NOTHING;
  const bars = codex.windows.map((window) => codexBar(window, codex.readAt ?? '', now));
  const isUnnamed = codex.isReached && !codex.windows.some(({ percent }) => percent >= 100);
  return {
    bars,
    limit: codex.isWorkspaceLimit ? 'workspace' : isUnnamed ? 'unnamed' : null,
    readAt: timeOf(codex.readAt),
  };
}

const READINGS: Record<Provider, (quota: InstanceQuota, now: number) => Reading> = {
  claude: claudeReading,
  codex: codexReading,
};

/** One for each of the account's agents with anything to show, in the order they are named. */
export function quotaGroups(
  account: Pick<Instance, 'hasClaude' | 'hasCodex'>,
  quota: InstanceQuota | undefined,
  now: number,
): QuotaGroup[] {
  if (!quota) return [];
  return providersOf(account).flatMap((provider) => {
    const reading = READINGS[provider](quota, now);
    return reading.bars.length > 0 || reading.limit ? [{ provider, ...reading }] : [];
  });
}
