import { ChevronRight, FileLock2 } from 'lucide-react';
import { useId, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewBoardMode, CrewProject } from '@/ipc/types';
import { SegmentedControl } from '@/ui/SegmentedControl';
import type { CrewEdits } from '../lineup/edits/useCrewEdits';
import { InfoTip } from '../ui/InfoTip';
import { VerifierSetting } from '../verify/VerifierSetting';
import styles from './BoardSetting.module.css';
import { IgnoredFilesSheet } from './IgnoredFilesSheet';

const MODES: readonly CrewBoardMode[] = ['on', 'lead_only', 'off'];

/**
 * 討論板: whether members talk to each other on the goal's board, reach 駕駛員 only, or have no
 * board; the files that never count as a task's change there; and the card that verifies the
 * tasks 駕駛員 names no verifier for.
 */
export function BoardSetting({ project, edits }: { project: CrewProject; edits: CrewEdits }) {
  const { t } = useTranslation();
  const [isEditing, setIsEditing] = useState(false);
  const mode = project.board ?? 'on';
  const added = project.boardIgnored?.length ?? 0;
  const name = t('crew.board.setting.title');
  const nameId = useId();
  return (
    <div className={styles.group}>
      <div className={styles.row}>
        <span className={styles.name} id={nameId}>
          {name}
        </span>
        <SegmentedControl
          aria-labelledby={nameId}
          className={styles.modes}
          value={mode}
          onChange={(board) => void edits.update({ board })}
          segments={MODES.map((id) => ({ id, label: t(`crew.board.mode.${id}`) }))}
        />
        <InfoTip label={name}>{t('crew.board.setting.about')}</InfoTip>
      </div>
      <Button className={styles.files} aria-haspopup="dialog" onPress={() => setIsEditing(true)}>
        <FileLock2 className={styles.icon} aria-hidden="true" />
        <span className={styles.filesName}>{t('crew.board.ignored.title')}</span>
        <span className={styles.summary}>
          {added > 0
            ? t('crew.board.ignored.summary', { count: added })
            : t('crew.board.ignored.summaryBuiltIn')}
        </span>
        <ChevronRight className={styles.chevron} aria-hidden="true" />
      </Button>
      <VerifierSetting project={project} edits={edits} />
      {isEditing && (
        <IgnoredFilesSheet
          project={project}
          isOpen
          onOpenChange={(isOpen) => {
            if (!isOpen) setIsEditing(false);
          }}
        />
      )}
    </div>
  );
}
