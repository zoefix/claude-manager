import { CornerDownRight } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { shortcutLabel } from '@/lib/platform';
import { ChatIconButton } from '../kit/ChatButton';
import { ICON } from '../kit/icons';
import styles from './TellNowButton.module.css';

export const TELL_NOW_KEYS = '⌥↩';

/** Beside Send while a turn runs: what is in the box reaches the agent without stopping it. */
export function TellNowButton({
  isDisabled,
  onPress,
}: {
  isDisabled: boolean;
  onPress: () => void;
}) {
  const { t } = useTranslation();
  return (
    <span className={styles.tell}>
      <ChatIconButton
        label={t('codex.chat.queue.tellNow')}
        hint={t('codex.chat.queue.tellNowHint')}
        keys={shortcutLabel(TELL_NOW_KEYS)}
        icon={<CornerDownRight {...ICON} />}
        isDisabled={isDisabled}
        onPress={onPress}
      />
    </span>
  );
}
