// A goal's rules (docs/crew.md〈指令核准〉): what each lets members run without asking, as 駕駛員
// writes one (`prefix:cargo test`) and as the person reads it.
import type { CrewGoal, CrewRule, CrewRuleKind } from '@/ipc/types';

export const RULE_KINDS: readonly CrewRuleKind[] = ['exact', 'prefix', 'read', 'tool'];

/** What a prefix rule never lets through, besides a backquote and a new line. */
export const SHELL_SYNTAX = '; | & $ ( ) < >';

export interface WrittenRule {
  kind: CrewRuleKind;
  value: string;
}

/** `prefix:cargo test` as its kind and value; null when it names none of the kinds. */
export function writtenRule(text: string): WrittenRule | null {
  const at = text.indexOf(':');
  if (at < 0) return null;
  const kind = RULE_KINDS.find((one) => one === text.slice(0, at).trim());
  return kind ? { kind, value: text.slice(at + 1).trim() } : null;
}

/** The goal's rules that wait for the person, then those in force, each oldest first. */
export function rulesOf(goal: Pick<CrewGoal, 'rules'>): {
  proposed: CrewRule[];
  active: CrewRule[];
} {
  const rules = goal.rules ?? [];
  return {
    proposed: rules.filter((rule) => rule.state === 'proposed'),
    active: rules.filter((rule) => rule.state === 'active'),
  };
}
