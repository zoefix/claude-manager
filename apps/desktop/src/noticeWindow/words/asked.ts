import type { TFunction } from 'i18next';
import { cardWords } from '@/features/claudeChat/permission/ownLines';
import type { DeskNotice } from '@/ipc/types';

/**
 * Gives what stands on a question's card as the person reads it: where the daemon itself asks, in
 * their language, and an answer still goes by the words it came with.
 */
export function readAs({ body }: DeskNotice, t: TFunction): (text: string) => string {
  const lines = body.kind === 'question' ? (body.words ?? []) : [];
  return (text) => cardWords(text, lines, t);
}
