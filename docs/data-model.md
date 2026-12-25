# 資料模型

使用者的選擇存在 SQLite（`state.db`）；執行狀態只在 daemon 記憶體中；代理伺服器密碼只在 Keychain。型別定義在 `crates/cm-model`，資料庫存取在 `crates/cm-store`。

## 資料位置

| Profile | 識別碼 | 何時使用 |
|---|---|---|
| `prod` | `dev.zoe.claude-manager` | release build 預設 |
| `dev` | `dev.zoe.claude-manager.dev` | debug build 預設 |

- `CM_PROFILE=dev|prod` 可覆寫 profile（安裝好的 App 忽略，見 `docs/conventions.md`「開發用環境變數」）。
- 資料根目錄：`~/Library/Application Support/<識別碼>/`；log：`~/Library/Logs/<識別碼>/`。
- `CM_HOME=<資料夾>` 把資料根目錄改到別處，log 放在 `<CM_HOME>/logs`（測試與 spike 用；安裝好的 App 忽略）。
- 家目錄取自使用者資料庫（`getpwuid_r`），不看 `$HOME`。
- 所有資料夾權限 0700。

```
state.db              使用者設定
state.db.pre-v<N>     升級到第 N 版前的備份
daemon-state.json     {"cleanShutdown": true|false}
wallpaper.jpg         App 的桌布（JPEG，長邊最多 5120，見 `docs/protocol.md`「桌布」）
components/  downloads/  instances/<uuid>/  conversations/
instances/<uuid>/vm/              帳號的 Linux 磁碟；也可以在別的磁碟上（見下方〈帳號磁碟的位置〉）
instances/<uuid>/avatar.png       帳號頭像（512×512 PNG，見 `docs/protocol.md`「帳號頭像」）
instances/<uuid>/team/  teams/<專案>/tasks/   舊協作的報告與逐字稿；轉換過的專案沿用 `teams/<專案>`（見下方〈協作（crew）〉）
instances/<uuid>/codex-conversations/<對話 id>.jsonl  和 Codex 的對話留在這台電腦上的一份，明文，0600（見 `docs/codex.md`〈留在這台電腦上的對話〉）
instances/<uuid>/conversation-index.json  對話同步關閉時，Linux 上次給的對話列表（0600，見 `docs/conversation-sync.md`〈對話列表〉）
deliveries/           公司交付的帳號副本：下載中的 `<id>.cmaccount.part`、驗證過的 `<id>.cmaccount`，匯入後刪除
chats/<host>/record.json  背景服務保管的對話分頁（0600）：`{format, id, instance, cwd, appVersion, record, revision, createdAt, touchedAt, endedAt?, endedBy?}`，`record` 是 App 的資料，最多 256 KiB；每次變動就整份換掉（先寫 `.staged-*` 再改名）
chats/<host>/images/  同一個分頁的草稿與等待中訊息的相片，原樣保存（PNG、JPEG、GIF、WebP）
trash/                刪除中的資料，每次啟動時清空；資料庫裡還有的帳號不清，先放回 `instances/`（〈刪除帳號〉）
run/daemon.lock       單一 daemon 的檔案鎖
run/daemon.pid        目前 daemon 的 pid
run/cm.sock           IPC socket（0600）
run/pids/<pid>.json   daemon 啟動的子程序紀錄
run/chats/<host>/     保管中對話的橋接紀錄 `bridge.jsonl`、`bridge.old.jsonl`（0600，每段 16 MiB）
```

- `run/` 每次啟動時清空，只留鎖與建置名額（`run/host-builds/`，脫離的建置可能還拿著，`docs/host-control.md`〈建置排隊與較低優先順序〉）。`chats/` 跨 daemon 重新啟動保留：啟動時讀回每個 `record.json`，對話都標成已結束（停下時還在執行的是 `daemon_restarted`，先前就結束的照 `endedBy`），不開機；寫到一半的 `.staged-*` 刪掉，讀不懂的資料夾略過。`chatHost.end` 刪掉該分頁的資料夾，已結束 14 天沒被接上或 `update` 也刪除。格式與上限見 `docs/protocol.md`「保管中的對話分頁」。

### 帳號磁碟的位置

帳號的 Linux 磁碟（`instances/<uuid>/vm/`）可以放在資料資料夾以外的地方，例如另一個磁碟。放的地方是使用者選的資料夾裡的一個專用資料夾，稱為「位置」：`<選的資料夾>/Claude Manager Linux`（`dev` 是 `Claude Manager Linux (dev)`），只有使用者自己能存取（0700；Windows 是只給使用者的 DACL）。

```
location.json         {"format": 1, "id": "<位置的 uuid>", "profile": "prod"|"dev"}（0600）
<帳號 id>/            等於 `instances/<uuid>/vm/`，檔名相同
.moving-<帳號 id>/    搬移中的複本，比對過才改名為 `<帳號 id>/`；資料資料夾裡是 `instances/<uuid>/.moving-vm/`
.trash/               要刪除的資料夾先改名成這裡的 `<帳號 id>-<毫秒>/` 再刪；資料資料夾裡是 `trash/`
.cm-export-<uuid>/    匯出帳號副本時的暫存（見下方），匯出結束就刪除；資料資料夾裡在 `account-archive-export/`
```

- 只有 `vm/` 可以在別的位置。`instance.json`、`keys/`、對話與頭像一律留在資料資料夾的 `instances/<uuid>/`，所以磁碟沒接上的帳號不會被當成還沒建立的帳號。
- 沒有設過位置的帳號，磁碟在資料資料夾，和以前相同；升級時不動任何檔案。
- 有哪些位置、每個帳號用哪一個，存在資料庫（見下方〈`disk_locations` 與 `disk_moves`〉）。帳號以 id 參照位置，所以磁碟機代號或掛載點變了，只要改那個位置的路徑。
- 匯出照樣含 Linux：從帳號真正的位置讀磁碟；位置不在，或啟動過的帳號（有 `instance.json`）找不到磁碟時（放在資料資料夾的也一樣）回 `disk_missing`，絕不做出沒有 Linux 的副本；副本也不能存進任何位置的專用資料夾（`docs/protocol.md`「帳號副本」）。
- 匯出要暫存一到兩份帳號磁碟的未加密複本。帳號的磁碟在別的位置、而且那個磁碟放得下時（照 `crates/cm-instance/src/archive_export/space.rs` 算，另留 1 GB），暫存在那個位置的 `.cm-export-<uuid>/`，和帳號的資料夾並排。放不下、20 秒內讀不出剩多少空間、那裡建不了資料夾（例如磁碟變成只能讀），或帳號的磁碟就在資料資料夾時，暫存在資料資料夾的 `account-archive-export/`。
- 匯出成功、失敗或取消，都連那個資料夾一起刪掉。暫存在別的位置時，先在資料資料夾的 `account-archive-export/<uuid>.json` 記下是哪個位置、哪個資料夾；背景服務中途被結束時，下次啟動或下次匯出照這筆紀錄刪。位置不在就留著紀錄，等它回來再刪。沒有紀錄的 `.cm-export-*/` 可能是別的電腦正在用的，一律不動。匯出時開的維護 VM 在 `instances/<uuid>/`，也在這時刪（`docs/instance.md`〈維護 VM 的資料夾〉）。
- 副本寫完以前，在使用者選的資料夾裡叫 `.cm-export-<uuid>.part`（已加密），寫完才改成他取的名字。同樣先在 `account-archive-export/<uuid>.json` 記一筆，也記下那個磁碟掛在哪裡；寫完、失敗或取消就撤掉。背景服務中途被結束時，下次啟動或下次匯出照這筆紀錄刪，只刪那一個檔案：那個名字已經是資料夾或連結時不動它，只撤掉紀錄；磁碟不在就留著紀錄。
- 匯入的帳號先放在資料資料夾；偏好 `newAccountDiskLocation` 設了位置時，匯入完成後接著搬過去，沒搬成就留在資料資料夾，照樣能用。
- 要刪除的資料夾先在同一個磁碟上改名進 `.trash/`，再於背景刪除；中斷後怎麼接著做見〈`disk_leftovers`〉。
- 帳號的磁碟可以從一個位置搬到另一個（步驟見〈`disk_locations` 與 `disk_moves`〉）。搬移建立或留下的資料夾裡有標記 `.cm-move.json`：`{"format": 1, "account": "<帳號 id>", "move": "<搬移的 uuid>", "state": …}`，中斷後靠它認出那是哪個帳號、哪次搬移的。

| `state` | 這個資料夾是什麼 |
|---|---|
| `copying` | 還沒換上的複本，從來不是帳號的磁碟 |
| `current` | 新位置的那一份。資料庫切換**以前**就寫好，刪掉舊的以前才拿掉 |
| `left` | 切換以後留在原位置的舊的那一份。搬回時，資料庫切回**以前**先拿掉 |

所以資料庫指著的那一份不會標著 `copying` 或 `left`。唯一的例外是斷電把資料庫的切換收回：原來的那份又是帳號的磁碟，`left` 由下次啟動的收拾先拿掉。標記只說明資料夾是誰的；能不能刪一律由資料庫決定（見〈`disk_locations` 與 `disk_moves`〉）。`current` 與 `left` 的修改時間也有用：寫下它的時候任何 Linux 都不能再寫那一份，所以裡面有比它新的檔案，就是後來又有人用過。

電腦的時鐘可能不準，所以從資料資料夾以外的位置啟動 Linux 以前，那一份有標記的話先改寫，說明它有人在用（`disk_move::note_starting`；寫不進去只記 log，照常啟動）：

- 標記是這台電腦還沒收完的那次搬移的（`disk_moves` 有這一筆），而且是 `current`：加上 `"started": true`。比標記新的檔案從此可能是這台電腦自己寫的，不當成別人用過。
- 標記是其他搬移的，也就是別台電腦搬來或留下的：`move` 換成帳號自己的 id，`state` 不變（`copying` 換成 `current`）。沒有哪次搬移的 uuid 會等於帳號的 id，所以做那次搬移的電腦不論檔案的時間都不會刪它。格式沒有變，舊版 App 讀到的就是一次它不認得的搬移。

## 資料表

開啟資料庫時設定 `foreign_keys=ON`、`journal_mode=WAL`、`busy_timeout=2000`。遷移檔在 `crates/cm-store/migrations/`，依 `crates/cm-store/src/open.rs` 的 `MIGRATIONS` 清單**依位置**執行：資料庫的版本是已執行的遷移數（SQLite `user_version`），不是檔名的編號。新的遷移一律加在清單最後，不得插進中間或改變既有順序；檔名編號只是名字，跳號（沒有 `0035`）也不影響版本。已發布的順序：第 1–33 版是 `0001`–`0033`，第 34 版 `0034_conversation_labels.sql`，第 35 版 `0036_task_limit.sql`，第 36 版 `0037_instance_avatar.sql`，第 37 版 `0038_team_messaging.sql`，第 38 版 `0039_task_limit_range.sql`，第 39 版 `0040_conversation_index.sql`，第 40 版 `0041_fullscreen_option.sql`，第 41 版 `0042_work_orders.sql`。各檔內容：`0001_init.sql`；`0002_folder_writer.sql` 加上 `folder_access.is_writer`，第 17 版遷移 `0017_folder_read_only.sql` 改成 `is_read_only` 並刪除 `is_writer`；`0006_mcp.sql` 加上主機 MCP 的兩張表；`0007_vm_mcp.sql` 加上 VM 原生 MCP 清單快取，見下方；`0003`–`0005` 曾為已移除的 Android 功能加上欄位，第 11 版遷移把這些欄位與 `license_acceptances` 表一併刪除；`0015_hardware.sql` 加上 `instances.hardware`；`0018_ssh_access.sql` 加上 `ssh_access`；`0026_lan_access.sql` 加上 `instances.lan_access`；`0032_claude_options.sql` 加上 `instances.claude_options`；`0029_managed_accounts.sql` 加上 `proxies.hidden`、保護隱藏代理伺服器的 trigger 與 `managed_accounts`；`0033_company_proxies.sql` 加上 `company_proxies` 與鎖住它們代理的 trigger；`0034_conversation_labels.sql` 加上 `conversation_labels`；`0036_task_limit.sql` 加上 `instances.task_limit`，`0039_task_limit_range.sql` 把它的範圍放寬到 1–1024；`0037_instance_avatar.sql` 加上 `instances.avatar`；`0038_team_messaging.sql` 加上 `team_jobs.parent_conversation` 與 `team_notifications`；`0040_conversation_index.sql` 加上 `conversation_project_order` 與 `conversation_links`；`0045_copy_checks.sql`（接在 `0044` 之後）加上 `copy_checks`，`0046_copy_watch.sql` 把它的 `pending` 換成 `watching`（重建表，既有的列照搬）並加上 `copy_restrictions`；0045 已在測試版套用過，所以不再改它；`0047_host_control_for_everyone.sql` 刪掉 `mcp_enabled` 裡內建 `host` 的列（每個帳號都有）；`0048_build_place.sql` 加上 `instances.build_place`；`0049_team_quota.sql` 加上 `team_quota` 與 `team_jobs.avoid_worker`；`0049_remote.sql`（第 49 版，和 `0049_team_quota.sql` 同號，後合併所以排在它後面）加上手機遙控的 `remote_phones` 與 `remote_audit`（`docs/daemon-chat/remote.md`）；`0050_remote_notifications.sql`（第 50 版）加上 `remote_phones.notify_failed`（既有的列照 `notify_needs_you`）與 `notify_detailed`（既有的列為 0），通知偏好因此整份留過重新啟動；`0051_remote_removals.sql`（第 51 版）加上 `remote_removals`：掃了這台電腦的 QR 碼登入會員、卻沒配對成功的手機，daemon 要請帳號伺服器移除它們，跨重新啟動重試（`docs/daemon-chat/remote.md`〈配對流程〉）；`0052_remote_accounts.sql`（第 52 版）加上 `remote_phones.can_start_stop`（「啟動與停止帳號」開關的副本，鑰匙圈為準）、`notify_quota_reached`、`notify_quota_restored`（既有的列三個都是 0：當時的手機不認得它們）與 `remote_quota_alerts`（見〈額度與交接〉）；`0053_folder_task_shares.sql`（第 53 版，發布分支原本叫 `0050`，排在手機遙控的四個之後）加上 `folder_access.task_change`、`task_leader`、`task_job`、`task_label`、`task_at`：協作自動共用資料夾時記下是哪次協作（`docs/delegation.md`〈自動共用資料夾〉）；`0054_team_parent_desktop.sql`（第 54 版）加上 `team_jobs.parent_desktop`：父對話在桌面版（既有的列為 0）；`0055_team_user_messages.sql`（第 55 版）讓 `team_notifications.kind` 多收 `user_message`：使用者在 Claude Manager 傳給協作對象的話（重建表，既有的列照搬）；`0056_claude_version.sql`（第 56 版）加上 `instances.claude_version`（既有帳號為 `NULL`，跟著最新版）；`0057_role_teams.sql`（第 57 版）加上角色團隊的九張表並重建 `team_jobs`，見〈角色團隊〉；`0058_team_moves.sql`（第 58 版）加上 `team_jobs.avoid_cause`（離開 `avoid_worker` 的原因，`TeamHandoverCause` 的線上名稱）與 `team_jobs.failed_members`（自上次報告後一直失敗的成員，JSON 陣列 `account:<uuid>`／`agent:<id>`，沒有時 `NULL`），daemon 重新啟動後換人的原因與失敗過的成員照樣在（既有的列都是 `NULL`）；`0059_member_choices.sql`（第 59 版）加上 `team_members.model`、`effort`（每個指派自己的模型與強度，見〈角色團隊〉；既有的列 `NULL`，照角色）與 `team_jobs.asked_model`、`asked_effort`（任務自己要的模型與強度；從沒跑過的任務照抄 `model`／`effort`，跑過的是 `NULL`）；`0060_team_dispatch.sql`（第 60 版）加上協作自動調度第 1 階段的欄位與表，見〈協作自動調度〉；`0061_team_integration.sql`（第 61 版）加上第 2 階段的整合分支、合併佇列、驗收清單與任務的連結，並重建 `team_job_history`、`team_notifications` 收新的種類（資料照搬），見〈協作自動調度第 2 階段〉。`0065_engines.sql` 加上 `instances.engine`、`crew_members.engine`（`NULL` 跟著帳號）、`engine_sign_ins`（每個帳號上次讀到的兩個登入，`ClaudeEngines` 的 JSON，只有 email 與狀態）與 `conversation_engines`（對話自己選的引擎，刪除對話時一起刪，所有帳號的都刪）。`0066_engine_last.sql` 加上 `conversation_last_engines`（對話上次執行的引擎，同樣跟著對話刪）與 `engine_unverified`（授權後還沒核對的登入與它該是的 email）。`0069_remote_terminal.sql` 加上 `remote_phones.can_terminal`（「終端機」開關的副本，鑰匙圈為準，既有的列為 0）、`remote_phones.features`（手機最後一次 `computer.get` 宣告的功能字，以空格分隔，只收英數字，最多 256 位元組，既有的列為空字串）與 `remote_audit.amount`（終端機按了幾個鍵、送出文字的字數級距，其他為 `NULL`；不記內容）。`0072_plugin_grants.sql` 加上 `plugin_grants` 與 `plugin_grant_refusals`（授權會話的紀錄，見下方）。`0076_claude_models.sql` 加上 `claude_models`，`0077_engine_offers.sql` 加上 `engine_offers`，都見下方。`0078_proxy_fronts.sql` 加上 `proxies.front_id`（先經過的代理，既有的列為 `NULL`）、它的索引，以及不讓隱藏代理當前置的三個 trigger（[proxies.md](proxies.md)〈先經過哪個代理〉）。`0079` 加上 `instances.region_follow`、`region_proxy_id`、`region_before`（時區與語言跟不跟隨代理的出口，既有的列都是 `NULL`，也就是還沒定；[proxies.md](proxies.md)〈時區與語言跟隨代理〉）。`0080_disk_locations.sql` 加上 `disk_locations`、`disk_moves` 與 `instances.disk_location_id`（帳號的 Linux 磁碟在哪個位置，見下方〈`disk_locations` 與 `disk_moves`〉）。`0081_codex.sql`（第 81 版）加上 `instances.has_claude`、`has_codex`（帳號有哪一家，既有帳號都只有 Claude）、`codex_accounts`、`codex_threads`（見下方），以及 `crew_members.provider` 與 `crew_goals.lead_provider`（既有的列都是 `claude`）。時間戳記一律為 Unix 毫秒。

### `meta`

| 欄位 | 說明 |
|---|---|
| `key`、`value` | 目前只有 `next_slot`：下一個帳號拿到的編號，只增不減 |

### `proxies`

| 欄位 | 說明 |
|---|---|
| `id` | UUID v7 |
| `name` | 不分大小寫唯一 |
| `host` | 網域（ASCII／punycode 形式）、IPv4 或 IPv6；不是 SOCKS5 時是節點的位址，經前置節點的 SOCKS5 是出口的位址，這兩種只供顯示與出口檢查 |
| `port` | 1–65535 |
| `has_credentials` | Keychain 裡是否有帳密 |
| `hidden` | `0`／`1`：隱藏的代理伺服器（`0029`），見下方 |
| `protocol` | `socks5`（預設）、`http`、`shadowsocks`、`vmess`、`vless`、`trojan`、`hysteria2`、`wireguard`（`0031`）；不是 `socks5` 的、經前置節點的與先經過別的代理的，經 Xray-core 連線，見 [proxies.md](proxies.md) |
| `detail` | 不含機密的簡述，例如「REALITY · TCP」；可為空（`0031`）。`socks5` 只有經前置節點時才有（`chained`），見 [proxies.md](proxies.md)〈絕不繞過前置節點〉 |
| `front_id` | 先經過的代理（`proxies.id`，`0078`），空的就是直接連線。不能是自己，`ON DELETE RESTRICT`；繞圈與長度由 daemon 檢查，見 [proxies.md](proxies.md)〈先經過哪個代理〉 |
| `created_at`、`updated_at` | |

#### 隱藏的代理伺服器（`0029_managed_accounts.sql`）

公司管理的帳號（`company_proxies`，下方）的代理伺服器是隱藏的：公司設定的，或帳號開始被監控時從使用者自己的代理複製來的。帳號副本裡標為 `hidden` 的代理（在原本的電腦就是隱藏的）匯入時照樣隱藏；0.1.32 以前匯入的副本的代理維持隱藏。其他匯入的代理是一般的代理伺服器。

- 位址、連接埠與帳密只存在鑰匙圈 `hidden-proxy:<uuid>`（Mac 登入鑰匙圈；Windows 認證管理員，以 DPAPI 保護），內容為 JSON `{host, port, username?, password?}`；經 Xray-core 的代理改存帶版本的格式 `{core, host, port}`（`core` 是節點的 Xray 設定片段，host／port 只供出口檢查），舊格式照樣讀得到，總長不超過 2048 bytes。隱藏的列一律 `protocol = 'socks5'`、`detail` 與 `front_id` 為空：協定本身也是資訊。從先經過別的代理的複製時，`core` 是接好的整條路線。資料庫裡只有佔位：`host = 'hidden.invalid'`、`port = 1`（`CHECK` 約束：`hidden = 1` 時只能是這個佔位，所以資料庫裡永遠不會有真正的位址），名稱為中性的 `managed-<32 位十六進位>`。
- `list_proxies`、`proxy`、`proxy_by_name` 只看 `hidden = 0`；連線與匯出帳號副本用 `any_proxy`。一般的 `update_proxy`／`upsert`／`delete_proxy` 碰不到隱藏的列。
- Trigger 讓它只屬於帶它來的那個帳號：別的帳號（新增或修改）與 SSH 伺服器都不能用它，別的代理不能先經過它，那個帳號不能換掉或清除它，`hidden` 只能從 0 變 1，且只在最多一個帳號、沒有 SSH 伺服器使用、沒有代理經過時。違反時以 `proxy_managed` 中止。
- 刪除帳號時一併刪除（`delete_instance` 不論參數），再刪鑰匙圈項目。`system.reset` 同樣刪除它的鑰匙圈項目。
- 設定備份不含使用隱藏代理伺服器的帳號（連同它們的資料夾存取與 TCP 轉發）；還原時備份若提到隱藏的代理伺服器、使用它的帳號，或讓帳號改用它，整份回 `proxy_managed`，什麼都不改。
- 已知限制：看得到這台電腦網路流量的人仍看得到它連到哪個位址；使用者自己把帳號再匯出時，副本以他自己設的密碼加密，裡面帶著真正的位址（標為 `hidden`，匯入後照樣隱藏）。

### `company_proxies`（`0033_company_proxies.sql`）

代理伺服器由公司管理的帳號：它的 Linux 登入過監控清單上的 Claude 席位（`docs/monitoring.md`「公司管理的代理」）。開始監控時就寫入，監控停止後保留，刪除帳號時隨之刪除。

| 欄位 | 說明 |
|---|---|
| `instance_id` | 帳號 UUID，主鍵，外鍵參照 `instances(id)`，`ON DELETE CASCADE` |
| `seat` | 最近一次套用的公司代理屬於哪個席位：席位 email（去頭尾空白、轉小寫）的 SHA-256，64 位小寫十六進位；還沒套用過時為 NULL |
| `proxy_revision` | 那個席位已套用的版本；`seat` 為 NULL 時是 `0` |
| `created_at` | 變成公司管理的時間 |

- Trigger `company_proxy_kept`：這些帳號的 `proxy_id` 只能換成佔位位址的列（公司的新代理或複製的副本，同一個交易裡隱藏），其他更換或清除以 `proxy_managed` 中止。
- 設定備份不含這些帳號；還原時備份提到它們整份回 `proxy_managed`。帳號副本與設定備份都不帶這張表。

### `managed_accounts`（`0029_managed_accounts.sql`）

從公司交付匯入的帳號（`docs/membership.md`「公司交付的帳號」），用來回報匯入結果。0.1.32 起不再接受交付的代理替換（改由郵箱清單，見 `company_proxies`）；`proxy_revision`、`acknowledged_revision` 只留著回報舊版本已套用、還沒回報的版本。

| 欄位 | 說明 |
|---|---|
| `instance_id` | 帳號 UUID，主鍵，外鍵參照 `instances(id)`，`ON DELETE CASCADE` |
| `delivery_id` | 伺服器上的交付 id（UUID 標準寫法），`UNIQUE`：同一份交付不會匯入兩次 |
| `proxy_revision` | 已套用的伺服器代理版本；`0` 是副本自帶的代理伺服器 |
| `acknowledged_revision` | 已回報伺服器的版本，`CHECK` 在 0 與 `proxy_revision` 之間 |
| `reported` | `0`／`1`：已告訴伺服器匯入成功；失敗時之後每次檢查重送 |
| `created_at` | 匯入的時間 |

- 匯入時與帳號在同一個交易寫入（`StagedRestore::manage_account`）。設定備份與帳號副本都不帶這張表；`system.reset` 刪除帳號時隨之清空。

### `copy_checks`（`0045_copy_checks.sql`、`0046_copy_watch.sql`）

每個從檔案匯入的帳號，帳號存在多久就監看多久，以防它裝著這位使用者不能複製的公司席位（`docs/monitoring.md`〈帳號副本〉）。只有匯入在同一個交易寫入（`StagedRestore::watch_copy`；在已監看的帳號上再匯入保留原本的狀態），之後只改不刪（`save_copy_check`），隨帳號刪除。公司交付的帳號、0.1.38 以前匯入的帳號不記在這裡。

| 欄位 | 說明 |
|---|---|
| `instance_id` | 帳號 UUID，主鍵，外鍵參照 `instances(id)`，`ON DELETE CASCADE` |
| `state` | `watching`：可以啟動；`blocked`：裝著受限的席位，不能啟動。0045 的 `pending` 升級成 `watching` |
| `email` | `watching`：上次在 Linux 讀到的 Claude email（還沒讀到時是副本記著的，沒人登入時是空的）；`blocked`：擋下它的席位，必須有。正規化，3–254 字元 |
| `created_at` | 記下的時間 |

### `copy_restrictions`（`0046_copy_watch.sql`）

伺服器上次給的、這位使用者不能複製的席位清單（`GET /v1/monitoring` 的 `restricted`），不隨 Claude Manager 的登入：登出、重新啟動、清單 404 都保留，直到新的清單取代。最多一列；沒有列表示這台電腦從沒拿到過。

| 欄位 | 說明 |
|---|---|
| `id` | 固定是 1 |
| `salt` | 清單的鹽，64 個小寫 hex |
| `hashes` | 每個雜湊（64 個小寫 hex）直接相接，長度是 64 的倍數；空的表示沒有受限的席位（例如白名單上的使用者） |
| `updated_at` | 寫入的時間 |

### `instances`（帳號）

| 欄位 | 說明 |
|---|---|
| `id` | UUID v7 |
| `slot` | `claudeN`、`codexN` 的 N，從 1 開始，唯一且永不重用 |
| `name` | 不分大小寫唯一 |
| `color` | `blue`、`purple`、`pink`、`orange`、`yellow`、`green`、`teal`、`graphite`；未指定時依 slot 輪流 |
| `proxy_id` | 可為空；被使用中的代理伺服器不能刪除（`ON DELETE RESTRICT`） |
| `timezone`、`locale` | VM 內的時區與語系。跟隨代理的帳號由 daemon 依出口寫入（見下三列），還沒確認以前這裡的時區不算數，帳號不會帶著它啟動 |
| `region_follow` | 時區與語言跟不跟隨代理的出口（[proxies.md](proxies.md)〈時區與語言跟隨代理〉）：`timezone` 只跟時區、`both` 都跟、`own` 使用者自己選；`NULL` 是還沒定（既有的帳號，等 App 說）。協定的 `followProxyRegion` 只有 `both`（`true`）與 `own`（`false`），其他兩種不送。`0079` 補上這三個欄位。設定備份與帳號封存只帶跟不跟隨（沒寫就是還沒定），不帶確認：還原、匯入的帳號要由它的代理重新確認 |
| `region_proxy_id` | 出口確認過現在這個時區的代理。等於 `proxy_id` 才算數（`isTimezoneSettled`；自己選的不看它）；代理的位址、連結、帳密或前置變了就清空 |
| `region_before` | 舊帳號沒人說過、先當作只跟時區時，原本的時區。之後 App 說是自己選的就放回去；沒有這回事時為 `NULL` |
| `cpus`、`memory_mib`、`disk_gib` | VM 資源 |
| `hardware` | 這台 VM 對 Linux 呈現的機器身分，JSON（見 `docs/vm.md`「硬體指紋」）。新帳號另外保存 `presentation` 的 CPU／NIC／NVMe／GPU／USB 選型，優先使用較少重複的型號；舊資料缺少此選型時保留原控制器。`0015_hardware.sql` 補上欄位，遷移勾子為既有帳號產生 profile 並保留原本的 MAC |
| `share_sessions` | 已停用（舊的帳號間對話池）；每次寫入仍明確給值，讓舊版讀得回來 |
| `sync_host_sessions` | 這個帳號的對話同步開關（`docs/conversation-sync.md`）。新帳號預設開啟；升級時既有帳號一次性開啟 |
| `lan_access` | Linux 能否從這台電腦直接連到區網的私有位址（`docs/protocol.md`「區網存取」），`0`／`1`。`0026_lan_access.sql` 補上欄位，既有帳號為 `0`；新帳號一律 `0`。還原與匯入的帳號在交易中一律寫入 `0`（`Store::stage_restore`），`system.reset` 把留下的帳號改回 `0`（`Store::erase`） |
| `claude_options` | 這個帳號替每個新的 `claude` 工作階段加上的 Claude Code 啟動參數，JSON 陣列存 id（如 `["chrome", "code-mode"]`；規則見 `docs/protocol.md`「Claude 啟動參數」）。`CHECK` 只收 JSON 陣列；讀寫一律整理成排序、不重複、格式正確的 id，最多 32 個，格式不對的項目丟掉。這一版不認得的 id（較新版本寫入的）照樣保留、不套用。`0032_claude_options.sql` 補上欄位，既有帳號為 `[]`；`0041_fullscreen_option.sql` 給每個帳號補上一次 `fullscreen`（已有就不再加）。新帳號一律是 `["fullscreen"]`（`cm_model::NEW_ACCOUNT_LAUNCH_OPTIONS`）。設定備份與帳號封存都帶著，還原與匯入照原值寫回 |
| `build_place` | 編譯、測試與安裝套件在哪裡跑：`host`（這台電腦，預設）或 `linux`（`docs/host-builds.md`）。`0048_build_place.sql` 補上欄位，既有帳號為 `host`；新帳號一律 `host`。設定備份（`buildPlace`，`host` 時不寫這個鍵）與帳號封存都帶著，還原與匯入照原值寫回 |
| `claude_version` | 帳號固定使用的 Claude Code 版本（`2.1.325` 這種 `x.y.z`，至少 `cm_model::ClaudeVersion::MINIMUM` 2.1.325，App 的對話需要它），並關掉 Claude Code 自己的更新；`NULL`（預設）跟著最新版、讓 Claude Code 自己更新（`docs/instance.md`〈Claude Code 的版本〉）。`CHECK` 只收 `NULL` 或長度 5–20、只有數字與點的文字；讀回時只檢查格式，不檢查最低版本：以後提高最低版本時，既有的固定版本照樣留著（最低版本只在 `instance.create`／`instance.update` 的新輸入檢查）。`0056_claude_version.sql` 補上欄位，既有帳號為 `NULL`；新帳號取 `instance.create` 的 `claudeVersion`。設定備份（`claudeVersion`，最新版時不寫這個鍵；格式不對的值還原成最新版）與帳號封存（帳號紀錄裡的 `claudeVersion`）都帶著，還原與匯入照原值寫回 |
| `engine` | 對話與協作沒有自己選時用誰的登入（`docs/engines.md`）：`auto`（預設）、`cli`、`desktop`。`0065_engines.sql` 補上，既有帳號為 `auto`；設定備份（`engine`，`auto` 時不寫）與帳號封存都帶著 |
| `has_claude`、`has_codex` | 帳號有沒有 Claude、有沒有 Codex（`docs/codex.md`），`0`／`1`；`CHECK` 要求至少一個是 `1`。`0081_codex.sql` 補上欄位，既有帳號為 `1`、`0`；新帳號取 `instance.create` 的 `hasClaude`、`hasCodex`。設定備份（`hasClaude`，有 Claude 時不寫；`hasCodex`，沒有 Codex 時不寫）與帳號封存都帶著：匯入照原值寫回；還原時新增的帳號照備份的，既有帳號補上備份裡有的那一家，已經有的不拿掉 |
| `task_limit` | 「同時進行的任務」：Claude 自己開的子對話與進行中的協作任務合計，這個帳號同時最多幾個；`NULL` 為自動，沒有自己的上限（`docs/delegation.md`〈同時進行的任務〉）。`CHECK` 只收 `NULL` 或 1–1024（`0039_task_limit_range.sql` 從 1–20 放寬：SQLite 改不了欄位的 `CHECK`，所以複製到新欄位、刪掉舊的再改名，原值不變）；寫入時超出範圍的值（來自封存或備份）一律寫成 `NULL`。`0036_task_limit.sql` 補上欄位，既有帳號為 `NULL`；新帳號一律 `NULL`。設定備份（`taskLimit`，自動時不寫這個鍵）與帳號封存都帶著，還原與匯入照原值寫回 |
| `avatar` | 帳號頭像的版本：`instances/<uuid>/avatar.png` 的 SHA-256 前 16 個小寫十六進位字元（`CHECK` 只收這個格式），沒有頭像時為 NULL。圖本身不進資料庫。只有 `Store::set_instance_avatar` 寫它：`update_instance` 與還原既有帳號都保留原值，新增帳號（匯入、還原）寫入它帶來的值。`0037_instance_avatar.sql` 補上欄位，既有帳號為 NULL |
| `disk_location_id` | 帳號的 Linux 磁碟在哪個位置（`disk_locations.id`，見〈帳號磁碟的位置〉）；`NULL` 是資料資料夾，磁碟在 `instances/<uuid>/vm/`。只在新增帳號與搬移切換時（`Store::switch_disk`、`switch_disk_back`）寫入：`update_instance` 與還原既有帳號都保留原值。`0080_disk_locations.sql` 補上欄位，既有帳號為 `NULL`；新帳號（包括還原時新增的）取偏好 `newAccountDiskLocation`，匯入的帳號副本一律為 `NULL`。設定備份與帳號封存都不帶 |
| `sort_order` | 顯示順序，新帳號排在最後 |
| `created_at`、`updated_at` | |

`sync_host_sessions`、`share_sessions`、`claude_options`、`claude_version` 與 `engine` 只對 Claude 有用。帳號沒有 Claude 時照樣有值（新帳號是預設的，移除 Claude 的是原本的），沒有人讀，也不能改；加回 Claude 以後照它們的。

Linux 的 `instance.json` 可另存 `network_identity`。一般帳號缺省時沿用 CM UUID 產生虛擬網卡位址；schema 3 的副本則保留來源網路識別，避免新 CM UUID 與既有 Linux 網路設定不符。再次複製時沿用已保存的識別，原 seed、虛擬機識別檔與 Linux 磁碟不因此改寫；權限、帳號登錄及主機網路隔離仍以新的 CM UUID 區分。

### 主機瀏覽器留下的資料表（`0010`、`0013`、`0014`、`0016`）

到 v0.1.62 為止的版本給這台電腦上的帳號瀏覽器用的表：`browser_identities`（`0010_browser_identities.sql`、`0014_browser_encryption.sql`、`0016_browser_fingerprint.sql`）、`browser_local_services`（`0013_browser_local_services.sql`）與 `browser_key_cleanup`（`0014_browser_encryption.sql`）。欄位與限制看各遷移檔；daemon 不再讀寫，表與遷移都不刪（資料庫依位置升級，刪了舊的資料庫就開不起來）。刪除帳號時，前兩張表裡它的列照樣隨外鍵刪除；鑰匙圈裡舊的瀏覽器金鑰留著不管（見 `docs/browser.md`）。

### `folders` 與 `folder_access`

| 欄位 | 說明 |
|---|---|
| `folders.path` | 標準路徑：以開啟的檔案描述子查 `F_GETPATH` 得到，已解開 symlink，大小寫與磁碟上一致 |
| `folders.file_id`、`folders.birth_ns` | 資料夾身分：inode 與建立時間（奈秒），用來發現資料夾被替換 |
| `folder_access` | （資料夾, 帳號）配對；帳號或資料夾刪除時一併刪除 |
| `folder_access.is_read_only` | 這個帳號只能讀取資料夾；為 0 的帳號都可以修改，一個資料夾可以有多個可修改的帳號。新的存取列預設為 0；旗標在存取列上，所以失去存取權（包括刪除帳號）就一併消失。升級到第 17 版時保留每個帳號原本的權限：原本的 `is_writer` 帳號為 0，其他帳號為 1（原本全部唯讀的資料夾仍全部唯讀） |

### `preferences`

每個偏好的最上層欄位一列：`key` 為 camelCase 名稱，`value` 為 JSON。讀取時以預設值為底，逐一套上存著的值；某個值讀不懂或超出範圍時略過並記 log，不影響其他值。

| 欄位 | 預設 | 說明 |
|---|---|---|
| `language` | `system` | `system`、`en`、`zh-TW`、`zh-CN`、`ja` |
| `appearance` | `system` | `system`、`light`、`dark` |
| `idleStopMinutes` | 30 | 沒有工作階段幾分鐘後自動停止；0 為永不；上限 1440。保管中的對話沒人看、也沒在工作超過這麼久時，背景服務結束它的程式（之後可續接），帳號再照常倒數；插件開著、還歸插件的對話不算閒置（`docs/plugins.md`〈插件開的對話〉） |
| `quitBehavior` | `ask` | 結束 App 時：`ask`、`keep`、`stop` |
| `menuBar` | `true` | |
| `hideIconInBackground` | `false` | macOS：主視窗關著時不在 Dock 顯示 Claude Manager，只留選單列圖示（`docs/desktop.md`「視窗與生命週期」）；Windows 不用。`prefs.update` 打開它時一併打開 `menuBar`，關掉 `menuBar` 時一併關掉它（同一次兩個都要時以關掉為準） |
| `desktopIconAvatar` | `true` | 每個帳號的 Claude 桌面版在 Dock／工作列的圖示右下角顯示帳號頭像；`false` 只顯示 Claude 圖示（`docs/claude-desktop.md`〈Dock 與工作列〉） |
| `desktopIconAvatarHidden` | `[]` | 個別帳號不顯示圖示上的頭像（帳號 id，最多 1000；`prefs.update` 整個取代）；`desktopIconAvatar` 為 `false` 時全部都不顯示 |
| `terminal` | `{fontSize: 12, theme: "system", screenReader: false}` | 字級 8–32；主題 1–40 個 `a-z0-9-` |
| `defaultResources` | `{cpus: 4, memoryMib: 4096, diskGib: 32}` | 新帳號的資源 |
| `shareWithMac` | `false` | 已停用（舊的對話池也和 Mac 共用）；保留讓舊版讀得回來 |
| `copyFromLinux` | `true` | Linux 裡的程式以 OSC 52 拷貝的文字，在使用者剛操作終端機後放進這台電腦的剪貼簿（規則見 `docs/protocol.md` 的 `terminal.attach`）；關閉時序列照原樣交給終端機 |
| `onboardingDone` | `false` | |
| ~~`chatEngine`~~ | — | 0.1.56 拿掉（以前選之後開始的對話分頁走 App 的引擎還是 daemon 的）。舊版存下的那一列讀時略過，下一次存偏好時刪掉（`cm-store` 的 `RETIRED`；`docs/daemon-chat/stage2.md`〈遷移與回退〉） |
| `conversationSync` | `true` | 對話同步的總開關；帳號自己的開關（`sync_host_sessions`）也開著才同步（`docs/conversation-sync.md`） |
| `conversationSyncUpgraded` | `false` | 升級到對話同步時，已把既有帳號的開關打開過一次；之後不再動使用者的選擇 |
| `conversationSyncIntroduced` | `false` | 已向使用者說明過對話同步 |
| `shortcuts` | `null` | 終端機指令的安裝狀態，只由 `shortcuts.install`／`shortcuts.uninstall` 與啟動時的修復修改：`{dir, nameForCm, rcFile, rcFileCreated, program}`，見下方「終端機指令」 |
| `wallpaper.version` | `null` | 桌布 `wallpaper.jpg`（資料資料夾裡）的版本：JPEG 的 SHA-256 前 16 個小寫十六進位字元，沒有桌布時為 `null`。圖本身不進資料庫。只由 `wallpaper.set`／`wallpaper.clear` 與 `system.reset` 修改，`prefs.update` 改不了 |
| `wallpaper.dim` | 30 | 圖退到介面後面的程度，百分比 0–80（深色外觀調暗、淺色外觀調淡，由介面決定） |
| `wallpaper.blur` | 20 | 圖的模糊程度，CSS 像素 0–40 |
| `wallpaper.fit` | `fill` | `fill`（填滿視窗）、`fit`（完整顯示）、`center`（原尺寸置中） |

| `voice` | 見 `docs/voice-input.md`〈設定〉 | 語音輸入的設定：`enabled`、`hotkey {kind, key, modifiers}`、`mode`、`asr {resourceId, endpoint}`（舊版存下的 `appId` 讀時忽略）、`llm {protocol, baseUrl, model, temperature, maxTokens, timeoutSecs}`、`styles`（1–30 個 `{id, name, prompt, isBuiltin}`，內建 `prompt`、`light`、`raw` 不能刪；內建風格沒改過時 `prompt` 為空字串，用 App 語言的內建文字）、`activeStyle`、`glossary`（最多 200 個、每個 1–64 字）、`outputLanguage`、`proxy`（`direct`／`system`／代理 id）、`restoreClipboard`、`sounds`、`showCapsule`、`muteWhileRecording`。`prefs.update` 的 `voice` 一次換掉整份，daemon 先補回內建風格、把空白或等於內建文字的內建提示詞存成空字串、整理詞彙表。金鑰不在這裡（見「機密」） |
| `crossAccountConsents` | `[]` | 使用者同意由 App 代為回答「這段對話屬於另一個帳號」的組織，每個組織一筆 `{organization, agreedAt}`，最多 100 筆、同一組織不重複；只由 `crossAccount.setConsent` 改，插件讀到的是空的（`docs/cross-account.md`） |
| `notices` | `{isOn: true, needsYou: true, finished: true, failed: true, computer: true, plugins: true, showsContent: true, sound: false}` | App 自己的通知小窗（`docs/daemon-chat/remote.md`〈桌面的通知小窗〉）：總開關、五類各一個開關、「在通知裡顯示內容」、提示音。`quietUntil` 是免打擾到什麼時候，只在免打擾時有，只由 `deskNotice.setQuiet` 改，過了自己清掉 |
| `newAccountDiskLocation` | `null` | 之後建立的帳號，Linux 磁碟放在哪個位置（`disk_locations.id`）；`null` 是資料資料夾。既有帳號不受影響。只由 `diskLocation.setDefault` 修改，`prefs.update` 改不了。只對這台電腦有意義，不備份（見「設定備份」）；`system.reset` 清掉它 |

`wallpaper` 的四個欄位存在同一列（`key` 為 `wallpaper`），少了的欄位取預設值；整列描述這台電腦，不備份（見「設定備份」）。`voice` 也是一列，少了的欄位取預設值；整列有一項超出範圍時整列略過（回到預設）並記 log。

### `mcp_servers`、`mcp_disabled`（`0006_mcp.sql`）與 `mcp_enabled`（`0012_mcp_enabled.sql`）

| 欄位 | 說明 |
|---|---|
| `mcp_servers.id` | UUID；Keychain 裡這個伺服器的值的名稱（`mcp:<id>`） |
| `mcp_servers.name` | 在 Claude Manager 加入的 MCP 伺服器名稱，唯一（區分大小寫，和 Claude Code 相同） |
| `mcp_servers.transport` | JSON：`{type: "stdio", command, args, env: [名稱]}` 或 `{type: "http" \| "sse", url, headers: [名稱]}`；只有名稱，值在 Keychain |
| `mcp_servers.has_secrets` | 有沒有存在 Keychain 的值 |
| `mcp_disabled` | （伺服器 id, 帳號）：這個伺服器對這個帳號關閉。伺服器 id 可能指向主機上已經不存在的設定，等它回來時仍然有效；帳號刪除時一併刪除，手動加入的伺服器移除時刪除它的所有列 |
| `mcp_enabled` | （伺服器 id, 帳號）：預設關閉的內建伺服器對這個帳號開啟；現在沒有這種伺服器，到 v0.1.62 為止的版本內建的 Chrome DevTools（`builtin:chrome-devtools`）留下的列不再使用。內建 `host`（`builtin:hostctl`）2026-11-19 起每個帳號都有，不存選擇，`0047_host_control_for_everyone.sql` 刪掉它的舊列。帳號刪除時一併刪除 |

- 主機上 Claude Code 的設定不存進資料庫，每次重新讀（`docs/mcp.md`）。
- 設定備份不包含這三張表與它們的 Keychain 值；`system.reset` 會全部刪除。

### `vm_mcp_catalog`（`0007_vm_mcp.sql`）

| 欄位 | 說明 |
|---|---|
| `instance_id` | 來源帳號 UUID，主鍵，外鍵參照 `instances(id)`；刪帳號時 `ON DELETE CASCADE` 清除，遲到的同步不重建已刪帳號的快取 |
| `snapshot` | 最後同步的已遮蔽 metadata JSON，每個帳號最多 4 MiB、4096 個項目；含 scope、VM path、名稱、狀態、設定指紋與可顯示的 transport，不含完整設定或機密值 |
| `observed_at` | 最後寫入快照的時間；內容相同時不重寫 |

- 引數一律遮蔽，網址只留 origin（不含帳密、path、query、fragment），env／header 只存名稱。這份資料不進入主機 MCP 執行清單，不能授權其他帳號使用。
- VM 關機後仍可顯示最後清單，但不能變更；完整掃描依目前結果取代快取，不完整掃描在上限內保留舊項目並標示未更新。只看清單不啟動 VM。
- 這是可重建的衍生快取，設定備份不匯出；VM 再次執行時可重新同步，`system.reset` 會清除。

VM 原生開關的權威資料仍在來源 VM。assets v6 的 `cm-mcp-account` 與主機登記程式 `cm-mcp-sync` 共用 `~/.cache/cm-mcp/registration.lock`；`account.json` 保存來源條目停用後的復原資料與名稱保留紀錄，`account-journal.json` 恢復中斷提交，檔案只留在 VM 且權限為 0600。user／local 會撤下並可恢復原條目；project 用私有 `.claude.json` 的 `projects[path].disabledMcpServers` 開關，移除只在該帳號隱藏並停用，不改共用 `.mcp.json`。完整設定、金鑰與復原資料不存進主機資料庫。

### `ssh_access`（`0018_ssh_access.sql`）

開啟了「本機 SSH 連線」的帳號：這台電腦自己的 `ssh` 可以登入它的 Linux（`docs/protocol.md`「本機 SSH 連線」）。

| 欄位 | 說明 |
|---|---|
| `instance_id` | 帳號 UUID，主鍵，外鍵參照 `instances(id)`；刪帳號時 `ON DELETE CASCADE` 一併刪除 |
| `created_at` | 開啟的時間；已開啟時再開啟一次不會改變 |

- 有一列就是開啟，沒有就是關閉；新帳號沒有列。`ssh.connect` 每次連線都查這張表。
- 金鑰不在資料庫：私鑰只存在使用者的 `~/.ssh/claude-manager.d/keys/`，公鑰可以由它算出來。這台電腦上的設定段、`known_hosts` 與金鑰檔都由這張表（加上帳號資料夾裡的紀錄）重建，背景服務啟動時、以及這張表改變之後重寫。
- 設定備份不匯出這張表，還原時連同既有帳號的列一起刪除（在還原的交易中，`Store::stage_restore`）：還原後每個被還原的帳號都是關閉。帳號封存也不帶，匯入的帳號是新的 UUID，沒有列。`system.reset` 會清空（`Store::erase`）。

### `workspaces`（`0027_workspaces.sql`）

帳號自己的資料夾（介面上的「這臺電腦」）：`folder.workspace` 在這台電腦建立、只共用給這個帳號的資料夾（`docs/protocol.md`「帳號自己的資料夾」）。

| 欄位 | 說明 |
|---|---|
| `instance_id` | 帳號 UUID，主鍵，外鍵參照 `instances(id)`；刪帳號時 `ON DELETE CASCADE` 一併刪除 |
| `path` | 第一次建立時的標準路徑（`<家目錄>/Claude Manager/<名稱>`），不重複；之後永遠不變，帳號改名也一樣 |
| `created_at` | 第一次記錄的時間 |

- 這張表只記路徑；共用與權限仍在 `folders`／`folder_access`。`FolderView.workspaceOf` 由路徑和 `folders.path` 完全相同的那一列得出。
- 資料夾被刪除時在 `path` 原處重新建立；只有刪除帳號會刪掉這一列，資料夾與檔案留在磁碟上。
- 設定備份與帳號封存都不匯出這張表：還原到同一個帳號時保留原本的列，匯入的帳號是新的 UUID，沒有列。`system.reset` 刪除所有帳號時隨之清空。

### `ssh_servers` 與 `ssh_server_access`（`0028_ssh_servers.sql`）

使用者登記的 SSH 伺服器與可以使用它的帳號（`docs/ssh-servers.md`）。

| 欄位 | 說明 |
|---|---|
| `id` | UUID v7，主鍵 |
| `name` | 1–64 個 `A-Z a-z 0-9 . _ -`，不分大小寫唯一 |
| `host`、`port`、`user` | 連線位址；`host` 規則同代理伺服器 |
| `auth_kind` | `password` 或 `key` |
| `key_algorithm`、`key_fingerprint`、`public_key`、`key_origin`、`key_has_passphrase` | 金鑰登入時的公開資訊；`key_origin` 是 `imported` 或 `generated`。私鑰不在資料庫 |
| `route_kind` | `direct`、`jump` 或 `proxy` |
| `jump_server_id` | 跳板，參照 `ssh_servers(id)`，`ON DELETE RESTRICT` |
| `proxy_id` | 經「代理伺服器」頁的代理（任何協定），參照 `proxies(id)`，`ON DELETE RESTRICT` |
| `host_key` | 使用者信任的主機金鑰（OpenSSH 一行）；`NULL` 表示還沒確認，不會登入 |
| `note` | 給 Claude 看的說明，最多 500 字元 |
| `created_at`、`updated_at` | Unix 毫秒；`updated_at` 也是連線池的版本 |

- `ssh_server_access(server_id, instance_id)`：兩個外鍵都 `ON DELETE CASCADE`。新伺服器沒有列，沒有任何帳號能用。
- 密碼或私鑰存在鑰匙圈 `ssh:<id>`（見「機密」）。
- 設定備份與帳號封存都不帶 SSH 伺服器；還原時被取代的帳號的存取列隨帳號刪除。`system.reset` 清空兩張表並刪除鑰匙圈項目。

### 舊協作的資料表（`0019`–`0063`）

2026-12-02 移除的舊協作後端（主帳號派工、角色團隊、自動調度）留下的表。欄位與限制看各遷移檔與 git 歷史裡的 `docs/role-teams.md`、`docs/team-dispatch.md`；一張都不改、不刪，現在只有下面說的用途。

| 表 | 現在 |
|---|---|
| `teams`、`team_roles`、`team_members`、`team_memory`、`team_goals`、`team_integrations`、`team_merge_queue`、`team_jobs`、`team_worker_holds`、`team_pause` | 升級後第一次啟動的轉換讀（`crew/convert/`），之後不再寫。轉換失敗時，團隊任務（`team_jobs` 裡 `team_id` 有值、不是 `is_legacy` 的）的對話 id 仍讀來從帳號的列表隱藏 |
| `team_settings`、`team_helpers`、`team_agents`、`team_projects`、`team_checks`、`team_job_history`、`team_job_dispatch`、`team_job_links`、`team_job_risks`、`team_handoffs`、`team_activity`、`team_notifications`、`team_check_defs`、`team_goal_matrix`、`team_matrix_results`、`team_lineups`、`team_suggestions`、`team_outcomes`、`team_worker_profiles`、`team_agent_limits`、`team_pause_held`、`team_account_models` | 協作不再用；刪除帳號、agent、還原帳號與 `system.reset` 時照外鍵或明寫的刪除一起清掉 |

- 都不進設定備份與帳號封存；`system.reset` 全部清空（2026-12-02 起連 `team_job_history`，先前漏掉）。
- `team_jobs` 以 `INSERT OR REPLACE` 存，所以歷程、交接包、風險等表沒有外鍵，由刪除交易明寫刪除。

### 額度（`0049_team_quota.sql`）

`docs/delegation.md`〈額度〉。

- `team_quota(instance_id, kind, used_percent, resets_at, is_limited, observed_at)`：凡是 Claude Code 透過聊天外掛、監控或執行回報過用量的帳號，每種額度視窗（Claude Code 的名稱：`five_hour`、`seven_day`、`seven_day_opus`…，1–64 字元）最新的讀數，主鍵 `(instance_id, kind)`；`used_percent` 0–100 或 NULL，`resets_at`、`observed_at` 是 Unix 毫秒，`is_limited` 0／1。外鍵參照 `instances`，`ON DELETE CASCADE`。重置時間過了的列照樣留著，讀的時候不算數。不進設定備份與帳號封存，`system.reset` 時隨帳號刪除。
- `remote_quota_alerts(instance_id, kind, reached_at, until, restored_at)`（`0052_remote_accounts.sql`）：手機被告知過的額度用完，每個帳號每種視窗一列（Codex 的視窗名以 `codex_` 開頭），主鍵 `(instance_id, kind)`；`reached_at` 是決定用完的時間，`until` 是當時知道的恢復時間（可 NULL），`restored_at` 是告知恢復的時間，NULL 表示還沒恢復。同一次用完只告知一次、恢復只告知一次，daemon 重新啟動後照它判斷，不重複推。外鍵參照 `instances`，`ON DELETE CASCADE`；不進設定備份與帳號封存。
- 檔名和手機遙控的 `0049_remote.sql` 同號；依〈遷移〉的規則，後合併的手機遙控三個檔接在它後面（第 49–51 版）。

### 協作（crew，`0064_crew.sql`）

第 64 版，`docs/crew.md`。取代舊協作；舊表一張都不改、不刪，daemon 在遷移之後第一次啟動時轉換一次（`crew_meta` 的 `converted_at`，整份轉換在一個交易裡，寫到一半失敗就整份不算、下次再試）。

| 表 | 內容 |
|---|---|
| `crew_projects` | 專案：`folders`、`capacities`（JSON）、`ask_before_landing`、手冊（`handbook`，最多 32 KiB） |
| `crew_members` | 一列一張成員卡：帳號或 agent 二擇一（被刪除時卡片跟著消失），`is_lead` 只能是帳號，`seats` 1–256，`position` 是使用者的順序（駕駛員在前）；`provider`（`0081`）是帳號的哪一家，`claude` 或 `codex`，只對帳號的卡有意義；以前的卡都是 `claude` |
| `crew_goals` | 目標：駕駛員對話、`lead_instance`、git（`repository`、`branch` = `cm/goal/<id>`、`base`、`work_branch`、`worktree`）、`landing`（`CrewLanding` JSON；使用者忽略了擋住合併的事時含 `dismissed`）；`lead_provider`（`0081`）是駕駛員對話的哪一家，以前的都是 `claude` |
| `crew_tasks` | 清單會顯示的欄位；`seq` 是建立順序（分頁用），`rank` 是等待中的順序（`first` 的比誰都小）。`worker` 是 `account:<uuid>`（帳號的 Claude）、`account:<uuid>#codex`（帳號的 Codex）或 `agent:<id>`；`member_id` 在卡片消失後留著 |
| `crew_task_texts` | 任務規格與最新報告，分開存：幾百個任務的清單從不讀它們 |
| `crew_task_history` | 發生過的事，每個任務留最新 200 筆 |
| `crew_messages`、`crew_message_images` | 成員還沒讀的訊息與它的圖片；讀了就刪 |
| `crew_news` | 駕駛員還沒讀的消息（daemon 寫的 JSON）；`wakes = 0` 的等它下次說話才給 |
| `crew_lineups` | 陣容提案與套用了什麼 |
| `crew_pause` | 全部暫停：暫停中才有一列 |
| `crew_worker_states` | 用量上限中或整個不能用的帳號、agent |
| `crew_meta` | `converted_at`；`session:<對話>`（為哪個任務開的；以前的版本記的是目標）；`converted_teams`（轉換過的團隊 id，JSON）；`notices_put_away`（通知小窗裡按了「稍後」、還需要使用者的事，JSON，最多 500 件、30 天）；`next-account:<任務>:`（任務因為額度自己換過的成員，JSON，收掉時刪） |

- 任務 id 是 `t` 加五個小寫字母或數字；舊任務的 `t` 加四個照舊。
- 轉換：團隊 → 專案；角色的每個成員 → 一張卡（角色名，重複的加號碼；角色的職責 → 備註；`team_worker_holds` → `is_held`）；`team_memory` → 手冊；目標與它的對話 id、整合分支照用；未結束的任務（含「已接受、還在舊合併佇列」的）→ `stopped`（`update`），保留分支、worktree、對話 id 與還沒讀的訊息；已結束的 → `closed`（合併過 `merged`，接受了 `accepted`，失敗與取消 `kept`）；`is_legacy` → 唯讀的 `closed`，放在專案的一個封存目標裡；`team_pause` → `crew_pause`。每個沒封存的目標留一則 `converted` 消息給駕駛員。
- 任務的逐字稿與舊報告檔沿用 `teams/<專案>/tasks/`；成員的圖片在 `teams/<專案>/roles/<成員>.png`。

#### 協作的操作（`0067_crew_ops.sql`）

第 67 版，只加欄位與表（2026-12-05）。

| 加在哪裡 | 內容 |
|---|---|
| `crew_projects.settings` | 只有使用者能寫的 JSON：交件與狀態指令、成員可自己跑的指令、worktree 設定、機器狀態指令、駕駛員開目標與消息匯總間隔（64 KiB 內） |
| `crew_members.template` | 成員卡的任務說明範本與固定附上的手冊段（16 KiB 內） |
| `crew_tasks` | `scope`（路徑前綴的 JSON 陣列）、`variant`、`forked_from`、`review`、`standing`（`done`…`failed`）、`hand_in`（JSON） |
| `crew_task_texts.card` | 最新的結構化回報（256 KiB 內） |
| `crew_asks` | 等使用者看、但不擋事的東西：`question`、`report`、`command` 的紀錄與回答 |
| `crew_watches` | 駕駛員的條件（`task_id` NULL）與成員的等待：條件、附註、期限、狀態 |
| `crew_task_digests` | 任務留給接手對話的摘要（64 KiB 內） |
| `crew_task_paths` | 每個任務改過的檔案（搜尋與範圍警告用；`0073` 起依種類存，見〈協作討論板〉） |

新表都跟著專案、目標或任務一起刪（`ON DELETE CASCADE`）。

#### 駕駛員開的目標（`0068_crew_new_goal_asks.sql`）

接在 `0067` 之後（2026-12-07）：`crew_asks.kind` 多收 `new_goal`（別的目標的駕駛員開了這個目標，`docs/crew.md`〈駕駛員開的目標〉）。SQLite 改不了欄位的 CHECK，所以加一個新欄位、照抄、刪掉舊的再改名，既有的列照搬。`crew_projects.settings` 多兩項 `leadsOpenGoals`、`maxOpenGoals`，只在使用者改過預設值時才寫。之後（2026-12-11）再多一項 `maxWatches`（每個目標的駕駛員同時等幾個條件，8–128，預設 32，同樣只在改過時寫，讀到範圍外的值收回範圍內），不用遷移；`crew_watches.condition` 的 JSON 多 `repeat{everyMinutes, times, last?, readTo?}` 與 `thenSend{task, text}`，沒有就省略，舊的照讀。

之後（2026-12-11）`crew_projects.settings` 再多 `newsMinutes`（消息匯總間隔，`docs/crew.md`〈規則〉7），一樣只在不是預設的 5 時才寫，不用 migration。

之後（2026-12-24）再多 `switchCodexAccounts`（`docs/crew.md`〈額度用完自動換帳號〉），只在開著時寫，不用 migration。專案不在設定備份裡，所以它也不在。

#### 駕駛員卡的預設名（`0070_crew_pilot_names.sql`）

接在 `0069` 之後（2026-12-10），只改資料。「監工」改叫「駕駛員」後，卡片名字是建立時寫進 `crew_members.name` 的，舊卡仍叫舊名。`is_lead = 1` 而名字**完全等於**舊預設的卡改成同語言的新預設：`監工`→`駕駛員`、`监工`→`驾驶员`、`監督`→`パイロット`、`Lead`→`Pilot`；舊團隊轉換時重名加上的號碼（一個半形空格加數字，例如 `監工 2`）照留，改成 `駕駛員 2`，其他寫法（`監工2x`、`監工 二`）不動；使用者改過的名字、不是駕駛員的卡（例如叫 `Lead` 的一般卡）、同專案已有新名字（不分大小寫）的，都不動。`pending` 的陣容提案（`crew_lineups.body`）裡，指向被改名那張卡的提案卡跟著改；提案的新駕駛員卡若叫舊預設、專案又沒有同名卡，也照同樣規則改。已決定的陣容、消息、訊息、任務歷程與交接紀錄是當時說的話，不改。再跑一次不會再變。

#### 協作討論板（`0073_crew_board.sql`）

第 73 版，接在 `0072_plugin_grants.sql` 之後（2026-12-11 寫成；分支上原本是 `0071`，2026-12-17 合併時改排到 `0072` 之後），`docs/crew.md`〈討論板〉。分支還沒發布，所以第一期的修正是就地改這個檔，沒有另開遷移；測試版留下的資料庫怎麼升級見〈遷移與備份〉。新表都跟著目標一起刪（`ON DELETE CASCADE`，所以刪專案與「移除所有資料」也一樣）。貼文只記在這些表，不寫任務歷程。

| 表 | 內容 |
|---|---|
| `crew_threads` | 一串：`goal_id`、`kind`（開串那則的種類）、`state`（`open`、`answered`、`with_lead`、`decided`、`closed`）、`passed_up`（交給駕駛員的原因）、`is_for_you`、`can_wake`（可以叫醒來回答的任務）、`member_posts`（開串或重開後成員的貼文數，超過 4 交給駕駛員）、建立與更新時間。部分索引 `crew_threads_waiting`（`goal_id, updated_at`，只含 `with_lead` 或 `is_for_you` 的）給交接頁、待辦清單與收件匣找等人的串 |
| `crew_posts` | 一則貼文，寫了不改：`seq`（順序）、`id`、`thread_id`、`goal_id`、`kind`、`author`（`task`、`lead`、`you`、`system`）與 `author_task`、`author_member`、`author_name`（發文時的卡名）、`is_to_all`、`paths`（相對於儲存庫的 JSON 陣列）、`text`（16 KiB 內）、`fact`（系統貼文的 `CrewPostFact` JSON）、`due_left`（成員問任務的問題：收件人的 30 分鐘還剩幾毫秒，只在收件人做事、daemon 在跑、沒有全部暫停時減少）；`due_at` 沒有用。部分索引 `crew_posts_timed`（`seq`，只含 `due_left` 不是空的問題）給每 15 秒的計時。每個目標留最新 2,000 則，但釘選中的決定與還開著（或交給駕駛員）的串裡的問題不刪；沒剩貼文的串一起刪 |
| `crew_post_deliveries` | 每則貼文的每個收件人一列：`recipient`（任務 id、`:lead` 或 `:you`）、`recipient_name`（送出時的卡名）、`stage`（`pending`、`delivered`、`read`、`later`、`withdrawn`）與時間。daemon 啟動時從還在路上的（`pending`、`delivered`、`later`）重建每個任務的討論板摘要 |
| `crew_board_once` | 系統提醒在目標裡說過的事（`key`，例如 `overlap:<任務>:<任務>`、`merged:<任務>:<時間>:<讀者>`）：每件只說一次；和那則貼文在同一個交易裡寫，貼文沒存成就不算說過 |
| `crew_board_hours` | 每個目標這個整點討論板引起的回合（`hour` 是整點的毫秒，`turns`）與煞車是否已告訴駕駛員（`is_told`）；過了這個整點就當成 0 |

- `crew_task_paths` 改成依種類存（建新表、照搬、刪舊表再改名）：多 `kind`（`declared`、`claimed`、`changed`），主鍵 `(task_id, kind, path)`；既有的列照搬成 `changed`。每種最多 2,000 條、每條 4096 位元組內，寫入只換或加同一種，不再整組覆寫。目前寫入的是 `changed`（任務改過的檔案）與 `claimed`（討論板的認領，只加不刪）；派工範圍照舊在 `crew_tasks.scope`，沒有寫成 `declared`。
- `crew_projects.settings` 多兩項，只在使用者改過時才寫：`board`（`lead_only` 或 `off`；沒寫是 `on`）、`boardIgnored`（專案加的不算改動的檔案，最多 32 個）。
- `crew_watches` 不加欄位：成員的 `wait{answer}` 存在既有的 `condition` 欄的 JSON 裡（其中的 `condition` 是 `{"kind": "answer", "thread", "from"?}`，`from` 是被問的任務），另存 `leftMs`（剩下的毫秒：只在 daemon 在跑、沒有全部暫停時減少，每次檢查最多算 5 分鐘，大約每用掉 10 秒寫回一次，期限欄跟著順延）。

#### 討論板第二期（`0074_crew_verify.sql`）

第 74 版，接在 `0073` 之後（2026-12-11 寫成；分支上原本是 `0072`，合併時一起改號），`docs/crew.md`〈驗證員〉〈沒有 MCP 的成員（`CM-POST`）〉。只加欄位：

| 加在哪裡 | 內容 |
|---|---|
| `crew_posts.from_text` | 0／1（預設 0）：沒有 MCP 的成員以 `CM-POST` 行寫的貼文，App 標「從文字讀出」 |
| `crew_tasks.verification` | daemon 寫的 JSON（4 KiB 內）：驗證員卡與當時的卡名、怎麼選的（`named`／`default`）、狀態（`pending`…`skipped`）與不驗的原因、驗證任務、輪數、是否同模型家族、給驗證員的作者提交、退回或通過的時間。之前建的任務是 `NULL`，不驗；讀不懂的 JSON 當成還要驗卻沒有驗證員（預設拒絕：擋住合併，做完時改成不驗並告訴駕駛員） |

- 卡的驗證員旗標不加欄位：存在 `crew_members.template` 的 JSON（`isVerifier`，只在是驗證員時寫）。
- 專案的預設驗證員也不加欄位：存在 `crew_projects.settings` 的 JSON（`defaultVerifier`，卡的 id，只在設了時寫）。
- 任務的子代理與沒進展的計數只在記憶體，不存。

### `host_agents`（`0022_host_agents.sql`、`0023_host_agent_effort.sql`、`0025_antigravity_agents.sql`）

使用者登記的、這台電腦上的 agent（`docs/delegation.md`〈這台電腦上的 agent〉）。

| 欄位 | 說明 |
|---|---|
| `id` | `a` 加 4 個小寫英數字，主鍵；不和現存的 agent 或任何任務記得的 `agent_id` 重複 |
| `name` | 1–60 個字元、一行；`COLLATE NOCASE UNIQUE`（ASCII 不分大小寫唯一） |
| `kind` | `codex`、`claude_code`、`gemini`、`antigravity`、`custom`（`CHECK`；`antigravity` 由 `0025` 加入）；登記後不能改 |
| `program` | 程式的絕對路徑，登記與修改時必須是存在、可執行的一般檔案（Windows：`.exe`／`.com`／`.cmd`／`.bat`） |
| `args` | 固定引數，JSON 字串陣列；只有 `custom` 能有，最多 32 個、每個 4 KiB、不含 NUL |
| `model` | 傳給 agent 的 `--model`／`-m`；必須是 agent 自己列出的模型（`team.agentOptions`），能指定模型的目錄 CLI（`cli`）是任何合格的名稱；Gemini CLI 與 `custom` 不接受 |
| `effort` | 推理強度，傳給 agent 自己的設定；只有 `codex`、`claude_code`、`antigravity` 與能指定強度的目錄 CLI 能有，NULL 用 agent 的預設（`0023`） |
| `concurrency` | 同時進行的任務，至少 1（`CHECK`），沒有上限（`0023` 拿掉了 `0022` 的上限 4） |
| `version` | 上次檢查時 `--version` 印出的第一行（100 字元內）；`custom` 不執行，所以是 NULL |
| `codex_home` | 只有 `codex`：它用的 `CODEX_HOME`（絕對路徑，4096 位元組內）；NULL 是 Codex 自己的（`0067`） |
| `created_at` | Unix 毫秒；列表依此排序 |

- `0023` 重建 `host_agents`（SQLite 不能改 `CHECK`）：先把 `team_agents` 另存，再重建兩張表、放回原本的列與順序，避免刪除舊表時連帶刪掉主帳號的清單。`0025` 用同樣的做法讓 `kind` 接受 `antigravity`，保留每個 agent 的強度與同時執行數。
- 檢查發現的問題（找不到程式、不是可執行檔、`--version` 失敗、沒登入）只在 daemon 記憶體，不存。
- 設定備份與帳號封存不帶這張表；`system.reset` 會清空。

### `plugin_grants` 與 `plugin_grant_refusals`（`0072_plugin_grants.sql`）

授權會話的紀錄（`docs/plugins.md`〈授權會話〉）：誰經由哪個官方插件用過這台電腦上的 Claude Manager、什麼時候。不記做了什麼。

| 欄位 | 說明 |
|---|---|
| `seq` | 主鍵，每次授權加一 |
| `id` | 授權的 UUID，唯一 |
| `plugin_id`、`slug`、`name` | 插件在商店的 id、代號，和申請時畫面上的名稱（插件移除後仍讀得懂） |
| `peer_label` | 插件說對方是誰，清理過的一行 |
| `requested_at`、`allowed_at`、`started_at`、`ended_at` | 申請、允許、對方第一次接上、結束；還沒發生的是 `NULL` |
| `reason` | 結束的原因，〈授權會話〉表裡的字；和 `ended_at` 同時有或沒有（`CHECK`） |
| `connections` | 一共接過幾條連線 |

`plugin_grant_refusals` 一列是一次授權裡被拒絕的一個方法：`grant_seq`（跟著那次授權刪除）、`method`（方法表裡沒有的名稱記成它那一組，例如 `plugin.*`）與次數 `count`。

- 同一次授權一直更新同一列。每次寫入時刪掉 90 天以前申請的，以及最新 1000 筆以外的。
- daemon 啟動時，上次沒寫完的列補成 `daemonStopped`，結束時間是這次啟動的時間。
- 設定備份與帳號封存不帶這兩張表；`system.reset` 留著它們，和手機的操作紀錄一樣。

### `claude_models`（`0076_claude_models.sql`）

每個帳號的 Claude Code 上次說它有哪些模型（`docs/engines.md`〈模型與思考強度〉），帳號沒在執行、daemon 剛啟動時也有清單可選。

| 欄位 | 說明 |
|---|---|
| `instance_id` | 帳號 UUID，外鍵參照 `instances(id)`，`ON DELETE CASCADE` |
| `engine` | 哪一個登入：`cli` 是帳號自己的，`desktop` 是第二個資料夾的（`CHECK`）；主鍵 `(instance_id, engine)`。兩個引擎是同一個登入時都用 `cli` 那一列 |
| `seen` | daemon 自己的 JSON，256 KiB 內（`CHECK`）：說的是哪一版 Claude Code（`version`）、什麼時候讀的（`readAt`）、列出的模型（`listed`）、預設的模型（`defaultModel`）、別名以前代表過的模型（`earlier`）。讀不懂時當作沒讀過，帳號開著就再讀一次 |

- 設定備份與帳號封存不帶這張表：還原或匯入的帳號第一次啟動就會自己讀。

### `engine_offers`（`0077_engine_offers.sql`）

使用者登入一個帳號的桌面版以後，App 問過要不要讓對話也用那個登入（`docs/engines.md`〈登入後的提示〉）。每次整組換掉一個帳號的列。

| 欄位 | 說明 |
|---|---|
| `instance_id` | 帳號 UUID，外鍵參照 `instances(id)`，`ON DELETE CASCADE` |
| `email` | 桌面版登入的 email，小寫，1024 位元組內（`CHECK`）；還不知道是誰時是空字串。主鍵 `(instance_id, email)` |
| `is_declined` | `1`：使用者選了「以後再說」，這個 email 不再自己問；`0`：還在等回答，daemon 重新啟動後接著問 |

- 設定備份與帳號封存不帶這張表。

### `codex_accounts` 與 `codex_threads`（`0081_codex.sql`）

帳號的 Codex 上次看到的樣子與它的對話（`docs/codex.md`），給它的 Linux 沒開著時用。兩張表的 `instance_id` 都是外鍵參照 `instances(id)`，`ON DELETE CASCADE`。帳號拿掉 Codex 時，兩張表裡它的資料也一起刪掉。`codex_threads` 照 Codex 自己的列表寫（`docs/codex.md`〈對話列表〉），帳號的對話列表由它來。

| 欄位 | 說明 |
|---|---|
| `codex_accounts.instance_id` | 帳號 UUID，主鍵 |
| `codex_accounts.version` | Linux 裡正在用的 Codex 版本；更新 App 以後，新的一版換上去以前是舊的那一版（`docs/codex.md`〈換版本〉） |
| `codex_accounts.sign_in`、`models`、`quota` | daemon 自己的 JSON：誰登入了（4 KiB 內）、提供哪些模型（256 KiB 內）、額度（16 KiB 內），上限由 `CHECK` 以位元組算。絕不含權杖。連同 `version` 各自單獨寫入，還沒讀過的是 `NULL` |
| `codex_threads.instance_id`、`thread_id` | 主鍵；`thread_id` 是 Codex 給對話的 id，36 個字元（`CHECK`）。接續對話時也拿它認出是 Codex 的 |
| `codex_threads.cwd`、`title`、`preview` | 對話的資料夾（Linux 的寫法）、Codex 知道的名字（使用者在 App 裡取的在 `conversation_labels`，和它不同就是還沒告訴 Codex）、第一句話的第一行。沒有取名、沒有可顯示的字時是 `NULL`；`preview` 是空字串時，一開頭就只有貼上的內容 |
| `codex_threads.is_headless` | `1`：用 `codex exec` 跑的，而且沒有人在 App 裡接著聊過 |
| `codex_threads.is_archived` | `1`：對話在 Codex 裡封存了，不在任何列表裡 |
| `codex_threads.wants_delete` | `1`：使用者刪了它，但 Codex 要留著給從它分出去的對話用，所以只封存了；等那些也刪了再真的刪掉。只有封存的能是 `1`（`CHECK`），在 App 或終端機裡拿回來就變回 `0` |
| `codex_threads.created_at`、`updated_at` | `codex_threads_newest` 索引 `(instance_id, updated_at)` |

- 設定備份與帳號封存不帶這兩張表。

### `disk_locations` 與 `disk_moves`（`0080_disk_locations.sql`）

帳號的 Linux 磁碟在資料資料夾以外的哪些位置（結構見〈帳號磁碟的位置〉），以及磁碟從一個位置搬到另一個位置時進行到哪裡。資料資料夾本身不在表裡，一律以 `NULL` 表示。

| 欄位 | 說明 |
|---|---|
| `disk_locations.id` | 位置的 UUID，和專用資料夾裡 `location.json` 的 `id` 相同 |
| `disk_locations.path` | 專用資料夾本身的標準路徑（絕對路徑，Windows 上不帶 `\\?\`），不重複 |
| `disk_locations.created_at` | 加入的時間 |
| `disk_moves.instance_id` | 帳號 UUID，主鍵，所以每個帳號同時最多一筆搬移；外鍵參照 `instances(id)`，`ON DELETE CASCADE` |
| `disk_moves.move_id` | 這次搬移的 UUID |
| `disk_moves.from_location_id`、`to_location_id` | 從哪個位置搬到哪個位置，外鍵參照 `disk_locations(id)`；`NULL` 是資料資料夾，兩者不能相同（`CHECK`） |
| `disk_moves.step` | 進行到哪一步，只收下表的七個值（`CHECK`） |
| `disk_moves.started_at` | 開始的時間 |
| `disk_moves.total_bytes` | 要複製的位元組數，量過才有，不能是負數（`CHECK`）。切換以後還是 `NULL`，表示帳號搬的時候還沒有磁碟，只換了位置 |
| `disk_moves.error` | 停在這一步的原因，沒有時為 `NULL`。切換以前就結束、複本還沒刪掉的搬移，結束或通知過「上次沒有搬完」時寫入，daemon 下次啟動就不再通知 |

| 步驟（依序） | 做什麼 | 帳號的磁碟 | 在這一步中斷，daemon 下次啟動時 |
|---|---|---|---|
| `holding` | 排隊等別的帳號搬完，再拿住原來的磁碟，讓任何 Linux 都不能從它啟動 | 原來的 | 刪掉這筆搬移，通知一次上次沒有搬完 |
| `checking` | 列出檔案、量實際佔用，再檢查一次新的位置：在不在、空間夠不夠、有沒有東西擋著 | 原來的 | 同上 |
| `copying` | 建立 `.moving-<帳號 id>/`、寫上標記，逐個複製檔案；同一個 APFS 卷宗直接 clone，不必比對 | 原來的 | 帳號馬上能用；複本在背景刪除，磁碟不在就等它回來；通知一次 |
| `verifying` | 不經快取重讀複本，和從原來的檔案讀到的比對 | 原來的 | 同上 |
| `switching` | 再確認原來的檔案沒有變，把複本改名為 `<帳號 id>/`、標記換成 `current`，都寫到磁碟上以後才在資料庫切換 | 原來的 | 帳號在原位置，已改名的複本照標記認出來刪掉（切換成功的已經是下一步） |
| `confirming` | 帳號已改用新的磁碟；啟動一次到能用，再停下 | 新的 | 帳號用新的位置（改名沒有留在磁碟上、只剩 `.moving-<帳號 id>/` 時先補上）；舊的留著，可以搬回，帳號下次啟動成功後自動刪除 |
| `removing_old` | 拿掉新那份的標記，把舊的改名移進 `.trash/` 再刪，最後刪掉這筆搬移 | 新的 | 接著刪 |

- 每一步都先寫進 `disk_moves` 再做。資料庫指著的那份磁碟任何時候都是完整的，舊的要等 Linux 從新的啟動成功過才刪；拿不準時留下多餘的檔案，不刪。
- 中斷包括斷電、App 被強制結束與電腦關機。daemon 正常停止時，搬移也是當場停下、不收拾，留給下次啟動。
- 切換之前失敗或取消：刪掉複本與這筆搬移，帳號留在原位置。新位置的磁碟不見了就留著這筆搬移，等磁碟回來刪掉複本。`switching` 起不能取消。
- 切換回報失敗不等於沒有切換，它可能已經在資料庫的 log 裡，重新啟動後又算數。所以刪掉複本以前，先成功寫一次資料庫，再讀一次確認帳號還指著原來的那份。帳號啟動時，若搬移還沒切換、之後也沒有成功寫過資料庫（`error` 是 `NULL`），同樣先寫一次（`interrupted`），寫不進去就算這次啟動失敗；否則使用者在原來的那份工作，重新啟動後卻換成複本。
- `removing_old` 刪不掉，或原來的磁碟不在：帳號照常使用，daemon 下次啟動或那個磁碟回來時再刪。
- 磁碟沒有回應時不一直等。移進 `.trash/` 與在那裡刪檔各等 2 分鐘，搬回以前核對舊的那份、拿掉它的標記等 20 秒；到時限就放手，帳號先照常使用，還沒開始的改動都不再做。卡在裡面的那一個之後仍可能做完，所以它結束以前誰都不碰這次搬移的資料夾，結束以後才接著刪。到那時才移進 `.trash/`、期間又被另一台電腦用過的，改回原名留著。
- 搬回到了時限就算失敗，帳號留在新的位置。舊的那份還有標記，所以之後照樣可以再搬回，該刪的時候也認得出來。
- 舊的那份在搬移以後被寫過就不刪，「現在就刪舊的」也回 `internal`。兩台電腦可能共用一個外接磁碟、又都有這個帳號（例如換新電腦時搬過資料），另一台寫進去的只在那一份裡。它一直顯示成舊的磁碟，直到使用者按［知道了］（`instance.moveDisk.keepOld`，Linux 從新的位置啟動過以後才有）、自己刪掉，或帳號再搬一次：那時只忘掉這筆搬移，資料夾留著。按［知道了］時還會拿掉資料資料夾裡那一份的 `.cm-move.json`：沒有這筆記錄以後，標記若是更早一次搬移留下的，下次啟動的收拾會把它當成沒人要的複本刪掉。
- 切換時原來的磁碟不在，舊的那份就沒有標記。帳號再搬一次以前磁碟回來了，照常刪；再搬了一次，它就一直留著，因為已經分不出是誰的。
- 留著的資料夾會擋住以後搬回那個位置的搬移（`copy`，`detail` 寫出是哪個資料夾），要由使用者移走。
- 搬回原位置（`docs/instance.md`〈搬移帳號的磁碟〉）：切回以前先把新的那份記進 `disk_leftovers`；`switch_disk_back` 之後補一筆從原位置到新位置、還沒切換的搬移（`error` 是 `went_back`），再拿掉剛才記的。新的那份刪完才刪掉這筆搬移，所以在哪裡中斷都還有紀錄可以收。
- 帳號又要搬，而上一次的還沒收完：`confirming` 時回 `disk_move_in_progress`，因為兩份都可能還要。上一次因為磁碟沒有回應而放棄的那一步還沒結束時，之後仍可能動到那一份：結束以前也回 `disk_move_in_progress`，不論這次要搬到哪裡，搬回與現在就刪舊的也一樣。磁碟接好或拔掉以後它就結束，重新啟動 daemon 也不再擋。其他的先收完。要收的磁碟不在時改記進 `disk_leftovers`，等它回來再刪。

刪除任何資料夾之前都先核對：位置的 `location.json` 的 `id` 相同，它是資料夾而不是連結，而且不是資料庫現在指著的那一份；帳號有磁碟時，那一份要看得到、`disk.img` 與 `seed.img` 都在。一律先改名移進 `.trash/` 再刪，標記最後才刪，所以刪到一半斷電也不會留下看起來完整的殘骸，還認得出是哪次搬移的。只有這些可以刪：

| 資料夾 | 條件 |
|---|---|
| 新位置的 `.moving-<帳號 id>/` 與 `<帳號 id>/`，搬移還沒切換，或已經搬回 | 標記的 `account` 與 `move` 都和這筆搬移相同。`.moving-<帳號 id>/` 也可以是空的，最多有寫到一半的標記（停在寫標記的那一刻）；裡面還有別的檔案就留著。`<帳號 id>/` 標著 `current` 時，還要標記寫下以後檔案都沒有改過：另一台電腦可能已經從它啟動。標記有 `started`、已經搬回（`error` 是 `went_back`），或就在資料資料夾裡的不看時間。不符的一直留著，這筆搬移照樣結束 |
| 原位置的 `<帳號 id>/`（資料資料夾裡是 `vm/`），搬移已經切換 | 步驟是 `removing_old`；標記的 `account` 與 `move` 都和這筆搬移相同，而且標記寫下以後檔案都沒有改過。沒有標記（那個磁碟滿了，寫不進去）就要檔案從搬移開始以後都沒有改過；標著別次搬移的只有資料資料夾裡的照這樣看，因為只有這台電腦用它，在別的位置的不刪。新的那份和它不是同一個檔案，也不比它短；新的那份與資料庫都已經確實寫到磁碟上（`docs/vm.md`〈搬到另一個位置〉）。帳號搬的時候還沒有磁碟，就只收這台電腦在那裡做到一半的（`instances/<uuid>/.creating` 記著那個位置） |
| 資料資料夾裡的 `vm/` 與 `.moving-vm/`，帳號沒有搬移的紀錄 | 標記的 `account` 是這個帳號，而且帳號的磁碟在別的位置；標著 `left` 的還要標記寫下以後沒有改過。磁碟就在資料資料夾時只刪 `.moving-vm/`，`vm/` 只拿掉標記；沒有 `instance.json` 時也只刪 `.moving-vm/`。資料庫指著的那一份自己標著 `left` 時什麼都不刪：資料庫是舊的，比較新的可能就是這裡的這一份 |

其他的一律不碰，只寫 log。資料資料夾以外的位置，沒有紀錄的資料夾就算標著這個帳號也不碰：同一個磁碟可能輪流接在兩台電腦上，兩台還原過同一份設定備份時，帳號的 id 也相同。新的位置裡已經有 `<帳號 id>/` 或 `.moving-<帳號 id>/` 時，搬移直接失敗，並說明是哪個資料夾擋著。

- 帳號的位置（`instances.disk_location_id`）只有三處會寫：新增帳號、`switch_disk`（只在 `switching`：帳號改到新的位置，步驟變成 `confirming`）與 `switch_disk_back`（只在 `confirming`：帳號改回原來的位置，刪掉這筆搬移）。後兩個各在一個交易裡完成，所以帳號的位置與搬移的步驟不會不一致。
- `begin_disk_move` 只收從帳號現在的位置出發、到另一個位置、還沒切換的搬移，否則是 `DiskMoveMismatch`；帳號已經有一筆搬移時是 `DiskMoveInProgress`。`save_disk_move` 記下步驟、`total_bytes` 與 `error`，但不能跨過切換（往前或往後都不行）。`end_disk_move` 只刪掉這筆搬移，帳號留在它那時的位置。
- `add_disk_location` 加入位置，`relocate_disk_location` 改位置的路徑，在那裡的帳號都跟著改；id 或路徑已經是另一個位置的，回 `DiskLocationTaken`。
- `remove_disk_location` 只刪除紀錄，資料夾與裡面的檔案留著。以下情況拒絕（`DiskLocationInUse`，附上使用它的帳號的 slot）：有帳號的磁碟在那裡、有搬移從那裡出發或以它為目的地、`newAccountDiskLocation` 指向它。前兩種外鍵也會擋下（沒有 `ON DELETE`）；偏好不是外鍵，只由這個函式檢查。
- 設定備份與帳號封存都不帶這兩張表。刪除帳號時，它的搬移隨外鍵刪除，位置留著；`system.reset` 見「移除所有資料」。

### `disk_leftovers`（`0080_disk_locations.sql`）

已刪除的帳號在別的位置還沒刪掉的資料夾：刪除時位置不在、留在原處的，以及已經移進 `.trash/`、還沒刪完的。搬移留在不在的位置裡的複本也記在這裡。每個資料夾一列，刪掉以後列也隨之刪除（〈磁碟在別的位置時〉）。

| 欄位 | 說明 |
|---|---|
| `location_id` | 位置的 UUID，和專用資料夾裡 `location.json` 的 `id` 相同 |
| `folder` | 資料夾在位置裡的名稱：`<帳號 id>`（帳號的磁碟、搬移切換後還沒刪的舊磁碟，或已經改名的複本）、`.moving-<帳號 id>`（還沒改名的複本），或 `.trash/<帳號 id>-<毫秒>`（已移走、等著刪除的）。和 `location_id` 一起是主鍵 |
| `instance_id` | 被刪除的帳號的 UUID；搬移留下複本的帳號可能還在 |
| `move_id` | 刪除時資料夾裡的標記要對得上的搬移；複本與搬移後還留在原位置的舊磁碟都有。`NULL` 是帳號自己的磁碟，不必有標記 |
| `path` | 刪除帳號或留下複本時位置的路徑 |
| `account` | 帳號的名稱，給通知與診斷用 |
| `deleted_at` | 刪除帳號或留下複本的時間 |

- 沒有外鍵：帳號與位置的列都可能已經不在。`Store::erase` 也不清這張表，否則外接磁碟上的那一份就沒有人記得了。
- 只記這台電腦建立的磁碟，以及這台電腦的搬移留下的；其他的不記，也不刪。
- 帳號還在的複本有兩種時候會記：上一次搬移的複本所在位置不在，帳號又開始搬到別處時（兩個可能的名稱各一列）；以及改回原來的位置時，從切換回去到搬移紀錄重新寫好之前。位置在的時候照同樣的條件刪掉，但只寫 log、不送 `disk_leftover_removed`，健康檢查也不列出，因為帳號沒有刪除。
- 刪除帳號時已經移進 `.trash/` 的也各記一列，真正刪完才拿掉：刪到一半磁碟被拔掉或 daemon 結束，daemon 下次啟動後，磁碟在就接著刪完。
- 位置的 `.trash/` 裡沒有記下來的資料夾，daemon 啟動後每個位置整理一次（那時不在的等接回來），只看名稱是 `<帳號 id>-<毫秒>` 的。帳號不在這台電腦的資料庫裡的一律不碰，可能是另一台電腦的；帳號還在的，沒刪成的磁碟（標記寫著帳號在用的也是）放回原處（搬移以後還沒從新位置啟動過的，舊磁碟也放回去，帳號可能還要搬回去），其他搬移留下的舊複本刪掉。
- 位置接回來以後只動記下的那個資料夾，專用資料夾本身留著；移除所有資料時位置在的話，空了的專用資料夾才一起刪除。
- 在刪除帳號之前寫入，刪除失敗就拿掉，所以 daemon 中途結束也不會漏記。`add_disk_leftovers` 一次寫入幾列，同一個資料夾再記一次時取代舊的；`remove_disk_leftovers` 刪掉列，沒有這一列也不算錯。
- 設定備份與帳號封存都不帶這張表。

### `conversation_project_order` 與 `conversation_links`（`0040_conversation_index.sql`）

使用者怎麼整理帳號的對話列表（`docs/conversation-sync.md`〈對話列表〉），和 `conversation_labels` 一樣存在 App 的資料庫，不寫 Claude Code 的檔案。

| 欄位 | 說明 |
|---|---|
| `conversation_project_order.instance_id` | 帳號 UUID，外鍵參照 `instances(id)`，`ON DELETE CASCADE` |
| `conversation_project_order.position` | 從 0 開始的順序；主鍵 `(instance_id, position)` |
| `conversation_project_order.project` | 專案資料夾的路徑（`IndexedProject.path`），同一帳號不重複 |
| `conversation_links.instance_id` | 帳號 UUID，外鍵參照 `instances(id)`，`ON DELETE CASCADE` |
| `conversation_links.session_id` | 子對話的工作階段 id（小寫）；主鍵 `(instance_id, session_id)` |
| `conversation_links.parent_id` | 它是從哪段對話開出來的，不能是自己 |
| `conversation_links.title` | 開出來時給的標題，可為 `NULL` |
| `conversation_links.linked_at` | 記下的時間 |

- 順序由 `conversations.arrangeProjects` 整份取代，空清單刪光。連結每個帳號最多 5000 筆，超過時刪掉 `linked_at` 最舊的；`conversations.delete` 刪掉對話時，連到它和從它連出的都刪。
- 設定備份與帳號封存都不匯出這兩張表；刪除帳號與 `system.reset` 時隨帳號刪除。

## 驗證規則

| 項目 | 規則 | 錯誤碼 |
|---|---|---|
| 帳號名稱 | 去掉前後空白後 1–40 個字元；不含控制字元；不能全是數字；不能像 `claude\d+`、`codex\d+`（不分大小寫）；不能是 UUID；不分大小寫唯一 | `invalid_name`、`name_taken` |
| 代理伺服器名稱 | 1–40 個字元；不含控制字元；不能是 UUID；不分大小寫唯一 | `invalid_name`、`name_taken` |
| 主機 | IPv4、IPv6（可加中括號）或主機名稱；國際化網域轉成 punycode；每段 1–63 個字母、數字或連字號，不以連字號開頭或結尾；總長 253 以內；最後一段不能全是數字 | `invalid_host` |
| 連接埠 | 1–65535 | `invalid_port` |
| 代理帳密 | 使用者名稱與密碼各 1–255 bytes（RFC 1929） | `invalid_request` |
| 資源 | CPU 1–64；記憶體 2048–262144 MiB；磁碟 16–8192 GiB；磁碟只能加大 | `invalid_resources` |
| 時區 | 時區資料庫裡的 IANA 名稱，存成標準大小寫；只收地名、`Etc/…`、`UTC` 與 `GMT`，舊名稱也可以 | `invalid_timezone` |
| 語系 | `ll[_CC].UTF-8` 或 `C.UTF-8`（編碼也接受 `utf8`） | `invalid_locale` |

### 帳號參照

用戶端可用四種方式指定帳號，依序解析：

1. UUID
2. slot 數字，例如 `2`（只接受 ASCII 數字）
3. 指令名稱，例如 `claude2`、`codex2`（不分大小寫）
4. 名稱（不分大小寫）

因為名稱不能是數字、不能像 `claudeN` 或 `codexN`、也不能是 UUID，所以任何參照最多只對到一個帳號。唯一的例外是 `codexN` 成為指令以前就叫 `codex2` 這種名稱的帳號：名稱留著，寫 `codex2` 時先指它；執行 `codex2` 這個指令則一律照號碼。

### 共用資料夾規則

先取得標準路徑與身分，再套用規則；路徑必須是存在的資料夾。

- 任何資料夾都可以共用，包括家目錄與它的上層、`~/Library`、`~/.ssh`、系統資料夾、`/Applications`、`/opt/homebrew`、`/Users` 與 `/Volumes` 以外的位置，以及 Windows 的任何磁碟（2026-11-16 使用者決定，見 `docs/security.md`）。只拒絕：
  - Claude Manager 自己的資料夾，以及裡面的資料夾（`folder_forbidden`）：App 的資料與 log 資料夾、`claudeN` 指令所在的資料夾（目前安裝的位置，以及這個 profile 的預設位置；安裝到別處時立刻生效，已共用而位於新位置裡的資料夾會從 Linux 撤下）。比對時不分大小寫。包含它們的資料夾（例如家目錄、`C:\`）可以共用，Linux 只是看不到其中 Claude Manager 的資料夾（`docs/vm.md`〈共用資料夾〉）。帳號磁碟的所有位置（`disk_locations`）也算在內，不論有沒有帳號使用。Linux 看不到哪些資料夾在它開機時就定下來，所以開機之後才加入的位置，要等那個帳號重新啟動，才能把包含這個位置的資料夾共用給它。
  - Mac：在 Linux 裡會蓋住 Linux 自己資料夾的路徑（`folder_replaces_linux`，參數 `linux_path`）。共用資料夾在 Linux 裡掛在相同的路徑，所以 `/` 本身，以及等於、位於或包含 `cm_model::LINUX_RESERVED_PATHS`（`/bin`、`/boot`、`/dev`、`/etc`、`/home`、`/lib`、`/lib32`、`/lib64`、`/libx32`、`/mnt/cm`、`/mnt/cm-host`、`/proc`、`/root`、`/run`、`/sbin`、`/srv`、`/sys`、`/tmp`、`/usr`、`/var`）其中之一的路徑都不行，例如 `/usr/local`、`/mnt`。以路徑段比對、分大小寫，和 Linux 相同。Mac 上實際只會碰到 `/`、`/bin`、`/sbin`、`/usr/…`、`/dev`：`/etc`、`/tmp`、`/var`、`/home` 在 macOS 是 symlink，標準路徑（`/private/etc`、`/private/tmp`、`/private/var`、`/System/Volumes/Data/home`）不衝突。
  - Windows：網路位置（UNC 路徑；對應成磁碟機代號的網路磁碟也會解析成 UNC），因為 Linux 經 `/mnt/cm-host/<磁碟代號>/…` 看到 Windows 的資料夾（`C:\` 是 `/mnt/cm-host/c`），網路位置沒有對應的位置（`folder_forbidden`）。
  - 含控制字元（包括換行）或不是標準形式（相對路徑、`.`、`..`、空的路徑段）的路徑。
  - `cm-instance` 在交給 VM 之前會再檢查一次：Claude Manager 的資料夾由 daemon 啟動帳號時交給它，Linux 自己的路徑用同一份 `LINUX_RESERVED_PATHS`。
- 最多 64 個共用資料夾（`too_many_folders`）。
- 帳號要做協作任務或接手駕駛員對話時，daemon 自動把專案的資料夾共用給它、可以修改（只能讀取的改成可以修改），並在存取紀錄記下是哪個任務（`folder_access.task_*`，`FolderView.sharedForTasks`）；見 `docs/delegation.md`〈自動共用資料夾〉。使用者之後改回只能讀取或移除，以使用者的為準。
- 帳號的 Linux 看到的是：共用給它、路徑與身分都沒變、規則仍允許的資料夾；舊版留下的巢狀資料夾只交出外層那個，所以交給 VM 的資料夾永遠不重疊（`cm-instance` 也會拒絕重疊的組合）。資料夾的變更在回應之前就套用到執行中的帳號（最多等 30 秒）。
  - 當下不能用的資料夾（例如 daemon 隨開機啟動時，外接磁碟或網路磁碟還沒掛上）先不交出。daemon 每 5 秒（`Timing.folder_recheck`）再看一次所有共用資料夾，有帳號該看到卻沒交給它的資料夾時，重新算一次所有帳號的資料夾（`sharing::sync`）：執行中的帳號立刻掛上，對話檢視也包含它的專案；停止的帳號下次開機帶上（`sharing/recheck.rs`；測試：`tests/late_folders.rs` 以 fake harness 重新啟動 daemon 時資料夾不在；資料夾回來後，之後才開機的帳號與執行中的帳號都拿到它，對話檢視的規則也包含它）。
  - 變得不能用的資料夾只記 log、不因此撤下：磁碟一時沒回應，不該讓執行中的工作階段失去資料夾。它在下一次重新計算時撤下，和以前一樣。
  - daemon 已經交給帳號、但帳號開機或套用時剛好不在（因此略過）的資料夾，由帳號自己的 runtime 每 5 秒再檢查一次，回來就重新套用，執行中的帳號不必重開（`cm-instance` 的 `late_folders.rs`，見 `docs/instance.md`〈key 與套用順序〉）。
  - 每個資料夾變得不能用時記一次警告（`a shared folder cannot be used now`，`why` 是 `missing`、`changed`、`inaccessible` 或 `forbidden`；`cause` 是 `refused`（`EPERM`，macOS 拒絕背景服務：隱私權設定、資安軟體或一時的拒絕）、`no_permission`（`EACCES`，資料夾本身的權限）或 `disk_missing`（`/Volumes` 下的磁碟沒有連接）；`errno` 是系統的錯誤名稱），不能用的原因變了再記一次（`a shared folder still cannot be used, now for another reason`），恢復時記一則（`a shared folder can be used again`，`out_for_secs` 是不能用了多久），補交時記一則（`a shared folder can be used now`）。`changed`（路徑上換成另一個資料夾）仍要重新共用才會回來。
  - 這幾個轉折也以 `folder.changed` 送出：`FolderView.issue.unreachableSince` 是 daemon 第一次發現它不能用的時間（只在記憶體，daemon 重新啟動後從頭算），只在資料夾是 `missing` 或 `inaccessible` 時出現，恢復後消失（`sharing/outages.rs`；測試：`tests/late_folders.rs` 讓執行中帳號的資料夾暫時打不開，再恢復）。
  - 2026-11-25 兩則使用者回報：外接 SSD 上的共用資料夾約 35 分鐘裡，daemon 與它的 cm-vmhelper 開檔都得到 `EPERM`，之後自己恢復；Finder 打得開，TCC 紀錄也是允許。哪個 macOS 元件拒絕的仍不知道；之前「重新檢查」只說 `folder_access_denied` 並指向隱私權設定，log 也沒有 errno。
  - `sharing::sync` 讀設定與交出目標在同一把鎖內（`Daemon.sharing_updates`），所以這個定時的重新計算和使用者的變更同時發生時，舊設定算出的目標不會蓋過新的（例如剛停止共用的資料夾又被交回去）。
  - 2026-11-23 使用者回報：Mac 重新開機後 daemon 比外接磁碟早啟動，外接磁碟上的共用資料夾一直沒交給帳號，重新啟動帳號也一樣，要等共用資料夾或對話同步的設定有變更（或重啟後台服務）；在那裡開始的對話，帳號接續時 Claude Code 說 `No conversation found with session ID`。
- 共用資料夾不重疊：
  - 資料夾在某個共用資料夾裡時，不建立新的共用；要讓還不能存取的帳號使用，必須共用外層的資料夾（`folder_inside_shared`），用戶端要先徵得同意。
  - 資料夾裡已有共用資料夾時，只有明確同意（`replace`）才會建立，並在同一個交易中取代裡面的資料夾；能存取被取代資料夾的帳號，都會改為存取新的資料夾（`folder_contains_shared`）。
  - 比對的是標準路徑，以路徑段為界：`/a/project2` 不在 `/a/project` 裡。

工作階段開始前，`cwd` 必須位於某個共用給該帳號的資料夾內，且該資料夾的路徑與身分都沒有變；否則回 `folder_not_shared`、`folder_missing`、`folder_changed` 或 `folder_access_denied`。

## 執行狀態（只在記憶體）

```
Stopped ──start──▶ Starting{phase} ──▶ Running ──stop──▶ Stopping ──▶ Stopped
                        │                                    ▲
                        └──失敗──▶ Failed{error} ──start─────┘（可以再啟動）
刪除時：先停止，再進入 Deleting
```

- 開機階段的列舉順序為：`waitingForDownload`、`checkingProxy`、`preparingDisk`、`firstTimeSetup`、`startingLinux`、`tidyingFirmware`、`waitingForLinux`、`connectingFolders`、`ready`（實際會跳過不需要的階段）。
  - `tidyingFirmware` 只出現在 Windows 上韌體要整理變數區的那次開機，取代 `waitingForLinux`（見 `docs/vm.md`）。
  - 時區跟隨代理、還沒確認的帳號，在下面的順序之前先有一次 `checkingProxy`：查出口，最多 45 秒，查不到就失敗（[proxies.md](proxies.md)〈啟動時〉）。
  - 真正的 VM 依 `waitingForDownload`、`checkingProxy`、`preparingDisk`、`startingLinux`、`waitingForLinux`、`firstTimeSetup`（首次開機的 cloud-init）、`connectingFolders`、`ready` 的順序出現；每個階段做什麼見 `docs/protocol.md`「帳號的執行環境」。
  - 模擬執行環境（開發與測試）使用相同的順序，只是不會出現 `waitingForDownload`。
- `InstanceStatus`：`{state, since, sessions, pendingRestart, signedInAs?, signedInFromDesktop?, lastError?, setup?, proxyHealth?}`。
  - `setup`：Linux 裡第一次安裝 Claude Code 的進度（`claudeCode` 步驟另有下載進度，每秒最多更新一次），只在 Linux 執行時存在。模擬執行環境也會送出同樣的步驟。
  - `proxyHealth`：該帳號網路閘道對代理伺服器的健康度，只在啟動中與執行中存在。
  - `signedInAs`：Linux 登入 Claude 的 email：Claude Code 的，從 `~/.claude.json` 讀出；它沒有自己的登入時是桌面版記錄的（`signedInFromDesktop`）。
  - `pendingRestart`：執行中修改資源時為 `true`。時區與語系在執行中的 Linux 裡立刻套用（套用不了時退回原來的值並回錯誤，什麼都不改）；更換代理伺服器會立刻生效（連線重設、DNS 快取清空），不需要重新啟動。
- 每個帳號由一個 actor 處理所有啟動、停止與刪除，所以這些操作不會互相交錯；開機中再次啟動會加入同一次開機。
- 工作階段（`SessionInfo`：`id`、帳號、`claude` 或 `shell`、跑的是另一家的程式時是哪一家、`cli` 或 `gui`、`cwd`、來源、開始時間）會讓帳號保持忙碌；最後一個工作階段結束後開始倒數 `idleStopMinutes`，期間有新的工作階段就取消。
  - 每個帳號只有一個閒置計時器：真正的 VM 由 `cm-instance` 計時（第一次安裝 Claude Code 期間也不算閒置），偏好設定一改就套用；模擬執行環境由帳號的 actor 計時（同樣不計算第一次安裝期間）。
  - 閒置計時用單調時鐘，Mac 睡眠的時間不算。
  - 背景服務保管的對話分頁，工作階段跟著程式、不跟著 App 的連線：App 沒開時它們照樣讓帳號保持忙碌，直到依閒置規則結束（`docs/protocol.md`「保管中的對話分頁」）。所以沒人看的對話一輪結束後，約 2 × `idleStopMinutes` 帳號才停止；插件開著、還歸插件的對話不依閒置規則，要等插件結束它或停下。
- Mac 從睡眠中醒來時（整個 daemon 一個偵測器，每 5 秒比對牆上時鐘與單調時鐘），每個執行中的帳號都會重設 DNS、推送 Linux 時鐘、重新探測代理伺服器。
- 資源（CPU、記憶體）在下一次開機時套用；磁碟加大時在下一次開機前擴大檔案，Linux 開機時自動擴大檔案系統。時區與語系一改就交給帳號的執行環境（`InstanceRuntime::set_environment`）：Linux 執行中立刻套用並留在它的磁碟上，停止時每次開機都會套用目前的設定；Linux 不認得的時區或語系會讓修改失敗，什麼都不存。跟隨代理的帳號由 daemon 自己改這兩個值，Linux 不認得出口的時區時改用那個國家的（[proxies.md](proxies.md)〈怎麼決定時區與語言〉）。
- daemon 重新啟動後，所有帳號都是 `Stopped`。

### 帳號的 Linux 檔案

`instances/<uuid>/` 由 daemon 在建立帳號時建立，`cm-instance` 在裡面放自己的項目：`instance.json`（建立完成的紀錄）、`.creating`（建立中）、`vm/`（磁碟、seed、EFI 變數、machine id、helper 與 console 的 log）、`keys/`（SSH 金鑰）。資料夾裡的其他東西（例如到 v0.1.62 為止的版本留下的主機瀏覽器資料 `browser/`、daemon 的頭像 `avatar.png`）一律不碰；中斷的建立只清掉自己的項目。有記號 `.worker` 的不是帳號，是匯出或建立帳號時暫時開的維護 VM（`docs/instance.md`〈維護 VM 的資料夾〉）。

帳號的磁碟在別的位置時（〈帳號磁碟的位置〉），`vm/` 換成那裡的 `<帳號 id>/`，其他項目不變。建立帳號的 Linux 與每次開機之前，都先核對位置：

- 專用資料夾在、只有使用者自己能存取，`location.json` 讀得懂，而且 `id` 與 `profile` 都相同。
- 已經建立的帳號（有 `instance.json`），`disk.img` 與 `seed.img` 也要在那裡。

有一項不符就停下來：位置不在時絕不新建磁碟，不下載基底映像，也不改放到資料資料夾。位置裡只建立 `<帳號 id>/` 這一層，不補建專用資料夾。沒有位置的帳號不做這些核對，和以前相同。

### 元件

`components/linux/<版本>/{disk.raw, image.json}` 與 `components/linux/current`，下載暫存在 `downloads/`。安裝、取消、移除見 `docs/protocol.md`「元件」。帳號第一次啟動時若沒有基底映像會自動安裝；之後即使移除基底映像，已建立的帳號仍可使用（磁碟是獨立的 clone）。

## 刪除帳號

1. 使用者輸入該帳號的指令名稱（例如 `claude2`）確認；不符時回 `confirmation_mismatch`（參數 `expected`）。
2. 停止帳號：工作階段收到 `instance_stopping` 通知後結束，VM 停止；狀態變成 `Deleting`。
3. 把 `instances/<uuid>` 改名移到 `trash/`。之前先停止監看帳號的私人對話區，並讓這台電腦對它對話列表的讀取等到改名結束（`docs/conversation-sync.md`）：Windows 在資料夾裡有東西開著時不准改名，而監看一直開著私人區。Windows 仍拒絕（`ERROR_ACCESS_DENIED`、`ERROR_SHARING_VIOLATION`）時，約 5 秒內再試幾次，等剛結束的程式、防毒掃描等放開檔案。磁碟在別的位置的帳號，那裡的 `<帳號 id>/` 先移到那個位置自己的 `.trash/`，見下方〈磁碟在別的位置時〉。
4. 在同一個交易中刪除帳號列；`folder_access`、`mcp_disabled`、`ssh_access`、`workspaces`（帳號自己的資料夾留在磁碟上）、`ssh_server_access`（它在 SSH 伺服器上的背景工作、傳輸與轉發同時結束），以及它的成員卡（`crew_members`）、舊協作表裡它的列（參與的舊任務連同歷程、通知、交接包與風險標記，由刪除交易明寫刪除）隨之刪除；協作的任務與目標留著（`docs/crew.md`）。交易成功後，帳號在這台電腦 SSH 設定裡的設定段、`known_hosts` 行與私鑰也移除（最後一個開啟的帳號被刪除時，連同 `~/.ssh/config` 裡的區塊與整個受管理的資料夾）。選擇「一併刪除代理伺服器」且已沒有其他帳號、SSH 伺服器使用，也沒有別的代理先經過它時，代理伺服器也在這個交易中刪除，之後移除它的 Keychain 項目。
5. 交易成功後才在背景清除 `trash/` 裡的檔案（不跟隨任何連結）；交易失敗則把檔案搬回原處，帳號恢復為 `Stopped`。刪除途中 daemon 結束、斷電，或沒能搬回原處時，下次啟動先把資料庫裡還有的帳號（`trash/` 裡名稱是它的 id、而且有 `instance.json` 的資料夾）搬回 `instances/`，才清空 `trash/`；搬不回去的留在 `trash/`，記進 log，下次啟動再試。所以在背景清除時先刪 `instance.json`。它保管中的對話分頁（`chats/<host>/`，程式已隨帳號停止）也刪除，各發一則 `chatHost.removed`。
6. 發出 `instance.removed`，以及受影響的 `folder.changed`、`proxy.removed`。

slot 不會因為刪除而回收：刪掉 `claude2` 後，下一個新帳號是 `claude3`。

### 磁碟在別的位置時

刪除帳號與移除所有資料都只刪帳號自己的那一份。兩台電腦可以共用同一個外接磁碟，帳號的 id 也可能相同（還原過備份），所以不掃描位置、不只憑資料夾的名稱刪除：

1. 核對位置：專用資料夾在，`location.json` 的 `id` 與 `profile` 相同。磁碟還要是這台電腦建立的（`instances/<uuid>/` 裡有 `instance.json`，或 `.creating` 記著的就是這個位置），不是的留著，只記 log。
2. 把 `<位置>/<帳號 id>/` 改名成同一個磁碟上的 `<位置>/.trash/<帳號 id>-<毫秒>`，再把 `instances/<uuid>` 移到 `trash/`，最後才改資料庫。移除所有資料時，停下所有帳號以後才讀每個帳號的位置，之前可能還有搬移在換位置。帳號還有沒收完的搬移時，它在另一個位置的那一份一起移走：切換後的舊磁碟（搬的時候還沒有磁碟的帳號，只收這台電腦在那裡做到一半的），或帳號沒有換過去的複本。複本可能叫 `.moving-<帳號 id>/`，也可能已經叫 `<帳號 id>/`（改名後中斷，或搬回了原位置），兩個名稱都找，有那一次搬移的標記（`.cm-move.json`）才移走。切換後的舊磁碟，與已經叫 `<帳號 id>/` 的複本，還要從搬移以後沒有被寫過（從標記寫下的時間算，舊磁碟沒有標記就從搬移開始算；複本的例外見〈`disk_locations` 與 `disk_moves`〉的表）：共用這個磁碟的另一台電腦可能接著在用，它寫的東西別處沒有，所以留著，只記 log；先前已經核對出這樣（`oldDisk.isUsedElsewhere`）的，位置這時不在也不記進 `disk_leftovers`。
3. 任何一步失敗，已經移走的都改名放回原處，帳號恢復為 `Stopped`。daemon 中途結束的，下次啟動時兩邊都放回去，位置不在的等接回來。資料庫改好以後，才在背景刪除 `.trash/` 裡的檔案；刪完之前都記在 `disk_leftovers`，中斷了下次啟動再接著刪。

位置不在時（磁碟沒接上、讀不到，或 20 秒內沒有回應），帳號照樣刪除：資料資料夾裡的部分刪掉，留在那個位置的記進 `disk_leftovers`，並送出 `disk_leftover` 通知。之後每 5 秒看一次記著的位置（沒有回應的隔 10 分鐘），接回來時只動記下的那一個資料夾，而且四項都符合才移進 `.trash/` 刪除，再送出 `disk_leftover_removed`（清了哪些帳號、空出多少）：

- `location.json` 還是同一個位置。
- 記下時已確認是這台電腦建立的；複本與搬移後的舊磁碟，裡面的標記要是記下的那一次搬移（`move_id`），標著 `left` 或 `current` 的在標記寫下以後也沒有被寫過（有 `started` 的除外）。沒來得及寫標記的舊磁碟分不清是誰的，留著。
- 現在沒有帳號的磁碟在那裡，也沒有搬移用到它：還原備份會沿用帳號的 id，同名的資料夾可能已經是新的磁碟。
- 資料夾裡沒有檔案在刪除帳號以後修改過（Finder 自己寫的 `.DS_Store` 不算）：磁碟可能在另一台電腦上接著用了。還沒改成正式名稱的複本（`.moving-<帳號 id>`）不看這一項：沒有人會從它啟動，比較新的檔案是那次搬移自己寫的，磁碟卡住時會到刪除帳號以後才寫完。已經叫 `<帳號 id>` 的複本要看，只有那次搬移自己的標記（`.cm-move.json`，與寫到一半的 `.cm-move.json.new`）不算：磁碟卡在寫標記的那一步時，同樣到那以後才寫完。舊磁碟的標記照算，它有沒有再被用過就是從標記寫下的時間看的。

有一項不符就留著，只記 log：正被帳號或搬移使用的，等它不再使用時再看；其他的到 daemon 下次啟動才再看一次。資料夾已經不在時，刪掉那一列。

## 移除所有資料

`system.reset`（確認文字 `remove all data`）一次刪除所有帳號（依上面的方式，包括 `claudeN`、`codexN` 連結與本機 SSH 連線的設定）、所有共用資料夾、代理伺服器與它們的 Keychain 帳密、SSH 伺服器與鑰匙圈裡的密碼和私鑰、帳號間共用的對話、保管中的對話分頁（整個 `chats/`）、桌布（`wallpaper.jpg`）、語音輸入的兩把金鑰（`voice:asr`、`voice:llm`），以及 `shortcuts` 以外的偏好；資料庫的部分在同一個交易中完成（`Store::erase`）。下載的元件、log、`next_slot` 與終端機指令的安裝紀錄保留。沒有帳號使用的磁碟位置，`disk_locations` 裡的紀錄也在這個交易中刪除。細節見 `docs/protocol.md`「移除所有資料」。

帳號在別的位置的檔案，照〈磁碟在別的位置時〉一起刪除；刪完後專用資料夾只剩 `location.json` 與空的 `.trash/` 時，連專用資料夾也刪掉，還有別的東西（例如另一台電腦的帳號）就留著。位置不在的帳號，`disk_leftovers` 的列（位置的 id 與路徑、資料夾的名稱、帳號的 id 與名稱、刪除的時間）留著不清：少了它們，磁碟接回來以後就沒有人知道那裡還有要刪的磁碟。清掉以後列也刪除。

## 設定備份（`.cmbackup`）

使用者可以把設定存成一個以密碼加密的檔案，之後在同一台或另一台 Mac 上還原。方法見 `docs/protocol.md`「設定備份」。

### 包含與不包含

| 包含 | 不包含 |
|---|---|
| 帳號（`instances` 的每個欄位，`lan_access` 與 `disk_location_id` 除外） | Linux 磁碟、seed、EFI 變數、machine id |
| 代理伺服器，以及 Keychain 裡的帳密 | SSH 金鑰；SSH 伺服器（`ssh_servers`）與它們的機密；本機 SSH 連線的開關與金鑰（還原後一律關閉）；協作（`crew_*` 與舊協作的各表）；區網存取的開關（還原後一律關閉） |
| 共用資料夾的路徑、能存取的帳號與只能讀取的帳號 | log、執行狀態、`daemon-state.json` |
| 偏好設定，`shortcuts`、`wallpaper` 與 `newAccountDiskLocation` 除外 | 資料夾身分（inode 與建立時間只對原本那台 Mac 有意義） |
| `next_slot` | 桌布：`wallpaper.jpg` 與偏好 `wallpaper` |
| 語音輸入的設定（偏好 `voice`） | 語音輸入的金鑰（Keychain `voice:asr`、`voice:llm`；還原後要重新輸入） |
| | 保管中的對話分頁：`chats/` 的紀錄與相片、`run/chats/` 的橋接紀錄 |
| | 帳號的 Linux 磁碟在哪個位置（`disk_location_id`、`disk_locations`、`disk_moves`）與偏好 `newAccountDiskLocation` |
| | Codex 的登入，與這台電腦記著的 Codex 上次看到的樣子（`codex_accounts`、`codex_threads`）；還原後新增的帳號要重新登入 |
| 帳號頭像（`avatarImage`），總共最多 12 MiB 的 base64，依顯示順序放得下的才放 | |

`shortcuts` 記錄的是這台 Mac 上指令連結與啟動檔的位置，所以不備份，還原時也保留目前的值。桌布的圖只存在這台電腦，所以偏好 `wallpaper`（它的版本與顯示方式）同樣不備份，還原時保留目前的值；備份裡若有這個鍵也略過。磁碟的位置也只對這台電腦有意義，所以帳號的位置與偏好 `newAccountDiskLocation` 都不備份：還原不改既有帳號的位置與這個偏好，還原時新增的帳號和新建的帳號一樣，磁碟放在 `newAccountDiskLocation` 的位置。

### 檔案格式

- 整個檔案是 [age](https://age-encryption.org/v1) v1 格式，只有一個 scrypt（密碼）收件者，可以用 `age --decrypt` 以相同密碼解開。
- scrypt 工作係數固定為 18（N = 2^18，約 256 MiB 記憶體；Apple silicon 上約 0.3 秒），不依各台 Mac 的速度調整，讓備份在任何一台 Mac 上都打得開。讀取時最多接受 20，超過時回 `backup_unsupported_version`，避免特製的檔案讓 daemon 花上幾分鐘或數 GiB 記憶體。
- 檔案上限 16 MiB，解密前就先檢查大小；只讀一般檔案（FIFO 等特殊檔案一律拒絕）。
- 解密後是一個 JSON 物件，所有欄位都是 camelCase：

  ```json
  {
    "format": "cm-backup",
    "version": 1,
    "createdAt": "2026-10-14T10:00:00Z",
    "appVersion": "0.1.0",
    "instances": [
      {"id": "0192…", "slot": 1, "name": "Work", "color": "blue", "proxyId": "0192…",
       "timezone": "Asia/Taipei", "locale": "zh_TW.UTF-8",
       "resources": {"cpus": 4, "memoryMib": 4096, "diskGib": 32},
       "shareSessions": true, "sortOrder": 0,
       "createdAt": "…", "updatedAt": "…"}
    ],
    "proxies": [
      {"id": "0192…", "name": "tokyo", "host": "proxy.example.com", "port": 1080,
       "credentials": {"username": "…", "password": "…"},
       "createdAt": "…", "updatedAt": "…"}
    ],
    "folders": [{"path": "/Users/me/Developer/app", "accounts": ["0192…", "0193…"], "readOnly": ["0193…"]}],
    "preferences": {"language": "zh-TW", "idleStopMinutes": 30, "…": "…"},
    "nextSlot": 2
  }
  ```

- 沒有帳密的代理伺服器，`credentials` 為 `null`。有經 Xray-core 的代理時備份寫 `version` 2，那些代理多了 `protocol`、`detail` 與節點設定；其中有經前置節點的 SOCKS5 時寫 version 3；有先經過別的代理的就寫 version 4，那些代理多了 `front`（備份裡另一個代理的 id）；有「只有 Codex」的帳號時寫 version 5，那些帳號多了 `"hasClaude": false`。舊版 App 會拒絕，不會少了前置就直連，也不會把只有 Codex 的帳號還原成一個空的 Claude 帳號；只有單獨的 SOCKS5、帳號都有 Claude 時照舊寫 version 1，五種都讀得到。資料庫說有帳密、Keychain 裡卻找不到時，備份照樣建立，但不含那組帳密，並記 log。
- 帳號的 `avatarImage` 是頭像 PNG 的 base64，沒有頭像（或超出 12 MiB 的總額，記 log）時不寫這個鍵，所以檔案仍在 16 MiB 以內、版本號不變，舊版讀得懂並略過它。讀取時重新解碼並轉成 512×512 PNG，用不了的圖只略過、記 log，不算 `backup_corrupt`。
- 帳號的 `hardware` 保存完整硬體 profile；舊版備份可能省略此欄位，讀取時保留為未提供，不套用固定的測試身分。提供的 profile 必須通過硬體欄位驗證。
- 讀取時先只看 `format` 與 `version`：`format` 不是 `cm-backup` 或 `version` 比這個版本新，回 `backup_unsupported_version`；`version` 小於 1 或缺少欄位則是 `backup_corrupt`。
- age 的驗證碼保證內容沒被改過，但仍會檢查內容是否自相矛盾，任何一項不符就是 `backup_corrupt`：
  - 帳號的 id、slot、名稱不重複（名稱比對方式同資料庫：只有 ASCII 字母不分大小寫），每個 slot 都小於 `nextSlot`，資源在範圍內，`proxyId` 指向備份裡的代理伺服器，Claude 與 Codex 至少有一個。
  - 代理伺服器的 id、名稱不重複，帳密符合長度規則；`front` 指向備份裡的另一個代理，不繞圈，前面最多 4 個，都不是隱藏的代理。
  - 共用資料夾最多 64 個，路徑是不重複的絕對路徑（沒有控制字元，也沒有空的、`.` 或 `..` 路徑段），`accounts` 都是備份裡的帳號，`readOnly` 與舊版的 `writer`（有的話）都在 `accounts` 裡。
  - 偏好設定疊在預設值上之後仍然有效。
  - 名稱、主機、時區、語系依「驗證規則」檢查。
- 解析錯誤只記錄行與欄，不記錄解析器的訊息，因為那可能引用到解密後的內容（例如密碼）；偏好設定不含機密，是唯一保留解析器訊息的地方。
- 建立備份時，明文 JSON 與解密後的內容都放在用完即清除的記憶體（`Zeroizing`）中。

### 還原規則

還原把備份合併進目前的設定：相同的項目會被備份的內容取代，備份裡沒有的東西不會被刪除。

1. 有帳號不是「已停止」或「啟動失敗」，或還有工作階段時，回 `busy`。檢查之前先讓所有帳號的 actor 暫停接受啟動與刪除，直到還原結束，所以檢查與寫入之間不會有帳號開始執行。
2. 依目前的資料規劃每一項：
   - **代理伺服器**：依 id 取代或新增。名稱已被其他代理伺服器使用時，改名為 `名稱 (2)`、`名稱 (3)`…（必要時截短，維持 40 個字元以內），並在結果中記下原本的名稱。備份裡沒有的代理若因為還原的前置，前面變成超過 4 個，整份回 `proxy_front_invalid`（`too_many`，`proxy` 是那個代理），什麼都不改。
   - **帳號**：依 id 取代或新增。
     - 已存在的帳號保留原本的 slot、建立時間與磁碟的位置；磁碟大小取兩者中較大的，因為磁碟只能加大。
     - 新的帳號有 Claude、Codex 或兩個都有，照備份的；沒寫的是以前的備份，只有 Claude。已存在的帳號補上備份裡有、它現在沒有的那一家（下次啟動時安裝），已經有的不拿掉：拿掉要在它的 Linux 裡做（`docs/codex.md`〈加入與移除〉），還原不做這件事。
     - 新的帳號沿用備份裡的 slot；這個 slot 已被其他帳號使用時，改用下一個 slot（`max(目前的 next_slot, 備份的 nextSlot)` 起算），和新建帳號一樣，不會撿回已刪除帳號空出來的 slot。結果中記下原本的 slot。
     - 名稱衝突的處理同代理伺服器。
     - 同架構的 `hardware` 完整沿用備份。舊備份未提供硬體、或備份來自其他架構時，沿用目前相容的 profile（RAM 配置改變才調整記憶體描述）；沒有相容 profile 才依本機架構產生新身分，並避開已用的 MAC。再次還原不會重新產生身分或記憶體序號。
   - **`next_slot`**：取目前的值、備份的 `nextSlot` 與新分配的 slot 中最大的，只增不減。
   - **共用資料夾**：依路徑比對。
     - 已共用的資料夾保留自己的 id、身分，以及原本就能存取的帳號的權限，只把備份裡的帳號加進存取清單。
     - 加進存取清單的帳號依備份的 `readOnly` 決定能否修改。0.1.18 以前的備份沒有 `readOnly`，而是以 `writer` 指定唯一可修改的帳號（`null` 為全部唯讀）：`writer` 以外的帳號都只能讀取。更早的備份連 `writer` 都沒有：只共用給一個帳號的資料夾由它修改，共用給多個帳號的全部唯讀，等使用者自己開放，而不是猜。
     - 新的資料夾：路徑符合共用資料夾規則、在這台 Mac 上存在，且標準路徑與備份的寫法相同時，記下現在的資料夾身分。否則照樣保留，但身分記為 inode 0（沒有資料夾的 inode 是 0，所以永遠對不上），在結果中標示 `missing`、`changed`、`inaccessible` 或 `forbidden`；它會顯示為「不存在」或「已變更」，要重新共用（會再檢查一次規則）才能使用。
     - 還原不合併重疊的資料夾，處理方式同「舊版留下的重疊資料夾」；合計超過 64 個時回 `too_many_folders`。
   - **偏好設定**：備份裡的每個欄位蓋過目前的值，`shortcuts`、`wallpaper` 與 `newAccountDiskLocation` 除外。
3. 在同一個資料庫交易中寫入所有變更；代理的 `front_id` 等每個代理都寫入後才填。名稱互換的項目（例如兩個代理伺服器對調名稱）先暫時改名為自己的 id，再寫入新名稱，避免中途撞名。
4. 交易提交前寫入代理伺服器帳密：
   - 已存在的代理伺服器，先讀出原本的帳密。
   - 任何一筆寫入失敗，就放棄交易，並把已寫入的帳密改回原本的值（原本沒有就刪除）。
   - 交易提交失敗時，同樣把帳密改回原本的值。
5. 提交之後：
   - 備份裡沒有帳密、但原本有帳密的代理伺服器，刪除 Keychain 裡的帳密。
   - 新帳號建立 `instances/<uuid>`、啟動 actor（「已停止」）；終端機指令已安裝時，加上它的 `claudeN`、`codexN` 連結。
   - 已存在的帳號由 actor 換成新的設定。
   - 被還原的帳號的本機 SSH 連線都關閉（資料列在交易中刪除），這台電腦上的 SSH 設定與金鑰隨之重寫；Linux 裡的授權在下次啟動時移除。
   - 被還原的帳號的區網存取都關閉（交易中寫入 `lan_access = 0`），已存在帳號的網路閘道隨即停止直連區網。
   - 備份帶著頭像的帳號：在帳號資料夾寫入 `avatar.png` 並記下版本（各自持有帳號更新鎖；失敗只記 log）。備份沒帶頭像的帳號保留原本的頭像。
   - 依序發出 `proxy.changed`、`instance.changed`、`folder.changed`、`prefs.changed`。
6. 新帳號沒有 Linux 磁碟，第一次啟動時會從頭設定 Linux；Claude 與 Codex 的登入都存在 Linux 裡，所以也要重新登入。

同一份備份還原第二次時，所有項目都已依 id 或路徑存在，名稱與 slot 的衝突也會得到同樣的結果，所以設定不會再改變。

## 遷移與備份

- 開啟資料庫時，若有尚未套用的遷移且資料庫不是全新的，先用 `VACUUM INTO` 備份成 `state.db.pre-v<N>`（N 為升級後的版本）；這樣連 WAL 裡尚未寫回的內容也會備份到。
- 遷移在單一交易中進行，失敗會整個復原。
- 協作討論板早期的測試版把討論板的遷移當成第 71、72 版執行過（現在排在 `0073`、`0074`），所以它留下的資料庫有討論板的表，卻沒有 `0071`、`0072` 的改動。開啟時認得這種資料庫（第 71 或 72 版、沒有 `plugin_grants` 與 `0071` 加的欄位、`0073` 建的表與欄位都在，`0074` 加的欄位只在第 72 版有），在同一個交易裡先補上 `0071`、`0072` 與早期缺的兩個部分索引，再照常往下升級（第 71 版接著跑 `0074`）；備份與失敗復原同上。條件對不上的資料庫照一般遷移處理；討論板缺表或缺欄位的也是，因為認了就會跳過 `0073`、`0074`，缺的以後補不回來（`crates/cm-store/src/crew_board_test_builds.rs`）。
- 協作指令核准的測試版把核准規則的遷移當成第 71 版執行過（現在排在 `0075`，檔案相同），所以它留下的第 71 版資料庫有 `0075` 建的表，卻沒有 `0071`–`0074` 的改動。開啟時認得這種資料庫（第 71 版、`0071`–`0074` 建的表與欄位一樣都沒有、`0075` 建的表與索引都在且和它建的一字不差），在同一個交易裡依序補上 `0071`–`0074`、跳過 `0075`，再照常往下升級；備份與失敗復原同上，條件對不上的照一般遷移處理（`crates/cm-store/src/approval_rules_test_build.rs`）。
- 資料庫版本比程式新時拒絕開啟，不嘗試降級。

## 終端機指令

`cm` 與每個帳號的 `claude<slot>`、`codex<slot>`（有哪一家就有哪一個）是指向 `cm` 程式的 symlink，放在同一個資料夾；安裝狀態存在偏好 `shortcuts`：

| 欄位 | 說明 |
|---|---|
| `dir` | 連結所在的資料夾（絕對路徑）。預設：正式版 `~/.local/bin`，開發版 `~/.local/share/dev.zoe.claude-manager.dev/bin` |
| `nameForCm` | 管理指令的名稱：`cm`，或 `cm` 已被其他程式使用時的 `claude-manager`。安裝後不再改變 |
| `rcFile` | Claude Manager 加入 PATH 區塊的 shell 啟動檔；沒有加時為 `null` |
| `rcFileCreated` | 啟動檔是 Claude Manager 建立的；移除區塊後變成空檔就一併刪除，讓家目錄回到安裝前的樣子 |
| `program` | 建立連結時 `cm` 的位置。App 搬家後，指向這裡的連結仍算 Claude Manager 的，會被修復；修復完成後更新為新位置 |

- 偏好讀不懂或路徑不是絕對路徑時，整個 `shortcuts` 視為未安裝。
- 只有指向目前的 `cm`，或指向 `program` 記錄的位置的連結，才算 Claude Manager 的；其他檔案（包括別的工具留下、同樣叫 `cm` 的懸空連結）一律不取代、不刪除。
- 帳號建立或刪除、加入或移除其中一家時，以及 daemon 啟動時，都會依 `shortcuts` 調整連結（詳見 `docs/protocol.md`「終端機指令」）。
- PATH 區塊的格式與移除規則見 `docs/protocol.md`；移除後，啟動檔的每個位元組都和加入前相同。

## 機密

- 代理伺服器帳密存在登入鑰匙圈：service 為 App 識別碼，account 為 `proxy:<uuid>`，內容為 JSON `{username, password}`。經 Xray-core 的代理（含經前置節點的 SOCKS5），整段節點設定（含 UUID、密碼、金鑰）存在 `proxy-core:<uuid>`，壓縮後的 JSON 最多 1536 bytes；只在啟動 Xray-core 時經 stdin 交給它。先經過別的代理的，各自的機密照舊分開存，接好的路線只在記憶體裡。
- 隱藏的代理伺服器的位址與帳密存在 `hidden-proxy:<uuid>`，內容為 JSON `{host, port, username?, password?}`（見「隱藏的代理伺服器」），不經 `Debug`、log、錯誤訊息或任何回應離開 daemon。`company_proxies.seat` 只存席位的雜湊，不存 email。
- 在 Claude Manager 加入的 MCP 伺服器的 env 與 header 值，存在同一個 service 的 `mcp:<uuid>`，內容為 JSON `{env, headers}`（Windows 認證管理員每筆最多 2560 bytes，所以拆成 `mcp:<uuid>:<n>` 多筆，`mcp:<uuid>` 記筆數）。
- SSH 伺服器的密碼或私鑰存在 `ssh:<uuid>`，內容為 JSON `{password}` 或 `{privateKey}`（未加密的 OpenSSH 格式；匯入時已用密語解開，密語不保存）；Windows 拆筆方式同 MCP。
- 語音輸入的金鑰存在 `voice:asr`（火山引擎新版控制台的 API Key）與 `voice:llm`（潤色服務的 API Key），內容是金鑰本身（UTF-8，最多 4096 bytes）；Windows 拆筆方式同 MCP（`voice:asr` 記筆數、`voice:asr:<n>` 是內容）。用戶端只能以 `voice.setKey` 寫入或刪除，`voice.status` 只回有沒有；只有 daemon 讀，放在 HTTP 標頭送給設定的服務，不寫進 log、錯誤訊息、設定備份或回報。
- 密碼在記憶體中以 `SecretString` 保存，不會出現在 `Debug` 輸出或 log；只有從用戶端送往 daemon 時才以明文經過本機 socket。
- Keychain 拒絕存取時回 `keychain_denied`，其他失敗回 `keychain_failed`。
- 設定備份裡有代理伺服器帳密，整個檔案以備份密碼加密，檔案權限 0600（見「設定備份」）。備份密碼至少 12 個字元，同樣以 `SecretString` 保存，不寫進 log。
- 含模擬執行環境的開發版可以設定 `CM_SECRETS=memory`：帳密只放在背景服務的記憶體裡，停止後就消失，手動測試時完全不碰鑰匙圈。正式版、正式 profile、安裝好的 App 或其他值一律使用鑰匙圈。

## daemon 啟動與異常結束

1. 建立資料夾（0700），取得 `run/daemon.lock`；已被持有就直接結束（離開碼 0）。
2. 把開啟檔案數的軟上限提高到 10240。
3. 讀 `daemon-state.json`：`cleanShutdown` 為 `false`（或檔案讀不懂）表示上次異常結束，記錄下來，在 `system.status` 回報，並對第一位訂閱者送一次 `daemon_recovered` 通知；`cleanShutdown` 為 `true` 且 `stoppedForUpdate` 為 `true`，表示上一個 daemon 因為更新被替換時停掉了執行中的帳號，對第一位訂閱者送一次 `daemon_updated` 通知。接著寫入 `cleanShutdown: false`。
4. 讀 `run/pids/*.json`：只有 pid、啟動時間與執行檔都相符的程序才會先收到 SIGTERM，3 秒後仍在就 SIGKILL。
   - 每台 VM 的 `cm-vmhelper` 啟動後都記錄在這裡（daemon 依自己的子程序與 helper 的執行檔比對），停止後移除。helper 在 daemon 消失時本來就會立刻強制關機並結束，這只是第二道防線。
5. 清空 `run/`（保留鎖與建置名額）。
6. 開啟並遷移資料庫，把沒刪完的帳號放回 `instances/`（〈刪除帳號〉），再於背景清空 `trash/`；各位置的 `.trash/` 也在背景清，不等外接磁碟回應。讀取已安裝的元件，啟動各帳號的 actor（真正的 VM 會在這時各建立一個 `cm-instance` runtime，但不開機），把共用資料夾與對話共用交給它們，建立 socket。
   - 執行環境由 `CM_RUNTIME` 決定（安裝好的 App 忽略）：未設定或 `vm` 為真正的 VM；`none` 不執行帳號；`fake` 只在開發版且含模擬執行環境時有效。找不到 helper 或這台 Mac 不支援虛擬化時，退回 `none` 並記一則錯誤。

正常停止（SIGTERM、SIGINT 或 `system.shutdown`）：停止接受連線、發出 `daemon.stopping`、平行停止所有帳號（15 秒後強制；桌面版開著時多 10 秒，見 `docs/claude-desktop.md`〈帳號停止時〉）、關閉剩下的連線、寫回 WAL、移除 socket 與 pid 檔、寫入 `cleanShutdown: true`（停止時程式檔已被更新換掉、又有帳號在執行，另寫 `stoppedForUpdate: true`）、釋放鎖。停止期間再收到一次訊號，就立刻結束所有子程序並以離開碼 1 結束。SIGHUP 一律忽略。
