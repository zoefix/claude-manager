import { SquareTerminal, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { TalkButton } from '../ui/TalkButton';
import styles from './QuestionCard.module.css';
import type { HeldMenu } from './useHeldMenu';

/**
 * What a menu of Claude Code's own that holds the task's terminal shows, as it showed it there,
 * and the one way out the card offers: Esc, which picks none of its options.
 */
export function HeldMenuCard({
  menu,
  onShowTerminal,
}: {
  menu: HeldMenu;
  onShowTerminal?: (() => void) | undefined;
}) {
  const { t } = useTranslation();
  const { prompt } = menu;
  const options = prompt?.options ?? [];
  return (
    <>
      <p className={styles.text}>{t('crewTask.question.menuHint')}</p>
      {prompt && (
        <figure className={styles.menu}>
          <figcaption className={styles.menuTitle}>{prompt.title}</figcaption>
          {options.length > 0 && (
            <ol className={styles.menuOptions}>
              {options.map((option) => (
                <li
                  key={option.number}
                  className={styles.menuOption}
                  data-selected={option.isSelected === true || undefined}
                >
                  <span className={styles.menuNumber} aria-hidden="true">
                    {option.isSelected ? '❯' : ''}
                    {option.number}.
                  </span>
                  <span className={styles.menuText}>{option.text}</span>
                  {option.isSelected && (
                    <span className={styles.menuSelected}>{t('crewTask.question.selected')}</span>
                  )}
                </li>
              ))}
            </ol>
          )}
        </figure>
      )}
      <div className={styles.actions}>
        <TalkButton
          variant="primary"
          size="small"
          icon={<X size={13} strokeWidth={2.2} aria-hidden="true" />}
          isPending={menu.isClosing}
          onPress={menu.close}
        >
          {t('crewTask.question.closeMenu')}
        </TalkButton>
        {onShowTerminal && (
          <TalkButton
            size="small"
            icon={<SquareTerminal size={13} strokeWidth={2} aria-hidden="true" />}
            onPress={onShowTerminal}
          >
            {t('crewTask.question.showTerminal')}
          </TalkButton>
        )}
      </div>
    </>
  );
}
