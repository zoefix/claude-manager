import { commandOf } from '@/features/accounts/accountStatus';
import type { Methods } from '../methods';
import type {
  ChatRef,
  ConversationLabel,
  ConversationLabels,
  ConversationSyncProblem,
  ConversationSyncStatus,
  InstanceId,
  OpenConversation,
} from '../types';
import { forgetIndexed, hasForks, SAMPLE_PINS } from './conversationIndex';
import { ids } from './fixtures';
import type { MockRuntime } from './runtime';
import { mockSessionId } from './scripts/chatHistory';

type Handlers = {
  [M in
    | 'conversations.inUse'
    | 'conversations.origins'
    | 'conversations.status'
    | 'conversations.labels'
    | 'conversations.rename'
    | 'conversations.pin'
    | 'conversations.delete']: (params: Methods[M]['params']) => Methods[M]['result'];
};

const SESSION_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const MAX_TITLE = 200;
// Any control character, a line break included, as the daemon's `char::is_control`.
// biome-ignore lint/suspicious/noControlCharactersInRegex: matching them is the point
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;

/** What the daemon keeps of each account's conversations: in pin order, then the others. */
interface LabelEntry extends ConversationLabel {
  pinnedAt: number | null;
}

const LABELS = new WeakMap<MockRuntime, Map<InstanceId, LabelEntry[]>>();

function labelsOf(runtime: MockRuntime, instance: InstanceId): LabelEntry[] {
  const accounts = LABELS.get(runtime) ?? new Map<InstanceId, LabelEntry[]>();
  LABELS.set(runtime, accounts);
  // The sample list starts with a few conversations pinned.
  const found =
    accounts.get(instance) ??
    (runtime.options.sampleConversations === false ? [] : (SAMPLE_PINS[instance] ?? [])).map(
      (session, index) => ({
        session,
        pinned: true,
        pinnedAt: index + 1,
      }),
    );
  accounts.set(instance, found);
  return found;
}

/** Whether the person named or pinned the conversation. */
export function isLabelled(runtime: MockRuntime, chat: ChatRef | null): boolean {
  return (
    chat !== null && labelsOf(runtime, chat.instance).some((one) => one.session === chat.session)
  );
}

/** The title the person gave the conversation. */
export function titleGiven(
  runtime: MockRuntime,
  { instance, session }: ChatRef,
): string | undefined {
  return labelsOf(runtime, instance).find((one) => one.session === session)?.title;
}

function viewOf(runtime: MockRuntime, instance: InstanceId): ConversationLabels {
  const entries = [...labelsOf(runtime, instance)].sort((a, b) => {
    if (a.pinnedAt !== null && b.pinnedAt !== null) return a.pinnedAt - b.pinnedAt;
    if (a.pinnedAt !== null) return -1;
    if (b.pinnedAt !== null) return 1;
    return a.session.localeCompare(b.session);
  });
  return {
    instance,
    labels: entries.map(({ session, title, pinned }) => ({
      session,
      ...(title ? { title } : {}),
      pinned,
    })),
  };
}

/** Changes one conversation's label as the daemon does and tells every window. */
function changeLabel(
  runtime: MockRuntime,
  instance: InstanceId,
  session: string,
  change: (entry: LabelEntry) => LabelEntry,
): ConversationLabels {
  const entries = labelsOf(runtime, instance);
  const at = entries.findIndex((entry) => entry.session === session);
  const before = entries[at] ?? { session, pinned: false, pinnedAt: null };
  const after = change(before);
  const isEmpty = !after.title && !after.pinned;
  if (at >= 0) entries.splice(at, 1);
  if (!isEmpty) entries.push(after);
  const labels = viewOf(runtime, instance);
  runtime.emit({ event: 'conversations.labels', data: structuredClone(labels) });
  return labels;
}

export function checkedSession(runtime: MockRuntime, session: string): string {
  if (!SESSION_ID.test(session)) {
    runtime.fail('invalid_request', 'not a conversation id', { session: 'invalid' });
  }
  return session;
}

function checkedTitle(runtime: MockRuntime, title: string | null | undefined): string | null {
  const trimmed = title?.trim() ?? '';
  if (trimmed === '') return null;
  if ([...trimmed].length > MAX_TITLE) {
    runtime.fail('invalid_request', 'the title is too long', { title: 'tooLong' });
  }
  if (CONTROL.test(trimmed)) {
    runtime.fail('invalid_request', 'the title has control characters', { title: 'invalid' });
  }
  return trimmed;
}

/** What the daemon would say about each problem, in its plain English. */
const PROBLEM_TEXT: Record<ConversationSyncProblem, string> = {
  folderUnavailable:
    'The conversation folder on this computer can’t be used, so this account uses only its own conversations for now: the folder cannot be opened: Permission denied (os error 13)',
  notMounted:
    'The sandbox could not mount the shared conversations, so this account uses only its own conversations for now: invalid mount result: cm: shared folder conversations is not available',
  migrationIncomplete:
    '3 items of the conversations this account kept in its own sandbox could not be moved in. Claude Manager tries again the next time the sandbox starts.',
};

/** Problems the development page put on accounts, per mock. */
const PROBLEMS = new WeakMap<MockRuntime, Map<InstanceId, ConversationSyncProblem>>();

/** Gives the account's conversation sync a problem, or takes it away with `null`. */
export function setConversationSyncProblem(
  runtime: MockRuntime,
  instance: InstanceId,
  problem: ConversationSyncProblem | null,
) {
  const problems = PROBLEMS.get(runtime) ?? new Map<InstanceId, ConversationSyncProblem>();
  PROBLEMS.set(runtime, problems);
  if (problem) problems.set(instance, problem);
  else problems.delete(instance);
}

/** The sample folders it may use that are in place, and one project of its own. */
function projectsOf(runtime: MockRuntime, instance: InstanceId): number {
  const shared = runtime.state.folders.filter(
    (folder) => folder.state === 'ok' && folder.instances.includes(instance),
  );
  return shared.length + 1;
}

function syncStatus(runtime: MockRuntime, instance: InstanceId): ConversationSyncStatus {
  const entry = runtime.state.instances.find((item) => item.instance.id === instance);
  const quiet = { instance, projects: null, error: null, problem: null };
  if (!runtime.state.preferences.conversationSync || !entry?.instance.syncHostSessions) {
    return { ...quiet, state: 'off' };
  }
  if (entry.status.state.kind !== 'running') return { ...quiet, state: 'stopped' };
  const problem = PROBLEMS.get(runtime)?.get(instance) ?? null;
  if (problem && problem !== 'migrationIncomplete') {
    return { ...quiet, state: 'failed', problem, error: PROBLEM_TEXT[problem] };
  }
  return {
    instance,
    state: 'syncing',
    projects: projectsOf(runtime, instance),
    problem,
    error: problem && PROBLEM_TEXT[problem],
  };
}

/** Past sessions of the sample folder that an account started; the rest began on this computer. */
const STARTED_BY: ReadonlyMap<string, InstanceId> = new Map([
  [mockSessionId(1), ids.work],
  [mockSessionId(2), ids.personal],
  [mockSessionId(4), ids.work],
  [mockSessionId(5), ids.research],
  [mockSessionId(6), ids.work],
  [mockSessionId(8), ids.clientA],
  [mockSessionId(9), ids.work],
]);

/** Where sample sessions are open: Personal is replying in one, this computer has another. */
const OPEN: ReadonlyMap<string, OpenConversation> = new Map([
  [mockSessionId(2), { instance: ids.personal, busy: true }],
  [mockSessionId(3), { busy: false }],
]);

/** What each account's Claude Desktop took up in the preview, by session. */
const IN_DESKTOP = new WeakMap<MockRuntime, Map<string, InstanceId>>();

/** The account's Claude Desktop has the conversation open from now on. */
export function takenByDesktop(runtime: MockRuntime, instance: InstanceId, session: string): void {
  const taken = IN_DESKTOP.get(runtime) ?? new Map<string, InstanceId>();
  IN_DESKTOP.set(runtime, taken);
  taken.set(session, instance);
}

/** The account's Claude Desktop quit, and everything it had open with it. */
export function desktopLetGo(runtime: MockRuntime, instance: InstanceId): void {
  const taken = IN_DESKTOP.get(runtime);
  for (const [session, holder] of taken ?? []) if (holder === instance) taken?.delete(session);
}

/** Where the conversation is open right now, if anywhere. */
export function openPlaceOf(runtime: MockRuntime, session: string): OpenConversation | null {
  const holder = IN_DESKTOP.get(runtime)?.get(session);
  if (holder) return { instance: holder, busy: false, desktop: true };
  const open = OPEN.get(session);
  // Only a running account can have it open; this computer always can.
  if (open?.instance) {
    const entry = runtime.state.instances.find((item) => item.instance.id === open.instance);
    if (entry?.status.state.kind !== 'running') return null;
  }
  return open ?? null;
}

/**
 * Refuses what would write in a conversation while it is open elsewhere, or, unless what runs
 * it in the account may `stop`, there.
 */
export function checkNotOpen(
  runtime: MockRuntime,
  instance: InstanceId,
  session: string,
  stop: boolean,
): void {
  const open = openPlaceOf(runtime, session);
  if (!open) return;
  const refuse = (params: Record<string, string>) =>
    runtime.fail('conversation_in_use', 'the conversation is open', params);
  if (!open.instance) refuse({ place: 'thisComputer' });
  else if (open.instance !== instance) {
    refuse({ place: 'account', name: runtime.findInstance(open.instance).instance.name });
  } else if (!stop) refuse({ place: 'linux' });
}

const MAX_ORIGIN_QUERY = 1000;

/** The conversation sync's answers (`docs/conversation-sync.md`) for the sample history. */
export function conversationHandlers(runtime: MockRuntime): Handlers {
  return {
    'conversations.inUse': ({ session }) => {
      const open = openPlaceOf(runtime, session);
      return open ? [structuredClone(open)] : [];
    },
    'conversations.origins': ({ sessions }) => {
      if (sessions.length > MAX_ORIGIN_QUERY) {
        runtime.fail('invalid_request', 'too many sessions');
      }
      return sessions.flatMap((session) => {
        const instance = STARTED_BY.get(session);
        return instance ? [{ session, instance }] : [];
      });
    },
    'conversations.status': () =>
      runtime.state.instances.map((entry) => syncStatus(runtime, entry.instance.id)),
    'conversations.labels': ({ instance }) =>
      viewOf(runtime, runtime.findInstance(instance).instance.id),
    'conversations.rename': ({ instance, session, title }) => {
      checkedSession(runtime, session);
      const named = checkedTitle(runtime, title);
      const id = runtime.findInstance(instance).instance.id;
      return changeLabel(runtime, id, session, ({ title: _old, ...entry }) =>
        named ? { ...entry, title: named } : entry,
      );
    },
    'conversations.pin': ({ instance, session, pinned }) => {
      checkedSession(runtime, session);
      const id = runtime.findInstance(instance).instance.id;
      const last = Math.max(0, ...labelsOf(runtime, id).map((entry) => entry.pinnedAt ?? 0));
      return changeLabel(runtime, id, session, (entry) => ({
        ...entry,
        pinned,
        pinnedAt: pinned ? (entry.pinnedAt ?? Math.max(runtime.now(), last + 1)) : null,
      }));
    },
    'conversations.delete': ({ instance, session, stop }) => {
      checkedSession(runtime, session);
      const entry = runtime.findInstance(instance);
      if (entry.status.state.kind !== 'running') {
        runtime.fail('instance_not_running', 'The sandbox is not running', {
          account: commandOf(entry),
        });
      }
      const id = entry.instance.id;
      checkNotOpen(runtime, id, session, stop === true);
      const hadLabel = labelsOf(runtime, id).some((label) => label.session === session);
      if (hadLabel) {
        const entries = labelsOf(runtime, id);
        entries.splice(
          entries.findIndex((label) => label.session === session),
          1,
        );
        runtime.emit({ event: 'conversations.labels', data: viewOf(runtime, id) });
      }
      const isKeptForForks = hasForks(runtime, id, session);
      forgetIndexed(runtime, id, session);
      // The record, its folder of subagents and tool output, and its checkpoints.
      return { removed: 3, ...(isKeptForForks ? { isKeptForForks } : {}) };
    },
  };
}
