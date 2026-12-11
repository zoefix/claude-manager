import { Check, ChevronRight, X } from 'lucide-react';
import { useId, useRef } from 'react';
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
  MAX_NARROW_DOTS,
} from './agentWords';
import type { CrewAgents } from './fields';
import { setAgentsOpen, useAgentsOpen } from './openAgents';
import { STRIP_FORMS, type StripForm, useStripForm } from './stripForm';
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

/** The strip's dots and words in one of its forms. */
function Face({ agents, form }: { agents: CrewAgents; form: StripForm }) {
  const { t } = useTranslation();
  const dots = agentDots(agents);
  const shown = form === 'full' ? dots.states : dots.states.slice(0, MAX_NARROW_DOTS);
  const more = form === 'full' ? dots.more : dots.moreNarrow;
  return (
    <>
      {form !== 'pairs' && (
        <span className={styles.dots} aria-hidden="true">
          {shown.map((state, at) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: dots are only counts, in a fixed order.
            <span key={at} className={styles.dot} data-state={state} />
          ))}
          {more > 0 && <span className={styles.more}>+{more}</span>}
        </span>
      )}
      {form === 'full' && <Line parts={agentParts(agents, t)} className={styles.words} />}
      {form === 'short' && <Line parts={agentShortParts(agents, t)} className={styles.words} />}
      {form === 'pairs' && (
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
      )}
    </>
  );
}

/**
 * A task's subagents at a glance, under its row or in its details: a dot for each (running ones
 * breathe), one line of counts, and on request the list of them. The line takes the widest form
 * that fits whole (measured, not guessed), so every count shows at any width. It is the row's
 * sibling, so the row stays one button that opens the task; in the rail the arrow keys reach it.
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
  const box = useRef<HTMLDivElement>(null);
  const layer = useRef<HTMLDivElement>(null);
  const isOpen = useAgentsOpen(task.id);
  const label = agentLabel(agents, t);
  const form = useStripForm(box, layer, label);
  const isInRail = place === 'rail';
  return (
    <div ref={box} className={styles.agents} data-place={place} data-nested={isNested || undefined}>
      <div ref={layer} className={styles.measure} aria-hidden="true">
        {STRIP_FORMS.map((each) => (
          <span key={each} className={styles.strip} data-form={each}>
            <Face agents={agents} form={each} />
            <ChevronRight className={styles.chevron} />
          </span>
        ))}
      </div>
      <button
        type="button"
        className={styles.strip}
        data-form={form}
        data-agents-strip=""
        // In the rail the arrow keys walk to it, as to its row; a Tab stop of its own each would
        // double the rail's.
        tabIndex={isInRail ? -1 : undefined}
        aria-expanded={isOpen}
        aria-controls={listId}
        aria-label={label}
        title={label}
        onClick={() => setAgentsOpen(task.id, !isOpen)}
      >
        <Face agents={agents} form={form} />
        <ChevronRight
          className={styles.chevron}
          data-open={isOpen || undefined}
          aria-hidden="true"
        />
      </button>
      <div id={listId}>
        <Collapse isOpen={isOpen}>
          <AgentList
            task={task}
            agents={agents}
            isShown={isOpen}
            isCapped={!isInRail}
            isWalked={isInRail}
          />
        </Collapse>
      </div>
    </div>
  );
}
