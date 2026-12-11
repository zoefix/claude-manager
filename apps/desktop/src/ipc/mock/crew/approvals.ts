// The mock's answers on commands to approve (docs/crew.md〈指令核准〉): one or several at once, the
// scripts they run as read when asked, and the rules 駕駛員 proposes for its goal, which only the
// person makes active. The refusal reasons are those the daemon uses.
import { toApiError } from '../../errors';
import type {
  ApproveCrewCommand,
  CrewApprovedScript,
  CrewBatchOutcome,
  CrewRuleHit,
  CrewTask,
} from '../../types';
import { type CrewState, type Handlers, missing, refused } from './state';

/** `MAX_CREW_APPROVALS`. */
const MOST_APPROVALS = 50;
/** `MAX_CREW_RULE_HITS`, and how many `crew.ruleHits` gives when not told. */
const MOST_HITS = 100;
const HITS = 50;

interface Kept {
  /** Scripts' texts, by their SHA-256. */
  texts: Map<string, string>;
  /** The version of each script approved last, by goal and path. */
  approved: Map<string, CrewApprovedScript>;
  /** What each goal's rules let through, newest first. */
  hits: Map<string, CrewRuleHit[]>;
}

const kept = new WeakMap<CrewState, Kept>();

function keptOf(crew: CrewState): Kept {
  let found = kept.get(crew);
  if (!found) {
    found = { texts: new Map(), approved: new Map(), hits: new Map() };
    kept.set(crew, found);
  }
  return found;
}

const scriptKey = (goal: string, path: string) => `${goal}\u0000${path}`;

/** For the samples: a script's text, a version approved before, a command a rule let through. */
export function keepScript(crew: CrewState, sha256: string, text: string): void {
  keptOf(crew).texts.set(sha256, text);
}

export function keepApproved(
  crew: CrewState,
  goal: string,
  path: string,
  approved: CrewApprovedScript,
): void {
  keptOf(crew).approved.set(scriptKey(goal, path), approved);
}

export function keepHit(crew: CrewState, goal: string, hit: CrewRuleHit): void {
  const hits = keptOf(crew).hits;
  hits.set(goal, [hit, ...(hits.get(goal) ?? [])]);
}

/** As `crew.approve`: a yes that stands keeps a script's version for the goal. */
function approveOne(crew: CrewState, params: ApproveCrewCommand): CrewTask {
  const { task: id, question, approve, always } = params;
  const task = crew.task(id);
  if (task.question?.id !== question) {
    throw refused('conflict', 'the question was answered already', { reason: 'answered' });
  }
  if (task.question.kind !== 'command') {
    throw refused('invalid_request', 'it asks for no command', { reason: 'not_a_command' });
  }
  if (always && !approve) {
    throw refused('invalid_request', 'always goes only with approve', { field: 'always' });
  }
  const { script } = task.question;
  if (approve && always && script) {
    keepApproved(crew, task.goal, script.path, {
      sha256: script.sha256,
      at: crew.runtime.timestamp(),
    });
  }
  return crew.goOn(task);
}

export function approvalHandlers(crew: CrewState) {
  return {
    'crew.approve': (params) => approveOne(crew, params),
    'crew.approveMany': ({ items, approve, note, always }) => {
      if (items.length === 0 || items.length > MOST_APPROVALS) {
        throw refused('invalid_request', 'decide 1 to 50 commands at once', { field: 'items' });
      }
      if (always && !approve) {
        throw refused('invalid_request', 'always goes only with approve', { field: 'always' });
      }
      return items.map(({ task, question }): CrewBatchOutcome => {
        try {
          const params = { task, question, approve, ...(note ? { note } : {}) };
          return { id: task, task: approveOne(crew, always ? { ...params, always } : params) };
        } catch (error) {
          const { message, params } = toApiError(error);
          return { id: task, error: message, reason: params?.reason ?? 'not_now' };
        }
      });
    },
    'crew.commandScript': ({ task: id, question }) => {
      const task = crew.task(id);
      const script = task.question?.id === question ? task.question.script : undefined;
      if (!script) throw missing('script');
      const { texts, approved } = keptOf(crew);
      const text = texts.get(script.sha256);
      const before =
        script.change === 'changed' ? approved.get(scriptKey(task.goal, script.path)) : undefined;
      return {
        script: structuredClone(script),
        ...(text === undefined ? {} : { text }),
        ...(before ? { approved: structuredClone(before) } : {}),
      };
    },
    'crew.decideRule': ({ goal: id, rule: ruleId, decision }) => {
      const goal = crew.goal(id);
      const rule = goal.rules?.find((each) => each.id === ruleId);
      if (!rule) throw missing('rule');
      const from = decision === 'revoke' ? 'active' : 'proposed';
      if (rule.state !== from) {
        throw refused('invalid_request', `the rule is ${rule.state}`, {
          field: 'decision',
          reason: 'not_now',
        });
      }
      if (decision === 'confirm') {
        Object.assign(rule, { state: 'active', decidedAt: crew.runtime.timestamp() });
      } else {
        const rest = (goal.rules ?? []).filter((each) => each !== rule);
        if (rest.length > 0) goal.rules = rest;
        else delete goal.rules;
      }
      return crew.changedGoal(goal);
    },
    'crew.ruleHits': ({ goal, rule, limit = HITS }) => {
      crew.goal(goal);
      if (!Number.isInteger(limit) || limit < 1 || limit > MOST_HITS) {
        throw refused('invalid_request', 'limit is 1 to 100', { field: 'limit' });
      }
      const hits = keptOf(crew).hits.get(goal) ?? [];
      return structuredClone(
        hits.filter((hit) => rule === undefined || hit.rule === rule).slice(0, limit),
      );
    },
  } satisfies Partial<Handlers>;
}
