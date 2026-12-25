import { ListVideo, ListX } from 'lucide-react';
import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCantStart } from '@/features/accounts/useAccountStatus';
import { usePlaceNames } from '@/features/claudeChat/history/InUseDialog';
import { ProviderTag } from '@/features/claudeChat/ProviderTag';
import {
  hasProgramEach,
  namedInList,
  programName,
  providerName,
} from '@/features/claudeChat/provider';
import type { InstanceView, Provider } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { rowProvider, rowSaid } from '../rowProvider';
import { CantStartDialog } from '../SidebarDialogs';
import { useLast } from '../useLast';
import styles from './BulkDialogs.module.css';
import { ASK_ABOVE } from './bulkRules';
import { joinSentences } from './bulkToasts';
import type { Unfinished } from './unfinished';
import type { CloseAsk, OpenAsk, ProjectBulk } from './useProjectBulk';

/** Conversations named in a dialog; past these the rest are counted. */
const MAX_ROWS = 4;

interface Row {
  key: string;
  title: string;
  agent?: Provider | null;
  note: string;
}

/** Which conversations it is about, each with what there is to know of it. */
function BulkList({ rows }: { rows: readonly Row[] }) {
  const { t } = useTranslation();
  const shown = rows.length > MAX_ROWS + 1 ? rows.slice(0, MAX_ROWS) : rows;
  const more = rows.length - shown.length;
  return (
    <ul className={styles.list}>
      {shown.map(({ key, title, agent = null, note }) => (
        <li key={key} className={styles.row}>
          <span className={styles.named}>
            <span className={styles.title}>{title}</span>
            <ProviderTag provider={agent} />
          </span>
          <span className={styles.note}>{note}</span>
        </li>
      ))}
      {more > 0 && <li className={styles.more}>{t('sidebar.bulk.more', { count: more })}</li>}
    </ul>
  );
}

export interface BulkDialogsProps {
  view: InstanceView;
  bulk: ProjectBulk;
  titleOf(key: string): string;
}

/** The questions before all of a folder's conversations open, or many tabs close. */
export function BulkDialogs({ view, bulk, titleOf }: BulkDialogsProps) {
  const { opening, answerOpen, closing, answerClose } = bulk;
  const cantStart = useCantStart(view) !== undefined;
  const isBlocked = cantStart && opening?.facts.needsStart === true;
  return (
    <>
      {isBlocked && <CantStartDialog view={view} isOpen onClose={() => answerOpen(null)} />}
      <OpenDialog
        ask={isBlocked ? null : opening}
        account={view.instance}
        titleOf={titleOf}
        onAnswer={answerOpen}
      />
      <CloseDialog ask={closing} onAnswer={answerClose} />
    </>
  );
}

function OpenDialog({
  ask,
  account,
  titleOf,
  onAnswer,
}: {
  ask: OpenAsk | null;
  account: InstanceView['instance'];
  titleOf(key: string): string;
  onAnswer: ProjectBulk['answerOpen'];
}) {
  const { t } = useTranslation();
  const aboutId = useId();
  const placeNames = usePlaceNames();
  const [takesOver, setTakesOver] = useState(false);
  useEffect(() => {
    if (ask) setTakesOver(false);
  }, [ask]);
  const last = useLast(ask);
  if (!last) return null;
  const { agent: only } = last;
  const { free, elsewhere } = last.plan;
  const { needsStart, isBesideDesktop } = last.facts;
  // With nothing else to open, opening them is taking them over.
  const isOnlyElsewhere = free.length === 0;
  const count = free.length + (takesOver || isOnlyElsewhere ? elsewhere.length : 0);
  const rows = elsewhere.map(({ node, session, places }) => ({
    key: session,
    title: titleOf(node.key),
    agent: namedInList(account, rowSaid(node)),
    note: placeNames(places),
  }));
  // What many of them take is said of those that run a program each, and of no others.
  const asked = [...free, ...elsewhere].map(({ node }) => rowProvider(node));
  const heavy = asked.filter(hasProgramEach);
  const [agent] = heavy;
  const each =
    heavy.length === asked.length
      ? t('sidebar.bulk.ask.each')
      : agent
        ? t('sidebar.bulk.ask.eachWith', { name: providerName(agent), program: programName(agent) })
        : t('sidebar.bulk.ask.inTurn');
  const confirm = isOnlyElsewhere
    ? t('chat.history.inUse.takeOver')
    : t(`sidebar.bulk.ask.${needsStart ? 'confirmStart' : 'confirm'}`, { count });
  return (
    <AlertDialog
      isOpen={ask !== null}
      onOpenChange={(isOpen) => {
        if (!isOpen) onAnswer(null);
      }}
      tone="info"
      icon={<ListVideo />}
      describedBy={aboutId}
      hasFixedActions
      title={
        isOnlyElsewhere
          ? t('sidebar.bulk.ask.titleElsewhere', { count: elsewhere.length })
          : only
            ? t('sidebar.bulk.ask.titleWith', { count: free.length, name: providerName(only) })
            : t('sidebar.bulk.ask.title', { count: free.length })
      }
      actions={(close) => (
        <>
          {/* It may come seconds after the click, into what the person types by then. */}
          <Button autoFocus onPress={close}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="primary"
            onPress={() => onAnswer({ takesOver: takesOver || isOnlyElsewhere })}
          >
            {confirm}
          </Button>
        </>
      )}
    >
      <div id={aboutId} className={styles.about}>
        {asked.length > ASK_ABOVE && <p>{each}</p>}
        {needsStart && <p>{t('sidebar.bulk.ask.start', { name: account.name })}</p>}
        {isBesideDesktop && <p>{t('startChoice.both.tab.body', { name: account.name })}</p>}
        {isOnlyElsewhere && <p>{t('sidebar.bulk.ask.interleaved')}</p>}
        {isOnlyElsewhere && <BulkList rows={rows} />}
      </div>
      {rows.length > 0 && !isOnlyElsewhere && (
        <>
          <Checkbox
            isSelected={takesOver}
            onChange={setTakesOver}
            description={t('sidebar.bulk.ask.interleaved')}
          >
            {t('sidebar.bulk.ask.takeOver', { count: rows.length })}
          </Checkbox>
          <BulkList rows={rows} />
        </>
      )}
    </AlertDialog>
  );
}

function CloseDialog({
  ask,
  onAnswer,
}: {
  ask: CloseAsk | null;
  onAnswer: ProjectBulk['answerClose'];
}) {
  const { t } = useTranslation();
  const aboutId = useId();
  const format = useFormat();
  const last = useLast(ask);
  if (!last) return null;
  const { scope, counted, stays, busy } = last;
  const total = counted.length;
  const idle = total - busy.length;
  const isOthers = scope.kind === 'others';
  const only = isOthers ? undefined : scope.agent;
  const noteOf = ({ activity, tasks, queued, losesDraft, mayRun }: Unfinished) =>
    format.list([
      ...(activity ? [t(`sidebar.bulk.closing.kind.${activity}`)] : []),
      ...(tasks > 0 ? [t('sidebar.bulk.closing.kind.tasks', { count: tasks })] : []),
      ...(queued > 0 ? [t('sidebar.bulk.closing.kind.queued', { count: queued })] : []),
      ...(losesDraft ? [t('sidebar.bulk.closing.kind.draft')] : []),
      ...(mayRun ? [t('sidebar.bulk.closing.kind.shell')] : []),
    ]);
  const isCutOff = busy.some(({ unfinished }) => unfinished.activity || unfinished.tasks > 0);
  const losesDraft = busy.some(({ unfinished }) => unfinished.losesDraft);
  const losesQueued = busy.some(({ unfinished }) => unfinished.queued > 0);
  const isShellCut = busy.some(({ unfinished }) => unfinished.mayRun);
  return (
    <AlertDialog
      isOpen={ask !== null}
      onOpenChange={(isOpen) => {
        if (!isOpen) onAnswer(null);
      }}
      icon={<ListX />}
      describedBy={aboutId}
      hasFixedActions
      title={
        only
          ? t('sidebar.bulk.closing.titleWith', { count: total, name: providerName(only) })
          : t(`sidebar.bulk.closing.${isOthers ? 'titleOthers' : 'title'}`, { count: total })
      }
      actions={(close) => (
        <div className={styles.stack}>
          {idle > 0 && (
            <Button variant="primary" className={styles.wide} onPress={() => onAnswer('idle')}>
              {t('sidebar.bulk.closing.idleOnly', { count: idle })}
            </Button>
          )}
          <Button tone="danger" className={styles.wide} onPress={() => onAnswer('all')}>
            {t('sidebar.bulk.closing.all', { count: total })}
          </Button>
          <Button autoFocus className={styles.wide} onPress={close}>
            {t('common.cancel')}
          </Button>
        </div>
      )}
    >
      <div id={aboutId} className={styles.about}>
        <p>
          {t(`sidebar.bulk.closing.${isOthers ? 'busyOthers' : 'busy'}`, { count: busy.length })}
        </p>
        <BulkList
          rows={busy.map(({ unfinished, ...row }) => ({ ...row, note: noteOf(unfinished) }))}
        />
        <p>
          {joinSentences([
            ...(isCutOff ? [t('sidebar.bulk.closing.cutOff')] : []),
            ...(isShellCut ? [t('sidebar.bulk.closing.shellCut')] : []),
            ...(losesDraft ? [t('sidebar.bulk.closing.lost.draft')] : []),
            ...(losesQueued ? [t('sidebar.bulk.closing.lost.queued')] : []),
          ])}
        </p>
        {stays !== 'none' && <p>{t(`sidebar.bulk.closing.stays.${stays}`)}</p>}
      </div>
    </AlertDialog>
  );
}
