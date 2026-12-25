import { Check, FileText } from 'lucide-react';
import { type KeyboardEvent, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage, languageTag } from '@/i18n';
import { hasCommandModifier, isMac } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { KeyHint } from '@/ui/KeyHint';
import { Spinner } from '@/ui/Spinner';
import { StatusDot } from '@/ui/StatusDot';
import styles from './personalization.module.css';

export type EditorStatus = 'saving' | 'saved' | 'unsaved' | 'new' | null;

export interface InstructionsEditorProps {
  /** Names the text for those who hear the screen. */
  label: string;
  path: string;
  text: string;
  bytes: number;
  maxBytes: number;
  status: EditorStatus;
  isDirty: boolean;
  canSave: boolean;
  isSaving: boolean;
  onChange: (text: string) => void;
  onSave: () => void;
  onDiscard: () => void;
}

/** The file's text in a plain monospaced editor, saved with the button or ⌘S. */
export function InstructionsEditor({
  label,
  path,
  text,
  bytes,
  maxBytes,
  status,
  isDirty,
  canSave,
  isSaving,
  onChange,
  onSave,
  onDiscard,
}: InstructionsEditorProps) {
  const { t } = useTranslation();
  const meterId = useId();
  const statusId = useId();
  const locale = languageTag(currentLanguage());
  const share = maxBytes > 0 ? bytes / maxBytes : 0;
  const tone = share > 1 ? 'danger' : share >= 0.9 ? 'warn' : undefined;

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    const isSave = hasCommandModifier(event) && event.key.toLowerCase() === 's';
    if (!isSave || event.altKey || event.shiftKey) return;
    event.preventDefault();
    if (canSave) onSave();
  };

  return (
    <div className={styles.editor}>
      <div className={styles.bar}>
        <span className={styles.file} title={path}>
          <FileText aria-hidden="true" />
          <span className={styles.path}>
            <bdi>{path}</bdi>
          </span>
        </span>
        <span id={statusId} role="status" className={styles.statusSlot}>
          {status && <EditorStatusLabel key={status} status={status} />}
        </span>
      </div>
      <textarea
        className={styles.text}
        value={text}
        aria-label={label}
        aria-describedby={`${meterId} ${statusId}`}
        aria-keyshortcuts={isMac() ? 'Meta+S' : 'Control+S'}
        placeholder={t('accountSettings.personalization.placeholder')}
        spellCheck={false}
        autoCapitalize="off"
        autoComplete="off"
        autoCorrect="off"
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={onKeyDown}
      />
      <div className={styles.bar}>
        <span id={meterId} className={styles.meter} data-tone={tone}>
          <span className={styles.gauge} aria-hidden="true">
            <span className={styles.gaugeFill} style={{ width: `${Math.min(share, 1) * 100}%` }} />
          </span>
          {share > 1
            ? t('accountSettings.personalization.tooLarge', { limit: kilobytes(maxBytes, locale) })
            : t('accountSettings.personalization.size', {
                used: kilobytes(bytes, locale),
                limit: kilobytes(maxBytes, locale),
              })}
        </span>
        <span className={styles.actions}>
          {isDirty && !isSaving && (
            <Button size="small" variant="plain" onPress={onDiscard}>
              {t('accountSettings.personalization.discard')}
            </Button>
          )}
          <Button
            size="small"
            variant="primary"
            isDisabled={!canSave}
            isPending={isSaving}
            onPress={onSave}
          >
            {t('common.save')}
            <KeyHint keys="⌘S" className={styles.shortcut} />
          </Button>
        </span>
      </div>
    </div>
  );
}

function EditorStatusLabel({ status }: { status: Exclude<EditorStatus, null> }) {
  const { t } = useTranslation();
  switch (status) {
    case 'saving':
      return (
        <span className={styles.status}>
          <Spinner size="small" />
          {t('accountSettings.personalization.saving')}
        </span>
      );
    case 'saved':
      return (
        <span className={styles.status} data-tone="ok">
          <Check aria-hidden="true" />
          {t('accountSettings.personalization.saved')}
        </span>
      );
    case 'unsaved':
      return (
        <span className={styles.status} data-tone="warn">
          <StatusDot tone="warn" size="small" />
          {t('accountSettings.personalization.unsaved')}
        </span>
      );
    case 'new':
      return (
        <span className={styles.status}>{t('accountSettings.personalization.notCreated')}</span>
      );
  }
}

/** Sizes against the limit, in units of 1,024 bytes: "4.2 KB", "256 KB". */
function kilobytes(bytes: number, locale: string): string {
  const value = bytes / 1024;
  const digits = value > 0 && value < 10 ? 1 : 0;
  const number = new Intl.NumberFormat(locale, {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  }).format(value);
  return `${number} KB`;
}
