import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { ErrorActionId } from '@/features/errors/errorActions';
import { useErrorActionResolver } from '@/features/errors/useErrorActions';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useDaemonEvents } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { DeliveryUpdate, InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { showToast } from '@/ui/Toast';
import { commandWords } from '../accountCommands';
import { deliveryName } from './deliveryName';

/**
 * Fixes worth a button when a delivery fails. It is retried on its own, so there is no
 * 「重試」; only what the person can change helps: room on the disk.
 */
const DELIVERY_FIXES: ReadonlySet<ErrorActionId> = new Set(['openStorageSettings']);

/**
 * A quiet word when an account copy from the company is in, or why it isn't. A failure is
 * retried at a later check, so the same failure of the same copy is told only once.
 */
export function useDeliveryToasts(): void {
  const { t } = useTranslation();
  const format = useFormat();
  const navigate = useNavigate();
  const queries = useQueryClient();
  const resolve = useErrorActionResolver();
  const told = useRef(new Set<string>());

  const findAccount = (update: DeliveryUpdate) =>
    queries
      .getQueryData<InstanceView[]>(queryKeys.instances)
      ?.find((view) => view.instance.id === update.instance);

  const imported = (update: DeliveryUpdate) => {
    const view = findAccount(update);
    const name =
      update.accountName ??
      view?.instance.name ??
      deliveryName(update.fileName) ??
      t('delivery.unnamed');
    showToast({
      title: t('delivery.imported', { name }),
      description: view
        ? t('delivery.importedCommand', commandWords(view, format.list))
        : undefined,
      tone: 'success',
      action: update.instance
        ? {
            label: t('delivery.open'),
            onAction: () => {
              // The account may have arrived after the toast; look again when asked.
              const slot = findAccount(update)?.instance.slot;
              void (slot === undefined
                ? navigate({ to: '/accounts' })
                : navigate({ to: '/accounts/$slot', params: { slot } }));
            },
          }
        : undefined,
    });
  };

  const failed = (update: DeliveryUpdate) => {
    const name = deliveryName(update.fileName);
    const title = name ? t('delivery.failedNamed', { name }) : t('delivery.failed');
    const language = currentLanguage();
    const stop = language === 'en' ? '. ' : '。';
    const why = update.error ? describeError(update.error, language).title : null;
    const fix = update.error
      ? resolve(update.error).find((action) => DELIVERY_FIXES.has(action.id))
      : undefined;
    showToast({
      title,
      description: why ? `${why}${stop}${t('delivery.retryLater')}` : t('delivery.retryLater'),
      tone: 'warn',
      action: fix ? { label: fix.label, onAction: fix.onPress } : undefined,
    });
  };

  useDaemonEvents((event) => {
    if (event.event !== 'delivery.changed') return;
    const update = event.data;
    if (update.state !== 'imported' && update.state !== 'failed') return;
    const key = `${update.id}:${update.state}:${update.error?.code ?? ''}`;
    if (told.current.has(key)) return;
    told.current.add(key);
    if (update.state === 'imported') imported(update);
    else failed(update);
  });
}
