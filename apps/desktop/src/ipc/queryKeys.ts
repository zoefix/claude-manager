import type { ClaudeEngine, InstanceId, Provider, ProxyId } from './types';

/** Cache keys. Daemon events keep these entries current, so they never go stale. */
export const queryKeys = {
  instances: ['instances'] as const,
  /** An account's picture by its version, which changes with the picture: never stale. */
  instanceAvatarRoot: (instance: InstanceId) => ['instanceAvatar', instance] as const,
  instanceAvatar: (instance: InstanceId, version: string) =>
    ['instanceAvatar', instance, version] as const,
  /** Read from Linux when shown: Claude Code may change its file itself, with no event. */
  instructions: (instance: InstanceId, of: Provider) => ['instructions', instance, of] as const,
  sshAccess: ['sshAccess'] as const,
  /** Registered SSH servers; `sshServer.changed` replaces the whole list. */
  sshServers: ['sshServers'] as const,
  /** What each SSH server is doing, polled while its page shows (kept in daemon memory only). */
  sshActivity: ['sshActivity'] as const,
  /** The hosts of `~/.ssh/config`, read afresh each time the import sheet opens. */
  sshConfigHosts: ['sshConfigHosts'] as const,
  proxies: ['proxies'] as const,
  /** The last check of each proxy, kept by the interface (the daemon has no such list). */
  proxyReports: ['proxyReports'] as const,
  proxyCheck: (proxy: ProxyId) => ['proxyCheck', proxy] as const,
  folders: ['folders'] as const,
  /** Reports the accounts' Claude sent; `feedback.claudeSent` adds each new one. */
  claudeFeedback: ['claudeFeedback'] as const,
  /** What one of them sent: never changes once kept. */
  claudeFeedbackReport: (id: string) => ['claudeFeedback', id] as const,
  /** Published pages and their allowance; `sharePage.changed` says when to read them again. */
  sharePages: ['sharePages'] as const,
  preferences: ['preferences'] as const,
  /** The wallpaper at one size, by its version, which changes with the picture: never stale. */
  wallpaper: (version: string, maxEdge: number) => ['wallpaper', version, maxEdge] as const,
  system: ['system'] as const,
  sessionsRoot: ['sessions'] as const,
  sessions: (instance: InstanceId) => ['sessions', instance] as const,
  progress: ['progress'] as const,
  /** Account copies the company delivers, while they download or import; by delivery id. */
  deliveries: ['deliveries'] as const,
  /** Where these conversations started, asked in one call; that never changes afterwards. */
  conversationOrigins: (sessions: readonly string[]) => ['conversationOrigins', sessions] as const,
  /** The titles and pins of an account's conversations; `conversations.labels` keeps them current. */
  conversationLabelsRoot: ['conversationLabels'] as const,
  conversationLabels: (instance: InstanceId) => ['conversationLabels', instance] as const,
  /** An account's whole conversation list; `conversations.indexChanged` says when to read it again. */
  conversationIndexRoot: ['conversationIndex'] as const,
  conversationIndex: (instance: InstanceId) => ['conversationIndex', instance] as const,
  /** Each account's conversation sync; read while shown, as mounts change with no event. */
  conversationSync: ['conversationSync'] as const,
  /** The latest network sample of a running account; `instance.traffic` keeps it current. */
  trafficRoot: ['traffic'] as const,
  traffic: (instance: InstanceId) => ['traffic', instance] as const,
  /** What a running account costs this computer, with two minutes of history; polled while shown. */
  usageRoot: ['usage'] as const,
  usage: (instance: InstanceId) => ['usage', instance] as const,
  quota: (instance: InstanceId) => ['quota', instance] as const,
  shortcuts: ['shortcuts'] as const,
  components: ['components'] as const,
  logins: ['logins'] as const,
  /**
   * Accounts whose Linux asked for a web page while their Chrome is closed (`desktop.wanted` with
   * `fromGuest`): the window offers to open it. One the person put away leaves.
   */
  chromeOffers: ['chromeOffers'] as const,
  authorizations: ['authorizations'] as const,
  /**
   * What the accounts' people are asked about a sign-in of Claude Desktop's, at most one each;
   * `engine.offer` keeps it current. One the person answered leaves.
   */
  engineOffers: ['engineOffers'] as const,
  diskUsage: ['diskUsage'] as const,
  /** Where accounts' sandboxes are and may go; `diskLocation.changed` carries the whole list. */
  diskLocations: ['diskLocations'] as const,
  /** How each sandbox being moved goes, by account; gone once its state is no longer `moving`. */
  diskMoves: ['diskMoves'] as const,
  guard: ['guard'] as const,
  /** Read afresh on every visit: Claude Code's settings change outside the app, with no event. */
  mcp: ['mcp'] as const,
  /** The launch options catalog is fixed for as long as the daemon runs. */
  claudeLaunchOptions: ['claudeLaunchOptions'] as const,
  claudeModelsRoot: ['claudeModels'] as const,
  claudeModelsOf: (instance: InstanceId) => ['claudeModels', instance] as const,
  /** What an account's Claude Code offers with one of its engines; `claude.modelsChanged` sets it. */
  claudeModels: (instance: InstanceId, engine: ClaudeEngine) =>
    ['claudeModels', instance, engine] as const,
  host: ['host'] as const,
  /** What this computer has for agents now, read every 2 s while 陣容 shows it. */
  hostUsage: ['hostUsage'] as const,
  doctor: ['doctor'] as const,
  /** Who is signed in; `auth.changed` keeps it current. */
  auth: ['auth'] as const,
  /**
   * Whether sending a code needs the human check, and which ways of signing in in the browser
   * the server offers; read afresh whenever signing in starts.
   */
  signInOptions: ['signInOptions'] as const,
  /** The signed-in person's passkeys, read whenever shown; no event says they changed. */
  passkeys: ['passkeys'] as const,
  /** The GitHub and Google accounts the signed-in person signed in with. */
  identities: ['identities'] as const,
  /** A newer version of the app; `update.changed` keeps it current. */
  update: ['update'] as const,
  /** Where the app runs from on disk, asked of the shell once per launch. */
  appLocation: ['appLocation'] as const,
  /** Agents on this computer; `team.agents` keeps the list current. */
  hostAgents: ['hostAgents'] as const,
  /** 協作's projects with their members (docs/crew.md); `crew.project` keeps them current. */
  crewProjects: ['crewProjects'] as const,
  /** Every account and agent as it is now; the `crew.workers` event carries the whole list. */
  crewWorkers: ['crewWorkers'] as const,
  crewGoals: (project: string) => ['crewGoals', project] as const,
  /** A project's tasks that are not closed; `crew.task` keeps them current. */
  crewOpenTasks: (project: string) => ['crewOpenTasks', project] as const,
  /** The closed ones of a project or a goal that match a search, by pages. */
  crewClosedTasks: (project: string, goal: string | null, text: string) =>
    ['crewClosedTasks', project, goal, text] as const,
  crewClosedTitles: (project: string) => ['crewClosedTitles', project] as const,
  /** A project's or a goal's tasks of one result (`docs/crew.md`〈結果〉), by pages. */
  crewResultTasks: (project: string, goal: string | null, result: string, text: string) =>
    ['crewResultTasks', project, goal, result, text] as const,
  crewTask: (task: string) => ['crewTask', task] as const,
  crewMemberImage: (project: string, member: string, version: string) =>
    ['crewMemberImage', project, member, version] as const,
  crewOldWorktrees: (project: string) => ['crewOldWorktrees', project] as const,
  crewHandbook: (project: string) => ['crewHandbook', project] as const,
  /** The local branches a goal of the folder may start from; read again as it is opened. */
  crewBranches: (project: string, folder: string | null) =>
    ['crewBranches', project, folder] as const,
  crewLineups: (project: string) => ['crewLineups', project] as const,
  /** What waits for the person; `crew.inbox` keeps it current. */
  crewInbox: (project: string) => ['crewInbox', project] as const,
  crewDigest: (project: string, day: string) => ['crewDigest', project, day] as const,
  /** A goal's flow into the work branch; read again when its counts or the inbox change. */
  crewFlow: (project: string, goal: string) => ['crewFlow', project, goal] as const,
  /** A goal's board, by filter, in pages; `crew.board` keeps the threads current. */
  crewBoard: (goal: string, kind: string, member: string) =>
    ['crewBoard', goal, kind, member] as const,
  /** One thread of a board; `crew.board` keeps it current. */
  crewThread: (thread: string) => ['crewThread', thread] as const,
  crewDecisions: (project: string, goal: string | null, text: string) =>
    ['crewDecisions', project, goal, text] as const,
  /** Watches and members' waits; `crew.watch` keeps them current. */
  crewWatches: (project: string) => ['crewWatches', project] as const,
  /** Background jobs; `crew.job` keeps them current. */
  crewJobs: (project: string) => ['crewJobs', project] as const,
  /** Read again every few seconds while shown: no event says it changed. */
  crewMachines: (project: string) => ['crewMachines', project] as const,
  /** Read again now and then, and often while its command runs. */
  crewDashboard: (project: string) => ['crewDashboard', project] as const,
  /** A goal's handover page, read again while shown: no event says it changed. */
  crewHandover: (goal: string) => ['crewHandover', goal] as const,
  /** Read again while its sizes are being measured. */
  crewWorktrees: (project: string) => ['crewWorktrees', project] as const,
  /** A task's changes; `path` is '' for the list of files. */
  crewTaskDiff: (task: string, path: string) => ['crewTaskDiff', task, path] as const,
  /** The script an open question's command runs, as read when it was asked: it never changes. */
  crewCommandScript: (task: string, question: string) =>
    ['crewCommandScript', task, question] as const,
  /**
   * What a goal's rules let through, read again as it is shown; `seen`, the newest the goal's
   * rules tell of, reads it again when a rule lets one more through.
   */
  crewRuleHits: (goal: string, seen = '') => ['crewRuleHits', goal, seen] as const,
  crewPause: ['crewPause'] as const,
  /** `cli` tells one catalog CLI from another at the same path. */
  agentOptions: (kind: string, cli: string | undefined, program: string, codexHome = '') =>
    ['agentOptions', kind, cli ?? '', program, codexHome] as const,
  /** Agent programs on PATH, looked for afresh each time the add sheet opens. */
  detectedAgents: ['detectedAgents'] as const,
  /** The agent CLIs the daemon can run; fixed for as long as the daemon runs. */
  agentCatalog: ['agentCatalog'] as const,
};
