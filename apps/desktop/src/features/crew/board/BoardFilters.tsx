import { ListFilter } from 'lucide-react';
import { useCallback } from 'react';
import { ToggleButton, ToggleButtonGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember, CrewProject } from '@/ipc/types';
import { MemberAvatar } from '../people/MemberAvatar';
import { useScrollEdges } from '../ui/scrollEdges';
import styles from './BoardFilters.module.css';
import { type BoardFilter, KIND_FILTERS, type KindFilter } from './boardModel';
import { KIND_ICONS } from './KindMark';

/**
 * Which threads show, on one line that scrolls: 全部, 問, 警示, 決定, then a chip for each member
 * with a part in the goal. A kind and a member go together.
 */
export function BoardFilters({
  project,
  members,
  filter,
  onFilter,
}: {
  project: CrewProject;
  members: readonly CrewMember[];
  filter: BoardFilter;
  onFilter: (filter: BoardFilter) => void;
}) {
  const { t } = useTranslation();
  const edges = useScrollEdges('x');
  const ref = useCallback((element: HTMLDivElement | null) => edges(element), [edges]);
  return (
    <div
      ref={ref}
      className={styles.filters}
      role="toolbar"
      aria-label={t('crew.board.filters.label')}
    >
      <ToggleButtonGroup
        className={styles.group}
        aria-label={t('crew.board.filters.kinds')}
        selectionMode="single"
        disallowEmptySelection
        selectedKeys={[filter.kind]}
        onSelectionChange={(keys) => {
          const [kind] = [...keys] as KindFilter[];
          if (kind) onFilter({ ...filter, kind });
        }}
      >
        {KIND_FILTERS.map((kind) => {
          const Icon = kind === 'all' ? ListFilter : KIND_ICONS[kind];
          return (
            <ToggleButton key={kind} id={kind} className={styles.chip} data-kind={kind}>
              <Icon className={styles.icon} aria-hidden="true" />
              {t(`crew.board.filters.${kind}`)}
            </ToggleButton>
          );
        })}
      </ToggleButtonGroup>
      {members.length > 1 && (
        <>
          <span className={styles.rule} aria-hidden="true" />
          {members.map((member) => (
            <ToggleButton
              key={member.id}
              className={styles.chip}
              data-member=""
              isSelected={filter.member === member.id}
              aria-label={t('crew.board.filters.member', { name: member.name })}
              onChange={(isSelected) =>
                onFilter({ ...filter, member: isSelected ? member.id : null })
              }
            >
              <MemberAvatar
                project={project.id}
                member={member}
                size={18}
                className={styles.face}
              />
              <span className={styles.name}>{member.name}</span>
            </ToggleButton>
          ))}
        </>
      )}
    </div>
  );
}
