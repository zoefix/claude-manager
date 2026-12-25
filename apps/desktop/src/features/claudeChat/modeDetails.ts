// What an agent may do in each permission mode, in a sentence: where the modes are listed, and
// where one is picked for the work after a plan.
import type { Provider } from '@/ipc/types';
import type { ChatMode } from './chatModel';

type DetailKey =
  | `chat.mode.${ChatMode}Detail`
  | `codex.chat.mode.${'default' | 'acceptEdits' | 'plan'}Detail`;

/** Where an agent does something else in a mode than the sentence all share says. */
const OWN_DETAILS: Record<Provider, Partial<Record<ChatMode, DetailKey>>> = {
  claude: {},
  codex: {
    default: 'codex.chat.mode.defaultDetail',
    acceptEdits: 'codex.chat.mode.acceptEditsDetail',
    plan: 'codex.chat.mode.planDetail',
  },
};

export function modeDetail(provider: Provider, mode: ChatMode): DetailKey {
  return OWN_DETAILS[provider][mode] ?? `chat.mode.${mode}Detail`;
}
