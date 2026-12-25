// The `crew_lead_nearly_full` notice as a toast in a linked window: a goal's lead nearly used up
// a usage window and no other lead card can take the goal over ahead of the limit. What comes of
// it, and what helps, is said by whose agent leads.
import type { TFunction } from 'i18next';
import { providerOf, type SaidProvider } from '@/features/claudeChat/provider';
import type { Notice } from '@/ipc/types';
import { nestQuotes, spacedName, tightenPunctuation, wrapperIn } from '@/lib/quotes';
import type { ToastMessage } from '@/ui/Toast';
import { clockText } from '../model/when';

export function leadNoticeToast(
  notice: Notice,
  t: TFunction,
  now: number,
  locale: string,
): ToastMessage | null {
  if (notice.code !== 'crew_lead_nearly_full') return null;
  const { title = '', name = '', window: span, percent, resetsAt, provider } = notice.params ?? {};
  const named = title || t('crew.goals.untitled');
  const wrapper = wrapperIn(t('crewPanels.notice.lead.title', { title: '' }));
  const usage = span === 'weekly' ? 'weekly' : 'fiveHour';
  const lead = spacedName(name || t('crew.lead.name'));
  const used = percent
    ? t(`crewPanels.notice.lead.${usage}`, { name: lead, percent })
    : t(`crewPanels.notice.quota.${usage}`, { name: lead });
  const at = resetsAt ? Date.parse(resetsAt) : Number.NaN;
  const reset = Number.isFinite(at)
    ? t('crewPanels.notice.quota.resets', { time: clockText(at, now, locale) })
    : '';
  const alone = t(`crewPanels.notice.lead.alone.${providerOf(provider as SaidProvider)}`);
  const parts = [used, reset, alone].filter(Boolean);
  return {
    title: t('crewPanels.notice.lead.title', { title: nestQuotes(named, wrapper) }),
    description: tightenPunctuation(parts.join(t('crewPanels.notice.quota.join'))),
    tone: 'warn',
  };
}
