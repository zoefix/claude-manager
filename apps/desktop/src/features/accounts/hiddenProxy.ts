import { i18n } from '@/i18n';
import { describeError, type ErrorText, isProxyNotStored } from '@/i18n/errorText';
import type { ApiError, ErrorCode, InstanceView, Language } from '@/ipc/types';

/**
 * Whether the company manages the account's proxy, as it does once the account's Claude seat is
 * on its monitoring list. Only the company changes it, and nothing of it but how it does is
 * shown: `instance.proxyId` names a proxy missing from the proxy list, or is null until the
 * company sets one.
 */
export function isProxyHidden(view: Pick<InstanceView, 'proxyHidden'> | null | undefined): boolean {
  return view?.proxyHidden === true;
}

/** An account whose proxy the company manages, before the company set one. */
export function isAwaitingCompanyProxy(view: InstanceView): boolean {
  return isProxyHidden(view) && view.instance.proxyId === null;
}

/** Problems of the proxy itself, whose usual fixes are in settings the person can't see. */
const PROXY_PROBLEMS: ReadonlySet<ErrorCode> = new Set<ErrorCode>([
  'proxy_unreachable',
  'proxy_auth_failed',
  'proxy_rejected',
  'proxy_timeout',
  'proxy_front_unreachable',
  'proxy_exit_unreachable',
  'proxy_exit_no_internet',
]);

/**
 * The catalog's text for an error about an account. About a proxy the company manages, it names
 * the company proxy, never what the daemon called it, and points to the administrator instead.
 */
export function describeAccountError(
  error: ApiError,
  view: Pick<InstanceView, 'proxyHidden'> | null | undefined,
  language: Language,
): ErrorText {
  if (!isProxyHidden(view)) return describeError(error, language);
  const t = i18n.getFixedT(language);
  // The person can't pick a proxy the company has yet to set.
  if (error.code === 'proxy_not_set') {
    return { title: describeError(error, language).title, hint: t('managedProxy.notSetHint') };
  }
  const named = { ...error, params: { ...error.params, proxy: t('managedProxy.name') } };
  // Choosing the time zone is up to the person, whoever manages the proxy.
  if (error.code === 'proxy_location_unknown') return describeError(named, language);
  if (!PROXY_PROBLEMS.has(error.code) && !isProxyNotStored(error)) {
    return describeError(error, language);
  }
  return { title: describeError(named, language).title, hint: t('managedProxy.problemHint') };
}
