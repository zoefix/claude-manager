<!-- 由 just api-gen 產生，不要手改。 -->

# 插件 API 總表

分級寫在 `crates/cm-proto/src/method.rs` 與 `plugin_api.rs`，規則見 [docs/plugins.md](../docs/plugins.md)；每個方法的參數與回傳見 [api.json](api.json)。

- 方法：開放 133 個，不開放 237 個。
- 事件：開放 32 種，不開放 38 種。

## 開放的方法

### accounts

| 方法 | 能力 | 公開名稱 | 讀寫 | 說明 |
|---|---|---|---|---|
| `instance.list` | `accounts.read` | `accounts.list` | read | Every account, in the person's order. |
| `instance.get` | `accounts.read` | `accounts.get` | read | One account, named by its id, slot number, command (such as `claude2`) or name. |
| `instance.create` | `accounts.control` | `accounts.create` | write | Adds an account, stopped; `auth_required` when nobody is signed in, creating nothing. |
| `instance.update` | `accounts.control` | `accounts.update` | write | Changes the fields given; resources and hardware wait for the next start (`pendingRestart`). |
| `instance.setAvatar` | `accounts.control` | `accounts.setAvatar` | write | Keeps a square of the picture as the account's avatar, re-encoded as a 512-pixel PNG without metadata; `avatar_invalid` for what it can't read, changing nothing. |
| `instance.clearAvatar` | `accounts.control` | `accounts.clearAvatar` | write | Goes back to the account's initial on its color. |
| `instance.avatar` | `accounts.read` | `accounts.avatar` | read | The account's picture, `null` when it has none. |
| `instance.start` | `accounts.control` | `accounts.start` | write | Starts the account; with `wait`, answers once it runs or failed to start. |
| `instance.stop` | `accounts.control` | `accounts.stop` | write | Stops the account and answers once it has stopped; a start under way is called off. |
| `instance.restart` | `accounts.control` | `accounts.restart` | write | Stops the account gracefully and starts it again; with `wait`, answers once it runs or failed to start. |
| `instance.stopAll` | `accounts.control` | `accounts.stopAll` | write | Stops every account at once, answering once all stopped; `force` skips the graceful shutdown. |
| `instance.sessions` | `accounts.read` | `accounts.sessions` | read | The terminal sessions attached to the account, with each one's kind, folder and origin. |
| `instance.usage` | `accounts.read` | `accounts.usage` | read | What the account's Linux costs this computer now: CPU, memory, disk; the app asks every few seconds while the account is on screen. |
| `instance.quota` | `accounts.read` | `accounts.quota` | read | The account's 5-hour and weekly usage as Claude Code last reported it while the account worked; each window not read since it reset is `null`. |
| `instructions.get` | `accounts.read` | `instructions.get` | read | `~/.claude/CLAUDE.md` inside the account's Linux; `instance_not_running` unless it runs. |
| `hardware.presets` | `accounts.read` | `hardware.presets` | read | The real machines an account's hardware profile can be built from, for this host. |
| `claude.launchOptions` | `accounts.read` | `claude.launchOptions` | read | The launch options an account can turn on for its `claude` sessions. |

### browser

| 方法 | 能力 | 公開名稱 | 讀寫 | 說明 |
|---|---|---|---|---|
| `browser.open` | `browser` | `browser.open` | write | Opens the Google Chrome of the account's Linux, at `url` if given; while Chrome is not open yet, the page waits for it. |
| `browser.close` | `browser` | `browser.close` | write | Changes nothing and answers `stopped`: no browser of the account runs on this computer. |
| `browser.status` | `browser` | `browser.status` | read | Always `stopped`: no browser of the account runs on this computer. |
| `browser.claudeExtension` | `browser` | `browser.claudeExtension` | read | Always `isInstalled: false`: no browser of the account runs on this computer. |
| `browser.localServices.list` | `browser` | `browser.localServices.list` | read | Refused with `invalid_request`: the account's browser is Google Chrome in its Linux, which has no local services. |
| `browser.localServices.set` | `browser` | `browser.localServices.set` | write | Refused with `invalid_request`, as `browser.localServices.list` is. |
| `browser.localServices.remove` | `browser` | `browser.localServices.remove` | write | Refused with `invalid_request`, as `browser.localServices.list` is. |

### chats

| 方法 | 能力 | 公開名稱 | 讀寫 | 說明 |
|---|---|---|---|---|
| `conversations.inUse` | `chat.read` | `conversations.inUse` | read | Where a conversation is open right now: this computer's own Claude Code and the running accounts. |
| `conversations.origins` | `chat.read` | `conversations.origins` | read | Which account started each of these conversations, for those an account started. |
| `conversations.status` | `chat.read` | `conversations.status` | read | Every account's conversation sync: whether it runs, how many projects' conversations the account sees, and why not when it fails. |
| `conversations.labels` | `chat.read` | `conversations.labels` | read | The titles the person gave the account's conversations and which are pinned. |
| `conversations.rename` | `chat.send` | `conversations.rename` | write | Gives a conversation the person's own title, or takes it away; Claude Code's files are not touched. |
| `conversations.pin` | `chat.send` | `conversations.pin` | write | Pins a conversation to the top of the account's list, after those pinned before it. |
| `conversations.index` | `chat.read` | `conversations.index` | read | Every conversation the account has: on this computer while conversation sync is on (also while its Linux is stopped), else from its Linux, or the last list Linux gave while it does not run. |
| `conversations.arrangeProjects` | `chat.send` | `conversations.arrangeProjects` | write | Puts the account's project folders in the person's order; `invalid_request` past 500, for a path longer than 4096 or named twice. |
| `conversations.link` | `chat.send` | `conversations.link` | write | Records which conversation a sub-session was started from, or forgets it. |
| `chat.list` | `chat.read` | `chats.list` | read | Every open conversation, and a page of the recent ones. |
| `chat.items` | `chat.read` | `chats.items` | read | Older items, from memory and then from Claude Code's record. |
| `chat.itemText` | `chat.read` | `chats.itemText` | read | More of an item's text than the item holds, in pages of at most 256 KiB from `offset`. |
| `chat.image` | `chat.read` | `chats.image` | read | An image's original, in base64 pieces of at most 512 KiB from `offset`. |
| `chat.addImage` | `chat.send` | `chats.addImage` | write | An image for a later `send` or `chats.start`, whole or (with `imageParts`) in parts. |
| `chat.start` | `chat.send` | `chats.start` | write | A new conversation, or a saved one taken up; with `host`, in that chat tab. |
| `chat.command` | `chat.send` | `chats.command` | write | One thing a viewer asks of a conversation, once per `key`. |
| `chat.seen` | `chat.read` | `chats.seen` | write | The person saw how the conversation stands: its `isUnseen` goes, for every viewer. |
| `chat.end` | `chat.send` | `chats.end` | write | Ends a conversation a plugin opened and still has; plugins only. |

### crew

| 方法 | 能力 | 公開名稱 | 讀寫 | 說明 |
|---|---|---|---|---|
| `host.usage` | `crew.read` | `host.usage` | read | This computer's memory and processors, and the agents' runs on it: the lineup's "this computer" reading, asked every 2 seconds while it is on screen. |
| `team.detectAgents` | `crew.read` | `team.detectAgents` | read | Agent programs found on this computer's `PATH`, with their versions. |
| `team.agentCatalog` | `crew.read` | `team.agentCatalog` | read | The agent CLIs Claude Manager knows how to run unattended (kind `cli`). |
| `crew.projects` | `crew.read` | `crew.projects` | read | Every project, in the order they were made (`docs/crew.md`). |
| `crew.deleteProject` | `crew.write` | `crew.deleteProject` | write | Refused while a task of it works; worktrees, branches and conversations stay. |
| `crew.removeMember` | `crew.write` | `crew.removeMember` | write | Its tasks stay, for 駕駛員 to move; refused while it works on one. |
| `crew.moveMember` | `crew.write` | `crew.moveMember` | write | Puts a card before `before`, or last; leads stay ahead of the others. |
| `crew.holdMember` | `crew.write` | `crew.holdMember` | write | Holds the card so that it starts nothing, or lets it start work again. |
| `crew.setMemberImage` | `crew.write` | `crew.setMemberImage` | write | Keeps a square of a picture of at most 10 MB as the card's image; `avatar_invalid` for what it can't read. |
| `crew.memberImage` | `crew.read` | `crew.memberImage` | read | The card's picture as a PNG `data:` URL, `null` when it has none. |
| `crew.handbook` | `crew.read` | `crew.handbook` | read | What a lead should know each time it takes up a goal of the project. |
| `crew.setHandbook` | `crew.write` | `crew.setHandbook` | write | The person rewrites the project's handbook; `crew.handbook` tells the change. |
| `crew.workers` | `crew.read` | `crew.workers` | read | Every account and agent as it is now; `crew.workers` keeps it current. |
| `crew.goals` | `crew.read` | `crew.goals` | read | Newest first, archived ones too; `crew.goal` keeps them current. |
| `crew.openGoal` | `crew.write` | `crew.openGoal` | write | Makes sure a lead runs it and answers where to watch it. |
| `crew.updateGoal` | `crew.write` | `crew.updateGoal` | write | Changes the goal's title or whether it is archived. |
| `crew.stopGoal` | `crew.write` | `crew.stopGoal` | write | Interrupts 駕駛員's turn and stops every task of the goal that works or waits. |
| `crew.tasks` | `crew.read` | `crew.tasks` | read | `crew.task` keeps them current. |
| `crew.taskDetail` | `crew.read` | `crew.taskDetail` | read | One task whole: its spec, latest report, changed files, waits and history. |
| `crew.oldWorktrees` | `crew.read` | `crew.oldWorktrees` | read | What tasks of before the rewrite left of worktrees. |
| `crew.addImage` | `crew.write` | `crew.addImage` | write | A picture for the next message to the task or the goal `job` names, or for the first message of a goal of the project it names; held a while. |
| `crew.send` | `crew.write` | `crew.send` | write | A message to a task in any state, and what happened to it. |
| `crew.answer` | `crew.write` | `crew.answer` | write | Answers a task's open question in the same conversation; of several answers one counts. |
| `crew.stopTask` | `crew.write` | `crew.stopTask` | write | Its conversation, worktree and branch stay. |
| `crew.moveTask` | `crew.write` | `crew.moveTask` | write | Another member goes on with the task, from its branch, in a new conversation; a closed task opens again. |
| `crew.closeTask` | `crew.write` | `crew.closeTask` | write | Ends a task without merging, as `accepted`, `kept` or `discarded`; its worktree goes unless `keepWorktree`, and its branch too when discarded. |
| `crew.inbox` | `crew.read` | `crew.inbox` | read | Everything of a project that waits for the person; `crew.inbox` keeps it current. |
| `crew.digest` | `crew.read` | `crew.digest` | read | One day of a project on one page. |
| `crew.flow` | `crew.read` | `crew.flow` | read | How a goal's work flows into the work branch, at a glance. |
| `crew.batch` | `crew.write` | `crew.batch` | write | One action on several tasks; each answers for itself. |
| `crew.forkTask` | `crew.write` | `crew.forkTask` | write | A new task from this one's branch and spec, trying another way. |
| `crew.taskDiff` | `crew.read` | `crew.taskDiff` | read | The files a task changed, and one file's hunks. |
| `crew.handIn` | `crew.write` | `crew.handIn` | write | Withdraws a hand-in, marks it merged or rejected, or stops others waiting for it. |
| `crew.worktrees` | `crew.read` | `crew.worktrees` | read | Every crew worktree of a project, with its size. |
| `crew.removeWorktree` | `crew.write` | `crew.removeWorktree` | write | Removes a crew worktree; `conflict` while its task is under way or handed in. |
| `crew.watches` | `crew.read` | `crew.watches` | read | The project's watches and members' waits, pending ones and the latest ended; `crew.watch` keeps them current. |
| `crew.cancelWatch` | `crew.write` | `crew.cancelWatch` | write | Cancels a pending watch and tells whoever set it; a member that waited for it goes on. |
| `crew.dashboard` | `crew.read` | `crew.dashboard` | read | The numbers the project's dashboard command printed last, with their daily trend. |
| `crew.dismissAsk` | `crew.write` | `crew.dismissAsk` | write | Dismisses what waits for the person on the goal; a lead whose question it was is told. |
| `crew.decisions` | `crew.read` | `crew.decisions` | read | The project's answered and dismissed asks, newest first. |
| `crew.sendBack` | `crew.write` | `crew.sendBack` | write | A review's comments go to the author of the task under review, which is returned. |
| `crew.lineups` | `crew.read` | `crew.lineups` | read | Pending ones and those decided in the last 7 days, newest first. |
| `crew.dismissLineup` | `crew.write` | `crew.dismissLineup` | write | Dismisses a pending lineup, changing no card; the lead hears of it. |
| `crew.pauseAll` | `crew.write` | `crew.pauseAll` | write | Nothing starts or merges, and working tasks stop after their tool, until `crew.resumeAll`. |
| `crew.resumeAll` | `crew.write` | `crew.resumeAll` | write | Ends `crew.pauseAll`: work starts and merges again; nothing changes when not paused. |
| `crew.pauseState` | `crew.read` | `crew.pauseState` | read | Whether all work is paused, since when, and how many tasks it holds or keeps from starting. |

### folders

| 方法 | 能力 | 公開名稱 | 讀寫 | 說明 |
|---|---|---|---|---|
| `folder.list` | `folders` | `folders.list` | read | Every shared folder, with its state and the accounts that see it. |
| `folder.add` | `folders` | `folders.add` | write | Shares a folder with more accounts; new ones may change it, others keep what they may do. |
| `folder.setAccess` | `folders` | `folders.setAccess` | write | Sets which accounts see the folder; new ones may change it, others keep what they may do. |
| `folder.setReadOnly` | `folders` | `folders.setReadOnly` | write | Lets one account that sees the folder change it, or only read it. |
| `folder.remove` | `folders` | `folders.remove` | write | Stops sharing the folder; nothing on disk is deleted. |
| `folder.refresh` | `folders` | `folders.refresh` | write | Shares a changed folder again, accepting what is now at its path. |
| `folder.check` | `folders` | `folders.check` | read | Which folder shared with the account holds the path; if none, `suggestion` is what to share: its git repository's root or the path itself. |
| `folder.workspace` | `folders` | `folders.workspace` | write | The account's own folder on this computer ("This computer"), made and shared with that account alone the first time; the same folder every time after. |
| `guard.list` | `folders` | `guard.list` | read | What the git guard took out of shared repositories, newest first. |
| `crew.giveFolder` | `folders` | `crew.giveFolder` | write | The person lets a member's account use a shared folder wider than the project's. |

### mcp

| 方法 | 能力 | 公開名稱 | 讀寫 | 說明 |
|---|---|---|---|---|
| `mcp.remove` | `mcp` | `mcp.remove` | write | Removes a server added in Claude Manager; the ones configured in Claude Code can only be turned off. |

### proxies

| 方法 | 能力 | 公開名稱 | 讀寫 | 說明 |
|---|---|---|---|---|
| `proxy.list` | `proxies` | `proxies.list` | read | Every proxy but those the company manages, by name, without secrets. |
| `proxy.delete` | `proxies` | `proxies.delete` | write | Deletes the proxy; refused with `proxy_in_use` while an account or SSH server uses it. |
| `proxy.test` | `proxies` | `proxies.test` | write | Asks for the exit address through a saved proxy. |
| `proxy.parseLink` | `proxies` | `proxies.parseLink` | read | Reads a share link or Xray outbound JSON without saving it. |

### settings

| 方法 | 能力 | 公開名稱 | 讀寫 | 說明 |
|---|---|---|---|---|
| `system.status` | `settings` | `system.status` | read | The daemon's version and folders, how many accounts it has and runs, and how many sessions are open; `recoveredFromCrash` when the daemon before it did not shut down cleanly. |
| `system.doctor` | `settings` | `system.doctor` | read | Checks what accounts need, from disk space to the terminal commands. |
| `system.diskUsage` | `settings` | `system.diskUsage` | read | What the app's data takes on disk, by category and account. |
| `prefs.get` | `settings` | `prefs.get` | read | The app's preferences, as `prefs.changed` carries them. |
| `prefs.update` | `settings` | `prefs.update` | write | Changes only the fields given and answers with all preferences; `prefs.changed` follows. |
| `wallpaper.beginUpload` | `settings` | `wallpaper.beginUpload` | write | Starts sending a picture for the wallpaper, too large for one frame; `avatar_invalid` when it is empty or larger than 50 MiB. |
| `wallpaper.uploadChunk` | `settings` | `wallpaper.uploadChunk` | write | The next bytes of an upload, in order. |
| `wallpaper.set` | `settings` | `wallpaper.set` | write | Keeps a whole upload as the app's wallpaper, re-encoded as a JPEG of at most 5120 pixels without metadata; `prefs.changed` carries its version once it is in place. |
| `wallpaper.clear` | `settings` | `wallpaper.clear` | write | Removes the wallpaper; nothing changes when there is none. |
| `wallpaper.get` | `settings` | `wallpaper.get` | read | The wallpaper as a JPEG, scaled down to `maxEdge` when given; `null` when there is none. |
| `shortcuts.uninstall` | `settings` | `shortcuts.uninstall` | write | Removes only Claude Manager's own links and `PATH` block. |
| `components.list` | `settings` | `components.list` | read | Each component, such as the Linux base image, with its state, version and size. |

### share-pages

| 方法 | 能力 | 公開名稱 | 讀寫 | 說明 |
|---|---|---|---|---|
| `sharePage.list` | `sharePages` | `sharePages.list` | read | The signed-in person's pages on the share server and how much of their allowance they take; `auth_required` when nobody is signed in. |
| `sharePage.setEnabled` | `sharePages` | `sharePages.setEnabled` | write | Turns a page's link off (kept, showing that it was turned off) or back on. |
| `sharePage.setExpiry` | `sharePages` | `sharePages.setExpiry` | write | When a page's link stops working by itself, or never. |
| `sharePage.delete` | `sharePages` | `sharePages.delete` | write | Deletes a page and its files from the server; the link stops working. |

### ssh

| 方法 | 能力 | 公開名稱 | 讀寫 | 說明 |
|---|---|---|---|---|
| `port.list` | `ssh` | `ports.list` | read | Every forwarding rule, with whether it listens now and, if it failed, why. |
| `port.interfaces` | `ssh` | `ports.interfaces` | read | This computer's private IPv4 addresses that a rule may listen on besides `127.0.0.1`. |
| `port.add` | `ssh` | `ports.add` | write | Forwards a port of this computer to one in the account's Linux, only while the account runs; never starts it. |
| `port.update` | `ssh` | `ports.update` | write | Replaces a rule's address, ports and switch, checked as `ports.add` does; the account stays. |
| `port.remove` | `ssh` | `ports.remove` | write | Deletes the rule and stops listening on its port. |
| `ssh.list` | `ssh` | `ssh.list` | read | Every account, with whether this computer's `ssh` may reach its Linux. |
| `ssh.disable` | `ssh` | `ssh.disable` | write | Takes the account out of the user's SSH settings and ends its connections. |
| `ssh.test` | `ssh` | `ssh.test` | write | Signs in with this computer's `ssh`; never starts the account. |
| `sshServer.list` | `ssh` | `sshServers.list` | read | Every registered SSH server, by name. |
| `sshServer.add` | `ssh` | `sshServers.add` | write | Registers a server; refused with `name_taken`, `invalid_host`, `invalid_port`, `ssh_key_invalid`, `ssh_key_passphrase_required` or, when `generate` installs its key, any error of signing in, saving nothing. |
| `sshServer.remove` | `ssh` | `sshServers.remove` | write | Forgets the server and its secret, ending what uses it. |
| `sshServer.setAccess` | `ssh` | `sshServers.setAccess` | write | Which accounts' Claude may use the server; their new calls follow at once. |
| `sshServer.activity` | `ssh` | `sshServers.activity` | read | What each server is doing now: pooled connections, jobs, transfers, forwarded ports. |
| `sshServer.closeForward` | `ssh` | `sshServers.closeForward` | write | Closes a forwarded port an account's Claude opened. |

## 不開放的方法

| 方法 | 說明 |
|---|---|
| `auth.status` | Whether someone is signed in and who, and since when the server could not be reached; also the server's announcements and a browser sign-in under way. |
| `auth.signInOptions` | Whether sending a code needs Turnstile; never fails over the server, whose silence means it does. |
| `auth.sendCode` | Sends an email code after the server checked the Turnstile token. |
| `auth.register` | Signs up with an email and the code sent to it, then signs in as `auth.login` does. |
| `auth.login` | Signs in with an email and the code sent to it, ending a browser sign-in under way; this computer's accounts are then registered with the server. |
| `auth.logout` | Signs out on this computer even if the server does not answer; running accounts then stop. |
| `auth.startWebSignIn` | Starts signing in in the system browser and answers where the browser should go; `auth.changed` follows with `webSignIn` waiting. |
| `auth.cancelWebSignIn` | Stops waiting for the browser and forgets a failed sign-in in it. |
| `auth.passkeys` | The signed-in person's passkeys, oldest first. |
| `auth.removePasskey` | Removes one of the signed-in person's passkeys from the server. |
| `auth.addPasskey` | A one-time page for the system browser that adds a passkey. |
| `auth.identities` | The GitHub and Google accounts the signed-in person signed in with. |
| `profile.update` | Changes the person's user name on the server: 1 to 32 characters, no control characters. |
| `profile.setAvatar` | Sends the person's picture to the server as it is; `avatar_invalid` unless it is a PNG, JPEG or WebP file of at most 5 MB whose bytes match `mime`. |
| `profile.removeAvatar` | Removes the person's picture from the server and from this computer. |
| `update.status` | The update state as last known, without asking the server; `update.check` asks it. |
| `update.check` | Asks the server now; answers once it answered (or failed). |
| `update.download` | Starts downloading `latest` and answers at once; progress follows as `update.changed`. |
| `update.file` | The downloaded, verified update, for the app shell that installs it; `not_found` when none is ready. |
| `update.withoutPatch` | The app shell could not apply the downloaded patch: it is dropped and the whole release downloads instead, as `update.download` does; `not_found` when no patch is ready. |
| `system.snapshot` | Everything a client needs to show, for every account, in one answer. |
| `system.shutdown` | Answers before the daemon starts shutting down. |
| `feedback.prepare` | Gathers this computer's logs and reports for a bug report, cleaned of secrets, into a draft that stays on this computer; lists what could be attached. |
| `feedback.addImage` | Adds a screenshot to a draft, re-encoded as PNG without its metadata. |
| `feedback.removeImage` | Removes a screenshot from a draft, deleting its file; nothing changes when it is not there. |
| `feedback.submit` | Sends the report with the chosen attachments; `feedback.progress` events follow until it answers. |
| `feedback.discard` | Stops a sending report and forgets the draft and everything it gathered. |
| `feedback.claudeList` | Reports the accounts' Claude sent by itself with the built-in `cm-feedback` tool, newest first. |
| `feedback.claudeGet` | Exactly what one of them sent: its text, the files and the screenshots. |
| `store.status` | Whether the plugin store is shown, and whether this build can install from it; `store.changed` tells it when it is first known and each time it changes. |
| `store.catalog` | A page of the store's catalog, most installed first unless another order is asked for. |
| `store.plugin` | A plugin's page in the store; `plugin_unavailable` once it was taken off the store. |
| `store.image` | An icon, screenshot or publisher's avatar a catalog or page named, kept on this computer once fetched. |
| `store.releaseNotes` | What changed in a version of a plugin, as its publisher wrote it, for the update panel; `not_found` (`what: version`) once the version is gone. |
| `store.rating` | The signed-in person's rating of a plugin, and everyone's. |
| `store.setRating` | Rates a plugin, replacing the person's rating whole; `plugin_not_installed` unless they installed it on some computer once. |
| `store.removeRating` | Takes the person's rating back; nothing changes without one. |
| `store.ratings` | The ratings with text, newest first. |
| `store.comments` | A plugin's comments, or the replies under one of them. |
| `store.addComment` | Comments on a plugin or replies to a comment or reply, answering it as lists show it. |
| `store.removeComment` | Deletes one of the person's own comments or replies; replies under it stay. |
| `store.likeComment` | Likes a comment or reply, or takes the like back. |
| `store.report` | Reports a plugin, comment, rating or member to Claude Manager; sending the same report again while it is open changes nothing. |
| `plugin.list` | The plugins on this computer, those removed in the last 7 days, and the auto-update switch; `plugin.changed` tells every change. |
| `plugin.preview` | What the install panel shows: the plugin's signed package is fetched and checked first, and what it may do comes from that document, never from the store's answer. |
| `plugin.install` | Installs the package `plugin.preview` showed, answering once it runs; `plugin.progress` events follow meanwhile. |
| `plugin.cancel` | Stops an install or update under way: it answers `cancelled`, and nothing changes. |
| `plugin.uninstall` | Stops and removes a plugin; its data stays 7 days for `plugin.restore`. |
| `plugin.restore` | Installs a plugin removed in the last 7 days again, with its data. |
| `plugin.setEnabled` | Turns a plugin off or on again; `plugin_blocked` to turn on one the blocklist stops. |
| `plugin.checkUpdates` | Asks the store for newer versions now. |
| `plugin.update` | Installs a plugin's newer version, answering once it runs; the version before comes back when the new one fails to start. |
| `plugin.setAutoUpdate` | Whether plugins update by themselves while the app is idle. |
| `plugin.setAccounts` | The accounts an account-level plugin is attached to, whole. |
| `plugin.setFolders` | The shared folders a plugin's conversations may read, whole; its running conversations in a folder no longer picked stop. |
| `plugin.logs` | The newest lines of a plugin's log, oldest first. |
| `plugin.icon` | An installed plugin's icon, from its package. |
| `plugin.windows` | The windows plugins want open (`docs/plugins.md`), for the app's shell to open and close; `plugin.windowsChanged` tells every change. |
| `plugin.windowClosed` | A plugin's floating window is gone: the person closed it, or the app could not open it. |
| `plugin.uiFile` | A file of the pages of the version of a plugin that runs, for the app's shell to serve: only under `ui/` and listed in its signed document, else `not_found`. |
| `plugin.uiCall` | JSON text one of a plugin's pages sends the plugin; its answers come as `plugin.uiMessage` events. |
| `plugin.grants` | The sessions official plugins asked for and that have not ended (`docs/plugins.md` 〈授權會話〉): someone else using Claude Manager on this computer. |
| `plugin.grantAnswer` | The person's decision about a session. |
| `plugin.grantEnd` | Ends a session at once, its connections with it; nothing changes when it has ended. |
| `plugin.grantLog` | This computer's records of the sessions of the last 90 days, newest first. |
| `plugin.devStatus` | Developer mode on this computer: whether the person may use it, whether it is on, the build under way and the plugins loaded from folders; `plugin.devChanged` tells every change. |
| `plugin.devSetEnabled` | Turns developer mode on once the system verified the person (`presence_unavailable` when this computer has nothing to verify with), or off, which stops the plugins loaded from folders and keeps their data. |
| `plugin.devBuild` | Checks, builds and packs the plugin in a folder with the bundled cm-plugin, answering once it is done with what installing it does, or what went wrong; `busy` while another build runs. |
| `plugin.devCancel` | Stops the build under way; nothing changes. |
| `plugin.devInstall` | Installs a build that `plugin.devBuild` or a waiting reload showed, the way store plugins are installed, and answers once it runs. |
| `plugin.devReload` | Builds a plugin's folder again and switches to the new version, unless it may do more, which waits for `plugin.devInstall`; a failed build leaves the version that runs. |
| `plugin.devSetAutoReload` | Whether a change in a plugin's folder builds and reloads it by itself. |
| `plugin.devRemove` | Removes a plugin loaded from a folder, with its data or keeping it for the next load. |
| `plugin.devLogs` | A plugin's log after a line already shown, for following it live; any plugin, in developer mode. |
| `plugin.devUsage` | What a plugin called, what was refused, what it costs and which events it got; any plugin, in developer mode. |
| `plugin.devTool` | One of the local developer tools (`dev_plugin_*`, `docs/plugins.md`) that `cm plugins mcp` relays, answered as MCP's `tools/call` carries it: a refusal is a sentence for Claude to pass on, never an error. |
| `developer.application` | The person's newest application to be a developer at the store, and the developer they are once one was approved. |
| `developer.apply` | Applies to be a developer at the store (`application_pending`, `already_developer`, `store_suspended`). |
| `developer.keys` | The developer's keys for Claude Code outside the app, the newest first, revoked and expired ones too; never a key itself. |
| `developer.createKey` | Makes a developer key: the only answer that ever holds the key (`too_many_keys`). |
| `developer.revokeKey` | Revokes a developer key; it stops working at once. |
| `developer.profile` | The developer, and the links and picture the store's plugin pages show by their name. |
| `developer.updateProfile` | Changes the developer's links: `https://` on a domain name only, checked before anything is sent (`invalid_request` with `field`). |
| `developer.setAvatar` | Reads a picture on this computer and sends it as the developer's avatar; `avatar_invalid` unless it is a PNG, JPEG or WebP of at most 5 MB and 8192 × 8192 pixels, sending nothing. |
| `developer.removeAvatar` | Takes the developer's avatar off; nothing changes without one. |
| `system.reset` | Stops everything and deletes every account, proxy, shared folder, and preference. |
| `events.subscribe` | Events follow on the same connection, starting with a snapshot. |
| `instance.delete` | Stops the account and deletes it with its files; `confirm` must be its command, else `confirmation_mismatch`. |
| `instance.moveDisk` | Moves a stopped account's Linux disk to another place and answers once that is checked and the move waits its turn; `busy` while the account is up or has sessions. |
| `instance.moveDisk.cancel` | Calls the account's move off while nothing has changed yet (`DiskMoveStage`); it then ends with `cancelled`. |
| `instance.moveDisk.back` | Goes back to where the disk was before its last move while that loses nothing (`InstanceStatus.oldDisk`, `canGoBack`), and deletes the copy. |
| `instance.moveDisk.removeOld` | Deletes the files the last move left where the disk was (`InstanceStatus.oldDisk`) now; the account can't go back then. |
| `instance.moveDisk.keepOld` | Leaves the files of the last move that another computer used since (`InstanceStatus.oldDisk`, `isUsedElsewhere`) where they are for good and shows them no more, once the account can't go back to them. |
| `instructions.set` | Saves `~/.claude/CLAUDE.md` if it still holds the given revision; never starts Linux. |
| `claude.models` | The models and efforts the account's Claude Code offers, as last read; an old list is read again behind the answer (`claude.modelsChanged`). |
| `engine.authorize` | Signs Claude Code in to an engine's account in the account's browser (`docs/engines.md`); `engine.authorization` tells how it goes. |
| `engine.submitCode` | The code the page shows. |
| `engine.openPage` | Opens its page in the account's browser again. |
| `engine.cancel` | Gives it up; one that ended is left as it is. |
| `engine.refresh` | Reads the account's sign-ins now; `instance_not_running` unless it runs. |
| `engine.signOut` | Signs Claude Code out of the account of `engine`, as `claude auth logout` does; a conversation that runs with it is the person's to end. |
| `engine.declineOffer` | Puts off what `engine.offer` asks. |
| `instance.addProvider` | Gives the account Claude or Codex as well; one it already has changes nothing, but that a failed installation is tried again. |
| `instance.removeProvider` | Takes Claude or Codex from the account and out of its Linux, which starts for it. |
| `codex.signIn` | Signs the account's Codex in; starts Linux. |
| `codex.openSignInPage` | Opens the page of the sign-in under way in the account's browser again. |
| `codex.cancelSignIn` | Gives the sign-in up; nothing happens when none is under way. |
| `codex.signOut` | Signs the account's Codex out, as `codex logout` does. |
| `codex.refresh` | Reads who is signed in to Codex, its models and its quota now; `instance_not_running` unless the account runs. |
| `codex.models` | The models and efforts the account's Codex offers, as last read. |
| `codex.instructions` | `~/.codex/AGENTS.md` inside the account's Linux, which every conversation with its Codex follows; as `instructions.get` in all else. |
| `codex.saveInstructions` | Saves it, as `instructions.set` does Claude Code's. |
| `browser.openFile` | The same for a file on this computer, for the app's own use: a regular file inside a folder the account sees, links followed. |
| `proxy.create` | Saves a SOCKS5 proxy from its address, or any proxy from `link`, a share link or Xray outbound JSON; giving both is refused. |
| `proxy.update` | Changes the fields given; a new `link` replaces the whole proxy. |
| `proxy.recheck` | The app's own look, every few minutes and for an account that is about to be made: as `proxy.test`, but Claude's site is asked only when it is time to. |
| `proxy.testDraft` | Asks for the exit address through proxy settings that are not saved yet. |
| `crossAccount.setConsent` | Agrees, or stops agreeing, that between accounts of one organization the app copies a conversation another of them started to the one going on with it, instead of leaving Claude Code's question to the person (`crossAccountConsents`, `docs/cross-account.md`). |
| `shortcuts.status` | Asks the login shell what each command name runs. |
| `shortcuts.install` | Never replaces anything that is not a Claude Manager link; reports `shortcut_conflict`. |
| `diskLocation.list` | Every place accounts' Linux disks are or may go, with its free space and its accounts. |
| `diskLocation.check` | Whether accounts' Linux disks could go in a folder; changes nothing. |
| `diskLocation.recheck` | Looks at every place now rather than within seconds; accounts whose place is back can start again. |
| `diskLocation.setDefault` | Has new accounts' disks go elsewhere, checked as `diskLocation.check` does and made ready; existing accounts stay where they are. |
| `diskLocation.relocate` | Finds a place whose disk has another drive letter or name now; every account there can start again. |
| `backup.create` | Writes an encrypted backup of the settings; never replaces a file without `overwrite`. |
| `backup.inspect` | Says what a backup holds, changing nothing; `backup_wrong_password` for a wrong password. |
| `backup.restore` | Refused with `busy` while any account is up. |
| `account.archive.create` | Writes an encrypted copy of a stopped account; `busy` while it runs. |
| `account.archive.inspect` | Decrypts and checks a whole account copy without unpacking it, and says what it holds. |
| `account.archive.import` | Adds the copied account, stopped, renamed if its name is taken; `account_archive_conflict` when this computer has it already. |
| `account.archive.cancel` | Stops the named export, inspection or import; it then fails with `cancelled`. |
| `components.install` | Starts installing the newest version and answers at once; `component.changed` events follow. |
| `components.cancel` | Stops the install under way unless only unpacking is left; what was downloaded is kept to resume. |
| `components.remove` | Accounts that already exist keep working; new ones need the component again. |
| `login.dismiss` | Drops a sign-in page Claude Code asked to open; `login.finished` follows with `dismissed`. |
| `guard.restore` | Puts back what the git guard took out, only if the file is still as it left it. |
| `mcp.list` | This computer's MCP servers offered to the accounts' Claude Code, read afresh. |
| `mcp.setEnabled` | Turns a server on or off for one account; sessions started afterwards follow. |
| `mcp.add` | Adds a server in Claude Manager; refused with `invalid_request` for a name in use. |
| `host.status` | Permissions the `host` server needs on this computer, and the accounts using it now. |
| `host.stop` | Ends every account's control of this computer at once, with what it started there. |
| `ssh.enable` | Adds the account to the user's SSH settings. |
| `sshServer.update` | Replaces the server's settings; open connections made with the old ones are closed. |
| `sshServer.test` | Connects and signs in without saving anything, unless the user accepted a new host key for a saved server. |
| `sshServer.installKey` | Adds the server's key to its `authorized_keys` by signing in once with a password. |
| `sshServer.scanConfig` | The hosts of the user's `~/.ssh/config` that can be imported. |
| `sshServer.import` | Registers hosts of `~/.ssh/config`, each on its own; one failure does not stop the rest. |
| `conversations.delete` | Deletes a conversation for good: its record and the files that belong to it alone, in this computer's conversation library or the account's own conversations and in Linux, with its title and pin. |
| `conversations.continueInDesktop` | Goes on with a conversation in the account's Claude Desktop: ends it wherever the account's Linux runs it, except in Claude Desktop, then hands it over and says what Claude Desktop made of it. |
| `team.agents` | The agents on this computer the user registered, checked afresh. |
| `team.addAgent` | Registers an agent; refused with `invalid_request` for a program that is not an absolute path to an executable file or a name already in use. |
| `team.updateAgent` | Replaces every field but the id and kind, checked as when added; runs `--version` again. |
| `team.removeAgent` | Refused while one of its tasks runs. |
| `team.checkAgent` | Runs the program's `--version` again and returns the agent with the result. |
| `team.agentOptions` | Asks the agent program which models and reasoning efforts it offers (cached briefly). |
| `crew.createProject` | Makes a project of folders inside shared folders, called after the first unless named. |
| `crew.updateProject` | What is given replaces what the project had; an empty `name` clears it. |
| `crew.addMember` | Adds a card for an account or agent on this computer; `not_found` when it no longer exists. |
| `crew.updateMember` | Replaces the card whole; its tasks under way keep what they started with. |
| `crew.endRest` | Tries a worker at a usage limit again now. |
| `crew.startGoal` | Starts a goal from its first message, in `folder` or else the project's first folder. |
| `crew.sendGoal` | A message for the goal's lead; if no lead has the goal, one takes it up now to read it. |
| `crew.branches` | The local branches of a project folder's repository, for where a goal starts; read from git's own files, so no account starts for it. |
| `crew.landGoal` | The person lands it; never pushes, never touches uncommitted work. |
| `crew.dismissLanding` | The person sets aside what blocks its landing: it is not brought up again until something else is in the way or the goal's branch has another commit. |
| `crew.cleanOldWorktrees` | The person agrees to have them cleaned up, and has those that stayed tried again. |
| `crew.transcript` | An agent's task; `crew.taskEvents` follows it. |
| `crew.mergeTasks` | Merges tasks into their goals' branches one by one, at most 50; each answers for itself: merged, nothing to merge, conflict (the goal's branch unchanged), refused or handed in. |
| `crew.board` | A page of a goal's board (`docs/crew-board.md`); `crew.board` keeps it current. |
| `crew.thread` |  |
| `crew.boardPost` | The person posts on a goal's board. |
| `crew.boardSettle` | The person decides, closes, reopens or passes up a thread. |
| `crew.boardWake` | The task asked in a thread is done or stopped: it goes on to answer. |
| `crew.clearClosedWorktrees` | Removes the worktrees of the project's closed tasks whose work is all committed and merged; every one kept on purpose, or in any doubt, stays and says why. |
| `crew.jobs` | Background jobs of its leads and members; `crew.job` keeps them current. |
| `crew.stopJob` | Stops a background job of the project's leads or members; `crew.job` tells the change. |
| `crew.machines` | This computer's build slots and what the project's status command says of other machines. |
| `crew.handover` | What a new lead conversation of the goal starts from, with its leads' notes. |
| `crew.answerAsk` | Answers what waits for the person on the goal; its lead hears the answer. |
| `crew.approve` | The person decides on a member's request to run a command. |
| `crew.approveMany` | The person decides several commands the same way at once; each answers for itself. |
| `crew.commandScript` | The script an open question's command runs, as it was read when asked, and how it differs from the version approved last in its goal. |
| `crew.decideRule` | Confirms or declines a rule 駕駛員 proposed for its goal, or revokes one. |
| `crew.ruleHits` | The commands a goal's rules approved without asking, newest first. |
| `crew.applyLineup` | Applies a pending lineup, as `members` edits it or as proposed; a card named like one of the project's replaces it, others are added, none is removed. |
| `chatHost.list` | The chat tabs whose programs the daemon holds, with each role's state; the app asks first after it starts and after every reconnect. |
| `chatHost.create` | Opens a host for a new chat tab; its sessions follow as `terminal.attach` with `host`. |
| `chatHost.update` | Replaces the tab's `record` while the host is still at `revision`. |
| `chatHost.end` | Closes a tab: ends both programs and deletes the host, its `record` and its images. |
| `chatHost.putImage` | Keeps an image of a draft or a waiting message with the host. |
| `chatHost.image` | An image the host keeps, whole, as base64; `not_found` when it has no such image. |
| `chatHost.dropImage` | Deletes one image the host keeps; `not_found` when it has no such image. |
| `remote.status` | Phone remote control: the switch, the relay connection, the paired phones and the pairing under way. |
| `remote.setEnabled` | Turns the `phoneRemote` preference on or off; pairings stay either way. |
| `remote.reconnect` | Connects again at once after `replaced`, `retrying` or `keychainFailed`; otherwise does nothing. |
| `remote.pairBegin` | Starts adding a phone with a fresh QR code, replacing any pairing under way. |
| `remote.pairCancel` | Ends the pairing under way, refusing a phone that asked; nothing happens without one. |
| `remote.pairAnswer` | Allows or refuses the phone that asked to pair; only the app's windows may. |
| `remote.phoneSet` | Renames a phone here or changes its switches; its next request follows them. |
| `remote.phoneRemove` | Forgets a phone, and with `signOut` has the server sign it out everywhere. |
| `remote.activity` | What a phone did here lately, newest first. |
| `chat.hello` | The chat contract's versions and what this client may do (`docs/daemon-chat/stage2.md`). |
| `chat.addFile` | A file for a message, whole or in parts, written into the account's Linux for the message to name by its path (`gui` only). |
| `chat.desktop` | What only the desktop shows of a conversation (`gui` clients only). |
| `chat.desktopCommand` | One thing only the desktop asks of a conversation, once per `key` (`gui` clients only). |
| `chat.ask` | One question for the conversation's bridge, answered in its own lines (`gui` only). |
| `chat.sendState` | What became of a message whose answer the window never heard, by its `key` (`gui` only). |
| `chat.subSessionModels` | Whether a conversation's open sub-sessions go on with its own model and effort (`gui` only). |
| `chat.switchSubSessions` | Switches them to it, those that are busy once their turn is over (`gui` only). |
| `chat.runningTasks` | The tasks each live conversation of one account runs now, those with any (`gui` only); `chat.tasks` tells the changes. |
| `chat.promptHistory` | Claude Code's prompt history for one folder of an account, newest first, a page at a time, as the message box's ↑ walks it (`gui` only). |
| `remote.noticeDismiss` | Drops a notice the person has seen; the phone stays as it is. |
| `remote.phoneSignOut` | Has the server sign out the phone a notice names, removing it here first if it is paired; the notice stays while the server has not. |
| `remote.phoneTerminalEnd` | Ends one phone's look at a chat host's terminal: its stream ends with `closedOnComputer`, and the phone may open it again. |
| `deskNotice.list` | Everything the app's own notice window is to show now; `deskNotice.changed` carries what it shows next, always whole (`docs/daemon-chat/remote.md`). |
| `deskNotice.dismiss` | Takes cards off the window. |
| `deskNotice.setQuiet` | No cards for an hour or until the morning, or cards again; `prefs.changed` follows. |
| `deskNotice.setSight` | What a window of the app shows while it is in front: nothing of it gets a card. |
| `voice.start` | Starts recognizing one recording: the daemon connects to the speech service at once. |
| `voice.audio` | One chunk of the recording, in `seq` order; the session's failure once it failed. |
| `voice.finish` | Ends the recording, waits for the final transcript and polishes it with the style. |
| `voice.cancel` | Drops a recording, whatever it is doing; nothing happens for an unknown one. |
| `voice.polish` | Polishes text as if it had been spoken (the settings' 「試試看」). |
| `voice.test` | Checks a service with its stored key. |
| `voice.status` | Whether the keys are stored; never the keys. |
| `voice.setKey` | Stores or, with `key: null`, deletes a key. |
| `voice.models` | The chat models the language model service lists, with the stored key and the protocol and address given; `voice_models_unsupported` when it lists none that way. |
| `terminal.attach` | With `host`, the daemon holds the session for that chat host: leaving no longer ends it. |
| `chatHost.attach` | Watches a held session again: a replay of what it kept, then live output. |
| `logs.tail` | The last `lines` lines of the newest daemon log file (at most 10000) as DATA frames; with `follow`, new lines follow as they are written. |
| `ssh.connect` | Bytes to and from the account's SSH server. |
| `desktop.open` | A desktop app in the account's Linux (Claude Desktop or Google Chrome): starts the account and installs it when needed, then carries its windows (`cm-desktop-wire`) as DATA frames both ways. |
| `sshServer.terminal` | A login shell on a registered SSH server, for the app's terminal. |
| `team.taskTools` | The MCP tools a task's agent on this computer reaches its lead with, as bytes; only with the run's token, while the run lasts. |
| `chat.watch` | One window place watching one conversation: its snapshot or the events it missed, then everything new (`chat::ChatWatchEvent`). |
| `plugin.linkedWindow` | Takes a linked window over, the first time it is asked for and for the app's own program alone. |

## 開放的事件

| 事件 | 能力 | 公開名稱 | 說明 |
|---|---|---|---|
| `instance.changed` | `accounts.read` | `accounts.changed` |  |
| `instance.removed` | `accounts.read` | `accounts.removed` |  |
| `instance.status` | `accounts.read` | `accounts.status` |  |
| `instance.progress` | `accounts.read` | `accounts.progress` |  |
| `instance.traffic` | `accounts.read` | `accounts.traffic` | A running account's network traffic, once a second; a last one at 0/0 when it stops. |
| `session.opened` | `accounts.read` | `accounts.sessionOpened` |  |
| `session.closed` | `accounts.read` | `accounts.sessionClosed` |  |
| `proxy.changed` | `proxies` | `proxies.changed` |  |
| `proxy.removed` | `proxies` | `proxies.removed` |  |
| `proxy.health` | `proxies` | `proxies.health` | An account's connections through its proxy started or stopped working. |
| `folder.changed` | `folders` | `folders.changed` |  |
| `folder.removed` | `folders` | `folders.removed` |  |
| `prefs.changed` | `settings` | `prefs.changed` | Boxed like the other large payloads; the JSON is the preferences themselves. |
| `component.changed` | `settings` | `components.changed` | Installed, removed, or progress while installing (at most four a second). |
| `browser.status` | `browser` | `browser.status` | Kept for versions up to 0.1.62; no longer sent, as no browser of an account runs on this computer. |
| `browser.guest` | `browser` | `browser.guest` | Kept for versions up to 0.1.62; no longer sent: the accounts' browser is always Google Chrome in their Linux. |
| `conversations.labels` | `chat.read` | `conversations.labels` | An account's conversation titles or pins changed; carries the account's whole list. |
| `conversations.indexChanged` | `chat.read` | `conversations.indexChanged` | An account's conversation list changed: a conversation came, went or was retitled, a project was arranged or a sub-session linked; clients read `conversations.index` again. |
| `crew.project` | `crew.read` | `crew.project` | A project of the crew was made or changed; whole (`docs/crew.md`). |
| `crew.projectRemoved` | `crew.read` | `crew.projectRemoved` |  |
| `crew.handbook` | `crew.read` | `crew.handbook` |  |
| `crew.workers` | `crew.read` | `crew.workers` | Every account and agent of the crew as it is now, at most once a second. |
| `crew.goal` | `crew.read` | `crew.goal` |  |
| `crew.task` | `crew.read` | `crew.task` | A task changed; whole. |
| `crew.lineup` | `crew.read` | `crew.lineup` |  |
| `crew.pauseState` | `crew.read` | `crew.pauseState` |  |
| `crew.watch` | `crew.read` | `crew.watch` | A watch or a member's wait was made or ended; whole. |
| `crew.inbox` | `crew.read` | `crew.inbox` | What waits for the person in a project changed; the whole list. |
| `sshServer.changed` | `ssh` | `sshServers.changed` | A registered SSH server was added, changed or removed; carries the whole list. |
| `delivery.changed` | `accounts.read` | `delivery.changed` | An account copy the company delivered is downloading, importing, imported or failed. |
| `sharePage.changed` | `sharePages` | `sharePages.changed` | An account's Claude published, changed or removed a share page; the list is read again with `sharePages.list`. |
| `chat.listChanged` | `chat.read` | `chats.listChanged` | An open conversation's list entry, whole: at once when it comes to need the person or is unseen no more, else at most once a second for each conversation (`docs/daemon-chat/stage2.md`). |

## 不開放的事件

- `snapshot`
- `instance.moveDisk.progress`
- `instance.moveDisk.ended`
- `diskLocation.changed`
- `login.requested`
- `login.finished`
- `engine.authorization`
- `engine.offer`
- `claude.modelsChanged`
- `desktop.wanted`
- `notice`
- `auth.changed`
- `update.changed`
- `team.agents`
- `crew.taskEvents`
- `crew.job`
- `crew.board`
- `account.archive.progress`
- `feedback.progress`
- `feedback.claudeSent`
- `chatHost.changed`
- `chatHost.removed`
- `remote.changed`
- `remote.pairing`
- `chat.tasks`
- `store.changed`
- `plugin.changed`
- `plugin.progress`
- `plugin.uiMessage`
- `plugin.uiOpen`
- `plugin.windowsChanged`
- `plugin.notified`
- `plugin.grantsChanged`
- `plugin.devChanged`
- `deskNotice.changed`
- `voice.partial`
- `voice.polishing`
- `daemon.stopping`
