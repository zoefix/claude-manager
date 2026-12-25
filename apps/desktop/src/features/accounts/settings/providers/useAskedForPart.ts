import { type RefObject, useEffect, useRef } from 'react';
import { buttonToStartAt } from '@/features/codexAccount/useKeptFocus';
import type { Provider } from '@/ipc/types';
import { useAskedForProvider } from '../../accountSettingsNavigation';
import type { ProviderPart } from '../../accountSettingsSections';

/**
 * For the element of one part of an agent's settings. Whoever came for that very part has it come
 * into view, and the keyboard at what is wrong there or to be done.
 */
export function useAskedForPart(
  provider: Provider,
  part: ProviderPart,
): RefObject<HTMLDivElement | null> {
  const ref = useRef<HTMLDivElement>(null);
  const asked = useAskedForProvider();
  const isAskedFor = asked?.provider === provider && asked.part === part;
  useEffect(() => {
    const element = ref.current;
    if (!isAskedFor || !element) return;
    element.scrollIntoView({ block: 'center' });
    const wrong = element.querySelector<HTMLElement>('[aria-invalid="true"]');
    (wrong ?? buttonToStartAt(element))?.focus({ preventScroll: true });
  }, [isAskedFor]);
  return ref;
}
