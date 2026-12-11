import { type ReactNode, type Ref, useEffect, useState } from 'react';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { classNames } from '@/ui/classNames';
import { TextField } from '@/ui/TextField';
import styles from './VoiceSettings.module.css';

export interface CommitFieldProps {
  /** What is saved. */
  value: string;
  /** The problem with what is typed, or null; nothing with a problem is ever saved. */
  problem: (text: string) => string | null;
  onCommit: (text: string) => void;
  /** A label of its own; otherwise the row's label names it. */
  label?: string;
  'aria-labelledby'?: string;
  'aria-describedby'?: string;
  placeholder?: string;
  isMono?: boolean;
  isDisabled?: boolean;
  maxLength?: number;
  trailing?: ReactNode;
  width?: 'regular' | 'narrow' | 'fill';
  /** The placeholder is words, not a value: drawn in the interface's font in a mono field. */
  hasWordsPlaceholder?: boolean;
  inputRef?: Ref<HTMLInputElement>;
}

/**
 * A text setting saved when the field is left or Return is pressed, as other settings rows do;
 * Esc puts back what is saved. A problem shows once the person tries to save, and then follows
 * the typing until it is gone.
 */
export function CommitField({
  value,
  problem,
  onCommit,
  placeholder,
  isMono,
  isDisabled,
  maxLength,
  trailing,
  width = 'regular',
  label,
  inputRef,
  hasWordsPlaceholder,
  'aria-labelledby': labelledBy,
  'aria-describedby': describedBy,
}: CommitFieldProps) {
  const [draft, setDraft] = useState(value);
  const [isDirty, setDirty] = useState(false);
  const [isChecked, setChecked] = useState(false);

  // What another window or a restore saved shows here, unless the person is mid-edit.
  useEffect(() => {
    if (!isDirty) setDraft(value);
  }, [value, isDirty]);

  const shown = isChecked ? problem(draft) : null;
  const commit = () => {
    if (!isDirty) return;
    setChecked(true);
    if (problem(draft) !== null) return;
    setDirty(false);
    setChecked(false);
    if (draft !== value) onCommit(draft);
  };
  const revert = () => {
    setDraft(value);
    setDirty(false);
    setChecked(false);
  };

  return (
    <TextField
      label={label}
      inputRef={inputRef}
      aria-labelledby={labelledBy}
      aria-describedby={describedBy}
      value={draft}
      placeholder={placeholder}
      isMono={isMono}
      isDisabled={isDisabled}
      maxLength={maxLength}
      trailing={trailing}
      errorMessage={shown}
      isInvalid={shown !== null}
      onChange={(text) => {
        setDraft(text);
        setDirty(true);
      }}
      onBlur={commit}
      onKeyDown={(event) => {
        if (isComposing(event)) return;
        if (event.key === 'Escape' && isDirty) {
          revert();
          return;
        }
        if (event.key === 'Enter') commit();
        event.continuePropagation();
      }}
      autoComplete="off"
      spellCheck="false"
      className={classNames(
        width === 'fill' ? undefined : styles.control,
        width === 'narrow' && styles.narrow,
        hasWordsPlaceholder && styles.wordsPlaceholder,
      )}
    />
  );
}
