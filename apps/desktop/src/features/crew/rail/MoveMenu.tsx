import type { ReactNode } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember, CrewProject, TeamMemberRef } from '@/ipc/types';
import { Menu, MenuItem } from '@/ui/Menu';
import { useMemberStanding } from '../chat/useCrewMentions';
import { mayStandIn, workerKey } from '../model/workers';
import { MemberAvatar } from '../people/MemberAvatar';
import { useWorkers } from '../useWorkers';

/** The cards a task may be handed to: every member but 駕駛員, `exclude` aside. */
export function movableTo(project: CrewProject, exclude?: string): CrewMember[] {
  return project.members.filter((member) => member.isLead !== true && member.id !== exclude);
}

/**
 * The same cards. With `avoid`, the account or agent whose own trouble stopped the task, they are
 * those this app offers by itself: its other cards come last, and whoever may not stand in for it
 * is left to the menu the person opens.
 */
export function useMovableTo(
  project: CrewProject,
  exclude: string | undefined,
  avoid: TeamMemberRef | undefined,
): CrewMember[] {
  const { workers } = useWorkers();
  const members = movableTo(project, exclude);
  if (avoid === undefined) return members;
  const isAvoided = (member: CrewMember) => workerKey(member.worker) === workerKey(avoid);
  return members
    .filter((member) => mayStandIn(member.worker, avoid, workers))
    .toSorted((a, b) => Number(isAvoided(a)) - Number(isAvoided(b)));
}

/**
 * Hands tasks to another member: each with who does its work, how it stands and what room it
 * has. `children` is the button that opens it.
 */
export function MoveMenu({
  project,
  exclude,
  avoid,
  onPick,
  isOpen,
  onOpenChange,
  children,
}: {
  project: CrewProject;
  exclude?: string | undefined;
  /** What stopped the task is this account's or agent's own: see `useMovableTo`. */
  avoid?: TeamMemberRef | undefined;
  onPick: (member: CrewMember) => void;
  isOpen?: boolean;
  onOpenChange?: (isOpen: boolean) => void;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const standing = useMemberStanding(project);
  const members = useMovableTo(project, exclude, avoid);
  return (
    <MenuTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
      {children}
      <Menu
        aria-label={t('crewRail.actions.moveTo')}
        placement="top start"
        onAction={(id) => {
          const member = members.find((each) => each.id === id);
          if (member) onPick(member);
        }}
      >
        {members.map((member) => (
          <MenuItem
            key={member.id}
            id={member.id}
            textValue={member.name}
            icon={<MemberAvatar project={project.id} member={member} size={20} />}
            detail={`${member.workerName} · ${standing(member)}`}
          >
            {member.name}
          </MenuItem>
        ))}
      </Menu>
    </MenuTrigger>
  );
}
