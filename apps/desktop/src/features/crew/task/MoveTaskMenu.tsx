import { ArrowLeftRight } from 'lucide-react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewProject, CrewTask, TeamMemberRef } from '@/ipc/types';
import { Menu, MenuItem } from '@/ui/Menu';
import { useMemberStanding } from '../chat/useCrewMentions';
import { MemberAvatar } from '../people/MemberAvatar';
import { useMovableTo } from '../rail/MoveMenu';
import { TalkButton } from '../ui/TalkButton';
import type { TaskActions } from './useTaskActions';

/**
 * Everyone else who could take it, with how each stands and what room it has; with `avoid`, those
 * this app offers itself (`useMovableTo`).
 */
export function MoveTaskMenu({
  project,
  task,
  actions,
  variant = 'card',
  avoid,
}: {
  project: CrewProject;
  task: CrewTask;
  actions: TaskActions;
  variant?: 'card' | 'primary';
  avoid?: TeamMemberRef;
}) {
  const { t } = useTranslation();
  const standing = useMemberStanding(project);
  const others = useMovableTo(project, task.member, avoid);
  if (others.length === 0) return null;
  return (
    <MenuTrigger>
      <TalkButton
        variant={variant}
        size="small"
        icon={<ArrowLeftRight size={13} strokeWidth={2} aria-hidden="true" />}
      >
        {t('crew.task.move')}
      </TalkButton>
      <Menu
        aria-label={t('crew.task.move')}
        placement="bottom start"
        onAction={(id) => {
          const member = others.find((one) => one.id === id);
          if (member) actions.move(member.id);
        }}
      >
        {others.map((member) => (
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
