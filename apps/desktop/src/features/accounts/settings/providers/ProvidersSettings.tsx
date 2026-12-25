import {
  type ComponentType,
  type ReactNode,
  useCallback,
  useEffect,
  useRef,
  useState,
} from 'react';
import { RemoveProviderDialog } from '@/features/accounts/providers/RemoveProviderDialog';
import { PROVIDERS, providersOf } from '@/features/claudeChat/provider';
import { CodexSettingsGroup } from '@/features/codexAccount/CodexSettingsGroup';
import { isLost } from '@/features/codexAccount/useKeptFocus';
import type { InstanceView, Provider } from '@/ipc/types';
import { AddProviders } from './AddProviders';
import { ClaudeSettings } from './ClaudeSettings';
import { ProviderCard } from './ProviderCard';
import { ProviderMore } from './ProviderMore';
import styles from './ProvidersSettings.module.css';
import type { ProviderSettingsProps } from './providerSettings';
import { StandingTabs } from './StandingTabs';
import { useShownProvider } from './useShownProvider';

const SETTINGS: Record<Provider, ComponentType<ProviderSettingsProps>> = {
  claude: ClaudeSettings,
  codex: CodexSettingsGroup,
};

/**
 * The agents of an account, one card for them all: an only one under its own head, several as
 * tabs. Below what the page has for all of them (`children`) is the line that adds one more.
 */
export function ProvidersSettings({
  view,
  children,
}: {
  view: InstanceView;
  children?: ReactNode;
}) {
  const providers = providersOf(view.instance);
  const { shown, choose } = useShownProvider(view);
  const [removing, setRemoving] = useState<Provider | null>(null);
  const [added, setAdded] = useState<Provider | null>(null);
  const card = useRef<HTMLDivElement>(null);

  // The button that added it is gone, and its tab, which comes a moment after, may be out of sight.
  const isThere = added !== null && providers.includes(added);
  useEffect(() => {
    if (!isThere) return;
    const frame = requestAnimationFrame(() => {
      setAdded(null);
      const isCalm = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
      card.current?.scrollIntoView?.({ block: 'start', behavior: isCalm ? 'auto' : 'smooth' });
      card.current
        ?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')
        ?.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frame);
  }, [isThere]);

  // With one that was taken out went the menu it was asked for in: the keyboard goes on at the one
  // now in its place, whether the window that asked closes before that or after.
  const focusMenu = useCallback(
    () =>
      card.current
        ?.querySelector<HTMLElement>('header [aria-haspopup]')
        ?.focus({ preventScroll: true }),
    [],
  );
  const count = providers.length;
  const before = useRef(count);
  useEffect(() => {
    if (count < before.current && isLost(document.activeElement)) focusMenu();
    before.current = count;
  }, [count, focusMenu]);

  const menuOf = (provider: Provider) => (
    <ProviderMore view={view} provider={provider} onRemove={() => setRemoving(provider)} />
  );
  return (
    <>
      <div ref={card} className={styles.card}>
        {providers.length > 1 ? (
          <StandingTabs view={view} shown={shown} onShow={choose}>
            {(provider) => {
              const Settings = SETTINGS[provider];
              return <Settings view={view} head={null} action={menuOf(provider)} />;
            }}
          </StandingTabs>
        ) : (
          <ProviderCard key={shown} view={view} provider={shown} action={menuOf(shown)}>
            {(head) => {
              const Settings = SETTINGS[shown];
              return <Settings view={view} head={head} />;
            }}
          </ProviderCard>
        )}
      </div>
      {children}
      <AddProviders
        view={view}
        onAdded={(provider) => {
          choose(provider);
          setAdded(provider);
        }}
      />
      {/* Always there: each goes on with a removal that was asked for while its window is closed. */}
      {PROVIDERS.map((provider) => (
        <RemoveProviderDialog
          key={provider}
          view={view}
          provider={provider}
          isOpen={removing === provider}
          onOpenChange={(isOpen) => setRemoving(isOpen ? provider : null)}
          onGone={() => {
            if (!providers.includes(provider)) focusMenu();
          }}
        />
      ))}
    </>
  );
}
