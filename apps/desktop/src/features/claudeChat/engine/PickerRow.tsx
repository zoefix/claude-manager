import { Check } from 'lucide-react';
import type { ReactNode } from 'react';
import { MenuItem, Text } from 'react-aria-components';
import { StatusDot, type StatusTone } from '@/ui/StatusDot';
import { ICON_SM } from '../kit/icons';
import styles from './PickerRow.module.css';

/** What is said under a row's name; `tone` marks what is not simply ready. */
export interface PickerStanding {
  text: string;
  tone?: StatusTone;
}

/** A choice of whom a conversation works with: its mark in a tile, its name and how it stands. */
export function PickerRow({
  id,
  label,
  mark,
  tag,
  standing,
  isDisabled,
}: {
  id: string;
  label: string;
  mark: ReactNode;
  /** Beside the name, for what sets this one apart. */
  tag?: string;
  standing: PickerStanding;
  isDisabled?: boolean;
}) {
  const { text, tone } = standing;
  return (
    <MenuItem
      id={id}
      textValue={label}
      aria-label={label}
      isDisabled={isDisabled}
      className={styles.item}
    >
      {({ isSelected }) => (
        <>
          <span className={styles.tile} aria-hidden="true">
            {mark}
          </span>
          <span className={styles.words}>
            <span className={styles.name}>
              {label}
              {tag && <span className={styles.tag}>{tag}</span>}
            </span>
            <Text slot="description" className={styles.detail}>
              {tone && <StatusDot tone={tone} size="small" className={styles.dot} />}
              {text}
            </Text>
          </span>
          <Check
            {...ICON_SM}
            className={styles.check}
            data-on={isSelected || undefined}
            aria-hidden="true"
          />
        </>
      )}
    </MenuItem>
  );
}
