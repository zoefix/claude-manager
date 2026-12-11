import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewRuleHits } from '@/ipc/crewOpsQueries';
import type { CrewGoal, CrewRule, CrewRuleDecision } from '@/ipc/types';
import { tightenPunctuation } from '@/lib/quotes';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { useGoalChange } from '../crewMutations';
import { TalkButton } from '../ui/TalkButton';
import { useRefusal } from '../useRefusal';
import { useWhen } from '../useWhen';
import { RuleHits } from './RuleHits';
import styles from './RulesSheet.module.css';
import { RuleCovers, RuleValue } from './RuleValue';
import { rulesOf } from './ruleModel';

type Decide = (rule: CrewRule, decision: CrewRuleDecision) => void;

/** When a rule last let a command through, of all the goal's; '' when none has. */
function newestHit(rules: readonly CrewRule[]): string {
  return rules.reduce(
    (newest, rule) => (rule.hitAt && rule.hitAt > newest ? rule.hitAt : newest),
    '',
  );
}

function RuleRow({
  rule,
  running,
  onDecide,
}: {
  rule: CrewRule;
  /** The decision under way, on this rule or another. */
  running: { rule: string; decision: CrewRuleDecision } | null;
  onDecide: Decide;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const named = `${t(`crew.rules.kinds.${rule.kind}`)} ${rule.value}`;
  const button = (decision: CrewRuleDecision, isMain = false) => (
    <TalkButton
      size="small"
      variant={isMain ? 'primary' : 'card'}
      aria-label={tightenPunctuation(t(`crew.rules.${decision}For`, { rule: named }))}
      isPending={running?.rule === rule.id && running.decision === decision}
      isDisabled={running !== null && !(running.rule === rule.id && running.decision === decision)}
      onPress={() => onDecide(rule, decision)}
    >
      {t(`crew.rules.${decision}`)}
    </TalkButton>
  );
  const isProposed = rule.state === 'proposed';
  const meta = isProposed
    ? [t('crew.rules.proposedAt', { when: when.clock(rule.proposedAt) })]
    : [
        rule.decidedAt ? t('crew.rules.decidedAt', { when: when.clock(rule.decidedAt) }) : null,
        t('crew.rules.hits', { count: rule.hits ?? 0 }),
        rule.hitAt ? t('crew.rules.lastHit', { when: when.clock(rule.hitAt) }) : null,
      ];
  return (
    <li className={styles.row}>
      <RuleValue rule={rule} />
      {rule.reason && (
        <p className={styles.reason}>
          <span className={styles.reasonBy}>{t('crew.rules.reasonBy')}</span>
          <span>{rule.reason}</span>
        </p>
      )}
      <RuleCovers rule={rule} withNote={isProposed} />
      <div className={styles.foot}>
        <p className={styles.meta}>
          {meta.filter(Boolean).map((words, at) => (
            <span key={words}>
              {at > 0 && (
                <span className={styles.dot} aria-hidden="true">
                  ·
                </span>
              )}
              {words}
            </span>
          ))}
        </p>
        <span className={styles.actions}>
          {isProposed ? (
            <>
              {button('decline')}
              {button('confirm', true)}
            </>
          ) : (
            button('revoke')
          )}
        </span>
      </div>
    </li>
  );
}

function Group({
  title,
  rules,
  running,
  onDecide,
}: {
  title: string;
  rules: readonly CrewRule[];
  running: { rule: string; decision: CrewRuleDecision } | null;
  onDecide: Decide;
}) {
  const titleId = useId();
  if (rules.length === 0) return null;
  return (
    <section className={styles.group} aria-labelledby={titleId}>
      <h3 id={titleId} className={styles.groupTitle}>
        {title}
        <span className={styles.count}>{rules.length}</span>
      </h3>
      <ul className={styles.list}>
        {rules.map((rule) => (
          <RuleRow key={rule.id} rule={rule} running={running} onDecide={onDecide} />
        ))}
      </ul>
    </section>
  );
}

/**
 * 免問規則: the rules 駕駛員 proposed for the goal, waiting for the person, and those in force with
 * how often each let a command through; each can end at any time, after one more look. Then the
 * commands they let through, newest first.
 */
export function RulesSheet({
  project,
  goal,
  ...props
}: ModalProps & { project: string; goal: CrewGoal }) {
  const { t } = useTranslation();
  const decide = useGoalChange('crew.decideRule');
  const refuse = useRefusal();
  const [running, setRunning] = useState<{ rule: string; decision: CrewRuleDecision } | null>(null);
  const [revoking, setRevoking] = useState<CrewRule | null>(null);
  const { proposed, active } = rulesOf(goal);
  const hits = useCrewRuleHits(goal.id, newestHit(goal.rules ?? []), props.isOpen === true);
  // What rules let through stays to be read after the last of them is revoked.
  const hasHits = active.length > 0 || (hits.data?.length ?? 0) > 0;

  const send = (rule: CrewRule, decision: CrewRuleDecision) => {
    setRunning({ rule: rule.id, decision });
    decide.mutate(
      { goal: goal.id, rule: rule.id, decision },
      {
        onSuccess: () =>
          showToast({
            title: t(`crew.rules.said.${decision}`),
            tone: decision === 'confirm' ? 'success' : 'neutral',
          }),
        onError: refuse,
        onSettled: () => setRunning(null),
      },
    );
  };
  const onDecide: Decide = (rule, decision) => {
    if (decision === 'revoke') setRevoking(rule);
    else send(rule, decision);
  };

  return (
    <Sheet
      {...props}
      size="medium"
      title={t('crew.rules.title')}
      description={t('crew.rules.description')}
    >
      <div className={styles.page}>
        {proposed.length === 0 && active.length === 0 ? (
          <p className={styles.quiet}>{t('crew.rules.empty')}</p>
        ) : (
          <>
            <Group
              title={t('crew.rules.proposed')}
              rules={proposed}
              running={running}
              onDecide={onDecide}
            />
            <Group
              title={t('crew.rules.active')}
              rules={active}
              running={running}
              onDecide={onDecide}
            />
          </>
        )}
        {hasHits && (
          <RuleHits
            project={project}
            rules={goal.rules ?? []}
            query={hits}
            onOpenTask={() => props.onOpenChange(false)}
          />
        )}
      </div>
      <AlertDialog
        isOpen={revoking !== null}
        onOpenChange={(isOpen) => {
          if (!isOpen) setRevoking(null);
        }}
        title={t('crew.rules.revokeTitle')}
        actions={(close) => (
          <>
            <Button onPress={close} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button
              variant="primary"
              onPress={() => {
                close();
                if (revoking) send(revoking, 'revoke');
              }}
            >
              {t('crew.rules.revoke')}
            </Button>
          </>
        )}
      >
        {revoking && <RuleValue rule={revoking} isCompact />}
        <p>{t('crew.rules.revokeBody')}</p>
      </AlertDialog>
    </Sheet>
  );
}
