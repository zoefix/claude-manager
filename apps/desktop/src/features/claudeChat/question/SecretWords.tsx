import { Eye, EyeOff } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ChatIconButton } from '../kit/ChatButton';
import { ICON_SM } from '../kit/icons';
import { OwnWords, type OwnWordsProps } from './OwnWords';
import styles from './SecretWords.module.css';

/** The field for an answer that is a secret: hidden as it is typed, with where it goes under it. */
export function SecretWords({
  name,
  isAlone,
  ...words
}: OwnWordsProps & {
  /** Who asks. */
  name: string;
}) {
  const { t } = useTranslation();
  const note = useId();
  const [isRevealed, setRevealed] = useState(false);
  return (
    <div className={styles.secret} data-other={isAlone ? undefined : true}>
      <div className={styles.field}>
        <OwnWords
          {...words}
          isAlone
          field={{
            type: isRevealed ? 'text' : 'password',
            'aria-describedby': note,
            autoCapitalize: 'off',
            autoComplete: 'off',
            autoCorrect: 'off',
            spellCheck: false,
          }}
        />
        <span className={styles.reveal}>
          <ChatIconButton
            size="small"
            label={isRevealed ? t('chat.question.hideAnswer') : t('chat.question.showAnswer')}
            icon={isRevealed ? <EyeOff {...ICON_SM} /> : <Eye {...ICON_SM} />}
            // The person types on.
            preventFocusOnPress
            onPress={() => setRevealed(!isRevealed)}
          />
        </span>
      </div>
      <p id={note} className={styles.note}>
        {t('chat.question.secretNote', { name })}
      </p>
    </div>
  );
}
