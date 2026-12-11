// Why the daemon turned down something done on the board, in the board's words; anything else as
// the page says any refusal. The daemon names the field and why (`crew/threads/post.rs`,
// `crew/directory/validate.rs`); what the board's state does not allow now is `not_now`.
import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { toApiError } from '@/ipc/errors';
import { showToast } from '@/ui/Toast';
import { useRefusal } from '../useRefusal';

export type BoardRefusal =
  | 'noQuestion'
  | 'missingTo'
  | 'missingThread'
  | 'unknownTo'
  | 'unknownThread'
  | 'tooMany'
  | 'noOwner'
  | 'ambiguous'
  | 'all'
  | 'tooLong'
  | 'empty';

/** The board's words for a refusal; null for one said as any other is. */
export function boardRefusal(params: Record<string, unknown> | undefined): BoardRefusal | null {
  const field = params?.field;
  switch (params?.reason) {
    case 'no_question':
      return 'noQuestion';
    case 'missing':
      return field === 'to' ? 'missingTo' : field === 'thread' ? 'missingThread' : null;
    case 'unknown':
      return field === 'to' ? 'unknownTo' : field === 'thread' ? 'unknownThread' : null;
    case 'too_many':
      return field === 'to' ? 'tooMany' : null;
    case 'no_owner':
      return 'noOwner';
    case 'ambiguous':
      return 'ambiguous';
    case 'all':
      return 'all';
    case 'too_long':
      return field === 'text' ? 'tooLong' : null;
    case 'empty':
      return field === 'text' ? 'empty' : null;
    default:
      return null;
  }
}

export function useBoardRefusal() {
  const { t } = useTranslation();
  const refuse = useRefusal();
  return useCallback(
    (error: unknown) => {
      const words = boardRefusal(toApiError(error).params);
      if (words) showToast({ title: t(`crew.board.refused.${words}`), tone: 'warn' });
      else refuse(error);
    },
    [refuse, t],
  );
}
