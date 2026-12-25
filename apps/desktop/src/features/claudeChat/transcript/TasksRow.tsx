import { useMemo } from 'react';
import styles from '../ChatTranscript.module.css';
import type { ToolItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { FindScopeContext } from '../find/findReveal';
import { canDo } from '../provider';
import { ToolGroup } from '../ToolGroup';
import { useTabProvider } from '../tabProvider';
import { TaskLine } from '../tasks/TaskLine';
import { PastAgentRow } from './PastAgentRow';
import own from './TasksRow.module.css';
import { type TaskPart, taskParts } from './taskParts';

interface TasksRowProps {
  tabId: string;
  tools: readonly ToolItem[];
}

function PanelLine({ tabId, tools }: TasksRowProps) {
  const ids = tools.map((tool) => tool.id);
  return (
    <div className={styles.itemFrame} data-item-id={ids.join(' ')}>
      <FindScopeContext.Provider value={ids}>
        <TaskLine tabId={tabId} tools={tools} />
      </FindScopeContext.Provider>
    </div>
  );
}

function Part({ tabId, part }: { tabId: string; part: TaskPart }) {
  switch (part.kind) {
    case 'line':
      return <PanelLine tabId={tabId} tools={part.tools} />;
    case 'past':
      return <PastAgentRow tabId={tabId} tool={part.tool} />;
    case 'calls':
      return <ToolGroup entries={part.tools} tools={part.tools} />;
  }
}

/** Each by itself: what the panel lists leads there, a subagent it does not list opens in place. */
function PartsRow({ tabId, tools }: TasksRowProps) {
  const listed = useChatStore((state) => {
    const tasks = state.chats[tabId]?.tasks ?? [];
    return tools.flatMap(({ id }) => (tasks.some((task) => task.id === id) ? [id] : [])).join(' ');
  });
  const parts = useMemo(() => taskParts(tools, new Set(listed.split(' '))), [tools, listed]);
  return (
    <div className={own.parts}>
      {parts.map((part) => (
        <Part key={part.id} tabId={tabId} part={part} />
      ))}
    </div>
  );
}

function WholeRow({ tabId, tools }: TasksRowProps) {
  const isListed = useChatStore((state) => {
    const tasks = state.chats[tabId]?.tasks ?? [];
    return tools.some(({ id }) => tasks.some((task) => task.id === id));
  });
  // One that has just started is about to be listed.
  if (!isListed && tools.every((tool) => tool.state !== 'running')) {
    return <ToolGroup entries={tools} tools={tools} />;
  }
  return <PanelLine tabId={tabId} tools={tools} />;
}

/**
 * Work that lives in the tasks panel, as one line that leads there. The panel lists nothing of a
 * conversation read from its record: there the calls say themselves what became of them, and a
 * subagent opens in place where its agent can still tell what it did.
 */
export function TasksRow({ tabId, tools }: TasksRowProps) {
  const isKept = canDo(useTabProvider(tabId), 'pastSubagent');
  return isKept ? (
    <PartsRow tabId={tabId} tools={tools} />
  ) : (
    <WholeRow tabId={tabId} tools={tools} />
  );
}
