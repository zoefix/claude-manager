import { Check } from 'lucide-react';
import styles from './ChoiceMark.module.css';

export interface ChoiceMarkProps {
  isSelected: boolean;
  isDisabled?: boolean;
  size?: 'regular' | 'small';
}

/** Shows that a card or tile is chosen; the control it stands in says so to a screen reader. */
export function ChoiceMark({ isSelected, isDisabled, size = 'regular' }: ChoiceMarkProps) {
  return (
    <span
      className={styles.mark}
      data-size={size}
      data-selected={isSelected || undefined}
      data-disabled={isDisabled || undefined}
      aria-hidden="true"
    >
      <Check />
    </span>
  );
}
