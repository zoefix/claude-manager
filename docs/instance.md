# 帳號執行環境（cm-instance）

`cm-instance` 負責「一個帳號」從建立到關機的整個生命週期。它把三個積木組在一起：

| 積木 | 在這裡的用途 |
|---|---|
| `cm-vm` | 建立磁碟與 seed、啟動 QEMU、開關 VM、共用資料夾、管理通道 |
| `cm-netstack` | 這個帳號唯一的對外出口：所有流量只經它設定的代理（單獨的 SOCKS5 直連，其他協定與經前置節點的 SOCKS5 經 127.0.0.1 上的 Xray-core，見 `docs/proxies.md`） |
| `cm-guest` | SSH、工作階段、登入連結攔截、掛載、VM 內輔助腳本 |

- 核心 crate 中只依賴 `cm-model`（例如 Linux 自己的路徑清單 `LINUX_RESERVED_PATHS`，daemon 也用同一份）；不依賴 `cm-proto`、`cm-store` 等，它有自己的規格型別，daemon 之後再轉接。
- 實機檢查步驟見 `docs/checklists/M2.md`。

## 公開 API

```rust
let runtime = InstanceRuntime::new(spec, deps);   // 需在 Tokio runtime 內呼叫；只建立閘道與計時器
runtime.create().await?;                          // 金鑰、clone 磁碟、seed、新 VM 的磁碟身分初始化
runtime.ensure_ready().await?;                    // 冪等；已有開機在進行就一起等
let session = runtime.open_session(request).await?;  // PTY 或 exec；`claude` 會等佈建完成
let service = runtime.open_service(argv).await?;     // daemon 自己在 Linux 裡跑的程式（MCP hub 等）：只在就緒時、從 `/`、不算活動
runtime.set_projects(projects).await?;            // 執行中即時生效
runtime.set_session_sharing(SessionSharing::Instances).await?;
runtime.set_proxy(proxy).await?;                  // 連線重設、DNS 清空，改走新的代理
runtime.clear_proxy();                            // 拿掉代理：閘道沒有出口，Linux 照常執行
runtime.set_lan_access(true);                     // 立刻允許（或停止）Linux 直連區網，Linux 照常執行；關閉時中斷區網連線
runtime.set_environment("Asia/Taipei", "zh_TW.UTF-8").await?;  // 執行中即時生效並留在 Linux 磁碟上；停止時下次開機套用
runtime.set_resources(resources);                 // 下一次開機套用；磁碟只會加大
runtime.set_claude_version(Some(version));        // 固定的 Claude Code 版本（None = 最新版）；下一次開機套用
let claude = runtime.claude_code();               // watch::Receiver<Option<ClaudeCodeState>>：這次開機的版本與固定的版本
runtime.set_idle_limit(Some(limit));              // 閒置多久後停止，立即生效；None = 不停止
let exit = runtime.check_exit_ip().await?;        // 一般網站看到的 IP、國家、延遲
let exit = cm_instance::check_exit_ip(&proxy).await?;  // 同上，不需要 runtime
let exits = watch.look(&proxy, &service, is_test).await?;  // ExitWatch：哪個出口算數，代理伺服器檢查用（見〈出口 IP〉）
let progress = runtime.install_progress();        // watch::Receiver<Option<InstallProgress>>：首次佈建的下載進度（Claude Code，或改從 Debian 下載套件時）
let email = runtime.signed_in_account().await?;   // Linux 裡 Claude Code 登入的 email
let notes = runtime.instructions(Provider::Claude).await?; // ~/.claude/CLAUDE.md；Codex 的是 ~/.codex/AGENTS.md（只在就緒時、不算活動）
runtime.save_instructions(Provider::Claude, text, revision).await?; // 以客體使用者身分原子寫回，檔案被改過就拒絕
runtime.set_codex_servers(&servers).await?;       // 帳號整個的 MCP 伺服器，放進 Linux 裡 Codex 的全機設定（只在就緒時；帳號沒有 Codex 就什麼都不做）
runtime.set_local_ssh_keys(&keys).await?;         // 這台電腦的 ssh 可以登入的公鑰（只在就緒時，見〈本機 SSH 金鑰〉）
let who = cm_instance::recorded_ssh_identity(&dir)?;  // 不需要 runtime：Linux 使用者與主機公鑰；Linux 尚未建立時為 None
let is_created = runtime.is_created().await?;
runtime.host_resumed(slept).await;                // HostClockWatch 會自動呼叫
runtime.stop(StopMode::Graceful).await?;
let state = runtime.state();                      // watch::Receiver<InstanceState>
let events = runtime.events();                    // broadcast::Receiver<InstanceEvent>
let net = runtime.net();                          // Arc<NetStack>
let activity = runtime.activity();                // 使用者工作階段數與 hold 數
let pin = runtime.hold();                         // ActivityGuard：存在期間不會閒置關機
let vm = runtime.machine_usage().await?;          // VM 在這台電腦上的程序、磁碟讀寫計數（只在就緒時、不算活動，見〈用量讀數〉）
let view = runtime.linux_usage(period).await?;    // Linux 自己的處理器與記憶體，每 period 最多問一次
let disk = runtime.disk_path();                   // 帳號的 Linux 磁碟檔
```

主要型別：

| 型別 | 內容 |
|---|---|
| `InstanceSpec` | `id`、`resources`（CPU、記憶體、磁碟大小）、`locale`、`timezone`（初始值；之後用 `set_environment` 修改）、`proxy`（`Option`：`None` 時閘道沒有任何出口，Linux 也不會啟動，見〈`ensure_ready` 的語意〉）、`lan_access`（初始值：Linux 能否直接連到區網的私有位址；之後用 `set_lan_access` 修改，見 `docs/netstack.md`）、`projects`、`session_sharing`、`claude_version`（固定的 Claude Code 版本，`None` 跟著最新版；之後用 `set_claude_version` 修改，見〈Claude Code 的版本〉）、`idle_minutes`（初始的閒置分鐘數，0 = 不自動關機；之後用 `set_idle_limit` 修改）、`disk_location`（`Option<DiskLocation>`：Linux 磁碟在資料資料夾以外的位置時才有；之後用 `set_disk_location` 修改，見〈帳號的檔案〉）、`protected_paths`（內建清單以外、一律不得分享的 Mac 資料夾，例如 daemon 安裝 `claudeN` 指令的位置）、`disk_roots`（帳號磁碟的所有位置，不論這個帳號用不用，同樣一律不得分享；之後用 `set_disk_roots` 修改，見〈資料夾規則〉） |
| `DiskLocation` | `id`、`root`（位置的專用資料夾）、`profile`；`check()` 核對那裡還是這個位置（會阻塞） |
| `InstanceDir` | 帳號的檔案在哪裡：`InstanceDir::new(instances, id)` 是 `<instances>/<id>/`，`.at(location)` 只把 `vm()` 換成 `<root>/<id>/`，紀錄與金鑰不變；`check_location()` 是建立與開機之前的核對（會阻塞） |
| `Project` | `path`（daemon 已正規化的路徑，這裡只比對、不再解析）、`read_only`（這個帳號唯讀）、`identity`（`FolderIdentity`：inode 與建立時間，見〈共用資料夾〉） |
| `FolderIdentity` | `file_id`（inode）、`birth_ns`（建立時間，奈秒；沒有建立時間的卷宗為 0，只比 inode）；`FolderIdentity::of(path)` 給測試與工具用，daemon 用 `cm_platform::inspect_folder` |
| `ClaudeCodeState` | `version`（`claude --version` 的第一個字，讀到之後才有）、`pinned`（這次開機固定的版本，`None` 跟著最新版） |
| `InstallProgress` | `attempt`（第幾次嘗試）、`bytes`（這次嘗試 Linux 收到的位元組）、`bytes_per_second`（最近 5 秒的平均）、`retry_in`（等待下一次嘗試時才有）、`file`（`FileProgress { done, total }`：知道下載的完整大小時才有，見〈安裝 Claude Code〉與〈內附的 Debian 套件〉） |
| `Deps` | `hypervisor: Arc<dyn Hypervisor>`、`images: Arc<ImageCache>`、`paths: DataPaths`、`account: HostAccount`、`clock: Option<HostClockWatch>`、`packages: Option<OfflinePackages>`（App 內附的 Debian 套件；`None` 時從 Debian 下載） |
| `OfflinePackages` | `in_directory(dir)`（macOS：App 的 `Resources/linux-packages`，或開發版的 `target/linux-packages/<arch>`）、`from_files(&[(path, sha256)])`（Windows：簽章清單列出的檔案與它簽的雜湊）；兩者都只接受編進程式的鎖定清單裡的檔案（`PackagesError`） |
| `DataPaths` | `instances`（每個帳號一個 `<id>/`）、`conversations`（跨帳號對話池）、`mac_conversations`（Mac 的 `~/.claude/projects`） |
| `HostAccount` | Mac 帳號的名稱、uid、gid、home；`HostAccount::current()` 取得目前使用者 |
| `SessionRequest` | `cwd`、`command`（`Shell`／`Claude(args)`／`Exec(argv)`）、`pty`、`env` |
| `SessionHandle` | `id()`、`input()`（按鍵、視窗大小、EOF、訊號）、`recv()`（輸出、登入連結、結束狀態） |

與原始規劃不同的地方：

- `net()` 回傳 `Arc<NetStack>`：`NetStack` 不能複製，而且它要活得跟 runtime 一樣久。
- 多了 `activity()`、`hold()`、`host_resumed()`、`id()`，給 daemon 做釘選、顯示與測試。
- 對話共用的兩種模式用不同 key（`sessions`、`sessions-mac`），專案的 key 也包含唯讀設定（原因見〈共用資料夾〉）。
- VM 內關機用 `systemctl --no-block poweroff`：指令立刻回來，不會和連線中斷搶先後。
- Claude Code 的安裝程式以 exec 工作階段執行（不是 `sh -s`），才能在停滯時送 `signal KILL` 結束整個行程群組。
- 官方安裝指令外面加上 `bash -o pipefail`，下載失敗才不會被當成成功。
- `create` 最後會請後端檢查一次設定（`prepare`），通過才寫紀錄。
- daemon 整合時（M2）補上的 API：`set_resources`、`set_idle_limit`、`is_created`、`signed_in_account`，以及不需要 runtime 的 `check_exit_ip`／`check_exit_ip_with`（`ExitIpService` 可換成測試用的服務）。
- 測試替身放在 `cm_instance::testing`（`test-util` feature）：假的 `Hypervisor`＋行程內 SSH guest、假的已安裝基底映像、127.0.0.1 上的 SOCKS5（`MockSocks`），本 crate 與 daemon 的測試共用。`FakeVm::ask_dns(name)` 像 Linux 一樣向閘道的 DNS 查詢，測試藉此看出閘道經哪個代理（或沒有）連出。
- 代理改為可以沒有（2026-10-14 安全審查）：`InstanceSpec.proxy` 是 `Option`，新增 `clear_proxy()` 與 `InstanceError::NoProxy`。daemon 在帳號有代理之前就建立 runtime，不再需要 `127.0.0.1:9` 這種佔位代理（本機程序可能搶占那個 port 收到流量）。
- 實機端對端執行後補上（2026-10-14 下午）：`set_environment`、`install_progress()`、`InstanceSpec.protected_paths`、`Project.identity`、`ExitIpService.second_fallback_url`、`ExitIpError::ServiceUnavailable`、`InstanceError::InvalidTimezone`／`InvalidLocale`、`Rejection::Replaced`／`Unresponsive`。daemon 需要的對應見本文最後〈daemon 需要對應的項目〉。

## 帳號的檔案

```
instances/<id>/
  instance.json        帳號紀錄（create 最後才寫，存在 = 帳號完整）
  .creating            create 進行中才有
  vm/                  disk.img、seed.img、uefi-vars.fd、vm.lock、console.log、helper.log（`docs/vm.md`〈資料位置〉）
  keys/                client_ed25519（0600）、host_ed25519.pub
```

`vm/` 可以在資料資料夾以外的位置（`InstanceSpec.disk_location`，結構見 `docs/data-model.md`〈帳號磁碟的位置〉）：那時是 `<root>/<id>/`，檔名相同，其他項目仍在 `instances/<id>/`。

- 建立與每次開機之前先核對：`root` 在、只有使用者自己能存取，`location.json` 讀得懂，而且 `id` 與 `profile` 相同；已有 `instance.json` 的帳號，`disk.img` 與 `seed.img` 也要在。有一項不符就回 `DiskLocationMissing`，不建立任何東西，也不改用資料資料夾。沒有位置的帳號不核對。
- `set_disk_location(location)` 只換路徑、不搬檔案，而且只在停止時可以，否則回 `Busy`；正在匯出或停止後還在收尾時，等它結束；和現在的相同時什麼都不做。`check_disk_location()` 做同樣的核對，不開機。
- 搬移磁碟時先拿 `keep_stopped()`：`KeptStopped` 還在的時候，開機與建立一律回 `Busy`，包括開 Claude Desktop、瀏覽器或終端機時自己開的機；丟掉就恢復。Linux 不是停著、正在開機或正在建立時拿不到（`Busy`）。拿著時以它的 `set_disk_location` 換位置，一定成功。沒有這一步，停止之前就在等的那次開啟會在搬移途中把 Linux 開起來，繼續寫舊的磁碟。

`instance.json`（0600，寫暫存檔再改名）：

| 欄位 | 意義 |
|---|---|
| `format` | 目前是 `1`，其他值一律拒絕 |
| `base_image` | 磁碟是從哪個基底映像版本 clone 的。新帳號用新映像；既有磁碟永遠不換底，靠 apt 自行更新 |
| `guest_user` | VM 內的使用者（名稱、uid、gid、home），SSH 一律用這個名稱。新帳號取常見英文名字（`cm_vm::seed::names`，避開其他帳號已用的名字與主機帳號名稱），home 為 `/home/<名字>`；uid／gid 仍對應主機帳號，共用檔案的擁有者不變。較早建立的帳號沿用主機帳號的名稱與 home，不會改名；複製帳號沿用來源的使用者 |
| `first_boot_done` | cloud-init 已完整跑過一次；之後開機不再等它，也改用較短的開機期限 |

`create` 的步驟：

1. 狀態改為 `Creating`（只有 `Stopped`／`Failed` 才能建立）。
2. 取 `ImageCache::current()`；沒有基底映像就回 `NoBaseImage`。
3. 在 `spawn_blocking` 中：
   - 已有 `instance.json` → `AlreadyCreated`。
   - 帳號資料夾可以已經存在，也可以有別的東西（daemon 建立帳號時就建好資料夾；到 v0.1.62 為止的版本也把主機瀏覽器的資料放在裡面）。這裡只看自己的項目：`vm/`、`keys/`、`instance.json`、`.creating`。
   - 有 `.creating` 代表上次被中斷：只刪掉自己的項目重來。沒有 `.creating` 卻有自己的項目：回 `UnknownFiles`，**不碰任何檔案**；空的資料夾例外（還沒寫 `.creating` 就斷電），刪掉重來。讀不到、看不清有沒有的，回錯誤，不當作沒有。
   - 建立 0700 資料夾與 `.creating`，產生金鑰、clone 磁碟（APFS clonefile；磁碟在別的卷宗時改用稀疏複製）、寫 seed。
4. 本版新硬體設定（`presentation.chassisType` 有值）先以私有維護 VM 初始化新磁碟的 root／EFI UUID 與 GPT GUID，更新啟動設定，並確認檔案系統及分割區一致。維護 VM 沒有網路出口，只分享新磁碟目錄，停止並回收後才移除暫存檔（〈維護 VM 的資料夾〉）；舊 VM、還原與副本不走這條路。
5. `hypervisor.prepare()`（檢查設定與 helper 的協定版本）。
6. 寫 `instance.json`、刪 `.creating`。第 3 步之後任何失敗都會刪掉自己的項目，資料夾裡其他東西不動。

磁碟在別的位置時，建立任何檔案之前先核對位置，不符就回 `DiskLocationMissing`；位置裡只建立 `<root>/<id>` 這一層（0700），不補建上層資料夾。建立到一半位置不見了，或那裡的檔案刪不掉，就留著 `.creating`，下次 `create` 再清掉重來。`.creating` 的內容是這次建在哪個位置的 `id`（資料資料夾是空的）：帳號後來改到別的位置時，那裡同名的資料夾不是這次建的，不清也不覆蓋。位置裡的那一層一刪掉就清空內容，所以 `.creating` 沒刪成也一樣：之後出現的同名資料夾是另一台電腦的。

### 維護 VM 的資料夾

`create` 第 4 步與匯出帳號各用一台維護 VM，它自己的磁碟與金鑰也在 `instances/<uuid>/`，uuid 是新產生的，用完整個刪掉。裡面沒有 `instance.json` 與 `.creating`，多一個只有它才有的記號 `.worker`（0600）：

```json
{"format": 1, "worker": "<這個資料夾的 uuid>"}
```

- 記號在放進任何東西之前寫好，用它的程序一直鎖著；程序不論怎麼結束，系統都會放開。刪除時記號最後才刪，所以刪到一半中斷也還認得出來。只有剛好停在寫好記號之前，或刪掉記號之後，會留下一個幾乎空的資料夾：認不出來，就不刪。
- daemon 半路被結束時資料夾會留下來，每次幾 GB。`clear_worker_leftovers` 把它刪掉：daemon 每次啟動時在背景做，Linux 剛結束或 Windows 還沒放開檔案時最多等 30 秒；下次匯出或給新磁碟初始化之前再做一次，不等。刪不掉的留到下一次，不影響啟動、匯出與建立。
- 維護 VM 停了、資料夾卻一時刪不掉（例如 Windows 上別的程式還開著裡面的檔案）也留到下一次，記一筆是哪個資料夾：匯出與建立照常算完成；本來就失敗的，報的仍是原來的原因。
- 只刪完全符合的：名稱就是 uuid 的真資料夾；沒有 `instance.json`，也沒有 `.creating`；記號是一般檔案、讀得懂，寫的是這個資料夾；鎖沒有人拿著（另一個 daemon 正在用的不動）；裡面的 VM 已經結束。有一項不符或看不清就留著，所以帳號的資料夾一定不會動到。
- 到 v0.1.71 為止的版本沒有寫記號，那時留下的分不出來，不會自動刪。

## 狀態機

```
Creating ─▶ Stopped ─▶ Starting ─▶ Booting{WaitingForSsh → CloudInit（只有首次）→ Preparing} ─▶ Ready{provisioning}
                ▲                                                                                     │
                └──────────── Stopping ◀──────────────────────────────────────────────────────────────┘
Failed（可再啟動） ◀── 開機逾時、helper 或 QEMU 結束、主機金鑰不符、準備失敗
```

| 狀態 | 意義 |
|---|---|
| `Stopped(cause)` | `NotStarted`、`Requested`、`Idle`、`GuestPoweredOff` |
| `Starting` | 啟動 helper、接上網路閘道 |
| `Booting(phase)` | `WaitingForSsh`（Windows 韌體要整理變數區時改為 `TidyingFirmware`，見 `docs/vm.md`）、`CloudInit`、`Preparing` |
| `Ready{provisioning}` | `Pending`、`Running(System/Packages/ClaudeCode)`、`Done`、`Failed(訊息)`、`Unreleased(版本)`（固定的版本不存在，不重試） |
| `Failed(Failure)` | `kind`：`Launch`、`BootTimeout`、`HostKeyMismatch`、`Crashed`、`Guest`；附一行原因 |

### 誰可以改狀態

- `state` 是唯一的事實來源，每次變更都是原子的（`watch::Sender::send_if_modified`）。
- **`lifecycle` 鎖**：誰要「讓 VM 出現或消失」就要拿著它。
  - 開機 task 從頭拿到尾。
  - `stop` 與「VM 自己結束」的清理也要拿。
- **`boot` 鎖**：開始開機（`Stopped/Failed → Starting` 並存下取消 token）與停止（`→ Stopping` 並取消 token）都在這把鎖裡做，所以停止時不會有新的開機偷偷插進來。
- `KeptStopped` 在 `state` 的鎖裡立起記號，`Stopped/Failed` 要變成 `Starting` 或 `Creating` 時也在同一把鎖裡看它，所以兩邊不會同時成立。
- 開機的每個階段只在狀態仍是 `Starting/Booting` 時才前進；停止一旦把狀態改成 `Stopping`，開機就不會再蓋掉它。
- 開機、停止、建立與套用共用資料夾都在自己的 task 裡跑，呼叫端只是等結果：呼叫端放棄等待（Ctrl+C、IPC 斷線）時，狀態不會停在 `Stopping` 或 `Creating`，也不會留下套用一半的共用設定。

### `ensure_ready` 的語意

- `Ready` → 立刻成功。
- `Stopped`／`Failed` → 確認帳號已建立後開機，等結果。沒有代理時回 `NoProxy`，什麼都不啟動（helper、網卡都沒有）；磁碟正在搬移（有 `KeptStopped`）時回 `Busy`。
- `Starting`／`Booting` → 加入正在進行的開機，不會開第二次。
- `Stopping` → 等停止完成後再開機。
- 一旦看過開機，之後變成 `Failed` 就回 `StartFailed(failure)`，變成 `Stopped` 就回 `StoppedWhileStarting`，不會自己重試。
- 開機在獨立的 task 裡跑：呼叫端被取消（例如在 `claude1` 按 Ctrl+C）不影響開機。

## 開機流程

1. 在 `spawn_blocking` 中讀紀錄、SSH 金鑰；設定的磁碟比現在大時先擴大磁碟檔（`grow_disk`，Linux 開機時 growpart 會擴大檔案系統）；並把共用資料夾整理成 `ShareSet`（之後才開始計開機時間）。CPU 與記憶體取自目前的設定（`set_resources`）。這一步最多 30 秒：共用資料夾在失去回應的網路磁碟上時，`realpath` 可能卡住，逾時就是 `Failed(Launch)`。
2. 開機期限：首次（`first_boot_done = false`）180 秒，之後 60 秒；Windows 上韌體變數區快滿時 300 秒（`boot_limit.rs`，見 `docs/vm.md`）。逾時就強制關機並進入 `Failed(BootTimeout)`。
3. `hypervisor.launch(spec)`：VM 已設定、尚未開機。
4. 把網卡 fd 包成 `FrameLink::unix_datagram(fd, 1500)`，以 `LinkSpec::vm`（閘道 10.98.0.1/24，guest 10.98.0.2）接上這個帳號的 `NetStack`。
   - 閘道 MAC 由帳號 id 推導，與 guest 的 MAC 不同。
   - **一定在 `start` 之前接上**，所以 guest 的第一個 frame 就有人回應。
5. 開一個 monitor task 消化 helper 的事件，然後 `start()`。
6. `WaitingForSsh`：經管理通道連 VM 內的 sshd 並做 SSH 握手（每次握手上限 10 秒）。第一次通了就呼叫 `hypervisor.boot_succeeded`，刪掉搬移前的備份（`docs/vm.md`）。
   - 前 10 秒每 250 ms 重試，之後每秒一次。
   - 首次開機時，驗證被拒或主機金鑰不符都只代表 cloud-init 還沒把使用者與金鑰放好。
   - cloud-init 完成過之後，主機金鑰不符是致命錯誤：`Failed(HostKeyMismatch)`。
   - 相符以後先呼叫 `shares.admit_guest()`，再把這條連線交給別人用：Windows 上的 Linux 從這時起才看得到共用資料夾（`docs/vm.md`〈安全重點〉）。改新磁碟識別碼與匯出用的工作 VM 也一樣。
7. `CloudInit`（只有首次）：
   - 一個 root script 一邊 `tail -F /var/log/cloud-init-output.log`（每行變成 `InstanceEvent::Log`），一邊等 `cloud-init status --wait`。
   - 再讀 `cloud-init status --format=json`；應該是 `done`。不是時只發警告（附上第一個失敗模組），不讓開機失敗（佈建會再確認重要設定）。
   - 寫回 `first_boot_done = true`。
8. `Preparing`（每次）：
   - `ensure_assets`：VM 內輔助腳本版本不同才安裝（失敗是致命錯誤，沒有它工作階段開不了）。
   - 套用共用資料夾與掛載（失敗只發警告）。
   - 推送時鐘：`sudo -n sh -s` 執行 `date -u -s @<秒>.<奈秒>`（失敗只發警告）。
   - 套用時區與語系（見〈時區與語系〉；失敗只發警告）。首次開機要產生語系，約多 1 秒。
   - 只在 Windows：讓 Linux 的 git 對 `/mnt/cm-host/` 底下的儲存庫只比對檔案大小與修改時間（`shared_git`，見 `docs/vm.md`〈Windows：共用資料夾裡的 git〉；失敗只發警告）。首次佈建的 `Packages` 裝好 git 後再做一次。
   - 固定的 Claude Code 版本：取這次開機的設定、寫好或移除 `/etc/cm/claude-version`（見〈Claude Code 的版本〉）。
   - `test -f /var/lib/cm/provisioned` 決定 `Provisioning::Done` 或 `Pending`；固定了版本時再讀 `claude --version`，不是那個版本（或讀不到、上面那個檔沒寫好）也是 `Pending`。
   - 帳號沒有 Claude：上面兩項都不做，只看 `/var/lib/cm/provisioned-without-claude`（見〈沒有 Claude 的帳號〉）。
9. 進入 `Ready`；`Pending` 時自動開始佈建。

開機中任何一步都會同時等著 VM 的事件：VM 中途關機或當掉，開機立刻以 `Failed(Crashed)` 結束。

## 首次佈建

經 SSH 執行、每一步都冪等。成功後寫 `/var/lib/cm/provisioned`，之後開機直接是 `Done`。

| 步驟 | 身分 | 內容 |
|---|---|---|
| `System` | root | 補做 cloud-init `runcmd` 的效果（見 `docs/vm.md`）：使用者加入 gid 20 的群組、管理通道的 sshd 與 bridge、停用 `ssh.service`（先加上 `RuntimeDirectoryPreserve=yes`，停用後補回 `/run/sshd`）、IPv6 sysctl、重啟 timesyncd／resolved、`console=hvc0`。失敗只發警告 |
| `Packages` | root | 見〈內附的 Debian 套件〉：先把 apt 的來源改成只有二進位套件（不再抓 `deb-src` 索引）；git 與 ncurses-term 都已安裝就略過；否則用 App 內附的套件離線安裝（`--no-download`），不行才照舊經代理從 Debian 下載（`apt-get update` 與 `install -y --no-install-recommends git ncurses-term`） |
| `ClaudeCode` | 使用者 | 跟著最新版：已有可執行的 `~/.local/bin/claude` 就略過；否則執行官方安裝指令 `bash -o pipefail -c 'curl -fsSL https://claude.ai/install.sh \| bash'`，依下方〈安裝 Claude Code〉監看進度。固定了版本：先以 root 寫好 `/etc/cm/claude-version`，再裝那個版本（見〈Claude Code 的版本〉） |
| 驗證 | 使用者 | `~/.local/bin/claude --version` 要成功並印出版本；固定了版本時必須是那個版本 |
| 標記 | root | 寫 `/var/lib/cm/provisioned` |

帳號的 Google Chrome 不是佈建的步驟：標記寫好、狀態變成 `Done` 之後，才和之後的開機一樣在背景安裝（`guest_browser::spawn`），Claude 工作階段不等它，失敗只記警告（`docs/browser.md`）。

- 安裝指令依 2026-10-14 的官方文件（code.claude.com/docs/en/setup）確認。原生安裝會把啟動檔放在 `~/.local/bin/claude`，並在背景經代理自動更新。
- `Packages` 的離線安裝與從 Debian 下載各有 20 分鐘上限（光是等 apt-daily 與 dpkg 鎖就可能各 10 分鐘）；輸出每行（最多 2000 字元）都變成 `InstanceEvent::Log`，不寫進 tracing。
- 錯誤與警告裡引用的 guest 輸出只取結尾，去掉控制字元，最多 600 字元。
- 每次嘗試在任何 guest 指令之前先把狀態改成 `Running(System)`（這次開機的 `Preparing` 看到 `/var/lib/cm/provisioned` 時改成 `Running(ClaudeCode)`：只因固定的版本不同而再跑，略過 `System` 與 `Packages`，也不再寫標記）。嘗試結束在失敗時一律通知等待的人，即使和上一次一字不差（`settle_failed`）；所以等著重試一次的 `claude` 工作階段一定會收到結果，不會一直等。
- 失敗時狀態是 `Ready{Failed(原因)}`，shell 工作階段照常可用。之後在以下情況自動重試：
  - 代理健康度「變成」`Healthy`（例如代理恢復、換了代理）；在上一次嘗試進行中就恢復的也算。
  - 有 `claude` 工作階段要開：它會要求重試一次並等待；再失敗就回 `ProvisioningFailed`。
- 佈建期間（`Pending`／`Running`）不會閒置關機。

### 沒有 Claude 的帳號

`InstanceSpec.has_claude` 是 `false`（只有 Codex）。系統、套件、共用資料夾、Google Chrome 與 Codex 照舊；Claude 的一樣都不做：不裝它，不讀寫 `~/.claude*` 與桌面版的資料夾，不連 Anthropic 的網域。

- **佈建**只有 `System`、`Packages` 兩步，標記寫在 `/var/lib/cm/provisioned-without-claude`。`/var/lib/cm/provisioned` 永遠表示 Claude Code 也在，舊版 App 看到它才不會弄錯。
- **這台電腦上的對話**掛在 Linux 的 `~/.claude/projects`，所以一律不掛；帳號的設定照樣記著。
- **只對 Claude 做的事**，先過 `require_claude`：沒有就是 `InstanceError::NoClaude`（daemon 回 `provider_missing`）。背景自己做的（讀登入、修設定、更新桌面版）直接略過，不記警告。
- **加入 Claude**（`want_claude`）：執行中的 Linux 馬上接著跑 `ClaudeCode` 那一步，停著的下次開機才跑；上次沒裝成的，再叫一次會重試。
- **拿掉 Claude**（`remove_claude`，`claude_code/change.rs`）：Linux 要已經就緒。依序：
  1. 關掉桌面版的視窗，等正在進行的安裝讓出來。
  2. 結束 Claude Code 與桌面版所有的程式：先請它結束，三秒後強制。要一起刪的資料夾是連結的話，到這裡就停，檔案都沒動。
  3. 卸下這台電腦上的對話，拿掉固定的版本。
  4. 標記改名成 `provisioned-without-claude`，再刪 `~/.local/bin/claude` 與 `~/.local/share/claude`（`claude_code/remove.sh`，照官方文件〈Uninstall Claude Code〉）。啟動檔只認官方安裝的連結，使用者自己放的 `claude` 不動。連記錄一起刪時（`deletes_records`），再刪 `~/.claude`、`~/.claude.json*`、`~/.claude-desktop`、`~/.config/Claude` 與 `~/.config/Claude-3p`；裡面還掛著別的資料夾就不刪。
  5. 刪掉桌面版的 apt 來源與我們放的檔案，再問 `dpkg` 套件在不在。不在就到此為止，不等別的 `apt`（背景可能正在裝 Google Chrome）；在才排隊移除，最多等 90 秒；解壓縮到一半被停掉的，`apt` 不肯動它（連別的套件也裝不了），改用 `dpkg` 強制移除。這一步沒成只發警告：已經沒有人開得了它，之後加回 Claude 也會把它帶回來；沒移掉的那個少了來源，下次打開桌面版時算沒裝好，會把來源補回來再更新。

  前四步沒做完是 `InstanceError::ClaudeNotRemoved`；帳號那時仍然算有 Claude，daemon 叫 `want_claude` 把拿掉的裝回來。不刪的還有 `~/.local/state/claude`、`~/.cache/claude`（官方的步驟也沒有）與監看用的 hook（由監看自己收，`docs/monitoring.md`）。

### 內附的 Debian 套件

2026-10-22 在 Windows 實測：新帳號停在「安裝必要套件」17 分鐘。代理到 Debian 的 CDN 很慢，`apt-get update` 花了約 10 分鐘抓 17 MB 索引（其中約 11 MB 是用不到的 `deb-src` 原始碼索引，因為 Debian 雲端映像的 `debian.sources` 是 `Types: deb deb-src`），git 的 .deb 又以每秒約 12 KB 下載了 7 分鐘。現在：

- **套件**：git、ncurses-term，加上基底映像缺少的相依套件（只算 Depends／Pre-Depends，不裝 Recommends），兩個平台各 11 個：git、git-man、perl、perl-modules-5.40、libperl5.40、libgdbm-compat4t64、liberror-perl、libcurl3t64-gnutls、libngtcp2-16、libngtcp2-crypto-gnutls8、ncurses-term。arm64（macOS）19,388,124 bytes、amd64（Windows）19,814,444 bytes，另附各套件的 copyright 檔（約 0.4 MB）。
- **鎖定**：`scripts/linux-packages/{arm64,amd64}.json`，格式同 `scripts/windows/debian-guest-lock.json`（每個 .deb 的版本、檔名、網址、大小、SHA-256），另記基底映像（`debian-13-genericcloud-<arch>-20261021-2638`，帳號伺服器目前釘的版本）與三個索引（trixie、trixie-updates、trixie-security）的 InRelease／Packages 雜湊與簽章金鑰。`scripts/linux-packages/packages.py`：
  - `pin --arch <arch> [--image <版本>]`：下載三個 InRelease，以 Debian 的金鑰（主金鑰指紋寫死在 `resolve.py`）用 `gpgv` 驗證，依簽過的雜湊抓 `Packages.xz`（by-hash），讀映像資料夾的 `.json`（以 `SHA512SUMS` 驗證）取得映像已有的套件，算出相依閉包；每個套件取各 suite 中最新的版本（和 `apt-get install` 一樣）。
  - `fetch`／`verify`／`stage --output <資料夾>`：只依鎖定清單的大小與 SHA-256 收檔（`deb.debian.org` 沒有了就試 `snapshot.debian.org`），檢查 control 欄位與鎖定一致，留下每個套件的 copyright 檔（套件只有指向同源套件的文件連結時，必須依賴那個套件）；`stage` 以原子替換寫出「剛好這些檔案」的資料夾。
- **打包**：macOS 由 `just bundle` 的 `scripts/macos/stage-binaries.sh` 放進 `Contents/Resources/linux-packages/`（`tauri.bundle.conf.json` 的 resources，App 簽章涵蓋）；Windows 由 `scripts/windows/package.py` 放進執行環境的 `linux/setup-packages/`，並寫進 `linux/assets.json` 的 `setup_packages`，跟著整份清單簽章（見 `docs/windows/BUILD.md`）。
- **驗證**：鎖定清單編進程式（`include_str!`，依 guest 架構選一份），磁碟上的副本不會被信任。daemon 啟動時確認每個檔案存在、大小相符（Windows 另外要求簽章清單裡的雜湊等於鎖定的雜湊）；每次安裝前再整份讀進記憶體比對 SHA-256，Linux 裡 `sha256sum --strict -c` 再比一次。
- **送進 Linux**：不經 seed（seed 只在建立帳號時寫一次，Windows 的 seed 還有嚴格的遷移檢查），而是每次需要時以 SSH 把這些檔案打成一個未壓縮的 tar，從 stdin 交給 `sudo -n sh -c '<script>'`（`cm_guest::GuestClient::run_with_input`，輸入與輸出同時進行）。所以已建立、還沒裝好的帳號也受益。
- **離線安裝**（root script）：
  1. 先收下整個封存檔（之後 stdin 改成 `/dev/null`，沒有別的指令讀得到它），解開到 `/run/cm-packages.XXXXXX`，`sha256sum` 驗證、檔案數量必須剛好。
  2. 只等 `apt-daily-upgrade`（會動 dpkg 的那個）；`apt-daily` 只更新索引，離線安裝用不到，不等它。接著 `dpkg --configure -a`。
  3. 已安裝同版或更新版的套件略過；其餘以 apt 自己的檔名（epoch 的 `:` 寫成 `%3a`）複製到私有的 archives 資料夾（Windows 的 fuse3／sshfs 已證實 APT 3.0 需要這樣），再 `apt-get --no-download --no-remove --no-install-recommends install -y <檔案…>`，加上 `Acquire::Retries=0`、`APT::Get::allow-downgrades=false`、`allow-change-held-packages=false`、不寫 pkgcache。
  4. 相依套件標成自動安裝（`apt-mark auto`），git 與 ncurses-term 維持手動；最後確認兩者都是 `installed`。暫存資料夾一律刪除。
- **退回**：沒有內附套件、檔案不符，或離線安裝失敗（例如之後換了較新的基底映像，perl 需要的 `perl-base` 版本不同）時，發 `InstanceEvent::Warning`（附 apt 最後幾行）並照舊從 Debian 下載，所以不會因此無法啟動。走了哪一條路寫在 tracing（`git and ncurses-term are installed`，`source = bundled with the app` / `Debian through the proxy` / `already installed`）與 `InstanceEvent::Log`（`packages: …`）。
- **apt 來源**：每次 `Packages` 步驟一開始（任何 `apt-get update` 之前）以 root script 改寫 `/etc/apt/sources.list.d/*.sources`（deb822：`Types:` 拿掉 `deb-src`；只有 `deb-src` 的段落加上 `Enabled: no`）與 `sources.list`、`*.list`（`deb-src` 行加上 `# `）。只有內容不同才以暫存檔＋改名替換，保留權限與擁有者，再跑一次什麼都不變。退回 Debian 的路與使用者之後自己用 apt 都受益。
- **從 Debian 的進度**：`APT::Status-Fd=1` 讓 apt 輸出 `dlstatus:` 行；`apt-get update` 之後先以 `--print-uris` 算出 install 要下載的大小（`cm-download-size N`），install 期間 `InstallProgress.file` 是 `{ done: N × 百分比, total: N }`；update 期間沒有 `file`，只有收到的位元組與速度。

### 安裝 Claude Code

原本這一步有固定的 20 分鐘上限：網路慢時第一次嘗試做到一半就被中止，靠重試才成功。現在改看實際進度：

- **進度來源**：閘道上 VM 那張網卡（`vm` link）所有連線送進 VM 的位元組（`NetStack::flows()` 的 `bytes_down` 逐次相減累加）。只算 VM，不算同一個閘道上的其他連線；與安裝程式內部的檔案位置無關。每秒取樣一次。
- **停滯**：一次嘗試開始滿 3 分鐘後，若最近 3 分鐘收到的不到 5.6 MiB（平均每秒 32 KiB），就算停滯。
  - 為什麼是 3 分鐘：Linux 的 TCP 重傳間隔最多退到 120 秒，3 分鐘幾乎沒有資料的連線不會自己恢復；安裝程式在下載之外的工作（檢查碼、`claude install`）都只要幾秒。
  - 為什麼是每秒 32 KiB：安裝程式要下載約 180 MB 的執行檔，有時還會再由 `claude install` 下載一次（實測一次嘗試共 184 MB 或 348 MB），而第二次下載有它自己的 10 分鐘期限。這個速度光第一次就要 1.5 小時以上，實際上做不完；M2 實測卡住的那條連線一直維持每秒約 29 KB，同時新開的連線每秒 10 MB。所以「慢到做不完」也當成停滯，換一條新連線比較有機會。
- **中止**：安裝程式以 exec 工作階段執行（經 VM 內的 session 啟動腳本）。停滯時送 SSH `signal KILL`，sshd 對整個行程群組 `killpg`，curl、安裝程式、`claude install` 一起結束；10 秒內沒回報結束就直接關掉 channel。
- **重試**：停滯或安裝程式失敗（例如它自己的下載期限到了）都會重試：等 10 秒、20 秒、40 秒…最多 5 分鐘；最多 6 次，全部加起來最多 2 小時。都用完才是 `Provisioning::Failed`，之後的自動重試條件同上。
- 每次重試前發 `InstanceEvent::Warning`（例如 `installing Claude Code: the download stalled: 31.9 KiB/s on average over the last 3 minutes, below 32 KiB/s; trying again in 10 s`；安裝程式自己失敗時附上它最後幾行輸出）。
- **進度**：`install_progress()` 在安裝期間是 `Some(InstallProgress)`，每秒更新（有變才送），等待重試時帶 `retry_in`，結束（成功、失敗或 VM 停止）時回到 `None`。介面可以顯示「正在下載 Claude Code：42 MB，1.2 MB/s」。
- **檔案大小**：每次嘗試同時在 Linux 裡以使用者身分跑一個小 script（`install_watch.rs`）：和安裝程式一樣讀 `downloads.claude.ai/claude-code-releases/latest` 與該版本的 `manifest.zst.json`／`manifest.json`，取得這個平台要下載的檔案大小（2.1.308 的 `claude.zst` 約 102 MB），之後每秒回報 `~/.claude/downloads/claude-<版本>-linux-<arch>[.zst]` 目前的大小。`InstallProgress.file` 因此有 `done`／`total`；下載完成後（安裝程式解壓並刪檔）維持「已完成」到這次嘗試結束，等待重試時保留上一次嘗試到達的位置。版本對不上、沒有網路或安裝程式改了做法時就沒有 `file`，其他照舊。關掉這個 channel 即結束它。
- 佈建狀態本身不變：仍是 `Running(ClaudeCode)`，進度另外放在 `install_progress()`，所以 daemon 現有的對應不受影響。

### Claude Code 的版本

擁有者 2026-11-26 決定：預設是最新版（原本的行為，Claude Code 自己更新）；新增帳號時可以指定一個版本，之後在帳號設定改成別的版本或最新版。只收 2.1.325 以上（App 的對話需要它），格式與下限由 `cm_model::ClaudeVersion` 檢查，daemon 為準。

- **官方安裝程式**（2026-11-26 讀過 `https://claude.ai/install.sh`，轉到 `downloads.claude.ai/claude-code-releases/bootstrap.sh`）：第一個參數可以是 `stable`、`latest` 或 `x.y.z[-後綴]`。它一律先下載 `latest` 版的執行檔（有 `zstd` 時下載 `claude.zst`，否則原始檔；存成 `~/.claude/downloads/claude-<版本>-<平台>`，驗 manifest 的 SHA-256，裝完就刪、不重用），再以 `claude install <參數>` 讓那個執行檔裝上要的版本，所以指定版本時會下載兩次。不存在的版本它不先檢查，要到 `claude install` 才失敗；下載伺服器對不存在的版本的 `<版本>/manifest.json` 回 404（存在的回 manifest）。
- **怎麼裝**（`claude_code/install-pinned.sh`，使用者身分、經 session 啟動腳本，停滯偵測與重試同〈安裝 Claude Code〉；下載進度的檔案大小看那個版本的 manifest，`install_watch::watch_script`）：
  1. `claude --version` 已經是那個版本：什麼都不做。
  2. 先問 `downloads.claude.ai/claude-code-releases/<版本>/manifest.json` 的狀態碼。404 時再問同一處的 `latest`：回的是格式正確的版本、而且要的版本比它新，才以結束碼 79 結束（不存在），什麼都不動；`latest` 讀不到、格式不對，或要的版本不比它新（例如代理或攔截頁回 404），都算一般的失敗、照規則重試。沒有回答（沒網路、逾時）也不算不存在。
  3. 照官方安裝程式的做法，只是版本固定：依 `uname -m`（與 musl）決定平台，讀那個版本的 manifest 取得檢查碼與大小；有 `zstd` 時下載 `claude.zst`（`manifest.zst.json` 的檢查碼）並解壓，否則下載原始檔；`sha256sum` 必須和 manifest 一致，不一致就刪掉、算失敗。檔案放在 `~/.claude/downloads/claude-<版本>-<平台>`（和官方安裝程式同一處），裝完就刪。
  4. 以那個版本自己的 `claude install <版本>` 裝上（和官方安裝程式以最新版的執行檔執行 `claude install` 一樣）。
  - 下載中斷：下載以 `curl -C -` 續傳，被停滯偵測中止（SIGKILL）或斷線時，下一次嘗試從斷的地方接著下載（檢查碼照樣核對；整檔不符就刪掉重下）；已核對過的執行檔在 `claude install` 失敗時也留給下一次。每次開始先刪掉 `~/.claude/downloads` 裡其他版本的 `claude-*-linux-*`；解壓用的暫存檔在結束、HUP、TERM 時由 `trap` 刪掉。帳號改回最新版時，就緒後背景以使用者身分清掉 `claude-[0-9]*-linux-*`（`CLEAR_DOWNLOADS_SCRIPT`）。
  - 每個 `curl` 都加 `--proto =https --proto-redir =https`（包括最新版用的官方安裝指令與下載進度的 script）。
  - 沒有驗 `manifest.json.sig`：官方文件的簽章金鑰指紋是 31DD DE24 DDFA B679 F42D 7BD2 BAA9 29FF 1A7E CACE，但 Debian 13 映像沒有 `gpgv`（2026-11-27 在拋棄式 VM 查過：未安裝；apt 自己改用 Sequoia 的 `sqv` 1.3.0）。目前只靠 HTTPS 與 manifest 的 SHA-256。
  - 原生安裝留著的版本（`~/.local/share/claude/versions/<版本>`，它保留目前的與最新的兩個）檢查碼和 manifest 一致時，不下載，直接 `ln -sfn` 把 `~/.local/bin/claude` 指過去（官方文件〈Restore the managed launcher〉的做法），再以 `claude --version` 確認。原因（2026-11-26 實測）：那個版本已經在 `versions/` 時，`claude install <版本>` 印出「successfully installed, Version: 2.1.325」，啟動檔卻仍指著原本的 2.1.329。`claude install` 之後版本仍不對時也照這樣補一次，都不行才算失敗。
  - 為什麼不用 `curl … | bash -s <版本>` 或 `claude install <版本>`：兩者都經 Claude Code 自己下載要的版本，它有自己的 10 分鐘期限；2026-11-26 在拋棄式 VM 上（代理每秒約 30–100 KB），`claude install 2.1.325` 每次都以「Download timed out: exceeded the total deadline」失敗、永遠裝不上。官方安裝程式另外還要先下載一次最新版（同樣大小）。自己下載沒有期限，慢的時候由我們的停滯偵測處理。
  - 結束碼 79 → `InstanceError::ClaudeVersionUnreleased(版本)`，不重試；佈建狀態是 `Unreleased(版本)`，這次開機不再嘗試（代理恢復、`claude` 工作階段都不會觸發），`claude` 工作階段直接回這個錯誤。shell 照常可用，已裝的版本不變。
  - 裝完以 `claude --version` 驗證必須是那個版本，否則算一般的失敗。
- **每次開機都核對**：`Preparing` 取這次開機的設定（`claude_code::begin_boot`，之後的修改留到下一次開機），固定了版本就讀 `claude --version`（使用者身分，最多 40 秒）。不是那個版本（例如有人在 shell 執行了 `claude update`）就以 `Pending` 進入佈建，只跑 `ClaudeCode` 步驟換回來；是的話直接 `Done`，不下載。跟著最新版時不在 `Preparing` 讀版本，就緒後才在背景讀一次給介面看。
- **關掉自動更新**：Claude Code 的官方開關是環境變數 `DISABLE_AUTOUPDATER=1`（只停背景更新，`claude update`／`claude install` 照樣能用；`DISABLE_UPDATES` 會連這些也擋掉，我們自己切換版本要用 `claude install`，所以不用它）。固定版本時 root 寫兩個地方，改回最新版時都拿掉：
  - `/etc/cm/claude-version`（`cm_guest::assets::CLAUDE_PIN`，內容是版本，0644）：session 啟動腳本（daemon 開的每個工作階段：App 的對話與終端機分頁、`claudeN`／`cm shell`、協作任務、桌面版的 `cm-desktop-session`）與 `/etc/profile.d/cm.sh` 看到它就 `export DISABLE_AUTOUPDATER=1`（輔助腳本 v22）；沒有它時，啟動腳本拿掉從 SSH 連線帶來、`/etc/environment` 已經不再寫的 `DISABLE_AUTOUPDATER=1`（v23）：PAM 只在連線開始時讀一次，daemon 的連線在 `Preparing` 改檔之前就連上，改回最新版的那次開機不這樣做的話整個開機都還關著自動更新（2026-11-27 實機看到）。
  - `/etc/environment` 裡 Claude Manager 的一行（註解 `# Claude Manager: this account is held to one Claude Code release` 後面接 `DISABLE_AUTOUPDATER=1`）：映像的 sshd 是 `UsePAM yes`、`/etc/pam.d/sshd` 有 `session required pam_env.so`（2026-11-27 在拋棄式 VM 查過；管理用的 sshd 用預設的 `/etc/ssh/sshd_config`），所以每個 SSH 工作階段都有它，包括不經啟動腳本、也不是 sh／bash 登入 shell 的：這台電腦的 `ssh <帳號> '指令'`、zsh／fish 使用者、編輯器的遠端連線。pam_env 每個工作階段開始時讀檔，不必重新載入 sshd。只改那兩行（之前、之後的其他行不動，使用者自己寫的同一行也不動），內容不同才以暫存檔替換。
  - 不寫 `~/.claude/settings.json`，也不寫 Claude Code 的 managed settings（`docs/organizations.md`）。
  - 每次開機的 `Preparing` 寫好或移除這個檔（只改不同的部分）；佈建的 `ClaudeCode` 步驟在安裝之前再寫一次，所以 Claude Code 第一次執行時就不會自己更新。改回最新版時移除，之後開的工作階段 Claude Code 會自己更新；不另外下載。
  - 桌面版的 Code 分頁用的是 Claude Desktop 自己下載的 Claude Code（`~/.config/Claude/claude-code/<版本>/claude`），版本由 Claude Desktop 決定，不受這裡固定的版本影響；`DISABLE_AUTOUPDATER` 會隨桌面版工作階段的環境傳下去（Code 分頁的 CLI 會不會讀到同 R1，未實測）。
- **實測**（2026-11-26，`e2e claude-version`，拋棄式帳號、dev 代理每秒約 20–100 KB、最新版是 2.1.332）：固定 2.1.325 時裝上的正是 2.1.325（從已裝的 2.1.332 換過去 633 秒，只下載一次；`claude install 2.1.325` 由 2.1.325 自己執行時不再下載），`/etc/cm/claude-version` 是 2.1.325，一般工作階段與登入 shell 都有 `DISABLE_AUTOUPDATER=1`，`claude doctor` 寫「Auto-updates: disabled (set by env: DISABLE_AUTOUPDATER)」；再開機版本相同時不安裝；下次開機換成 2.1.329（停滯重試兩次後成功）；改回最新版後檔案與變數都沒了、`claude doctor` 是「Auto-updates: enabled」、沒有安裝；`2.1.99999` 開機後 2.7 秒就是 `Unreleased`，已裝的版本不變。共 16 項通過。改成先做不必下載的檢查、最後才換版本後再跑一次（固定 2.1.329、最後換到 `versions/` 裡留著的 2.1.325）：換版本只花 2.2 秒、沒有下載，16 項通過。
- **切換失敗**：已經裝著別的版本、要換成固定的版本卻失敗時（下載停了、`claude install` 沒換過去…），佈建狀態是 `SwitchFailed { version, message }`（原本的版本還在），重試規則同 `Failed`；`claude` 工作階段重試一次後回 `ClaudeVersionSwitchFailed`。daemon 給的是 `claude_version_switch_failed`，不是「還沒安裝」的 `claude_not_installed`。
- **改設定**：`set_claude_version` 只改設定，下一次開機套用（同 `set_resources`）。`needs_restart()` 說這次開機取走的和現在的設定是否不同：CPU、記憶體、磁碟大小與機器身分在讀帳號檔案時取，Claude Code 的版本到 `Preparing` 才取，都在開機開始時清掉；還沒取走的直接用新的設定，不算不同。daemon 在設定改變時和開機完成時各問一次，不同才標 `pendingRestart`。`claude_code()` 回報這次開機的 `ClaudeCodeState`：`pinned` 是開機時取的設定，`version` 在 `Preparing`（固定時）、佈建驗證或就緒後的背景讀取時更新。

## 時區與語系

- `set_environment(timezone, locale)`：先在 Mac 端檢查格式（時區：IANA 名稱，`[A-Za-z0-9_+-]` 組成、以 `/` 分段、最長 64；語系：`C.UTF-8` 或 `ll[_CC].UTF-8`，與 daemon 的規則相同），不合格回 `InvalidTimezone`／`InvalidLocale`，不碰 Linux。
- 設定存進 runtime；Linux 執行中（已有 SSH）就立刻以 root script 套用，否則下次開機的 `Preparing` 套用。每次開機都會套用目前的設定，所以 Linux 停止時或 daemon 重啟後的修改也會生效。
- script 只改不同的部分（冪等），兩個值都經過驗證並以單引號跳脫：
  1. `/usr/share/zoneinfo/<時區>` 不存在 → 結束碼 3（回 `InvalidTimezone`）。
  2. `timedatectl show --property=Timezone --value` 不同才 `timedatectl set-timezone`。它要靠 D-Bus，剛開機或電腦很忙時可能沒有回應，所以之後 `/etc/localtime` 沒有指到這個時區的話就直接改它。有 `/etc/timezone` 時一併更新。
  3. 語系不是 `C.UTF-8` 且 `locale -a` 沒有它：`/usr/share/i18n/SUPPORTED` 沒有這一行 → 結束碼 4（回 `InvalidLocale`）；否則把 `<語系> UTF-8` 加進 `/etc/locale.gen` 再 `locale-gen`。寫進 `locale.gen` 也讓之後 glibc 更新重新產生時不會漏掉它。
  4. `/etc/locale.conf` 的 `LANG` 不同才 `localectl set-locale LANG=<語系>`（Debian 的 `/etc/default/locale` 是指向它的 symlink）。
- `has_timezone()`：這次開機的 Linux 是不是已經用設定的時區。script 成功就是；失敗時另外問 Linux `/etc/localtime` 指到哪裡，因為時區在前、語系在後，可能只有語系沒設上。開機不會因為時區失敗，由 daemon 決定要不要開放帳號（[proxies.md](proxies.md)〈啟動時〉）。
- 這些都寫在 Linux 自己的磁碟上，重開機不會變；之後開新的工作階段就看得到新的 `LANG`。
- cloud-init 不再設定語系（`locale: false`，見 `docs/vm.md`）：Debian 的 `locale-gen` 不理會參數，只產生 `/etc/locale.gen` 啟用的語系（映像預設一個都沒有），所以 cloud-init 設 `en_US.UTF-8` 一定失敗。時區仍由 cloud-init 在首次開機設定，之後由這裡維持。

## Linux 自己的背景工作（`upkeep.rs`）

每次開機在 Linux 就緒後，和佈建並行、以 root 跑一次（不擋開機與工作階段，失敗只記警告），只改不同的部分，並印出改了什麼（log `quieted Linux's own background work`）：

- 不自動更新套件（2026-11-19 擁有者決定）：`unattended-upgrades.service`（一直待在記憶體裡、約 20 MB 的 Python 程式）、`apt-daily.timer`（每天兩次更新套件清單）、`apt-daily-upgrade.timer`（每天自動安裝安全性更新）有開就 `systemctl disable --now`；`/etc/apt/apt.conf.d/99-cm-periodic` 把 `APT::Periodic::Update-Package-Lists` 與 `Unattended-Upgrade` 設成 0，套件升級把計時器又打開時也不會跑。代價：Linux 的 Debian 套件不再自動拿到安全性修補，要使用者自己 `apt upgrade`；Claude Code 自己的更新不受影響。每次開機都檢查，因為套件升級可能把它們打開。
- 小的 journal：`/etc/systemd/journald.conf.d/50-cm.conf`（`cm_vm::seed::JOURNALD_DROP_IN`）是 `SystemMaxUse=50M`、`SystemMaxFileSize=8M`、`RuntimeMaxUse=8M`、`MaxLevelStore=info`（原本 `SystemMaxUse=200M`）。內容不同才寫入、重啟 `systemd-journald` 並 `journalctl --vacuum-size=50M`；新帳號的 seed 已經寫好同樣的內容，所以不會重啟。
- 實測（2026-11-19，拋棄式帳號）：既有帳號開機後約 1.5 秒套用完成，Linux 的程式記憶體（AnonPages）31.8 → 23.1 MB，常駐的更新小幫手不見了；再開機一次沒有任何變更、journald 沒有重啟；新建立的帳號只關掉更新，journal 不必重啟。

## 本機 SSH 金鑰

`set_local_ssh_keys(&keys)` 決定這台電腦的 `ssh` 可以用哪些公鑰登入 Linux 使用者（`crates/cm-instance/src/local_ssh_keys/`；daemon 怎麼用見 `docs/protocol.md`「本機 SSH 連線」）。

- 受管理的行：`~/.ssh/authorized_keys` 裡剛好是「`ssh-ed25519 <base64> cm-local-access`」的行。呼叫後這種行恰好是 `keys`（去掉重複）；空清單就是全部移除，重複呼叫不會再改變檔案。
- 其他每一行（包括 cloud-init 寫入、daemon 自己登入用的那把）位元組與位置都不動；已存在的受管理行留在原位，新增的加在最後。
- 每把金鑰是一行 `ssh-ed25519 <base64>`，後面的註解會換成 `cm-local-access`。換行與控制字元、`authorized_keys` 選項、其他金鑰類型、超過 512 bytes 的行、超過 16 把（`MAX_LOCAL_SSH_KEYS`），都在送進 Linux 之前拒絕（`LocalSshKeysError::InvalidKey`／`TooManyKeys`）。
- 以 Linux 使用者身分執行內建的 Python 腳本（`python3 -I`，經帳號既有的 SSH 連線，不經 sudo），建立的 `~/.ssh`（0700）與檔案（0600）都屬於該使用者：
  - 不跟隨符號連結（`O_NOFOLLOW`、`*at` 操作），只讀寫一般檔案，上限 256 KiB。
  - 先寫暫存檔、`fsync`，再以 `rename` 取代，保留原檔權限。
  - 取代後重讀一次：不屬於我們的行少了任何一行，或受管理的行不是要求的那些，就把舊檔放回去並回 `LocalSshKeysError::Reverted`。寫壞這個檔案會讓 daemon 自己也連不進去。
  - `~/.ssh` 是連結或不是資料夾（`folder`）、資料夾或檔案屬於其他使用者（`owner`）、檔案是連結（`link`）、不是一般檔案（`special`）、太大（`size`）時不改，回 `LocalSshKeysError::Unsupported { reason }`。
- 只在 Linux 就緒時執行，否則回 `NotRunning`，不會開機。一旦開始就會做完，即使呼叫端放棄；執行期間算一個 hold，結束就釋放。
- **同一個帳號不可同時呼叫兩次**：腳本沒有跨呼叫的鎖，由呼叫端排隊（daemon 依帳號序列化）。
- `recorded_ssh_identity(instances/<id>)` 讀帳號資料夾裡的紀錄，不啟動任何東西：`user`（`instance.json` 的 Linux 使用者名稱，只接受 seed 會產生的名稱）與 `host_key`（`keys/host_ed25519.pub`，去掉註解）。資料夾或檔案是連結、主機金鑰不是單獨一把 ed25519 時回錯誤；Linux 還沒建立時回 `None`。會阻塞。
- 測試替身：行程內的假 guest 認得這支腳本（以 `cm-local-access` 辨識，經 sudo 送來就失敗），把收到的金鑰記在 `GuestOs.local_ssh_keys`。

## 停止

`stop(StopMode::Graceful)`：

1. 狀態改為 `Stopping`，取消進行中的開機。
2. 取消這台 VM 的背景工作（佈建）。
3. 有 SSH 時以 root 執行 `systemctl --no-block poweroff`，最多等 15 秒。
4. 還沒停：ACPI 關機要求（`request_stop`），最多等 10 秒。
5. 一律呼叫 `force_stop` 回收 helper；5 秒內沒完成就丟掉控制權（控制 socket 關閉，helper 隨即停 QEMU）。
6. 拆掉網路閘道的連結，狀態改為 `Stopped(cause)`。

- 第 3 步的要求本身最多等 5 秒（開 channel、sudo、systemctl），ACPI 要求本身最多 10 秒（cm-vm 的期限），所以整個正常停止最多約 45 秒；正常情況是 2–3.5 秒。
- `StopMode::Force` 跳過第 3、4 步；正常停止進行中再收到 `Force`，會立刻中斷第 3、4 步，直接進第 5 步。
- 停止已停止的帳號什麼也不做；停止 `Failed` 的帳號會變成 `Stopped(Requested)`。

VM 自己結束時（monitor 收到事件）：

| 事件 | 結果 |
|---|---|
| `GuestStopped`（VM 內關機） | `Stopped(GuestPoweredOff)` |
| `Crashed`（helper 結束、QEMU 異常結束、控制通道斷線） | `Failed(Crashed)` |

- 清理時同樣拿 `lifecycle` 鎖，並以 generation 確認是同一台 VM；若停止或失敗的開機已在處理就什麼都不做。
- 清理期間狀態先改成 `Stopping`，網路閘道的連結一定拆掉。

**丟掉 `InstanceRuntime`**（等同 daemon 當掉）：同步取消所有 task、關閉 helper 的控制 socket 與網路連結，不等待。helper 收到 EOF 立刻 SIGKILL QEMU 並結束。
- 正在停止、清理或開機失敗收尾中的 VM 也一樣：這些流程都同時等著 runtime 的 shutdown，一收到就放棄等待、立刻丟掉控制權。
- 開機 task 把 VM 存進 slot 之後會再檢查一次 shutdown，避免 runtime 剛好在那一瞬間被丟掉而漏殺。

## 搬移帳號的磁碟

搬移由 daemon 進行，這裡說的是帳號在這段期間的樣子。步驟、中斷後怎麼收拾與什麼可以刪見 `docs/data-model.md`〈`disk_locations` 與 `disk_moves`〉，怎麼複製與比對見 `docs/vm.md`〈搬到另一個位置〉，請求與事件見 `docs/protocol.md`〈搬移帳號的磁碟〉。

- **正在搬移**：帳號停著才能開始，否則回 `busy`。從排隊到結束，daemon 給用戶端看的狀態一直是 `moving`；這段期間啟動、開新對話、接續對話、刪除、匯出、改磁碟大小與再搬一次都回 `disk_move_in_progress`，改名、更換代理照常可以。對話不管從 App、手機或插件開都當場拒絕，什麼都沒開始，寫好的第一句話還在對方手上。
- **試啟動**：切換以後，daemon 從新的位置啟動一次，到能用就停下。狀態仍然是 `moving`（階段 `confirming`），不會變成 `starting` 或 `running`。
- **誰都開不了 Linux**：輪到這個帳號、還沒看它的檔案以前就拿 `keep_stopped()`，切換完、位置也換好以後才放開，接著試啟動；搬回原位置從頭拿到尾。daemon 的狀態只擋得住使用者的啟動，擋不住停止以前就在開的 Claude Desktop 或終端機。拿不到（Linux 其實還在跑）就不搬，回 `busy`。
- **舊的什麼時候刪**：Linux 從新的位置啟動成功過以後。這由帳號自己的啟動流程寫進資料庫（`confirming` → `removing_old`），寫不進去就算這次啟動失敗；所以只要用過新位置的 Linux，就不會再被帶回舊的那份。試啟動沒有成功時舊的留著，帳號下次啟動成功後自動刪除。搬移以後被另一台電腦用過的不刪，見 `docs/data-model.md`。
- **搬回原位置**：只在 `confirming`、帳號停著時可以。先核對舊的那份還在、檔案齊全，拿掉它的標記，在一個交易裡切回，再刪掉新的那份。中斷在任何一處，帳號要不是還在新的位置（兩份都在），就是已經在原位置，剩下的那份之後照紀錄或標記認出來刪掉。
- **現在就刪舊的**：由使用者決定，不必等啟動成功，之後不能再搬回。先核對新的那份看得到、檔案齊全，記下 `removing_old`，再刪。舊的那份搬移以後被寫過就不刪，回 `internal`，這時還沒啟動過的帳號仍然可以搬回。
- **不在整個搬移裡拿著帳號更新鎖**（`instance_update_lock`）：複製 60 GB 要幾分鐘到幾十分鐘，一直拿著它，改名、更換代理、刪除都會卡住不回應。啟動與刪除改由「正在搬移」的狀態擋住，鎖只在切換、切回與清掉舊的這幾個短步驟裡拿。
- **測試**：`cargo test -p cm-daemon --features fake --test disk_move`（macOS 與 Linux）。真的 daemon 配模擬 hypervisor，把一個帳號的磁碟在資料資料夾與兩個模擬的外接磁碟之間搬，每一步之後核對帳號的磁碟和 Linux 寫進去的逐位元組相同、不能刪的都還在：在每一步停下 daemon 再啟動、寫不進磁碟或資料庫、斷電讓切換或改名消失、拔掉或換掉磁碟、複製時檔案被改、目的地已有別人的資料夾、取消、搬回、搬移中的其他請求、刪除帳號，以及固定種子的隨機順序。

## 工作階段

- `open_session` 一開始就算一個使用者工作階段（`ActivityGuard`），所以「開機中」也不會被閒置計時器關掉。
- 接著 `ensure_ready`；`Claude(args)` 再等佈建完成，然後以 `claude args…` 執行（`session` 啟動腳本已把 `~/.local/bin` 放在 PATH 最前面）。
- 實際的工作階段、OSC token、登入連結驗證、剪貼簿寫入（OSC 52）的挑出都由 `cm-guest` 處理。`SessionHandle::recv()` 收到 `OpenUrl` 時，也會發一個 `InstanceEvent::OpenUrl{session, url}`，log 只記主機名稱；`Clipboard` 原樣交給 daemon 決定去向。
- 收到 `Exit` 或丟掉 handle 時，工作階段就不再計入活動。
- SSH 連線斷了（例如 sshd 重啟）會在下一次需要時重連一次。
- 內部的 SSH 工作（掛載、時鐘、佈建）不算使用者工作階段。
- `open_service(argv)`：daemon 自己的程式（`cm-mcp hub`、`attach`、`write-config`，見 `docs/mcp.md`）。Linux 不是 `Ready` 就回 `NotRunning`，不會開機、不等佈建、不算活動，所以不會讓閒置的帳號一直開著；cwd 固定是 Linux 的 `/`（不經 Windows 的路徑對應）。
- 對話查詢 helper 也是這裡自己開的服務工作階段（沒有終端機、不算活動），每次開機最多一個，見〈閒置時的 CPU〉。
- `cm_instance::guest_path(host)`／`host_path(guest)`：主機路徑與 Linux 路徑的對應（Mac 上相同；Windows 是 `/mnt/cm-host/<磁碟>/…`）。`host_path` 拒絕含 `.`、`..`、空段落或控制字元的路徑。

## 閒置自動關機

- 有設定上限時啟用（`InstanceSpec.idle_minutes` 是初始值，`set_idle_limit` 隨時修改，`None` 或 0 為不停止）：`Ready` 且佈建是 `Done`／`Failed`、沒有使用者工作階段、沒有 hold，連續達到上限就 `stop(Graceful)`，原因 `Idle`。
- 任何狀態、活動或上限的變化都會重新計時。真正停止前會在 `boot` 鎖裡再確認一次「仍然閒置」。
- 計時用 Tokio 的單調時鐘：Mac 睡眠時它不前進，所以睡眠不算閒置時間。

## 用量讀數

給 daemon 的 `instance.usage`（`docs/protocol.md`〈帳號的用量〉）。兩者都只在 `Ready` 時回答（否則 `NotRunning`），不開機、不是工作階段也不 hold，所以不算活動；沒人問就什麼都不做。

- `machine_usage()`：經 `VmControl::usage` 取得 VM 在這台電腦上的程序與根磁碟的讀寫計數，加上這次開機的 CPU 數與記憶體。
  - macOS：VM helper（daemon 啟動的子程序）與它啟動的 `qemu-system-*`，第一次被問時才找、之後留著；磁碟計數是 QMP `query-blockstats` 裡 `device` 為 `root` 的那一筆。
  - Windows：runtime service 回報的 QEMU；`query-blockstats` 經服務的 QMP 允許清單（`QmpCommand::QueryBlockstats`，唯讀、沒有參數）。
  - 每個程序的處理器時間與記憶體由 daemon 用 `cm_platform::process_usage` 讀，每次都先確認還是同一個程序（pid、啟動時間、程式）：macOS 是 `proc_pid_rusage`（`ri_user_time + ri_system_time`，Apple Silicon 上以 `mach_timebase_info` 換算成時間；`ri_phys_footprint`，活動監視器的「記憶體」），Windows 是 `GetProcessTimes` 與 `PrivateWorkingSetSize`（工作管理員的「記憶體」；Windows 不給時改用工作集），只需要服務在 QEMU 上授予的 `PROCESS_QUERY_LIMITED_INFORMATION`。
  - QEMU 第一次拒絕給磁碟計數時，只在 debug 記一次，這次開機之後不再問。QEMU 自己的錯誤回覆不會讓 QMP 通道失效，停止流程照常。
- `linux_usage(period)`：一個 `sh -s` 讀 `/proc/stat` 的第一行、`/proc/loadavg`（一分鐘負載，沒讀到算 0）與 `/proc/meminfo` 的 `MemTotal`、`MemAvailable`、`Active(file)`、`Inactive(file)`。輸出當成不可信資料：最多 4 KiB、前 16 行、只收純數字，算不起來就當沒有回答。每個帳號每 `period` 最多問一次（不論有沒有回答），同時的呼叫等同一次的結果；5 秒沒回答就沿用上一次，`read_at` 是 Linux 回答那一次的時間；換一次開機就重新開始。

## Linux 釋放的記憶體

Linux 用過又釋放的記憶體由 virtio-balloon 的 free page reporting 交還給主機（Proxmox 的做法）。Linux 會把連續的空頁（macOS 從 16 KiB 起，Windows 從 128 KiB 起）回報給 QEMU，QEMU 再請主機收回；氣球本身從不充氣，App 也不設定目標大小。帳號的 RAM 設定因此只是上限：Linux 用多少、主機就付多少，另外靠下面三件事把「用過沒還」的部分拿回來：安靜時收回 page cache、macOS 上使用中也收回冷的 page cache、整理零碎的空頁。

- 裝置：`virtio-balloon-pci,free-page-reporting=on`，一律放在最後一個 `-device`，既有 VM 的其他裝置 PCI 位置不變；不隨硬體呈現變化，和管理通道、共用資料夾一樣是每台 VM 都相同的基礎裝置（見 `docs/vm.md`〈硬體指紋〉）。沒有寫入磁碟或 UEFI 變數的狀態，所以既有帳號下次開機直接帶上，備份、還原、帳號副本與磁碟身分都不受影響；VM 不做 QEMU 快照或遷移。
- Linux 端：Debian cloud kernel 6.12 有 `CONFIG_PAGE_REPORTING=y`、`CONFIG_VIRTIO_BALLOON=m`，裝置出現時 udev 自動載入模組。客體若要求非零的 poison 值，QEMU 不收回（上游行為）。
- 回報粒度（`HypervisorCaps::reporting_order`，由 `free_page_reporting::set_reporting_order` 寫進 Linux）：核心預設只回報 2 MiB（pageblock）以上的空區塊，夾在快取檔案與核心物件之間的空頁永遠還不回去。每次開機把 `/sys/module/page_reporting/parameters/page_reporting_order` 改成平台的值；這是執行期狀態，不寫進客體的磁碟。
  - macOS 是 2（16 KiB，Mac 的一頁，再小就還不了）。Windows 是 5（128 KiB）：修補 `0002` 只能快速補回整塊 128 KiB，更小的會退回一次補 4 KiB 的慢路。
  - 一直回報的平台（`MemoryReturn::Always`）在佈建結束後由 `cold_cache` 設定，只在安靜時回報的 Windows 由開啟腳本設定。
  - 每次開機只設一次（`/run/cm-reporting-order` 記著），而且只取代核心自己的預設值，所以在 Linux 裡手動改過的值不會被蓋掉。
  - macOS 原本也從 128 KiB 起。2026-12-23 在一台 16 GB、忙了一個早上的客體裡，小於 128 KiB 的空頁有 0.64 GB，那時整理一次只少 11 MiB（大多夾在核心自己的資料之間，搬不動）；其中 0.54 GB 是 16 KiB 以上，改了就還得回去。
- 整理零碎空頁：收回 page cache 之後（兩個平台），以及一直回報的平台上，小於回報粒度的空頁合計超過 64 MiB 時，寫 `/proc/sys/vm/compact_memory`，讓空頁併成可回報的區塊。
- macOS：`scripts/macos/qemu-patches/0003-macos-discard-guest-ram.patch`。客體記憶體是 POSIX shared memory（vhost-user 共用資料夾需要），macOS 不能在其中打洞，`MADV_DONTNEED` 也不釋放任何東西；改用 `MADV_FREE` 加 `MADV_FREE_REUSABLE`（macOS 自己的配置器還記憶體的方式）：
  - 壓縮過的副本立刻丟掉；常駐頁變成乾淨、可重用，不再計入 QEMU 的 footprint（活動監視器的「記憶體」），macOS 需要記憶體時可以直接收走，不壓縮、不寫 swap。在記憶體還很多的 Mac 上，這些頁可能一直留在 RAM 裡、只是不再算在 QEMU 頭上；系統層的「已使用記憶體」要等 macOS 真的收走才會下降。
  - macOS 只對「有行程對應過」的頁套用這兩個建議，而 HVF 自己對應客體記憶體，所以 QEMU 每次先開一個暫時的對應、讀一下其中常駐的頁（不複製、壓縮的頁不解壓），再下建議、關掉對應。
  - 重複計算：macOS 按「每個對應」計算 footprint。QEMU 自己寫進客體的頁（virtio DMA，主要是磁碟讀取的資料）同時在 QEMU 的頁表和 HVF 的對應裡，會算兩次，所以活動監視器可能顯示比客體 RAM 還多（實測 4 GiB 客體 5.4 GB）。交還一段範圍時，修補也把它從 QEMU 自己的頁表拿掉（`mprotect` 成 `PROT_NONE` 再改回，不動共用物件與 HVF 的對應；QEMU 下次碰到時重新 fault 進來）。
  - 留在客體裡的頁（`scripts/macos/qemu-patches/0004-macos-charge-guest-ram-once.patch`）：DMA 寫進來、Linux 留作 page cache 的頁，只要 VM 開著就一直算兩次（實測 4 GiB 客體開著一個聊天分頁：活動監視器 2.9 GB，實際髒頁 1.94 GB）。QEMU 每 10 秒把每個共用、可寫的 RAM block 用 `mach_vm_remap` 重新對應到自己原位（每次 64 MiB）：新的對應沒有任何頁表項目，QEMU 下次碰到才 fault 進來，所以一頁最多只在 QEMU 用過之後的 10 秒內算兩次。`mach_vm_remap` 在同一次持有 map lock 時換掉對應，同時碰到這段範圍的磁碟 I/O 執行緒會等新的對應、不會撞到空洞。不能用 `mmap(MAP_FIXED)`：POSIX 共用記憶體會先把範圍保留成不可存取、放掉 lock 後才把物件對應上去，中間碰到的執行緒會 SIGBUS（0.1.39 有一則回報就是 helper 這樣當掉）；共用物件與 HVF、vhost-user 後端的對應都不動。重新對應失敗時 QEMU 直接結束（那段記憶體已無法使用）。重跑：`e2e charge`（約 3 分鐘）。
  - Linux 之後再寫這些頁時 macOS 不會重新計入，所以 QEMU 用計時器每 500 ms 檢查最多 2048 頁（32 MiB），把又變髒的頁以 `MADV_FREE_REUSE` 計回，footprint 才會照實回升；3 GiB 大約一分鐘掃一輪，主迴圈每次只花約 0.6 ms。
  - 內容：在 macOS 收走前，交還的頁保留舊內容而不是讀成 0；free page reporting 允許這樣（客體要求 poison 值時 QEMU 不收回），這個 build 也沒有其他會收回記憶體的裝置。之後寫入任何對應（QEMU、vhost-user、HVF）都會讓頁再變髒，macOS 不會丟掉它。
- 安靜時的 page cache（`memory_trim.rs`）：Linux 會把讀過的檔案一直留在 page cache，那不是空頁，free page reporting 拿不回來。帳號安靜 10 分鐘後，以 root 經根 cgroup 的 `memory.reclaim` 每次 64 MiB 收回最舊的 page cache，降到 256 MiB 或核心收不動為止，再整理零碎空頁；騰出的空頁由 free page reporting 交還主機。
  - 「安靜」：`Ready`、佈建已結束、沒有 hold、沒有正在做任務的工作階段，而且 10 分鐘內沒有使用者工作階段開啟、結束或輸出任何東西（`activity::SessionOutput`，在 `SessionHandle::recv` 記錄；daemon 自己的服務工作階段不算）。有工作階段開著時，另外要 Linux 的一分鐘負載低於 0.5，否則再等 10 分鐘：建置或測試可能很久沒有輸出。
  - 做任務的工作階段（`SessionRequest::is_task`）：從開始到結束都在工作，中間再久沒輸出也不算安靜，結束才開始算 10 分鐘。daemon 對團隊任務的執行（`is_team_task`，Claude Code 以外的代理也算）與 Claude Code 只印一個回答的執行（`-p`／`--print`）設定這個值：這些執行用 stream-json 或純文字輸出，跑一個很久的工具時可以完全沒有輸出、負載也很低。互動式的 Claude Code（聊天分頁、終端機）不設：它工作時畫面一直在更新，等使用者輸入時沒有輸出，正好就是安靜。
  - 每段安靜只做一次，之後要有狀態、活動或輸出的變化才重新計時。收回不算活動、不影響閒置自動關機；閒置自動關機仍然要沒有任何工作階段。
  - 客體沒有綁定 virtio-balloon（例如 Windows 開關關閉時）就什麼都不做。客體沒有 swap，所以只收回檔案快取與可回收的 slab，不碰程式的記憶體。
- 使用中的冷快取（`cold_cache.rs`，`MemoryReturn::Always`：macOS，以及能快速補回交還記憶體的 Windows）：對話一直開著的帳號等不到安靜，讀過一次的檔案會一路累積到客體 RAM 用完。佈建結束後先跑一次（設定回報粒度），之後每 2 分鐘檢查：未使用的檔案快取（`Inactive(file)`，讀過一次後沒再用到）超過 256 MiB 就經 `memory.reclaim` 每次 32 MiB 收回到 128 MiB，再整理零碎空頁。正在用的檔案留在快取；再讀時資料來自 Mac 對磁碟映像檔的快取（根磁碟是 `cache=writeback`），macOS 隨時可以丟掉。
  - 不能快速補回的 Windows（`MemoryReturn::WhileIdle`，例如 Windows 10）也跑，只收回冷快取：使用中不回報，收回的頁先留在 QEMU 裡，但 Linux 讀下一批檔案時會重用這些頁，不會把快取鋪到從沒碰過的記憶體上，working set 就停在「同一時間用得最多的量加上留下的快取」，不會一路爬向整個客體。不檢查 balloon（使用中沒有綁定）、不設回報粒度（回報開啟時才設）、不整理零碎空頁（搬頁會碰到 Linux 沒用過的記憶體）。
  - 實測（2026-11-19，Windows 測試機上的拋棄式帳號、0.1.38-memtest、4 GiB／4 CPU；工作階段一直有輸出，冷快取腳本在客體裡手動照產品的間隔執行）：使用中每 150 秒讀一個 768 MiB 的檔案、共四個。沒有收回時 QEMU 的 private working set 0.68 → 1.45 → 2.21 → 2.93 → 3.71 GB，最後 Linux 只剩 0.49 GB 空頁；有收回時 0.69 → 1.47 GB 後一直持平，每次收回 0.86 → 0.12 GiB 的冷快取。
- 沒人要的暫存檔（`scratch/`，`InstanceRuntime::clear_scratch`；清哪些對話、什麼時候清由協作決定，見 `docs/crew.md`〈git〉）：`/tmp` 是 tmpfs，檔案就是記憶體，Linux 又沒有 swap 可放。Claude Code 給每個對話一個 `/tmp/claude-<uid>/s/<12 位數>`，數字是對話 id 的 SHA-256 前 8 個位元組（big-endian）除以 10¹² 的餘數、補滿 12 位。只認算得出來的名稱；它哪天改了命名，就什麼都找不到，也就什麼都不刪。
  - 一個資料夾要全部成立才清，看不清楚就留：
    - 裡面每個檔案與資料夾 1 小時內沒變過，檔案也沒讀過（systemd 的 `/tmp` 是 `strictatime`，讀過看得到）。
    - 沒有活著的 Claude Code 登記著這個對話，也沒有程式的指令列提到它。哪個還在跑的程式登記了什麼讀不懂時，這一輪什麼都不清。
    - 沒有程式在用：工作目錄、根目錄、執行檔、開著或載入的檔案、指令列、環境變數、監聽的 socket、掛載，都不在裡面。
    - 到那裡的路上沒有連結；裡面沒有別人的資料夾，也沒有掛載點。
  - 以 root 啟動只為了看得到每個程式在用什麼；碰檔案時一律是帳號自己的使用者，不跟連結。看完立刻把要清的全部改名（`.cleared`）再慢慢刪，這時回到那個對話的 Claude Code 會拿到新的資料夾；刪到一半中斷的，下次接著刪。
  - 小幫手最多跑 45 秒，daemon 等 60 秒：daemon 不等了之後，不會再有東西被刪。不算活動，也不會為了它啟動 Linux。
- 實測（2026-11-17，Apple Silicon Mac、4 GiB／4 CPU 的 e2e 帳號、Debian 6.12.111 cloud kernel）：
  | 情境 | 沒有 balloon | 有 balloon |
  |---|---|---|
  | 開機閒置 | 0.8 GB | 0.7 GB |
  | Linux 配置並寫滿 2.5 GiB | 3.2 GB | 3.1 GB |
  | Linux 釋放後 40 秒 | 3.2 GB（不變） | 0.7 GB（釋放後約 11 秒內降完） |
  | 讀寫 1.5 GiB 檔案後收回 page cache | 4.8 GB（不變） | 約 1.0 GB |
  - 數字是 QEMU 的 physical footprint（`proc_pid_rusage`）。重用驗證：兩輪寫滿 2.5 GiB、停 5 秒後逐 MiB 比對，0 錯誤。
  - 速度（同一次開機，卸載／載入 `virtio_balloon` 交替各 3 輪）：寫 4 GiB 0.35–0.60 秒對 0.37–0.41 秒、SHA-256 800 MiB 0.26 秒對 0.27 秒，沒有差別；反覆配置、寫入、釋放 1.5 GiB 共 8 次（每次間隔 3 秒，讓 Linux 先回報）是 1.9–2.7 秒對 2.9–3.0 秒：剛交還的頁第一次再寫要多一次 HVF fault，約每 GiB 0.08 秒。
  - 重跑：`e2e memory`（最多約 14 分鐘）檢查釋放後 footprint 下降、重用後計回且內容正確、page cache 交還。
- 實測（2026-11-18，同一台 Mac 與帳號，`e2e footprint`）：開著一個工作階段時讀約 0.8 GB 的檔案（有 Claude Code 時 1.16 GB）、寫入再刪掉 1 GiB、配置再釋放 1.5 GiB，之後保持開著。數字是活動監視器的「記憶體」（ledger），括號內是 `footprint --vmObjectDirty` 的實際髒頁（含壓縮）。
  | 情境 | 之前 | 之後 |
  |---|---|---|
  | 開機閒置 | 0.70 GB | 0.67 GB |
  | 沒有 Claude Code，工作完 3 分鐘、仍開著 | 2.20 GB | 0.95–0.99 GB |
  | 沒有 Claude Code，關掉後 13 分鐘 | 1.71 GB | 0.94 GB |
  | 開著 Claude Code | 0.96 GB | 0.96 GB |
  | 開著 Claude Code，工作完 3 分鐘 | 3.03 GB | 1.21–1.26 GB（0.73–0.86 GB）；修補 QEMU 頁表後 1.06–1.14 GB（0.75–0.84 GB） |
  | 開著 Claude Code，關掉後 4 分鐘 | 3.03 GB（10 分鐘後 2.90 GB） | 1.09–1.12 GB；修補後 1.01–1.03 GB |
  - 「之後」開著 Claude Code 共量 5 次，其中第一次停在 2.4 GB，原因沒查到；見本節最後的未決事項。
  - 重複計算：讓 Linux 程式重用 QEMU 寫過的 2.4 GiB，原本的 QEMU 顯示 5.4 GB，修補後 3.1 GB，實際髒頁兩者都是 2.87 GB。
  - 回報粒度與整理（同一份工作量，收回 page cache 並整理之後）：粒度 2 MiB 時 1.49 GB（實際 0.95 GB），128 KiB 時 1.17 GB（0.78 GB）；其中整理一次少 0.1–0.25 GB。
  - 粒度 128 KiB 對 16 KiB（2026-12-23，4 GB 的拋棄式帳號，`e2e footprint` 加上掃過一棵 25 萬個資料夾的專案；同時換上會縮小的節點表，見 `docs/vm.md`；其他建置同時在跑，兩種各量兩次）：
    | 工作完、安靜下來以後 | 之前 | 之後 |
    |---|---|---|
    | QEMU 的 footprint | 650、644 MiB | 581、590 MiB |
    | helper 的 footprint | 83、258 MiB | 22、13 MiB |
    | QEMU 閒置 5 分鐘的 CPU（一顆核心） | 0.19%、0.14%（去掉一次 5 秒的短忙，含它是 0.79%） | 0.17%、0.17% |
    - 同一台 Linux 當場只換粒度：650 → 593 MiB。剛開的 Linux 還不碎，開得越久、空頁越碎，差得越多。
    - 空頁很碎時（寫滿 1.5 GiB 後每隔 32 KiB 放掉一塊，換的時候有兩萬多塊 16～128 KiB 的空頁、共約 340 MiB）：2,044 → 1,325 MiB，約 340 MiB 是這些小塊，其餘是剛好在那時整理出來的大塊，粒度 128 KiB 也會還。之後 QEMU 閒置 CPU 0.11%～0.13%；整台 Mac 的位址表（`zprint` 的 `VM map entries`，約 131 萬筆）只多約 6,000 筆，五分鐘裡沒有再增加。
    - 大編譯（4 個 gcc 同時，每個幾百 MiB）：量不出差別。之前 35.4～45.7 秒，之後 37.8～46.9 秒，另有一次 103.7 秒，那時電腦最忙，熱身那次也要 105 秒。
  - 閒置 CPU：QEMU 約 0.2–0.6%（一顆核心）、每秒 0–4 次閒置喚醒，前後沒有差別；冷快取檢查每 2 分鐘一次 SSH 指令。
  - 重跑：`e2e footprint`（約 22 分鐘，`E2E_AFTER_USE_SECS` 可縮短最後的等待）。`E2E_CLAUDE_BINARY` 可放入在 Mac 上下載好的 Linux 版 `claude`（客體下載太慢的網路用）。要比較兩種做法時：`E2E_REPORTING_ORDER` 手動設定回報粒度（`E2E_THEN_REPORTING_ORDER` 在安靜之後當場換一個，看同一台 Linux 多還多少、多花多少 CPU；`E2E_QUIET_CPU_SECS` 把讀閒置 CPU 的 60 秒拉長），`E2E_SHARE_DIRS` 分享一棵假的專案（看 helper 的檔案表），`E2E_WORKLOAD` 換成 Mac 上的另一段腳本（例如大編譯）。
- Windows（`cm_runtime_service::linux_memory_policy::FREE_PAGE_REPORTING`，已開啟；broker 與 `cm-vm` 的檢查共用這個開關）：stock QEMU 11.1 在 Windows 沒有收回客體記憶體的實作，每次回報都記一筆錯誤、什麼也不釋放，所以 `package.py` 把 stock 的 `qemu-system-x86_64.exe` 換成 `scripts/windows/build-qemu.sh` 用同一版 QEMU 建置、加上 `scripts/windows/qemu-patches/0001-windows-discard-guest-ram.patch` 的版本（見 `docs/windows/BUILD.md`）。修補以 `DiscardVirtualMemory` 收回：實體頁立刻釋放、離開 QEMU 的 working set，範圍仍保持 commit；WHPX 不釘住客體記憶體，客體再用到時經同一個對應補回新頁，不需要解除或重新對應。理由、捨棄的做法與實測見該目錄的 README。
  - 實測（Windows 11、amd64 cloud kernel 6.12.117 自動載入 `virtio_balloon`、4 GiB 客體）：客體釋放 3 GiB 後，QEMU 的 working set 約 3–5 秒開始下降、約 30 秒內從 3.44 回到 0.48 GiB，主機可用記憶體同步增加；4,822 次收回全部成功，重用後的資料（含 `O_DIRECT` 磁碟往返）逐 MiB 驗證無誤。
  - Commit 不變：VM 一開機就以整個客體大小（4 GiB 客體約 4.13 GiB）計入 Windows 的 commit 上限，開啟前後都一樣；任務管理員的「記憶體」（private working set）與實體記憶體會下降，「已認可」不會。要連 commit 一起交還，得改成 `VirtualFree(MEM_DECOMMIT)`，再在 WHPX 存取例外與 QEMU 自己的存取裡重新 commit、重新對應，而且 commit 用盡時客體無法繼續，所以不採用。
  - 使用中也回報（2026-11-19 起，`cm_vm::MemoryReturn::Always`，和 macOS 一樣；只在 Windows 提供修補需要的功能時，見下一條）：`scripts/windows/qemu-patches/0002-windows-refill-given-back-guest-ram.patch` 在丟棄之後把那段範圍從 WHPX 分割區解除對應；客體第一次碰到時回到 QEMU，QEMU 把周圍 2 MiB 裡交還過的部分一次對應回去並以 `WHvAdviseGpaRange(Populate)` 補滿，再讓那條指令重跑。WHPX 一次只補一頁 4 KiB 的成本因此從每 GiB 15–19 秒降到約 0.2 秒（獨立的 WHPX 量測程式，見該 README）。QEMU 自己對客體記憶體的對應不動，裝置 DMA 不受影響。既有帳號的客體裡留著舊版的 `blacklist virtio_balloon`：`upkeep` 每次開機刪掉它並載入、綁定驅動。下面「只在安靜時回報」的做法留給這個修補用不上的 Windows。
  - 用哪一種（`crates/cm-vm/src/qemu/memory_return.rs`，daemon 每次啟動只判斷一次）：和修補 0002 的 `whpx_release_setup` 同一個條件。`WinHvPlatform.dll` 匯出 `WHvAdviseGpaRange`，而且 `WHvGetCapability(WHvCapabilityCodeFeatures)` 的 `PartialUnmap` 為真，才用 `Always`；少了任何一項，QEMU 什麼都不解除對應，交還的記憶體只能由 WHPX 一頁一頁補回（每 GiB 約 15–20 秒），所以用 `WhileIdle`，daemon log 記一行 `WARN`：`Linux gives freed memory back only while the account is quiet (MemoryReturn::WhileIdle): QEMU cannot refill it quickly here (patch 0002)`，`reason` 寫缺了什麼（例如 `WinHvPlatform.dll does not export WHvAdviseGpaRange`）。Windows 10 的 `WinHvPlatform.dll` 沒有 `WHvAdviseGpaRange`，22H2 也一樣（實際查過 19041.6093，以及只有 29 個匯出的 19044.7807），所以 Windows 10 一律是 `WhileIdle`。讀不到（例如沒開 Windows Hypervisor Platform）也是 `WhileIdle`。
  - 實測（2026-11-19，Windows 測試機、測試版 `cm-windows-0.1.38-memtest2`、拋棄式帳號 4 GiB／4 CPU；工作階段一直有輸出，QEMU 的 private working set 每秒取樣）：
    | 情境 | 舊版（只在安靜時回報） | 這版（使用中也回報） |
    |---|---|---|
    | 使用中、沒在做事 | 停在用過的最高點（實測 2.3–3.7 GB） | 0.56–0.62 GB |
    | 配置、寫入、驗證、釋放 1 GiB 之後 | 不降 | 10–30 秒內降回 0.6–0.8 GB |
    | 4 個程式同時各寫 0.75 GiB（最高 3.58 GB）之後 | 不降 | 30 秒內 1.4 GB，約 2 分鐘後 0.61 GB |
    | 讀 768 MiB 檔案之後（冷快取收回） | 一路疊加到 3.71 GB | 回到 0.56 GB |
    | 4 個程式同時各寫 0.75 GiB 的耗時 | 回報開著時 14.4 秒 | 1.56 秒（不回報時 1.1–1.6 秒） |
    - 同一台 VM 裡用同一支腳本配置、寫入、驗證 1 GiB：回報關掉時每輪 3.7–7.3 秒，開著時 3.7–4.7 秒，間隔 1 秒也一樣：重用交還的記憶體已經沒有額外代價（這支 Python 腳本本身比舊量測的 1.9 秒慢）。`O_DIRECT` 的 1 GiB 磁碟往返兩輪都正確，所有記憶體驗證 0 錯誤；提交（commit）仍是整個客體大小，約 4.35 GB。
  - 為什麼原本只在安靜時回報：WHPX 第一次寫入不在記憶體裡的客體頁很慢（測試機約每 4 KiB 75 µs，單一 vCPU 約 19 秒／GiB，多個 vCPU 可平行；stock 開機後第一次用到記憶體也一樣）。一直回報的話，閒置超過約 2 秒、已交還的記憶體每次重用都要再付一次：每隔 15 秒配置、寫入、驗證、釋放 1 GiB，每輪從 1.9 秒變成 20 秒（一直使用中的記憶體不受影響：2 GiB 做 3 次 SHA-256，40.1 對 41.6 秒）。
  - 只在安靜時回報（`cm_vm::MemoryReturn::WhileIdle`：2026-11-19 之前所有 Windows，現在是修補 0002 用不上的 Windows，例如 Windows 10；切換在 `crates/cm-instance/src/free_page_reporting.rs`）：裝置一直都在，Linux 端的 `virtio_balloon` 決定回報與否。
    - 開機時關：關閉腳本寫入 `/etc/modprobe.d/claude-manager-balloon.conf`（`blacklist virtio_balloon`）並卸載驅動（內建核心則 unbind），驅動之後不會自動載入；Debian cloud 的 initramfs 不含它。每次開機（新的 machine generation）第一次就緒都先跑一次關閉，所以剛開機的前 10 分鐘也是關的。
    - 安靜 10 分鐘（和收回 page cache 同一個判斷，工作階段開著也可以）：`modprobe virtio_balloon` 開啟並把回報粒度設成 128 KiB，Linux 隨即回報所有空頁，接著收回 page cache、整理零碎空頁。開啟前在鎖內再確認一次：沒有 hold，而且開始交還後沒有新的工作階段或輸出。
    - 有人用：開啟工作階段在 `ensure_ready` 之後、開出工作階段之前先等它關掉；工作階段的第一筆輸出、hold 等其他活動由 `memory_trim` 一看到就關。切換最多等 10 秒，失敗只記警告、不擋工作（回報沒關只影響速度）。
    - 代價：安靜後交還的記憶體，Linux 再用到時每 GiB 約多 14–22 秒（單一 vCPU，見下方實測）；一般對話只需要幾十到幾百 MB，建置等大工作在休息回來後的第一輪會變慢。
    - 卡在開著的情況：daemon 結束時 runtime service 會停掉 VM；客體重開機時 QEMU 帶 `-no-reboot` 會結束，下次開機已被 blacklist。
    - 實測（同一台測試機、4 GiB 客體，用產品的開關與收回腳本）：重開後驅動沒載入；使用中每 15 秒配置、驗證、釋放 1 GiB，第一輪 20.2 秒（開機後第一次用到），之後每輪 1.90–1.98 秒，釋放 2 GiB 後 30 秒 QEMU 的 working set 仍是 2.51 GiB；閒置開啟 48 ms、收回 page cache 1.7 秒（1,106 → 234 MiB），20 秒內 working set 從 2.52 降到 0.71 GiB；恢復使用時關閉 79 ms，之後第一輪 19.0 秒（重用交還的記憶體），其餘 1.90–1.97 秒；所有驗證與 `O_DIRECT` 往返 0 錯誤。
    - 實測（2026-11-18，Windows 測試機上的拋棄式帳號、0.1.38）：裝好 Claude Code 後 private working set 1.99 GB，沒人使用 10 分鐘後降到 1.09 GB。之後讀檔、寫入、配置記憶體到 3.06 GB，手動開啟回報（粒度 2 MiB）並收回 page cache 後 1.31 GB；改成 128 KiB 後 0.90 GB；再整理零碎空頁（客體花 5.1 秒）後 0.76 GB。整理後配置 1 GiB 花 22 秒、再一次 16 秒（交還過的記憶體），一開始在回報開過之後配置 1 GiB 則是 14 秒。
    - 實測（2026-11-19，同一台測試機，端對端）：這個分支的測試版（和 0.1.38 只差五個程式）、新建的拋棄式帳號（4 GiB／4 CPU、裝好 Claude Code 2.1.328、沒有登入，App 開著）。工作階段是 `cm shell -T` 執行的腳本；數字是每秒取樣的 QEMU private working set，時間取自 daemon log 與客體時鐘。
      | 情境 | 回報 | private working set |
      |---|---|---|
      | 佈建完，從沒開過工作階段 | 佈建結束後 10:00.2 開啟；page cache 665 → 231 MiB | 21 秒內 2.09 → 0.85 GB（0.1.38 同樣情境 1.99 → 1.09 GB） |
      | 開著一個工作階段：寫讀 1 GiB 檔案、配置再釋放 1.5 GiB，之後不再輸出 | 最後一筆輸出後 10:00.1 開啟；page cache 1,258 → 199 MiB（收回加整理 5.3 秒） | 28 秒內 3.41 → 0.74 GB |
      | 同一個工作階段再輸出一行 | 輸出後 49 ms 驅動已卸載（客體量），daemon 在 0.12 秒內記錄關閉 | 停在 0.72 GB |
      | 另開一個工作階段：配置再釋放 1.5 GiB，之後不輸出、只跑 12 分鐘的 CPU 迴圈 | 第 10 分鐘負載 1.00，沒有開；迴圈停後 45 秒負載降到 0.47，下一次檢查（最後輸出後 20:00.2）才開 | 迴圈期間停在 2.33 GB；開啟後 18 秒內 0.70 GB |
      | 第三個工作階段重讀 1 GiB 檔案、配置再釋放 1.5 GiB 後結束，再關掉另外兩個 | 最後一個結束後 10:00.2 開啟；page cache 1,157 → 200 MiB | 這 10 分鐘停在 3.28 GB；開啟後 24 秒內 0.73 GB |
      | 之後再開新的工作階段 | 工作階段開出前 5 ms 已關 | — |
      - 回報開著時開新工作階段，三次都在它開出之前關掉（量到用戶端啟動時間的兩次是 0.13、0.15 秒後）。開機時的關閉在 Linux 就緒後 0.2 秒；回報粒度是 5，`/etc/modprobe.d/claude-manager-balloon.conf` 是 `blacklist virtio_balloon`。
      - 關掉用戶端時，daemon 先掛斷工作階段，最多再等 5 秒讓它結束（`END_GRACE`）。測試腳本最後的 `sleep` 沒有 PTY、不理會 stdin 關閉，所以等滿 5 秒才算結束：開啟回報是在最後一個用戶端關掉後 10:05.2。
      - 負載：daemon 每 20 秒的掃描照常進行時，閒置客體的一分鐘負載是 0.00–0.02；迴圈停掉約 5 分鐘後降到 0.00。
      - 交還過的記憶體再配置 1.5 GiB：23.1、26.3、12.7 秒（每 GiB 15、18、8.5 秒；第三次較快，原因沒查）。主機的可用記憶體隨交還增加（例如 52.3 → 54.9 GB），commit 一直是 4.53–4.74 GB。
- 實測（2026-11-19，同一台 Mac，`e2e footprint` 與 `e2e charge`）：拋棄式帳號（4 GiB／4 CPU、Claude Code 2.1.329、沒有登入）複製成兩份同時跑，一份用只有 0003 的 QEMU（舊），一份加上 0004（新）。數字是活動監視器的「記憶體」／實際髒頁（`footprint --vmObjectDirty`），單位 MB。
  | 情境 | 舊 | 新 |
  |---|---|---|
  | 開機閒置 | 977／711 | 691／686 |
  | 開著 Claude Code | 1216／873 | 875／871 |
  | 讀約 1.2 GB、寫刪 1 GiB、配置釋放 1.5 GiB 後 1 分鐘，Claude Code 仍開著 | 1299／912 | 881／919 |
  | 同上，安靜 10 分鐘（Claude Code 開著，page cache 已收回） | 1249／816 | 931／809 |
  | 關掉 Claude Code 後 5 分鐘 | 1136／745 | 861／738 |
  | `e2e charge`：Linux 快取著 1.5 GiB 檔案 | 3598／2025 | 1999／2067 |
  - 開著、不說話的 Claude Code 終端機沒有任何輸出：最後一筆輸出後 10:00.3 收回 page cache（343 → 222 MiB），兩份都一樣。
  - 新版剛做完大量磁碟讀寫的 10 秒內仍會多算（例如 4121／3398），下一次重新對應後就消失。重新對應與資料：3 次重讀 1.5 GiB 的雜湊、1 GiB 程式記憶體的內容全部正確；QEMU 閒置 CPU 0.5%、每秒 1–3 次閒置喚醒，和舊版相同。
  - 剩下的差距：開機閒置時 QEMU 自己的程式約 55 MB；Linux 開機時保留、不算在自己「已使用」裡的約 180 MB（MemTotal 比 4 GiB 少的部分，例如核心的頁面結構）是實際用掉的記憶體。安靜 10 分鐘收回 page cache 之後，活動監視器比實際髒頁多約 120 MB（新舊都有）：被收回的是放了 10 分鐘的快取，macOS 已把其中一部分壓縮，原因見下一條。
- 壓縮過又交還的頁（`scripts/macos/qemu-patches/0005-macos-release-hvf-entries.patch`）：macOS 壓縮一頁時，在每一份對應過它的頁表（包括 HVF 的）留下標記，並經由標記繼續把這頁算在 QEMU 頭上。Linux 之後釋放並回報這頁時，丟棄會刪掉壓縮的副本，但 HVF 頁表裡的標記還在，所以 Linux 已經不用的記憶體一直算在 QEMU 頭上，直到 Linux 再寫到那頁為止。修補在每次成功丟棄後把那段範圍從 HVF 解除對應、再立刻對應回去：只有解除對應會清掉標記（改權限會保留標記，好讓頁還能從壓縮區讀回來，先試過、沒有效果）。客體在回報完成前不會碰那段範圍，之後第一次碰到時重新對應進來。HVF 拒絕解除對應時只記一次錯誤、略過；解除成功但對應回去失敗時 QEMU 直接結束。
  - 重現（2026-11-19，拋棄式帳號，加了可讀 task 資訊權限的測試版 QEMU，只在測試資料夾）：Linux 程式寫滿 768 MiB 後閒置，在 Mac 上暫時佔用約 16 GiB 讓 macOS 壓縮 QEMU 約 550 MiB，放掉後讓程式結束。活動監視器／實際髒頁：沒有 0005 時 889／507 MB，task 的壓縮帳 547 MB 對上物件裡只剩 143 MB 的壓縮資料；有 0005 時 505／502 MB，壓縮帳 130 MB 等於物件裡的 130 MB。
- 未決：Mac 2026-11-18「之後」開著 Claude Code 的 5 次量測中，第一次在冷快取收回後停在 2.4 GB（Linux 實際用量約 0.5 GB），其他 4 次是 1.06–1.26 GB；那次沒有記錄實際髒頁。很可能是上面壓縮過又交還的頁（0005 修掉的情況），沒有重現確認。`e2e footprint` 現在每筆都記實際髒頁。

## 閒置時的 CPU

帳號執行、沒人使用時，daemon 與這裡仍定期在 Linux 裡做事；每次都是一個服務工作階段（不算活動），大多是啟動一次 Python。哪些對話開著與從 Linux 讀的列表例外：由常駐的對話查詢 helper 回答，不再每次啟動 Python（見〈對話查詢 helper〉）。`e2e periodic` 以和 daemon 相同的方式、相同的頻率執行每一項，量 QEMU 與 cm-vmhelper（共用資料夾的 virtio-fs）的 CPU、喚醒次數，以及 Linux 自己的 CPU（`/proc/stat`）。

- 實測（2026-11-19，Apple M5 Pro、4 GiB／4 CPU 的拋棄式帳號、沒有 Claude Code；同時有其他建置在跑，不同次執行的安靜基準在 0.22%～0.54% 之間浮動，所以只比較同一次執行裡的時段；Linux 自己的 CPU 比較穩）。數字是一顆核心的百分比，表中是改動之前：
  | 工作 | 頻率 | 沒有共用資料夾 | 共用約 2000 個子資料夾、`~/.claude.json` 512 KiB（約 1000 個專案紀錄） |
  |---|---|---|---|
  | 安靜 | – | QEMU 0.22%～0.27%（Linux 0.07%） | 0.26%～0.54%：共用資料夾本身不增加（同一次開機交替有、沒有、有：0.27%、0.26%、0.29%） |
  | 什麼都不做的服務程式（`/bin/true`） | 20 秒 | +0.01% | – |
  | 哪些對話開著（`open_conversations`，改由常駐 helper 回答之前） | 10 秒，對話列表有人看時 | +0.30%，每次約 60 ms | – |
  | MCP 持久登記（`cm-mcp-sync`） | 20 秒 | +0.09%，每次約 13 ms | +0.20%，每次約 35 ms |
  | VM 原生 MCP 掃描（`cm-mcp-account`） | 20 秒 | 約 +0.1% | +4.0%～6.7%，cm-vmhelper 另 +2.0%～3.8%，每次 1.2～3 秒 |
- 每次啟動在 Linux 裡的 CPU（`RUSAGE_CHILDREN`）：`python3 -I -c pass` 4.4 ms（`-S` 3.1 ms）、哪些對話開著 9.6～11 ms、列出對話 8.6 ms（這兩項是一次性指令，helper 出錯時仍會用到）、登記 12.1 ms、空家目錄的掃描 18.5 ms；以 `sh -s` 餵 10 KB 的 script 不另外花時間。其餘是 QEMU 叫醒 vCPU 與 SSH 往返。同一份「哪些對話開著」在已啟動的 Python 裡執行一次約 4 µs。
- 掃描走遍共用資料夾與 `~/.claude.json` 記得的每個專案資料夾找 `.mcp.json`（最多 4096 個資料夾、3 秒），經 virtio-fs 每個資料夾要好幾次往返：有大型專案共用時，它是閒置耗電最大的一項。
- MCP 登記只在主機快照或 Linux 裡登記用的檔案改變時才寫（`docs/mcp.md`〈持久設定同步〉）。同一次執行（沒有共用資料夾、512 KiB 的 `~/.claude.json`）每 20 秒一輪：之前登記＋掃描 QEMU 0.88%（Linux 0.68%），之後只剩掃描 0.50%（0.30%），安靜時 0.27%。
- VM 原生 MCP 掃描只在有人讀 MCP 清單時做，其他每一輪只跑 `cm-mcp-files`（`docs/mcp.md`〈VM 原生 MCP 同步與管理〉）。共用約 2000 個子資料夾、512 KiB 的 `~/.claude.json` 時每 20 秒一輪：之前登記＋掃描 QEMU 4.36%、cm-vmhelper 2.02%（Linux 2.15%，每輪 1.2 秒；同一次執行安靜時 0.31%～0.36%），之後沒人讀清單時 QEMU 0.62%、cm-vmhelper 0%（Linux 0.18%，每輪 14 ms；同一次執行安靜時 0.54%、Linux 0.11%）。`cm-mcp-files` 原本自己算 SHA-256，載入 OpenSSL 讓每輪多花一倍，改由 daemon 算。
- TCP 轉發沒有規則時，daemon 不再每秒讀資料庫；存檔、還原備份、匯入帳號會叫醒它。
- 列表在這台電腦上讀、而且有人看時，daemon 仍每 4 秒重建一次，但讀取的資料夾受監看，沒有變動時沿用上次讀到的結果（`docs/conversation-sync.md`〈對話列表〉）：125 個專案資料夾、7,500 份紀錄時每次從 18～22 ms 降到約 0.3 ms，加上組成列表與比對約 1.5 ms，以及每 60 秒一次的整個重讀；約占一顆核心從 0.5%～0.6% 降到約 0.08%（release build，2026-11-19）。
- 還沒改的：`cm-hostctl guard` 在帳號控制這台電腦時每秒醒 4 次；每秒的流量事件；QEMU 交還記憶體後每 500 ms 檢查一次（每次只花約 0.6 ms）。`runtime/real/sharing.rs` 每 2 秒的 `cm-session-sync` 只在 daemon 已不再設定的 `HostProjects` 模式下執行，不算閒置成本。
- 重跑：`e2e periodic [時段,…]`（全部約 13 分鐘；`E2E_PERIODIC_SECS` 改每段長度，`E2E_SHARE_DIRS`、`E2E_CLAUDE_JSON_KIB` 見 `examples/e2e/periodic.rs`）。

### 對話查詢 helper

哪些對話開著（`open_conversations`）與從 Linux 讀的列表（`list_conversations`）由每次開機一個常駐的 Python 程序回答（`guest_queries`），每次詢問不再啟動 Python。呼叫端看到的完全不變：同樣的結果、上限、錯誤與逾時。

- 啟動：Linux 就緒後第一次詢問時，經 machine 的 SSH 連線開一個服務工作階段（沒有終端機、不算活動），執行 `python3 -I -c <helper.py>`。用的 `python3` 和一次性指令相同：先拿掉 `session` 啟動腳本放在 PATH 最前面的 `~/.local/bin`。
- 生命：屬於那次開機的 `Machine`；VM 停止、當機或 SSH 連線斷掉時跟著結束（`Machine.tasks` 取消時送 KILL 並關閉通道，helper 也在 stdin 結束時自己退出）。不拿 hold、不算工作階段，所以不會讓帳號不閒置，也不擋停止。
- 只有一份邏輯：helper 從 stdin 先收 `conversation.py` 與 `list.py` 的原始碼，各自編譯到自己的 namespace 一次，之後每個請求執行同一段 `open`／列表程式碼（`list.py` 只在直接執行時跑 `main()`）。helper 的命令列不含 `claude`：`conversation.py` 判斷行程是不是 Claude Code（`is_claude`）看的就是命令列，常駐的程序不能被當成開著的對話或被結束。
- 格式：每段先是一行 ASCII 數字標頭，再接原始位元組。請求是 `<編號> <open|list> <上限> <長度>` 加上給腳本 stdin 的資料；回覆是 `<編號> <結束碼> <是否截斷> <stdout 長度> <stderr 長度>` 加上兩段輸出。
- 並行：每個請求一個執行緒，stdin／stdout／stderr 各自獨立（每個執行緒自己的串流），回覆帶編號、可不依順序回來，所以 8 秒預算的列表不會擋住開著的檢查（daemon 以 `tokio::join!` 同時問兩者）。daemon 端同時最多 8 個請求，再多就直接用一次性指令。
- 上限：每個請求帶一次性指令的上限（開著 64 KiB、列表 8 MiB），helper 像一次性指令一樣把 stdout、stderr 各截在上限並標記截斷。daemon 把回覆當成不可信的輸入：標頭最多 128 bytes、只認純數字（不收正負號）、結束碼 0～255、編號必須是等待中的請求、長度不得超過該請求的上限。helper 端也限制來源（各 1 MiB）、請求資料（4 MiB）、上限（16 MiB）與執行緒數（64），看不懂就退出。回覆的形狀和一次性指令的輸出相同，之後的檢查與錯誤沿用同一段程式碼。
- 出錯就換：helper 起不來、結束、逾時、回覆格式不對或過長時，丟掉它（KILL 並關閉通道），這一次改用原本的一次性指令回答；之後 60 秒內的詢問也用一次性指令，再開新的 helper，所以跑不起來的 helper 每分鐘只多花一次啟動，不是每次詢問都多花一次。任何一個請求超過期限就丟掉，即使呼叫端已經放棄，所以卡住的 helper 不會一直擋著後來的詢問。每次開機第一次出錯記 info，之後記 debug。
  - helper 的期限比一次性指令短：開著 2 秒（實際只要幾微秒）、列表 10 秒（`list.py` 8 秒就停止讀取），剩下的時間留給一次性指令，所以卡住的 helper 之後一次性指令仍在 daemon 自己的上限內（刪除對話時問開著的 5 秒、列表 20 秒）。
  - 這兩個問題會被 daemon 放到別的執行緒等待：送給一次性指令的 `RunOpts` 不能跨執行緒共用，所以 helper 只拿它的期限與上限的值；`open_conversations` 的單元測試在編譯期檢查兩者都能跨執行緒等待。
- 結束與移除對話（`conversation_files` 的 `stop`／`remove`）仍是一次性指令。
- 實測：Mac 本機（python3 3.9）經 helper 問一次開著約 0.06 ms，一次性指令約 62 ms。閒置的 helper 約 10.9 MB RSS，其中約 4.8 MB 匿名記憶體（在 Linux 量的同樣 import 的閒置 python3）。
- 實測（2026-11-19，同一次開機，每 10 秒問一次，`e2e periodic open-once,open,list-once,list`）：問哪些對話開著，一次性指令 QEMU 0.81%（Linux 0.35%，每次 69 ms），經 helper 0.54%（0.12%，每次 1 ms，第一次啟動 88 ms），安靜時 0.54%（0.10%～0.11%）。列出 Linux 裡的對話（這台 VM 沒有對話紀錄），一次性指令 0.77%（0.35%，每次 70 ms），經 helper 0.57%（0.18%，每次 1 ms）。對話紀錄多時，讀紀錄的工作兩種做法都要做，helper 省下的是每次啟動 Python。

## Mac 睡眠與喚醒

- `HostClockWatch::start()`：每 5 秒比較牆上時鐘與單調時鐘的差；差距超過 3 秒就送出 `HostResumed{slept}`。整個 daemon 一個，傳給每個 runtime 的 `Deps.clock`。
- 收到後（或直接呼叫 `host_resumed`）：
  1. 發出 `InstanceEvent::HostResumed`。
  2. `NetStack::reset_dns()`：關掉池中的 resolver 連線（睡眠後可能已失效）並清空快取（快取的 TTL 用單調時鐘計算，睡眠期間沒有變老）。
  3. Linux 已就緒時推送時鐘。
  4. `NetStack::probe()` 重新量一次代理健康度。
- 不做 VM 暫停／恢復。

## 共用資料夾與對話共用

### 資料夾規則（`project_path`）

daemon 也會檢查；這裡是送進 helper 前的最後一道關卡，所以從嚴。daemon 給的是**已正規化的路徑與資料夾身分**（`Project.identity`：inode＋建立時間），這裡只比對、不再解析：

1. 必須是 UTF-8、不含任何控制字元（含換行）、絕對路徑。
2. 規則（先檢查，不碰磁碟）：
   - 拒絕 `InstanceSpec.protected_paths`（Claude Manager 自己的資料夾）本身與裡面的資料夾（不分大小寫比對，`Rejection::Protected`）。包含它們的資料夾可以共用：同一份清單經 `VmSpec.hidden` 交給 helper，由 `cm-virtiofs` 對 Linux 隱藏（`docs/vm.md`〈共用資料夾〉）。`InstanceSpec.disk_roots`（帳號磁碟的所有位置）同樣拒絕、同樣隱藏，但只比對路徑、不讀磁碟：外接磁碟可能睡著或不在，不能因此拖住 daemon 啟動。`set_disk_roots` 換掉這份清單：拒絕的規則立刻生效，隱藏的清單到下次開機才換。所以 Linux 執行中時，資料夾裡若有這次開機之後才加入的位置，先不給 Linux（`set_projects` 不報錯，只略過它並發一條 `Warning`，原因是 `Rejection::NeedsRestart`），重新啟動後就能共用；已經共用的當場撤下，和 Linux 的 SSH 連線斷著時也一樣。
   - 拒絕在 Linux 裡會蓋住 Linux 自己資料夾的路徑：`/` 本身，以及等於、位於或包含 `cm_model::LINUX_RESERVED_PATHS` 其中之一的路徑（`cm_model::covered_linux_path`；`Rejection::CoversLinux`，daemon 回 `folder_replaces_linux`）。
   - 其他位置都接受，包括 home 本身與其上層（2026-11-16 起，見 `docs/data-model.md`〈共用資料夾規則〉）。
   - 規劃掛載時（`shares::plan`）另外略過會蓋住 Linux 使用者 home 的資料夾：較早建立的帳號 home 就是 Mac 家目錄的路徑（`/Users/<名字>`），所以這些帳號共用 Mac 家目錄或 `/Users` 時會被略過並記一則警告（`CoversLinux`），其他資料夾照常掛上；新帳號的 home 在 `/home`，不會碰到。
3. 開啟該路徑（`O_DIRECTORY`），以 `F_GETPATH` 取得核心看到的路徑，必須**完全等於** daemon 給的路徑：路徑上任何一段被換成 symlink、改了大小寫或搬走，都是 `Rejection::Changed`。
4. 開啟的資料夾的 inode 與建立時間必須等於 `Project.identity`（建立時間為 0 時只比 inode）；同名的另一個資料夾是 `Rejection::Replaced`。路徑與身分都來自同一個 fd。
5. 資料夾之間不得重疊：同一個資料夾出現兩次，或一個在另一個裡面，都是 `Rejection::Overlaps`（以 daemon 給的路徑判斷，不碰磁碟）。重疊的 bind mount 會疊在一起，移除外層時裡面那個仍然看得到。

- 每個資料夾的磁碟檢查都在 blocking 執行緒上同時進行，各自最多 5 秒；沒回應的（例如失去回應的網路磁碟）是 `Rejection::Unresponsive`，該執行緒留著自己結束。`set_projects`、開機、套用都一樣。
- `set_projects` 時有任何一個不合格就整批拒絕（`InvalidProject`），設定不變。
- 開機或套用時發現資料夾已消失、被換掉或變得重疊：略過它並發警告，其他照常。

### key 與套用順序

| key | 內容 |
|---|---|
| `p-<12 位十六進位>` | 專案資料夾。取 SHA-256（daemon 給的正規化路徑＋唯讀與否）的前 6 bytes |
| `sessions` | 跨帳號對話池（`DataPaths::conversations`） |
| `sessions-mac` | Mac 的對話（`DataPaths::mac_conversations`） |
| `conversations` | 帳號的對話檢視：自己的專案（`DataPaths::private_conversations`）加上共用資料夾的專案（來自對話庫，見 `docs/conversation-sync.md`） |

- key 也包含唯讀設定：路徑或唯讀改變就是另一個 share，舊的 bind mount 會失效；換 key 才會重新 bind。
- 對話共用的兩種模式用不同 key，切換時同樣會重新 bind（原本的設計是同一個 `sessions` key，會留下失效的 bind）。
- key 只由設定算出，所以「哪些要移除」不需要碰任何資料夾。
- 套用（`shares_lock` 保證依序、最新設定勝出）：
  1. **先移除**：helper 改成「目前已分享 ∩ 設定要的 key」。這一步不碰 Mac 的檔案系統，失去回應的資料夾不會拖住或擋下移除。helper 拒絕時（例如某個保留的資料夾已在 Mac 上改名），把保留的資料夾逐一檢查（各 5 秒），只留還在的再送一次；仍然失敗就直接殺掉 VM（fail-closed）並發出警告。
  2. 逐一檢查設定中的資料夾（見上），沒通過的同樣以第 1 步的方式移除，再把新的加進 helper。加入失敗時 helper 維持第 1 步的結果，不會多出任何分享。
  3. VM 內 `cm_guest::mounts::apply`：只 bind helper 真正提供的 key，卸載不要的。
- 移除時 helper 先拿掉分享、Linux 才卸載，所以 Linux 內正在使用它的程序會立即出錯（原本就是已知限制）。
- 唯讀：`Project.read_only` 讓裝置本身唯讀（`cm_virtiofs::tree::Share`，Windows 是 SFTP 的 roots），Linux 內的 bind 再 `remount,bind,ro`；remount 失敗就卸載該 bind（fail-closed）。執行中切換唯讀／可寫：key 不同，所以 helper 換上新物件、Linux 重新 bind。
- 對話共用把 `/mnt/cm/<key>` bind 到 `~/.claude/projects`；第一次啟用時把原有對話複製進去（只複製內容，見 `docs/vm.md`）。對話檢視（`conversations`）每次掛上都搬：先把 `~/.claude` 另外 bind 到 `/run/cm-conversations/disk`，搬好正在用的對話才掛上檢視，其餘在背景由 `cm-conversations-migrate` 搬（規則、標記與結果見 `docs/conversation-sync.md`〈搬移（升級）〉）。
- 共用資料夾變動時，對話檢視的規則在檔案伺服器內原地更新，不重新掛載。掛載對話檢視失敗不會停掉 Linux（舊的逐檔同步才會）。
- 對話資料夾由 daemon 決定，只做基本檢查（`realpath` 與 `F_GETPATH` 一致），不存在就以 0700 建立；已經有的 `~/.claude/projects` 不改權限。
- 檢查資料夾可能卡住（例如斷線的網路磁碟），所以每個資料夾同時只有一次檢查（`folder_looks.rs`）：所有帳號、所有重試共用，卡住時最多占住一條執行緒。
- 套用時因為檢查沒過而略過的共用資料夾（不在、被換掉、沒回應；例如開機後才掛上的外接磁碟）記在這次開機的 `Machine.missing`。Linux 執行時每 5 秒再檢查它們一次（`late_folders.rs`，各自最多 5 秒），有任何一個通過就整個重新套用，所以資料夾回來後執行中的帳號自己掛上，不必重開或改設定。還沒回來的每次只多一次檢查；規則不允許的永遠不會通過，不會反覆套用。對話檢視的兩個資料夾，以及 Linux 沒掛上的檢視，也由它再試，時間見 `docs/conversation-sync.md`〈晚一點才掛上〉。測試：`tests/lifecycle/shares.rs` 的 `a_folder_missing_when_the_shares_were_applied_comes_back_by_itself`，daemon 端見 `docs/data-model.md`〈共用資料夾規則〉。

## 出口 IP

- 有兩個出口：一般網站看到的（下面三個服務）與 Claude 看到的（`claude.ai`）。通常是同一個，按網站分流的代理就不是；算數的是 Claude 的，沒有帳號經它用 Claude 時是一般網站的。
- 從 Mac 經同一個代理查：`reqwest` 以 `socks5h://`（名稱交給代理解析）設定唯一的 proxy，因此不會讀系統代理，也不會直連。不是 SOCKS5 的代理、以及經前置節點的 SOCKS5，這個 proxy 是它在 127.0.0.1 上的 Xray-core（daemon 提供，檢查期間持有它）。Xray-core 對 CONNECT 一律先回成功，節點連不上時才關閉連線，所以「回了成功卻沒有任何回應就關閉」歸為 `proxy_unreachable`。地理位置快取與隱藏代理的識別用節點設定的金鑰，不用 127.0.0.1 的位址。
- 查詢前先用 `cm-netstack` 的 SOCKS5 client 對第一個查詢服務做一次 CONNECT（`connect_domain`，名稱交給代理）：代理連不上、帳密被拒、拒絕連線、逾時都在這裡分辨出來（`ExitIpError::Proxy(ConnectError)`），reqwest 自己的錯誤分不出這些。
- TLS 用 rustls，只信任編進程式的 Mozilla 根憑證（`webpki-root-certs`），不用 macOS 的驗證器：它可能自行連網查詢憑證狀態，而那不經代理。每個服務都一樣。
- 一般網站看到的（`check_exit_ip_with`）：依序問三個彼此無關的服務，任何一個失敗（沒回應、錯誤狀態碼、回應裡沒有位址）就問下一個：
  1. `https://www.cloudflare.com/cdn-cgi/trace`（`ip=`、`loc=`，有國家）。
  2. `https://api.ipify.org`（只有 IP）。
  3. `https://checkip.amazonaws.com`（只有 IP）。
- 代理正常（CONNECT 成功）但三個都失敗：`ExitIpError::ServiceUnavailable(ServiceFailures)`，依序列出每個服務的原因。這和代理故障不同，daemon 應對應到自己的錯誤碼，而不是 `proxy_timeout`。
- Claude 看到的（`check_claude_exit_with`）：`https://claude.ai/cdn-cgi/trace`，和第一個服務同一種頁面。照帳號的路去問：先用 `cm_netstack::look_up` 經代理問帳號用的 resolver，再以 `socks5://` 讓代理連查到的 IPv4 位址，TLS 仍驗證 `claude.ai`。代理的規則可能把名稱與位址分到不同出口，用 `socks5h://` 問到的就不是帳號的。整個最多 10 秒。
- 哪個算數、什麼時候問 `claude.ai`（`ExitWatch`，每個代理一份，只在記憶體裡）：一般網站的每次都問，`claude.ai` 該問的時候同時問；都沒問過、代理失敗後（`doubt`，daemon 在代理斷線時也叫它）、一般網站看到的位址變了、它們忽然都沒有回應，或上次問過滿一段時間（`new` 給的，daemon 用一小時）才該問，`is_test` 一律問；同時來的查詢共用一次。沒有回應時連續試 3 次就放慢，一段時間內最多 6 次。Claude 看到的一直算數，直到一般網站的位址變了而 `claude.ai` 問不到；兩邊在不同國家（`Exits::is_split`）時，那樣也仍算數。沒有帳號經它用 Claude 時叫 `look_without_claude`：只問一般網站的，`claude.ai` 連名稱都不查，之前問到的留著。一般網站的三個都失敗、`claude.ai` 有回答時，出口就用它的，在該再問以前也一直算數；這時一次查詢最多等一般網站 15 秒，`Exits::others` 是它們上次說的。規則的理由見 [proxies.md](proxies.md)〈以 Claude 看到的出口為準〉。
- 請求只有 `GET`、`host` 與 `accept: */*`（HTTP/1.1），沒有 User-Agent、cookie，也沒有任何帳號的資料，問位置的服務也一樣；不跟隨轉址；每個服務連線 10 秒、整體 15 秒（三個都逾時最多約 45 秒）；回應上限 16 KiB。
- 帳密以 URL 的 userinfo 交給 reqwest（會百分比編碼），不寫進任何 log。
- 出口在哪裡（`GeolocationService::location_for_ip`）：經同一個代理、以同樣的憑證規則問 `ipwho.is`，沒有可用的答案時改問 GeoJS（`get.geojs.io`），只給它們出口位址。合計每秒最多一個請求；同一個位址的答案留 24 小時，沒有時區的只留 1 分鐘，`proxy.test` 一律重問。daemon 拿它決定帳號的時區，見 [proxies.md](proxies.md)〈時區與語言跟隨代理〉。

## 錯誤

`InstanceError` 以 `thiserror` 定義並保留原始錯誤。常用的幾類：

| 變體 | 何時 |
|---|---|
| `NotCreated`／`AlreadyCreated`／`UnknownFiles` | 帳號檔案的狀態不符合要求 |
| `DiskLocationMissing { root, source }` | 帳號磁碟的位置不在，或不是原來的那一個（見〈帳號的檔案〉）；`source` 是原因 |
| `NoBaseImage` | 還沒安裝 Linux 基底映像 |
| `Busy`／`NotRunning`／`ShutDown` | 目前狀態不允許這個操作 |
| `NoProxy` | 沒有代理：不開機；`check_exit_ip` 也不查 |
| `StartFailed(Failure)`／`StoppedWhileStarting` | `ensure_ready` 等到的結果 |
| `ProvisioningFailed` | `claude` 工作階段等不到 Claude Code |
| `ClaudeVersionUnreleased(版本)` | 固定的 Claude Code 版本不存在（佈建狀態 `Unreleased`）；`claude` 工作階段直接收到，不重試 |
| `ClaudeVersionSwitchFailed { version, message }` | 已裝的 Claude Code 換不成固定的版本（佈建狀態 `SwitchFailed`）；`claude` 工作階段重試一次後收到 |
| `InvalidProject{path, reason}` | 輸入不合格；`reason` 另有 `Changed`（路徑已不是那個資料夾）、`Replaced`（同名的另一個資料夾）、`Unresponsive`（5 秒沒回應） |
| `InvalidTimezone`／`InvalidLocale` | `set_environment` 的值格式不合格，或 Linux 不認得它 |
| `Vm`／`Guest`／`Network`／`Disk`／`Seed`／`Image`／`ExitIp`／`Io` | 底層錯誤，保留來源 |

## 測試

| 種類 | 位置 | 內容 |
|---|---|---|
| 單元測試 | `src/*` 底部 | 資料夾規則（Claude Manager 自己的資料夾、Linux 自己的路徑）、資料夾身分與被換成 symlink／同名資料夾、5 秒沒回應的資料夾、只由設定算出的移除、唯讀的分享與 bind、重疊判斷、開機後才加入的保護路徑、share key、紀錄檔、帳號資料夾的結構、磁碟的位置（不在、換成別的、標記壞掉、別人讀得到、連結）、建立到一半時位置不見了、OSC、出口 IP 解析與內建根憑證、登入 email 解析、時鐘偵測、閒置判斷、cloud-init 狀態（含失敗模組）、時區與語系的檢查與 script、Windows 共用資料夾的 git 設定（安裝與保留原有設定；以真的 git 數 `git status` 重讀幾個檔案）、下載量計算（只算 VM 的連線）、速率與停滯判斷、重試間隔、安裝輸出的分行與上限、進度的發布與清除、對話查詢 helper（訊框的解析與上限、回覆依編號對應、放棄的呼叫端、逾時與出錯時丟掉，暫停時間；以及用 Mac 的 python3 實際執行 helper：開著的檢查與列表和一次性指令逐位元組相同、失敗也相同、截斷相同、慢的列表不擋開著的檢查、stdin 結束或看不懂請求就退出、用一次性指令的 python3、命令列不含 `claude`） |
| 出口 IP | `tests/exit_ip.rs` | 經 `MockSocks` 與它自己回答的 HTTP 查詢服務：名稱交給代理、trace 沒有位址或失敗時改問 ipify、前兩個都失敗時第三個回答、三個都失敗是 `ServiceUnavailable`（不是代理錯誤）、帳密被拒／拒絕連線／代理不在時各自的錯誤、錯誤訊息不含密碼 |
| Claude 看到的出口 | `tests/exit_ip.rs`、`src/exit_watch_tests.rs` | 送出的每個位元組（沒有 User-Agent 與 cookie）、不跟隨轉址；`claude.ai` 的名稱經代理問 resolver、代理只收到 IPv4 位址，它不回答或回了別的時用一般網站的，分流時用它的，一小時內不重複問（只放行 `claude.ai` 的代理也是），同時來的查詢共用一次，出口變了與代理恢復後立刻問 |
| 實機出口 IP | `tests/real_exit_ip.rs`（`#[ignore]`） | 經 `CM_TEST_PROXY` 指定的 SOCKS5 代理，真的問每個查詢服務各一次：請求不說是誰問的，照樣有答案；看到的出口位址不印出來 |
| 內附套件 | `src/packages/`（單元測試） | 兩份鎖定清單都合格、拒絕夾帶 shell 字元或路徑的清單、檔案被換掉或少了就拒絕、簽章清單必須剛好是鎖定的檔案；apt 來源改寫以主機的 `sh`／`awk`／`sed` 實際執行（deb822 與舊格式、只有 `deb-src` 的段落、保留權限、第二次不變）；離線 script 以替身指令實際執行（先驗證再安裝、`--no-download` 等參數、apt 的檔名與 `%3a`、略過較新的套件、失敗時不留暫存檔）；apt 進度行的解析 |
| 實機套件 | `tests/real_packages.rs`（`#[ignore]`） | 真的 arm64 VM，代理拒絕所有目的地：git 與 ncurses-term 只能從內附檔案安裝；檢查版本、手動／自動標記、`Types: deb`、history.log 的 `--no-download`、沒有暫存檔、代理沒看到 Debian |
| 生命週期 | `tests/lifecycle/` | `cm_instance::testing` 的假 `Hypervisor`（讀 seed 取得主機金鑰、以 ARP 驗證閘道已在 `start` 前接上、像真的後端一樣拒絕不存在的共用資料夾，也能模擬拒絕所有分享更新）＋行程內 russh guest（逐一辨識我們送出的 script 並檢查是否該用 sudo，不認得的一律失敗；安裝程式可以成功、失敗或卡住直到收到訊號；`sh -c` 的 script 可以從 stdin 收資料；對話查詢 helper 以同樣的答案回應，也能起不來、亂回或收了請求不回；從不在 Mac 上執行）。71 個測試涵蓋內附套件的離線安裝、失敗時退回 Debian、apt 來源先改寫、重試時略過已裝好的套件、Debian 下載與安裝程式下載的已知大小進度，以及開機、沒有代理時不開機、拿掉代理後 Linux 照常執行但 DNS 什麼都不連、加入進行中的開機、逾時（180／60 秒，暫停時間）、開機中停止、呼叫端放棄的停止與建立、與其他檔案共存的帳號資料夾、強制停止插隊、當機、VM 內關機、主機金鑰不符、佈建與重試（含重試後仍失敗）、下載停滯時 KILL 並重試、失敗後間隔加長的重試、6 次後放棄、閒置與即時修改的閒置上限、磁碟加大、工作階段、共用資料夾（含 Mac 上改名、重疊拒絕、被換成 symlink 或同名資料夾、保留的資料夾消失時仍能移除、helper 拒絕時殺掉 VM、daemon 的保護路徑、執行中切換唯讀）、對話共用、登入 email、喚醒、時區與語系（即時、拒絕、停止時改了下次開機套用）、開機中與執行中丟掉 runtime、對話查詢 helper（一個 helper 回答開著與列表且不算活動、起不來／亂回／卡住到逾時時這一次改用一次性指令並換新的、失敗時的錯誤相同、不擋閒置關機、每次開機一個） |
| 實機 | `tests/real_vm.rs`（`#[ignore]`） | 經公開 API 開一台真的 VM、執行指令、停止 |
| 端對端 | `examples/e2e/` | 真的 VM＋`dev_socks` 跑完 M2 的檢查（見 `docs/checklists/M2.md`），含安裝進度、cloud-init 狀態、時區與語系、唯讀切換、出口 IP 的分類 |
| 測試用代理 | `examples/dev_socks/` | **只供本機測試**：綁 127.0.0.1 並由 Mac 直接連外的 SOCKS5（RFC 1928／1929）；1.2.3.4:5201 是它自己提供的位元組來源／黑洞；`--dns-over-https` 給會改寫 DNS 的網路使用；`--bandwidth` 限制每條連線的下載速度、`--stall-once HOST` 讓第一條連到 HOST 的連線送出 `--stall-after`（預設 8 MiB）後不再有資料，用來測試停滯處理 |

## 安全重點

- 網路：VM 只有接到這個帳號 `NetStack` 的一張網卡；閘道在 `start` 前接上、停止或當機時一定拆掉。沒有代理時閘道沒有出口、Linux 不啟動；執行中拿掉代理（`clear_proxy`）時連線全部重設，之後什麼都不連，不會沿用舊的代理。
- fail-closed：helper 一結束就是 `Failed(Crashed)`；丟掉 runtime 就關閉控制 socket，helper 立刻停 QEMU；主機金鑰在首次開機後不符即中止。
- 共用資料夾：
  - 嚴格的路徑規則（含 Mac 會執行的程式所在的資料夾與 daemon 的保護路徑）；home 取自密碼資料庫。
  - 只接受 daemon 給的正規化路徑與資料夾身分，被換成 symlink 或同名的另一個資料夾都會拒絕並撤下。
  - 移除不依賴任何檔案系統操作，一定先生效；helper 連移除都做不到就殺掉 VM。
  - 每個資料夾的檢查最多 5 秒，失去回應的網路磁碟擋不住其他操作。
  - 唯讀是裝置本身唯讀＋Linux 內唯讀 bind；後者失敗就卸載。
- guest 的輸出引用在錯誤與 log 裡之前，一律收成一行、去掉控制字元與隱形的方向字元、最多 600 字元（`cm_guest::excerpt`）。
- SSH client 拒絕 guest 主動開的任何 channel（session、port forwarding、X11、agent）。
- 本機 SSH 金鑰：只增刪 `authorized_keys` 裡帶 `cm-local-access` 註解的行，以 Linux 使用者身分、不跟隨連結、原子取代；寫完確認其他行都還在，否則放回舊檔（見〈本機 SSH 金鑰〉）。
- 機密：代理密碼只在 `ProxyConfig`（`Zeroizing`）與 reqwest 內；不記錄終端內容、登入網址的查詢字串、OAuth code。
- 輸入上限：紀錄檔 64 KiB、出口 IP 回應 16 KiB、每行 log 2000 字元（安裝程式沒有換行的輸出每 64 KiB 切一次）、`run` 輸出由 `cm-guest` 限制、序列埠 log 由 helper 輪替（見 `docs/vm.md`）。
- 時區與語系：Mac 端先驗證格式，再以單引號跳脫放進 script；Linux 不認得的值回明確的錯誤。
- 查出口與位置的請求不帶 User-Agent、cookie 與任何個資。

## 已知限制

- 佈建依賴官方安裝程式。它內部有約 10 分鐘的下載期限，網路很慢時它自己會失敗；現在會以加長的間隔自動重試（最多 6 次、合計 2 小時）。若整個網路都比每秒約 32 KiB 還慢，重試也做不完。
- 停滯判斷看的是 VM 那張網卡的所有連線；安裝期間 Linux 裡若有其他下載（例如 unattended-upgrades），會被算成進度，停滯判斷會晚一點才觸發（2 小時上限仍然有效）。
- `Packages` 步驟仍是固定的 20 分鐘上限（它有一大段時間是在等 apt 的鎖，不能用網路進度判斷）。
- 內附套件依目前釘的基底映像（20261021-2638）計算。之後換成較新的映像時，若映像裡的 `perl-base` 等套件比內附的 perl 新，離線安裝會失敗並退回 Debian；換映像時要以 `packages.py pin --image <新版本>` 重新釘選。
- 下載進度的檔案大小要多問兩個很小的 manifest（和安裝程式自己問的一樣，經同一個代理）。
- 出口 IP 查詢只依內建根憑證驗證 TLS，沒有撤銷檢查（webpki 不做 OCSP／CRL）。三個服務都逾時時，一次檢查最多約 45 秒；之後才問 `claude.ai` 的，再加 10 秒。
- reqwest 只接受放在 proxy URL 裡的 SOCKS 帳密，所以每次檢查時密碼會被複製進 reqwest 的設定（無法清零），檢查結束即釋放。錯誤訊息與 `Debug` 不含密碼（有測試）。
- 共用資料夾的 TOCTOU：檢查以 fd 進行，但 helper 以路徑重新開啟，兩者之間仍有極短的空檔；已分享的資料夾之後被換掉，要到下一次套用（設定變更或開機）才會撤下。
- 移除正在使用的共用資料夾，VM 內使用它的程序會壞掉（同 `docs/vm.md`）。

## daemon 需要對應的項目

`cm-instance` 這一側已完成；以下是 daemon（`cm-daemon`、`cm-proto`）接上的方式。

| 項目 | daemon 的對應 |
|---|---|
| `InstanceSpec.protected_paths: Vec<PathBuf>` | 已對應：`mapping::spec` 填入 App 的資料與 log 資料夾、安裝 `claudeN` 指令的資料夾（目前的與這個 profile 預設的）；daemon 自己的 `FolderRules` 用同一份，另外會跟著目前安裝的指令資料夾與帳號磁碟的所有位置即時更新 |
| `InstanceSpec.disk_roots: Vec<PathBuf>`、`InstanceRuntime::set_disk_roots(roots)` | 已對應：`disk_locations` 裡的每個位置，不論有沒有帳號使用。位置有增減時，新的清單和共用資料夾的設定一起交給每個帳號（`SharingTarget`），在資料夾之前套用 |
| `InstanceSpec.disk_location`、`InstanceRuntime::set_disk_location(location)`、`InstanceError::DiskLocationMissing` | 帳號只記位置的 id，daemon 每次啟動帳號前依 `disk_locations` 重新查出路徑交給 runtime，所以改過路徑的位置下次啟動就用新的。查不到的 id 不會當成資料資料夾，帳號會啟動失敗。`DiskLocationMissing` 對應 `disk_missing`，原因見下方〈磁碟不在時〉 |
| `Project.identity: FolderIdentity { file_id, birth_ns }` | 已對應：以 `cm_platform::inspect_folder` 得到的正規化路徑與身分填入 |
| `Project.read_only` | 已對應：只能讀取這個資料夾的帳號（`folder_access.is_read_only`，`FolderView.readOnly`）傳 `true`，其他能存取的帳號都可寫；`folder.setReadOnly`、`folder.setAccess`、刪除帳號都會在回應前重新套用到執行中的帳號（`sharing::sync` → `SharingTarget.folders[].read_only`） |
| `InstanceRuntime::set_environment(timezone, locale)` | 已對應：`instance.update` 改時區或語系時先呼叫（執行中立刻套用；套用不了時回錯誤、什麼都不存、把舊的值放回 runtime），還原備份時也對既有帳號呼叫 |
| `InstanceRuntime::has_timezone()` | 已對應：Linux 起來後、帳號開放前問一次（`region/gate.rs`） |
| `InstanceError::InvalidTimezone(_)`／`InvalidLocale(_)` | 已對應：`ErrorCode::InvalidTimezone`（參數 `timezone`）／`InvalidLocale`（參數 `locale`） |
| `Rejection::Changed`／`Replaced`／`Unresponsive`（`InvalidProject` 的原因） | 已對應：`Changed`／`Replaced` → `folder_changed`（提示重新共用）、`Unresponsive` → 新的 `folder_unresponsive`（磁碟沒有回應）、`Unavailable` → `folder_missing`／`not_a_directory`／`folder_access_denied`、`CoversLinux` → `folder_replaces_linux`（參數 `linux_path`）；其餘仍是 `folder_forbidden` |
| `InstanceRuntime::install_progress()` → `Option<InstallProgress>` | 已對應：`SetupState::Running { step: ClaudeCode | Packages, progress? }`，`SetupProgress { attempt, bytes, bytesPerSecond, retryInSeconds?, done?, total? }`（`runtime/real/setup.rs`、`mapping.rs`）；換步驟立刻送，只有進度改變時每個帳號每秒最多一則。2026-10-22：`Packages` 步驟從 Debian 下載時也帶進度，`done`／`total` 來自 `InstallProgress.file` |
| `Deps.packages: Option<OfflinePackages>` | 已對應（2026-10-22）：macOS 的 `runtime/real/packages.rs` 找 App 的 `Resources/linux-packages`（開發版用 `target/linux-packages/<arch>`）；Windows 的 `runtime/real/windows.rs` 用 `linux/assets.json` 的 `setup_packages`，每個都要在簽章清單裡；找不到或不符時記一則 log、帳號照常從 Debian 下載 |
| `ExitIpError::ServiceUnavailable(ServiceFailures)` | 已對應：`proxy_check::exit_ip_error` → 新的 `exit_ip_unavailable`（參數 `proxy`、`detail`） |
| `ExitIpService.second_fallback_url`、`claude_url` | 已對應（測試的 `exit_ip_service()`） |
| `ExitWatch`、`Exits` | 已對應：每個代理一份（`region/mod.rs`），代理或它經過的前置改了設定就換新的；`proxy_check` 用算數的那個出口查位置、寫 `ProxyCheck`，還沒儲存的設定各用一次性的一份 |
| `ExitIpSource::AmazonCheckIp` | 不需要：daemon 不顯示來源 |
| `InstanceRuntime::set_local_ssh_keys(keys)`、`recorded_ssh_identity(dir)`、`InstanceError::LocalSshKeys(_)` | 已對應（2026-11-09）：`ssh_access/guest.rs` 依帳號排隊呼叫，開啟／關閉時與每次啟動完成後各對帳一次（開啟的帳號給它那一把，其他給空清單）；`ssh_access/hosts.rs` 用 `recorded_ssh_identity` 寫設定段與 `known_hosts`。錯誤：`TooManyKeys`／`InvalidKey` → `internal`，`InvalidHostKey`／`Reverted`／`Unsupported` → `guest_unreachable`（`Unsupported` 另帶 `reason`）；沒有專屬的錯誤碼 |
| `InstanceSpec.lan_access`、`InstanceRuntime::set_lan_access(enabled)` | 已對應（2026-11-14）：`mapping::spec` 帶入帳號存的值；`instance.update` 的 `lanAccess` 改變時立刻呼叫（不論 Linux 有沒有在執行，不標 `pendingRestart`），還原備份時對既有帳號呼叫（一律關閉），`system.reset` 對留下的帳號呼叫（關閉）。實際套用的帳號在 log 記一行 info（帳號 id 與開關） |
| `InstanceSpec.claude_version`、`set_claude_version`、`claude_code()`、`Provisioning::Unreleased`、`InstanceError::ClaudeVersionUnreleased` | 已對應（2026-11-26）：`mapping::spec` 帶入帳號的 `claude_version`；`instance.update` 改了它時經 `config_changed` 呼叫 `set_claude_version`（下次啟動套用），執行中標 `pendingRestart`；`follow.rs` 在 Linux 就緒時把 `claude_code()` 送成 `InstanceStatus.claudeCode`（停止時清掉）；`Unreleased` 與 `ClaudeVersionUnreleased` → `claude_version_unavailable`（參數 `account`、`version`） |
| `InstanceEvent::Warning` 中 `installing Claude Code: …; trying again in N s` | 以進度呈現：等待重試時 `progress.retryInSeconds` 每秒倒數（`bytesPerSecond` 為 0），介面可顯示「下載停滯，N 秒後重試」；原因的文字只在 log（cm-instance 已以 `tracing::warn!` 記錄） |

### 磁碟不在時

帳號的 Linux 磁碟在別的位置時（`docs/data-model.md`〈帳號磁碟的位置〉），那個磁碟可能沒接上、換了路徑、被系統拒絕，或睡著、壞掉而沒有回應。daemon 這邊在 `crates/cm-daemon/src/disk_locations/`。

- **什麼時候看**：daemon 啟動後每個位置看一次；帳號啟動前（`RealAccount::find_disk`）、`diskLocation.list` 與 `diskLocation.recheck` 各看一次；不在的位置每 5 秒再看一次，直到回來。在的位置不會定時去看，磁碟可以休眠：每 5 秒只問系統記著的掛載表（Windows 是磁碟機代號對應的裝置），不碰任何磁碟；某個位置所在的磁碟連著兩次都和上次看的時候不同，才看那一個位置（`disk_locations/mounts.rs`）。電腦睡醒時磁碟會短暫消失，第二次已經回來就什麼都不說。
- **怎麼看**：讀 `location.json` 核對 `id` 與 `profile`，再核對這個位置上每個已建立帳號的檔案都在。每次都在自己的執行緒上（不用 tokio 的 blocking 執行緒，daemon 結束時會一直等它們），同一個位置同時只有一次，問的人一起等；各自最多等一段時間（啟動帳號 30 秒，列表 10 秒，定時 5 秒，磁碟換了而看的 30 秒），也可以提早放棄。等不到算 `unreadable`，之後才來的答案一樣算數。一個位置沒有回應時，別的位置與別的帳號照常。
- **原因**：`not_connected`（磁碟沒接上，或那個路徑上是別的磁碟）、`folder_missing`（磁碟在，資料夾不在或不再是這個位置）、`refused`（macOS 拒絕背景服務，`EPERM`）、`no_permission`（資料夾本身的權限）、`unreadable`（其他錯誤或沒有回應）。後三種附上系統的錯誤，不會說成「不在」。
- **帳號**：啟動失敗回 `disk_missing`，不下載、不建立任何東西，也不改用資料資料夾。`InstanceStatus.diskMissing` 說明原因與從什麼時候開始；磁碟回來後自己消失，因為它而啟動失敗的帳號回到「已停止」。搬移中的帳號由搬移負責。
- **重新指定**（`diskLocation.relocate`）：選的資料夾裡要有同一個 `id` 的位置，而且那個位置上每個帳號的檔案都在，否則回 `disk_location_unusable`（`not_here`）。只改路徑，不搬、不建立、不刪除檔案，同一個位置上的帳號一起恢復。那裡有帳號在執行、或正在匯出、還原時回 `busy`，有搬移用到它時回 `disk_move_in_progress`。兩個磁碟互換了代號時，兩個位置的路徑一起互換。
- **選資料夾**（`diskLocation.check`、`diskLocation.setDefault`、搬移的目的地）：規則在 `cm_platform::check_disk_folder`；daemon 交給它 Claude Manager 自己的資料夾、`claudeN` 指令的資料夾與帳號看得到的每個共用資料夾。資料夾裡是已知位置的複本，而原來的還在（或不能確定不在）時回 `taken`；確定不在時當成重新指定。

2026-10-14 晚間：以上全部已對應，並有測試（`runtime/real/mapping.rs`、`runtime/real/setup.rs` 的單元測試，`tests/real_runtime.rs` 的唯讀切換與時區語系，`tests/proxy_check.rs` 的 `exit_ip_unavailable`）。
