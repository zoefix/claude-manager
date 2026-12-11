import { Check, ChevronRight, X } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewTask } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { AgentList } from './AgentList';
import {
  type AgentPart,
  agentCounts,
  agentDots,
  agentLabel,
  agentParts,
  agentShortParts,
} from './agentWords';
import type { CrewAgents } from './fields';
import { setAgentsOpen, useAgentsOpen } from './openAgents';
import styles from './TaskAgents.module.css';

/** One way of saying the counts, for the eye only: the button says them whole. */
function Line({ parts, className }: { parts: readonly AgentPart[]; className?: string }) {
  return (
    <span className={className} aria-hidden="true">
      {parts.map((part, at) => (
        <span key={part.tone}>
          {at > 0 && <span className={styles.separator}> · </span>}
          <span className={styles.part} data-tone={part.tone}>
            {part.text}
          </span>
        </span>
      ))}
    </span>
  );
}

/**
 * A task's subagents at a glance, under its row or in its details: a dot for each (running ones
 * breathe), one short line, and on request the list of them. It is the row's sibling, so the row
 * stays one button that opens the task.
 */
export function TaskAgents({
  task,
  agents,
  place,
  isNested = false,
}: {
  task: CrewTask;
  agents: CrewAgents;
  place: 'rail' | 'details';
  /** Under a folded row that is open, as its row is. */
  isNested?: boolean;
}) {
  const { t } = useTranslation();
  const listId = useId();
  const isOpen = useAgentsOpen(task.id);
  const label = agentLabel(agents, t);
  const dots = agentDots(agents);
  const parts = agentParts(agents, t);
  return (
    <div className={styles.agents} data-place={place} data-nested={isNested || undefined}>
      <button
        type="button"
        className={styles.strip}
        aria-expanded={isOpen}
        aria-controls={listId}
        aria-label={label}
        title={label}
        onClick={() => setAgentsOpen(task.id, !isOpen)}
      >
        <span className={styles.dots} aria-hidden="true">
          {dots.states.map((state, at) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: dots are only counts, in a fixed order.
            <span key={at} className={styles.dot} data-state={state} />
          ))}
          {dots.more > 0 && <span className={styles.more}>+{dots.more}</span>}
          {dots.moreNarrow > 0 && (
            <span className={styles.more} data-narrow="">
              +{dots.moreNarrow}
            </span>
          )}
        </span>
        <Line parts={parts} className={styles.words} />
        <Line parts={agentShortParts(agents, t)} className={styles.short} />
        <span className={styles.pairs} aria-hidden="true">
          {agentCounts(agents).map(({ state, count }) => (
            <span key={state} className={styles.pair} data-state={state}>
              {state === 'running' ? (
                <span className={styles.ring} />
              ) : state === 'done' ? (
                <Check />
              ) : (
                <X />
              )}
              {count}
            </span>
          ))}
        </span>
        <ChevronRight
          className={styles.chevron}
          data-open={isOpen || undefined}
          aria-hidden="true"
        />
      </button>
      <div id={listId}>
        <Collapse isOpen={isOpen}>
          <AgentList task={task} agents={agents} isShown={isOpen} isCapped={place === 'details'} />
        </Collapse>
      </div>
    </div>
  );
}
