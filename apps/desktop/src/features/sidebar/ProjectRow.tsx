import { ChevronRight, Ellipsis, Folder, FolderOpen, HardDrive, Monitor, Plus } from 'lucide-react';
import type { CSSProperties, PointerEvent, ReactNode } from 'react';
import { Button, TreeItem, TreeItemContent } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { TabActivityMark } from '@/features/claudeChat/TabActivityMark';
import { useFoldedActivity } from '@/features/terminal/foldedActivity';
import type { Color, InstanceView } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import type { AwayFolder } from './awayFolder';
import { type FoldedRows, NOTHING_FOLDED } from './foldedRows';
import own from './ProjectRow.module.css';
import type { ProjectName } from './projectPaths';
import { Marked, type MenuPoint } from './RowParts';
import styles from './SidebarRow.module.css';
import type { ProjectGroup } from './sidebarTree';
import { useStartsInFolder } from './startInFolder';

export interface ProjectRowProps {
  id: string;
  view: InstanceView;
  project: ProjectGroup;
  /** Why it cannot be reached now, though it is in a folder shared with the account. */
  away: AwayFolder | null;
  name: ProjectName;
  isThisComputer: boolean;
  /** New conversations open here until another folder is chosen. */
  isCurrentFolder: boolean;
  isOpen: boolean;
  isFirst: boolean;
  /** Its conversations, folded away or not. */
  count: number;
  /** What is open in it, for the mark of the most pressing one while it is folded. */
  folded: FoldedRows;
  color: Color;
  query: string;
  /** The conversation on screen is folded away in it. */
  holdsCurrent: boolean;
  stagger: number;
  onNew(): void;
  onMenu(point: MenuPoint): void;
  onDragStart(event: PointerEvent<HTMLElement>): void;
  children: ReactNode;
}

/**
 * A project folder and the conversations started in it. Its folder turns into the chevron that
 * folds it while the pointer or keyboard is on it; ＋ starts a new conversation there, and says
 * whom with where the account has more than one agent. The one new conversations open in by
 * themselves has its folder in the account's color. Dragging the row moves the project up or down
 * the list.
 */
export function ProjectRow({
  id,
  view,
  project,
  away,
  name,
  isThisComputer,
  isCurrentFolder,
  isOpen,
  isFirst,
  count,
  folded,
  color,
  query,
  holdsCurrent,
  stagger,
  onNew,
  onMenu,
  onDragStart,
  children,
}: ProjectRowProps) {
  const { t } = useTranslation();
  const { tabs, runs } = isOpen ? NOTHING_FOLDED : folded;
  const activity = useFoldedActivity(tabs, runs);
  const starts = useStartsInFolder(view, project.path);
  const title = isThisComputer ? t('tabs.thisComputer') : name.name;
  const icon = isThisComputer ? (
    <Monitor className={own.folder} />
  ) : project.isLinuxOnly ? (
    <HardDrive className={own.folder} />
  ) : isOpen ? (
    <FolderOpen className={own.folder} />
  ) : (
    <Folder className={own.folder} />
  );
  const path = away
    ? `${tildePath(away.path)}\n${away.title}`
    : project.isLinuxOnly
      ? t('sidebar.project.linuxOnly', { path: project.path })
      : tildePath(project.path);
  const where = isCurrentFolder ? `${path}\n${t('sidebar.project.currentHint')}` : path;
  const label = [
    title,
    name.hint && !isThisComputer ? name.hint : null,
    isCurrentFolder ? t('sidebar.project.current') : null,
    t('sidebar.project.count', { count }),
    away ? away.state : project.isLinuxOnly ? t('sidebar.project.linuxOnlyShort') : null,
    activity ? t(`tabs.others.${activity}`) : null,
  ]
    .filter(Boolean)
    .join(t('common.listSeparator'));
  return (
    <TreeItem
      id={id}
      textValue={title}
      className={`${styles.row} ${own.project}`}
      data-key={id}
      data-project={project.key}
      data-open={isOpen || undefined}
      data-first={isFirst || undefined}
      data-holds-current={holdsCurrent || undefined}
      data-current-folder={isCurrentFolder || undefined}
      data-color={color}
      aria-label={label}
      style={{ '--hue': `var(--hue-${color})`, '--stagger': stagger } as CSSProperties}
      onPointerDown={onDragStart}
      onContextMenu={(event) => {
        event.preventDefault();
        onMenu({ x: event.clientX, y: event.clientY });
      }}
    >
      <TreeItemContent>
        <Button slot="chevron" className={own.toggle} excludeFromTabOrder>
          {icon}
          <ChevronRight className={own.toggleChevron} aria-hidden="true" />
        </Button>
        <span className={own.projectName} title={where}>
          <span className={own.projectTitle}>
            <Marked text={title} query={query} />
          </span>
          {name.hint && !isThisComputer && <span className={own.hint}>{name.hint}</span>}
        </span>
        {activity && (
          <span className={styles.status} aria-hidden="true">
            <TabActivityMark activity={activity} />
          </span>
        )}
        <span className={styles.tools} aria-hidden="true">
          {!project.isLinuxOnly && (
            <span
              className={styles.tool}
              aria-hidden="true"
              data-tool="new"
              title={starts.nameOf(starts.usual)}
              onPointerDown={(event) => event.stopPropagation()}
              onClick={(event) => {
                event.stopPropagation();
                onNew();
              }}
            >
              <Plus />
            </span>
          )}
          <span
            className={styles.tool}
            aria-hidden="true"
            data-tool="more"
            title={t('tabs.menu.more')}
            onPointerDown={(event) => event.stopPropagation()}
            onClick={(event) => {
              event.stopPropagation();
              const box = event.currentTarget.getBoundingClientRect();
              onMenu({ x: box.left, y: box.bottom + 2 });
            }}
          >
            <Ellipsis />
          </span>
        </span>
      </TreeItemContent>
      {children}
    </TreeItem>
  );
}
