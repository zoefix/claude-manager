// The mock's answers on projects, members, workers, lineups and the pause.
import { defaultProvider } from '@/features/claudeChat/provider';
import {
  MAX_LEAD_WATCHES,
  MAX_NEWS_MINUTES,
  MAX_OPEN_GOALS,
  MAX_READ_FOLDER_CHARS,
  MAX_READ_FOLDERS,
  MIN_LEAD_WATCHES,
} from '@/features/crew/lineup/model/limits';
import { isWithin } from '@/lib/paths';
import type { CrewProject, InstanceId, Provider, TeamMemberRef } from '../../types';
import { workerKey } from './samples';
import { type CrewState, type Handlers, missing, refused } from './state';

const copy = <T>(value: T): T => structuredClone(value);

/** The daemon's checks of the folders members may read, as far as the mock knows the disk. */
function readFolderRefusal(crew: CrewState, project: CrewProject, folders: readonly string[]) {
  const field = 'memberReadFolders';
  if (folders.length > MAX_READ_FOLDERS) {
    return refused('invalid_request', 'too many folders', { field, reason: 'too_many' });
  }
  const roots = [...project.folders, ...crew.runtime.state.folders.map((folder) => folder.path)];
  for (const folder of folders) {
    let reason: string | null = null;
    if (folder.length > MAX_READ_FOLDER_CHARS) reason = 'too_long';
    else if (!folder.startsWith('/')) reason = 'relative';
    else if (folder.split('/').includes('..')) reason = 'parent';
    else if (!roots.some((root) => isWithin(folder, root))) reason = 'outside';
    if (reason)
      return refused('invalid_request', `${folder}: ${reason}`, { field, reason, folder });
  }
  return null;
}

const MEMBERS: Record<Provider, (account: InstanceId) => TeamMemberRef> = {
  claude: (account) => ({ account }),
  codex: (codex) => ({ codex }),
};

/** Which of the account's two leads a new project: the one asked for, else Claude where it is. */
function leadOf(crew: CrewState, account: InstanceId, asked?: Provider): TeamMemberRef {
  const { instance } = crew.runtime.findInstance(account);
  return MEMBERS[asked ?? defaultProvider(instance)](instance.id);
}

export function directoryHandlers(crew: CrewState) {
  return {
    'crew.projects': () => copy(crew.projects),
    'crew.createProject': ({ name, folders, lead, leadProvider }) => {
      const at = crew.runtime.timestamp();
      const project: CrewProject = {
        id: crew.id('g'),
        ...(name ? { name } : {}),
        folders,
        members: [],
        capacities: [],
        askBeforeLanding: false,
        createdAt: at,
        updatedAt: at,
      };
      if (lead) {
        const worker = leadOf(crew, lead, leadProvider);
        crew.put(project, { name: '駕駛員', worker, isLead: true });
      }
      crew.projects.push(project);
      return crew.changedProject(project);
    },
    'crew.updateProject': ({
      project: id,
      name,
      folders,
      capacities,
      askBeforeLanding,
      ...more
    }) => {
      const project = crew.project(id);
      if (name !== undefined) {
        if (name.trim() === '') delete project.name;
        else project.name = name.trim();
      }
      if (folders) project.folders = folders;
      if (capacities) project.capacities = capacities;
      if (askBeforeLanding !== undefined) project.askBeforeLanding = askBeforeLanding;
      const {
        handIn,
        keepMergedWorktrees,
        spareWorktrees,
        memberCommands,
        machineCommand,
        dashboardCommand,
        board,
      } = more;
      if (more.memberReadFolders) {
        const kept = more.memberReadFolders.map((folder) => folder.replace(/(.)\/+$/, '$1'));
        const refusal = readFolderRefusal(crew, project, kept);
        if (refusal) throw refusal;
        if (kept.length > 0) project.memberReadFolders = kept;
        else delete project.memberReadFolders;
      }
      if (handIn) {
        if (handIn.command.trim()) project.handIn = handIn;
        else delete project.handIn;
      }
      if (keepMergedWorktrees !== undefined) project.keepMergedWorktrees = keepMergedWorktrees;
      if (spareWorktrees !== undefined) project.spareWorktrees = spareWorktrees;
      if (memberCommands) project.memberCommands = memberCommands;
      if (machineCommand !== undefined) {
        if (machineCommand.trim()) project.machineCommand = machineCommand.trim();
        else delete project.machineCommand;
      }
      if (dashboardCommand !== undefined) {
        if (dashboardCommand.trim()) project.dashboardCommand = dashboardCommand.trim();
        else delete project.dashboardCommand;
      }
      if (board !== undefined) project.board = board;
      const { defaultVerifier } = more;
      if (defaultVerifier !== undefined) {
        const card = defaultVerifier.trim();
        if (card === '') delete project.defaultVerifier;
        else if (!project.members.some((member) => member.id === card)) {
          throw refused('invalid_request', 'the project has no such member', {
            field: 'defaultVerifier',
            reason: 'unknown',
          });
        } else project.defaultVerifier = card;
      }
      const { leadsOpenGoals, maxOpenGoals, maxWatches } = more;
      if (leadsOpenGoals !== undefined) project.leadsOpenGoals = leadsOpenGoals;
      if (maxOpenGoals !== undefined) {
        if (!Number.isInteger(maxOpenGoals) || maxOpenGoals < 1 || maxOpenGoals > MAX_OPEN_GOALS) {
          throw refused('invalid_request', `pilots may keep 1 to ${MAX_OPEN_GOALS} goals open`, {
            field: 'maxOpenGoals',
            reason: 'range',
            limit: String(MAX_OPEN_GOALS),
          });
        }
        project.maxOpenGoals = maxOpenGoals;
      }
      const { switchCodexAccounts } = more;
      if (switchCodexAccounts) project.switchCodexAccounts = true;
      else if (switchCodexAccounts === false) delete project.switchCodexAccounts;
      const { newsMinutes } = more;
      if (newsMinutes !== undefined) {
        if (!Number.isInteger(newsMinutes) || newsMinutes < 0 || newsMinutes > MAX_NEWS_MINUTES) {
          throw refused(
            'invalid_request',
            `news is held back at most ${MAX_NEWS_MINUTES} minutes`,
            {
              field: 'newsMinutes',
              reason: 'range',
              limit: String(MAX_NEWS_MINUTES),
            },
          );
        }
        project.newsMinutes = newsMinutes;
      }
      if (maxWatches !== undefined) {
        const within = maxWatches >= MIN_LEAD_WATCHES && maxWatches <= MAX_LEAD_WATCHES;
        if (!Number.isInteger(maxWatches) || !within) {
          throw refused(
            'invalid_request',
            `a pilot keeps ${MIN_LEAD_WATCHES} to ${MAX_LEAD_WATCHES} watches at once`,
            { field: 'maxWatches', reason: 'range', limit: String(MAX_LEAD_WATCHES) },
          );
        }
        project.maxWatches = maxWatches;
      }
      return crew.changedProject(project);
    },
    'crew.deleteProject': ({ project: id }) => {
      crew.project(id);
      crew.projects = crew.projects.filter((each) => each.id !== id);
      crew.goals = crew.goals.filter((each) => each.project !== id);
      crew.tasks = crew.tasks.filter((each) => each.project !== id);
      crew.runtime.emit({ event: 'crew.projectRemoved', data: { id } });
      return null;
    },
    'crew.addMember': ({ project: id, member }) => {
      const project = crew.project(id);
      if (project.members.some((each) => each.name.toLowerCase() === member.name.toLowerCase())) {
        throw refused('conflict', 'the project has a member of that name', { reason: 'name' });
      }
      crew.put(project, member);
      return crew.changedProject(project);
    },
    'crew.updateMember': ({ project: id, id: memberId, member }) => {
      const project = crew.project(id);
      const at = project.members.findIndex((each) => each.id === memberId);
      const before = project.members[at];
      if (!before) throw missing('member');
      project.members[at] = crew.member(member, memberId, before);
      crew.order(project);
      return crew.changedProject(project);
    },
    'crew.removeMember': ({ project: id, member }) => {
      const project = crew.project(id);
      if (crew.tasks.some((task) => task.member === member && task.state === 'working')) {
        throw refused('conflict', 'the member works on a task', { reason: 'working' });
      }
      project.members = project.members.filter((each) => each.id !== member);
      return crew.changedProject(project);
    },
    'crew.moveMember': ({ project: id, member, before }) => {
      const project = crew.project(id);
      const moved = project.members.find((each) => each.id === member);
      if (!moved) throw missing('member');
      const rest = project.members.filter((each) => each.id !== member);
      const at = before ? rest.findIndex((each) => each.id === before) : -1;
      rest.splice(at < 0 ? rest.length : at, 0, moved);
      project.members = rest;
      crew.order(project);
      return crew.changedProject(project);
    },
    'crew.holdMember': ({ project: id, member, isHeld }) => {
      const project = crew.project(id);
      const card = project.members.find((each) => each.id === member);
      if (!card) throw missing('member');
      if (isHeld) card.isHeld = true;
      else delete card.isHeld;
      return crew.changedProject(project);
    },
    'crew.setMemberImage': ({ project: id, member, data }) => {
      const project = crew.project(id);
      const card = project.members.find((each) => each.id === member);
      if (!card) throw missing('member');
      card.avatar = data
        ? { kind: 'image', version: crew.id('v') }
        : { kind: 'icon', icon: 'code', color: 'slate' };
      return crew.changedProject(project);
    },
    'crew.memberImage': () => null,
    'crew.handbook': ({ project }) => ({ project, text: crew.handbooks.get(project) ?? '' }),
    'crew.setHandbook': ({ project, text }) => {
      crew.handbooks.set(project, text);
      const handbook = {
        project,
        text,
        updatedAt: crew.runtime.timestamp(),
        by: 'user' as const,
      };
      crew.runtime.emit({ event: 'crew.handbook', data: handbook });
      return handbook;
    },
    'crew.giveFolder': ({ project: id, folder: folderId, account }) => {
      crew.project(id);
      const folder = crew.runtime.findFolder(folderId);
      if (!folder.instances.includes(account)) folder.instances.push(account);
      folder.readOnly = folder.readOnly.filter((each) => each !== account);
      for (const task of crew.tasks) {
        if (task.wait?.wider?.folder !== folderId || task.wait.wider.account !== account) continue;
        task.wait = { reason: 'seat' };
        task.next = 'itself';
        crew.runtime.emit({ event: 'crew.task', data: copy(task) });
      }
      crew.runtime.emit({ event: 'folder.changed', data: copy(folder) });
      return copy(folder);
    },
    'crew.workers': () => copy(crew.workers),
    'crew.endRest': ({ helper, codex, agent }) => {
      const account = helper ? { account: helper } : codex ? { codex } : undefined;
      const key = workerKey(account ?? { agent: agent ?? '' });
      for (const each of crew.workers) {
        if (workerKey(each.worker) !== key) continue;
        each.state = 'ready';
        delete each.until;
        delete each.holdsNewStarts;
        delete each.familyRests;
        // Trying again forgets settings that did not load; a sign-in's own trouble stays.
        if (each.problem === 'org_settings') {
          delete each.problem;
          delete each.detail;
        }
      }
      crew.runtime.emit({ event: 'crew.workers', data: copy(crew.workers) });
      for (const project of crew.projects) crew.tellInbox(project.id);
      return copy(crew.workers);
    },
    'crew.lineups': ({ project }) =>
      copy(crew.lineups.filter((lineup) => lineup.project === project)),
    'crew.applyLineup': ({ lineup: id, members }) => {
      const lineup = crew.lineup(id);
      const project = crew.project(lineup.project);
      const cards = members ?? lineup.cards.map((card) => card.member);
      for (const card of cards) crew.put(project, card);
      lineup.applied = cards;
      crew.changedProject(project);
      return crew.decided(lineup, 'applied');
    },
    'crew.dismissLineup': ({ lineup }) => crew.decided(crew.lineup(lineup), 'dismissed'),
    'crew.pauseAll': () => crew.setPause(true),
    'crew.resumeAll': () => crew.setPause(false),
    'crew.pauseState': () => copy(crew.pause),
  } satisfies Partial<Handlers>;
}
