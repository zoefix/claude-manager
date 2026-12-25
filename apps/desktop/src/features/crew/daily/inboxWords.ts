import type { TFunction } from 'i18next';
import type { CrewInboxItem, CrewInboxKind } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { fullName } from '../model/words';

/** Kinds whose sentence names the member; without a name, "a member" is said instead. */
const NAMED: ReadonlySet<CrewInboxKind> = new Set(['question', 'approval']);
/** Those about what keeps it from working, which say whose agent it is too. */
const TROUBLES: ReadonlySet<CrewInboxKind> = new Set(['sign_in', 'authorize', 'org_settings']);

/** What one thing waits for, in a sentence of its own. */
export function inboxWords(
  t: TFunction,
  { kind, worker, folder }: Pick<CrewInboxItem, 'kind' | 'worker' | 'folder'>,
): string {
  const named = (name: string | undefined) => spacedName(name ?? t('crewPanels.inbox.aMember'));
  if (kind === 'thread') return t('crew.board.inbox.waits');
  if (kind === 'folder') {
    const path = folder ? baseName(folder.path) : '';
    return tightenPunctuation(
      t('crewPanels.inbox.folder', { name: named(folder?.name), folder: path }),
    );
  }
  if (NAMED.has(kind) || TROUBLES.has(kind)) {
    const name = worker && TROUBLES.has(kind) ? fullName(t, worker) : worker?.name;
    return tightenPunctuation(t(`crewPanels.inbox.${kind}`, { name: named(name) }));
  }
  return t(`crewPanels.inbox.${kind}`);
}
