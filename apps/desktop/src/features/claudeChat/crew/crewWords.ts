// A crew call as one line of plain words, naming tasks by title: 「看了 3 個任務」, 「停下了「登入頁」」.
// A tool this version does not know is 「安排了協作」; no tool's own name is ever shown.
import type { TFunction } from 'i18next';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';
import {
  answerWent,
  type CrewTool,
  crewToolOf,
  decisionsOf,
  leavesMessage,
  lineupSize,
  memberOfCall,
  mergedTasks,
  type RuleCall,
  refusalIn,
  ruleOfCall,
  startedTasks,
  tasksOfCall,
} from './crewTools';

export type TitleOfTask = (task: string) => string | undefined;

export function crewStepTitle(
  item: ToolChild,
  isLive: boolean,
  t: TFunction,
  titleOf: TitleOfTask = () => undefined,
): string {
  return tightenPunctuation(stepTitle(item, isLive, t, titleOf));
}

function stepTitle(item: ToolChild, isLive: boolean, t: TFunction, titleOf: TitleOfTask): string {
  const tool = crewToolOf(item.tool);
  if (tool === null) return item.tool;
  const mood = isLive ? 'live' : 'done';
  const ids = tasksOfCall(item);
  const [first] = ids;
  const known = first ? titleOf(first) : undefined;
  const task = known ? t('crew.call.task', { title: known }) : t('crew.call.someTask');
  if (!isLive && refusalIn(item) !== null)
    return t('crew.call.refused', { what: refused(item, tool, t) });
  switch (tool) {
    case 'start':
      return t(`crew.call.${mood}.start`, { count: startedTasks(item).length });
    case 'merge': {
      const merged = mergedTasks(item).filter(
        (one) => one.result === 'merged' || one.result === 'nothing',
      ).length;
      if (!isLive && merged === 0) return t('crew.call.what.merge');
      return t(`crew.call.${mood}.merge`, { count: isLive ? ids.length : merged });
    }
    case 'move':
      return t(`crew.call.${mood}.move`, { task, member: spacedName(memberOfCall(item)) });
    case 'propose_lineup':
    case 'apply_lineup':
      return t(`crew.call.${mood}.${tool}`, { count: lineupSize(item) });
    case 'answer':
      return answerTitle(item, isLive, task, t);
    case 'send':
      if (leavesMessage(item)) return t(isLive ? 'crew.call.leaving' : 'crew.call.left', { task });
      return t(`crew.call.${mood}.send`, { task });
    case 'stop':
    case 'close':
    case 'update':
    case 'read':
      return t(`crew.call.${mood}.${tool}`, { task });
    case 'members':
    case 'tasks':
    case 'land':
    case 'notes':
    case 'goals':
    case 'watch':
    case 'ask_user':
    case 'machines':
      return t(`crew.call.${mood}.${tool}`);
    case 'unknown':
      return t(`crew.call.${mood}.unknown`);
  }
}

/** Longest value of a rule a title names; the card shows it whole. */
const RULE_IN_TITLE = 60;

/** 「提議了免問規則：指令開頭 cargo test」, or that it listed them. */
function ruleTitle(call: RuleCall, isLive: boolean, t: TFunction): string {
  if (call.kind === 'list') return t(isLive ? 'crew.call.listingRules' : 'crew.call.listedRules');
  if (isLive) return t('crew.call.proposingRule');
  if (!call.rule) return t('crew.call.proposedRuleBare');
  const { kind, value } = call.rule;
  const shown = [...value];
  return t('crew.call.proposedRule', {
    kind: t(`crew.rules.kinds.${kind}`),
    value: shown.length > RULE_IN_TITLE ? `${shown.slice(0, RULE_IN_TITLE).join('')}…` : value,
  });
}

/**
 * 駕駛員's answer: words, its say on a command or on several at once, a command passed on, or a
 * rule it proposed for its goal.
 */
function answerTitle(item: ToolChild, isLive: boolean, task: string, t: TFunction): string {
  const rule = ruleOfCall(item);
  if (rule) return ruleTitle(rule, isLive, t);
  const decided = decisionsOf(item);
  if (decided) {
    if (isLive) return t('crew.call.decidingMany', { count: decided.length });
    const settled = decided.filter((one) => one.result !== 'refused');
    if (settled.length === 0) return t('crew.call.decidedNone');
    return t('crew.call.decidedMany', { count: settled.length });
  }
  const went = answerWent(item);
  if (isLive) {
    if (went === 'passed_on') return t('crew.call.passingOnTask', { task });
    if (went === 'approved' || went === 'denied') return t('crew.call.decidingTask', { task });
    return t('crew.call.live.answer', { task });
  }
  switch (went) {
    // With no question open, its words went as a message, or nothing was decided.
    case 'message':
      return t('crew.call.done.send', { task });
    case 'nothing':
      return t('crew.call.noQuestion', { task });
    case 'passed_on':
      return t('crew.call.passedOnTask', { task });
    case 'approved':
      return t('crew.call.approvedTask', { task });
    case 'denied':
      return t('crew.call.deniedTask', { task });
    case 'answered':
      return t('crew.call.done.answer', { task });
  }
}

/** What did not happen, as a noun for 「沒有成功：…」. */
function refused(item: ToolChild, tool: CrewTool | 'unknown', t: TFunction): string {
  const rule = tool === 'answer' ? ruleOfCall(item) : null;
  if (rule) return t(rule.kind === 'list' ? 'crew.call.what.rules' : 'crew.call.what.rule');
  if (tool === 'answer' && decisionsOf(item)) return t('crew.call.what.decide');
  return t(`crew.call.what.${tool}`);
}
