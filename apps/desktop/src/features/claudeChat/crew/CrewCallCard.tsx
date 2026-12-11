import type { TFunction } from 'i18next';
import { Check, CircleAlert, GitMerge, ListOrdered, Send, UsersRound } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { WithOriginal } from '@/features/crew/ui/WithOriginal';
import { tightenPunctuation } from '@/lib/quotes';
import type { ToolItem } from '../chatModel';
import { AnswerCard } from './AnswerCard';
import { BoardCallCard } from './BoardCallCard';
import { Card, Chips, TaskChip } from './CallParts';
import styles from './CrewCallCard.module.css';
import { useCrewCalls, useTaskTitles } from './crewCalls';
import {
  crewToolOf,
  landedAs,
  lineupSize,
  type MergedTask,
  mergedTasks,
  refusalIn,
  startedTasks,
  tasksOfCall,
  type UpdatedTask,
  updatedTask,
} from './crewTools';
import { crewStepTitle } from './crewWords';
import { mergeNote } from './mergeNote';
import { startVerifyLines } from './startVerify';

/** Files a conflict names before it says how many more. */
const MAX_FILES = 4;

/** The lead's call that did not go through: what, and why in one line. */
function Refused({ tool, reason }: { tool: ToolItem; reason: string }) {
  const { t } = useTranslation();
  return (
    <Card icon={CircleAlert} title={crewStepTitle(tool, false, t)} tone="warn" isRunning={false}>
      {reason && <p className={styles.note}>{reason}</p>}
    </Card>
  );
}

function StartCard({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  // Where no card verifies, nobody's verifying is no news (as `start` says it to 駕駛員).
  const hasVerifiers =
    useCrewCalls()?.project.members.some((member) => !member.isLead && member.isVerifier) ?? false;
  const isRunning = tool.state === 'running';
  const tasks = startedTasks(tool);
  const problems = tasks.filter((task) => task.problem !== null).length;
  const count = tasks.length - problems;
  const title = isRunning
    ? t('crew.call.live.start', { count: tasks.length })
    : problems > 0
      ? t('crew.call.startedSome', { count, problems })
      : t('crew.call.done.start', { count });
  return (
    <Card icon={Send} title={title} isRunning={isRunning}>
      <Chips>
        {tasks.map((task, at) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: a call's tasks never change places.
          <TaskChip key={at} {...task} />
        ))}
      </Chips>
      {startVerifyLines(
        tasks.filter((task) => task.problem === null),
        t,
        hasVerifiers,
      ).map((line, at) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: a call's lines never change places.
        <p key={at} className={styles.note} data-verify="">
          {line}
        </p>
      ))}
    </Card>
  );
}

function MergeCard({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  const titleOf = useTaskTitles([tool]);
  const isRunning = tool.state === 'running';
  const results = mergedTasks(tool);
  if (isRunning || results.length === 0) {
    const ids = tasksOfCall(tool);
    return (
      <Card
        icon={GitMerge}
        // An answer that could not be read: what was asked, not what became of it.
        title={
          isRunning ? t('crew.call.live.merge', { count: ids.length }) : t('crew.call.what.merge')
        }
        isRunning={isRunning}
      >
        <Chips>
          {ids.map((id) => (
            <TaskChip key={id} id={id} title={titleOf(id) ?? ''} />
          ))}
        </Chips>
      </Card>
    );
  }
  const nameOf = (one: MergedTask) => one.title || (one.id && titleOf(one.id)) || '';
  const merged = results.filter((one) => one.result === 'merged' || one.result === 'nothing');
  const rest = results.filter((one) => one.result === 'conflict' || one.result === 'refused');
  return (
    <>
      {merged.length > 0 && (
        <Card
          icon={GitMerge}
          title={t('crew.call.done.merge', { count: merged.length })}
          tone="ok"
          isRunning={false}
        >
          <Chips>
            {merged.map((one, at) => (
              <TaskChip key={one.id ?? at} id={one.id} title={nameOf(one)} />
            ))}
          </Chips>
          {merged.map(
            (one, at) =>
              one.reason && (
                <p key={one.id ?? at} className={styles.note}>
                  <WithOriginal words={mergeNote(one.reason, t)} original={one.reason} />
                </p>
              ),
          )}
        </Card>
      )}
      {rest.map((one, at) => (
        <Card
          key={one.id ?? at}
          icon={CircleAlert}
          title={t(one.result === 'conflict' ? 'crew.call.conflict' : 'crew.call.notMerged')}
          tone="warn"
          isRunning={false}
        >
          <Chips>
            <TaskChip id={one.id} title={nameOf(one)} />
          </Chips>
          {one.files.length > 0 && <Files files={one.files} />}
          {one.reason && (
            <p className={styles.note}>
              <WithOriginal words={mergeNote(one.reason, t)} original={one.reason} />
            </p>
          )}
        </Card>
      ))}
    </>
  );
}

/** The files in a merge's way: the first few, and how many more. */
export function Files({ files }: { files: readonly string[] }) {
  const { t } = useTranslation();
  const shown = files.slice(0, MAX_FILES);
  return (
    <ul className={styles.files} title={files.join('\n')}>
      {shown.map((file) => (
        <li key={file}>{file}</li>
      ))}
      {files.length > shown.length && (
        <li className={styles.moreFiles}>
          {t('crew.call.moreFiles', { count: files.length - shown.length })}
        </li>
      )}
    </ul>
  );
}

/** More tasks than this are counted. */
const MAX_NAMED = 3;

/** What a task waits for from now on, in one line; null where the call says nothing of it. */
function waitWords(
  { dependsOn, uses, isFirst }: UpdatedTask,
  titleOf: (id: string) => string | undefined,
  t: TFunction,
): string | null {
  const join = t('chat.tools.join');
  const parts: string[] = [];
  if (dependsOn) {
    const named = dependsOn.map((id) => {
      const title = titleOf(id);
      return title ? t('crew.call.task', { title }) : null;
    });
    const isNamed = named.length <= MAX_NAMED && named.every((each) => each !== null);
    if (dependsOn.length === 0) parts.push(t('crew.call.waits.none'));
    else if (isNamed) parts.push(t('crew.call.waits.tasks', { tasks: named.join(join) }));
    else parts.push(t('crew.call.waits.many', { count: dependsOn.length }));
  }
  if (uses) {
    const names = uses.map((name) => t('crew.call.task', { title: name })).join(join);
    parts.push(
      uses.length > 0 ? t('crew.call.waits.uses', { names }) : t('crew.call.waits.noUses'),
    );
  }
  if (isFirst !== null) parts.push(t(`crew.call.waits.${isFirst ? 'first' : 'inOrder'}`));
  return parts.length > 0 ? tightenPunctuation(parts.join(t('crew.call.waits.join'))) : null;
}

function UpdateCard({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  const titleOf = useTaskTitles([tool]);
  const isRunning = tool.state === 'running';
  const [id] = tasksOfCall(tool);
  const words = waitWords(updatedTask(tool), titleOf, t);
  return (
    <Card
      icon={ListOrdered}
      title={t(isRunning ? 'crew.call.updating' : 'crew.call.updated')}
      isRunning={isRunning}
    >
      {id && (
        <Chips>
          <TaskChip id={id} title={titleOf(id) ?? ''} />
        </Chips>
      )}
      {words && <p className={styles.note}>{words}</p>}
    </Card>
  );
}

function LandCard({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  const isRunning = tool.state === 'running';
  const landed = landedAs(tool);
  const into = landed?.into;
  let title = t(isRunning ? 'crew.call.live.land' : 'crew.call.what.land');
  if (landed?.isLanded && into) title = t('crew.call.landedInto', { into });
  else if (landed && !landed.isLanded) title = t('crew.call.notLanded');
  const isWarn = landed !== null && !landed.isLanded;
  return (
    <Card
      icon={isWarn ? CircleAlert : landed ? Check : GitMerge}
      title={title}
      tone={isWarn ? 'warn' : landed?.isLanded ? 'ok' : 'plain'}
      isRunning={isRunning}
    />
  );
}

/**
 * One of 駕駛員's calls that matters to the person, as a quiet card in plain words: tasks handed
 * out, taken in, a conflict, an answer, what a task waits for, the goal landed, a lineup proposed.
 */
export function CrewCallCard({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  const reason = refusalIn(tool);
  if (reason !== null) return <Refused tool={tool} reason={reason} />;
  const isRunning = tool.state === 'running';
  switch (crewToolOf(tool.tool)) {
    case 'start':
      return <StartCard tool={tool} />;
    case 'merge':
      return <MergeCard tool={tool} />;
    case 'update':
      return <UpdateCard tool={tool} />;
    case 'land':
      return <LandCard tool={tool} />;
    case 'answer':
      return <AnswerCard tool={tool} />;
    case 'board':
      return <BoardCallCard tool={tool} />;
    default:
      return (
        <Card
          icon={UsersRound}
          title={t(`crew.call.${isRunning ? 'live' : 'done'}.propose_lineup`, {
            count: lineupSize(tool),
          })}
          isRunning={isRunning}
        />
      );
  }
}
