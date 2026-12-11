import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { VoiceModel } from '@/ipc/types';
import { ComboBox } from '@/ui/ComboBox';
import { classNames } from '@/ui/classNames';
import { SelectItem } from '@/ui/Select';
import styles from './ModelRow.module.css';
import shared from './VoiceSettings.module.css';

interface ModelOption {
  id: string;
  /** Shown over the id when the service names it otherwise. */
  name: string | null;
  /** The saved model, kept selectable although the service no longer lists it. */
  isMissing: boolean;
}

/** The listed models, the saved one first when the list lacks it, so nothing changes by itself. */
export function modelOptions(models: readonly VoiceModel[], saved: string): ModelOption[] {
  const options = models.map((model) => ({
    id: model.id,
    name: model.name && model.name !== model.id ? model.name : null,
    isMissing: false,
  }));
  if (saved !== '' && !models.some((model) => model.id === saved)) {
    options.unshift({ id: saved, name: null, isMissing: true });
  }
  return options;
}

/** Options whose id or name holds every word typed, case aside. */
export function filterModels(options: readonly ModelOption[], query: string): ModelOption[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...options];
  return options.filter((option) => {
    const text = `${option.id} ${option.name ?? ''}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
}

export interface ModelComboProps {
  models: readonly VoiceModel[];
  /** The saved model; empty when none is chosen. */
  value: string;
  onChange: (model: string) => void;
  isDisabled?: boolean;
  'aria-labelledby': string;
  'aria-describedby'?: string;
}

/**
 * The model, picked from what the service lists: type to narrow the list by id or name, arrows
 * and Return to choose. Only a listed model (or the saved one) can be chosen; typing anything
 * else goes back to the saved model when the field is left.
 */
export function ModelCombo({
  models,
  value,
  onChange,
  isDisabled,
  'aria-labelledby': labelledBy,
  'aria-describedby': describedBy,
}: ModelComboProps) {
  const { t } = useTranslation();
  const [inputValue, setInputValue] = useState(value);
  // What the person typed to narrow the list; null shows all of it.
  const [query, setQuery] = useState<string | null>(null);
  const options = useMemo(() => modelOptions(models, value), [models, value]);
  // The field showing the saved model is no filter: opening it lists everything.
  const isFiltering = query !== null && query !== value;
  const shown = useMemo(
    () => (isFiltering ? filterModels(options, query) : options),
    [isFiltering, options, query],
  );

  useEffect(() => {
    setInputValue(value);
    setQuery(null);
  }, [value]);

  return (
    <ComboBox<ModelOption>
      aria-labelledby={labelledBy}
      aria-describedby={describedBy}
      items={shown}
      inputValue={inputValue}
      onInputChange={(text) => {
        setInputValue(text);
        setQuery(text);
      }}
      selectedKey={value === '' ? null : value}
      onSelectionChange={(key) => {
        if (key === null) return;
        const id = String(key);
        setQuery(null);
        setInputValue(id);
        if (id !== value) onChange(id);
      }}
      onOpenChange={(isOpen) => {
        if (isOpen) return;
        setQuery(null);
        setInputValue(value);
      }}
      placeholder={t('settings.voice.models.placeholder')}
      isDisabled={isDisabled}
      className={classNames(shared.control, styles.combo)}
    >
      {(option) => (
        <SelectItem
          id={option.id}
          textValue={option.id}
          detail={option.name ? <span className={styles.id}>{option.id}</span> : undefined}
        >
          {option.isMissing ? (
            <span className={styles.missing}>
              {t('settings.voice.models.missing', { id: option.id })}
            </span>
          ) : option.name ? (
            option.name
          ) : (
            <span className={styles.id}>{option.id}</span>
          )}
        </SelectItem>
      )}
    </ComboBox>
  );
}
