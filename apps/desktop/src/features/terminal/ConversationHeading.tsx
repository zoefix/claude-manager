import { Folder, GitBranch, Laptop } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ProviderTag } from '@/features/claudeChat/ProviderTag';
import { namedInList, providerName } from '@/features/claudeChat/provider';
import { useTabWorktree } from '@/features/claudeChat/worktree/worktreeStore';
import { useInstanceBySlot } from '@/ipc/queries';
import { tildePath } from '@/lib/paths';
import { useNamingTab } from './besideChat';
import styles from './ConversationHeading.module.css';
import { useConversationLabel } from './conversationLabel';
import type { TerminalTab } from './terminalStore';

/** The conversation on screen, named in the card's bar, with where it works once it has a title. */
export function ConversationHeading({ id, tab: shown }: { id: string; tab: TerminalTab }) {
  const { t } = useTranslation();
  const tab = useNamingTab(shown);
  const worktree = useTabWorktree(tab.id);
  const { title, place, isNamed, isThisComputer } = useConversationLabel(tab);
  const account = useInstanceBySlot(tab.slot)?.instance;
  const kind = shown.continues
    ? t('chat.paneTerminal')
    : tab.kind === 'claude'
      ? null
      : t('tabs.sessionKindShell');
  const agent = tab.kind === 'claude' ? namedInList(account ?? {}, tab.provider) : null;
  const heading = (
    <h2 id={id} className={styles.title} title={title}>
      {kind && <span className="visually-hidden">{`${kind}${t('common.listSeparator')}`}</span>}
      {title}
    </h2>
  );
  return (
    <div className={styles.heading}>
      {agent ? (
        <span className={styles.named}>
          {heading}
          <ProviderTag provider={agent} title={providerName(agent)} />
        </span>
      ) : (
        heading
      )}
      {isNamed && (
        <span className={styles.place} title={tildePath(tab.cwd)}>
          {worktree ? (
            <GitBranch aria-hidden="true" />
          ) : isThisComputer ? (
            <Laptop aria-hidden="true" />
          ) : (
            <Folder aria-hidden="true" />
          )}
          <span className={styles.placeName}>{place}</span>
        </span>
      )}
    </div>
  );
}
