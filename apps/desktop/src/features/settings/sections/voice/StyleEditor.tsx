import { RotateCcw, Trash2 } from 'lucide-react';
import { type RefObject, useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { VoiceStyle } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { TextArea } from '@/ui/TextArea';
import { CommitField } from './CommitField';
import styles from './StylesGroup.module.css';
import { builtinName, isRawStyle } from './styleList';
import {
  characterCount,
  MAX_STYLE_NAME,
  MAX_STYLE_PROMPT,
  styleNameProblem,
  stylePromptProblem,
} from './validation';

export interface StyleEditorProps {
  style: VoiceStyle;
  /** What the model is told: the shipped text for an unedited built-in; undefined until read. */
  prompt: string | undefined;
  /** A built-in style the person changed, which 「還原預設」 puts back. */
  isEdited: boolean;
  onEdit: (patch: Partial<Pick<VoiceStyle, 'name' | 'prompt'>>) => void;
  onRestore: () => void;
  onDelete: () => void;
  nameRef?: RefObject<HTMLInputElement | null>;
}

/** What the style is called and what the language model is told, saved as each field is left. */
export function StyleEditor({
  style,
  prompt: saved,
  isEdited,
  onEdit,
  onRestore,
  onDelete,
  nameRef,
}: StyleEditorProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const counterId = useId();
  const [prompt, setPrompt] = useState(saved ?? '');
  const [isDirty, setDirty] = useState(false);
  const [isChecked, setChecked] = useState(false);
  const fallbackName = builtinName(style.id, t);
  const isReading = saved === undefined;
  const hasRestored = useRef(false);

  // 「還原預設」 goes once there is nothing to put back; focus stays in the editor.
  useEffect(() => {
    if (isEdited || !hasRestored.current) return;
    hasRestored.current = false;
    nameRef?.current?.focus();
  }, [isEdited, nameRef]);

  useEffect(() => {
    if (!isDirty) setPrompt(saved ?? '');
  }, [saved, isDirty]);

  const promptProblem = stylePromptProblem(prompt);
  const shownProblem =
    isChecked && promptProblem
      ? t(`settings.voice.styles.problems.prompt.${promptProblem}`, { max: MAX_STYLE_PROMPT })
      : null;
  const count = characterCount(prompt);
  const commitPrompt = () => {
    if (!isDirty) return;
    setChecked(true);
    if (promptProblem) return;
    setDirty(false);
    setChecked(false);
    if (prompt !== saved) onEdit({ prompt });
  };

  return (
    <div className={styles.editor}>
      <CommitField
        label={t('settings.voice.styles.name')}
        inputRef={nameRef}
        value={style.name}
        placeholder={fallbackName ?? undefined}
        // In UTF-16 units, which an emoji takes two of; the check counts characters.
        maxLength={MAX_STYLE_NAME * 2}
        width="fill"
        problem={(text) => {
          const found = styleNameProblem(text, style.isBuiltin);
          return (
            found && t(`settings.voice.styles.problems.name.${found}`, { max: MAX_STYLE_NAME })
          );
        }}
        onCommit={(text) => onEdit({ name: text.trim() })}
      />
      {isRawStyle(style) ? (
        <p className={styles.editorNote}>{t('settings.voice.styles.rawNote')}</p>
      ) : (
        <div className={styles.promptField}>
          <TextArea
            label={t('settings.voice.styles.prompt')}
            aria-describedby={counterId}
            value={prompt}
            rows={9}
            isDisabled={isReading}
            placeholder={
              isReading ? t('common.loading') : t('settings.voice.styles.promptPlaceholder')
            }
            errorMessage={shownProblem}
            isInvalid={shownProblem !== null}
            onChange={(text) => {
              setPrompt(text);
              setDirty(true);
            }}
            onBlur={commitPrompt}
            onKeyDown={(event) => {
              if (event.key === 'Escape' && isDirty) {
                setPrompt(saved ?? '');
                setDirty(false);
                setChecked(false);
                return;
              }
              event.continuePropagation();
            }}
          />
          <span
            id={counterId}
            className={styles.promptCounter}
            data-over={count > MAX_STYLE_PROMPT || undefined}
          >
            {t('settings.voice.styles.promptCount', {
              count: format.number(count),
              max: format.number(MAX_STYLE_PROMPT),
            })}
          </span>
        </div>
      )}
      {!style.isBuiltin ? (
        <div className={styles.editorActions}>
          <Button size="small" tone="danger" icon={<Trash2 />} onPress={onDelete}>
            {t('settings.voice.styles.deleteEllipsis')}
          </Button>
        </div>
      ) : (
        isEdited && (
          <div className={styles.editorActions}>
            <Button
              size="small"
              icon={<RotateCcw />}
              onPress={() => {
                hasRestored.current = true;
                onRestore();
              }}
            >
              {t('settings.voice.styles.restore')}
            </Button>
          </div>
        )
      )}
    </div>
  );
}
