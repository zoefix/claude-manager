import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { commandOf } from '@/features/accounts/accountStatus';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { toLanguage } from '@/i18n';
import { useInstances } from '@/ipc/queries';
import type { InstanceState } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';

/** Announces only the moments that matter for an account: ready, stopped, failed. */
export function useStatusAnnouncements(): void {
  const { t, i18n } = useTranslation();
  const { data: instances } = useInstances();
  const previous = useRef<Map<string, InstanceState['kind']> | null>(null);

  useEffect(() => {
    if (!instances) return;
    const before = previous.current;
    previous.current = new Map(instances.map((view) => [view.instance.id, view.status.state.kind]));
    if (!before) return;
    for (const view of instances) {
      const was = before.get(view.instance.id);
      const { state } = view.status;
      if (!was || was === state.kind) continue;
      const name = view.instance.name;
      if (state.kind === 'running' && was === 'starting') {
        announce(t('status.announceReady', { command: commandOf(view) }));
      } else if (state.kind === 'stopped' && (was === 'stopping' || was === 'running')) {
        announce(t('status.announceStopped', { name }));
      } else if (state.kind === 'failed') {
        const reason = describeAccountError(state.error, view, toLanguage(i18n.language)).title;
        announce(t('status.announceFailed', { name, reason }));
      }
    }
  }, [instances, t, i18n.language]);
}
