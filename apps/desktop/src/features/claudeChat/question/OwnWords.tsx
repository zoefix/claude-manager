import type { ComponentProps } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '../kit/isComposing';
import styles from '../PermissionCard.module.css';

export interface OwnWordsProps {
  label: string;
  value: string;
  /** The question has no options: else the field stands under the one that opens it. */
  isAlone: boolean;
  onChange: (value: string) => void;
  onSubmit: () => void;
  /** Esc: where the keyboard goes from here; out of the field where nothing is given. */
  onLeave?: () => void;
}

/** The field for an answer in the person's own words. */
export function OwnWords({
  label,
  value,
  isAlone,
  onChange,
  onSubmit,
  onLeave,
  field,
}: OwnWordsProps & {
  /** What the field is given besides. */
  field?: Omit<ComponentProps<'input'>, 'className' | 'value' | 'onChange' | 'onKeyDown'>;
}) {
  const { t } = useTranslation();
  return (
    <input
      {...field}
      className={styles.input}
      data-other={isAlone ? undefined : true}
      aria-label={label}
      placeholder={t('chat.question.otherPlaceholder')}
      value={value}
      onChange={(event) => onChange(event.target.value)}
      onKeyDown={(event) => {
        if (isComposing(event)) return;
        if (event.key === 'Enter' && !event.shiftKey) {
          event.preventDefault();
          onSubmit();
        } else if (event.key === 'Escape') {
          // Leaves the field only: unhandled, Esc would stop the turn.
          event.preventDefault();
          if (onLeave) onLeave();
          else event.currentTarget.blur();
        }
      }}
    />
  );
}
