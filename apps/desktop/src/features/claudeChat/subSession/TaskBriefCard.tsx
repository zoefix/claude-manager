import { Check, ChevronRight, Copy, NotebookPen, Split } from 'lucide-react';
import { type ReactNode, useEffect, useId, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { MessageActions } from '../branch/MessageActions';
import transcript from '../ChatTranscript.module.css';
import type { FileTarget } from '../fileLinks';
import { ChatButton } from '../kit/ChatButton';
import { ICON_SM, ICON_XS } from '../kit/icons';
import { Markdown } from '../Markdown';
import { providerName } from '../provider';
import { useTabProvider } from '../tabProvider';
import { openSubSession } from './SessionRecord';
import styles from './TaskBriefCard.module.css';
import type { TaskBrief } from './taskBrief';

/** Lines of a task past this fold away until the person asks for the rest. */
const FOLDED_LINES = 8;
const FOLDED_CHARS = 700;
const COPIED_MS = 1500;
/** Stands where a name goes while its sentence is translated. No translation contains it. */
const SLOT = '';

function around(phrase: string, name: ReactNode): ReactNode {
  const at = phrase.indexOf(SLOT);
  if (at < 0) return phrase;
  return (
    <>
      {phrase.slice(0, at)}
      {name}
      {phrase.slice(at + SLOT.length)}
    </>
  );
}

/** Who opened it and from where: the conversation, a way back to it while its tab is open. */
function StartedFrom({ tabId, brief: { parent, agent } }: { tabId: string; brief: TaskBrief }) {
  const { t } = useTranslation();
  // A brief names the agent it comes from only where that is not the sub-session's own.
  const own = useTabProvider(tabId);
  const parentTab = useTerminalStore((state) => {
    const id = state.tabs[tabId]?.parent;
    return id && state.tabs[id] ? id : null;
  });
  const name = parentTab ? (
    <Button
      className={styles.parentLink}
      aria-label={t('subSession.brief.openParent', { title: parent })}
      onPress={() => openSubSession(parentTab)}
    >
      {parent}
    </Button>
  ) : (
    <span className={styles.parentName}>{parent}</span>
  );
  return (
    <div className={styles.head}>
      <Split {...ICON_SM} />
      <span className={styles.headText}>
        {around(
          t('subSession.brief.startedFrom', { title: SLOT, agent: providerName(agent ?? own) }),
          name,
        )}
      </span>
    </div>
  );
}

function NotesFolder({ path, onCopy }: { path: string; onCopy: (text: string) => void }) {
  const { t } = useTranslation();
  const [isCopied, setIsCopied] = useState(false);
  useEffect(() => {
    if (!isCopied) return;
    const timer = window.setTimeout(() => setIsCopied(false), COPIED_MS);
    return () => window.clearTimeout(timer);
  }, [isCopied]);
  return (
    <div className={styles.notes} title={t('subSession.brief.notesHint')}>
      <NotebookPen {...ICON_SM} />
      <span className={styles.notesLabel}>{t('subSession.brief.notes')}</span>
      <code className={styles.notesPath} title={path}>
        {path}
      </code>
      <Button
        className={styles.copy}
        aria-label={isCopied ? t('common.copied') : t('subSession.brief.copyNotes')}
        onPress={() => {
          onCopy(path);
          setIsCopied(true);
        }}
      >
        {isCopied ? <Check {...ICON_XS} /> : <Copy {...ICON_XS} />}
      </Button>
    </div>
  );
}

/**
 * A sub-session's first message, drawn as the brief it is rather than as the person's bubble:
 * where it was started from, its task, and what it was told besides. It went to the CLI as one
 * ordinary message, so the message's own actions stay with it.
 */
export function TaskBriefCard({
  tabId,
  itemId,
  text,
  promptRef,
  brief,
  onLink,
  onPath,
  onCopy,
}: {
  tabId: string;
  itemId: string;
  /** The message as it went in. */
  text: string;
  promptRef: string | undefined;
  brief: TaskBrief;
  onLink: (url: string) => void;
  onPath: (target: FileTarget) => void;
  onCopy: (text: string) => void;
}) {
  const { t } = useTranslation();
  const isLong = brief.task.split('\n').length > FOLDED_LINES || brief.task.length > FOLDED_CHARS;
  const [isTaskOpen, setIsTaskOpen] = useState(false);
  const [isContextOpen, setIsContextOpen] = useState(false);
  const taskId = useId();
  const contextId = useId();
  return (
    <div className={`${transcript.user} ${styles.row}`} data-item-id={itemId}>
      <section className={styles.card} aria-label={brief.title}>
        <StartedFrom tabId={tabId} brief={brief} />
        <div className={styles.section}>
          <h3 className={styles.label}>{t('subSession.brief.task')}</h3>
          <p className={styles.title}>{brief.title}</p>
          {brief.task !== '' && (
            <div
              id={taskId}
              className={styles.body}
              data-folded={(isLong && !isTaskOpen) || undefined}
            >
              <Markdown text={brief.task} onLink={onLink} onPath={onPath} onCopy={onCopy} />
            </div>
          )}
          {isLong && (
            <div className={styles.more}>
              <ChatButton
                size="small"
                variant="ghost"
                aria-expanded={isTaskOpen}
                aria-controls={taskId}
                onPress={() => setIsTaskOpen((open) => !open)}
              >
                {t(isTaskOpen ? 'subSession.brief.showLess' : 'subSession.brief.showMore')}
              </ChatButton>
            </div>
          )}
        </div>
        {brief.context !== '' && (
          <div className={styles.section}>
            <Button
              className={styles.disclosure}
              aria-expanded={isContextOpen}
              aria-controls={contextId}
              onPress={() => setIsContextOpen((open) => !open)}
            >
              <ChevronRight {...ICON_XS} className={styles.chevron} />
              <span className={styles.label}>{t('subSession.brief.context')}</span>
            </Button>
            {isContextOpen && (
              <div id={contextId} className={styles.body}>
                <Markdown text={brief.context} onLink={onLink} onPath={onPath} onCopy={onCopy} />
              </div>
            )}
          </div>
        )}
        {brief.notes && <NotesFolder path={brief.notes} onCopy={onCopy} />}
      </section>
      <MessageActions
        tabId={tabId}
        text={text}
        target={{ kind: 'prompt', id: itemId, ref: promptRef }}
        className={transcript.actions}
        onCopy={onCopy}
      />
    </div>
  );
}
