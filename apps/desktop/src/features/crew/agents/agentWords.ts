// How a task's subagents read at a glance: dots by state and one line, which narrows to short
// words and then to an icon and a number for each kind; the whole line for a screen reader.
import type { TFunction } from 'i18next';
import type { CrewAgentState, CrewAgents } from './fields';

/** Dots past this are counted: 「+3」. */
export const MAX_DOTS = 8;

/** As many where the rail is narrow. */
export const MAX_NARROW_DOTS = 5;

export interface AgentPart {
  tone: 'live' | 'plain' | 'danger';
  text: string;
}

/** 「3 個子代理執行中 · 5 個完成」, or with none running 「5 個子代理已完成」, failures apart. */
export function agentParts({ running, done, failed }: CrewAgents, t: TFunction): AgentPart[] {
  const parts: AgentPart[] = [];
  if (running > 0) {
    parts.push({ tone: 'live', text: t('crew.agents.running', { count: running }) });
    if (done > 0) parts.push({ tone: 'plain', text: t('crew.agents.done', { count: done }) });
  } else if (done > 0) {
    parts.push({ tone: 'plain', text: t('crew.agents.allDone', { count: done }) });
  }
  if (failed > 0) {
    const isAlone = running === 0 && done === 0;
    parts.push({
      tone: 'danger',
      text: t(isAlone ? 'crew.agents.allFailed' : 'crew.agents.failed', { count: failed }),
    });
  }
  return parts;
}

/** The line as a screen reader says it, and as a tooltip shows it. */
export function agentLabel(agents: CrewAgents, t: TFunction): string {
  return agentParts(agents, t)
    .map((part) => part.text)
    .join(t('common.listSeparator'));
}

/** Every kind there is, with how many: running, done, failed; none of a kind is left out. */
export function agentCounts({
  running,
  done,
  failed,
}: CrewAgents): { state: CrewAgentState; count: number }[] {
  return [
    { state: 'running' as const, count: running },
    { state: 'done' as const, count: done },
    { state: 'failed' as const, count: failed },
  ].filter((each) => each.count > 0);
}

/** Where the sentence does not fit: 「執行 3 · 完成 9 · 失敗 1」, every count kept. */
export function agentShortParts(agents: CrewAgents, t: TFunction): AgentPart[] {
  const TONES = { running: 'live', done: 'plain', failed: 'danger' } as const;
  return agentCounts(agents).map(({ state, count }) => ({
    tone: TONES[state],
    text: t(`crew.agents.short.${state}`, { count }),
  }));
}

export interface AgentDots {
  states: CrewAgentState[];
  /** Those past the dots. */
  more: number;
  /** Those past the dots a narrow rail shows. */
  moreNarrow: number;
}

/** One dot each, running first, then failed, then done; past `MAX_DOTS` a count. */
export function agentDots({ running, done, failed }: CrewAgents): AgentDots {
  const all: CrewAgentState[] = [
    ...Array<CrewAgentState>(running).fill('running'),
    ...Array<CrewAgentState>(failed).fill('failed'),
    ...Array<CrewAgentState>(done).fill('done'),
  ];
  return {
    states: all.slice(0, MAX_DOTS),
    more: Math.max(all.length - MAX_DOTS, 0),
    moreNarrow: Math.max(all.length - MAX_NARROW_DOTS, 0),
  };
}
