// 駕駛員's `answer` as a card: words to a task's question, its say on a member's command, a command
// passed on for the person to decide with its advice, several commands decided at once, or a rule
// it proposed for its goal.
import {
  CircleAlert,
  ListChecks,
  type LucideIcon,
  MessageCircleReply,
  ShieldCheck,
  ShieldPlus,
  ShieldQuestionMark,
  ShieldX,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ToolItem } from '../chatModel';
import { Card, Chips, TaskChip, type Tone } from './CallParts';
import styles from './CrewCallCard.module.css';
import { useTaskTitles } from './crewCalls';
import {
  type AnswerWent,
  adviceOf,
  answerText,
  answerWent,
  approvesAlways,
  type Decision,
  decisionsOf,
  type RuleCall,
  ruleOfCall,
  tasksOfCall,
} from './crewTools';
import { crewStepTitle } from './crewWords';

/** With no question open, an `answer` is no failure: it went as a message, or decided nothing. */
const SHOWN = {
  answered: { icon: MessageCircleReply, title: 'crew.call.answered', tone: 'plain' },
  message: { icon: MessageCircleReply, title: 'crew.call.answeredAsMessage', tone: 'plain' },
  nothing: { icon: MessageCircleReply, title: 'crew.call.notAnswered', tone: 'plain' },
  approved: { icon: ShieldCheck, title: 'crew.call.approvedCommand', tone: 'ok' },
  denied: { icon: ShieldX, title: 'crew.call.deniedCommand', tone: 'plain' },
  // The person's move now, as amber says everywhere on the page.
  passed_on: { icon: ShieldQuestionMark, title: 'crew.call.passedOn', tone: 'warn' },
} as const satisfies Record<AnswerWent, { icon: LucideIcon; title: string; tone: Tone }>;

const RUNNING = {
  answered: 'crew.call.answering',
  message: 'crew.call.answering',
  nothing: 'crew.call.answering',
  approved: 'crew.call.deciding',
  denied: 'crew.call.deciding',
  passed_on: 'crew.call.passingOn',
} as const satisfies Record<AnswerWent, string>;

/** What became of commands decided at once, in this order. */
const GROUPS = ['approved', 'denied', 'passed_on', 'refused'] as const;

function OneAnswer({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  const titleOf = useTaskTitles([tool]);
  const isRunning = tool.state === 'running';
  const [id] = tasksOfCall(tool);
  const went = answerWent(tool);
  const shown = SHOWN[went];
  const words = answerText(tool);
  const advice = went === 'passed_on' ? adviceOf(tool) : null;
  return (
    <Card
      icon={shown.icon}
      title={t(isRunning ? RUNNING[went] : shown.title)}
      tone={isRunning ? 'plain' : shown.tone}
      isRunning={isRunning}
    >
      {id && (
        <Chips>
          <TaskChip id={id} title={titleOf(id) ?? ''} />
        </Chips>
      )}
      {advice !== null && (
        <p className={styles.lean} data-leans={advice ? 'approve' : 'deny'}>
          {t(advice ? 'crew.call.adviseApprove' : 'crew.call.adviseDeny')}
        </p>
      )}
      {words && <p className={styles.note}>{words}</p>}
      {went === 'approved' && approvesAlways(tool) && (
        <p className={styles.note}>{t('crew.call.alwaysAllowed')}</p>
      )}
    </Card>
  );
}

function DecisionsCard({ tool, decided }: { tool: ToolItem; decided: readonly Decision[] }) {
  const { t } = useTranslation();
  const titleOf = useTaskTitles([tool]);
  const isRunning = tool.state === 'running';
  const chip = (one: Decision, at: number) => (
    <TaskChip
      key={`${one.id ?? 'task'}-${at}`}
      id={one.id}
      title={one.title || (one.id && titleOf(one.id)) || ''}
      problem={one.result === 'refused' ? one.reason || null : null}
    />
  );
  const settled = decided.filter((one) => one.result !== null);
  // Under way, or an answer that could not be read: what was asked, not what became of it.
  if (isRunning || settled.length === 0) {
    const title = isRunning ? 'crew.call.decidingMany' : 'crew.call.decidedMany';
    return (
      <Card icon={ShieldCheck} title={t(title, { count: decided.length })} isRunning={isRunning}>
        <Chips>{decided.map(chip)}</Chips>
      </Card>
    );
  }
  const count = settled.filter((one) => one.result !== 'refused').length;
  const standing = settled.filter((one) => one.isStanding).length;
  return (
    <Card
      icon={count > 0 ? ShieldCheck : CircleAlert}
      title={count > 0 ? t('crew.call.decidedMany', { count }) : t('crew.call.decidedNone')}
      tone={count > 0 ? 'plain' : 'warn'}
      isRunning={false}
    >
      {GROUPS.map((result) => {
        const group = settled.filter((one) => one.result === result);
        if (group.length === 0) return null;
        return (
          <div key={result} className={styles.group}>
            <span className={styles.groupLabel}>{t(`crew.call.decided.${result}`)}</span>
            {group.map(chip)}
          </div>
        );
      })}
      {standing > 0 && (
        <p className={styles.note}>{t('crew.call.alwaysSome', { count: standing })}</p>
      )}
    </Card>
  );
}

/** A rule proposed for the goal, which waits for the person as amber says; or the rules listed. */
function RuleAnswer({ tool, call }: { tool: ToolItem; call: RuleCall }) {
  const { t } = useTranslation();
  const isRunning = tool.state === 'running';
  const isProposed = call.kind === 'propose';
  const words = isProposed ? answerText(tool) : '';
  return (
    <Card
      icon={isProposed ? ShieldPlus : ListChecks}
      title={crewStepTitle(tool, isRunning, t)}
      tone={isProposed && !isRunning ? 'warn' : 'plain'}
      isRunning={isRunning}
    >
      {words && <p className={styles.note}>{words}</p>}
      {isProposed && !isRunning && <p className={styles.note}>{t('crew.call.ruleWaits')}</p>}
    </Card>
  );
}

export function AnswerCard({ tool }: { tool: ToolItem }) {
  const rule = ruleOfCall(tool);
  if (rule) return <RuleAnswer tool={tool} call={rule} />;
  const decided = decisionsOf(tool);
  return decided ? <DecisionsCard tool={tool} decided={decided} /> : <OneAnswer tool={tool} />;
}
