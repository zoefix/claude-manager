// Who verifies a task 駕駛員 starts (docs/crew-board.md〈驗證員〉): the card it named in its
// `verify`, the project's default, or none and why, as `start` asked and as each task's row of
// its answer says in `verification` (cm-proto `CrewVerification`).
import type { TFunction } from 'i18next';
import type { VerifySkip } from '@/features/crew/verify/fields';
import { nestQuotes, wrapperIn } from '@/lib/quotes';

export type StartVerify =
  | { kind: 'by'; name: string; isDefault: boolean }
  /** `reason` null: not said why. */
  | { kind: 'none'; reason: VerifySkip | null };

const REASONS: readonly VerifySkip[] = ['declined', 'review', 'no_branch', 'no_verifier'];

type Fields = Record<string, unknown>;

function record(value: unknown): Fields | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Fields)
    : null;
}

const MAX_NAME = 60;

function name(value: unknown): string {
  return typeof value === 'string' ? value.trim().slice(0, MAX_NAME) : '';
}

function reason(value: unknown): VerifySkip | null {
  return REASONS.find((one) => one === value) ?? null;
}

/** What `verify` asked: a card's name, or `false` for none. */
function asked(value: unknown): StartVerify | null {
  if (value === false) return { kind: 'none', reason: 'declined' };
  const by = name(value);
  return by ? { kind: 'by', name: by, isDefault: false } : null;
}

/** What a task's `verification` says of who verifies it. */
function answered(value: unknown): StartVerify | null {
  const fields = record(value);
  if (!fields) return null;
  if (fields.state === 'skipped') return { kind: 'none', reason: reason(fields.skip) };
  const by = name(fields.memberName);
  return by ? { kind: 'by', name: by, isDefault: fields.chosen === 'default' } : null;
}

/**
 * Who verifies one task of a `start` call: what its row of the answer says, else what was asked
 * of it in its own `verify`; null where neither says.
 */
export function startVerify(fields: Fields | null, answer: Fields | undefined): StartVerify | null {
  return (
    answered(answer?.verification ?? record(answer?.task)?.verification) ?? asked(fields?.verify)
  );
}

const same = (one: StartVerify, other: StartVerify) =>
  one.kind === 'by'
    ? other.kind === 'by' && other.name === one.name && other.isDefault === one.isDefault
    : other.kind === 'none' && other.reason === one.reason;

const reasonWords = (skip: VerifySkip, t: TFunction) => t(`crew.verify.none.${skip}`);

/**
 * Who verifies the tasks a `start` card shows, in a line each: one for all when they share it,
 * else one per task that says.
 */
export function startVerifyLines(
  tasks: readonly { title: string; verify: StartVerify | null }[],
  t: TFunction,
  hasVerifiers: boolean,
): string[] {
  // Where no card verifies, that nobody named one is no news.
  const isSaid = (verify: StartVerify | null): verify is StartVerify =>
    verify !== null && (hasVerifiers || verify.kind !== 'none' || verify.reason !== 'no_verifier');
  const told = tasks.filter((task): task is { title: string; verify: StartVerify } =>
    isSaid(task.verify),
  );
  const [first] = told;
  if (!first) return [];
  if (told.length === tasks.length && told.every((task) => same(task.verify, first.verify))) {
    const { verify } = first;
    if (verify.kind === 'by') {
      return [
        t(verify.isDefault ? 'crew.verify.call.oneDefault' : 'crew.verify.call.one', {
          name: verify.name,
        }),
      ];
    }
    return [
      verify.reason
        ? t('crew.verify.noneLine', { reason: reasonWords(verify.reason, t) })
        : t('crew.verify.call.noneBare'),
    ];
  }
  const wrapper = wrapperIn(t('crew.verify.call.each', { title: '', name: '' }));
  return told.map(({ title, verify }) => {
    const quoted = nestQuotes(title, wrapper);
    if (verify.kind === 'by')
      return t('crew.verify.call.each', { title: quoted, name: verify.name });
    return verify.reason
      ? t('crew.verify.call.eachNone', { title: quoted, reason: reasonWords(verify.reason, t) })
      : t('crew.verify.call.eachNoneBare', { title: quoted });
  });
}
