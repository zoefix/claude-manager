import { useTranslation } from 'react-i18next';
import { Checkbox } from '@/ui/Checkbox';
import { classNames } from '@/ui/classNames';
import styles from './Approval.module.css';

/**
 * A yes that stands for the rest of the task, to this very command only; for a command that runs
 * a script, in the whole goal while the script stays as it is. It goes with an approval and never
 * with a no.
 */
export function AlwaysAllow({
  isSelected,
  isDisabled,
  isCompact = false,
  isScript = false,
  onChange,
}: {
  isSelected: boolean;
  isDisabled: boolean;
  isCompact?: boolean;
  isScript?: boolean;
  onChange: (isSelected: boolean) => void;
}) {
  const { t } = useTranslation();
  const words = isScript ? 'alwaysScript' : 'always';
  return (
    <Checkbox
      className={classNames(styles.always, isCompact && styles.compact)}
      isSelected={isSelected}
      isDisabled={isDisabled}
      onChange={onChange}
      description={isCompact ? undefined : t(`crewTask.approval.${words}Hint`)}
    >
      {t(`crewTask.approval.${words}`)}
    </Checkbox>
  );
}
