// Why a provider could not be taken out of an account, in words.
import type { TFunction } from 'i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { monitoredScope } from '@/features/accounts/MonitoredBadge';
import { companySees, providerName } from '@/features/claudeChat/provider';
import { currentLanguage } from '@/i18n';
import type { ErrorText } from '@/i18n/errorText';
import type { ApiError, InstanceView, Provider } from '@/ipc/types';
import { nestQuotes, wrapperIn } from '@/lib/quotes';

/** As `instance.removeProvider` says it in `reason`. */
const REFUSALS = ['conversations_running', 'crew_member', 'crew_lead', 'only_provider'] as const;
type Refusal = (typeof REFUSALS)[number];

function hintOf(t: TFunction, reason: Refusal, { params }: ApiError, of: Provider): string {
  switch (reason) {
    case 'conversations_running':
      return t(`providers.remove.refused.${reason}.hint.${of}`);
    case 'crew_lead': {
      const wrapper = wrapperIn(t(`providers.remove.refused.${reason}.hint`, { goal: '' }));
      const goal = nestQuotes(params?.goalTitle || t('crew.goals.untitled'), wrapper);
      return t(`providers.remove.refused.${reason}.hint`, { goal });
    }
    default:
      return t(`providers.remove.refused.${reason}.hint`);
  }
}

/** What has to be done first; null where the removal was not refused but failed. */
export function refusalText(t: TFunction, error: ApiError, of: Provider): ErrorText | null {
  const reason = REFUSALS.find((each) => each === error.params?.reason);
  if (!reason) return null;
  const title = t(`providers.remove.refused.${reason}.title`, { provider: providerName(of) });
  return { title, hint: hintOf(t, reason, error, of) };
}

/** A company sees how the account is used, and nothing any more once `of` is gone. */
export function endsReports(view: InstanceView, of: Provider): boolean {
  return companySees(of) && (view.managed === true || monitoredScope(view.status) !== null);
}

/** What stood in the way of a removal and what helps, in one line of text. */
export function removalErrorText(
  t: TFunction,
  error: ApiError,
  view: InstanceView,
  of: Provider,
): string {
  const language = currentLanguage();
  const { title, hint } = refusalText(t, error, of) ?? describeAccountError(error, view, language);
  return `${title}${language === 'en' ? '. ' : '。'}${hint}`;
}
