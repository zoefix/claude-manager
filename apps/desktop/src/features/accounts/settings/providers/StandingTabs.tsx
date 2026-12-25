import { type ReactNode, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { providerName } from '@/features/claudeChat/provider';
import type { InstanceView, Provider } from '@/ipc/types';
import { ProviderFace } from './ProviderFace';
import { ProviderTab, type ProviderTabProps, ProviderTabs } from './ProviderTabs';
import { useFreshSignIn, useProviderStanding } from './useProviderStanding';

/** Several agents of one account, each tab with how it stands, over the settings of the chosen one. */
export function StandingTabs({
  view,
  shown,
  onShow,
  children,
}: {
  view: InstanceView;
  shown: Provider;
  onShow: (provider: Provider) => void;
  /** The settings of one of them. */
  children: (provider: Provider) => ReactNode;
}) {
  const { t } = useTranslation();
  return (
    <ProviderTabs
      view={view}
      label={t('accountSettings.provider.list')}
      shown={shown}
      onShow={onShow}
      tab={StandingTab}
    >
      {(provider) => (
        <>
          <ProviderNews view={view} provider={provider} />
          {children(provider)}
        </>
      )}
    </ProviderTabs>
  );
}

function StandingTab(tab: ProviderTabProps) {
  const { t } = useTranslation();
  const { id: provider, view } = tab;
  useFreshSignIn(view, provider);
  const standing = useProviderStanding(view, provider);
  const detailId = useId();
  const name = providerName(provider);
  return (
    <ProviderTab
      tab={tab}
      label={t('accountSettings.provider.standing', { name, state: standing.state.text })}
      detailId={detailId}
    >
      <ProviderFace provider={provider} name={name} standing={standing} detailId={detailId} />
    </ProviderTab>
  );
}

/** How one stands as that changes: said, as its tab shows it. */
function ProviderNews({ view, provider }: { view: InstanceView; provider: Provider }) {
  const { t } = useTranslation();
  const { state } = useProviderStanding(view, provider);
  const name = providerName(provider);
  return (
    <p className="visually-hidden" role="status">
      {t('accountSettings.provider.standing', { name, state: state.text })}
    </p>
  );
}
