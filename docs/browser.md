# 帳號專屬瀏覽器

## 帳號 Linux 裡的 Google Chrome

在 macOS 與 Windows 上，每個帳號（新的與既有的）的瀏覽器都是帳號 Linux 裡的官方 Google Chrome，以自己的 App 出現在 Dock／工作列（`docs/claude-desktop.md`〈Google Chrome〉）。它是帳號唯一的瀏覽器；連線和 Linux 裡的其他程式一樣，只經帳號的網路出口（`docs/netstack.md`、`docs/proxies.md`）。

- **安裝**：首次佈建沒有 Chrome 的步驟：佈建完成（`done`）之後，Chrome 和之後的開機一樣在背景安裝，從 Google 的 apt 套件庫裝最新的 `google-chrome-stable`（金鑰只認指紋 `EB4C1BFD4F042F6DDDCCEC917721F63BD38B4796`）與字型、鑰匙圈等套件；Claude 工作階段不等它。失敗只記警告，下次開機或開啟 Chrome 時再試。安裝的檔案先寫成目標旁這次專用的暫存名稱再改名，Claude Desktop 與 Chrome 的安裝程式放同一個檔案（顯示程式、portal 設定）時不會拿走對方的。使用者自己寫的 apt 來源檔只註解掉其中的 Chrome 項目（原檔留成 `.save`）。安裝完成前就要開頁面時，開啟 Chrome 的流程先安裝（顯示進度）再顯示頁面。
- **更新**：開啟 Chrome 時從不找新版，也不等更新。每天最多一次，在背景下載並安裝；開機後看一次，Linux 開著的期間每小時問一次滿一天了沒有（`chrome::keep_updated`）。**Chrome 開著時也照裝**，和一般 Linux 電腦一樣：正在跑的繼續用它原來的檔案，分頁不受影響；新版裝好兩天後它自己在選單裡提示「重新啟動以更新」，四天後工具列上也有。按下去由 Chrome 自己重開成新版，視窗、分頁、捲到哪裡、填到一半的文字與登入都回來。我們從不關掉使用者正在用的 Chrome，也不另外提示。
  - 只有啟動的那一刻不能換檔案：啟動程式拿 `/var/lib/cm/browser/lock` 的共用鎖 60 秒，更新安裝時拿獨占鎖。正在啟動的讓更新最多等 90 秒；更新正在換檔案時開啟 Chrome 或登入，都等它裝完（畫面顯示正在安裝，通常不到一分鐘），不把 dpkg 停在半路：停在半路的 Chrome 打不開，還要連得上網路才補得好。
  - 0.1.67 以前的啟動程式把鎖拿到工作階段結束，隨它放進去的顯示程式也認不出檔案被換掉的 Chrome。這種工作階段還開著時照舊只下載、留在 apt 的快取，最後一個視窗關掉時立刻安裝。
  - 顯示程式認得換過檔案的 Chrome（`/proc/<pid>/exe` 後面多了「 (deleted)」，`app_spec.rs`），所以關掉視窗時照樣請它自己結束、等它把 Cookie 寫好。不認得的話，關窗前一刻的登入會不見。
  - apt 忙碌時排隊等它（和 Claude Desktop 的每日更新共用 `cm-instance` 的 `desktop/updates.rs`，輪流用 apt）；需要安裝東西的開啟會中止還在下載的更新。更新失敗（連不上、磁碟滿、套件不對）不動已經裝好的，一天內不重試（記在 daemon 的記憶體裡，重新啟動就忘），之後再試。裝到一半被打斷（例如 Linux 關機）時，下次開機或開啟 Chrome 會先補裝好。裝好後刪掉 apt 留下的安裝檔，不然每次更新都多佔約 140 MB。
- **關掉視窗**：關掉最後一個視窗，Chrome 就在帳號的 Linux 裡真的結束，不留在背景佔記憶體；Cookie 先寫好，下次打開還登入著。`chrome://restart` 與「重新啟動以更新」不受影響，視窗照樣回來。剛關掉又馬上打開，等它結束後自動重新打開，要開的網頁也在。做法與規則見 `docs/claude-desktop.md`〈關掉最後一個視窗〉。
- **3D 畫面（WebGL）**：帳號的 Linux 沒有顯示卡，Chrome 又從 139 版起不再自動改用處理器來畫，所以啟動參數帶 `--enable-unsafe-swiftshader`，由 Chrome 內附的 SwiftShader 用處理器畫。網站看得到是軟體畫的（名稱就是 SwiftShader），我們不改它；簡單的 3D 順暢，3D 地圖與遊戲會慢，先問「夠不夠快」的網站（`failIfMajorPerformanceCaveat`）照樣改走平面畫法。`--disable-gpu` 要留著：拿掉它一樣沒有 3D。代價是 Chrome 畫畫面的那個程序少一層保護，見 `docs/security.md`〈已接受的殘留風險〉。Google 說這個開關是暫時的，以後可能拿掉。WebGPU 仍然沒有。
- **滑鼠、螢幕、鍵盤與貼上**：網頁收到的是滑鼠真的經過的每一點（每秒最多約 125 個，和一般滑鼠一樣），按鍵的按下、放開與兩個鍵之間照真實的間隔，螢幕是這台電腦的整個螢幕，名稱只寫 `Display`；在 Chrome 裡複製、貼回 Chrome，粗體與連結都在；Mac 的 ⌥←／⌥→ 移一個詞。這些都是照實傳送，不是裝成別的電腦。做法見 `docs/claude-desktop.md`〈縮放倍率〉、〈Google Chrome〉與〈介面約定〉。
- **Cookie 與密碼**：Chrome 以 `--password-store=gnome-libsecret` 把加密金鑰放在帳號 Linux 的 GNOME 鑰匙圈，和 Claude Desktop 是同一個鑰匙圈；打開它的密碼只存在這台電腦的鑰匙圈，經啟動程式的 stdin 第一行交給 Linux，帳號副本也帶著（`docs/claude-desktop.md`〈介面約定〉）。以前用 `basic` 存的 Cookie 與密碼照樣讀得到，之後寫入的以鑰匙圈的金鑰加密。這台電腦弄丟密碼時鑰匙圈會被移到一旁，Chrome 加密存的 Cookie 與密碼也跟著讀不到，要重新登入。
- **Linux 的預設瀏覽器**：http、https 與 HTML 交給我們的 `open-url`（不是 `google-chrome.desktop`），標記是 `/etc/cm/browser`。終端機工作階段的連結走 OSC 7701；沒有終端機的由 `cm-mcp open-url` 經 hub 送給 daemon；`claude://` 連結先交給 daemon，送回執行中的 Claude Desktop。
- **主機端開網頁**：`browser.open`、登入連結、引擎授權、終端機與對話裡的連結都開在帳號的 Chrome。串流還沒開時網址先排隊（最多 8 個、約 5 分鐘），daemon 送 `desktop.wanted`（見 `docs/protocol.md`）；登入一結束，它還在排隊的那一頁就拿掉（`WaitingPage`），別的網頁照舊等著。App 裡使用者開的網頁先在這個 App 開 Chrome；Chrome 開在另一台電腦或另一個 App 時先問要不要搬過來（`docs/claude-desktop.md`〈開在別的 App 裡〉）。
- **共用資料夾裡的網頁檔**：在 Claude Desktop 裡打開的 `.html` 等網頁檔也開在帳號的 Chrome，不用這台電腦的瀏覽器。殼以 `browser.openFile` 把檔案在這台電腦上的路徑交給 daemon，`file://` 網址由 daemon 查過檔案後自己組，Linux 的顯示程式開之前再查一次；這個方法只給 App 自己用，不在插件 API 裡。`browser.open` 與 Linux 裡的程式照舊只能開 http、https。哪些檔案算網頁、打不開時怎麼辦，見 `docs/security.md`〈2026-11-25 桌面版〉。
- **登入**：Claude Code 的登入保留它自己的 `localhost` 回呼，在 Linux 裡的 Chrome 按同意後自己完成，通常不用貼驗證碼。登入頁只開在這個 Chrome，從不交給這台電腦的瀏覽器，也不給可以拷貝的連結。Linux 裡還沒有 Chrome 時，登入等它：daemon 自己開始安裝（和背景安裝、開啟 Chrome 是同一次，不必有 App 的視窗），App 說「正在準備」，裝好就在 Chrome 開那一次的登入頁；裝不起來就說原因，按［再試一次］重裝。等待期間不算登入連結的時效；裝好時先看 Claude Code 還在不在聽回呼的連接埠，那次登入已經結束的不開，請使用者重新登入。引擎授權由 App 自己開始，所以先裝好 Chrome 才啟動 `claude auth login`，連結一定是新的。Claude Code 自己要的若是顯示驗證碼的頁面（沒有 `localhost` 回呼），照樣開在 Chrome，代碼貼回 Claude Code（引擎授權的 `waiting` 以 `isAutomatic` 告訴介面要不要驗證碼欄）。登入頁還在等人打開 Chrome 時，問它的終端機關掉了，或引擎授權結束了（取消、沒成、登入好了都算），那一頁就不再開；在終端機裡按 Esc 取消沒有誰會通知，照舊等到約 5 分鐘。
- **焦點**：Linux 是不受信任的一方，不能把鍵盤拉進自己的視窗。只有使用者要求的開啟（帳號的瀏覽器按鈕、點的連結、App 自己發起的登入、Dock／工作列圖示、「開啟 Chrome」）會讓 Chrome 取得焦點。Linux 裡的程式要開的頁面、終端機裡的登入（任何程式都能送）與送給 Claude Desktop 的 `claude://`（`desktopOpenUri` 帶 `fromGuest`）只送進去並提示注意，不搶焦點、不叫出小程式。Chrome 沒開時，這類要求也不自己叫出 App 或 Chrome：`desktop.wanted` 帶 `fromGuest`，App 跳通知讓使用者按「開啟 Chrome」。唯一的例外是等 Chrome 安裝的登入：使用者要求登入前 10 秒內在那個終端機打過字，或按了［再試一次］，裝好後 Chrome 才自己開；否則照樣只跳通知。終端機的登入連結只認 `…/oauth/authorize`，每帳號 10 秒最多 5 個。
- **時區與語言**：用帳號自己的設定，預設跟著代理的出口，從不用這台電腦的（`docs/ux/screens.md`〈新增帳號〉）。Linux 換了時區，開著的 Chrome 與已經開著的網頁一秒內就跟著換；語言在 Chrome 啟動時才讀，要重新打開 Chrome 才會變，App 會說明。
- **帳號副本**：Chrome 的 profile（`~/.config/google-chrome`）在帳號的 Linux 磁碟裡，跟著副本走（`crates/cm-daemon/src/account_archive/README.md`）。
- **協定與插件 API**：`browser.*` 方法與事件已經公開，照舊保留（`api/baseline.json`）。`browser.open` 開在帳號的 Chrome；`browser.close`、`browser.status` 一律回 `stopped`；`browser.claudeExtension` 一律回 `isInstalled: false`；`browser.localServices.*` 回 `invalid_request`。快照的 `guestBrowser` 恆為 `true`、`browsers` 是空表，事件 `browser.status` 與 `browser.guest` 不再送出。

## 舊版的主機瀏覽器

到 v0.1.62 為止的版本另外內附一個自建的 Chromium，在這台電腦上當帳號瀏覽器，連同內建的 Chrome DevTools MCP、`host.cm.localhost` 等本機網站、每個帳號的瀏覽器指紋、記憶體上限與 Claude 擴充功能的偵測。這些都已刪除，原始碼與說明留在 `v0.1.62` tag。

- **舊資料**：帳號資料夾裡的 `browser/`、鑰匙圈（Windows 是認證管理員）裡它的加密金鑰與資料庫裡的 `browser_*` 表留在原處，不匯入 Chrome，也不刪除。兩邊的 Cookie、登入與歷史互不相通，第一次用 Chrome 時重新登入。
- **舊的帳號副本**：帶 `browser` 欄位與 `browser/` 條目的副本照樣匯入，這部分照樣核對雜湊，但略過、不寫到磁碟。匯出時照舊寫一份 `profile_present: false` 的 `browser` 欄位，舊版 App 讀 schema 3 以上的副本時要求有這一欄。
- **Windows 升級**：安裝程式的 `--prune-install` 清掉舊版安裝目錄裡的 `browser\` 與 `mcp\`（`docs/windows/BUILD.md`）。
