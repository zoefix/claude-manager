// What comes with a merge: what stayed behind, that the task goes on, why it did not merge, why a
// closed task's worktree stays. The daemon says it in its own words (`crew/git`,
// `crew/actions/close.rs`), which 駕駛員 reads too; those known here read in the person's language,
// any other as it came. `mergeNotes.json` has each as it is said, which the tests of both ends
// hold to.
import type { TFunction } from 'i18next';

const SECRETS =
  /^new files that look like secrets \((.+?)(?: and (\d+) more)?\) were not committed; they are in its worktree/;
/** What else stayed is said in the same breath, in the daemon's words alone. */
const AND_REPOSITORIES = ') and folders that are git repositories of their own (';
const COMMITTED = /^it had changes that were not committed: they are committed on (\S+), which/;
const UNMERGED = /^(\S+) has commits that were not merged; it stays/;

/** Said whole, each always the same. */
const WHOLE = {
  'a message came for it meanwhile: it goes on with that': 'goesOn',
  'its worktree is kept, as asked': 'keptAsked',
  'its worktree is locked (git worktree lock); it stays': 'locked',
  'all work is paused; nothing merges until it is resumed': 'paused',
  'its verifier has not given its verdict yet: wait for it, or close the verification review to merge without it':
    'verifying',
  'Claude Manager is closing; nothing merges now': 'closing',
  "it is handed in to the project's queue already; wait for the queue, or withdraw it":
    'handedAlready',
  'the project asks before handing in: it waits for the person, who sees the hand-in command and hands it in from the app. Do not merge it again; tell the person it is ready':
    'asksFirst',
} as const;

const isWhole = (reason: string): reason is keyof typeof WHOLE => Object.hasOwn(WHOLE, reason);

export function mergeNote(reason: string, t: TFunction): string {
  const secrets = SECRETS.exec(reason);
  if (secrets && !reason.includes(AND_REPOSITORIES)) {
    return t('crew.merge.note.secrets', {
      files: (secrets[1] ?? '').split(', ').join(t('chat.tools.join')),
      more: Number(secrets[2] ?? 0),
    });
  }
  const committed = COMMITTED.exec(reason);
  if (committed) return t('crew.merge.note.committed', { branch: committed[1] });
  const unmerged = UNMERGED.exec(reason);
  if (unmerged) return t('crew.merge.note.unmerged', { branch: unmerged[1] });
  return isWhole(reason) ? t(`crew.merge.note.${WHOLE[reason]}`) : reason;
}
