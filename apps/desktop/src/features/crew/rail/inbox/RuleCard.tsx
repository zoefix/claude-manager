import { ShieldPlus } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { tightenPunctuation } from '@/lib/quotes';
import { draftKeyOf } from '../../model/inbox';
import { RuleCovers, RuleValue } from '../../rules/RuleValue';
import { TalkButton } from '../../ui/TalkButton';
import { CardText } from './CardParts';
import type { CardProps } from './cardSetting';
import { LeadHead } from './GoalCards';
import styles from './InboxCard.module.css';
import { useAnswers } from './useAnswers';

/**
 * A rule 駕駛員 proposes for its goal: why, what it lets through, and the person's say. Only a
 * confirmed rule lets anything through, and it can be revoked any time.
 */
export function RuleCard({ item, setting }: CardProps) {
  const { t } = useTranslation();
  const answers = useAnswers(setting.project.id, draftKeyOf(item));
  const { rule } = item;
  if (!rule) return <LeadHead item={item} setting={setting} icon={ShieldPlus} />;
  const named = `${t(`crew.rules.kinds.${rule.kind}`)} ${rule.value}`;
  const decide = (decision: 'confirm' | 'decline') =>
    void answers.decideRule(rule.goal, rule.id, decision);
  return (
    <>
      <LeadHead item={item} setting={setting} icon={ShieldPlus} />
      {rule.reason && <CardText text={rule.reason} />}
      <RuleValue rule={rule} isCompact />
      <RuleCovers rule={rule} withNote />
      <div className={styles.actions}>
        <TalkButton
          size="small"
          variant="primary"
          aria-label={tightenPunctuation(t('crew.rules.confirmFor', { rule: named }))}
          isPending={answers.running === 'confirm'}
          isDisabled={answers.running !== null && answers.running !== 'confirm'}
          onPress={() => decide('confirm')}
        >
          {t('crew.rules.confirm')}
        </TalkButton>
        <TalkButton
          size="small"
          aria-label={tightenPunctuation(t('crew.rules.declineFor', { rule: named }))}
          isPending={answers.running === 'decline'}
          isDisabled={answers.running !== null && answers.running !== 'decline'}
          onPress={() => decide('decline')}
        >
          {t('crew.rules.decline')}
        </TalkButton>
      </div>
    </>
  );
}
