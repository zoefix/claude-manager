// Calls the person, or a rule in their stead, turned down: they never ran, so each is told by what
// was not done. Only Codex tells of those; a call Claude was denied comes back as a failure.
import type { TFunction } from 'i18next';
import { closeUp } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';
import { isCrewCall } from '../crew/isCrewCall';
import { isMemberCall } from '../crew/memberCalls';
import { shellOf } from '../runs/commandWords';
import { type ToolVerb, toolLabel, toolTarget, toolVerb } from '../toolSummary';
import { isCommand } from './hostCommand';

/** Whether a tool goes by a name people know: the app's own do not, nor do the agent's. */
export const isNamedTool = (tool: string) =>
  toolVerb(tool) === 'use' && !isCrewCall(tool) && !isMemberCall(tool);

const isChange = (verb: ToolVerb): verb is 'edit' | 'write' => verb === 'edit' || verb === 'write';

/** 「沒有執行 npm publish」. */
export const notRun = (what: string, t: TFunction) =>
  closeUp(t('codex.chat.turnedDown.run', { target: what }), what);

/** 「沒有使用 notes · add」. */
export const notUsed = (tool: string, t: TFunction) =>
  isNamedTool(tool)
    ? t('codex.chat.turnedDown.use', { name: toolLabel(tool) })
    : t('codex.chat.turnedDown.step');

/** One such call in a line of its own, by the words a call that did it goes by. */
export function turnedDownTitle(item: ToolChild, t: TFunction): string {
  if (isCommand(item)) {
    const { line, about } = shellOf(item);
    const what = about ? t('chat.runs.about', { name: about.by, about: about.words }) : line;
    if (what) return notRun(what, t);
  }
  const verb = toolVerb(item.tool);
  const target = toolTarget(item.input).short;
  if (target && isChange(verb)) return t(`chat.notDone.${verb}`, { target });
  return notUsed(item.tool, t);
}

/** Under that line: that it was not allowed, and what this left undone. */
export const turnedDownNote = ({ tool }: ToolChild, t: TFunction) =>
  isChange(toolVerb(tool))
    ? t('codex.chat.turnedDown.unchanged')
    : t('codex.chat.turnedDown.notRun');
