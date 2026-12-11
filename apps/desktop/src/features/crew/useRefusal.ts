import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { toApiError } from '@/ipc/errors';
import type { ApiError } from '@/ipc/types';
import { showToast } from '@/ui/Toast';

/** The daemon's `reason`s the page has words for (`crates/cm-daemon/src/crew`). */
const REASONS = [
  'name',
  'working',
  'secret',
  'decided',
  'paused',
  'nothing_to_land',
  'git',
  'answered',
  'worker_gone',
  'not_now',
  'queue_full',
  'archived',
  'command',
  'control',
  'crew_unreadable',
  'handed_in',
  'no_hand_in',
  'too_soon',
  'active',
  'unmerged',
  'ended',
  'not_a_command',
  'not_a_review',
  'needs_approval',
  'changed',
] as const;

export type RefusalReason = (typeof REASONS)[number];

/** `reason` when it is one the page has words for. */
export function knownReason(reason: unknown): RefusalReason | null {
  return REASONS.find((known) => known === reason) ?? null;
}

/** Why the daemon refused a change, when it is one the page has words for. */
export function refusalReason(error: ApiError): RefusalReason | null {
  return knownReason(error.params?.reason);
}

/** Says a refusal kindly; one the page has no words for is said as any error is. */
export function useRefusal() {
  const { t } = useTranslation();
  const showError = useErrorToast();
  return useCallback(
    (error: unknown) => {
      const reason = refusalReason(toApiError(error));
      if (!reason) {
        showError(error);
        return;
      }
      showToast({ title: t(`crew.refused.${reason}`), tone: 'warn' });
    },
    [showError, t],
  );
}
