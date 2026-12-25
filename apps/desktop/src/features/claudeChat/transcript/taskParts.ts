import type { ToolItem } from '../chatModel';
import { taskKindOf } from '../tasks/taskModel';

/** Calls that started work of their own, each run of them drawn its own way. */
export type TaskPart =
  /** Work the tasks panel lists, or is about to. */
  | { kind: 'line'; id: string; tools: readonly ToolItem[] }
  /** A subagent it does not list: its line opens in place. */
  | { kind: 'past'; id: string; tool: ToolItem }
  /** The rest say themselves what became of them, as one that never started. */
  | { kind: 'calls'; id: string; tools: readonly ToolItem[] };

function kindOf(tool: ToolItem, listed: ReadonlySet<string>): TaskPart['kind'] {
  if (listed.has(tool.id) || tool.state === 'running') return 'line';
  const isAgent = taskKindOf(tool.tool, tool.input) === 'agent';
  return isAgent && tool.state === 'done' ? 'past' : 'calls';
}

/** `tools` in their order, as the parts of their row; `listed` holds the ids of the panel's. */
export function taskParts(
  tools: readonly ToolItem[],
  listed: ReadonlySet<string>,
): readonly TaskPart[] {
  const parts: TaskPart[] = [];
  for (const tool of tools) {
    const kind = kindOf(tool, listed);
    const last = parts.at(-1);
    if (kind === 'past') parts.push({ kind, id: tool.id, tool });
    else if (last?.kind === kind) {
      parts[parts.length - 1] = { ...last, tools: [...last.tools, tool] };
    } else parts.push({ kind, id: tool.id, tools: [tool] });
  }
  return parts;
}
