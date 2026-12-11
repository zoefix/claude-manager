import { ChevronRight } from 'lucide-react';
import type { ReactNode } from 'react';
import { Checkbox } from '@/ui/Checkbox';
import type { SelectionMark } from '../model/selection';
import styles from './GroupHead.module.css';

export type HeadTone = 'live' | 'ok' | 'danger' | 'lead' | 'quiet';

/** The box beside a heading while tasks are picked: all of the group, some or none. */
export interface HeadCheck {
  label: string;
  mark: SelectionMark;
  onChange: (isSelected: boolean) => void;
}

/** Takes the box's mark as a checkbox shows it. */
export function PickAll({ check, className }: { check: HeadCheck; className?: string }) {
  return (
    <Checkbox
      className={className}
      aria-label={check.label}
      isSelected={check.mark === 'all'}
      isIndeterminate={check.mark === 'some'}
      onChange={check.onChange}
    />
  );
}

/**
 * A group's heading: a disclosure that says its tone (or a member's face), name and count, and
 * while tasks are picked a box for all of it first.
 */
export function GroupHead({
  id,
  name,
  label,
  count,
  isOpen,
  tone = 'quiet',
  face,
  aside,
  note,
  check,
  controls,
  onToggle,
}: {
  /** The group's key, which ← on one of its rows goes back to. */
  id: string;
  /** The id of what it folds, where that is one element. */
  controls?: string | undefined;
  name: string;
  /** The heading in full, for a screen reader. */
  label: string;
  count: string;
  isOpen: boolean;
  tone?: HeadTone;
  face?: ReactNode;
  /** A word before the count, such as how many stopped. */
  aside?: string | undefined;
  /** A quieter one, such as how many subagents run. */
  note?: string | undefined;
  check?: HeadCheck | undefined;
  onToggle: () => void;
}) {
  return (
    <div className={styles.line}>
      {check && <PickAll check={check} className={styles.check} />}
      <h3 className={styles.heading}>
        <button
          type="button"
          className={styles.head}
          data-group-head={id}
          data-tone={tone}
          aria-expanded={isOpen}
          aria-controls={controls}
          aria-label={label}
          onClick={onToggle}
        >
          <ChevronRight className={styles.chevron} aria-hidden="true" />
          {face ?? <span className={styles.dot} aria-hidden="true" />}
          <span className={styles.name}>{name}</span>
          {note && <span className={styles.note}>{note}</span>}
          {aside && <span className={styles.aside}>{aside}</span>}
          <span className={styles.count}>{count}</span>
        </button>
      </h3>
    </div>
  );
}
