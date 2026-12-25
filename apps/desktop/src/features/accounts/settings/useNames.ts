import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';

/** Puts names together as a sentence has them: 「Claude 和 Codex」, and an only one as it is. */
export function useNames(): (names: readonly string[]) => string {
  const { t } = useTranslation();
  const format = useFormat();
  return (names) => {
    const last = names.at(-1) ?? '';
    const others = names.slice(0, -1);
    return others.length > 0
      ? t('accountSettings.names', { names: format.list(others), last })
      : last;
  };
}
