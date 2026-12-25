import { useQueryClient } from '@tanstack/react-query';
import { RefreshCw } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { providersOf } from '@/features/claudeChat/provider';
import { hasClaude } from '@/features/codexAccount/codexModel';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { HEALTH_TONES } from '@/features/proxies/ProxyStatus';
import { frontsOf, routeText } from '@/features/proxies/proxyRoute';
import { currentLanguage } from '@/i18n';
import { useDaemon } from '@/ipc/DaemonProvider';
import { adoptReport, checkProxy, isFailing, proxyStatusOf } from '@/ipc/proxyChecks';
import { useIsCheckingProxy, useProxies, useProxy, useProxyReport } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { StatusDot } from '@/ui/StatusDot';
import { Switch } from '@/ui/Switch';
import { useShowAccountSettingsSection } from '../accountSettingsNavigation';
import { isActive } from '../accountStatus';
import fields from '../fields.module.css';
import { describeAccountError, isAwaitingCompanyProxy, isProxyHidden } from '../hiddenProxy';
import { localeLabel } from '../LocaleField';
import { ManagedProxyName } from '../ManagedProxy';
import { ProxySelect } from '../ProxySelect';
import { awaitsTimezone, followsProxy } from '../proxyRegion';
import { timezoneLabel } from '../regionDefaults';
import { useAddProxy } from '../useAddProxy';
import { LanAccessGroup } from './LanAccessGroup';
import styles from './sections.module.css';
import { useInstanceUpdate } from './useInstanceUpdate';
import { usePendingInstancePatch } from './usePendingInstancePatch';

export function ConnectionSection({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const format = useFormat();
  const client = useDaemon();
  const queries = useQueryClient();
  const showError = useErrorToast();
  const update = useInstanceUpdate(view);
  // A proxy added from this menu is meant for this account, like any other pick from it.
  const agents = providersOf(view.instance);
  const addProxy = useAddProxy(agents, (next) => {
    adoptReport(queries, next, agents);
    update.apply({ proxyId: next });
  });
  const { id, proxyId, environment } = view.instance;
  const isHidden = isProxyHidden(view);
  // Nothing to test until the company sets a proxy.
  const isAwaiting = isAwaitingCompanyProxy(view);
  const proxy = useProxy(proxyId);
  const { data: proxies } = useProxies();
  const route = proxy && !isHidden ? routeText(frontsOf(proxy, proxies ?? [])) : '';
  const report = useProxyReport(proxyId);
  const testing = useIsCheckingProxy(proxyId);
  const showSection = useShowAccountSettingsSection();
  const pending = usePendingInstancePatch()(id);
  const following = pending.followProxyRegion ?? followsProxy(view.instance);
  const isAwaited = awaitsTimezone(view.instance);
  const followId = useId();

  const setFollowing = (follow: boolean) => {
    if (follow) update.apply({ followProxyRegion: true });
    // There is no time zone to keep yet: whoever stops following chooses one, which stops it.
    else if (isAwaited) showSection?.('linux', 'timezone');
    // Keeps the one shown: without it, an account from an older version gets its former one back.
    else update.apply({ followProxyRegion: false, timezone: environment.timezone });
  };

  const test = () => {
    if (!proxyId) return;
    checkProxy(client, queries, proxyId).catch((error: unknown) =>
      showError(error, { instanceId: id }),
    );
  };

  const { state, exit } = proxyStatusOf(view, report);
  const failing = isFailing(state);
  const testFailure = report?.error && isFailing(report.state) ? report.error : null;
  let healthText: string;
  if (!proxy && !isHidden) healthText = t('proxyHealth.noProxy');
  else if (testing) healthText = t('proxyHealth.checking');
  else if (failing && testFailure) {
    healthText = describeAccountError(testFailure, view, currentLanguage()).title;
  } else if (isHidden && exit?.exitIp && exit.latencyMs !== null) {
    healthText = exit.country
      ? t('proxyHealth.connectedManaged', {
          country: format.country(exit.country),
          latency: format.latency(exit.latencyMs),
        })
      : t('proxyHealth.connectedManagedNoCountry', { latency: format.latency(exit.latencyMs) });
  } else if (exit?.exitIp && exit.latencyMs !== null) {
    healthText = exit.country
      ? t('proxyHealth.connected', {
          ip: exit.exitIp,
          country: format.country(exit.country),
          latency: format.latency(exit.latencyMs),
        })
      : t('proxyHealth.connectedNoCountry', {
          ip: exit.exitIp,
          latency: format.latency(exit.latencyMs),
        });
  } else healthText = t(`proxyHealth.${state}`);
  const split =
    hasClaude(view) && exit?.isSplit && exit.country
      ? t(following ? 'accountSettings.proxySplitFollowed' : 'accountSettings.proxySplit', {
          country: format.country(exit.country),
        })
      : null;

  return (
    <div className={styles.section}>
      <SettingsGroup>
        {isHidden ? (
          <SettingsRow
            label={t('accountForm.proxy')}
            description={
              <>
                <span className={styles.descriptionPart}>{t('managedProxy.note')}</span>
                {view.managed && (
                  <span className={styles.descriptionPart}>{t('managedProxy.remote')}</span>
                )}
              </>
            }
          >
            <ManagedProxyName isMissing={isAwaiting} className={styles.managedProxy} />
          </SettingsRow>
        ) : (
          <SettingsRow
            label={t('accountForm.proxy')}
            description={
              isActive(view.status.state) ? t('accountSettings.proxyAppliesNow') : undefined
            }
          >
            <ProxySelect
              label={null}
              value={proxyId}
              instanceId={id}
              onChange={(next) => update.apply({ proxyId: next })}
              onAddProxy={addProxy.open}
              className={fields.control}
            />
          </SettingsRow>
        )}
        {route && (
          <SettingsRow label={t('proxies.front')}>
            <span className={styles.route}>{route}</span>
          </SettingsRow>
        )}
        {!isAwaiting && (
          <SettingsRow label={t('accountSettings.health')}>
            <span
              className={styles.state}
              data-tone={failing ? 'danger' : state === 'healthy' ? 'ok' : undefined}
            >
              <StatusDot tone={HEALTH_TONES[state]} />
              <span className={styles.stateText}>{healthText}</span>
            </span>
            <Button
              size="small"
              icon={<RefreshCw />}
              isPending={testing}
              isDisabled={!proxyId}
              onPress={test}
            >
              {t('accountSettings.testConnection')}
            </Button>
          </SettingsRow>
        )}
      </SettingsGroup>
      <SettingsGroup>
        <SettingsRow
          label={t('accountForm.followProxy')}
          descriptionId={followId}
          description={
            <>
              <span className={styles.descriptionPart}>
                {isAwaited
                  ? t('accountSettings.followProxyAwaited')
                  : t('accountSettings.followProxyCurrent', {
                      timezone: timezoneLabel(environment.timezone),
                      locale: localeLabel(environment.locale, format.locale),
                    })}
              </span>
              {/* Keeps the sentences apart when read out as one description. */}{' '}
              {split && <span className={styles.descriptionPart}>{split}</span>}{' '}
              {following && isActive(view.status.state) && (
                <span className={styles.descriptionPart}>
                  {t('accountSettings.followProxyWhileOpen')}
                </span>
              )}
            </>
          }
        >
          <Switch
            aria-label={t('accountForm.followProxy')}
            aria-describedby={followId}
            isSelected={following}
            onChange={setFollowing}
          />
        </SettingsRow>
      </SettingsGroup>
      <LanAccessGroup view={view} onChange={(lanAccess) => update.apply({ lanAccess })} />
      {update.error && <ErrorNotice error={update.error} instanceId={id} />}
      {addProxy.editor}
    </div>
  );
}
