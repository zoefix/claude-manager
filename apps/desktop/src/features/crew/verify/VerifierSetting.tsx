import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewProject } from '@/ipc/types';
import { Select, SelectItem } from '@/ui/Select';
import type { CrewEdits } from '../lineup/edits/useCrewEdits';
import { MemberAvatar } from '../people/MemberAvatar';
import { InfoTip } from '../ui/InfoTip';
import { defaultVerifier, isVerifier, verifierPatch } from './fields';
import styles from './VerifierSetting.module.css';

const NONE = '';

/**
 * 預設驗證員: the verifier card that verifies a task 駕駛員 named none for, chosen from the
 * project's verifier cards, or none. With no verifier card there is nothing to choose yet.
 */
export function VerifierSetting({ project, edits }: { project: CrewProject; edits: CrewEdits }) {
  const { t } = useTranslation();
  const nameId = useId();
  const hintId = useId();
  const cards = project.members.filter((member) => !member.isLead && isVerifier(member));
  const chosen = defaultVerifier(project);
  const name = t('crew.verify.setting.title');
  const hasNone = cards.length === 0;
  return (
    <div className={styles.setting}>
      <div className={styles.row}>
        <span className={styles.name} id={nameId}>
          {name}
        </span>
        <Select<string>
          aria-labelledby={nameId}
          aria-describedby={hasNone ? hintId : undefined}
          value={chosen?.id ?? NONE}
          onChange={(id) => void edits.update(verifierPatch(id === NONE ? null : id))}
          isDisabled={hasNone}
          width="auto"
          className={styles.select}
        >
          <SelectItem id={NONE}>{t('crew.verify.setting.none')}</SelectItem>
          {cards.map((card) => (
            <SelectItem
              key={card.id}
              id={card.id}
              textValue={card.name}
              icon={<MemberAvatar project={project.id} member={card} size={18} />}
            >
              {card.name}
            </SelectItem>
          ))}
        </Select>
        <InfoTip label={name}>{t('crew.verify.setting.about')}</InfoTip>
      </div>
      {hasNone && (
        <p id={hintId} className={styles.hint}>
          {t('crew.verify.setting.noCards')}
        </p>
      )}
    </div>
  );
}
