import { type ReactNode, useId } from 'react';
import { Radio } from 'react-aria-components';
import type { StartSide } from '@/app/uiPreferences';
import { ChoiceMark } from '@/ui/ChoiceMark';
import { SideArt } from './SideArt';
import styles from './SideCard.module.css';

export interface SideCardProps {
  side: StartSide;
  name: string;
  summary: string;
  /** What starting this way does, or why it can't now. */
  detail: string;
  detailIcon?: ReactNode;
  /** `blocked` when the card can't be picked; `note` for something to know first. */
  detailTone?: 'note' | 'blocked';
  isDisabled?: boolean;
  autoFocus?: boolean;
  /** Return on the card: start the side chosen. */
  onEnter: () => void;
}

/**
 * One way to use the account, as a large card in the choice: its picture, its name and a mark
 * that fills when chosen, then a line on what it is and one on what happens.
 */
export function SideCard({
  side,
  name,
  summary,
  detail,
  detailIcon,
  detailTone,
  isDisabled = false,
  autoFocus,
  onEnter,
}: SideCardProps) {
  const id = useId();
  return (
    <Radio
      value={side}
      isDisabled={isDisabled}
      autoFocus={autoFocus}
      aria-label={name}
      aria-describedby={`${id}-summary ${id}-detail`}
      className={styles.card}
      data-side={side}
      onKeyDown={(event) => {
        // Arrows still reach the group, which moves the choice.
        if (event.key !== 'Enter' || event.nativeEvent.isComposing) {
          event.continuePropagation();
          return;
        }
        event.preventDefault();
        onEnter();
      }}
    >
      {({ isSelected }) => (
        <>
          <span className={styles.well}>
            <SideArt side={side} isSelected={isSelected} isDisabled={isDisabled} />
          </span>
          <span className={styles.head}>
            <span className={styles.name}>{name}</span>
            <ChoiceMark isSelected={isSelected} isDisabled={isDisabled} />
          </span>
          <span id={`${id}-summary`} className={styles.summary}>
            {summary}
          </span>
          <span id={`${id}-detail`} className={styles.detail} data-tone={detailTone}>
            {detailIcon && (
              <span className={styles.detailIcon} aria-hidden="true">
                {detailIcon}
              </span>
            )}
            <span>{detail}</span>
          </span>
        </>
      )}
    </Radio>
  );
}
