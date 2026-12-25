// Why a message did not go, when one of its pictures kept it back: which one, and what to do.
import type { TFunction } from 'i18next';
import type { ChatItem } from '../chatModel';

type Notice = Extract<ChatItem, { kind: 'notice' }>;

const REASONS = ['format', 'size', 'storage', 'gone'] as const;

/** Null for a notice that does not say why: from an older daemon, or for Claude. */
export function unsentImageWords(
  { params = {} }: Notice,
  name: string,
  t: TFunction,
): string | null {
  const reason = REASONS.find((known) => known === params.reason);
  if (!reason) return null;
  const { image: index = '', images: count = '' } = params;
  const which = Number(count) > 1 ? t('codex.chat.image.nth', { index, count }) : null;
  return t(`codex.chat.image.${reason}`, { name, which: which ?? t('codex.chat.image.only') });
}
