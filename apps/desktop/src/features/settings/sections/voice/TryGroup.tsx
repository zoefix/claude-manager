import { Sparkles } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import type { ApiError, VoicePreferences, VoiceResult } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { TextArea } from '@/ui/TextArea';
import { styleName } from './styleList';
import styles from './TryGroup.module.css';
import { useSeconds } from './useSeconds';
import type { VoiceChoices } from './useVoice';
import shared from './VoiceSettings.module.css';
import { byteLength, MAX_POLISH_BYTES } from './validation';

type Outcome =
  | { kind: 'done'; result: VoiceResult; style: string }
  | { kind: 'failed'; error: ApiError };

/**
 * 「試試看」: text typed as if spoken, polished in a chosen style (`voice.polish`), with how long
 * it took. Nothing is filled in anywhere.
 */
export function TryGroup({ voice, choices }: { voice: VoicePreferences; choices: VoiceChoices }) {
  const { t } = useTranslation();
  const seconds = useSeconds();
  const styleLabel = useId();
  const sampleLabel = useId();
  const resultId = useId();
  const [text, setText] = useState('');
  // Follows the style in use until the person picks another here.
  const [picked, setPicked] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const polish = useDaemonMutation('voice.polish');
  const styleId =
    picked && voice.styles.some((style) => style.id === picked) ? picked : voice.activeStyle;
  const isTooLong = byteLength(text) > MAX_POLISH_BYTES;

  const run = async () => {
    await choices.whenSaved();
    try {
      const result = await polish.mutateAsync({ text, style: styleId });
      setOutcome({ kind: 'done', result, style: styleId });
    } catch (error) {
      setOutcome({ kind: 'failed', error: toApiError(error) });
    }
  };

  // The result keeps the name of the style it was polished in, whatever is picked since.
  const usedStyle =
    outcome?.kind === 'done' ? voice.styles.find((style) => style.id === outcome.style) : undefined;
  return (
    <SettingsGroup title={t('settings.voice.try.title')}>
      <SettingsRow label={t('settings.voice.try.style')} labelId={styleLabel}>
        <Select<string>
          aria-labelledby={styleLabel}
          value={styleId}
          onChange={setPicked}
          width="auto"
        >
          {voice.styles.map((style) => {
            const name = styleName(style, t);
            return (
              <SelectItem key={style.id} id={style.id} textValue={name}>
                {name}
              </SelectItem>
            );
          })}
        </Select>
      </SettingsRow>
      <SettingsRow layout="stacked" label={t('settings.voice.try.sample')} labelId={sampleLabel}>
        <div className={styles.tryBody}>
          <TextArea
            aria-labelledby={sampleLabel}
            value={text}
            rows={3}
            placeholder={t('settings.voice.try.samplePlaceholder')}
            errorMessage={isTooLong ? t('settings.voice.try.tooLong') : null}
            isInvalid={isTooLong}
            onChange={setText}
            className={shared.wide}
          />
          <div className={styles.tryActions}>
            <Button
              icon={<Sparkles />}
              isDisabled={text.trim() === '' || isTooLong}
              isPending={polish.isPending}
              aria-describedby={outcome ? resultId : undefined}
              onPress={() => void run()}
            >
              {t('settings.voice.try.run')}
            </Button>
          </div>
          <div id={resultId} role="status" className={styles.tryResult}>
            {outcome?.kind === 'done' && (
              <TryResult
                result={outcome.result}
                isRaw={outcome.style === 'raw'}
                seconds={seconds}
                styleName={usedStyle ? styleName(usedStyle, t) : ''}
              />
            )}
            {outcome?.kind === 'failed' && <ErrorNotice error={outcome.error} />}
          </div>
        </div>
      </SettingsRow>
    </SettingsGroup>
  );
}

function TryResult({
  result,
  isRaw,
  seconds,
  styleName: name,
}: {
  result: VoiceResult;
  isRaw: boolean;
  seconds: (milliseconds: number) => string;
  styleName: string;
}) {
  const { t } = useTranslation();
  const host = useHost();
  const meta = result.isPolished
    ? t('settings.voice.try.timing', { time: seconds(result.polishMs), style: name })
    : isRaw
      ? t('settings.voice.try.raw')
      : t('settings.voice.try.notPolished', {
          reason: t(`settings.voice.polishErrors.${result.polishError ?? 'serviceFailed'}`),
        });
  return (
    <figure className={styles.resultCard} data-polished={result.isPolished || undefined}>
      <figcaption
        className={styles.resultMeta}
        data-tone={result.isPolished || isRaw ? undefined : 'warn'}
      >
        <span>{meta}</span>
        <CopyButton
          size="small"
          label={t('settings.voice.try.copy')}
          confirmsInTooltip
          onCopy={() => host.copyText(result.text)}
        />
      </figcaption>
      <p className={styles.resultText}>{result.text}</p>
    </figure>
  );
}
