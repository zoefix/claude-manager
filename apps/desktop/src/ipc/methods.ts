import type {
  AccountArchiveCreated,
  AccountArchiveImported,
  AccountArchiveSummary,
  AddChatFile,
  AddChatImage,
  AddCrewMember,
  AddFeedbackImage,
  AddFolder,
  AddProvider,
  AddStoreComment,
  AddTeamImage,
  AgentCli,
  AgentOptions,
  AgentOptionsQuery,
  AnswerCrewAsk,
  AnswerCrewTask,
  AnswerPairing,
  AnswerPluginGrant,
  ApplyAsDeveloper,
  ApplyCrewLineup,
  ApproveCrewCommand,
  ApproveCrewCommands,
  ArchiveOperationTarget,
  ArrangeProjects,
  AskChat,
  AuthorizeEngine,
  AuthStatus,
  BackupCreated,
  BackupSummary,
  BeginWallpaperUpload,
  BrowserLink,
  BrowserLocalService,
  BrowserLocalServicesQuery,
  BrowserStatus,
  ChangeCrewHandIn,
  ChatAskAnswer,
  ChatCommand,
  ChatCommandResult,
  ChatDesktop,
  ChatDesktopCommand,
  ChatDesktopQuery,
  ChatFileAdded,
  ChatHello,
  ChatHelloReply,
  ChatHost,
  ChatHostImage,
  ChatHostImageAdded,
  ChatHostImageTarget,
  ChatHostQuery,
  ChatHostTarget,
  ChatImageAdded,
  ChatImageChunk,
  ChatImageQuery,
  ChatItemsPage,
  ChatItemsQuery,
  ChatListPage,
  ChatListQuery,
  ChatRunningTasks,
  ChatSendQuery,
  ChatSendState,
  ChatStarted,
  Check,
  CheckDiskFolder,
  CheckFolder,
  ClaudeEngines,
  ClaudeExtensionStatus,
  ClaudeFeedback,
  ClaudeFeedbackSummary,
  ClaudeFeedbackTarget,
  ClaudeInstructions,
  ClaudeLaunchOption,
  ClaudeModels,
  ClaudeModelsQuery,
  CloseCrewTask,
  ClosedFloatingWindow,
  CodexModels,
  CodexStatus,
  ComponentInfo,
  ComponentTarget,
  ContinuedInDesktop,
  ContinueInDesktop,
  ConversationDeleted,
  ConversationIndex,
  ConversationLabels,
  ConversationOrigin,
  ConversationOriginsQuery,
  ConversationSyncStatus,
  ConversationTarget,
  CreateAccountArchive,
  CreateBackup,
  CreatedDeveloperKey,
  CrewAskTarget,
  CrewBatch,
  CrewBatchOutcome,
  CrewBoard,
  CrewBoardQuery,
  CrewBranches,
  CrewBranchesQuery,
  CrewClearedWorktrees,
  CrewCommandScript,
  CrewCommandScriptQuery,
  CrewDashboard,
  CrewDashboardQuery,
  CrewDecisionPage,
  CrewDecisionsQuery,
  CrewDigest,
  CrewDigestQuery,
  CrewFlow,
  CrewGoal,
  CrewGoalTarget,
  CrewHandbook,
  CrewHandover,
  CrewInbox,
  CrewJob,
  CrewJobTarget,
  CrewLineup,
  CrewLineupQuery,
  CrewLineupTarget,
  CrewMachines,
  CrewMemberTarget,
  CrewMerge,
  CrewOldWorktrees,
  CrewProject,
  CrewProjectTarget,
  CrewRuleHit,
  CrewRuleHitsQuery,
  CrewSent,
  CrewTask,
  CrewTaskDetail,
  CrewTaskDiff,
  CrewTaskDiffQuery,
  CrewTaskPage,
  CrewTasksQuery,
  CrewTaskTarget,
  CrewThread,
  CrewThreadTarget,
  CrewWatch,
  CrewWatchTarget,
  CrewWorker,
  CrewWorktrees,
  DecideCrewRule,
  DeclineEngineOffer,
  DeleteConversation,
  DeleteInstance,
  DeskNotices,
  DetectedHostAgent,
  DevBuildRequest,
  DevBuildResult,
  DeveloperApplicationState,
  DeveloperKey,
  DeveloperKeyTarget,
  DeveloperProfile,
  DeveloperProfileState,
  DevInstall,
  DevLogs,
  DevLogsQuery,
  DevStatus,
  DevToolAnswer,
  DevToolCall,
  DiskFolderCheck,
  DiskLocations,
  DiskUsage,
  DismissDeskNotices,
  DraftProxy,
  EndChat,
  EndTeamRest,
  EngineAuthorization,
  EngineAuthorizationTarget,
  FeedbackDraft,
  FeedbackImage,
  FeedbackImageTarget,
  FeedbackReceipt,
  FeedbackTarget,
  FinishVoice,
  FolderCheck,
  FolderTarget,
  FolderView,
  ForkCrewTask,
  GiveCrewFolder,
  GuardItem,
  GuardTarget,
  HoldCrewMember,
  HostAgent,
  HostAgentTarget,
  HostControlStatus,
  HostUsage,
  ImportSshServers,
  InstallComponent,
  InstalledPlugins,
  InstallPlugin,
  InstallShortcuts,
  InstallSshKey,
  InstanceAvatar,
  InstanceQuota,
  InstanceStatus,
  InstanceTarget,
  InstanceUsage,
  InstanceView,
  ItemTextPage,
  ItemTextQuery,
  LikeStoreComment,
  LinkConversation,
  LinkedIdentity,
  ListVoiceModels,
  LoginTarget,
  MarkChatSeen,
  McpServer,
  McpServers,
  McpServerTarget,
  MergeCrewTasks,
  MoveCrewMember,
  MoveCrewTask,
  MoveDisk,
  NewChatHost,
  NewCrewProject,
  NewDeveloperKey,
  NewHostAgent,
  NewInstance,
  NewMcpServer,
  NewPortForward,
  NewProxy,
  NewSshServer,
  OpenAccountArchive,
  OpenBackup,
  OpenBrowser,
  OpenBrowserFile,
  OpenConversation,
  OpenCrewGoal,
  PairedPhone,
  PairedPhoneRemoved,
  PairingQr,
  PairingView,
  Passkey,
  PasskeyTarget,
  PhoneNoticeTarget,
  PhoneTerminalTarget,
  PinConversation,
  PluginGrantLogQuery,
  PluginGrantRecord,
  PluginGrants,
  PluginGrantTarget,
  PluginImage,
  PluginLogLine,
  PluginLogsQuery,
  PluginPreview,
  PluginSlug,
  PluginTarget,
  PluginUiCall,
  PluginUiFile,
  PluginUiFileQuery,
  PluginUsage,
  PluginWindows,
  PolishVoice,
  PortForward,
  PortForwardTarget,
  PortInterface,
  PostCrewBoard,
  Preferences,
  PreferencesPatch,
  PrepareFeedback,
  PresetSummary,
  PreviewPlugin,
  PromptHistoryPage,
  PromptHistoryQuery,
  ProxyCheck,
  ProxyLink,
  ProxyLinkPreview,
  ProxyServer,
  ProxyTarget,
  PutChatHostImage,
  RecheckProxy,
  RegisterAccount,
  RelocateDisks,
  RemoteActivity,
  RemoteActivityQuery,
  RemoteStatus,
  RemoveBrowserLocalService,
  RemoveCrewWorktree,
  RemoveDevPlugin,
  RemovePairedPhone,
  RemoveProvider,
  RenameConversation,
  ReportToStore,
  ResetParams,
  RestoreReport,
  RunningTasksQuery,
  SendAuthCode,
  SendBackCrewReview,
  SendCrewGoal,
  SendCrewTask,
  SessionInfo,
  SetAvatar,
  SetBrowserLocalService,
  SetClaudeInstructions,
  SetCrewHandbook,
  SetCrewMemberImage,
  SetCrossAccountConsent,
  SetDefaultDiskLocation,
  SetDeskQuiet,
  SetDeskSight,
  SetDevAutoReload,
  SetDeveloperAvatar,
  SetDevMode,
  SetFolderAccess,
  SetFolderReadOnly,
  SetInstanceAvatar,
  SetMcpEnabled,
  SetPluginAccounts,
  SetPluginAutoUpdate,
  SetPluginEnabled,
  SetPluginFolders,
  SetRemoteEnabled,
  SetSharePageEnabled,
  SetSharePageExpiry,
  SetSshServerAccess,
  SetStoreRating,
  SettleCrewThread,
  SetVoiceKey,
  SetWallpaper,
  SharePage,
  SharePages,
  SharePageTarget,
  ShortcutStatus,
  ShutdownParams,
  SignIn,
  SignInOptions,
  SignInToCodex,
  SignOutEngine,
  Snapshot,
  SshAccess,
  SshAccessTest,
  SshConfigHost,
  SshForwardTarget,
  SshImportResult,
  SshServer,
  SshServerActivity,
  SshServerTarget,
  SshTestResult,
  StartChat,
  StartCrewGoal,
  StartInstance,
  StartVoice,
  StartWebSignIn,
  StopAll,
  StopInstance,
  StoreCatalog,
  StoreCatalogQuery,
  StoreComment,
  StoreCommentLikes,
  StoreCommentPage,
  StoreCommentsQuery,
  StoreCommentTarget,
  StoreImageQuery,
  StorePluginPage,
  StorePluginQuery,
  StoreRatingState,
  StoreRatingsQuery,
  StoreReleaseNotes,
  StoreReleaseNotesQuery,
  StoreReviewPage,
  StoreSlug,
  StoreStatus,
  SubmitEngineCode,
  SubmitFeedback,
  SubSessionModels,
  SubSessionSwitches,
  SystemStatus,
  TeamImageAdded,
  TeamRoleImage,
  TeamsPauseState,
  TeamTranscript,
  TeamTranscriptQuery,
  TestSshServer,
  TestVoice,
  UpdateChatHost,
  UpdateCrewGoal,
  UpdateCrewMember,
  UpdateCrewProject,
  UpdateDeveloperProfile,
  UpdateFile,
  UpdateHostAgent,
  UpdateInstance,
  UpdatePairedPhone,
  UpdatePortForward,
  UpdateProfile,
  UpdateProxy,
  UpdateSshServer,
  UpdateStatus,
  UsageQuery,
  VoiceAudio,
  VoiceModels,
  VoiceResult,
  VoiceStatus,
  VoiceTarget,
  VoiceTest,
  Wallpaper,
  WallpaperChunk,
  WallpaperQuery,
  WallpaperUpload,
} from './types';

/** Unary methods, mirroring `methods!` in crates/cm-proto/src/method.rs. */
export interface Methods {
  'account.archive.create': { params: CreateAccountArchive; result: AccountArchiveCreated };
  'account.archive.inspect': { params: OpenAccountArchive; result: AccountArchiveSummary };
  'account.archive.import': { params: OpenAccountArchive; result: AccountArchiveImported };
  /** Stops the named export, inspection or import, which then fails with `cancelled`. */
  'account.archive.cancel': { params: ArchiveOperationTarget; result: null };
  'system.status': { params: null; result: SystemStatus };
  'auth.status': { params: null; result: AuthStatus };
  /** Whether sending a code needs the human check; `true` whenever the server can't say. */
  'auth.signInOptions': { params: null; result: SignInOptions };
  /** Sends an email code once the server accepted the Turnstile token. */
  'auth.sendCode': { params: SendAuthCode; result: null };
  'auth.register': { params: RegisterAccount; result: AuthStatus };
  'auth.login': { params: SignIn; result: AuthStatus };
  'auth.logout': { params: null; result: AuthStatus };
  /** Starts signing in in the system browser; `auth.changed` shows it waiting, then how it ended. */
  'auth.startWebSignIn': { params: StartWebSignIn; result: BrowserLink };
  /** Stops waiting for the browser and forgets a failed sign-in there. */
  'auth.cancelWebSignIn': { params: null; result: AuthStatus };
  /** The signed-in person's passkeys, oldest first. */
  'auth.passkeys': { params: null; result: Passkey[] };
  'auth.removePasskey': { params: PasskeyTarget; result: null };
  /** A one-time page for the system browser that adds a passkey. */
  'auth.addPasskey': { params: null; result: BrowserLink };
  /** The GitHub and Google accounts the person signed in with. */
  'auth.identities': { params: null; result: LinkedIdentity[] };
  'profile.update': { params: UpdateProfile; result: AuthStatus };
  'profile.setAvatar': { params: SetAvatar; result: AuthStatus };
  'profile.removeAvatar': { params: null; result: AuthStatus };
  /** What the background service knows about a newer version; checking is separate. */
  'update.status': { params: null; result: UpdateStatus };
  /** Asks the server now; answers once it knows. */
  'update.check': { params: null; result: UpdateStatus };
  /** Starts downloading and verifying the latest version; `update.changed` events follow. */
  'update.download': { params: null; result: UpdateStatus };
  /** The downloaded, verified update, for the app shell that installs it. */
  'update.file': { params: null; result: UpdateFile };
  /** The shell could not apply the downloaded patch: the whole release downloads instead. */
  'update.withoutPatch': { params: null; result: UpdateStatus };
  'system.snapshot': { params: null; result: Snapshot };
  'system.shutdown': { params: ShutdownParams; result: null };
  'system.doctor': { params: null; result: Check[] };
  /** Bytes allocated by category and by account; `isPartial` when some are lower bounds. */
  'system.diskUsage': { params: null; result: DiskUsage };
  /** Deletes every account, proxy, folder, and preference; `confirm` is `RESET_CONFIRMATION`. */
  'system.reset': { params: ResetParams; result: null };
  /** Gathers and cleans logs for a report into a draft that stays on this computer. */
  'feedback.prepare': { params: PrepareFeedback; result: FeedbackDraft };
  /** Adds a screenshot, re-encoded as PNG without its metadata. */
  'feedback.addImage': { params: AddFeedbackImage; result: FeedbackImage };
  'feedback.removeImage': { params: FeedbackImageTarget; result: null };
  /** Sends the report; `feedback.progress` events follow. Again after a failure, it resumes. */
  'feedback.submit': { params: SubmitFeedback; result: FeedbackReceipt };
  /** Stops a sending report and forgets the draft. */
  'feedback.discard': { params: FeedbackTarget; result: null };
  /** Reports the accounts' Claude sent by itself with `cm-feedback`, newest first. */
  'feedback.claudeList': { params: null; result: ClaudeFeedbackSummary[] };
  /** Exactly what one of them sent. */
  'feedback.claudeGet': { params: ClaudeFeedbackTarget; result: ClaudeFeedback };
  /** The signed-in person's published pages, newest change first, and their allowance. */
  'sharePage.list': { params: null; result: SharePages };
  /** Turns a link off (it then says so) or on; a page staff locked can't be turned on. */
  'sharePage.setEnabled': { params: SetSharePageEnabled; result: SharePage };
  /** When the link stops working by itself; `null` for never. A past time is refused. */
  'sharePage.setExpiry': { params: SetSharePageExpiry; result: SharePage };
  /** Removes the page and its files; the link stops working at once. */
  'sharePage.delete': { params: SharePageTarget; result: null };
  /** Whether the store is shown and this build can install from it; `store.changed` follows. */
  'store.status': { params: null; result: StoreStatus };
  /** A page of the catalog in the order asked for; `store_closed` while the store is not open. */
  'store.catalog': { params: StoreCatalogQuery; result: StoreCatalog };
  /** A plugin's page; `plugin_unavailable` once it was taken off the store. */
  'store.plugin': { params: StorePluginQuery; result: StorePluginPage };
  /** An icon, screenshot or avatar a catalog or page named, as a `data:` URL for `<img>` only. */
  'store.image': { params: StoreImageQuery; result: PluginImage };
  /** What changed in a version, as its publisher wrote it: plain text, for the update panel. */
  'store.releaseNotes': { params: StoreReleaseNotesQuery; result: StoreReleaseNotes };
  'store.rating': { params: StoreSlug; result: StoreRatingState };
  /** Replaces the person's rating whole; `plugin_not_installed` unless they installed it once. */
  'store.setRating': { params: SetStoreRating; result: StoreRatingState };
  'store.removeRating': { params: StoreSlug; result: StoreRatingState };
  /** Ratings with text, newest first. */
  'store.ratings': { params: StoreRatingsQuery; result: StoreReviewPage };
  /** A plugin's comments, or the replies under one (`root`). */
  'store.comments': { params: StoreCommentsQuery; result: StoreCommentPage };
  'store.addComment': { params: AddStoreComment; result: StoreComment };
  'store.removeComment': { params: StoreCommentTarget; result: null };
  'store.likeComment': { params: LikeStoreComment; result: StoreCommentLikes };
  'store.report': { params: ReportToStore; result: null };
  /** The plugins here, those removed lately and the auto-update switch; `plugin.changed` follows. */
  'plugin.list': { params: null; result: InstalledPlugins };
  /** The install panel, made from the plugin's checked, signed package. */
  'plugin.preview': { params: PreviewPlugin; result: PluginPreview };
  /** Answers once the plugin runs; `plugin.progress` events follow meanwhile. */
  'plugin.install': { params: InstallPlugin; result: null };
  /** Stops an install or update under way; it answers `cancelled`. */
  'plugin.cancel': { params: PluginSlug; result: null };
  /** Its data stays 7 days for `plugin.restore`. */
  'plugin.uninstall': { params: PluginTarget; result: null };
  'plugin.restore': { params: PluginTarget; result: null };
  'plugin.setEnabled': { params: SetPluginEnabled; result: null };
  'plugin.checkUpdates': { params: null; result: InstalledPlugins };
  /** Answers once the new version runs; `plugin.progress` events follow meanwhile. */
  'plugin.update': { params: PluginTarget; result: null };
  'plugin.setAutoUpdate': { params: SetPluginAutoUpdate; result: null };
  'plugin.setAccounts': { params: SetPluginAccounts; result: null };
  /** The shared folders its conversations may read, whole; at most `MAX_PLUGIN_FOLDERS`. */
  'plugin.setFolders': { params: SetPluginFolders; result: null };
  /** The newest lines of a plugin's log, oldest first. */
  'plugin.logs': { params: PluginLogsQuery; result: PluginLogLine[] };
  'plugin.icon': { params: PluginTarget; result: PluginImage };
  /** The windows plugins want open, for the shell alone, which opens and closes them. */
  'plugin.windows': { params: null; result: PluginWindows };
  /** A plugin's floating window is gone, and why; only the shell says so. */
  'plugin.windowClosed': { params: ClosedFloatingWindow; result: null };
  /** A file of the running version's pages, for the shell; only under `ui/` and signed. */
  'plugin.uiFile': { params: PluginUiFileQuery; result: PluginUiFile };
  /** JSON text a plugin's page sends the plugin; answers come as `plugin.uiMessage` events. */
  'plugin.uiCall': { params: PluginUiCall; result: null };
  /** Sessions an official plugin asked for that have not ended; `plugin.grantsChanged` follows. */
  'plugin.grants': { params: null; result: PluginGrants };
  /** The person's decision; `not_found` once it has ended. Refusing one that goes on ends it. */
  'plugin.grantAnswer': { params: AnswerPluginGrant; result: null };
  /** Ends it at once; nothing changes when it has ended. */
  'plugin.grantEnd': { params: PluginGrantTarget; result: null };
  /** This computer's records of the last 90 days, newest first. */
  'plugin.grantLog': { params: PluginGrantLogQuery; result: PluginGrantRecord[] };
  /** Developer mode on this computer; `plugin.devChanged` tells every change. */
  'plugin.devStatus': { params: null; result: DevStatus };
  /** On only after the system verified the person; off stops the plugins loaded from folders. */
  'plugin.devSetEnabled': { params: SetDevMode; result: DevStatus };
  /** Answers once cm-plugin is done; `busy` while another build runs. */
  'plugin.devBuild': { params: DevBuildRequest; result: DevBuildResult };
  'plugin.devCancel': { params: null; result: null };
  /** Answers once the build runs. */
  'plugin.devInstall': { params: DevInstall; result: null };
  'plugin.devReload': { params: PluginTarget; result: DevBuildResult };
  'plugin.devSetAutoReload': { params: SetDevAutoReload; result: null };
  'plugin.devRemove': { params: RemoveDevPlugin; result: null };
  /** Lines after `after`, oldest first; any plugin, in developer mode. */
  'plugin.devLogs': { params: DevLogsQuery; result: DevLogs };
  'plugin.devUsage': { params: PluginTarget; result: PluginUsage };
  /** One of the local developer tools `cm plugins mcp` relays; a refusal is in the answer. */
  'plugin.devTool': { params: DevToolCall; result: DevToolAnswer };
  /** The person's newest application to be a developer, and the developer they are once one. */
  'developer.application': { params: null; result: DeveloperApplicationState };
  /** Refused with `application_pending`, `already_developer` or `store_suspended`. */
  'developer.apply': { params: ApplyAsDeveloper; result: DeveloperApplicationState };
  /** The developer's keys, newest first, revoked and expired ones too; never a key itself. */
  'developer.keys': { params: null; result: DeveloperKey[] };
  /** The only answer that ever holds the key; `too_many_keys` at the limit. */
  'developer.createKey': { params: NewDeveloperKey; result: CreatedDeveloperKey };
  /** It stops working at once and stays listed as revoked. */
  'developer.revokeKey': { params: DeveloperKeyTarget; result: DeveloperKey };
  /** The developer, and the links and picture the store shows by their name. */
  'developer.profile': { params: null; result: DeveloperProfileState };
  /** `https://` on a domain name only, checked before sending; an empty link comes off. */
  'developer.updateProfile': { params: UpdateDeveloperProfile; result: DeveloperProfile };
  /** The daemon reads the picture at `file` and sends it; `avatar_invalid` with `reason`. */
  'developer.setAvatar': { params: SetDeveloperAvatar; result: DeveloperProfile };
  'developer.removeAvatar': { params: null; result: DeveloperProfile };
  'instance.list': { params: null; result: InstanceView[] };
  'instance.get': { params: InstanceTarget; result: InstanceView };
  'instance.create': { params: NewInstance; result: InstanceView };
  'instance.update': { params: UpdateInstance; result: InstanceView };
  'instance.delete': { params: DeleteInstance; result: null };
  /** Keeps a square of the picture as the account's avatar, re-encoded as a 512-pixel PNG. */
  'instance.setAvatar': { params: SetInstanceAvatar; result: InstanceView };
  /** Goes back to the account's initial on its color. */
  'instance.clearAvatar': { params: InstanceTarget; result: InstanceView };
  /** The account's picture as a PNG `data:` URL; null when it has none. */
  'instance.avatar': { params: InstanceTarget; result: InstanceAvatar | null };
  'instance.start': { params: StartInstance; result: InstanceStatus };
  'instance.stop': { params: StopInstance; result: InstanceStatus };
  'instance.restart': { params: StartInstance; result: InstanceStatus };
  'instance.stopAll': { params: StopAll; result: null };
  'instance.sessions': { params: InstanceTarget; result: SessionInfo[] };
  /** What the account's Linux costs this computer now; polled while its page is on screen. */
  'instance.usage': { params: UsageQuery; result: InstanceUsage };
  'instance.quota': { params: InstanceTarget; result: InstanceQuota };
  /**
   * Moves a stopped account's sandbox to another place and answers once that is checked and the
   * move waits its turn; its state is `moving` until `instance.moveDisk.ended`.
   */
  'instance.moveDisk': { params: MoveDisk; result: null };
  /** Calls the move off while nothing has changed yet; it then ends with `cancelled`. */
  'instance.moveDisk.cancel': { params: InstanceTarget; result: null };
  /** Goes back to where the sandbox was, while `status.oldDisk.canGoBack`. */
  'instance.moveDisk.back': { params: InstanceTarget; result: null };
  /** Deletes what the last move left behind (`status.oldDisk`) now. */
  'instance.moveDisk.removeOld': { params: InstanceTarget; result: null };
  /**
   * Leaves what another computer uses by now (`status.oldDisk.isUsedElsewhere`) where it is for
   * good and shows it no more, once the account can't go back to it.
   */
  'instance.moveDisk.keepOld': { params: InstanceTarget; result: null };
  /** `~/.claude/CLAUDE.md` in the account's Linux; `instance_not_running` unless it runs. */
  'instructions.get': { params: InstanceTarget; result: ClaudeInstructions };
  /** Saves it while it still holds `revision`; `instructions_changed` otherwise. */
  'instructions.set': { params: SetClaudeInstructions; result: ClaudeInstructions };
  /** Every account, with whether this computer's `ssh` may reach its Linux. */
  'ssh.list': { params: null; result: SshAccess[] };
  /** Adds the account to the user's SSH settings; refused whole when it cannot be done. */
  'ssh.enable': { params: InstanceTarget; result: SshAccess };
  /** Takes the account out of the user's SSH settings and ends its connections. */
  'ssh.disable': { params: InstanceTarget; result: SshAccess };
  /** Signs in with this computer's `ssh`; never starts the account. */
  'ssh.test': { params: InstanceTarget; result: SshAccessTest };
  /** Every registered SSH server, by name. */
  'sshServer.list': { params: null; result: SshServer[] };
  /** Refused with `name_taken`, `invalid_host`, `ssh_key_*`; `generate` with a password signs in. */
  'sshServer.add': { params: NewSshServer; result: SshServer };
  /** Replaces everything but the accounts; connections made with the old settings close. */
  'sshServer.update': { params: UpdateSshServer; result: SshServer };
  /** Forgets the server and its secret; `ssh_server_in_use` while another jumps through it. */
  'sshServer.remove': { params: SshServerTarget; result: null };
  /** Which accounts' Claude may use the server; replaces the whole list. */
  'sshServer.setAccess': { params: SetSshServerAccess; result: SshServer };
  /** Signs in without saving; failures come back in the result, not as an error. */
  'sshServer.test': { params: TestSshServer; result: SshTestResult };
  /** Adds the server's key to its `authorized_keys`, signing in once with a password. */
  'sshServer.installKey': { params: InstallSshKey; result: SshServer };
  /** The hosts of `~/.ssh/config` that can be imported. */
  'sshServer.scanConfig': { params: null; result: SshConfigHost[] };
  /** Registers each host on its own; one failure does not stop the rest. */
  'sshServer.import': { params: ImportSshServers; result: SshImportResult[] };
  /** What each server is doing now: connections, jobs, transfers, forwarded ports. */
  'sshServer.activity': { params: null; result: SshServerActivity[] };
  /** Closes a port an account's Claude forwarded. */
  'sshServer.closeForward': { params: SshForwardTarget; result: null };
  /** The real machines an account's hardware profile can be built from, for this host. */
  /** Where a conversation is open now; places that can't answer in time are left out. */
  'conversations.inUse': { params: ConversationTarget; result: OpenConversation[] };
  /** Which account started each conversation; one this computer started is not listed. */
  'conversations.origins': { params: ConversationOriginsQuery; result: ConversationOrigin[] };
  /** Every account's conversation sync; one that can't be asked in time still has an answer. */
  'conversations.status': { params: null; result: ConversationSyncStatus[] };
  /** The titles the person gave the account's conversations and which are pinned. */
  'conversations.labels': { params: InstanceTarget; result: ConversationLabels };
  /** A title of the person's own, or none for the automatic one; Claude's files stay as they are. */
  'conversations.rename': { params: RenameConversation; result: ConversationLabels };
  /** Pins a conversation to the top of the list, after those pinned before it. */
  'conversations.pin': { params: PinConversation; result: ConversationLabels };
  /**
   * Deletes a conversation for good, with its title and pin; `conversation_in_use` while it is
   * open, unless only this account's Linux holds it and `stop` agrees to end it there.
   */
  'conversations.delete': { params: DeleteConversation; result: ConversationDeleted };
  /**
   * Ends the conversation wherever this account's Linux runs it, Claude Desktop aside, and has
   * the account's Claude Desktop open it. Refused before anything ends: `conversation_in_use`
   * while it is open elsewhere, or at work here without `stop`; `not_found` with `app` unless
   * Claude Desktop is open; `invalid_request` with `reason` for the crew's and a plugin's.
   */
  'conversations.continueInDesktop': { params: ContinueInDesktop; result: ContinuedInDesktop };
  /**
   * Every conversation of the account, grouped by project folder in the person's order, with
   * sub-session links; also while its Linux is stopped (`source` says how fresh it is).
   */
  'conversations.index': { params: InstanceTarget; result: ConversationIndex };
  /** Puts the account's project folders in the person's order; an empty list undoes it. */
  'conversations.arrangeProjects': { params: ArrangeProjects; result: null };
  /** Records which conversation a sub-session was started from, or forgets it. */
  'conversations.link': { params: LinkConversation; result: null };
  'hardware.presets': { params: null; result: PresetSummary[] };
  /** The launch options an account can turn on for its `claude` sessions; fixed per daemon. */
  'claude.launchOptions': { params: null; result: ClaudeLaunchOption[] };
  /**
   * The models and efforts the account's Claude Code offers, as last read; an old list is read
   * again behind the answer, and `claude.modelsChanged` brings the new one whole.
   */
  'claude.models': { params: ClaudeModelsQuery; result: ClaudeModels };
  'browser.open': { params: OpenBrowser; result: BrowserStatus };
  'browser.openFile': { params: OpenBrowserFile; result: BrowserStatus };
  'browser.close': { params: InstanceTarget; result: BrowserStatus };
  'browser.status': { params: InstanceTarget; result: BrowserStatus };
  /** Reads the account browser's profile on disk; never opens the browser. */
  'browser.claudeExtension': { params: InstanceTarget; result: ClaudeExtensionStatus };
  'browser.localServices.list': {
    params: BrowserLocalServicesQuery;
    result: BrowserLocalService[];
  };
  'browser.localServices.set': { params: SetBrowserLocalService; result: BrowserLocalService };
  'browser.localServices.remove': { params: RemoveBrowserLocalService; result: null };
  'proxy.list': { params: null; result: ProxyServer[] };
  'proxy.create': { params: NewProxy; result: ProxyServer };
  'proxy.update': { params: UpdateProxy; result: ProxyServer };
  'proxy.delete': { params: ProxyTarget; result: null };
  /** Asks for the exit address through a saved proxy. */
  'proxy.test': { params: ProxyTarget; result: ProxyCheck };
  /**
   * The app's own look, every few minutes and for an account that is about to be made: as
   * `proxy.test`, but Claude's site is asked only when it is time to.
   */
  'proxy.recheck': { params: RecheckProxy; result: ProxyCheck };
  /** Asks for the exit address through proxy settings that are not saved yet. */
  'proxy.testDraft': { params: DraftProxy; result: ProxyCheck };
  /** Reads a share link or Xray outbound JSON without saving it. */
  'proxy.parseLink': { params: ProxyLink; result: ProxyLinkPreview };
  'folder.list': { params: null; result: FolderView[] };
  /** Accounts that gain access may change the folder; the others keep what they had. */
  'folder.add': { params: AddFolder; result: FolderView };
  /** Accounts kept keep their mode; accounts added may change the folder. */
  'folder.setAccess': { params: SetFolderAccess; result: FolderView };
  /** Fails with `folder_not_shared` unless the account sees the folder. */
  'folder.setReadOnly': { params: SetFolderReadOnly; result: FolderView };
  'folder.remove': { params: FolderTarget; result: null };
  'folder.refresh': { params: FolderTarget; result: FolderView };
  'folder.check': { params: CheckFolder; result: FolderCheck };
  /**
   * The account's own folder on this computer ("This computer"): made under the home folder
   * and shared with that account alone the first time, the same folder every time after.
   * Refused with `workspace_overlaps_shared` when it would lie inside or around shared folders.
   */
  'folder.workspace': { params: InstanceTarget; result: FolderView };
  /** Every place accounts' sandboxes are or may go, with its free space and its accounts. */
  'diskLocation.list': { params: null; result: DiskLocations };
  /** Whether sandboxes could go in a folder; `disk_location_unusable` says why not. */
  'diskLocation.check': { params: CheckDiskFolder; result: DiskFolderCheck };
  /** Looks at every place now; accounts whose place is back can start again. */
  'diskLocation.recheck': { params: null; result: DiskLocations };
  /** Has new accounts' sandboxes go elsewhere; existing accounts stay where they are. */
  'diskLocation.setDefault': { params: SetDefaultDiskLocation; result: DiskLocations };
  /** Finds a place whose disk has another drive letter or name now. */
  'diskLocation.relocate': { params: RelocateDisks; result: DiskLocations };
  'prefs.get': { params: null; result: Preferences };
  'prefs.update': { params: PreferencesPatch; result: Preferences };
  'crossAccount.setConsent': { params: SetCrossAccountConsent; result: Preferences };
  /** Starts sending a picture for the wallpaper; `avatar_invalid` when over 50 MiB. */
  'wallpaper.beginUpload': { params: BeginWallpaperUpload; result: WallpaperUpload };
  /** The next at most 4 MiB of an upload, in order. */
  'wallpaper.uploadChunk': { params: WallpaperChunk; result: null };
  /**
   * Keeps a whole upload as the app's wallpaper, re-encoded as a JPEG without metadata; the new
   * preferences carry its version. `avatar_invalid` for what it can't read, changing nothing.
   */
  'wallpaper.set': { params: SetWallpaper; result: Preferences };
  'wallpaper.clear': { params: null; result: Preferences };
  /** The wallpaper as a JPEG `data:` URL, scaled down to `maxEdge`; null when there is none. */
  'wallpaper.get': { params: WallpaperQuery; result: Wallpaper | null };
  'shortcuts.status': { params: null; result: ShortcutStatus };
  'shortcuts.install': { params: InstallShortcuts; result: ShortcutStatus };
  'shortcuts.uninstall': { params: null; result: ShortcutStatus };
  /** Fails with `backup_file_exists` unless `overwrite` is set. */
  'backup.create': { params: CreateBackup; result: BackupCreated };
  'backup.inspect': { params: OpenBackup; result: BackupSummary };
  /** Refused with `busy` while any account is up, starting, deleting, or has sessions. */
  'backup.restore': { params: OpenBackup; result: RestoreReport };
  'components.list': { params: null; result: ComponentInfo[] };
  /** Starts installing and answers at once; `component.changed` events follow. */
  'components.install': { params: InstallComponent; result: ComponentInfo };
  'components.cancel': { params: ComponentTarget; result: ComponentInfo };
  'components.remove': { params: ComponentTarget; result: ComponentInfo };
  'login.dismiss': { params: LoginTarget; result: null };
  /** Signs Claude Code in to an engine's account in the account's browser (docs/engines.md). */
  'engine.authorize': { params: AuthorizeEngine; result: EngineAuthorization };
  /** The code the page shows. */
  'engine.submitCode': { params: SubmitEngineCode; result: EngineAuthorization };
  /** Opens its page in the account's browser again. */
  'engine.openPage': { params: EngineAuthorizationTarget; result: BrowserStatus };
  'engine.cancel': { params: EngineAuthorizationTarget; result: null };
  /** Reads the account's sign-ins now; `instance_not_running` unless it runs. */
  'engine.refresh': { params: InstanceTarget; result: ClaudeEngines };
  /** As `claude auth logout` does; Claude Desktop is not touched. */
  'engine.signOut': { params: SignOutEngine; result: ClaudeEngines };
  /** 「以後再說」 to `engine.offer`: that account is not asked about by itself again. */
  'engine.declineOffer': { params: DeclineEngineOffer; result: null };
  /** Gives the account Claude or Codex as well; one it already has changes nothing. */
  'instance.addProvider': { params: AddProvider; result: InstanceView };
  /**
   * Refused with `reason`: `only_provider`, `conversations_running`, `crew_member` while its 協作
   * card has unfinished tasks, or `crew_lead` while it is at the goal called `goalTitle`.
   */
  'instance.removeProvider': { params: RemoveProvider; result: InstanceView };
  /** Starts Linux; `InstanceStatus.codex.signingIn` tells how it goes. */
  'codex.signIn': { params: SignInToCodex; result: CodexStatus };
  /** Opens the page of the sign-in under way in the account's browser again. */
  'codex.openSignInPage': { params: InstanceTarget; result: BrowserStatus };
  'codex.cancelSignIn': { params: InstanceTarget; result: null };
  /** As `codex logout` does; Claude's sign-ins are not touched. */
  'codex.signOut': { params: InstanceTarget; result: CodexStatus };
  /** Reads the sign-in, the models and the quota now; `instance_not_running` unless it runs. */
  'codex.refresh': { params: InstanceTarget; result: CodexStatus };
  /** As last read; never starts Linux. */
  'codex.models': { params: InstanceTarget; result: CodexModels };
  /** `~/.codex/AGENTS.md` in the account's Linux; as `instructions.get` in all else. */
  'codex.instructions': { params: InstanceTarget; result: ClaudeInstructions };
  /** Saves it, as `instructions.set` does Claude Code's. */
  'codex.saveInstructions': { params: SetClaudeInstructions; result: ClaudeInstructions };
  /** What the git guard took out of shared repositories, newest first. */
  'guard.list': { params: null; result: GuardItem[] };
  /** Puts a reverted change back; `guard_file_changed` when the file changed since. */
  'guard.restore': { params: GuardTarget; result: GuardItem };
  /** This computer's MCP servers offered to the accounts' Claude Code, read afresh. */
  'port.list': { params: null; result: PortForward[] };
  'port.interfaces': { params: null; result: PortInterface[] };
  'port.add': { params: NewPortForward; result: PortForward };
  'port.update': { params: UpdatePortForward; result: PortForward };
  'port.remove': { params: PortForwardTarget; result: null };
  'mcp.list': { params: null; result: McpServers };
  /** Turns a server on or off for one account; sessions started afterwards follow. */
  'mcp.setEnabled': { params: SetMcpEnabled; result: McpServer };
  /** Refused with `invalid_request` for a name in use. */
  'mcp.add': { params: NewMcpServer; result: McpServer };
  /** Only servers added in Claude Manager; the ones from Claude Code can only be turned off. */
  'mcp.remove': { params: McpServerTarget; result: null };
  /** Permissions the built-in `host` server needs here, and the accounts using it now. */
  'host.status': { params: null; result: HostControlStatus };
  /** Ends every account's control of this computer at once. */
  'host.stop': { params: null; result: null };
  /** This computer's memory and processors and the agents' runs on it; asked every 2 s while shown. */
  'host.usage': { params: null; result: HostUsage };
  /** Agents on this computer that main accounts may hand tasks to. */
  'team.agents': { params: null; result: HostAgent[] };
  /** Agent programs found on the login shell's PATH, with their versions. */
  'team.detectAgents': { params: null; result: DetectedHostAgent[] };
  /** The agent CLIs the daemon knows how to run unattended (kind `cli`). */
  'team.agentCatalog': { params: null; result: AgentCli[] };
  'team.addAgent': { params: NewHostAgent; result: HostAgent };
  'team.updateAgent': { params: UpdateHostAgent; result: HostAgent };
  /** Refused while one of its tasks runs. */
  'team.removeAgent': { params: HostAgentTarget; result: null };
  /** Runs the program's `--version` and says whether it can run now. */
  'team.checkAgent': { params: HostAgentTarget; result: HostAgent };
  /** The models and efforts the agent program itself offers; cached a few minutes. */
  'team.agentOptions': { params: AgentOptionsQuery; result: AgentOptions };
  /** Every project, in the order they were made (`docs/crew.md`). */
  'crew.projects': { params: null; result: CrewProject[] };
  'crew.createProject': { params: NewCrewProject; result: CrewProject };
  'crew.updateProject': { params: UpdateCrewProject; result: CrewProject };
  /** Refused while a task of it works; worktrees, branches and conversations stay. */
  'crew.deleteProject': { params: CrewProjectTarget; result: null };
  'crew.addMember': { params: AddCrewMember; result: CrewProject };
  'crew.updateMember': { params: UpdateCrewMember; result: CrewProject };
  /** Its tasks stay, for 駕駛員 to move; refused while it works on one. */
  'crew.removeMember': { params: CrewMemberTarget; result: CrewProject };
  'crew.moveMember': { params: MoveCrewMember; result: CrewProject };
  'crew.holdMember': { params: HoldCrewMember; result: CrewProject };
  'crew.setMemberImage': { params: SetCrewMemberImage; result: CrewProject };
  'crew.memberImage': { params: CrewMemberTarget; result: TeamRoleImage | null };
  'crew.handbook': { params: CrewProjectTarget; result: CrewHandbook };
  'crew.setHandbook': { params: SetCrewHandbook; result: CrewHandbook };
  'crew.giveFolder': { params: GiveCrewFolder; result: FolderView };
  /** Every account and agent as it is now; `crew.workers` keeps it current. */
  'crew.workers': { params: null; result: CrewWorker[] };
  /** Tries a worker at a usage limit again now. */
  'crew.endRest': { params: EndTeamRest; result: CrewWorker[] };
  /** Newest first, archived ones too; `crew.goal` keeps them current. */
  'crew.goals': { params: CrewProjectTarget; result: CrewGoal[] };
  'crew.startGoal': { params: StartCrewGoal; result: CrewGoal };
  /** Makes sure a lead runs it and answers where to watch it; `anew` has the lead go on in
   *  a new conversation. */
  'crew.openGoal': { params: OpenCrewGoal; result: CrewGoal };
  /** A message for its lead, whether its conversation runs or not; answers at once. */
  'crew.sendGoal': { params: SendCrewGoal; result: CrewGoal };
  /** `base` changes only until its branch is made from it (`already_made`). */
  'crew.updateGoal': { params: UpdateCrewGoal; result: CrewGoal };
  /** The local branches a goal may start from, read from git's files; none of `cm/`. */
  'crew.branches': { params: CrewBranchesQuery; result: CrewBranches };
  /** Interrupts 駕駛員's turn and stops every task of the goal that works or waits. */
  'crew.stopGoal': { params: CrewGoalTarget; result: CrewGoal };
  /** The person lands it; never pushes, never touches uncommitted work. */
  'crew.landGoal': { params: CrewGoalTarget; result: CrewGoal };
  /** Sets aside what blocks its landing, until something else is in the way or the goal's
   *  branch has another commit. */
  'crew.dismissLanding': { params: CrewGoalTarget; result: CrewGoal };
  /** `crew.task` keeps them current. */
  'crew.tasks': { params: CrewTasksQuery; result: CrewTaskPage };
  'crew.taskDetail': { params: CrewTaskTarget; result: CrewTaskDetail };
  /** What tasks of before the rewrite left of worktrees. */
  'crew.oldWorktrees': { params: CrewProjectTarget; result: CrewOldWorktrees };
  /** The person agrees to have them cleaned up, and has those that stayed tried again. */
  'crew.cleanOldWorktrees': { params: CrewProjectTarget; result: CrewOldWorktrees };
  /** An agent's task; `crew.taskEvents` follows it. */
  'crew.transcript': { params: TeamTranscriptQuery; result: TeamTranscript };
  'crew.addImage': { params: AddTeamImage; result: TeamImageAdded };
  /** A message to a task in any state, and what happened to it. */
  'crew.send': { params: SendCrewTask; result: CrewSent };
  'crew.answer': { params: AnswerCrewTask; result: CrewTask };
  /** Its conversation, worktree and branch stay. */
  'crew.stopTask': { params: CrewTaskTarget; result: CrewTask };
  'crew.moveTask': { params: MoveCrewTask; result: CrewTask };
  'crew.mergeTasks': { params: MergeCrewTasks; result: CrewMerge[] };
  'crew.closeTask': { params: CloseCrewTask; result: CrewTask };
  /** Everything of a project that waits for the person; `crew.inbox` keeps it current. */
  'crew.inbox': { params: CrewProjectTarget; result: CrewInbox };
  /** One day of a project on one page. */
  'crew.digest': { params: CrewDigestQuery; result: CrewDigest };
  /** How a goal's work flows into the work branch, at a glance. */
  'crew.flow': { params: CrewGoalTarget; result: CrewFlow };
  /** A page of a goal's board (docs/crew-board.md); `crew.board` keeps it current. */
  'crew.board': { params: CrewBoardQuery; result: CrewBoard };
  'crew.thread': { params: CrewThreadTarget; result: CrewThread };
  /** The person posts on a goal's board. */
  'crew.boardPost': { params: PostCrewBoard; result: CrewThread };
  /** The person decides, closes, reopens or passes up a thread. */
  'crew.boardSettle': { params: SettleCrewThread; result: CrewThread };
  /** The task asked in a thread is done or stopped: it goes on to answer. */
  'crew.boardWake': { params: CrewThreadTarget; result: CrewThread };
  /** One action on several tasks; each answers for itself. */
  'crew.batch': { params: CrewBatch; result: CrewBatchOutcome[] };
  /** A new task from this one's branch and spec, trying another way. */
  'crew.forkTask': { params: ForkCrewTask; result: CrewTask };
  /** The files a task changed, and one file's hunks. */
  'crew.taskDiff': { params: CrewTaskDiffQuery; result: CrewTaskDiff };
  /** Withdraws a hand-in, marks it merged or rejected, or stops others waiting for it. */
  'crew.handIn': { params: ChangeCrewHandIn; result: CrewTask };
  /** Every crew worktree of a project, with its size. */
  'crew.worktrees': { params: CrewProjectTarget; result: CrewWorktrees };
  'crew.removeWorktree': { params: RemoveCrewWorktree; result: CrewWorktrees };
  /** Removes closed tasks' worktrees whose work is committed and merged; the rest say why. */
  'crew.clearClosedWorktrees': { params: CrewProjectTarget; result: CrewClearedWorktrees };
  /** Pending watches and waits, and the latest ended; `crew.watch` keeps them current. */
  'crew.watches': { params: CrewProjectTarget; result: CrewWatch[] };
  'crew.cancelWatch': { params: CrewWatchTarget; result: CrewWatch };
  /** Background jobs of its leads and members; `crew.job` keeps them current. */
  'crew.jobs': { params: CrewProjectTarget; result: CrewJob[] };
  'crew.stopJob': { params: CrewJobTarget; result: CrewJob };
  /** This computer's build slots and what the project's status command says of others. */
  'crew.machines': { params: CrewProjectTarget; result: CrewMachines };
  /** The numbers the project's dashboard command printed last, with their daily trend. */
  'crew.dashboard': { params: CrewDashboardQuery; result: CrewDashboard };
  /** What a new lead conversation of the goal starts from, with its leads' notes. */
  'crew.handover': { params: CrewGoalTarget; result: CrewHandover };
  'crew.answerAsk': { params: AnswerCrewAsk; result: CrewGoal };
  'crew.dismissAsk': { params: CrewAskTarget; result: CrewGoal };
  /** The project's answered and dismissed asks, newest first. */
  'crew.decisions': { params: CrewDecisionsQuery; result: CrewDecisionPage };
  /** The person decides on a member's request to run a command. */
  'crew.approve': { params: ApproveCrewCommand; result: CrewTask };
  /** Several commands decided the same way at once; each answers for itself, by its task. */
  'crew.approveMany': { params: ApproveCrewCommands; result: CrewBatchOutcome[] };
  /**
   * The script an open question's command runs, as it was read when asked, and how it differs
   * from the version approved last in its goal; `not_found` once answered or without a script.
   */
  'crew.commandScript': { params: CrewCommandScriptQuery; result: CrewCommandScript };
  /** Confirms or declines a rule 駕駛員 proposed for its goal, or revokes one in force. */
  'crew.decideRule': { params: DecideCrewRule; result: CrewGoal };
  /** The commands a goal's rules let through without asking, newest first. */
  'crew.ruleHits': { params: CrewRuleHitsQuery; result: CrewRuleHit[] };
  /** A review's comments go to the author of the task under review, which is returned. */
  'crew.sendBack': { params: SendBackCrewReview; result: CrewTask };
  /** Pending ones and those decided in the last 7 days, newest first. */
  'crew.lineups': { params: CrewLineupQuery; result: CrewLineup[] };
  'crew.applyLineup': { params: ApplyCrewLineup; result: CrewLineup };
  'crew.dismissLineup': { params: CrewLineupTarget; result: CrewLineup };
  /** Nothing starts or merges, and working tasks stop after their tool, until `crew.resumeAll`. */
  'crew.pauseAll': { params: null; result: TeamsPauseState };
  'crew.resumeAll': { params: null; result: TeamsPauseState };
  'crew.pauseState': { params: null; result: TeamsPauseState };
  /** The chat tabs whose programs the background service holds; asked first on (re)connect. */
  'chatHost.list': { params: ChatHostQuery; result: ChatHost[] };
  /** Opens a host for a new chat tab; its sessions start with `startHeldTerminal`. */
  'chatHost.create': { params: NewChatHost; result: ChatHost };
  /** Replaces the tab's `record` while the host is still at `revision`. */
  'chatHost.update': { params: UpdateChatHost; result: ChatHost };
  /** Closes the tab: ends both programs, deletes the host, its `record` and its images. */
  'chatHost.end': { params: ChatHostTarget; result: null };
  /** Keeps a draft's or a waiting message's image with the host. */
  'chatHost.putImage': { params: PutChatHostImage; result: ChatHostImageAdded };
  'chatHost.image': { params: ChatHostImageTarget; result: ChatHostImage };
  'chatHost.dropImage': { params: ChatHostImageTarget; result: null };
  /** Phone remote control: the switch, the connection, the phones; `remote.changed` follows. */
  'remote.status': { params: null; result: RemoteStatus };
  /** Turns phone remote control on or off; pairings stay either way. */
  'remote.setEnabled': { params: SetRemoteEnabled; result: RemoteStatus };
  /** Connects again at once after `replaced`, `retrying` or `keychainFailed`. */
  'remote.reconnect': { params: null; result: null };
  /** A fresh QR code; `qr` is a secret, kept only by the sheet showing it and never logged. */
  'remote.pairBegin': { params: null; result: PairingQr };
  /** Closes the pairing under way, refusing a phone that asked. */
  'remote.pairCancel': { params: null; result: null };
  /** Allows or refuses the phone in `requested`; `paired` or `refused` comes back. */
  'remote.pairAnswer': { params: AnswerPairing; result: PairingView };
  /** Renames a phone here or changes its switches; absent fields stay. */
  'remote.phoneSet': { params: UpdatePairedPhone; result: PairedPhone };
  /** Forgets a phone; `signOut` (手機遺失) also signs it out at the server. */
  'remote.phoneRemove': { params: RemovePairedPhone; result: PairedPhoneRemoved };
  /** What a phone did here lately, newest first, at most 50. */
  'remote.activity': { params: RemoteActivityQuery; result: RemoteActivity[] };
  /** Drops a notice about a phone; the phone stays as it is. */
  'remote.noticeDismiss': { params: PhoneNoticeTarget; result: null };
  /** Has the server sign out the phone a notice names, removing it here first if paired. */
  'remote.phoneSignOut': { params: PhoneNoticeTarget; result: PairedPhoneRemoved };
  /** Sends one phone away from a chat host's terminal; it may open it again. */
  'remote.phoneTerminalEnd': { params: PhoneTerminalTarget; result: null };
  /** Everything the notice window is to show now; `deskNotice.changed` carries the next, whole. */
  'deskNotice.list': { params: null; result: DeskNotices };
  /** Takes cards off the notice window; what needs the person still does. */
  'deskNotice.dismiss': { params: DismissDeskNotices; result: null };
  /** No notices for an hour or until the morning, or notices again; `prefs.changed` follows. */
  'deskNotice.setQuiet': { params: SetDeskQuiet; result: Preferences };
  /** What this window shows while it is in front: nothing of it gets a notice. */
  'deskNotice.setSight': { params: SetDeskSight; result: null };
  /**
   * Starts recognizing a recording; the daemon connects to the speech service at once.
   * `busy` while another recording is under way. `voice.partial` events follow.
   */
  'voice.start': { params: StartVoice; result: null };
  /** One chunk of PCM16 16 kHz mono audio in `seq` order; the session's failure once it failed. */
  'voice.audio': { params: VoiceAudio; result: null };
  /** Ends the recording, waits for the final transcript, polishes; `voice.polishing` follows. */
  'voice.finish': { params: FinishVoice; result: VoiceResult };
  /** Drops a recording whatever it is doing; nothing happens for an unknown one. */
  'voice.cancel': { params: VoiceTarget; result: null };
  /** Polishes text as if it had been spoken (the settings' 「試試看」). */
  'voice.polish': { params: PolishVoice; result: VoiceResult };
  /** Checks a service with its stored key; `message` says why it failed, in the app's language. */
  'voice.test': { params: TestVoice; result: VoiceTest };
  /** Whether the keys are stored; never the keys. */
  'voice.status': { params: null; result: VoiceStatus };
  /** Stores a key, or deletes it with `key: null`; keys can't be read back. */
  'voice.setKey': { params: SetVoiceKey; result: VoiceStatus };
  /**
   * The chat models the service lists, with the stored key and the form's protocol and
   * address; `voice_models_unsupported` when it lists none (offer typing the name instead).
   */
  'voice.models': { params: ListVoiceModels; result: VoiceModels };
  /**
   * The chat contract's versions and capabilities, and whether tabs that start now run on the
   * daemon's engine (`engine.isOn`). Until the daemon's chat service is in, every `chat.*` is
   * refused as `invalid_request` with `reason: unsupported`: start the tab as in stage 1.
   */
  'chat.hello': { params: ChatHello; result: ChatHelloReply };
  /** Every open conversation, and a page of recent ones. */
  'chat.list': { params: ChatListQuery; result: ChatListPage };
  /** Items before a snapshot's or a page's `earlier`. */
  'chat.items': { params: ChatItemsQuery; result: ChatItemsPage };
  /** An item's whole text, a page at a time. */
  'chat.itemText': { params: ItemTextQuery; result: ItemTextPage };
  /** An item's picture, a chunk at a time. */
  'chat.image': { params: ChatImageQuery; result: ChatImageChunk };
  /** Holds a picture for a later `send` or `chat.start`; its id is good once, for 10 minutes. */
  'chat.addImage': { params: AddChatImage; result: ChatImageAdded };
  /**
   * A file for a message, whole or in parts (`total`), written into the account's Linux once
   * whole; the message names it as `@path`.
   */
  'chat.addFile': { params: AddChatFile; result: ChatFileAdded };
  /** A new conversation, or a saved one taken up; with `host`, in that chat tab. */
  'chat.start': { params: StartChat; result: ChatStarted };
  /** One action of the person's; the same `key` again within the hour does nothing twice. */
  'chat.command': { params: ChatCommand; result: ChatCommandResult };
  /** The person saw how the conversation stands. */
  'chat.seen': { params: MarkChatSeen; result: null };
  'chat.end': { params: EndChat; result: null };
  /** What only the desktop shows; `chat.watch` also pushes it as it changes. */
  'chat.desktop': { params: ChatDesktopQuery; result: ChatDesktop };
  'chat.desktopCommand': { params: ChatDesktopCommand; result: null };
  /** One question for the conversation's bridge, answered in the bridge's own lines. */
  'chat.ask': { params: AskChat; result: ChatAskAnswer };
  /** What became of a message whose answer never came, by the `key` it went under. */
  'chat.sendState': { params: ChatSendQuery; result: ChatSendState };
  /** How many open sub-sessions go on with another model or effort than the conversation. */
  'chat.subSessionModels': { params: ChatDesktopQuery; result: SubSessionModels };
  /** Takes them to its own; answered once each is over or waits, which may take over a minute. */
  'chat.switchSubSessions': { params: ChatDesktopQuery; result: SubSessionSwitches };
  /** The tasks each live conversation of an account runs now; `chat.tasks` tells the changes. */
  'chat.runningTasks': { params: RunningTasksQuery; result: ChatRunningTasks[] };
  /** Claude Code's own prompt history for one folder, newest first, a page at a time. */
  'chat.promptHistory': { params: PromptHistoryQuery; result: PromptHistoryPage };
}

/**
 * The methods the daemon answers. The desktop shell forwards exactly these; a test in
 * `src-tauri/src/link/forward.rs` checks this list against cm-proto.
 */
export const PROTOCOL_METHODS = [
  'system.status',
  'auth.status',
  'auth.signInOptions',
  'auth.sendCode',
  'auth.register',
  'auth.login',
  'auth.logout',
  'auth.startWebSignIn',
  'auth.cancelWebSignIn',
  'auth.passkeys',
  'auth.removePasskey',
  'auth.addPasskey',
  'auth.identities',
  'profile.update',
  'profile.setAvatar',
  'profile.removeAvatar',
  'update.status',
  'update.check',
  'update.download',
  'update.file',
  'update.withoutPatch',
  'system.snapshot',
  'system.shutdown',
  'system.doctor',
  'system.diskUsage',
  'system.reset',
  'feedback.prepare',
  'feedback.addImage',
  'feedback.removeImage',
  'feedback.submit',
  'feedback.discard',
  'feedback.claudeList',
  'feedback.claudeGet',
  'sharePage.list',
  'sharePage.setEnabled',
  'sharePage.setExpiry',
  'sharePage.delete',
  'store.status',
  'store.catalog',
  'store.plugin',
  'store.image',
  'store.releaseNotes',
  'store.rating',
  'store.setRating',
  'store.removeRating',
  'store.ratings',
  'store.comments',
  'store.addComment',
  'store.removeComment',
  'store.likeComment',
  'store.report',
  'plugin.list',
  'plugin.preview',
  'plugin.install',
  'plugin.cancel',
  'plugin.uninstall',
  'plugin.restore',
  'plugin.setEnabled',
  'plugin.checkUpdates',
  'plugin.update',
  'plugin.setAutoUpdate',
  'plugin.setAccounts',
  'plugin.setFolders',
  'plugin.logs',
  'plugin.icon',
  'plugin.windows',
  'plugin.windowClosed',
  'plugin.uiFile',
  'plugin.uiCall',
  'plugin.grants',
  'plugin.grantAnswer',
  'plugin.grantEnd',
  'plugin.grantLog',
  'plugin.devStatus',
  'plugin.devSetEnabled',
  'plugin.devBuild',
  'plugin.devCancel',
  'plugin.devInstall',
  'plugin.devReload',
  'plugin.devSetAutoReload',
  'plugin.devRemove',
  'plugin.devLogs',
  'plugin.devUsage',
  'plugin.devTool',
  'developer.application',
  'developer.apply',
  'developer.keys',
  'developer.createKey',
  'developer.revokeKey',
  'developer.profile',
  'developer.updateProfile',
  'developer.setAvatar',
  'developer.removeAvatar',
  'instance.list',
  'instance.get',
  'instance.create',
  'instance.update',
  'instance.delete',
  'instance.setAvatar',
  'instance.clearAvatar',
  'instance.avatar',
  'instance.start',
  'instance.stop',
  'instance.restart',
  'instance.stopAll',
  'instance.sessions',
  'instance.usage',
  'instance.quota',
  'instance.moveDisk',
  'instance.moveDisk.cancel',
  'instance.moveDisk.back',
  'instance.moveDisk.removeOld',
  'instance.moveDisk.keepOld',
  'instructions.get',
  'instructions.set',
  'ssh.list',
  'ssh.enable',
  'ssh.disable',
  'ssh.test',
  'sshServer.list',
  'sshServer.add',
  'sshServer.update',
  'sshServer.remove',
  'sshServer.setAccess',
  'sshServer.test',
  'sshServer.installKey',
  'sshServer.scanConfig',
  'sshServer.import',
  'sshServer.activity',
  'sshServer.closeForward',
  'conversations.inUse',
  'conversations.origins',
  'conversations.status',
  'conversations.labels',
  'conversations.rename',
  'conversations.pin',
  'conversations.delete',
  'conversations.continueInDesktop',
  'conversations.index',
  'conversations.arrangeProjects',
  'conversations.link',
  'hardware.presets',
  'claude.launchOptions',
  'claude.models',
  'browser.open',
  'browser.openFile',
  'browser.close',
  'browser.status',
  'browser.claudeExtension',
  'browser.localServices.list',
  'browser.localServices.set',
  'browser.localServices.remove',
  'proxy.list',
  'proxy.create',
  'proxy.update',
  'proxy.delete',
  'proxy.test',
  'proxy.recheck',
  'proxy.testDraft',
  'proxy.parseLink',
  'folder.list',
  'folder.add',
  'folder.setAccess',
  'folder.setReadOnly',
  'folder.remove',
  'folder.refresh',
  'folder.check',
  'folder.workspace',
  'diskLocation.list',
  'diskLocation.check',
  'diskLocation.recheck',
  'diskLocation.setDefault',
  'diskLocation.relocate',
  'prefs.get',
  'prefs.update',
  'crossAccount.setConsent',
  'wallpaper.beginUpload',
  'wallpaper.uploadChunk',
  'wallpaper.set',
  'wallpaper.clear',
  'wallpaper.get',
  'shortcuts.status',
  'shortcuts.install',
  'shortcuts.uninstall',
  'backup.create',
  'backup.inspect',
  'backup.restore',
  'account.archive.create',
  'account.archive.inspect',
  'account.archive.import',
  'account.archive.cancel',
  'components.list',
  'components.install',
  'components.cancel',
  'components.remove',
  'login.dismiss',
  'engine.authorize',
  'engine.submitCode',
  'engine.openPage',
  'engine.cancel',
  'engine.refresh',
  'engine.signOut',
  'engine.declineOffer',
  'instance.addProvider',
  'instance.removeProvider',
  'codex.signIn',
  'codex.openSignInPage',
  'codex.cancelSignIn',
  'codex.signOut',
  'codex.refresh',
  'codex.models',
  'codex.instructions',
  'codex.saveInstructions',
  'guard.list',
  'guard.restore',
  'port.list',
  'port.interfaces',
  'port.add',
  'port.update',
  'port.remove',
  'mcp.list',
  'mcp.setEnabled',
  'mcp.add',
  'mcp.remove',
  'host.status',
  'host.stop',
  'host.usage',
  'team.agents',
  'team.detectAgents',
  'team.agentCatalog',
  'team.addAgent',
  'team.updateAgent',
  'team.removeAgent',
  'team.checkAgent',
  'team.agentOptions',
  'crew.projects',
  'crew.createProject',
  'crew.updateProject',
  'crew.deleteProject',
  'crew.addMember',
  'crew.updateMember',
  'crew.removeMember',
  'crew.moveMember',
  'crew.holdMember',
  'crew.setMemberImage',
  'crew.memberImage',
  'crew.handbook',
  'crew.setHandbook',
  'crew.giveFolder',
  'crew.workers',
  'crew.endRest',
  'crew.goals',
  'crew.startGoal',
  'crew.openGoal',
  'crew.sendGoal',
  'crew.updateGoal',
  'crew.branches',
  'crew.stopGoal',
  'crew.landGoal',
  'crew.dismissLanding',
  'crew.tasks',
  'crew.taskDetail',
  'crew.oldWorktrees',
  'crew.cleanOldWorktrees',
  'crew.transcript',
  'crew.addImage',
  'crew.send',
  'crew.answer',
  'crew.stopTask',
  'crew.moveTask',
  'crew.mergeTasks',
  'crew.closeTask',
  'crew.inbox',
  'crew.digest',
  'crew.flow',
  'crew.board',
  'crew.thread',
  'crew.boardPost',
  'crew.boardSettle',
  'crew.boardWake',
  'crew.batch',
  'crew.forkTask',
  'crew.taskDiff',
  'crew.handIn',
  'crew.worktrees',
  'crew.removeWorktree',
  'crew.clearClosedWorktrees',
  'crew.watches',
  'crew.cancelWatch',
  'crew.jobs',
  'crew.stopJob',
  'crew.machines',
  'crew.dashboard',
  'crew.handover',
  'crew.answerAsk',
  'crew.dismissAsk',
  'crew.decisions',
  'crew.approve',
  'crew.approveMany',
  'crew.commandScript',
  'crew.decideRule',
  'crew.ruleHits',
  'crew.sendBack',
  'crew.lineups',
  'crew.applyLineup',
  'crew.dismissLineup',
  'crew.pauseAll',
  'crew.resumeAll',
  'crew.pauseState',
  'chatHost.list',
  'chatHost.create',
  'chatHost.update',
  'chatHost.end',
  'chatHost.putImage',
  'chatHost.image',
  'chatHost.dropImage',
  'remote.status',
  'remote.setEnabled',
  'remote.reconnect',
  'remote.pairBegin',
  'remote.pairCancel',
  'remote.pairAnswer',
  'remote.phoneSet',
  'remote.phoneRemove',
  'remote.activity',
  'chat.hello',
  'chat.list',
  'chat.items',
  'chat.itemText',
  'chat.image',
  'chat.addImage',
  'chat.addFile',
  'chat.start',
  'chat.command',
  'chat.seen',
  'chat.end',
  'chat.desktop',
  'chat.desktopCommand',
  'chat.ask',
  'chat.sendState',
  'chat.subSessionModels',
  'chat.switchSubSessions',
  'chat.runningTasks',
  'chat.promptHistory',
  'remote.noticeDismiss',
  'remote.phoneSignOut',
  'remote.phoneTerminalEnd',
  'deskNotice.list',
  'deskNotice.dismiss',
  'deskNotice.setQuiet',
  'deskNotice.setSight',
  'voice.start',
  'voice.audio',
  'voice.finish',
  'voice.cancel',
  'voice.polish',
  'voice.test',
  'voice.status',
  'voice.setKey',
  'voice.models',
] as const satisfies readonly (keyof Methods)[];

// Every method must be listed above.
type Unlisted = Exclude<keyof Methods, (typeof PROTOCOL_METHODS)[number]>;
export type MethodName = [Unlisted] extends [never] ? keyof Methods : never;
export type ParamsOf<M extends MethodName> = Methods[M]['params'];
export type ResultOf<M extends MethodName> = Methods[M]['result'];

const protocolMethods: ReadonlySet<string> = new Set(PROTOCOL_METHODS);

/** Whether `method` is one the daemon answers; the shell refuses anything else. */
export function isProtocolMethod(method: string): method is MethodName {
  return protocolMethods.has(method);
}
