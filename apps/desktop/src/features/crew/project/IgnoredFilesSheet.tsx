import { Plus, X } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import type { ApiError, CrewProject } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { TextField } from '@/ui/TextField';
import { ignoredProblem, MAX_IGNORED_CHARS, normalIgnored } from '../board/ignoredFiles';
import { useShownProject } from '../lineup/edits/overlays';
import { useCrewEdits } from '../lineup/edits/useCrewEdits';
import { DEFAULT_CREW_BOARD_IGNORED, MAX_CREW_BOARD_IGNORED } from '../lineup/model/limits';
import styles from './IgnoredFilesSheet.module.css';
import flow from './workflow/Workflow.module.css';

/**
 * The files that never count as a task's change on the board: Claude Manager's own lock files,
 * and those the project adds (generated code, its own lock files). A merge that touches only these
 * tells nobody.
 */
export function IgnoredFilesSheet({
  project: given,
  ...props
}: ModalProps & { project: CrewProject }) {
  const { t } = useTranslation();
  const project = useShownProject(given);
  const edits = useCrewEdits(project.id);
  const files = project.boardIgnored ?? [];
  const rows = useListMotion(files, (file) => file);
  const [draft, setDraft] = useState('');
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const problem = ignoredProblem(draft, files);
  const keep = (boardIgnored: string[]) => {
    setRefusal(null);
    return edits.update({ boardIgnored }, (error) => setRefusal(toApiError(error)));
  };
  const add = async () => {
    const file = normalIgnored(draft);
    if (!file || problem) return;
    setDraft('');
    // Refused, the words come back to be changed.
    if (!(await keep([...files, file]))) setDraft(file);
  };
  return (
    <Sheet
      {...props}
      size="medium"
      title={t('crew.board.ignored.title')}
      description={t('crew.board.ignored.about')}
      footer={(close) => <Button onPress={close}>{t('crewPanels.common.done')}</Button>}
    >
      <div className={flow.form}>
        <div className={flow.addRow}>
          <TextField
            aria-label={t('crew.board.ignored.add')}
            placeholder={t('crew.board.ignored.placeholder')}
            isMono
            value={draft}
            onChange={(value) => {
              setRefusal(null);
              setDraft(value);
            }}
            errorMessage={
              problem
                ? t(`crew.board.ignored.problem.${problem}`, {
                    count: problem === 'full' ? MAX_CREW_BOARD_IGNORED : MAX_IGNORED_CHARS,
                  })
                : undefined
            }
            spellCheck="false"
            autoCorrect="off"
            className={flow.addField}
            onKeyDown={(event) => {
              // Other keys go on, so Escape still closes the sheet.
              if (event.key !== 'Enter' || isComposing(event)) {
                event.continuePropagation();
                return;
              }
              event.preventDefault();
              void add();
            }}
          />
          <Button
            icon={<Plus />}
            isDisabled={!normalIgnored(draft) || problem !== null}
            onPress={() => void add()}
          >
            {t('crew.board.ignored.addButton')}
          </Button>
        </div>
        {rows.entries.length > 0 ? (
          <ul className={flow.list} aria-label={t('crew.board.ignored.added')} {...rows.listProps}>
            {rows.entries.map((entry) => (
              <li key={entry.key} className={flow.item} {...rows.rowProps(entry)}>
                <code className={flow.code}>{entry.item}</code>
                <IconButton
                  label={t('crew.board.ignored.remove', { path: entry.item })}
                  icon={<X />}
                  size="small"
                  onPress={() => void keep(files.filter((each) => each !== entry.item))}
                />
              </li>
            ))}
          </ul>
        ) : (
          <p className={flow.empty}>{t('crew.board.ignored.empty')}</p>
        )}
        {refusal && <ErrorNotice error={refusal} title={t('crewPanels.common.notSaved')} />}
        <section className={styles.builtIn} aria-label={t('crew.board.ignored.builtIn')}>
          <h3 className={styles.builtInTitle}>{t('crew.board.ignored.builtIn')}</h3>
          <ul className={styles.names}>
            {DEFAULT_CREW_BOARD_IGNORED.map((name) => (
              <li key={name} className={styles.name}>
                {name}
              </li>
            ))}
          </ul>
        </section>
      </div>
    </Sheet>
  );
}
