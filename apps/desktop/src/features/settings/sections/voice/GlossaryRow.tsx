import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { VoicePreferences } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { TextArea } from '@/ui/TextArea';
import type { VoiceChoices } from './useVoice';
import styles from './VoiceSettings.module.css';
import {
  type GlossaryProblem,
  MAX_GLOSSARY_TERM,
  MAX_GLOSSARY_TERMS,
  parseGlossary,
} from './validation';

function sameTerms(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((term, index) => term === b[index]);
}

/**
 * Words to hear and to keep as written, one a line: recognition takes them as hot words and
 * polishing keeps their spelling. Saved when the field is left, tidied as the daemon does.
 */
export function GlossaryRow({
  voice,
  choices,
}: {
  voice: VoicePreferences;
  choices: VoiceChoices;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const labelId = useId();
  const noteId = useId();
  const saved = voice.glossary;
  const [draft, setDraft] = useState(() => saved.join('\n'));
  const [isDirty, setDirty] = useState(false);
  const [isChecked, setChecked] = useState(false);

  useEffect(() => {
    if (!isDirty) setDraft(saved.join('\n'));
  }, [saved, isDirty]);

  const { terms, problem } = parseGlossary(draft);
  const describe = (found: GlossaryProblem) =>
    found.kind === 'tooMany'
      ? t('settings.voice.glossary.problems.tooMany', {
          count: found.count,
          max: MAX_GLOSSARY_TERMS,
        })
      : t(`settings.voice.glossary.problems.${found.kind}`, {
          line: found.line,
          max: MAX_GLOSSARY_TERM,
        });
  const shown = isChecked && problem ? describe(problem) : null;

  const commit = () => {
    if (!isDirty) return;
    setChecked(true);
    if (problem) return;
    setDirty(false);
    setChecked(false);
    setDraft(terms.join('\n'));
    if (!sameTerms(terms, saved)) choices.change((current) => ({ ...current, glossary: terms }));
  };

  return (
    <SettingsGroup title={t('settings.voice.glossary.title')}>
      <SettingsRow
        layout="stacked"
        label={
          <span className={styles.stackedLabel}>
            <span id={labelId}>{t('settings.voice.glossary.label')}</span>
            <span
              className={styles.counter}
              data-over={terms.length > MAX_GLOSSARY_TERMS || undefined}
              aria-hidden="true"
            >
              {t('settings.voice.glossary.count', {
                count: format.number(terms.length),
                max: format.number(MAX_GLOSSARY_TERMS),
              })}
            </span>
          </span>
        }
        description={t('settings.voice.glossary.note')}
        descriptionId={noteId}
      >
        <TextArea
          aria-labelledby={labelId}
          aria-describedby={noteId}
          value={draft}
          rows={5}
          placeholder={t('settings.voice.glossary.placeholder')}
          errorMessage={shown}
          isInvalid={shown !== null}
          onChange={(text) => {
            setDraft(text);
            setDirty(true);
          }}
          onBlur={commit}
          onKeyDown={(event) => {
            if (event.key === 'Escape' && isDirty) {
              setDraft(saved.join('\n'));
              setDirty(false);
              setChecked(false);
              return;
            }
            event.continuePropagation();
          }}
          spellCheck="false"
          className={styles.wide}
        />
      </SettingsRow>
    </SettingsGroup>
  );
}
