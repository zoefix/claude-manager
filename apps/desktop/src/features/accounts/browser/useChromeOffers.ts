import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { openAccountBrowser } from '@/ipc/browser';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor } from '@/ipc/desktopApp';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceId } from '@/ipc/types';
import { showToast, toastQueue } from '@/ui/Toast';

const NONE: InstanceId[] = [];

/** As long as the daemon keeps such a page waiting for Chrome. */
const OFFER_MS = 5 * 60 * 1000;

/**
 * A program in an account's Linux asked for a web page while the account's Chrome is closed:
 * nothing opens by itself, so one word per account offers to open Chrome, which then shows the
 * page. The word goes once Chrome opens, after as long as the daemon keeps such a page, or when
 * the person puts it away. Nobody tells of a page that a sign-in took back as it ended.
 */
export function useChromeOffers(): void {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const cache = useQueryClient();
  const showError = useErrorToast();
  const { data: instances } = useInstances();
  const { data: offers = NONE } = useQuery({
    queryKey: queryKeys.chromeOffers,
    queryFn: () => NONE,
    // Only the snapshot and `desktop.wanted` say; there is nothing to ask for.
    enabled: false,
  });
  const shown = useRef(new Map<InstanceId, string>());
  const latest = useRef({ client, showError });
  latest.current = { client, showError };

  useEffect(() => {
    const forget = (instance: InstanceId) =>
      cache.setQueryData<InstanceId[]>(queryKeys.chromeOffers, (list) =>
        list?.filter((each) => each !== instance),
      );
    const stop = desktopAppFor(host).onStatus((status) => {
      if (status.app !== 'chrome' || status.phase === 'closed' || status.phase === 'failed') return;
      forget(status.instance);
    });
    return () => {
      stop();
      const keys = [...shown.current.values()];
      shown.current.clear();
      for (const key of keys) toastQueue.close(key);
    };
  }, [host, cache]);

  useEffect(() => {
    const wanted = new Set(offers);
    for (const [instance, key] of shown.current) {
      if (wanted.has(instance)) continue;
      shown.current.delete(instance);
      toastQueue.close(key);
    }
    for (const instance of offers) {
      if (shown.current.has(instance)) continue;
      const view = instances?.find((each) => each.instance.id === instance);
      if (!view) continue;
      const key = showToast(
        {
          title: t('browser.guest.offer.title', { name: view.instance.name }),
          description: t('browser.guest.offer.hint'),
          action: {
            label: t('browser.guest.open'),
            onAction: () => {
              const { client: daemon, showError: say } = latest.current;
              // As the account's browser button does: Chrome opens, and the page goes to it.
              openAccountBrowser(daemon, instance).catch((error: unknown) =>
                say(error, { instanceId: instance }),
              );
            },
          },
        },
        {
          timeout: OFFER_MS,
          onClose: () => {
            if (shown.current.get(instance) !== key) return;
            shown.current.delete(instance);
            cache.setQueryData<InstanceId[]>(queryKeys.chromeOffers, (list) =>
              list?.filter((each) => each !== instance),
            );
          },
        },
      );
      shown.current.set(instance, key);
    }
  }, [offers, instances, cache, t]);
}
