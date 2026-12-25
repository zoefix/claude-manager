import { memo, type ReactNode } from 'react';
import { pluginWords } from '@/features/plugins/pluginWords';
import { splitAttachedFiles } from '../attachmentNote';
import { MessageActions } from '../branch/MessageActions';
import { ChatFiles } from '../ChatFiles';
import { ChatImages } from '../ChatImages';
import styles from '../ChatTranscript.module.css';
import { CrewCallCard } from '../crew/CrewCallCard';
import { LeadNoteRow } from '../crew/LeadNoteRow';
import { hasLeadNote, leadNotesOf } from '../crew/leadNotes';
import { NewsRow } from '../crew/NewsRow';
import { isNews } from '../crew/news';
import type { FileTarget } from '../fileLinks';
import { FindScopeContext } from '../find/findReveal';
import { Markdown } from '../Markdown';
import { SettledRequest } from '../PermissionCard';
import { ReadCallsContext } from '../pictures/readCalls';
import { ReportRow } from '../subSession/ReportRow';
import { isReport } from '../subSession/reportParts';
import { SessionRecord } from '../subSession/SessionRecord';
import { TaskBriefCard } from '../subSession/TaskBriefCard';
import { isTaskBrief, parseTaskBrief } from '../subSession/taskBrief';
import { SwitchTab } from '../subSession/useSwitchTitle';
import { ThinkingRow } from '../ThinkingRow';
import { ToolGroup } from '../ToolGroup';
import { TaskResultRow } from '../tasks/TaskResultRow';
import { WorktreeRow } from '../worktree/WorktreeRow';
import { PluginSaid } from './PluginSaid';
import type { Row } from './rows';
import { CommandRow, NoticeRow } from './SystemRows';
import { TasksRow } from './TasksRow';

type UserRow = Extract<Row, { kind: 'user' }>;

/** A row drawn by another part of the view, named after the items it draws for find. */
function ItemFrame({ ids, children }: { ids: readonly string[]; children: ReactNode }) {
  return (
    <div className={styles.itemFrame} data-item-id={ids.join(' ')}>
      <FindScopeContext.Provider value={ids}>{children}</FindScopeContext.Provider>
    </div>
  );
}

/**
 * The daemon's words to 駕駛員 as quiet lines, another 駕駛員's brief under its own, then the person's
 * words, if any, as `children` draws them.
 */
export function LeadNotes({
  row,
  children,
}: {
  row: UserRow;
  children: (said: UserRow) => ReactNode;
}) {
  const { notes, said, opened } = leadNotesOf(row.text);
  const isSaid = said !== '' || row.images.length > 0 || row.pastImages !== undefined;
  return (
    <>
      {notes.map((kind, at) => (
        <LeadNoteRow
          // biome-ignore lint/suspicious/noArrayIndexKey: a message's notes never change.
          key={at}
          id={isSaid ? undefined : row.id}
          kind={kind}
          opened={kind === 'opened' ? opened : undefined}
        />
      ))}
      {isSaid && children({ ...row, text: said })}
    </>
  );
}

/** What the person sent: its pictures and files above its words. */
function UserMessage({
  tabId,
  row,
  copy,
}: {
  tabId: string;
  row: UserRow;
  copy: (text: string) => void;
}) {
  const { words, files } = splitAttachedFiles(row.text);
  return (
    <div className={styles.user} data-item-id={row.id} data-from-queue={row.fromQueue || undefined}>
      <ChatImages tabId={tabId} images={row.images} past={row.pastImages} saved={row.savedImages} />
      <ChatFiles files={files} />
      {words && (
        <div className={styles.bubbleRow}>
          <div className={styles.bubble}>{words}</div>
        </div>
      )}
      <MessageActions
        tabId={tabId}
        text={row.text}
        target={{ kind: 'prompt', id: row.id, ref: row.ref }}
        className={styles.actions}
        onCopy={copy}
      />
    </div>
  );
}

export interface RowViewProps {
  tabId: string;
  row: Row;
  isStreaming: boolean;
  openLink: (url: string) => void;
  openPath: (target: FileTarget) => void;
  copy: (text: string) => void;
  /** Left out where the conversation has no terminal: no row offers it then. */
  onShowTerminal?: (() => void) | undefined;
  /** The conversation's first message (`openingPromptId`): the only one drawn as a brief. */
  isOpening?: boolean;
}

/**
 * One row of the conversation. Its root names the items it draws (`data-item-id`) for find. Drawn
 * again only when its row or how it is drawn changes, not on every chunk the turn streams.
 */
export const RowView = memo(function RowView({
  tabId,
  row,
  isStreaming,
  openLink,
  openPath,
  copy,
  onShowTerminal,
  isOpening = false,
}: RowViewProps) {
  const fromPlugin = row.kind === 'user' ? pluginWords(row.text) : null;
  switch (row.kind) {
    case 'user':
      // What sub-sessions reported back was not written by the person: no bubble of theirs.
      if (row.isReport === true || isReport(row.text)) {
        return (
          <ReportRow
            tabId={tabId}
            itemId={row.id}
            text={row.text}
            onLink={openLink}
            onPath={openPath}
          />
        );
      }
      // A plugin's words are the plugin's, under its name.
      if (fromPlugin) return <PluginSaid tabId={tabId} id={row.id} said={fromPlugin} />;
      // News of the conversation's tasks is the app's, as reports are.
      if (isNews(row.text)) return <NewsRow id={row.id} text={row.text} />;
      if (hasLeadNote(row.text)) {
        return (
          <LeadNotes row={row}>
            {(said) => (
              <RowView
                tabId={tabId}
                row={said}
                isStreaming={isStreaming}
                openLink={openLink}
                openPath={openPath}
                copy={copy}
                onShowTerminal={onShowTerminal}
              />
            )}
          </LeadNotes>
        );
      }
      // A sub-session's first message is the brief the app typed in for Claude.
      if (isOpening && isTaskBrief(row.text)) {
        const brief = parseTaskBrief(row.text);
        if (brief) {
          return (
            <TaskBriefCard
              tabId={tabId}
              itemId={row.id}
              text={row.text}
              promptRef={row.ref}
              brief={brief}
              onLink={openLink}
              onPath={openPath}
              onCopy={copy}
            />
          );
        }
      }
      // A message that waited for its turn arrives in the waiting look and settles into its own.
      return <UserMessage tabId={tabId} row={row} copy={copy} />;
    case 'assistant':
      return (
        <div className={styles.assistant} data-item-id={row.id}>
          <Markdown text={row.text} onLink={openLink} onPath={openPath} onCopy={copy} />
        </div>
      );
    case 'thinking':
      return <ThinkingRow itemId={row.id} text={row.text} isStreaming={isStreaming} />;
    case 'command':
      return <CommandRow item={row} onShowTerminal={onShowTerminal} />;
    case 'tools':
      return (
        <ReadCallsContext.Provider value={row.tools}>
          <SwitchTab.Provider value={tabId}>
            <ToolGroup
              entries={row.entries}
              tools={row.tools}
              jobs={row.jobs}
              isLive={isStreaming}
            />
          </SwitchTab.Provider>
        </ReadCallsContext.Provider>
      );
    case 'tasks':
      return <TasksRow tabId={tabId} tools={row.tools} />;
    case 'crewCard':
      return (
        <ItemFrame ids={[row.tool.id]}>
          <CrewCallCard tool={row.tool} />
        </ItemFrame>
      );
    case 'tool':
    case 'turn_summary':
    case 'own':
      return null;
    case 'request':
      if (row.request === 'session') {
        return (
          <ItemFrame ids={[row.id]}>
            <SessionRecord tabId={tabId} item={row} />
          </ItemFrame>
        );
      }
      return (
        <ItemFrame ids={[row.id]}>
          <SettledRequest
            tabId={tabId}
            item={row}
            onLink={openLink}
            onPath={openPath}
            onShowTerminal={onShowTerminal}
          />
        </ItemFrame>
      );
    case 'notice':
      return <NoticeRow tabId={tabId} item={row} onShowTerminal={onShowTerminal} />;
    case 'worktree':
      return (
        <ItemFrame ids={[row.id]}>
          <WorktreeRow item={row} />
        </ItemFrame>
      );
    case 'task_result':
      // Its root names its item itself.
      return <TaskResultRow tabId={tabId} item={row} />;
  }
});
