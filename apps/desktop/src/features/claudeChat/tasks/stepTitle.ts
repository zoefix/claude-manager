import type { TFunction } from 'i18next';
import type { ToolChild } from '../chatModel';
import { field } from '../runs/commandWords';
import { toolTitle } from '../toolActivity';
import { taskKindOf } from './taskModel';

/** One call of a subagent. Another it started may go by a name alone: the line says what that is. */
export function stepTitle(step: ToolChild, isLive: boolean, t: TFunction): string {
  const title = toolTitle(step, isLive, t);
  const isName =
    taskKindOf(step.tool, step.input) === 'agent' &&
    title === field(step.input, 'description').trim() &&
    !field(step.input, 'prompt').trim();
  return isName ? t('chat.tasks.line', { kind: t('chat.tasks.kindAgent'), title }) : title;
}
