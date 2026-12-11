import { type ReactNode, useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewGoal, CrewProject, CrewQuestionKind } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import { revealLineup } from '../../lineupCard/reveal';
import type { TrayEntry } from '../../model/inbox';
import { useAnswers } from '../../rail/inbox/useAnswers';
import { openReply } from '../../rail/inbox/useReplies';
import { useTray } from '../../rail/inbox/useTray';
import { TalkButton } from '../../ui/TalkButton';
import { useCrewNav } from '../../useCrewNav';
import { requestLeadFocus } from '../focusLead';
import styles from './FlowDecisions.module.css';
import { decisionsOf, inlineOptions } from './flowModel';
import { revealTray } from './revealTray';

/** Claude Manager's own cards, which are answered where the program shows them. */
function isAnsweredInTask(
  kind: CrewQuestionKind | undefined,
): kind is 'permission' | 'plan' | 'terminal' {
  return kind === 'permission' || kind === 'plan' || kind === 'terminal';
}

interface Said {
  kind: string;
  /** Who it is from, when a member. */
  who?: string | undefined;
  about: string;
  /** `about` is a command. */
  isCommand?: boolean;
}

/**
 * One thing the person decides, on one line: what it is, then its buttons. What can be decided
 * safely in a press is; a command to run is looked at whole first, where the task shows it.
 */
function Decision({ entry, project, goal }: { entry: TrayEntry; project: string; goal: CrewGoal }) {
  const { t } = useTranslation();
  const go = useCrewNav();
  const answers = useAnswers(project, entry.key);
  const wordsId = useId();
  const open = (task: string | undefined) => (task ? go({ task }) : showAll(go));
  const button = (words: string, onPress: () => void, isMain = false, running?: string) => (
    <TalkButton
      size="small"
      variant={isMain ? 'primary' : 'card'}
      aria-describedby={wordsId}
      isPending={running !== undefined && answers.running === running}
      isDisabled={answers.running !== null && answers.running !== running}
      onPress={onPress}
    >
      {words}
    </TalkButton>
  );
  const options = (
    choices: readonly string[],
    recommended: string | undefined,
    onPick: (choice: string) => void,
  ) =>
    choices.map((choice) => (
      <TalkButton
        key={choice}
        size="small"
        variant={choice === recommended ? 'primary' : 'card'}
        aria-describedby={wordsId}
        isPending={answers.running === choice}
        isDisabled={answers.running !== null && answers.running !== choice}
        onPress={() => onPick(choice)}
      >
        <span className={styles.option}>{choice}</span>
      </TalkButton>
    ));

  let said: Said;
  let actions: ReactNode;
  if (entry.kind === 'task') {
    said = { kind: t('crewPanels.flow.taskWaits'), about: entry.task.title };
    actions = button(t('crewRail.tray.openTask'), () => open(entry.task.id));
  } else {
    const { item, task } = entry;
    const kind = t(`crewRail.tray.kinds.${item.kind}`);
    const who = task?.memberName ?? item.worker?.name;
    const title = task?.title ?? item.title ?? '';
    const look = (onPress: () => void) => button(t('crewRail.tray.look'), onPress);
    switch (item.kind) {
      case 'question': {
        const asked = task?.question?.kind;
        if (isAnsweredInTask(asked)) {
          said = { kind, who, about: t(`crewRail.question.you.${asked}`) };
          actions = button(t('crewRail.tray.openTask'), () => open(item.task));
          break;
        }
        said = { kind, who, about: item.text ?? task?.question?.text ?? title };
        const choices = inlineOptions(item.options);
        const { task: id, id: question } = item;
        actions =
          choices && id && question
            ? options(choices, item.recommended, (choice) => {
                void answers.answer(id, question, choice);
              })
            : button(t('crewRail.tray.openTask'), () => open(id));
        break;
      }
      case 'approval':
        said = { kind, who, about: item.detail ?? item.text ?? title, isCommand: !!item.detail };
        actions = look(() => open(item.task));
        break;
      case 'ask': {
        said = { kind, about: item.text ?? '' };
        const choices = inlineOptions(item.options);
        const asked = item.id;
        actions =
          choices && asked
            ? options(choices, item.recommended, (choice) => {
                void answers.answerAsk(goal.id, asked, choice);
              })
            : button(t('crewRail.tray.answer'), () => openReply(entry.key));
        break;
      }
      case 'report': {
        said = { kind, about: item.text ?? '' };
        const asked = item.id;
        actions = button(
          t('crewRail.tray.gotIt'),
          () => {
            if (asked) void answers.dismissAsk(goal.id, asked);
          },
          false,
          'dismiss',
        );
        break;
      }
      case 'merge': {
        const into = goal.landing?.into;
        said = {
          kind,
          about: into ? t('crewRail.tray.mergeText', { into }) : t('crewRail.tray.mergeTextBare'),
        };
        actions = button(
          into ? t('crewRail.tray.merge', { into }) : t('crewRail.tray.mergeBare'),
          () => void answers.land(goal.id),
          true,
          'land',
        );
        break;
      }
      case 'hand_in':
        said = { kind, who, about: title };
        actions = look(() => open(item.task));
        break;
      case 'lineup':
        said = { kind, about: item.text || t('crewRail.tray.lineupText') };
        actions = button(t('crewRail.tray.viewLineup'), () => {
          if (!item.id || !revealLineup(item.id)) showAll(go);
        });
        break;
      case 'lead_menu':
      case 'chat_card':
        said = {
          kind,
          about: t(item.kind === 'lead_menu' ? 'crewRail.tray.menuText' : 'crewRail.tray.cardText'),
        };
        actions = look(() => requestLeadFocus(goal.id));
        break;
      case 'folder':
        said = { kind, who, about: item.folder?.name ?? title };
        actions = look(() => open(item.task));
        break;
      // A rule is confirmed where all it lets through is said: on its card in the list.
      case 'rule':
        said = {
          kind,
          who: item.rule ? t(`crew.rules.kinds.${item.rule.kind}`) : undefined,
          about: item.rule?.value ?? item.detail ?? '',
          isCommand: true,
        };
        actions = look(() => showAll(go));
        break;
      default:
        said = { kind, about: item.worker?.name ?? title };
        actions = look(() => showAll(go));
    }
  }
  const whole = [said.kind, said.who, said.about].filter(Boolean).join(' · ');
  return (
    <div className={styles.row}>
      <span id={wordsId} className={styles.words} title={whole}>
        <span className={styles.kind}>{said.kind}</span>
        <span className={styles.about}>
          {said.who && <span className={styles.who}>{said.who}</span>}
          <span className={said.isCommand ? styles.command : undefined}>{said.about}</span>
        </span>
      </span>
      <span className={styles.actions}>{actions}</span>
    </div>
  );
}

/** The side shows the list rather than a task, and the needs-you list comes into sight. */
function showAll(go: ReturnType<typeof useCrewNav>): void {
  go({ task: undefined });
  revealTray();
}

/**
 * The first few things of this goal that wait for the person, oldest first, each on its line;
 * the rest are a press away in the needs-you list.
 */
export function FlowDecisions({ project, goal }: { project: CrewProject; goal: CrewGoal }) {
  const { t } = useTranslation();
  const format = useFormat();
  const go = useCrewNav();
  const titleId = useId();
  const { entries } = useTray(project.id);
  const { shown, more } = decisionsOf(entries, goal.id);
  const motion = useListMotion(shown, (entry) => entry.key);
  const total = shown.length + more;
  return (
    <Collapse isOpen={total > 0}>
      <section className={styles.decide} aria-labelledby={titleId}>
        <h4 id={titleId} className={styles.title}>
          <span className={styles.dot} aria-hidden="true" />
          {t('crewPanels.flow.decide')} <span className={styles.count}>{format.number(total)}</span>
        </h4>
        <ul className={styles.list} {...motion.listProps}>
          {motion.entries.map((one) => (
            <li key={one.key} className={styles.item} {...motion.rowProps(one)}>
              <Decision entry={one.item} project={project.id} goal={goal} />
            </li>
          ))}
        </ul>
        {more > 0 && (
          <TalkButton variant="link" className={styles.more} onPress={() => showAll(go)}>
            {t('crewPanels.flow.more', { count: more })}
          </TalkButton>
        )}
      </section>
    </Collapse>
  );
}
