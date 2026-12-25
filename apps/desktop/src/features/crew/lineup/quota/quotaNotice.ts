// The `crew_quota_nearly_full` notice as a toast in a linked window.
import type { TFunction } from 'i18next';
import { type SaidProvider, saidName } from '@/features/claudeChat/provider';
import type { Notice } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import type { ToastMessage } from '@/ui/Toast';
import { clockText } from '../../model/when';

export function quotaNoticeToast(
  notice: Notice,
  t: TFunction,
  now: number,
  locale: string,
): ToastMessage | null {
  if (notice.code !== 'crew_quota_nearly_full') return null;
  const { name = '', provider, window: span, percent, resetsAt, holds } = notice.params ?? {};
  // As its member is called where the account has more than one.
  const whose = saidName(provider as SaidProvider);
  const title = t(`crewPanels.notice.quota.${span === 'weekly' ? 'weekly' : 'fiveHour'}`, {
    name: spacedName(whose ? `${name} · ${whose}` : name),
  });
  const at = resetsAt ? Date.parse(resetsAt) : Number.NaN;
  const used = percent ? t('crewPanels.notice.quota.used', { percent }) : '';
  const reset = Number.isFinite(at)
    ? t('crewPanels.notice.quota.resets', { time: clockText(at, now, locale) })
    : '';
  // A week at 90 % holds nothing yet, nor does a sign-in the person let go on.
  const next = t(`crewPanels.notice.quota.${holds === 'true' ? 'holds' : 'open'}`);
  return {
    title: tightenPunctuation(title),
    description: [used, reset, next].filter(Boolean).join(t('crewPanels.notice.quota.join')),
    tone: 'warn',
  };
}
