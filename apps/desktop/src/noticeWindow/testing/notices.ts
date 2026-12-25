import type { DeskNoticeWords } from '@/gen/proto';
import type {
  ChatRef,
  DeskNotice,
  DeskNoticeBody,
  DeskNoticeQuestion,
  DeskNoticeSource,
} from '@/ipc/types';

// Made-up notices, for tests.

export const chat: ChatRef = {
  instance: '0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10',
  session: 's-1',
};

const source: DeskNoticeSource = {
  account: { id: chat.instance, name: 'Work', color: 'blue' },
  chat: 'Fix login',
};

/** A notice of `body`, answered in its conversation unless `more` says otherwise. */
export function noticeOf(
  id: string,
  body: DeskNoticeBody,
  more: Partial<DeskNotice> = {},
): DeskNotice {
  return {
    id,
    group: 'needsYou',
    at: new Date(Date.now() - 60_000).toISOString(),
    source,
    brief: { who: 'Work', what: `brief of ${id}` },
    body,
    answer: { kind: 'chatCard', chat, card: `card-${id}` },
    canAllow: false,
    opens: { kind: 'chat', chat },
    ...more,
  };
}

export const single: DeskNoticeQuestion = {
  text: 'Which database?',
  options: [{ label: 'Postgres', isRecommended: true }, { label: 'SQLite' }],
  isMulti: false,
};

export const multi: DeskNoticeQuestion = {
  text: 'Which formats?',
  options: [{ label: 'CSV' }, { label: 'PDF' }],
  isMulti: true,
};

export const question = (id: string, ...questions: DeskNoticeQuestion[]) =>
  noticeOf(id, { kind: 'question', questions });

/** The lines of the question the daemon asks by itself, as it gives them (`exchange_card.rs`). */
export const OWN_LINES = {
  asked: {
    code: 'sub_session_exchanges',
    params: { count: 10, from: 'claude', to: 'codex', title: 'Login' },
    text: 'Claude 和 Codex 在「Login」里已经来回 10 次，中间没有人说话，所以先停下来了。要让它们继续吗？',
  },
  goOn: { code: 'sub_session_go_on', params: {}, text: '继续' },
  goOnAbout: {
    code: 'sub_session_go_on_about',
    params: { count: 10 },
    text: '再让它们来回 10 次',
  },
  stopHere: { code: 'sub_session_stop_here', params: {}, text: '停在这里' },
  stopHereAbout: {
    code: 'sub_session_stop_here_about',
    params: {},
    text: '还没送出的那一句先留着；你在其中一段里说了话，它们才会接着来回',
  },
} satisfies Record<string, DeskNoticeWords>;

/** Whether two conversations that only answered each other go on, asked by the daemon itself. */
export function exchanges(
  id: string,
  words: DeskNoticeWords[] = Object.values(OWN_LINES),
  more: Partial<DeskNotice> = {},
): DeskNotice {
  const { asked, goOn, goOnAbout, stopHere, stopHereAbout } = OWN_LINES;
  const options = [
    { label: goOn.text, description: goOnAbout.text },
    { label: stopHere.text, description: stopHereAbout.text },
  ];
  const questions = [{ text: asked.text, options, isMulti: false }];
  return noticeOf(id, { kind: 'question', questions, words }, more);
}

export const approval = (id: string, more: Partial<DeskNotice> = {}) =>
  noticeOf(id, { kind: 'approval', tool: 'Bash', text: 'cargo test' }, { canAllow: true, ...more });

export const finished = (id: string, more: Partial<DeskNotice> = {}) =>
  noticeOf(
    id,
    { kind: 'chatFinished', text: 'All tests pass.' },
    { group: 'finished', staysSecs: 8, answer: { kind: 'chat', chat }, ...more },
  );
