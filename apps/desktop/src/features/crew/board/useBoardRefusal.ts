// Why the daemon turned down something done on the board, in the board's words; anything else as
// the page says any refusal.
import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { toApiError } from '@/ipc/errors';
import { showToast } from '@/ui/Toast';
import { useRefusal } from '../useRefusal';

const REASONS = ['to', 'too_long', 'empty', 'kind', 'thread', 'closed', 'paths'] as const;

export function useBoardRefusal() {
  const { t } = useTranslation();
  const refuse = useRefusal();
  return useCallback(
    (error: unknown) => {
      const reason = REASONS.find((known) => known === toApiError(error).params?.reason);
      if (reason) showToast({ title: t(`crew.board.refused.${reason}`), tone: 'warn' });
      else refuse(error);
    },
    [refuse, t],
  );
}
