// A crew call as one line of plain words, naming tasks by title: 「看了 3 個任務」, 「停下了「登入頁」」.
// A tool this version does not know is 「安排了協作」; no tool's own name is ever shown.
import type { TFunction } from 'i18next';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';
import { boardCallOf } from './boardCall';
import {
  answerWent,
  type CrewTool,
  crewToolOf,
  decisionsOf,
  leavesMessage,
  lineupSize,
  memberOfCall,
  mergedTasks,
  refusalIn,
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
    case 'board':
      return boardTitle(item, isLive, t);
    case 'unknown':
      return t(`crew.call.${mood}.unknown`);
  }
}

/** 駕駛員 on the board: 「看了討論板」, 「在討論板回覆了」, 「在討論板決定了」. */
export function boardTitle(item: ToolChild, isLive: boolean, t: TFunction): string {
  const call = boardCallOf(item);
  const mood = isLive ? 'live' : 'done';
  if (call.op === 'settle') {
    const state = call.state ?? 'closed';
    return t(`crew.board.call.${mood}.${state}`);
  }
  if (call.op !== 'post' || call.kind === null) return t(`crew.board.call.${mood}.read`);
  // The same words within half an hour: the daemon posted nothing.
  if (call.isRepeated && !isLive) return t('crew.board.call.repeated');
  if (call.kind === 'warning' && !isLive) {
    if (call.isToAll) return t('crew.board.call.warnedAll');
    const count = call.reached.length || call.to.length;
    if (count > 0) return t('crew.board.call.warnedCount', { count });
  }
  if (call.kind === 'question' && !isLive) {
    const [name] = call.reached.length > 0 ? call.reached : call.to;
    if (name) return t('crew.board.call.askedName', { name: spacedName(name) });
    if (call.isToLead)
      return t('crew.board.call.askedName', { name: spacedName(t('crew.lead.name')) });
  }
  return t(`crew.board.call.${mood}.${call.kind}`);
}

/** 駕駛員's answer: words, its say on a command or on several at once, or a command passed on. */
function answerTitle(item: ToolChild, isLive: boolean, task: string, t: TFunction): string {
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
  if (tool === 'answer' && decisionsOf(item)) return t('crew.call.what.decide');
  if (tool === 'board') return t('crew.board.call.what');
  return t(`crew.call.what.${tool}`);
}
