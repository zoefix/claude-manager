# 桌面版（Claude Desktop 在帳號的 Linux 裡）

帳號總覽的「桌面版」把 Anthropic 官方的 Linux 版 Claude Desktop（測試版，`claude-desktop` apt 套件）裝在帳號的 Linux 裡執行，每個 Linux 視窗都以這台電腦上的原生視窗顯示。可行性調查與使用者的決定見 side-session notes `claude-desktop-in-linux-feasibility.md`。

- 只用公開介面：官方套件庫、未修改的程式、使用者自己登入；啟動參數只用 Chromium／Electron 公開的開關。
- 連線照舊只經帳號的代理；Linux 仍不能主動連到這台電腦。

## 組成

```
App 主視窗 ── desktop_open ──▶ Tauri 殼 desktop/ ── desktop.open（cm.sock 串流）──▶ cm-daemon
                                  │  每個 Linux 視窗一個 Tauri 視窗（desktop.html）        │ SSH exec channel（stdin／stdout）
                                  │  畫面：Channel（ArrayBuffer）；輸入：desktop_input     ▼
                                  └──────────────────────────────────────────── cm-desktop-session ─ dbus-run-session
                                                                                  └ cm-desktop-display（Wayland 伺服器）
                                                                                       └ claude-desktop（Wayland 用戶端）
```

| 部分 | 位置 | 責任 |
|---|---|---|
| 傳輸格式 | `crates/cm-desktop-wire` | 兩端的訊息、長度與內容上限、LZ4 區塊 |
| Linux 端顯示程式 | `crates/cm-desktop-display` | 無螢幕的 Wayland 伺服器：每個 toplevel 是一個視窗；送畫面、收輸入；啟動並看管 Claude Desktop |
| 安裝與更新 | `crates/cm-instance/src/desktop` | 官方套件庫（驗 key 指紋）、apt 經帳號代理；放上顯示程式與啟動腳本；每天一次的更新在背景 |
| 串流 | `crates/cm-daemon/src/streams/desktop.rs` | `desktop.open`：開機、需要時安裝、開 exec channel、原樣轉送位元組、保持活動 |
| 視窗 | `apps/desktop/src-tauri/src/desktop` | 解析訊息、建立與關閉視窗、標題與大小、轉送輸入、剪貼簿、開連結 |
| 視窗頁面 | `apps/desktop/src/desktop-window` | 畫面（WebGL）、指標、鍵盤、輸入法、游標形狀；選資料夾時的選擇器（`picker/`）；播放聲音與靜音按鈕（`sound/`） |
| 入口 | `features/accounts` | 總覽每列的「桌面版」按鈕與選單項目；按啟動時的選擇（`startChoice`，見下方〈啟動時選擇與建議二選一〉） |
| Dock 與工作列 | `desktop/icon`、`desktop/icon_store.rs`、`desktop/helper`（macOS）、`desktop/native/taskbar.rs`（Windows） | 每個帳號自己的 Claude 圖示（見下方〈Dock 與工作列〉） |

## 傳輸

- 一條 exec channel 的 stdin／stdout，格式見 `cm-desktop-wire`：`[u32 標頭長度][u32 內容長度][JSON 標頭][內容]`。daemon 不解析，只轉送；殼與顯示程式各自以 `validate` 檢查對方送來的每則訊息，任何錯誤都結束工作階段。
- 畫面：每個視窗最多兩張畫面同時在路上（`MAX_FRAMES_IN_FLIGHT`）：這台電腦還在傳、解、畫上一張時，Linux 已經做好並送出下一張，一輪的時間從「各段相加」變成「最慢的一段」。更多的變動累積起來，等最舊的一張回了 `frame_done` 才送。每張畫面各回一次 `frame_done`，照送出的順序寫出與畫出。
  - 協商：殼在 `hello` 帶 `frames_in_flight: 2`；顯示程式取它與自己上限的較小值（0 當成 1；比上限大的也收，以後的殼可以提更多）。加入這個欄位之前的殼沒有它，顯示程式當成 1；以前的顯示程式不認得這個欄位、照舊一次一張，殼兩種都收。每次開桌面版前，daemon 都比對 Linux 裡顯示程式的 hash，不同就換成自己帶的那一支，所以顯示程式總是和 daemon 同一版；殼和 daemon 版本不同時（更新途中、舊的 daemon 還在跑）兩邊才會相遇，這時也照樣能用，`VERSION` 不變。
  - 節奏：Claude Desktop 的 wl_surface frame callback 照舊等到這個視窗有一張畫面回了 `frame_done`（騰出一個位子）才回；兩個位子讓它在一張還在路上時就能送出下一張 commit（調整大小時尤其多）。只有它是在等這台電腦時才「先畫」（一張送出、後面還有空位就回 callback）：連續 3 張都是它拿到 callback 後很快就畫好（不超過螢幕間隔的 5/4）、張與張之間卻比螢幕慢四分之一以上（60 Hz 時約 21 ms），而且量到的一來一回（送出到 `frame_done`）至少占一張的四分之一。這樣一來一回再長（Windows 量到 50–72 ms）都會啟動；Chromium 自己畫得慢、回應卻快時不會。啟動後，App 拿到 callback 卻超過 4 個螢幕間隔都沒畫（真的閒下來）、連續 8 個回應都快於螢幕間隔的四分之一、或先畫了 120 張，就停下來重新判斷。量測發現準時的 Chromium 早拿到 callback 反而等到它下一次 refresh 才畫，動畫捲動最多慢一成，所以只在它本來就趕不上時才提早。它最多比這台電腦畫到的多做一張。沒有畫面在路上時照舊交給閒置的節奏（約 16 ms）。
  - 殼：每個 surface 最多存兩張（頁面還沒載好時先存著，載好後依序送出），所有 surface 存著的合計上限是每個位子 256 MiB；頁面重新載入或視窗被放掉時，每張都回 `frame_done`。重新載入的頁面材質是空的，而 Linux 可能在收到殼的 configure 之前就用第二個位子送出只蓋一部分的畫面：這種畫面直接回 `frame_done`、不給頁面，直到第一張整張的畫面。頁面收到就解壓、上傳、回 `desktop_frame_done`，在下一個 animation frame 才畫，所以兩張接連到時只畫得到後一張的內容。
- 像素：BGRA、預乘 alpha；每個變動的矩形一個 LZ4 區塊。

### 縮放倍率（2026-12-08）

- `hello` 與 `output` 帶整數的 `scale`；Windows 的殼另帶 `scale_120`，即螢幕的精確倍率，以 1/120 計（與 `wp_fractional_scale_v1` 相同，125% 是 150），這時 `scale` 是它向上取整的整數（125% 為 2）。Mac 只顯示整數倍率，不帶 `scale_120`（`native.rs` 的測試逐字核對 Mac 送的 `hello`）。殼跟著視窗所在的螢幕：視窗移到另一個螢幕、遠端桌面重新連線後倍率不同、系統縮放改了，殼都送新的 `output`，不必重開視窗。
- 螢幕大小：`hello` 的 `output_width`／`output_height` 與 `output` 的 `width`／`height` 是整個螢幕（邏輯像素），`wl_output` 與 `zxdg_output_v1` 告訴 App 的也是它，所以全螢幕的視窗不會比螢幕大。扣掉選單列、Dock 或工作列的可用區域另外放在 `work_area`（不大於螢幕），顯示程式只拿它限制新的視窗與選單：第一次 configure 的 `configure_bounds`、主視窗記住的大小，以及視窗還沒有大小時 popup 能放的範圍（`screen.rs`）。Chrome 不理會 `configure_bounds`（159 實測）：新帳號的第一個視窗沒有記住的大小，會先照螢幕高度減 20 點畫，這台電腦開視窗時再收進可用區域（`native/geometry.rs` 的 `fit`），所以不會蓋到 Dock 或工作列。只有可用區域變了（例如 Dock 隱藏）也送新的 `output`，但要等到視窗移動、取得焦點或開新視窗時才會發現。
- 螢幕名稱：名稱是 `Display-1`、描述是 `Display`，廠商與型號是其他 Wayland 伺服器在不知道時填的 `Unknown`。網頁拿到多螢幕的權限後讀得到名稱，所以都不帶產品名（`screen.rs` 的測試鎖住）。
- 顯示程式只在 `hello` 帶了 `scale_120` 時才提供 `wp_fractional_scale_manager_v1` 與 `wp_viewporter`，之後的 `output` 也才採用 `scale_120`；不帶時只有整數倍率，和以前相同。`wl_output.scale` 與 `preferred_buffer_scale` 一律是整數（向上取整），給只懂整數倍率的程式；`wl_output` 的 mode 是整個螢幕的邏輯大小乘精確倍率、四捨五入。App 要了 `wp_fractional_scale_v1` 就立刻收到 `preferred_scale`（第一次 configure 之前）；倍率改變時，每個要過的 surface 都收到新的。
- Chromium 在精確倍率下畫 `ceil(邏輯 × 倍率)` 像素的 buffer，以 `wp_viewport` 的 `set_source` 裁成 `邏輯 × 倍率`、`set_destination` 設成邏輯大小（`viewport.rs`）。顯示程式照 viewport 換算：surface 的大小是 destination；buffer 的倍率由裁切與 destination 推出，兩邊都在最近告知的某個倍率一個像素以內就算那個倍率（`scale.rs` 的 `Told`，App 跟上新倍率之前的舊倍率也算；只有幾個邏輯像素大的 surface 可能同時在兩個倍率一個像素以內，這時取差得最少的，一樣少取最新的）；畫面大小是 `ceil(geometry × 倍率)`，subsurface 的位置向下取整、大小向上取整，damage 換成它碰到的 buffer 像素。倍率與 toplevel 不同的 subsurface 不畫進這張畫面。超過告知過最高倍率的畫面不送：殼收到這樣的畫面算違規、結束整個工作階段（Mac 也是，以前的版本就如此），所以 App 自己把 buffer scale 設得比告知過的都高時，只有那個視窗空著；螢幕倍率降了、App 仍照之前告知過的較高倍率畫，照樣送（`frame.rs` 的 `frame_size`）。輸入座標本來就是邏輯像素，不用換算。
- 畫面只在 `hello` 帶了 `scale_120` 時才帶 `scale_120`；殼核對畫面不大於 `ceil((surface + 1) × 倍率)`，從沒告知 `scale_120` 卻收到帶它的畫面算違規。給頁面的畫面標頭 `scale`：整數倍率照舊寫成整數，其他寫成小數（1.25）。頁面在 buffer 的倍率與 canvas 的倍率相差不到一個裝置像素時逐像素畫上，所以 125% 不再把 2× 的 4096 寬縮成 2560。這時 surface 的四邊各落在最近的裝置像素（寬是 `round((x + 寬) × 倍率) − round(x × 倍率)`，高同理），並排或上下相鄰的 surface 不重疊也沒有縫，buffer 向上取整多出、不到一個像素的那一列不畫（`renderer.ts`）。倍率改變時 canvas 的裝置像素大小以 `ResizeObserver` 量到的 `devicePixelContentBoxSize` 為準：解析度查詢先報到時先以 CSS 大小乘倍率估算，量到後換成量到的；量到的先報到時，查詢不再用估算蓋掉它（`painter.ts`）。自訂縮放不是 5% 的倍數時（例如 109%），`scale_120` 取最近的 1/120，與系統倍率最多差約 0.4%；殼與頁面的邏輯像素照系統倍率算，大視窗的畫面因此與 canvas 差超過一個裝置像素，改成平滑縮放（文字略軟）。標準的 125%／150%／175% 與所有 5% 的倍數都剛好是 1/120 的整數倍，不受影響。
- Chromium 160 以前的軟體繪圖（crbug 589797299）：倍率改了而視窗的像素大小沒變時（最大化的視窗換倍率就是這樣），它沿用舊的倍率，把新的邏輯大小照舊倍率畫，直到像素大小再變。Claude Desktop 的 Electron（Chromium 156）實測如此：2000×1250 像素的螢幕從 1.25 改成 2，頁面的 `devicePixelRatio` 已是 2，buffer 卻一直是 1250×782（1000×625 乘 1.25）。所以倍率改了 1 秒後，要了 `wp_fractional_scale_v1` 卻仍照別的倍率畫的 toplevel，顯示程式替它做一次與深淺色切換相同的隱藏 resize（見〈視窗〉的「圓角外的舊顏色」），它就照新倍率重畫；這 1 秒內的畫面照它畫的倍率送，殼照樣按邏輯大小顯示（放大，較糊）。`DESKTOP_DISPLAY_RESCALE_RESIZE=0` 關掉這一步，只給量測用。開著 popup 時這一步等它關掉，不限時間（深淺色切換的那一步最多等 30 秒）；倍率改變時若深淺色切換的那一步正在等，就由它一併帶上新倍率，它若因 popup 開太久而放棄，倍率的這一步接著等，不會丟。`e2e desktop-scale` 比較有、無這一步的畫面（結果見〈效能量測〉）。
- 新舊版本相遇：新的殼配舊的顯示程式，顯示程式不認得 `scale_120`，照整數倍率畫，畫面不帶 `scale_120`，殼照整數倍率處理（和以前一樣畫大再縮小）；舊的殼配新的顯示程式，`hello` 沒有 `scale_120`，兩個協定都不提供，與以前相同。`work_area` 也是：舊的顯示程式不認得它，照整個螢幕開視窗，這台電腦仍把視窗收進可用區域；舊的殼不送它，送的螢幕大小本來就是可用區域，新的顯示程式把它當成整個螢幕，與以前相同。`VERSION` 不變。

### 顯示程式怎麼做一張畫面

- commit 時只把變動的區域從 App 的 buffer 複製到這個 surface 自己的像素（`canvas.rs`），buffer 立刻還給 App。這一步不分執行緒：試過 6 MiB 以上分 4 段複製，2× 捲動每張只快約 0.2 ms（0.6 → 0.4），顯示程式每張卻多用 0.3–0.8 ms CPU，在 Linux 裡和 Claude 搶 vCPU。
- 送畫面時（`pack/`）：視窗只有一層、矩形又是 canvas 的整列時，直接從 canvas 壓縮，不另外合成；Claude 的視窗 buffer 四周多了陰影（2× 時 2440×1640 裡的 2400×1600），矩形只占列的一段，就逐列複製到暫存再壓縮；有 subsurface 疊著時才合成，最底一層蓋滿矩形時不先清空。結果與逐層合成逐位元相同（`canvas::tests` 以原本的合成方式比對）。
- 壓縮在寫出的執行緒上做（`linux/frame_out.rs`），主執行緒（Wayland 與輸入）不等：它只把這張畫面的矩形和各層像素的共用參照（`canvas::Shared`）排進寫出的佇列，寫出的執行緒照順序壓縮、寫出，所以畫面仍在它之前送出的訊息之後。各層像素在壓縮期間是共用的；同一個 surface 這時又 commit，就先複製一份再改（copy-on-write），這張畫面照舊是排進佇列時的內容。App 等 frame callback 才畫下一張，實際上很少碰到。壓縮完先放掉共用參照才寫出。
- 1 MiB 以上的畫面切成整列的橫條，由寫出的執行緒和最多 3 個常駐的幫手執行緒（`pack/pool.rs`，合計不超過 Linux 的 vCPU 數，最多 4）一起壓縮，每個執行緒約四條、每條至少 128 KiB。幫手平常停在 condvar 上，不會每張畫面開關執行緒；喚醒它們（vCPU 閒著時要 IPI）在 Mac 上最後一個約晚 0.1 ms，Windows（WHPX）未量測，`late_start_us`／`busy_max_us`／`pack_us` 留著就是為了量它。小畫面（打字、游標、串流回覆的幾行）只在寫出的執行緒上一次壓完。只有 1 個 vCPU 時一律不分條，也不在主執行緒上壓。同一個矩形的各條再接回一個 LZ4 區塊（`lz4_join.rs`）：每條的最後一個 sequence 只有 literals，與下一條第一個 sequence 的 literals 併成一個 token，各條的 match 都不會往前跨出自己那條。所以線路格式、殼、頁面與 e2e 工具都不用改；頁面的解碼器另有一個接起來的區塊當測試資料（`lz4Fixtures.ts` 的 `joined96x48`）。分條讓壓縮後大約多 1%。
- 暫存、壓縮輸出、LZ4 雜湊表與 payload 都留給下一張畫面。一個緩衝占用的空間（capacity，不是目前的長度）超過 16 MiB，而最近 120 張畫面（約 2 秒）需要的都不到它的一半，才縮到那些畫面需要的大小；所以 1 vCPU 的帳號每張送整個 2× 視窗（輸出要 16.9 MB）也不會每張重新配置，一張很大的畫面之後空間也會還回去。
- 畫面編不成訊息時（壓縮後超過 `MAX_PAYLOAD_LEN`），寫出的執行緒把矩形交回主執行緒（只記一行到 stderr，payload 的空間放掉），放回這個視窗待送的變動，之後這個視窗每張畫面最多帶失敗那張一半的像素，矩形在列之間切開，剩下的下一張再送，還太大就再減半；視窗大小改變時取消這個上限，失敗回報到達時視窗已經是別的大小就不設上限（新大小的畫面本來就整張送）。frame callback 照閒置的節奏回。
- 寫出或讀入的執行緒 panic 時送 `Broken` 結束工作階段（和收到壞訊息相同，結束碼 1，這台電腦看到串流結束），不會留下等不到 `frame_done` 的視窗；幫手執行緒結束時把自己標成不能用，之後的畫面不再等它，stderr 壞掉也不會讓它結束。

## 聲音

帳號的 Google Chrome 與 Claude Desktop 在這台電腦上放得出聲音。顯示程式自己就是它們的聲音服務，Linux 裡不多裝套件；已經建好的帳號也不必下載任何東西，下次開啟時顯示程式照例換成新的一支就有（見〈傳輸〉的協商）。沒有麥克風與攝影機。

為什麼不裝現成的服務（2026-12-23 在 Debian 13 量的）：

| 做法 | 要多裝 | 多用 | 還要自己寫 |
|---|---|---|---|
| 顯示程式自己當服務（採用） | 沒有 | 沒有新的程序，只多一個平常睡著的執行緒 | 協定的服務端、混音、時鐘 |
| PipeWire 1.4.2＋虛擬喇叭 | 15 個套件，下載約 3.7 MB | 3 個程序，約 14 MB 記憶體 | 把聲音從虛擬喇叭取出來的程式 |
| PulseAudio＋虛擬喇叭 | 36 個套件，下載約 28 MB | 1 個程序 | 同上 |

帳號 Linux 的核心沒有聲音驅動，所以裝了現成的服務也只有虛擬喇叭。

### Linux 端：聲音服務

`cm-desktop-display` 的 `src/sound/`（純邏輯，Mac 上也跑它的測試）與 `src/linux/sound.rs`。

- 說 PulseAudio 的原生協定，編解碼用 `pulseaudio` 套件（MIT）。socket 是工作階段私有資料夾（0700）裡的 `pulse.sock`（0600，再核對對方是同一個使用者），只以環境變數 `PULSE_SERVER` 告訴這個工作階段開的 App，不給 D-Bus 啟動的輔助程式。
- Chrome 與 Electron 執行時自己載入 `libpulse.so.0`。它隨本來就裝的 `xdg-desktop-portal-gtk` 進來（`xdg-desktop-portal` → `gstreamer1.0-plugins-good` → `libpulse0`），所以裝了其中一個 App 的帳號都有。
- 自己一個執行緒。它出錯或 panic 只是沒有聲音：Chrome 當成聲音裝置不見了，畫面、輸入與工作階段照常。
- 只有一個喇叭，名稱和一般 Linux 電腦內建的一樣（`Built-in Audio Analog Stereo`），不提 Claude Manager，也不冒充哪一家的硬體。網頁沒有麥克風權限時本來就看不到裝置名稱，只看到一個輸出裝置。
- 收 48 kHz 的 32 位元浮點與 16 位元整數、任何聲道配置（Chromium 先把網頁的聲音換成 48 kHz 才送來）；其他格式回「不支援」。所有程式與網頁的聲音混成一路雙聲道，環繞聲照各聲道的位置分到左右。
- 照單調時鐘、每 20 ms 一次、以真實的速度取用排著的聲音。沒有人聽、靜音、視窗都關掉時也一樣，所以網頁裡的影片照常往前走。沒有東西在放時執行緒睡著，不會定時醒來。
- App 供不上而斷掉一次（電腦很忙時），那一路之後就能多排 40 ms，最多排到 300 ms；多出來的延遲 Chrome 一樣會讓影像等。自己暫停、清空或說放完了的不算。
- 告訴 App 的延遲 ＝ 還排著的聲音 ＋ 這台電腦說的延遲（`ToGuest::Sound` 的 `delay_ms`，沒說以前當 60 ms）− 畫面自己約需的 50 ms；Chrome 照它讓影像等聲音，嘴形才對得上。
- 上限：同時 64 個連線、64 路聲音；一則命令 64 KiB、一塊聲音 256 KiB；每一路最多排 1 MiB；一個連線最多欠 256 KiB 沒讀的回覆。命令裡每個值自稱的長度先核對過，才交給套件解析（套件會先照那個長度配置記憶體）。不接受共用記憶體。超過上限或看不懂時只斷那一個連線。

### 傳輸

- 協商：兩邊的 `hello` 各有 `sound`，沒有這個欄位的（舊的殼、舊的顯示程式）當成 false，`VERSION` 不變。顯示程式的 `hello` 有 `sound`，殼才會送 `ToGuest::Sound { wanted, delay_ms }`；顯示程式收到 `wanted: true` 以前不送聲音。所以新舊混用時只是沒有聲音。
- `ToHost::Sound { position }` 帶 48 kHz、雙聲道、16 位元（小端序、左右交錯）的 PCM，一則 20 ms（3840 位元組，每秒約 192 KB），不壓縮。`position` 是第一個取樣在 Linux 聲音時鐘上的編號；時鐘在安靜時照走，安靜不送，收的一方由編號就知道中間隔了多久。
- 聲音不排在畫面後面：寫出的執行緒在寫每一則訊息之前先寫等著的聲音；一時寫不出去，只留最新的 200 ms，舊的丟掉（`latest.rs`），不會越積越慢。

### 殼與頁面

- 殼（`desktop/sound/`、`desktop/session/sound.rs`）：聲音走頁面自己的一條 Channel，不和畫面同一條。一個工作階段的聲音只交給一個視窗的頁面放（Chrome 所有視窗、分頁的聲音已經混成一路，兩個視窗都放會有回音）；正在出聲時不換視窗，免得斷掉；安靜之後的下一段聲音交給最近在前景的視窗，放的那個視窗關掉或重新載入時也立刻換過去。超出頁面上次回報 0.5 秒的聲音直接丟掉，不排隊。沒有頁面能放或被靜音時告訴 Linux 不必送。
- 頁面（`desktop-window/sound/`）：主執行緒只把收到的聲音轉給 AudioWorklet，解碼畫面與播放互不等待。播放端先留約 100 ms 的餘裕（電腦很忙時送來的間隔常差到幾十毫秒；還不夠就自動加，最多 200 ms，穩定後再縮回去），影片會照著等（見上面的延遲）；晚到的一段只晚一次，太晚的丟掉；兩邊時鐘的快慢差以最多 0.5% 的速度差補回來，沒有差時每個取樣原樣放出；開頭、結尾與中斷處有 3 ms 的淡入淡出，不會有爆音。安靜 3 秒就放開這台電腦的喇叭，1 分鐘後全部收掉。
- 視窗被別的視窗蓋住或縮到最小時，正在放的聲音照常放，也能開始放新的。WebKit 會讓看不見又安靜很久的網頁睡著，所以殼對這些視窗關掉這一項（`native.rs` 的 `background_throttling`）。
- 靜音：頁面上的按鈕（`soundButton.ts`）對這個帳號的這個 App 的所有視窗有效，並且記住（`<資料夾>/desktop-muted/` 裡每個被靜音的 App 一個空檔案，檔名只有帳號的 id；帳號刪除時一起刪掉）。沒聲音時是淡淡的輪廓，正在出聲時聲波會動，靜音時畫一條斜線；按下立即生效，不等殼回答，殼拒絕時才改回來。
  - macOS：在 Linux 視窗上方那一條的右端。Chrome 的視窗一直有；Claude Desktop 的視窗要這次出過聲音或被靜音才出現。全螢幕沒有那一條，也就沒有按鈕。
  - Windows：視窗上方沒有自己的一條，所以只在出聲時（停下後再留 2.5 秒）與靜音時，畫在 Linux 那三個視窗按鈕的左邊；全螢幕時不畫，不蓋住影片。顏色照底下那幾個像素的深淺選深色或淺色。
- 外接視窗（別人電腦上的帳號）沒有聲音：`hello` 說 `sound: false`，頁面也沒有按鈕。
- 聲音只在記憶體裡經過，不存檔、不錄音，日誌裡也沒有它的內容。

## Linux 端

- 套件：`claude-desktop`、`libglib2.0-bin`（滿足它的 trash 相依而不拉進 KDE）、`gnome-keyring`、`dbus-user-session`、`xdg-desktop-portal-gtk`、`fonts-noto-cjk`，全部 `--no-install-recommends`（不裝 Cowork 用的 QEMU）。
- 啟動參數：`--ozone-platform=wayland --enable-wayland-ime --wayland-text-input-version=3 --disable-gpu --password-store=gnome-libsecret`。
- 鑰匙圈：每個帳號一組隨機密碼，存在這台電腦的鑰匙圈；開啟時由 stdin 的第一行交給 `gnome-keyring-daemon --unlock`，不經 argv 或環境變數。
- 帳號副本（擁有者 2026-11-26 決定）：鑰匙圈檔案本來就在 Linux 磁碟裡跟著副本走，但打不開它的密碼只在來源電腦；所以匯出時密碼一起放進以使用者密碼加密的副本（帳號紀錄裡的 `desktopKeyring`），匯入時存進新電腦的鑰匙圈、放在新帳號 id 底下，桌面版在另一台電腦開起來仍是登入的。不論登入的是誰都帶（公司席位的限制只看終端機的登入，見 `docs/monitoring.md`〈帳號副本〉）。0.1.45 以前的副本、或匯入到不認得這個欄位的 App，桌面版照舊要求重新登入（顯示程式把打不開的鑰匙圈移到一旁）。格式、匯入日誌與復原見 `crates/cm-daemon/src/account_archive/README.md`〈Claude Desktop sign-in〉。
- 開連結：工作階段的 `xdg-open`／`BROWSER` 交給顯示程式的 socket，再以 `open_url` 送回這台電腦，由帳號瀏覽器開啟。帳號瀏覽器是同一個 Linux 裡的 Google Chrome（見下方〈Google Chrome〉）。
- 安裝與更新（`desktop/flight.rs`、`desktop/updates.rs`）：
  - 開啟時：Claude Desktop 已裝好、我們的檔案（顯示程式、啟動腳本、portal 檔）也是目前這一版時立刻開，不檢查更新。沒裝，或我們的檔案不是這一版，才照舊安裝或放上檔案並顯示進度（`DesktopInstallProgress`），因為少了它們開不起來。同一個帳號同一時間只跑一次，後來的開啟等它並看到同一份進度。
  - 每天一次的更新只在背景跑：每次開機後（Linux 已設定好），或第一次設定完成後，`checked=` 戳記超過一天（`/var/lib/cm/desktop/state`）而且套件都在時才做；另外，這個帳號最後一個桌面版工作階段結束時（關掉視窗、工作階段結束）也會再看一次。腳本一律先下載（`apt-get --download-only`，桌面版開著也下載），再試著拿 `/var/lib/cm/desktop/lock` 的獨占鎖：拿得到而且沒有 `claude-desktop` 行程在跑，才安裝並寫戳記（保留戳記裡我們檔案的 hash）；否則印出 `cm-desktop-pending`、不寫戳記，下載好的留在 apt 的快取，等最後一個工作階段結束時再跑一次（直接從快取安裝；那時又有人開了就再等下一次）。下載途中工作階段剛好結束時，同一次更新會馬上再跑一次。`cm-desktop-session` 在整個工作階段拿著這把鎖的共用鎖，更新正在安裝時最多等 120 秒才開。所以帳號是因為開桌面版而啟動、視窗一直開著的使用者，也會在關掉視窗時拿到更新。daemon 的記錄分得出「看過並安裝了（有新版的話）」與「開著，下載好了、關掉後安裝」。
  - 更新失敗（下載停滯、逾時、apt 錯誤）只試一次，記在 daemon 的記憶體裡，一天內開機、開啟或關掉視窗都不再試，也不寫戳記；因為桌面版開著而留到之後安裝不算失敗，Linux 中途停止也不算。
  - 和 Google Chrome 的背景更新共用同一套（`docs/browser.md`〈更新〉）；只有一點不同：Chrome 開著時也照裝，Claude Desktop 只下載、關掉後才裝（開著時換掉檔案只對 Chrome 實測過）。兩者輪流用 apt（`apt_turn`），一次一個，後到的排隊等（第一次設定也要先完成）；同一個 App 的更新已經在跑或在排隊時不再開第二個。需要安裝東西的開啟會中止背景更新、不等它：放上自己 App 的檔案時中止這個 App 的更新（兩者共用 scope），需要 apt 時中止所有背景更新；開啟進行中不會開始新的更新，被中止的不算失敗，下次開機再試。兩個 App 放共用檔案（顯示程式、portal 檔）時都用目標旁 `mktemp` 取的暫存名，不會互相搶。
  - 0.1.56 以前：開啟時會先同步跑當天的更新（最長 30 分鐘，下載低於 32 KiB/s 三分鐘就算停滯），失敗不寫戳記，所以網路慢的帳號每次開啟都卡幾分鐘再失敗。
- 安裝與更新的重試（`desktop/install.rs`、`desktop/scope.rs`）：每次嘗試以 root 在 systemd 的 transient scope `cm-desktop-apt.scope` 裡執行（`systemd-run --scope`；沒有 systemd 時照舊直接執行）。下載停滯或逾時而結束一次嘗試時，結束 SSH 工作階段只殺得到 `sudo`（它無法轉送 SIGKILL），腳本與 apt 會被 PID 1 收養、繼續下載並握著 dpkg 的鎖；所以每次嘗試之前與被結束之後，都以另一個 root 指令 `systemctl kill --signal=KILL` 整個 scope（連 apt 另開 session 的 dpkg 也在裡面），等它消失、systemd 也放掉這個 unit 名稱（合計最多 30 秒；還在就把這次算成可重試，不啟動新的）。
- 等 dpkg 的鎖（`packages/scripts.rs` 的 `settle`，Debian 套件步驟共用）：等 apt-daily 之後，再等 `/var/lib/dpkg/lock-frontend` 與 `lock` 被放開（`fcntl` 鎖，以 Python 的 `lockf` 試，最多 600 秒），才執行 `dpkg --configure -a`；等不到，或 `dpkg --configure -a` 失敗時鎖正被別人握著，以 124 結束。桌面版把 124 當成可重試（在 preparing 階段也是），Debian 套件步驟照舊當成失敗。

## 視窗

- Mac：隱藏標題列；Linux 視窗上方留一條 28 點高的條（標準標題列的高度），紅綠燈由 macOS 照預設位置放在條裡，條可拖動、按兩下縮放；Linux 版自己的視窗按鈕以 GTK 的 decoration layout 藏起來。
- Windows：無邊框，用 Linux 版自己畫的按鈕。
- 深淺色（擁有者 2026-11-26 決定）：Linux 裡的 Claude 跟著這台電腦的深淺色（Mac 的外觀、Windows 的「預設應用程式模式」）。Mac 深色模式替每個視窗畫一圈近黑的外框，淺色的 Claude 看起來就多了一圈黑邊。`hello` 帶 `dark`，顯示程式在開 App 之前把 GSettings 的 `org.gnome.desktop.interface color-scheme` 設成 `prefer-dark` 或 `default`，xdg-desktop-portal-gtk 再以設定入口的 `org.freedesktop.appearance color-scheme` 交給 Claude Desktop；這台電腦切換時，每個視窗都回報一次，殼只送一則 `appearance`，顯示程式改同一個設定。`e2e desktop-appearance` 在真的 Linux 裡驗證開啟時與執行中的切換。
  - 圓角外的舊顏色（`repaint.rs`）：執行中切換後，Chromium 重畫了整個視窗，只有 Claude 上方圓角外那幾個像素還是舊的顏色；Mac 的上方條重複第一列，就成了左右兩條長條。只有改變大小才會全部重畫（同樣大小的 `configure` 不會）。所以每次切換後、等 Claude 重畫過（第一個超過四分之一視窗的變動後 1 秒；沒看到就 8 秒後），顯示程式把每個 toplevel 設成矮 1 點、畫好後再設回原來的大小（已在最小高度時改成高 1 點；開著 popup 時等它關掉，最多 30 秒）。只動高度：窄 1 點可能跨過頁面的寬度斷點而改了版面。這段期間（約 0.1 秒）不送 `window`、也不送畫面，這台電腦照舊顯示上一張；回到原大小的第一張畫面是完整的。期間這台電腦送來的 `configure` 照常生效、取代設回原大小那一步；Claude 太慢時 1 秒後照樣設回、再 2 秒後不再隱藏。連續切換只算最後一次。`e2e desktop-appearance` 也檢查第一列兩端跟著換色、這台電腦沒看到別的大小或那個大小的畫面，以及隱藏期間這台電腦改大小的情形。
- ⌘ 對應 Ctrl；⌘W 關視窗、⌘M 縮到 Dock 由這台電腦處理。
- 貼上：最新的一份是在同一個 Linux 裡複製的，就貼它本來的樣子（粗體、連結都在），這台電腦的剪貼簿不讀也不送；之後這台電腦又複製了別的，才在按下貼上時讀它並送進 Linux。⇧⌘V／Ctrl+Shift+V 只貼文字。Linux 複製的文字沿用「從 Linux 拷貝」的開關與 10 秒內操作過的規則。

## Dock 與工作列（擁有者 2026-11-25 決定）

每個帳號的桌面版在 Dock／工作列是一個獨立的 App：圖示是 Claude Desktop 自己的，右下角加上帳號徽章（和 App 裡的帳號頭像相同：帳號的照片，或帳號顏色上的第一個字；太小的尺寸只有顏色）。

- **隱藏頭像**（擁有者 2026-11-30）：設定 › 外觀的開關（偏好 `desktopIconAvatar`，預設開啟）。關閉時所有帳號的圖示都只有 Claude Desktop 自己的；開著的桌面版立刻換圖示，Mac 為下次開啟留著的 Dock 圖示同時刪掉，免得先閃一下舊的。視窗標題與工作列名稱照樣帶帳號名稱。
- **單一帳號隱藏頭像**：帳號設定 › 通用的「隱藏頭像標識」（偏好 `desktopIconAvatarHidden`，帳號 id 的集合，預設空）讓這個帳號的 Claude Desktop 與 Chrome 圖示只剩 App 自己的；上面的總開關開著、帳號又不在集合裡才顯示徽章，總開關關著時這個開關停用。只重畫改變的帳號，並刪掉它們留著的 Dock 圖示。
- **圖示的來源**：Linux 裡已安裝套件的圖示（6.28899.6 是 `/usr/share/icons/hicolor/256x256/apps/claude-desktop.png`，`.desktop` 為 `com.anthropic.Claude.desktop`、`Icon=claude-desktop`）。顯示程式在 `hello` 之後送一次 `ToHost::AppIcon`（PNG，最多 1 MiB），找 hicolor 512／256／192／128／64，再找 `pixmaps`。我們的安裝檔不帶這個圖示。
- **殼的處理**：每個工作階段只收第一個；以 `image` 的上限解碼（只收 PNG、邊長 16–1024、接近正方形），通過才存到快取 `desktop-icons/<帳號>.png`，下次開啟先用它。還沒收過時用這裡畫的替代圖示（圓角方塊加視窗圖形，不仿 Claude 的標誌）。帳號的名稱、顏色、照片向 daemon 問（`instance.get`、`instance.avatar`），帳號改名、換色、換照片（`instance.changed`）或 daemon 重新連上時重畫。
- **Mac：每個帳號一個「Claude」小程式**。Claude Manager.app 的 `Contents/Helpers/Claude.app`（`scripts/macos/desktop-helper.sh` 在 `tauri build` 之後放進去：主程式的副本、識別碼 `dev.zoe.claude-manager.desktop`、名稱 Claude、`LSUIElement`；`sign-app.sh` 先簽它再簽 App；`release.sh` 核對它的簽章與版本）。
  - 同一個程式以 `--desktop-host <帳號 id> --language <語言>` 啟動、而且是從這個 bundle 啟動時才當小程式（`desktop::helper::start`）；不帶帳號開啟（例如被留在 Dock）時改開 Claude Manager 後結束。
  - Claude Manager 直接執行 bundle 裡的程式（自己的行程群組、不繼承檔案描述子、不搶前景；不經 Launch Services，它會把開發版的連結解開而失去 bundle）。Claude Manager 仍是它的負責程序，所以 macOS 不會為它讀共用資料夾（包括外接磁碟上的）另外詢問權限；Dock 名稱與圖示照樣取自程式所在的 bundle。小程式自己連 daemon（`ClientKind::Cli`、不啟動也不取代 daemon）、開那個帳號的 `desktop.open`，用和 Windows 相同的工作階段程式管理視窗。先以背景程式啟動，設好 Dock 圖示（快取的，再換成新畫的）才變成一般 App，所以 Dock 不會先閃一個別的圖示。
  - 小程式註冊桌面視窗頁面能呼叫的全部指令（`capabilities/desktop.json`，包括選資料夾），並載入系統資料夾對話框；選資料夾的頁面用啟動時的 `--language`。`commands::tests` 核對它的 `generate_handler!` 與權限檔一致：漏了的指令只在 Mac 失敗。
  - 選單列：「Claude」（隱藏、隱藏其他、顯示全部、結束 Claude）與「視窗」（列出它的視窗）。Dock 選單由 macOS 列出它的視窗；結束（⌘Q、Dock 的結束）就是結束那個帳號的桌面版，關掉最後一個視窗也是（見下方〈關掉最後一個視窗〉）。點 Dock 圖示把視窗帶到前面；沒有視窗時請 Linux 顯示主視窗，正在結束的就等它結束後重新打開。
  - 和 Claude Manager 之間：小程式在 `run/desktop-<帳號 id 前 8 個十六進位字元>.sock`（0600，另持 `run/desktop-<帳號 id>.lock` 保證一個帳號一個）提供一行一則的 JSON（每行最多 64 KiB）：小程式送 `hello`（帳號 id）、`status`（`DesktopStatus`，連上時先送最新的）、`activate`；Claude Manager 送 `open`、`close`（結束這個帳號的桌面版，和在它的視窗按 ⌘Q 相同；小程式在自己的工作階段上照做，最後的狀態送出後結束，Claude Manager 等到小程式離開才回答 `desktop_close`；只有離開前送過結束或失敗的狀態才算關好，舊版小程式把看不懂的 `close` 當成錯誤而斷線時回錯誤（`disconnected`，`reason` 為 `desktop_helper_left`）。小程式的工作階段還沒開就收到 `close` 時，那個工作階段不再打開，小程式送出結束狀態後離開；重複的 `close` 併成一次）。兩邊都只接受同一位使用者的連線，對方是誰以 socket 為準（`peer_cred`），帳號以 `hello` 核對。
  - 狀態：Claude Manager 把小程式的 `status` 照樣以 `desktop-status` 給主視窗，`desktop_statuses` 也包含它們；socket 斷了而最後不是 `failed` 就算 `closed`。Claude Manager 啟動時找 `run/` 裡已在執行的小程式並連上。
  - 前景（macOS 14 的協作式啟用）：再按「桌面版」時 Claude Manager 先以 `activateFromApplication` 讓小程式成為前景 App，再送 `open`。第一個視窗或允許取得焦點的視窗出現時，若使用者正在 Claude Manager（它是前景 App），小程式送 `activate` 請它讓出前景；否則自己請求（macOS 可能不給，視窗就只排到前面）。
  - 生命週期：工作階段結束（使用者結束或關掉最後一個視窗、Claude Desktop 結束、帳號或 daemon 停止、出錯）小程式就結束；最後的狀態先交給 Claude Manager（沒有人連著時最多等 5 秒），離開前又被打開就不離開。Claude Manager 要打開一個工作階段已經結束的小程式時，等它離開再開新的。Claude Manager 結束（讓帳號繼續執行）時小程式照常執行；選擇停止所有帳號時隨 daemon 停止而結束。
  - 開發：`just desktop-helper-dev` 在 debug 程式旁建 `desktop-helper.noindex/Claude.app`，裡面的程式是連到 debug 程式的連結：核心記錄的程式路徑在 bundle 外，所以小程式沿用 Claude Manager 傳下去的 `CM_*` 開發設定；安裝好的小程式是副本，一律不讀。沒有小程式時桌面版照舊在 Claude Manager 自己的程序裡（`CM_DESKTOP_DEV_SOCKET` 的開發工作階段一律如此）。
- **Windows：同一個程序，每個帳號一個工作列群組**。每個桌面版視窗設 `PKEY_AppUserModel_ID` = `<識別碼>.desktop.<帳號 id>`，以及 `RelaunchCommand`（`claude-manager.exe --desktop <帳號 id>`）、`RelaunchDisplayNameResource`（「Claude · 帳號名稱」）、`RelaunchIconResource`（快取的 `desktop-icons/<帳號>.ico`）；還沒有 `.ico` 時改設 `PreventPinning`。視窗的大、小圖示都換成帳號的圖示（tao 只設小圖示，所以由 `native/taskbar` 自己建兩個 HICON）。視窗先隱藏建立，設好這些才顯示（要取得焦點時一般顯示，否則以 `SW_SHOWNOACTIVATE` 顯示並請求注意），所以不會先閃進 Claude Manager 的按鈕；圖示在開始開啟時就畫好，第一個視窗通常已有。視窗關閉前先在主執行緒清掉這些屬性。釘選到工作列的圖示以 `--desktop <帳號 id>` 啟動 Claude Manager（已在執行時經單一實例交給它），開啟那個帳號的桌面版，等同按「桌面版」；上一個工作階段還在結束時，等它結束後打開（最多等 20 秒）。

### 關掉最後一個視窗（2026-12-23）

關掉一個帳號的 Claude Desktop 或 Chrome 的最後一個視窗，就是結束它：主程序、它帶起來的程式，和工作階段自己的鑰匙圈、D-Bus、portal 都結束，Dock／工作列的圖示消失，App 裡顯示成已關閉。誰在操作、是不是外接視窗，規則都一樣。

- **誰判斷**：Linux 的顯示程式。規則在 `crates/cm-desktop-display/src/closing.rs`；最後一個 toplevel 沒了以後，`linux/windowless.rs` 每 0.25 秒看一次它底下的程序（正在回答時可能要等很久，改成 1.5 秒看一次）。要結束時先送 `exited`，再走和 ⌘Q 相同的路（`stopping.rs`：Chrome 先 SIGINT，Claude Desktop SIGTERM），不直接殺。不論工作階段為什麼結束，兩個 App 都先只請主程序結束，它走了才收其他的：Claude Desktop 結束時要靠輔助程序把 Cookie 寫好，一起收到 SIGTERM 時常常來不及。主程序沒有反應時最多等它 4 秒，5 秒裡的最後 1 秒留給其他的，它底下的 Claude Code 才來得及收尾。訊息格式沒有變。
- **使用者關的**（Mac 的 ✕、⌘W、Alt+F4、工作列的關閉，都是 `close_request`）：Claude Desktop 還在執行、又沒有要重開，0.6 秒後就請它結束。它自己也會看有沒有系統匣，沒有就結束；但只等半秒，Linux 忙時等不到就當成有，把視窗藏起來、一直留在背景。這一下只算 45 秒：Chrome 可能先問要不要離開網頁，使用者選了留下，很久以後的重開不能當成關窗。只算被關的那個視窗：剛關過一個小視窗，主視窗接著自己換成另一個，不是關窗。
- **Windows 的 ✕** 是 App 自己畫的，對這台電腦只是一次點擊，沒有 `close_request`。所以 App 自己畫按鈕時（`--buttons default`），顯示程式看左鍵是不是在視窗右上角 64×48 點以內按下並放開（`close_button.rs`）；3 秒內那個視窗沒了，就是使用者關的。也可能點的是旁邊的放大、App 又剛好自己換視窗，所以等 2 秒都沒有新視窗才請它結束。
- **視窗自己沒了**（Chrome 的 Ctrl+W 關掉最後一個分頁或選單、Claude Desktop 自己的關閉）而主程序還在：10 秒沒有新視窗，也請它結束。
- **Chrome 自己會結束**：最後一個視窗關掉，不論誰關的，它都自己寫好 Cookie 再結束，通常不到一秒；10 秒後還在才請它。它正在結束時收到 SIGINT 會立刻停下、Cookie 來不及寫，所以不提早催。
- **自己重開的不切斷**：出現新的主程序（比對 pid 與啟動時間）、Electron 的 `--type=relauncher` 或 Chrome 的啟動腳本，就是在重開（`chrome://restart`、「重新啟動以更新」、Claude Desktop 的儲存並重新啟動），等它的新視窗，最多 60 秒。兩個 App 的輔助程序啟動後會把命令列改寫成以空格隔開的一整串，所以拆參數時 NUL 與空格都算（`app_spec.rs` 的 `arguments`）。
- **還沒有視窗時不算**：工作階段還沒出現過視窗，或這台電腦剛請它開視窗（`activate`、`open_page`、`open_uri`），都等它。等的時候主程序連續 1 秒都不在，才算結束：正在結束的 App 會把這些要求一起帶走，由殼重新打開（下方「馬上再打開」）。
- **正在回答的不切斷**：Claude Desktop 的視窗先關，等它底下的 Claude Code 答完再結束。只看這個工作階段底下的程序在 `~/.claude/sessions/<pid>.json` 登記的 `status`（`answering.rs`）：`busy` 才等，`waiting`、`shell`、閒著或讀不懂的都不等。答完 10 秒內沒有視窗才結束；等的時候再打開，視窗照常回來。登入後的主視窗另有它自己的做法（讀 19.56994.1 的程式得知，沒有登入實測）：這個桌面沒有系統匣，所以關主視窗就是結束；還在回答時它先問要不要等，視窗留著，照它問到的做。
- **Chrome 不留在背景**：Chrome 的「關閉後繼續執行背景應用程式」預設是開的，裝了要求背景執行的擴充功能，關窗後它會一直留著，也不會為了沒下載完的檔案先問。每次開機寫的政策檔把它關掉（`BackgroundModeEnabled`，`crates/cm-instance/src/guest_browser/wiring.rs`）。
- **馬上再打開**：殼收到 `exited` 就收掉視窗，把這次當成正在結束，串流留著等 Linux 走完（`session/ending.rs`，最多 12 秒）。這時按按鈕、Dock／工作列圖示或點網頁連結，結束後自動開新的（`sessions.rs` 的 `over`）；已經送進 Linux、卻沒有顯示出來的網頁與連結，也交給新的打開（`engine/reopening.rs`）。使用者最後說的是結束（⌘Q、`desktop_close`）就不開；從沒出現過視窗的工作階段也不重開，免得打不開的 App 一直試。
- **關不掉的**：同一個視窗按了兩次關閉而 Linux 沒關，殼自己收掉它（〈介面約定〉）；這樣收完沒有別的視窗，就照 ⌘Q 結束。App 自己問要不要離開的那個視窗還在就不算，使用者可能選先不離開。只剩收掉的視窗、App 還在執行時（另一個視窗後來才關，或這台電腦沒能把視窗開出來），再打開就把它們重新開出來，請 Linux 整個重畫（`Engine::bring_back`）；真的卡住的還是可以再按兩次關閉。

### 開在別的 App 裡（2026-12-12）

daemon 一次只讓一個 App 顯示同一個帳號的同一個 App：開在另一台電腦，或這台電腦的另一個 Claude Manager 時，`desktop.open` 對其他 App 回 `busy`（帶 `account`）。

- **問使用者**：殼把這個拒絕加上 `reason: open_elsewhere`（`desktop/elsewhere`）。使用者開的（按鈕、釘選的工作列圖示、Chrome 的網頁與連結）以 `failed` 狀態與 reject 告訴主視窗，主視窗問要不要關掉那邊、在這裡開；Windows 釘選的圖示被拒時，兩個 App 都把主視窗帶出來。這個狀態留在殼裡，直到使用者回答：Claude Manager 沒開著時點釘選的圖示或 Mac 的小程式，拒絕比主視窗先到，主視窗載入時從 `desktop_statuses` 讀到再問。daemon 想顯示的（`desktop.wanted`）不算失敗，那邊的 App 會顯示它。
- `invoke('desktop_dismiss', { instance, app? })`：使用者按「取消」（或 Esc）時呼叫，只有主視窗能呼叫。殼（和 Mac 的小程式）丟掉這個拒絕的狀態，重新載入的主視窗不再問；Chrome 也丟掉等著它的網頁。
- `invoke('desktop_take_over', { instance, app? })`：使用者確定後呼叫，只有主視窗能呼叫。殼先在帳號的 Linux 裡把那個 App 結束，和在它自己的選單按結束一樣：Chrome 的主程序收到 SIGINT；Claude Desktop 先只有主程序收到 SIGTERM，最多等它 4 秒（它要靠輔助程序把登入寫好），它走了才請其餘的停，合計 5 秒還在的才強制結束，和顯示程式的順序一樣；認不出主程序時一次請全部停。Chrome 不結束的，才照顯示程式的做法加重。那邊的 App 看到工作階段結束，視窗照常關掉，不報錯。確定時那邊可能已經關了，所以先試開一次，被拒才結束那邊；之後每秒試著開一次，直到 daemon 放行；10 秒後還被拒就再請一次，90 秒內沒放行以 `busy`（`reason: not_closed`）reject。舊的顯示程式會等 App 自己重開的寬限（Claude Desktop 20 秒、Chrome 8 秒），所以接手 Claude Desktop 約 20 多秒，Chrome 約 10 秒（對 Windows 上官方 0.1.59 的 daemon 實測：25 秒、9 秒，那邊的工作階段以結束碼 0 結束）；現在的看得出主程序已經不在，不等這段寬限（〈關掉最後一個視窗〉）。Mac 有小程式時，接手後由小程式開，並等它聽到 daemon 放行或拒絕，最多 15 秒。
- **只用既有的請求**：`folder.list`（沒有可用的就用 `folder.workspace`，它會建好並共用帳號自己的資料夾；失敗時錯誤多帶 `step: shared_folder`，主視窗說是資料夾的問題）找一個和帳號共用的資料夾，再以 `terminal.attach` 在那裡執行 `/bin/sh -c <quit-app.sh> quit-app <app>`（沒有終端機，`origin` 為 `Claude Manager`）。官方 0.1.59 的 daemon 不用改；接手期間帳號短暫多一個沒有終端機的工作階段。腳本只找這個 Linux 使用者的顯示程式：以 `/usr/local/libexec/cm/cm-desktop-display session` 執行、`--dir` 是這個 App 的資料夾（`cm-chrome.*`／`cm-desktop.*`；找 Claude Desktop 時略過帶 `--app chrome` 的），再加上它們底下的程序。
- **網頁**：主視窗的 `browser.open`、`engine.openPage` 與 Claude Desktop 裡點的連結、打開的網頁檔（`browser.openFile`）都先在這裡開 Chrome（`desktop/pages.rs`），再把網頁交給 daemon。Mac 的小程式裡的 Claude Desktop 不在此列：裡面點的連結與網頁檔直接交給 daemon。Chrome 開在別的 App 時，網頁先留著（每個帳號只留最新一個），等使用者回答：確定後 2 分鐘內接手成功就打開；取消，或之後不帶網頁開 Chrome（Chrome 按鈕、釘選的圖示），就丟掉它。

## Google Chrome

帳號的瀏覽器是帳號 Linux 裡的 Google Chrome（行為總覽見 `docs/browser.md`）。它用和 Claude Desktop 同一套串流與顯示程式，但在 Dock／工作列上是自己的 App。

- **Mac 的小程式**：App 一律內附 `Contents/Helpers/Chrome.app`（識別碼 `<主識別碼>.chrome`，名稱 Chrome），和 `Claude.app` 是同一個程式，由 bundle 判斷開哪個 App；各有自己的 socket 與鎖（`run/chrome-…`）。圖示是 Linux 裡 Chrome 套件的圖示加帳號徽章。小程式、工作階段與狀態都以（帳號、App）區分；`desktop_open`／`desktop_close` 多收 `app`，`DesktopStatus` 的 Chrome 項目帶 `app: 'chrome'`。開發版同樣由 `just desktop-helper-dev` 建立。
- **Windows**：和 Claude Desktop 一樣在 Claude Manager 自己的程序裡，每個帳號的 Chrome 是工作列上自己的群組：`PKEY_AppUserModel_ID` = `<識別碼>.chrome.<帳號 id>`、名稱「Chrome · 帳號名稱」、`RelaunchCommand`（`claude-manager.exe --chrome <帳號 id>`）、圖示檔 `desktop-icons/<帳號>-chrome.ico`（帳號徽章照樣依兩個隱藏頭像的開關）。釘選的圖示開啟那個帳號的 Chrome，上一個工作階段還在結束時同樣等它結束後打開；`--chrome` 是自己的旗標，不認得它的舊版只顯示主視窗，不會誤開 Claude Desktop。其餘同上方〈Dock 與工作列〉的 Windows 做法。
- **誰開它**：總覽的瀏覽器按鈕，或 daemon 的 `desktop.wanted`（含快照的 `desktopWanted`）。已在執行的小程式只把視窗帶到前面（`raise`），不另開空白視窗。帶 `fromGuest` 的 `desktop.wanted`（只有 Linux 裡的程式要開）不自己開，App 每個帳號跳一則通知，按「開啟 Chrome」才開（`docs/browser.md` 的焦點）。為 daemon 帶到前面的工作階段若在 15 秒內就結束（`RAISED_LATELY`，可能本來就在結束），再向 daemon 問一次是否還要開；Mac 的小程式也一樣。
- **焦點**：只有使用者的開啟讓第一個視窗取得焦點，即使 Linux 的網頁先送到了 Chrome；Linux 要開的網頁與連結只送進去並請求注意（Windows 以 `SW_SHOWNOACTIVATE` 顯示），從不帶出、聚焦或啟用 App。
- **Linux 端**：`cm-chrome-session --buttons …` → `cm-desktop-display session --app chrome`，執行 `google-chrome-stable --ozone-platform=wayland --enable-wayland-ime --wayland-text-input-version=3 --disable-gpu --enable-unsafe-swiftshader --password-store=gnome-libsecret --no-first-run --no-default-browser-check`（預設 profile）。`--enable-unsafe-swiftshader` 讓網頁有 3D 畫面（WebGL），見 `docs/browser.md`；只給 Chrome，Claude Desktop 不帶。和 Claude Desktop 一樣由 stdin 第一行拿到鑰匙圈密碼、解鎖同一個鑰匙圈（Cookie 與密碼的金鑰在裡面，見 `docs/browser.md`）；啟動時拿 `/var/lib/cm/browser/lock` 的共用鎖 60 秒，不會讀到裝了一半的檔案，之後開著也照樣更新（`docs/browser.md`〈更新〉）。沒有外掛或 `claude://` 功能。要開的網頁以 `ToGuest::OpenPage { url }` 交給它，單一實例開成分頁：只收 http／https，以及共用資料夾裡檔案的 `file://`（不帶主機名與 `..`；顯示程式解開連結、確定仍在共用資料夾裡才開）。
- **鍵盤（Mac）**：Chrome 視窗裡 ⌘W 關分頁、⌘[／⌘] 上一頁與下一頁、⌘Q 結束這個帳號的 Chrome；⌥←／⌥→ 移一個詞，加 ⇧ 是選取（送成 Ctrl＋方向鍵，因為 Linux 的 Chrome 把 Alt＋方向鍵當成上一頁與下一頁）；其餘 ⌘ 照舊送成 Ctrl、⌥ 送成 Alt。⌘ 組合鍵的字母按到使用者真的放開為止（〈介面約定〉的「按鍵的時間」）。
- **視窗**：Chrome 的 toplevel 上限比 Claude Desktop 的 8 個寬，一般的瀏覽器視窗不會讓工作階段結束。

## 介面約定

### daemon → Linux：工作階段

- 執行 `/usr/local/libexec/cm/cm-desktop-session --buttons hidden|default [--plugin-dir <資料夾>] [--shell-prefix /usr/local/libexec/cm/claude-shell]`，Google Chrome 是 `/usr/local/libexec/cm/cm-chrome-session --buttons hidden|default`、不帶其他參數（`DesktopSession::argv`，`SessionCommand::Exec`，cwd `/`，算活動；Mac 用 `hidden`，Windows 用 `default`）。`--plugin-dir` 是下方〈內建功能〉的外掛資料夾（絕對路徑），只在寫好時給；`--shell-prefix` 只在這次開機 build guard 就緒時給。啟動腳本把參數原樣交給顯示程式。
- stdin 第一行：鑰匙圈密碼（64 個十六進位字元）加 `\n`；之後是 `ToGuest` 訊息。Chrome 的 `cm-chrome-session` 也一樣：同一個帳號、同一個密碼、同一個鑰匙圈（每個工作階段在自己的 D-Bus 上跑自己的 keyring daemon，兩者共用鑰匙圈檔案，搜尋或寫入前重讀）。stdout 全部是 `ToHost` 訊息（第一則是 `hello`，接著是 Claude Desktop 的圖示 `app_icon`，有的話；傳輸格式版本 3）。stderr 是顯示程式自己的診斷，daemon 只記到 log（截斷、不含內容）。
- `cm-desktop-session`（`crates/cm-instance/src/desktop/cm-desktop-session`）讀完密碼後以 `flock -s`（最多等 120 秒）拿 `/var/lib/cm/desktop/lock` 的共用鎖，工作階段結束才放開，所以桌面版開著時不會被更新（上方〈Linux 端〉）；接著建立 0700 的工作資料夾與 fifo，把密碼寫進 fifo，再 `exec dbus-run-session -- cm-desktop-display session --dir <資料夾> --stderr-fd 3 --stdin-fd 4 --stdout-fd 5 --buttons … [--plugin-dir …] [--shell-prefix …]`：D-Bus 與它啟動的服務（portal、dconf、由 D-Bus 啟動的 gnome-keyring）繼承的 stdin／stdout／stderr 都換成 `/dev/null`（它們曾把文字印進 stdout，混進顯示協定），顯示程式從 fd 4、5、3 拿到真正的 stdin、stdout（顯示協定）與 stderr。
- `cm-chrome-session`（`crates/cm-instance/src/desktop/cm-chrome-session`）做同樣的事，執行 `cm-desktop-display session --app chrome --dir <資料夾> … --buttons …`；在那之前以 `flock -s`（最多等 120 秒）拿 `/var/lib/cm/browser/lock` 的共用鎖，由背景的 `sleep 60` 拿著、60 秒後放開：Chrome 啟動時檔案不會被換掉，之後開著也照樣更新（`docs/browser.md`〈更新〉）。
- `cm-desktop-display` 的命令列：
  - `session --dir <資料夾> --buttons hidden|default`：先開 `<資料夾>/unlock`，以它當 stdin 執行 `gnome-keyring-daemon --unlock --components=secrets`；在 `<資料夾>` 建 Wayland socket 與開連結的 socket `open.sock`；在工作階段的 D-Bus 上取得 `org.freedesktop.FileManager1`（見下方〈由這台電腦打開檔案〉）；啟動並看管 Claude Desktop；stdin EOF 時先 SIGTERM 主程序，它走了（最多等 4 秒）再 SIGTERM 其餘的，從頭算 5 秒後 SIGKILL 剩下的，刪掉資料夾後結束。
  - `open-url <網址>`：把網址交給同一工作階段的 `open.sock`（由環境變數 `CM_DESKTOP_SOCKET` 指出）。`/usr/local/bin/xdg-open` 與 `BROWSER` 的 `open-url` 在沒有終端機而有 `CM_DESKTOP_SOCKET` 時改用它。

### 殼 ↔ 主視窗

- `invoke('desktop_open', { instance })`：`instance` 是帳號 id。開啟該帳號的桌面版，已開著就把它的視窗帶到前面。失敗以 `ApiError` reject。Mac 有小程式時交給那個帳號的小程式（上方〈Dock 與工作列〉）。
- `invoke('desktop_close', { instance })`：結束該帳號的桌面版，和在它的視窗按 ⌘Q 相同（`session::End::Quit`：視窗關掉、串流道別，Linux 的顯示程式讓 Claude Desktop 自己結束），工作階段結束後才 resolve；沒有開著的就直接 resolve。等超過 20 秒（`sessions::CLOSE_LIMIT`；Mac 經小程式再多等它離開的 5 秒）以 `busy` reject。只有主視窗能呼叫。Mac 有小程式時交給它（`close`），否則（Windows、開發用的工作階段）在這個程序裡結束。帳號停止時先結束桌面版的路徑（〈帳號停止時〉）不變。
- `invoke('desktop_statuses')` → `DesktopStatus[]`：頁面重新載入時取得現況。
- 事件 `desktop-status`（只送主視窗），內容 `DesktopStatus`：

  ```ts
  type DesktopStatus = {
    instance: string;
    phase: 'starting' | 'installing' | 'opening' | 'running' | 'closed' | 'failed';
    bootPhase?: BootPhase;        // starting
    received?: number;            // installing：已下載位元組
    total?: number;               // installing：知道時
    error?: ApiError;             // failed
  };
  ```

  `closed` 之後該帳號不再有狀態；`failed` 保留到下次 `desktop_open`。Claude Desktop 已在執行後帳號停止（daemon 以 `instance_not_running` 結束串流）算 `closed`：視窗隨 Linux 關掉，Linux 出錯由帳號自己的狀態說明。

### 殼 ↔ 視窗頁面（`desktop.html`）

- 每個 Linux toplevel 一個 Tauri 視窗，label `desktop-<n>`，載入 `desktop.html`。popup（選單、提示、下拉）畫在它的 toplevel 頁面裡，不另開視窗。
- 頁面啟動：`invoke('desktop_window_attach', { channel, sharedBuffers })` → `{ platform: 'macos' | 'windows', window: number, topInset: number }`。之後殼經 Channel 送：
  - JSON：
    - `{ type: 'surface', id, role: 'toplevel' | 'popup', parent, x, y, width, height }`：toplevel 自己（x、y 為 0）或它的 popup（相對 toplevel 左上角），邏輯像素。
    - `{ type: 'closed', id }`、`{ type: 'cursor', shape }`（CSS 游標名稱）。
    - `{ type: 'text_input', id, active, x, y, width, height }`：輸入法游標位置，相對該 surface。
    - `{ type: 'focus', focused }`、`{ type: 'inset', topInset, hasButtons, isFullscreen }`（條或全螢幕改變時，見下方「上方的條」；`hasButtons`：紅綠燈在條裡）。
    - `{ type: 'session', grant, language, platform }`：別人正在操作這裡的 Claude Manager，`grant` 是背景服務的 `PluginGrant`，結束時是 null（見下方「有人操作這裡的 Claude Manager」）。
    - `{ type: 'linked', label, language, platform }`：這是外接視窗，`label` 是誰的電腦（見下方「外接視窗裡」）。
    - `{ type: 'sound', audible, muted, language, platform }`：兩邊都懂聲音時，attach 後與每次改變時送；`audible` 是最近 0.6 秒內有聲音（靜音時一律 false）。頁面收到它才畫靜音按鈕。
  - ArrayBuffer：一張畫面 `[u32 LE 標頭長度][JSON 標頭][內容]`，標頭 `{ id, serial, scale, width, height, rects: [{ x, y, width, height, len }] }`（`scale` 在 Mac 是整數，在 Windows 是精確倍率，例如 1.25，見〈縮放倍率〉）；內容與 `cm-desktop-wire` 的 `Frame` 相同（每個矩形一個帶 4 位元組長度前綴的 LZ4 區塊，BGRA、預乘）。解壓、上傳到材質後回 `invoke('desktop_frame_done', { id, serial, work, paint })`（畫面在下一個動畫影格才畫上；`work`、`paint` 只給〈順暢度統計〉）。
- **Windows 的大畫面走 WebView2 共享記憶體**（`desktop/shared_frames/`、頁面的 `sharedFrames.ts`；Mac 不變）。原因：Windows 上 Tauri Channel 的大訊息（≥ 1 KiB）要走「`eval` → 頁面 `fetch http://ipc.localhost` → UI 執行緒的 `WebResourceRequested` → `SHCreateMemStream`」，真機量到 2.4 MB 的畫面要 50–80 ms（約 45 MB/s），而且佔著主執行緒。新路徑：
  - 頁面 attach 時若有 `window.chrome.webview` 與 Tauri 的 `__TAURI_INTERNALS__.runCallback`，就帶 `sharedBuffers: true`（`desktop_window_attach` 的選用參數）；殼在主執行緒確認這個 WebView2 Runtime 有 `ICoreWebView2Environment12` 與 `ICoreWebView2_17`（太舊就不接管，照舊走原路），之後才接管這個 channel。
  - 殼在 `Builder::channel_interceptor` 只接管同時符合的訊息：label 以 `desktop-` 開頭、`InvokeResponseBody::Raw`、不小於 `MIN_SHARED_BYTES`（1024，正是 Tauri 自己改走 `fetch` 的分界；真機測試後再調）、頁面已選用且介面可用、開關開著、沒有被熔斷。其他訊息（JSON 控制訊息、小畫面）照舊。
  - 接管的訊息在主執行緒：`CreateSharedBuffer` → 拷入 → 核對 `Source()` 是本 App 的頁面（`navigation::is_app_page`）→ `PostSharedBufferToScript(READ_ONLY, {"channel":<id>,"index":<n>})` → 立刻 `Close()`（頁面端的映射仍可讀）。`n` 是 Tauri Channel 給的序號。
  - 頁面收 `sharedbufferreceived`，核對 `additionalData.channel`，以 `runCallback(channel.id, { message, index })` 交給同一個 Channel，所以排序仍是 Tauri 的：共享記憶體與一般訊息混著、亂序到達都照序號處理。處理完（`FrameReceiver.receive` 是同步的，只讀不寫）就 `chrome.webview.releaseBuffer`；每個緩衝只釋放一次；`pagehide` 或 attach 失敗時，沒輪到的緩衝一併釋放；對不上 channel 的緩衝直接還給 WebView2。啟動前頁面來不及處理的畫面（attach 回覆前）先複製一份再暫存，因為釋放後緩衝即失效。處理器丟出錯誤時，頁面用 `queueMicrotask` 在呼叫外重新丟出（和 Tauri 內建 script 一致），序號照樣前進、緩衝仍只釋放一次。
  - **失敗補發**：主執行緒任一步失敗時，殼不把整張畫面塞進 `eval`（幾 MB 的 script 會卡 UI 執行緒），而是把這一張依 (channel, index) 暫存（`shared_frames/stash.rs`，最多 16 張、128 MiB，頁面重新載入與視窗關閉時清掉），再 `eval` 一小段 script：頁面呼叫 App 自己的命令 `desktop_frame_fallback`（`capabilities/desktop.json`，只有 `desktop-*` 視窗的頁面能呼叫）取走這一張（取走即刪），再以 `runCallback` 交給同一個 index，所以 Channel 的排序不會卡住。頁面最多試 3 次；`eval` 啟動不了（試 2 次）、暫存已滿或頁面仍取不到時，殼把這個視窗記為「只走原路」（重新載入後也一樣）並重新載入頁面：最壞情況使用者看到該視窗畫面停一下、重畫一次，之後照 Tauri 原路走。**不補發**的兩種情況，只記 log：`Source()` 核對失敗（`WrongPage`），或登記已對不上（頁面已重新載入、channel 已過期）。補發次數與第一次成功都寫進 `gui.log`；連續 3 次失敗就熔斷：這個頁面（到重新載入為止）改回 Tauri 原路。
  - **開關**：`CM_DESKTOP_SHARED_FRAMES=0`（也認 `off`、`false`、`no`）關掉共享記憶體，不必重編，同一版本就能開／關對比；`gui.log` 在 attach 時記 `path=shared` 或 `path=channel`（含原因），頁面關閉時記這個頁面共享了幾張、補發了幾次。**只有測試版或除錯版**有 `CM_DESKTOP_SHARED_FRAMES_FAULT=1`（除錯版內建；發行版需 `--features cm-desktop/shared-frames-fault` 才有，`release.sh` 不給）：每次 post 都失敗並且不熔斷，用來驗證補發時畫面不停。
  - **對 Tauri 內部的依賴（升級 Tauri 時要回歸）**：`Builder::channel_interceptor` 的語意（回傳 true 即消費、序號由 Channel 給、小於 1024 B 的 Raw 另走內嵌 script）；頁面 `__TAURI_INTERNALS__.runCallback(id, { message, index })`（補發用它和 `invoke`）與 `Channel` 的排序（`sharedFrames.test.ts` 以真的 `Channel` 與 `@tauri-apps/api/mocks` 的內部實作驗證，內部一變就會失敗；頁面啟動時也檢查它存在，沒有就不選用）。升級後再看真機：大畫面 `page−work`、fps、10 分鐘內 `claude-manager.exe` 與 WebView2 渲染程序的私有記憶體不漲、`CM_DESKTOP_SHARED_FRAMES_FAULT=1` 時畫面不停。
- 頁面送輸入：`invoke('desktop_input', { events })`，`events` 是下列物件的陣列（座標都是該 surface 的邏輯像素）：
  `{ type: 'pointer_motion', id, x, y, time, trail? }`、`{ type: 'pointer_leave', id }`、`{ type: 'pointer_button', id, button, pressed }`（Linux 按鍵碼：左 272、右 273、中 274）、`{ type: 'scroll', id, dx, dy, discrete }`、`{ type: 'key', code, pressed, time? }`（Linux 鍵碼，US 配置；Mac 的 ⌘ 送成 Ctrl；自動重複的 keydown 不送）、`{ type: 'preedit', text, cursor_begin, cursor_end, time? }`、`{ type: 'commit', text, time? }`。
- 滑鼠經過的點：WebView 每個畫面只給一次 `pointermove`，中間真的經過的點在它的 `getCoalescedEvents()` 裡（Mac 從 macOS 15.2 起才有，之前每個畫面只有一點）。頁面把它們連同各自的時間放進同一則 `pointer_motion`：`time` 是 `x`、`y` 那一點在頁面時鐘上的毫秒，`trail` 是在它之前經過的點（`{ x, y, time }`，舊的在前，一則最多 64 個）。新的點不再蓋掉還沒送的舊點；滑鼠每秒超過 125 點時照時間均勻抽稀（`trail.ts`），不移動、也不補任何一點。Linux 的 Chrome 不看事件帶的時間，只看什麼時候收到，所以顯示程式照點與點之間的時間差一個一個交給 App（`input_queue.rs`）：一個點最多留 34 毫秒，點按與捲動等它前面的點先走，滑鼠停著時立刻送出。按鍵和滑鼠經過的點互不等待。新舊版本相遇時照樣能動：舊的顯示程式只看 `x`、`y`；舊的殼不帶 `time`，顯示程式收到就送出。
- 按鍵的時間：`key`、`preedit`、`commit` 的 `time` 是那個動作在頁面時鐘上的毫秒（事件的 `timeStamp`）；頁面與殼自己打的（貼上的 Ctrl+V、上一頁與下一頁、失去焦點時放開的鍵）沒有。前一次呼叫還沒回來、或頁面忙著時發生的按鍵會一起到 Linux，而 Chrome 只看什麼時候收到，所以顯示程式照它們真正的時間差交給 App（`input_queue.rs`）：
  - 準時到的立刻送出；一起到的一個一個送，間隔和使用者按的一樣。不補、不丟、不換順序，也不加任何隨機的東西。
  - 晚到的不能提前知道，所以它後面的跟著晚一點：落後超過 16 毫秒（一個畫面）時，間隔最多縮短四分之一，超過 0.1 秒的停頓只留 0.1 秒，所以打字稍停就追上。一個鍵最多留 120 毫秒。
  - 輸入法的每一步都送，只有同一次按鍵的重複回報合成一則。按住不放的重複由 Linux 的 Chrome 自己產生（500 毫秒後開始），和一般 Linux 電腦一樣。
  - 新舊版本相遇時照樣能打字：沒有 `time` 的到了就送，舊的顯示程式不看這一欄。
- Mac 的 ⌘ 組合鍵：按下時送按下，使用者放開時才送放開。macOS 不把 ⌘ 按著時的 keyup 交給視窗，由 tao 轉交；頁面在真的收到過一次之前不指望它，改在放開 ⌘、按下別的鍵或過了 400 毫秒時放開（Linux 按住 500 毫秒就開始重複）。
- `invoke('desktop_paste', { plain })`：頁面在 ⌘V／Ctrl+V 時呼叫它，不另送按鍵；多按著 ⇧ 時 `plain` 為 true。只按著 Ctrl 時它一直按著，殼只送 V；按著別的修飾鍵時，頁面先放開、貼上後再按回去。殼先看最新的一份是誰的（`engine/newest_copy.rs`）：使用者在這個 Linux 裡複製時記下這台電腦剪貼簿的編號（Mac 的 `changeCount`、Windows 的 `GetClipboardSequenceNumber`），複製的內容寫進去後再記一次；貼上時編號沒變，就只送 Ctrl+V 的按下與放開（`plain` 時是 Ctrl+Shift+V，App 只貼文字），由 App 貼它自己的那一份。編號變了、讀不到編號、已經把這台電腦的內容貼進去過、最近的複製不是使用者做的，或 App 的視窗都關過，就照〈貼上與拖放〉送這台電腦的內容。
- 聲音（見〈聲音〉）：`invoke('desktop_sound_attach', { channel })` 之後，這個頁面要放的聲音經那條 Channel 以 ArrayBuffer `[u64 LE position][PCM]` 送來；`invoke('desktop_sound_report', { position, delayMs })` 回報收到哪裡（不含的結尾）與從收到到聽見要多久（0–2000 的整數），停頓後的第一段立刻回報，之後最多每 200 ms 一次；`invoke('desktop_sound_mute', { muted })` 是靜音按鈕。
- `invoke('desktop_window_command', { command })`，`command` 為 `close`（⌘W）、`minimize`（⌘M）、`quit`（⌘Q：關掉這個工作階段的所有視窗）。
- 上方的條：`topInset` 是 Linux 視窗上方那條的高度（邏輯像素），Mac 為 28、Windows 為 0。原生視窗的內部大小 = Linux toplevel 的大小 +（0, 當時的條高）；殼送給 Linux 的 `configure` 扣掉當時的條高，`limits` 與起始大小加上它。Mac 全螢幕時紅綠燈隱藏，條也拿掉：進入或離開全螢幕時殼經 Channel 送 `{ type: 'inset', topInset: 0 | 28, isFullscreen }`，全螢幕時 `configure` 把整個內部高度給 Linux；頁面重新載入後 attach 時也會收到當時的值。Windows 沒有條，也由同一則說是不是全螢幕：工作列自動隱藏時，最大化的視窗和全螢幕一樣大，頁面自己分不出來。有人操作這裡的 Claude Manager 時，以及在外接視窗裡，條一直在（見下兩項）。頁面把整個畫面往下畫 `topInset`，條本身畫成 `data-tauri-drag-region`（拖動視窗、按兩下縮放，權限見 `capabilities/desktop.json`）。`surface`、`text_input` 與頁面送出的指標座標仍以該 surface 為準，條的加減由頁面處理。
- 有人操作這裡的 Claude Manager（[plugins.md](plugins.md)〈授權會話〉，`session/operator.rs`）：每個桌面版視窗最上面的條變成 App 的橫幅，寫明是誰、經由哪個插件、多久，右邊是「斷開」（`invoke('desktop_end_grant', { grant })`，殼直接叫 `plugin.grantEnd`；背景服務不在時殼馬上回失敗，頁面每 1.5 秒再送一次，直到送到或 `grant` 變成 null）。Mac 用紅綠燈那一條（28 px，全螢幕時也留著），Windows 這段時間多一條 32 px 的；原生視窗大小不變，Linux 的畫面少掉那一條，大小限制跟著加減。橫幅是頁面裡蓋在 canvas 上的另一個元素（`#session`），Linux 畫的任何東西都在它下面，蓋不住也關不掉；資料夾選擇器開著時也按得到。它和主視窗的橫幅是同一個元件（`features/grants/SessionBar.tsx`），第一次需要時才載入 React 與樣式，條的顏色先出現。Mac 上這些視窗在各自的小程式裡，小程式自己問背景服務。
- 外接視窗裡（[desktop.md](desktop.md)〈外接視窗〉，`session/bar.rs`）：視窗裡是別人電腦的 Claude Desktop 或 Chrome，所以同一個位置的條從視窗出現到關掉都在，寫明是誰的電腦。大小、位置與「蓋不住、關不掉」和上一項相同，底色不同，沒有按鈕（中斷連線在管理視窗的橫幅上）；元件是 `features/linkedWindow/LinkedBar.tsx`。殼在頁面接上時最先送它，比 Linux 的任何畫面都早。
- 拖動與調整大小：Linux 送 `request` 的 `move`／`resize` 時，殼呼叫 `start_dragging`／`start_resize_dragging`；除了上方的條，頁面不判斷可拖動的區域。
- 殼對 Linux 的限制（Linux 不可信）：視窗 id 只增不減，用過的不再出現；每個工作階段最多 8 個 toplevel、開新視窗有速率上限；畫面不得大於它的 surface（× 倍率，向上取整），送出未畫完與暫存的畫面合計有上限；標題、限制、大小、游標、輸入法位置等只取最新的一筆並限速；最大化、全螢幕、縮小與還原只在使用者剛在該視窗操作後才照做；新視窗與 `activate` 只在使用者正在使用這個工作階段（它的視窗有焦點，或剛按了桌面版、剛輸入）時才取得焦點，否則只請求注意；例外是工作階段的第一個視窗：第一次安裝要好幾分鐘，這時使用者若仍在本 App（它的任一視窗有焦點），第一個視窗直接到前面；外接視窗裡，以上每一種（最大化、全螢幕、縮小與還原也是）都另外要求使用者此刻就在這個程式的視窗裡，否則不照做、也不到前面，只有使用者等著的那一個請求注意（`gate.rs`）；視窗最大化、全螢幕或縮小時，Linux 要的大小不套用、大小限制先記著，回到一般狀態時才套用（Windows 上設定限制會重設大小，讓視窗離開最大化）；Windows 開窗時若外框的隱形邊框讓視窗超出工作區，就縮掉那幾像素並重新置中；Linux 不讀輸入時工作階段結束；同一個視窗第二次要求關閉（間隔 2 秒以上）而 Linux 沒關時，殼自己關掉它，視窗都這樣關掉了就照 ⌘Q 結束工作階段。

### 貼上與拖放（圖片、檔案）

- 貼上：頁面呼叫 `desktop_paste`；最新的一份不是這個 Linux 自己的時，殼讀這台電腦的剪貼簿：文字與圖片（轉成 PNG）放進 `clipboard_offer` 的 `items`（內容依序接在 payload），在 Finder 複製的檔案放進 `files`；然後送 Ctrl+V。Linux 端以這些類型提供選取（`text/plain;charset=utf-8`、`image/png`、`text/uri-list`），Claude 自己決定貼成文字、圖片或附件。
- 檔案：位在這個帳號共用資料夾裡的，以 `FileRef::Shared { path }` 傳路徑（Linux 裡同一個路徑）；其他的先以 `file_begin`／`file_chunk`／`file_end` 送進 Linux（放在工作階段自己的資料夾，名字只取檔名），再以 `FileRef::Sent { transfer }` 指向它。
- 拖放：殼收到原生視窗的拖放事件，送 `drag_enter`／`drag_motion`／`drag_leave`；放下時先送完需要傳的檔案，再送 `drag_drop`。Linux 端以 `text/uri-list` 對 Claude 合成一次 Wayland 拖放。
- 從 Linux 複製的圖片：`clipboard_image`（PNG，payload），和文字同樣只在使用者剛操作過、視窗在前景時才寫進這台電腦。
- 輸入的優先順序：按鍵與指標事件排在檔案區塊前面，傳大檔案時打字不卡。上限見 `cm-desktop-wire` 的 `transfer.rs`。
- 殼的做法：剪貼簿有檔案時只送檔案（Finder 同時放的檔名文字與圖示不送）；Finder 放的是檔案參照網址（`file:///.file/id=…`），由 `NSURL filePathURL` 換回實際路徑；連結先解析到實際位置再判斷是否在共用資料夾內，在裡面的只交路徑給 Linux；要傳送的檔案則不經任何連結：路徑上任何一段（含檔案本身；macOS 自己的 `/tmp`、`/var`、`/etc` 除外）是 symlink 就略過、只記 log，因為帳號的 Linux 能在可寫的共用資料夾裡放指向這台電腦任何位置的連結（開檔和 `dropped_file_read` 同一段 `nofollow.rs`：Mac 由核心在開檔當下以 `O_NOFOLLOW_ANY` 檢查，開好的檔案直接拿來傳；Windows 開檔前逐段檢查，檢查之後才換上的連結擋不到。Mac 貼上有一個擋不到的情況：連結資料夾裡的檔案，由檔案參照網址換回的已是實際位置，看不出經過連結；檔案本身是連結的照樣擋下）；共用資料夾外的資料夾暫不支援，會略過，所以殼不會走訪任何資料夾；檔案以 1 MiB 為一塊送出，全部寫出後才送 `clipboard_offer` 與 Ctrl+V（或 `drag_drop`），按下 Ctrl 的狀態以那一刻為準；視窗關閉或工作階段結束時，正在傳的檔案送 `file_abort`。剪貼簿的圖片沿用終端機貼圖的讀取，但用桌面版的上限（`ImageLimits::DESKTOP`：PNG 最多 32 MiB、邊長 16384、4000 萬像素，6K 螢幕的整張截圖可貼；終端機仍是 8 MiB、1600 萬像素）；Linux 複製的圖片以同樣的上限解碼後寫入。拖放位置扣掉上方的條後，落在最上層的 popup 或 toplevel。

### Google／公司帳號登入的回程

登入頁開在帳號 Linux 的 Google Chrome，網頁交回的 `claude://` 連結由 `open-url` 經 hub 送到 daemon，再以帶 `fromGuest` 的 `desktopOpenUri` 交給該帳號執行中的 Claude Desktop 串流；Linux 裡其他程式送的 `claude://` 也走這條路。殼照樣轉給 Claude Desktop，但不帶到前面、不搶焦點，另用一組同樣大小的額度（不會用掉下面使用者登入的額度）。

- Linux 版 Claude 以系統瀏覽器開登入頁 → 經 `open-url` 由帳號瀏覽器開啟 → 登入後網頁以 `claude://` 交回。
- daemon 在該帳號有桌面版工作階段時，把 `claude://` 連結以 `StreamEvent::DesktopOpenUri { url }` 送給該帳號的 `desktop.open` 串流；殼轉成 `ToGuest::OpenUri`，顯示程式以 `claude-desktop <url>` 交給執行中的 Claude（第二個實例的交接）。
- 只接受 `claude://`（`cm_desktop_wire::is_claude_link`），只送同一個帳號，沒有桌面版工作階段時丟掉；網址不寫進 log。
- 其中從官方登入頁交回的，daemon 只看主機與路徑認出來，問一次對話要不要也用那個帳號：`docs/engines.md`〈登入後的提示〉。
- 殼只在 Claude Desktop 已在執行（已有視窗）時轉送，每分鐘最多幾則（連續 3 則，之後每 20 秒 1 則），其餘丟掉；轉送後把該工作階段最後在前面的視窗帶到前面，這也算使用者剛使用過這個工作階段（之後 Linux 開的視窗可取得焦點）。外接視窗的 daemon 能把任何連結說成是使用者的，所以在那裡，使用者此刻不在這個程式的視窗裡時只轉送，其餘兩件都不做。
- 使用者在 App 選「在桌面版繼續」的對話（`claude://resume?session=…`，不帶 `fromGuest`，〈在桌面版繼續〉）由背景服務自己送，走同一條路，殼也當成使用者的連結。兩點不同：另用一組額度（連續 10 則，之後每 3 秒 1 則），不會用掉登入的；第一個視窗還沒出現時不丟，留著最新的一則，視窗一出現就送；留了超過 30 秒就丟掉，因為背景服務只等 40 秒，之後這段對話就能在這裡接著聊，晚到的連結會讓兩邊同時開著它。背景服務在工作階段就緒時就算它在執行，那時殼可能還沒有視窗。

### 內建功能（擁有者 2026-11-25 決定，盤點見 side notes `claude-desktop-feature-matrix.md`）

不寫 `~/.claude/settings.json`、不動 `~/.claude.json` 的既有登記：終端機與 daemon 開的 Claude Code 工作階段行為不變。每次 `desktop.open`，在裝好之後、開工作階段之前，daemon 依帳號當下的狀態決定內容（`runtime/real/desktop.rs`、`desktop_features.rs`、`mcp/desktop.rs`），以帳號的使用者身分執行 `cm-instance` 的 `desktop/features.py` 寫進 Linux。讀不到 MCP 設定（15 秒上限）或寫入失敗時照樣開啟，只是少了這些，記 log。

**桌面版專用外掛 `cm-desktop`**（Code 分頁經 `CLAUDE_CODE_PLUGIN_DIRS` 載入）

- 位置：`~/.cache/cm-desktop/plugin-<內容雜湊前 16 個十六進位字元>/`，資料夾 0700、檔案 0600；內容一變就是另一個資料夾（先寫在 `.scratch-*` 再 rename），其他 `plugin-*` 與殘留的 `.scratch-*` 刪掉。`~/.cache`、`cm-desktop` 是連結或不屬於使用者時不寫（`plugin_problem`）。桌面版的帳號紀錄（下面的 `hooks/account.py`）一定有，所以每個帳號都有這個外掛。
- `.claude-plugin/plugin.json`：`name: cm-desktop`、`engines: {"claude-code": ">=2.1.323"}`（文件：`engines` 從 2.1.323 起才認得；2.1.280–2.1.322 會忽略它照樣載入，外掛只用這些版本都有的功能；更舊的不讀 `CLAUDE_CODE_PLUGIN_DIRS`）。
- `.mcp.json`：`ssh`（有授權的 SSH 伺服器，`offers_ssh`）：`{"type":"stdio","command":"/usr/local/libexec/cm/cm-mcp","args":["connect","builtin:ssh"]}`，工具在 Code 分頁叫 `mcp__plugin_cm-desktop_ssh__…`。狀態改變要等下次開啟桌面版才更新；hub 每次 `open` 都重新檢查，所以不會因此越權。桌面版沒有協作的工具（2026-12-02 起：派工只由駕駛員做，`docs/crew.md`）。
- `hooks/account.py` 與它的 `SessionStart` hook（`/usr/bin/python3 -IS "${CLAUDE_PLUGIN_ROOT}/hooks/account.py"`，5 秒）：把桌面版登入的 email 記在 `~/.local/state/claude-manager/desktop-account.json`，讓只登入桌面版的席位也認得出來（`docs/monitoring.md`〈桌面版〉）。以 API 登入的桌面版沒有 email，只在同一個資料夾的 `desktop-api.json` 記下時間，帳號裡才不會寫成沒登入（`docs/engines.md`〈狀態與協定〉）。桌面版開著時，daemon 的 watcher（`desktop/account.rs`）發現其中一個變了就再讀一次登入。
- `hooks/hooks.json`：
  - build guard：這次開機 guard 就緒（`has_build_guard`）時，放 `cm_instance::build_guard_settings()` 的三個 hook（`PreToolUse` Bash、`SessionStart`、`UserPromptSubmit`），指令與 CLI 的 `--settings` 相同。hook 每次執行時才讀 `/etc/cm/builds.json`，所以在帳號設定 › 沙箱（或聊天輸入框下方）切換任務引擎，桌面版不必重開：下一個指令照新的選擇，下一則訊息告訴 Claude 改了（`docs/host-builds.md`〈介面〉）。
  - 預先核准：一個 `PreToolUse`，matcher 是錨定的 regex `^(?:<前綴>|…)__.+$`，指令以 `printf` 印出 `permissionDecision: "allow"`。前綴就是 CLI 的 `--allowedTools`（`mcp/mod.rs` 的 `allowed_rules`，同一份程式算）：持久登記的 `host`、`cm-feedback`／`cm-pages`（使用者沒關掉，也就是「直接送出」）維持 `mcp__<伺服器>`；外掛提供的 `ssh` 換成 `mcp__plugin_cm-desktop_<伺服器>`。比 CLI 保守一點：名稱若也被 Linux 自己的設定（任何 scope）或某個資料夾的伺服器用到，不預先核准（不同資料夾裡可能是別的伺服器）。
- 啟動腳本參數見上方〈daemon → Linux：工作階段〉；顯示程式啟動 claude-desktop 時設 `CLAUDE_CODE_PLUGIN_DIRS`、`CLAUDE_CODE_SHELL_PREFIX`。

**聊天分頁的 MCP**（`~/.config/Claude/claude_desktop_config.json` 的 `mcpServers`）

- 內容：`cm-mcp-sync` 寫進 `~/.claude.json` 最上層的那組持久登記中，stdio 的伺服器（Claude Desktop 只收有 `command` 的條目；HTTP 的與只屬於某個資料夾的 local／project 伺服器不給；Linux 自己 user scope 已有同名的，和 `cm-mcp-sync` 一樣讓給它），每個 `{"command":"/usr/local/libexec/cm/cm-mcp","args":["connect","<伺服器 id>"]}`。
- 名稱：`cm-` 加上登記的名稱（`cm-host`、`cm-cm-pages`、`cm-<使用者的伺服器>`），和 `~/.claude.json` 的名稱不同。只有「`cm-` 開頭而且指令是 `cm-mcp connect`」的條目算我們的：只增刪這些；同名但不是我們的條目保留（`conflicts`），其他鍵與使用者的條目原樣保留，順序不變、我們的新條目接在後面。
- 寫入：Claude Desktop 還在執行（`/proc` 裡有這個使用者的 claude-desktop）時不寫；檔案不是 JSON 物件、`mcpServers` 不是物件、超過 4 MiB、是連結或不是一般檔案時原樣不動，只記 log；暫存檔寫完、`fsync` 後確認原檔沒被改過才 rename，保留原檔權限（新檔 0600、資料夾 0700）；內容沒變就不寫。沒有要加的而檔案不存在時不建立。
- 風險（研究 R4，待實測）：這些條目也會載入 Code 分頁，和 `~/.claude.json` 的同一個伺服器可能各開一條連線、工具以兩種名稱出現（`cm-host` 的不在預先核准內，會詢問）。Claude Desktop 啟動的連線沒有 `CLAUDE_CODE_SESSION_ID`，每段對話的連線上限退化成以它的 pid 計；cwd 不是專案資料夾。第三方模式讀的是 `~/.config/Claude-3p`，我們寫的條目不在那裡，所以 2026-12-22 的實測沒有測到這一項。

**由這台電腦打開檔案**：兩條路都到顯示程式，送 `ToHost::OpenPath { path, reveal }`；殼只接受位在這個帳號共用資料夾裡、存在的檔案或資料夾，換回這台電腦的路徑後以預設 App 打開，或在 Finder（選取該檔案，`NSWorkspace activateFileViewerSelectingURLs`）／檔案總管（`SHOpenFolderAndSelectItems`，等同 `explorer /select,`）顯示；需要使用者剛操作過、視窗在前景，並限速。規則見 `docs/security.md`〈2026-11-25 桌面版〉。網頁不在這台電腦上打開：`.html` 等網頁檔，以及預設 App 是瀏覽器的檔案（macOS 問 Launch Services，Windows 查登錄），都經 `browser.openFile` 開在帳號自己的 Chrome（`docs/browser.md`），開不了就只顯示；捷徑（`.webloc`、`.url`、`.lnk` 等）一律只顯示；其他檔案照舊用預設 App。

- 「打開方式」（Electron 的 `shell.openPath`）：Linux 的 `xdg-open <檔案或 file://>` 交給 `open-url` 與 `open.sock`；資料夾只顯示（`reveal`），檔案打開。
- 「在檔案管理器中顯示」（Code 分頁檔案連結的右鍵選單、☰ › Help › Troubleshooting › Show Logs in File Manager 等，都是 Electron 的 `shell.showItemInFolder`）不走 `xdg-open`（2026-11-25 在 6.28899.6／Electron 45.3.3 實測）：Electron 先看 portal（`org.freedesktop.portal.Desktop`）在不在，在就呼叫 `OpenURI.OpenDirectory`（傳檔案的 fd），portal 再呼叫 `org.freedesktop.FileManager1.ShowItems`（URI 是那個檔案）；portal 不在時 Electron 自己呼叫 `ShowItems`。Linux 裡沒有檔案管理器時，portal 改用 GTK 的「Open With…」視窗問要用哪個 Linux App 開上一層資料夾（顯示「No Apps available」），這就是之前「在檔案管理器中顯示」跳出 Linux 視窗的原因。
- 所以顯示程式在工作階段的 D-Bus 上取得 `org.freedesktop.FileManager1`（zbus；在 Claude Desktop 啟動前取得，因為 Electron 只判斷一次）：`ShowItems`、`ShowFolders`、`ShowItemProperties` 都當成「顯示」，每個項目都送 `reveal: true`（資料夾也不打開，和 `xdg-open` 一樣）。只收 `file://`（本機、不帶 `?` `#`，解開百分比編碼）、一次最多 8 個、每個不超過連結長度上限；之後和 `open.sock` 同一套檢查（存在、連結解開後仍在共用資料夾、乾淨的絕對路徑），共用同一個頻率上限（10 秒 5 次）。檢查在自己的執行緒做，D-Bus 呼叫一律立刻回成功：回錯誤會讓 portal 又跳出 Linux 的 App 選擇視窗。不在共用資料夾的項目（例如 Show Logs 存在 Linux 家目錄的 zip）只記一行拒絕原因，不打開任何東西。取不到名稱時記一行，工作階段照常。
- 端對端：`e2e desktop` 與單獨的 `e2e desktop-reveal` 直接呼叫 `ShowItems`／`ShowFolders`／`ShowItemProperties`（`gdbus`）、經 portal 的 `OpenDirectory`（python3-dbus 傳 fd），並從選單按 Show Logs in File Manager（先以 `~/.config/user-dirs.dirs` 把 Linux 的下載資料夾指到共用資料夾，檢查後刪掉）；都要收到 `reveal: true` 的 `open_path`，且沒有新的 Linux 視窗。

**選資料夾**：Claude Desktop 要使用者選資料夾時，不出現 Linux 的 GTK 視窗，而是在那個桌面版視窗裡落下我們自己畫的選擇器，見下方〈選資料夾〉。

**被監控席位**：照常開放；監控的 managed settings drop-in 加 `"parentSettingsBehavior": "merge"`（`monitor_hooks::settings`），否則 Code 分頁的 Claude Code 會丟掉 Claude Desktop 傳下來的限制。終端機沒登入時，桌面版登入的帳號就是席位；兩邊登入不同的帳號時每段對話各算各的，終端機登入的不在清單上時只回報桌面版的對話、帳號不算公司的（`desktopMonitored`）；聊天分頁不在回報範圍（都見 `docs/monitoring.md`〈桌面版〉）。公司管理過的帳號開桌面版時若 Linux 不在席位上，帳號列提醒登入公司帳號，否則公司的外掛不會安裝、它的檢查可能擋下桌面版；桌面版自己在席位上時不提醒。


**實測**（2026-12-22，Windows 測試電腦，Claude Desktop 19.39161.4、自帶 Claude Code 2.1.353、以 API 登入的第三方模式）：行程環境變數會傳進 Code 分頁的 CLI（R1），`cm-desktop` 外掛照常載入（R2），它的 `SessionStart` 與 `PreToolUse` hook 都寫在對話紀錄裡。`PreToolUse` 的 `allow` 會跳過 Claude Desktop 的權限卡片：`mcp__host__build_queue` 直接執行，同一個帳號的 CLI 不帶外掛時同一個工具因沒有授權被擋。打開已有的對話時，Claude Desktop 立刻以 `--resume` 啟動 Claude Code，`SessionStart` hook 不等第一則訊息就執行；為新對話預熱的行程帶 `--await-claim`，在被使用之前不執行（CLI 2.1.354 實測）。還沒實測：以 Claude 帳號登入的模式、Claude Desktop 同時帶著自己的外掛時、`CLAUDE_CODE_SHELL_PREFIX` 是否真的包住指令（它和 `CLAUDE_CODE_PLUGIN_DIRS` 走同一條路）。

### 選資料夾（擁有者 2026-11-25 決定）

Claude Desktop 以 Electron 的 `dialog.showOpenDialog`（`openDirectory`）要資料夾；Chromium 經 xdg-desktop-portal 的 `org.freedesktop.portal.FileChooser.OpenFile`（`directory: true`）交給後端。我們以 portal 公開的後端機制接手，不改 Claude Desktop：

- **Linux 端**：安裝時寫入 `/usr/share/xdg-desktop-portal/portals/claudemanager.portal`（`DBusName=org.freedesktop.impl.portal.desktop.claudemanager`、`Interfaces=org.freedesktop.impl.portal.FileChooser;`）與 `/usr/share/xdg-desktop-portal/claudemanager-portals.conf`（`[preferred]` 只設 `org.freedesktop.impl.portal.FileChooser=claudemanager`，其他介面照舊）。工作階段的 `XDG_CURRENT_DESKTOP=ClaudeManager`，所以只有桌面版的工作階段用到這份設定；使用者自己的 `~/.config/xdg-desktop-portal/portals.conf` 優先（xdg-desktop-portal 只讀第一份找到的設定）。兩個檔案和啟動腳本一樣在安裝的 files 階段以 root 寫入（暫存檔、0644、`mv`）；狀態檔多一行 `portal=`（兩個檔案的 sha256），舊的安裝沒有這一行，下次開啟會重跑 files 階段補上。
- 顯示程式在啟動 Claude Desktop 之前連上工作階段的 D-Bus（zbus），擁有上述名稱並在 `/org/freedesktop/portal/desktop` 提供 `org.freedesktop.impl.portal.FileChooser`：
  - `OpenFile` 帶 `directory: true` → `ToHost::ChooseFolders`；等 `ToGuest::Chosen`，確認每個資料夾在 Linux 裡存在（剛共用的掛載點最多等幾秒）後回 `uris`（`file://`）。等待中在 `handle` 提供 `org.freedesktop.impl.portal.Request`，`Close` → `ToHost::ChooseClosed`。
  - 取消一律在請求進來 500 毫秒之後才回：Claude Desktop 把 300 毫秒內就取消的對話框當成「選擇器沒出現」，會提議以 `--xdg-portal-required-version=99` 重開、改用 GTK 的選擇器。
  - 同時只有一個（第二個不問這台電腦，等 500 毫秒後回取消）；同時進行的呼叫最多 8 個。其他（選檔案、另存新檔）原樣轉給 `org.freedesktop.impl.portal.desktop.gtk`，照舊是 GTK 視窗，期間的 `Close` 轉給 GTK 同一路徑的 Request。
  - 選項逐一檢查型別，不對就當作沒給；標題與按鈕文字截到線路的上限，按鈕文字去掉 GTK 的底線快捷鍵記號；`current_folder` 必須是絕對、乾淨的 UTF-8 路徑。家目錄依 uid 讀 `/etc/passwd`，讀不到才用 `$HOME`；兩者都不可用時改交給 GTK。`multiple` 為 false 卻收到多個時只用第一個。
  - D-Bus 在 zbus 自己的執行緒上；和 Wayland 主迴圈之間以 `calloop::channel` 傳事件，回覆走 `futures` 的 oneshot；確認資料夾存在與列資料夾各在另一條執行緒。工作階段結束時，等待中的呼叫回 `(2, {})`。顯示程式因此大約多 1.6 MB（aarch64：1.83 → 3.41 MB）。
  - `ToGuest::ListFolders` 只在選擇器開著時回答，在另一條執行緒列出資料夾（只列資料夾、最多 4096 個）。
- **這台電腦（殼）**：`desktop/engine/chooser.rs` 決定在哪個視窗顯示（使用者正在用的、最後用的，或任何一個頁面在聽的視窗；不搶焦點，人不在時只請求注意），同時只一個、連續 3 次之後每 10 秒 1 次，其餘直接回取消；視窗關掉時取消；頁面重新載入時重送。`desktop/picker/` 是頁面的指令：列出這台電腦的常用位置與資料夾、帳號的共用資料夾、Linux 的資料夾，新增資料夾，系統的資料夾對話框，以及回答。
- **共用**：選到帳號還看不到的本機資料夾時，頁面的按鈕寫「共用並選擇」並說明會共用給這個帳號、Claude 可以讀寫；按下時殼以 `folder.add`（只給這個帳號）共用，再把路徑換成 Linux 裡的路徑（Mac 相同，Windows 是 `/mnt/cm-host/<磁碟代號>/…`）交給 Linux。資料夾在其他共用資料夾裡面或包含它們時，照 `folder.add` 的不重疊規則回錯誤，由頁面詢問改共用外層或取代。帳號執行中共用不必重開。
- 介面約定（殼 ↔ 頁面）：
  - 殼經 Channel 送 `{ type: 'picker', request, title, acceptLabel, multiple, language, platform }`、`{ type: 'picker_closed', request }`。
  - 頁面呼叫（都帶 `request`，不是這個視窗開著的選擇器就回 `not_found`）：`desktop_picker_places` → `{ account, start, computer, shared, linuxHome }`；`desktop_picker_list({ path })` → 本機資料夾的子資料夾（`sharing: 'shared' | 'none'`、`hidden`）；`desktop_picker_linux_list({ path })`；`desktop_picker_make_folder({ parent, name })`；`desktop_picker_browse()`（系統的資料夾對話框）；`desktop_picker_answer({ answer })`，`answer` 為 `{ kind: 'cancel' }`、`{ kind: 'host', paths, share, replace? }` 或 `{ kind: 'linux', paths }`。
  - 線路（`cm-desktop-wire` 的 `chooser.rs`，`VERSION` 3）：`ToHost::ChooseFolders { request, title, accept_label, multiple, current_folder, home }`、`ToHost::ChooseClosed { request }`、`ToHost::Folders { listing, path, entries, truncated, error }`、`ToGuest::Chosen { request, folders }`（空 = 取消）、`ToGuest::ListFolders { listing, path }`。
- 安全規則見 `docs/security.md`〈2026-11-25 桌面版的選資料夾〉。
- 實測（2026-11-25／26，拋棄式帳號）：Linux 端 `e2e desktop-chooser` 16 項；Mac 以真實 daemon 與開發版 App 走過共用並選擇（帳號執行中共用、不重開）、取代裡面的共用資料夾、Linux 頁與取消；Windows 測試電腦（簡體中文介面）走過共用並選擇（Linux 收到 `/mnt/cm-host/c/Users/…`，共用加回答約 4.5 秒）、Linux 頁、Esc 取消、系統的資料夾對話框開啟與關閉。WKWebView 裡雙擊打開資料夾的點擊會落在 `<html>`，所以只有點到變暗的背景才關閉選擇器。

### 對話清單（擁有者 2026-11-25 決定）

- 對話本身已經共用：桌面版 Code 分頁的 Claude Code 讀寫 `~/.claude/projects`，開著對話同步的帳號那裡就是對話庫（`docs/conversation-sync.md`），所以在桌面版開始的對話，App 的對話列表、終端機的 `/resume` 和這台電腦的 `claude --resume` 都看得到。
- 桌面版左側的清單是它自己的索引，只列它開始或匯入過的對話。它不會自己列出終端機、App 或其他帳號的對話；App 可以用 `claude://resume?session=<id>` 把一段對話交給它，它會自己加進清單並打開（〈在桌面版繼續〉）；一次全部匯入，官方的做法是 ☰ › Help › Troubleshooting › Import Claude Code CLI Sessions…（6.28899.6）：先掃描、跳出「Import N Claude Code sessions?」確認，略過已在清單裡的、刪除過的、以及還沒在桌面版信任（開過）的資料夾，需要已登入帳號／組織。之後有新的對話要再匯入一次。
- 擁有者選擇只用這個官方匯入，不替使用者按選單，也不改寫桌面版的內部資料：選單位置一變就會失效，內部格式也會隨桌面版更新而改。App 在桌面版執行中時，帳號列下方顯示一則可關閉的說明（`AccountDesktopTip`），寫出上面的選單路徑；關掉一次後所有帳號都不再顯示（`uiPreferences.desktopListTipDismissed`）。選單名稱照桌面版 Linux 版的英文原文。

### 在桌面版繼續（2026-12-22）

對話列表的「⋯」與右鍵選單有「在桌面版繼續」：把一段對話交給這個帳號的桌面版，由它接著聊。App 這邊在 `features/continueInDesktop`，背景服務是 `conversations.continueInDesktop`（`conversations/in_desktop.rs`，參數與錯誤見 `docs/protocol.md`）。

- **怎麼交。** 桌面版自己的連結 `claude://resume?session=<id>`（只有這一個參數，id 是完整的 UUID），經 `desktop.open` 串流的 `desktopOpenUri` 送到執行中的 Claude Desktop（見〈Google／公司帳號登入的回程〉）。它把這段對話加進自己的清單並打開；清單裡已經有的直接打開，所以「回到桌面版」就是再交一次。
- **先結束這邊，再交過去。** Claude Desktop 只擋正在回覆的對話（等 5 秒，還沒完就拒絕）；閒著的對話不論誰開著它都接，兩個 Claude Code 就會寫同一份紀錄（2026-12-22 在 Windows 測試電腦、Claude Desktop 19.39161.4 實測）。所以背景服務先結束這個帳號的 Linux 裡開著它的程式：App 的分頁、手機開的、終端機裡的 `claude`；桌面版自己的除外（不能用 `conversation.py stop`，它連桌面版的一起結束，所以另有 `release`）。再查一次確認都結束了才交，結束不了就不交。從交過去開始，到桌面版自己的 Claude Code 登記為止，這裡誰要接續同一段都回 `conversation_in_use`（`place: desktop`），「開在哪裡」也答桌面版，分岔不受影響：桌面版先說它打開了，之後才啟動自己的 Claude Code（實測約 5 秒後才登記），這幾秒 Linux 裡還查不到它。所以答了 `opened` 之後照樣佔著，直到看見它登記，桌面版關掉或滿 15 秒也放開。這台電腦自己的 Claude Code 與其他帳號開著的，一律不替它們結束，請使用者到那裡結束。
- **誰可以過去。** 只有使用者自己的對話：協作的、只在背景跑過的（`isHeadless`）、只在 Linux 裡的（`isLinuxOnly`）沒有這一項。插件開的對話，它的 `claude` 只能讀，直到結束都一樣，誰接手都不變（`chat/plugin_chats.rs`）；桌面版會用一般的權限接著跑，所以在它結束以前這一項停用，寫「等插件結束它以後才能過去」。協作的與插件的，背景服務自己也擋（`invalid_request`，`reason: crew`／`plugin`）。這台電腦顯示不了桌面版時（`isSupported` 為 false）沒有這一項，手機也沒有；帳號現在開不了桌面版時停用並寫原因，和帳號列的「桌面版」按鈕同一套條件。不看有沒有登入：以 API 登入的桌面版一樣能打開。
- **還在忙的先問。** 正在回覆、在等使用者回答、有背景任務，或剛打開、`claude` 還沒接上而有訊息等著送時，App 問要怎麼辦（`MoveDialog`）：「等它做完再過去」（預設）、「現在停下，馬上過去」、取消，並寫出現在停下會斷掉什麼。選了等，對話卡片下方有一條說明（`MoveStrip`）寫著在等什麼，隨時可以「現在就過去」或取消；排隊的訊息會先送完。等的時候把這段對話刪掉，就不再等了。App 看得到它在忙時每秒看一次；看到的可能是舊的（離開這個帳號的頁面後，背景任務的數字就不再更新），所以不管看到什麼，每 20 秒都問一次背景服務。等的時候帳號被停掉就不過去了，只說帳號沒在執行，不會又把它開起來。停下的話，排隊的訊息留在這裡，回到這裡繼續時才送；因額度用完先留著的，繼續後還要再按［立即送出］。同意停下只算數一分鐘：桌面版要先安裝時，可能幾分鐘後才輪到交接，那時在忙的也許已經是新的一輪；過了一分鐘還在忙就不直接切斷，改在那一條說明裡等它做完，旁邊照樣有「現在就過去」和取消（不再跳對話框，免得蓋掉使用者這時正開著的別的對話框）。背景服務不靠 App 的判斷：沒帶 `stop` 時自己查過，還在忙就回 `conversation_in_use`（`place: linux`）。
- **桌面版沒開就先開。** 所有會拒絕的理由都先查過、什麼都還沒結束，最後才看桌面版有沒有開（`not_found`，`app: claude`）。App 這時照「桌面版」按鈕的同一條路打開它（帳號沒開先開機，沒安裝先安裝，被另一個 Claude Manager 開著先問），視窗出現後再交一次；上一個還在結束就每 1.5 秒再試，最多 30 秒。這裡不跳「同時開」的提醒：使用者剛自己選了要過去，這邊的那段也會先結束。
- **怎麼知道它有沒有接。** Claude Desktop 只在自己的視窗裡說打不開。背景服務讀它的紀錄檔（`~/.config/Claude*/logs/main.log`）在交過去之後多出來的部分，只找它說「接起這段對話」的那幾句，不記也不傳別的內容（`in_desktop/answer.py`，字句依 19.39161）；同時看它有沒有為這段對話啟動 Claude Code（登記，和〈使用中〉同一份）。哪一個先看到就算數，最多等 40 秒。紀錄檔讀不到或字句改了，仍然看得到它啟動的 Claude Code。

  | `answer` | 意思 | 有沒有［重試］ |
  |---|---|---|
  | `opened` | 已經打開 | |
  | `notSignedIn` | 桌面版問不到自己登入的是誰，多半是連不上網路，也可能還沒登入（`network`；依它的程式碼，還沒有實測） | 有 |
  | `signInExpired` | 桌面版要使用者先登入（`auth_expired`；依它的程式碼，登出後與從沒登入過都是這一種，還沒有實測） | 有 |
  | `refused` | 桌面版現在的登入不能接這段（對話屬於別的組織或供應商） | 有 |
  | `noRecord` | 桌面版找不到這段對話的紀錄 | |
  | `atWork` | 桌面版說它在別處還在忙 | 有 |
  | `declined` | 桌面版問使用者要不要接，使用者說不要 | |
  | `failed` | 其他原因打不開 | 有 |
  | `closed` | 還沒回答就關掉了（剛按了結束時交過去的也是） | 有，會重新打開桌面版 |
  | `silent` | 40 秒沒有動靜：可能在等使用者回答問題，也可能已經打開 | |

  沒過去時，原因寫在對話卡片下方那一條；那個帳號不在畫面上時用通知。對話留在這裡，可以照常接續。
- **過去以後。** 那段對話的 host 標成 `endedBy: claude_desktop`，分頁改為「這段對話正在桌面版繼續」（`HandedOverState`）：「回到桌面版」與「在這裡繼續」；桌面版關掉後改寫「這段對話去了桌面版」，預設換成「在這裡繼續」。桌面版放下以後由手機接著聊時，改寫「這段對話正在手機上繼續」，預設同樣是「在這裡繼續」，按了直接接上手機正在用的那個 `claude`；手機那段從 `chatHost.list` 認：`record` 是 `{"madeFor":"phone"}`、同一個 session。手機那邊結束以後改寫「這段對話後來去了手機上」，桌面版開著也不說它還在那裡；背景服務只說得出現在在跑的，所以由視窗自己記著（`phoneSince.ts`，存在這個視窗的 localStorage，最多 100 段），再交給桌面版時清掉。重開 App 後分頁照樣這麼說；背景服務重新啟動過（App 更新、電腦重開）就不再這麼說，當成一般結束的對話，接續時背景服務照樣會查桌面版是不是開著它。「在這裡繼續」和從列表接續走同一條路：帳號在執行就先問背景服務它開在哪裡，桌面版（由另一個 Claude Manager 顯示的也算）還開著它時，先問要分岔還是在這裡也繼續（`docs/conversation-sync.md`〈使用中〉）；已經過去的對話，4 秒內問不出來或問的時候出錯也照樣先問，不當成沒開。剛過去的十幾秒裡選了在這裡也繼續會被擋下（桌面版的 Claude Code 還沒登記完），這時說「桌面版正在接手這段對話，請等幾秒，再重試一次」。會在這裡啟動它的其他入口也一樣先問：沒能開始的分頁按「重試」、登入面板在登入好了以後自動開始、worktree 清單的「接回對話」。登入面板是自己開始的，沒有人按下什麼，所以那裡 4 秒內問不出來時，沒去過桌面版的對話也先問，標題寫「還不能確定這段對話有沒有開在別處」。以後新加的入口也漏不掉：背景服務在 `chat.start` 接續對話時自己再查一次，看得到這段對話的帳號有桌面版開著它，或一時問不出來，就什麼都不啟動（`conversation_in_use`，`place: openInDesktop`，問不出來時另帶 `unsure`，`docs/daemon-chat/stage2.md`〈一段對話一個程序〉）；分頁還在畫面上時，App 接著跳出同一個詢問，選了在這裡也繼續才帶 `resume.takeOver` 再開一次。沒能開始、或停在登入面板的分頁，多半沒有 host 會說它去了桌面版，交過去以後由視窗自己標。在這裡接起來以後，對話裡留一行說明中間去過桌面版。在列表點這一列只切到分頁，不會自己接續。手機在桌面版開著它的時候送訊息，回「使用中」（`busy{inUse}`），訊息留在手機；桌面版放下它以後才接得起來。
- **預覽。** 瀏覽器預覽可以走完整個流程；網址加 `?continueInDesktop=<answer>` 看各種沒過去的樣子。

## 啟動時選擇與建議二選一（擁有者 2026-11-26 決定）

同一個帳號同時開桌面版與終端機版（App 裡的對話與終端機分頁）會讓沙箱多用一份記憶體與 CPU，所以 App 建議一次用一邊，但從不替使用者關掉任何一邊。程式在 `features/accounts/startChoice`。

- **按下啟動時選擇**：使用者在 App 裡按「啟動」（帳號列、各處的帳號選單、工作區工具列與 ⌥⌘R、帳號錯誤提示的「再啟動一次」），帳號（以按下當時的狀態為準）沒在執行時跳出兩張卡片（`StartChoiceSheet`）：桌面版、終端機版（預設選終端機版）。方向鍵切換、Return 啟動、Esc 取消。選桌面版就開桌面版（它會順便開機）；選終端機版就開機並切到帳號的工作區，不自動新增對話。勾「記住這個帳號的選擇」後下次不再問，帳號設定 › 一般 › Claude 的「啟動時使用」可改回每次詢問。
- **不問的啟動**：重新啟動、開對話時順便開機、對話或 Shell 自己錯誤提示裡的「再啟動一次」、協作任務、`cm start`／`claudeN`、個性化頁的「啟動沙箱」，照舊直接開機。記住桌面版而 App 裡還有在執行的分頁時，照樣先問（下方的提醒）。這台電腦顯示不了桌面版時（`isSupported` 為 false）按啟動也只開機。桌面版卡片的可否與帳號列的桌面版按鈕相同（`desktopIsDisabled`），不能用時寫出原因（方向鍵會跳過它，所以這個原因也是整組卡片的說明）；公司席位顯示「請用這個帳號登入」。
- **桌面版使用中的工作區**：帳號的桌面版正在準備或已開啟、App 裡又沒有分頁時，空白的工作區改成「正在使用桌面版」：「回到桌面版」把視窗帶到前面，「改用終端機版」先問，再換回一般的空白工作區。桌面版沒能開啟時，工作區寫出原因並可重試。
- **同時開的提醒**（`BothSidesDialog`，可勾「這個帳號不再提醒」，帳號設定可再打開）：桌面版開著時開第一個對話或 Shell（＋選單、⌘T、側欄、接續對話）；App 裡還有在執行的分頁時開桌面版。往終端機版的兩種提醒（開對話或 Shell、「改用終端機版」）由上而下是「先關掉桌面版／關掉桌面版，改用終端機版」（預設，`desktop_close`，關的這幾秒按鈕轉圈、Esc 不關對話框，失敗時寫出原因、可再試；更新前開的舊小程式看不懂 `close`，會斷線但留著視窗，這時說明從 Dock 圖示結束它）、「仍要同時開」、「取消」。選了「仍要同時開」後，這個帳號在這個桌面版關掉或失敗之前，工作區不再顯示「正在使用桌面版」，⌘T、＋選單、側欄開分頁也不再問（只記在這個視窗）；開桌面版的提醒只有「仍要開桌面版」與「取消」，從不關掉對話。終端機登入的提醒（公司席位、登入已結束）打開終端機時不再提醒。
- **一次性的小提示**：第一次經過選擇後（只有這時，自己按「桌面版」不算），工作區空白處說明為什麼一次用一邊比較順，關掉後不再出現。
- 偏好都是介面偏好（`app/uiPreferences.ts` 的 `startWith`、`bothSidesReminderOff`、`oneSideTipDismissed`），不經 daemon。

## 帳號停止時（擁有者 2026-11-26 決定）

- 正常停止（停止、重新啟動、刪除、daemon 結束；桌面版開著算活動，不會閒置停止）先結束這台 Linux 上開著的桌面版，再要 Linux 關機：cm-instance 的 `Machine::shut_down` 對每個以 `open_desktop_session` 開的工作階段送 stdin 的結束（和關掉視窗相同），顯示程式照〈daemon → Linux〉先 SIGTERM Claude Desktop 的主程序、再收其餘的、5 秒後 SIGKILL 剩下的、刪掉工作資料夾後結束，工作階段以結束碼 0 結束。Google Chrome 先收 SIGINT（等同選單的「結束」：寫入 Cookie、保留視窗供下次還原），5 秒內沒結束才照上面的 SIGTERM、5 秒、SIGKILL（`cm-desktop-display` 的 `stopping.rs`）；直接 SIGTERM 會被 Chrome 當成關機，最後約 30 秒寫入的 Cookie 會遺失（實機測過）。最多等 15 秒（`desktop/ending.rs` 的 `DESKTOP_END_LIMIT`），等不到也照樣關機（記 warning）；等待中 Linux 自己結束了就不再等，連線已斷時直接跳過。強制停止不等；等待中來了強制停止（App 的強制停止、`cm stop --force`、帳號或 daemon 的期限到了）也立刻中斷：`instance.stop` 帶 force 時，在等帳號的更新鎖與 actor 之前，就先取消 actor 正在跑的那次停止的期限（`InstanceHandle::force_running_stop`、`instance/running_stop.rs`），不必排在那次正常停止後面。
- 原因（2026-11-26 調查）：以前桌面版開著時直接 `systemctl poweroff`，systemd 同時 SIGTERM（與 SIGHUP）顯示程式和 Claude Desktop。顯示程式立刻結束，Claude Desktop 的 Wayland 連線跟著斷掉，它自己的結束程序被截斷：Claude Desktop（6.28899.6）收到 SIGTERM 時先藏起視窗、跑 `onQuitCleanup`（存資料、送出事件、停掉 Code 分頁的工作階段與 MCP，整體上限 75 秒），之後才真的結束。Mac 測試帳號停止時，`~/.config/Claude*/logs/main.log` 只有 `received signal 'SIGTERM'`，沒有 `readyForQuit`；Windows 測試電腦的紀錄裡也有三次這樣被截斷（看不出每次是怎麼停的），關掉視窗的幾次則都有 `readyForQuit`。它或它啟動的程式沒有馬上結束時，systemd 預設會等 90 秒，daemon 的 15 秒期限一到就強制停止 VM（使用者在 Windows 上的紀錄）。現在 Claude Desktop 在 Wayland 還在時完成自己的結束，Linux 關機時已經沒有它的程序，它的畫面串流也停了，不會拖慢關機要求。
- 時間：daemon 的正常停止期限（15 秒）在桌面版開著時多 10 秒（`InstanceRuntime::extra_stop_time`，帳號的 actor 與 daemon 結束時的 `shutdown_all` 都會加上）。每個帳號的期限各自計算（`force` 的子 token）：沒開桌面版、停得慢的帳號到 15 秒只強制它自己，不會截斷桌面版那個帳號多出的 10 秒。之後強制停止最多再 5 秒，所以帳號最慢約 30 秒停好；等 daemon 停止的用戶端（App 結束與更新、替換 daemon）因此等到 45 秒，從外部停止不回應的 daemon 時 40 秒後才 SIGKILL。Mac 實測：桌面版開著時停止要 4.3–6.3 秒（Claude Desktop 在 SIGTERM 後約 2 秒 `readyForQuit`，整個工作階段 3.0–5.0 秒結束，再關機 1.2 秒），桌面版關著時照舊約 1.3 秒。
- 實測：`e2e desktop-stop` 照 daemon 的方式開工作階段，停止期間這個測試仍照常收畫面，下次開機時檢查 Claude Desktop 的 main.log 有 `readyForQuit`、journal 有完整的關機紀錄。`tests/lifecycle/desktop_stop.rs` 以假的 guest 檢查順序、上限、強制停止、停止開始後才開好的工作階段與等待中 Linux 結束；cm-daemon 的 `instance/stop_tests.rs` 以模擬帳號檢查各帳號各自的期限與從外部強制停止。

## 順暢度統計

殼替每個桌面版視窗（含它的 popup）邊收畫面邊計數，不開計時器，視窗沒有畫面時什麼都不做（`desktop/frame_stats/`）。每個視窗在活動滿 30 秒（期間連續作畫至少 1 秒）、閒著也滿 10 分鐘、視窗關閉、工作階段結束或 App 結束時，寫一行 INFO 到 App 的 log（Windows 與開發版是 `gui.log`，Mac 的小程式是 `desktop-<帳號>.log`），然後重新計數：

```
desktop frame stats window=1 secs=30 frames=1843 busy=29.8s fps=61.4 kib=212 mpx=1.21 size=2400x1600@2 late=12 superseded=3 inputs=37 unanswered=0 gap=16.4/24.3 turn=8.1/12.0 shell=0.3/0.9 page=2.2/3.5 work=1.5/2.4 paint=7.9/15.2 drawn=11.3/19.8 input=24.1/41.0
```

- 只有次數、大小與時間；沒有標題、內容、帳號或路徑。時間都是毫秒的中位數／第 95 百分位（以每個八度 16 格的直方圖計，誤差 ≤3%；沒有樣本寫 `-`）。
- `window`：Linux 的視窗編號；`secs`：這段的長度；`frames`、`kib`（每張壓縮後）、`mpx`（每張變動的百萬像素）、`size`（最後一張的 buffer 與倍率，Windows 的 125% 寫成 `@1.25`，最多兩位小數）。
- 連續作畫：同一個 surface 兩張畫面間隔不到 250 毫秒算同一段；`busy` 是這些間隔的總和，`fps` = 間隔數 ÷ `busy`，`gap` 是間隔，`late` 是超過 33 毫秒（60 Hz 的兩格）的間隔數。
- `turn`：這台電腦回 `frame_done` 到它讓出的位子來了下一張（只算 250 毫秒內的；兩張同時在路上時是隔一張的那張，回覆與畫面都依序號配對）：Linux 的 App 畫下一張、顯示程式合成與壓縮、兩個方向的傳輸（daemon、SSH、虛擬機網路）。顯示程式的畫面沒有帶自己的時間，所以這段拆不開；要拆開時用下方〈效能量測〉的 `DESKTOP_DISPLAY_TIMING`。
- `shell`：畫面完整到達殼，到交給頁面的 Channel；`page`：交給 Channel 到頁面回覆（Tauri 傳遞、解壓、上傳材質、回覆的 IPC）；`work`：頁面自己量的解壓與上傳（`page` − `work` ≈ 兩個方向的 IPC）。
- `paint`：頁面回覆後到真的畫上（下一個動畫影格；視窗被遮住時最多等 100 毫秒的備援計時器），頁面在同一個 surface 的下一次回覆時才告訴殼；`superseded`：下一張先到、上一張沒單獨畫過的次數。`drawn` = 到達殼到畫上（`shell` + `page` + `paint`，多算了回覆那一趟 IPC）。頁面同時說是哪一張（序號），殼依序號配對，兩個回覆在路上交錯也不會配錯；頁面的時間讀不懂就略過，畫面照樣回覆。
- `input`：按鍵、按下、輸入法送出的文字或捲動，到那個視窗下一張畫上；`inputs` 是樣本數。換下的畫面所帶的輸入交給下一張；一秒內沒有畫面跟上的輸入不配對，記在 `unanswered`。
- 回報問題時，daemon 從 `gui*.log` 與 `desktop-*.log`（各取最後 2 MiB，跟其他附件一樣不跟連結、不開 FIFO）只取殼寫的那種格式的行（時間＋` INFO claude_manager::desktop::frame_stats: desktop frame stats `＋只含殼寫的那 20 個鍵、值只用數字與 `.` `/` `x` `@` `s` `-` 的 `key=value`），依每行自己的時間取最近 7 天中最新的 40 行，接在 `diagnostics.txt`（診斷資訊）後面的「desktop frame stats (newest last)」底下（`feedback/desktop_frames.rs`），所以沒附 log、或 Mac 小程式的 log 本來就不附時也帶得到；照樣經過遮罩。頁面自己寫進 log 的文字不會被當成統計。上面的範例行有兩邊的測試對照：殼寫出的鍵與它一致，daemon 的過濾收得下它，而且 daemon 認得的鍵正是它的鍵。
- `performance.now()` 的精度有限（WebKit 約 1 毫秒），小畫面的 `work`、`paint` 只到這個精度。

## 效能量測

- 顯示程式：環境變數 `DESKTOP_DISPLAY_TIMING=<檔案>` 時逐行記下每張畫面的 shm 複製、合成、LZ4、寫出、`frame_done` 與輸入抵達的時間（只有種類、大小與時間，不含內容；`commit` 行的 `shared=1` 表示這次 commit 時還有畫面在等或在壓縮、握著這個 surface 的像素，得先整份複製，`shared_total` 是這個工作階段的累計）；`DESKTOP_DISPLAY_REFRESH_MHZ` 改告訴 Linux 應用程式的螢幕更新率（預設 60000）。兩者都只給量測用，daemon 不設。`send` 行由寫出的執行緒在壓縮完、寫出前記下。合成與壓縮在同幾個執行緒上一起做，`send` 行的 `compose_us`（含主執行緒收集各層的時間）與 `wrote` 行的 `encode_us` 是這段時間依各執行緒花在兩者的時間比例分開，兩者相加仍是整段；`send` 行另記 `pack_us`（整段）、`bands`、`threads`、`prepare_busy_us` 與 `lz4_busy_us`（各執行緒花的實際時間加總，不是 CPU 時間）、`busy_max_us`（最久的一個執行緒）、`late_start_us`（最晚開始的執行緒晚了多久）、`join_us`（接回一個區塊）與 `wait_us`（在寫出佇列裡等了多久）。
- `e2e desktop-perf`（拋棄式 Linux）：先量 exec channel 的一來一回與大量傳輸，再以 Claude Desktop 自己的 Electron 開長對話替身頁（`examples/e2e/desktop/perf_app/`），每個縮放倍率量閒置、打字、動畫與觸控板捲動、串流回覆、調整大小；這一端收到畫面立即回 `frame_done`、不解碼，所以不含這台電腦畫圖的時間。結果在報告與 `$CM_HOME/desktop/perf/`（逐張 CSV、Linux 端記錄、擷取的畫面）。`E2E_PERF_SCALES`（預設 `2,1`；整數照 Mac 送、只有整數倍率，有小數點的如 `1.25` 照 Windows 送精確倍率；每個倍率另存 Claude 視窗的 PNG 並核對畫面大小；有一項不是 1 到 4 的倍率，例如把 1.25 寫成 `1,25`，就在開始前報錯）、`E2E_PERF_REFRESH_MHZ`、`E2E_PERF_IN_FLIGHT`（1 或 2，預設 2，用同一支顯示程式比較）、`E2E_PERF_PAGE_MS`（當成有一個頁面每張畫面要畫這麼久、一張畫完才畫下一張，畫完才回 `frame_done`；預設 0，收到就回）、`E2E_PERF_ACK_DELAY_MS`（每個回應再晚這麼久，各張重疊，像很長的回程）、`E2E_PERF_ONLY=transport`、`E2E_PERF_BURSTS`、`E2E_PERF_SPLIT`（以對時拆成去程／Linux／回程）、`E2E_PERF_SPIN`。
- `e2e desktop-scale`（拋棄式 Linux，Claude Desktop 已裝好）：照 Windows 125% 送精確倍率（2000×1250 像素的螢幕，邏輯 1600×1000），核對 Claude 與替身頁的畫面大小、頁面看到的 `devicePixelRatio`、點擊落在頁面的哪一點（扣掉替身頁的選單列，即頁面比視窗矮的部分；每次點擊前先清掉頁面標題，1.25 與 2 倍點在不同位置，上一次的結果不會被當成這一次的）；再把倍率改成 2（螢幕像素不變，邏輯 1000×625）、替身頁照樣最大化，比較改倍率後的畫面與真正 resize 一次後的畫面，並在 2 倍下再點一次。先跑對照輪（`DESKTOP_DISPLAY_RESCALE_RESIZE=0`，沒有隱藏 resize）：替身頁必須停在舊倍率才算過，Chromium 自己修好時這項失敗並寫明；再跑有隱藏 resize 的一輪：改倍率後的畫面必須與真正 resize 後的逐像素相同，不容許任何差異，不同的像素存成紅色的 `page-2-diff-*.png`；最後把兩輪並列下結論。PNG 在 `$CM_HOME/desktop/scale/`。文字清不清楚沒有自動判斷：自動檢查的是畫面照 1.25 倍的大小與 `scale_120` 送來、頁面的 `devicePixelRatio` 是 1.25，以及頁面逐像素畫上（`renderer.ts` 的測試），清楚與否看 PNG。2026-12-08（Claude Desktop 18.35363.2）：22 項全過。1.25 倍下 Claude 的畫面 1515×1028（邏輯 1212×822）、替身頁 1500×1000、最大化 2000×1250；點擊在 1.25 與 2 倍都落在送出的邏輯座標（頁面收到 333,194 與 401,235，即扣掉 28 點的選單列）。改成 2 後，Claude 的視窗（像素大小跟著變）自己照 2 重畫；對照輪的替身頁停在 1250×782（舊倍率 1.25），有隱藏 resize 的一輪約 1 秒後是 2000×1250（resize 本身 57 毫秒、藏起 2 張），與真正 resize 後的畫面 2,500,000 個像素無一不同。
- 2026-11-26 的量測與選項見 side notes `desktop-frame-performance.md`。
- 2026-12-08 倍率 2 對 1.25（`E2E_PERF_SCALES=2,1.25`，替身頁邏輯 1200×800，Claude Desktop 18.35363.2，中位數）：每張變動的像素是 2 倍時的 39%，即 (1.25/2)²（動畫捲動 3.10 → 1.21 百萬像素）；每張壓縮後 KiB 約 56–63%（動畫捲動 389 → 220、觸控板捲動 364 → 210、串流 37 → 23、打字 6.6 → 3.9、調整大小 418 → 242）；QEMU 與這一端的 CPU 約減半（動畫捲動 109% → 56%、52% → 25%）。`frame_done` 到下一張（`turn`）在誤差內（動畫捲動 13.7 → 15.9 毫秒、觸控板 16.7 → 16.8、打字 71.9 → 71.3）。動畫捲動每秒 70.8 → 65.1 張、觸控板 52.1 → 47.0，頁面自己量的 rAF 也是 70.9 → 65.3：Chromium 在 1.25 倍畫得較慢（App 畫圖中位數 7.8 → 12.1 毫秒），不是傳輸；只量了一次。調整大小 17.0 → 21.7 張/秒。
- 2026-11-27 兩張同時在路上（同一支顯示程式，`E2E_PERF_IN_FLIGHT=1` 對 `2`，2×）：調整大小每秒張數約加倍（4 vCPU 12 → 22、1 vCPU 加 3 ms 頁面 6 → 11）；觸控板捲動在一來一回長的時候大幅改善（1 vCPU 加 3 ms 頁面 42 → 73 張/秒、2 vCPU 51 → 58）；其他捲動在誤差內（±5%）；打字的按鍵到畫面不變。這一端收到畫面就回時，Chromium 自己的節奏（約 60–75 張/秒）才是上限。

## 尚未做

系統通知、麥克風與攝影機、Cowork（帳號的 Linux 沒有巢狀虛擬化）。接手開在別的 App 裡的桌面版，那邊的顯示程式是舊的時要等它的寬限；daemon 若加一個結束指定串流的請求，就能讓那邊的工作階段立刻道別（舊 daemon 仍走上面的做法）。
