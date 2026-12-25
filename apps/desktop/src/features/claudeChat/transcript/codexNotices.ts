// What Codex's engine tells in a conversation by codes of its own (`cm-chat`'s `codex/`): that the
// connection was lost and how trying again goes, what was turned down in the person's stead, as it
// cannot be answered here yet, that the conversation was compacted, and what Codex itself warns of.
import type { TFunction } from 'i18next';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import type { ChatItem } from '../chatModel';
import { whoAsks } from '../permission/cardLines';

type Notice = Extract<ChatItem, { kind: 'notice' }>;
type Params = NonNullable<Notice['params']>;

/** Which try it is, and of how many: what the official words end in while they are counted. */
const TRY = /\d+\/\d+$/;
/** The official words while there is no network at all: those tries go on until there is. */
const OFFLINE = /waiting for network/i;

function tryingWords(official: string, t: TFunction): string {
  if (OFFLINE.test(official)) return t('codex.chat.notice.offline');
  const detail = TRY.exec(official)?.[0] ?? official;
  return detail ? t('codex.chat.notice.retryingWith', { detail }) : t('codex.chat.notice.retrying');
}

function connectionWords({ detail = '', state, half_said }: Params, t: TFunction): string {
  const isCut = half_said === 'true';
  if (state === 'over') return t('codex.chat.notice.cut');
  if (state === 'recovered') {
    return t(isCut ? 'codex.chat.notice.saidAgain' : 'codex.chat.notice.recovered');
  }
  const trying = tryingWords(detail, t);
  return isCut ? t('codex.chat.notice.cutThen', { trying }) : trying;
}

/** The official words as they came: nobody but Codex can say them better. */
function warningWords({ detail = '' }: Params, t: TFunction): string {
  const wrapper = wrapperIn(t('codex.chat.notice.warning', { detail: '' }));
  return t('codex.chat.notice.warning', { detail: nestQuotes(detail.trim(), wrapper) });
}

/** Such a notice in the person's language; null for any other. */
export function codexNoticeWords({ code, params = {} }: Notice, t: TFunction): string | null {
  switch (code) {
    case 'codex_retrying':
      return connectionWords(params, t);
    case 'codex_elicitation': {
      const { server, mode } = params;
      const who = server
        ? t('codex.chat.notice.server', { server })
        : t('codex.chat.notice.someServer');
      return mode === 'url'
        ? t('codex.chat.notice.wantsAddress', { who })
        : t('codex.chat.notice.wantsForm', { who });
    }
    case 'codex_permissions_refused':
      return t('codex.chat.notice.wantsPermissions', { who: whoAsks(params.agent, t) });
    case 'codex_plan_go_ahead':
      return t('codex.chat.notice.planGoesAhead');
    case 'codex_compacted':
      return t('codex.chat.notice.compacted');
    case 'codex_warning':
      return warningWords(params, t);
    default:
      return null;
  }
}
