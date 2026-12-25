import type { ComponentProps, ComponentType, ReactNode } from 'react';
import { Tab, TabList, TabPanel, Tabs } from 'react-aria-components';
import { providerName, providersOf } from '@/features/claudeChat/provider';
import type { InstanceView, Provider } from '@/ipc/types';
import { SettingsGroup } from '@/ui/SettingsGroup';
import { ProviderLight } from './ProviderLight';
import styles from './ProviderTabs.module.css';

export interface ProviderTabProps {
  id: Provider;
  view: InstanceView;
  isShown: boolean;
  /** Said outright, as not every screen reader counts the tabs itself. */
  place: { 'aria-posinset': number; 'aria-setsize': number };
}

/**
 * Several agents of one account, side by side on top of a card, which holds what is of the chosen
 * one: the same wherever something is set for each of them.
 */
export function ProviderTabs({
  view,
  label,
  shown,
  onShow,
  tab: OneTab,
  children,
}: {
  view: InstanceView;
  /** What is chosen between, for those who hear the screen. */
  label: string;
  shown: Provider;
  onShow: (provider: Provider) => void;
  /** Draws a `ProviderTab`, with what there is to say of that one here. */
  tab: ComponentType<ProviderTabProps>;
  /** What is of one of them. */
  children: (provider: Provider) => ReactNode;
}) {
  const providers = providersOf(view.instance);
  return (
    <Tabs selectedKey={shown} onSelectionChange={(key) => onShow(key as Provider)}>
      <SettingsGroup>
        <TabList aria-label={label} className={styles.tabs}>
          {providers.map((provider, index) => (
            <OneTab
              key={provider}
              id={provider}
              view={view}
              isShown={provider === shown}
              place={{ 'aria-posinset': index + 1, 'aria-setsize': providers.length }}
            />
          ))}
        </TabList>
        {providers.map((provider) => (
          <TabPanel key={provider} id={provider} className={styles.panel}>
            <h2 className="visually-hidden">{providerName(provider)}</h2>
            {children(provider)}
          </TabPanel>
        ))}
      </SettingsGroup>
    </Tabs>
  );
}

/** One of them, lit in its color while the card holds what is its own. */
export function ProviderTab({
  tab: { id, isShown, place },
  label,
  detailId,
  children,
}: {
  tab: ProviderTabProps;
  /** Its name, and how it stands. */
  label: string;
  /** What else there is to say of it. */
  detailId?: string;
  children: ReactNode;
}) {
  return (
    <Tab
      id={id}
      aria-label={label}
      aria-describedby={detailId}
      className={styles.tab}
      // A `div` it is: only a tab with an address is a link.
      render={(props) => <div {...(props as ComponentProps<'div'>)} {...place} />}
    >
      <ProviderLight provider={id} isOn={isShown} />
      {children}
    </Tab>
  );
}
