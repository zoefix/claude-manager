// Pages of Claude Code's own prompt history for a tab's conversation, as the daemon reads them in
// the account's Linux (`chat.promptHistory`): the prompts sent in the folder its `claude` runs
// in, from the terminal and from this box alike, newest first. An agent that keeps none has what
// the person said in the conversation, as far as it is held here.
import { beginsAsPluginWords } from '@/features/plugins/pluginWords';
import type { PromptHistoryPage } from '@/gen/proto';
import { useChatStore } from '../chatStore';
import { sessionFolder } from '../mention/fileList';
import { keepsPrompts } from '../provider';
import { tabProvider } from '../tabProvider';
import { linkOf } from '../viewer/daemonLink';

const SESSION_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const MAX_FOLDER_BYTES = 4096;

function isFolder(folder: string | null): folder is string {
  if (folder === null) return false;
  return (
    folder.startsWith('/') &&
    !folder.split('/').includes('..') &&
    !/\p{Cc}/u.test(folder) &&
    new TextEncoder().encode(folder).length <= MAX_FOLDER_BYTES
  );
}

function saidIn(tabId: string): PromptHistoryPage {
  const items = useChatStore.getState().chats[tabId]?.items ?? [];
  const prompts = items.flatMap((item) => {
    if (item.kind !== 'user' || item.isReport || beginsAsPluginWords(item.text)) return [];
    return item.text.trim() === '' ? [] : [item.text];
  });
  return { prompts: prompts.reverse() };
}

/** The page `after` names, or the first; null when the tab's history can't be read. */
export async function loadPage(
  tabId: string,
  after: string | null,
): Promise<PromptHistoryPage | null> {
  if (!keepsPrompts(tabProvider(tabId))) return saidIn(tabId);
  const link = linkOf(tabId);
  const folder = sessionFolder(tabId);
  if (!link || !isFolder(folder)) return null;
  const { session } = link.chat;
  try {
    return await link.client.call('chat.promptHistory', {
      instance: link.instance,
      folder,
      ...(SESSION_ID.test(session) ? { session } : {}),
      ...(after === null ? {} : { after }),
    });
  } catch {
    return null;
  }
}
