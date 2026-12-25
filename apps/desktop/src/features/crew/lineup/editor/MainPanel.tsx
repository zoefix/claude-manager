import { ChevronRight, Pencil, Trash2, X } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useHostAgents } from '@/ipc/queries';
import type { CrewMember, CrewProject } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import { Switch } from '@/ui/Switch';
import { workerWords } from '../../model/words';
import { accountOf, hasEngines } from '../../model/workers';
import { MemberAvatar } from '../../people/MemberAvatar';
import { WorkerFace } from '../../people/WorkerFace';
import { WorkerName } from '../../people/WorkerName';
import { InfoTip } from '../../ui/InfoTip';
import { useWhen } from '../../useWhen';
import { useEngineOf, useWorkers } from '../../useWorkers';
import { isVerifier } from '../../verify/fields';
import type { CrewEdits } from '../edits/useCrewEdits';
import { canLead } from '../model/cards';
import { QuotaLines } from '../quota/QuotaLines';
import { SeatsStepper } from '../SeatsStepper';
import { useLeadSwitch } from '../useLeadSwitch';
import { ChoiceRows } from './ChoiceRows';
import { EngineControl } from './EngineControl';
import styles from './MainPanel.module.css';
import type { EditorPanel } from './MemberEditor';
import { NameField } from './NameField';
import { NoteField } from './NoteField';
import { specSummary } from './specModel';
import { WorkerState } from './WorkerState';

/** The editor's first panel: everything of the card on one page. */
export function MainPanel({
  project,
  member,
  edits,
  selectsName,
  onShow,
  onRemove,
  onClose,
}: {
  project: CrewProject;
  member: CrewMember;
  edits: CrewEdits;
  selectsName: boolean;
  onShow: (panel: EditorPanel) => void;
  onRemove: () => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const now = useNow(30_000);
  const { workerFor } = useWorkers();
  const engineOf = useEngineOf();
  const { data: agents } = useHostAgents();
  const setLead = useLeadSwitch(project, edits);
  const reference = member.worker;
  const account = accountOf(reference);
  const worker = workerFor(member);
  const agent =
    'agent' in reference ? agents?.find((each) => each.id === reference.agent) : undefined;
  return (
    <div className={styles.main}>
      <header className={styles.head}>
        <Button
          className={styles.look}
          aria-label={t('crewLineup.editor.look')}
          data-opens="look"
          onPress={() => onShow('look')}
        >
          <MemberAvatar project={project.id} member={member} size={44} />
          <span className={styles.pencil}>
            <Pencil aria-hidden="true" />
          </span>
        </Button>
        <NameField
          member={member}
          members={project.members}
          autoFocus={selectsName}
          onName={(name) => edits.patch(member.id, { name }, { waits: true })}
        />
        <Button className={styles.close} aria-label={t('common.close')} onPress={onClose}>
          <X aria-hidden="true" />
        </Button>
      </header>

      <section className={styles.who}>
        <Button
          className={styles.whoRow}
          aria-label={t('crewLineup.editor.whoIs', { name: member.workerName })}
          data-opens="who"
          onPress={() => onShow('who')}
        >
          <WorkerFace worker={reference} name={member.workerName} size={26} />
          <WorkerName worker={reference} name={member.workerName} className={styles.whoName} />
          {worker && (worker.state === 'ready' || worker.state === 'working') && (
            <span className={styles.whoState}>{workerWords(t, worker, now, clock).text}</span>
          )}
          <ChevronRight className={styles.chevron} aria-hidden="true" />
        </Button>
        {worker !== undefined && (
          <WorkerState
            worker={worker}
            reference={reference}
            engine={engineOf(reference, member.engine)}
          />
        )}
        <QuotaLines worker={worker} agent={agent} />
      </section>

      <ChoiceRows
        member={member}
        onPatch={(patch) => edits.patch(member.id, patch)}
        onNameModel={() => onShow('model')}
      />

      {account && hasEngines(reference) && (
        <div className={styles.rows}>
          <EngineControl
            account={account}
            value={member.engine}
            onChange={(engine) => edits.patch(member.id, { engine })}
          />
        </div>
      )}

      <NoteField
        member={member}
        onNote={(note) => edits.patch(member.id, { note }, { waits: true })}
      />

      {/* A lead takes no tasks of its own. */}
      {!member.isLead && (
        <div className={styles.rows}>
          <Button className={styles.linkRow} data-opens="spec" onPress={() => onShow('spec')}>
            <span className={styles.rowLabel}>{t('crewPanels.spec.row')}</span>
            <span className={styles.rowValue}>{specSummary(t, member)}</span>
            <ChevronRight className={styles.chevron} aria-hidden="true" />
          </Button>
        </div>
      )}

      <div className={styles.rows}>
        <div className={styles.row}>
          <span className={styles.rowLabel} aria-hidden="true">
            {t('crewLineup.editor.seats')}
          </span>
          <SeatsStepper
            label={t(member.isLead ? 'crewLineup.seats.leadOf' : 'crewLineup.seats.of', {
              name: member.name,
            })}
            value={member.seats}
            onChange={(seats) => edits.patch(member.id, { seats }, { waits: true })}
            className={styles.end}
          />
        </div>
        {canLead(member) && (
          <div className={styles.row}>
            <Switch
              isSelected={member.isLead ?? false}
              onChange={(isLead) => setLead(member, isLead)}
              className={styles.switch}
            >
              {t('crewLineup.editor.lead')}
            </Switch>
          </div>
        )}
        {/* A lead takes no tasks, so it verifies none. */}
        {!member.isLead && (
          <div className={styles.row}>
            <Switch
              isSelected={isVerifier(member)}
              onChange={(isVerifier) => edits.patch(member.id, { isVerifier })}
              className={styles.switch}
            >
              {t('crew.verify.card.switch')}
            </Switch>
            <InfoTip label={t('crew.verify.card.switch')}>{t('crew.verify.card.about')}</InfoTip>
          </div>
        )}
        <div className={styles.row}>
          <Switch
            isSelected={member.isHeld ?? false}
            onChange={(isHeld) => edits.hold(member.id, isHeld)}
            className={styles.switch}
          >
            {t('crewLineup.editor.hold')}
          </Switch>
        </div>
      </div>

      <footer className={styles.foot}>
        <Button className={styles.remove} onPress={onRemove}>
          <Trash2 aria-hidden="true" />
          {t('crewLineup.card.remove')}
        </Button>
      </footer>
    </div>
  );
}
