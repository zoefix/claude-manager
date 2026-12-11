# 語音輸入

狀態：設計（2026-12-10），開發中。daemon 與協定的部分已實作（見〈daemon 的實作〉），尚未以真實服務驗證。

在任何 App 的任何輸入框按快捷鍵說話，放開（或再按一次）後，語音先轉成文字，再由語言模型潤色成整理好的程式設計提示詞，填到游標處。Claude Manager 自己的對話輸入框旁邊另有麥克風按鈕。參考 OpenLess 的做法，但不用它的程式碼與提示詞（它是 AGPL-3.0，我們是 Apache-2.0）：全部自己寫。

## 專案負責人的決定（2026-12-10）

| 項目 | 決定 |
|---|---|
| 範圍 | 精簡版：一個語音辨識服務、一個潤色服務；Mac 與 Windows |
| 語音辨識 | 火山引擎（豆包大模型串流語音辨識），邊說邊送 |
| 潤色 | OpenAI 相容（chat completions）與 Anthropic（Messages）兩種協定都要完整支援 |
| 快捷鍵 | 全域；單一按鍵（例如右 Option）與組合鍵都支援；按一下切換、按住說話自動判斷 |
| 設定 | 提示詞、風格、服務、快捷鍵等幾乎全部可以自訂 |
| 送出 | 只填入，不自動送出 |
| 入口 | 全域快捷鍵，加上對話輸入框旁的麥克風按鈕 |

## 架構

```
App 程序（cm-desktop）                                     daemon（cm-daemon）
 快捷鍵 ─▶ 錄音（16 kHz 單聲道 PCM16）─ voice.audio ───▶ 火山引擎 WebSocket（串流辨識）
   │                                                       │ voice.partial 事件（即時文字）
   │        ◀── voice.finish 回傳 {transcript, text} ──── 潤色：OpenAI 或 Anthropic（串流）
   ▼
 填入：自己的輸入框 → 直接寫進草稿；其他 App → 剪貼簿 + 模擬貼上，之後還原剪貼簿
 膠囊：不搶焦點的浮動小窗，顯示錄音／辨識／潤色狀態與即時文字
```

- **App 程序**（`apps/desktop/src-tauri/src/voice/`）：快捷鍵、錄音、填入、膠囊。這些需要視窗工作階段、麥克風與「輔助使用」權限，權限屬於 App 本身，不能放在 daemon。
- **daemon**（`crates/cm-daemon/src/voice/`）：辨識與潤色的網路呼叫、提示詞組合。API 金鑰只存在系統鑰匙圈，只有 daemon 讀，任何方法都不回傳金鑰。
- 輔助程式模式（`Contents/Helpers/*.app`）不啟動任何語音功能。

## 流程

1. 按下快捷鍵：記下目標（最前面的 App 與視窗；若是我們自己的視窗而且對話輸入框有焦點，記下那個分頁），立刻開始錄音（先存在記憶體）。
2. `voice.start` 讓 daemon 先連上火山引擎，錄音每 100–200 ms 以 `voice.audio` 送出一段；daemon 收到的中間結果以 `voice.partial` 事件推給 App，膠囊顯示。
3. 結束（見〈快捷鍵〉）：`voice.finish`；daemon 送出最後一包、等最終結果，再依目前的風格潤色（「原文」風格不潤色），回傳 `{transcript, text}`。
4. 填入：
   - 目標是自己的輸入框：插在游標處（不經剪貼簿），不送出。
   - 其他 App：最前面的 App 已經換掉時先叫回目標；叫不回、遇到「安全輸入」（密碼欄位）或貼上失敗時不貼，膠囊改成卡片顯示全文與「複製」。
   - 貼上：保存剪貼簿 → 寫入結果（純文字加上我們的標記）→ 模擬 Cmd+V／Ctrl+V → 約 750 ms 後，若剪貼簿還是我們寫的那一份就還原。做法比照 OpenLess，見〈填入其他 App〉。
5. 錄音或處理中按 Esc：取消，什麼都不填。

潤色失敗（逾時、服務錯誤）時填入辨識原文，膠囊提示「未潤色」。辨識失敗則不填，提示原因。

## 快捷鍵

- 設定值是「單一按鍵」或「組合鍵」。單一按鍵可選左右 Option／Command／Control／Shift、Fn（Mac）、右 Alt／右 Ctrl（Windows）或任一非修飾鍵（例如 F13）；組合鍵是一或多個修飾鍵加一個一般按鍵。預設：Mac 右 Option，Windows 右 Ctrl。
- 模式：`auto`（預設）、`toggle`、`hold`。`auto`：按下就開始錄；按住超過 300 ms 後放開＝結束（按住說話），不到 300 ms 放開＝切換，錄到下一次按下。
- 單一修飾鍵：按住期間按了其他鍵，視為一般的組合輸入（例如 Option+字母），這次作廢、丟掉已錄的聲音，不吞任何按鍵。
- 組合鍵：觸發的按鍵事件被吞掉，不送進目前的 App。
- 防彈跳 200 ms；一次結束後 400 ms 內的按下忽略。
- 實作：Mac 用主動的 `CGEventTap`（session 層，專屬執行緒跑 run loop；被系統停用時重新啟用並清掉按住狀態），需要「輔助使用」權限；Windows 用 `WH_KEYBOARD_LL`（專屬執行緒的訊息迴圈，處理要快，否則系統會拿掉 hook）。
- 「輔助使用」權限只在使用者開啟語音輸入或按「授權」時才請求，App 啟動時不請求。

## 錄音

- `cpal`，在一條專屬執行緒建立、使用、釋放串流（Windows 的 WASAPI 物件不能跨執行緒釋放）。裝置原生格式 → 單聲道 → 16 kHz → PCM16 LE。
- 上限 10 分鐘；開始後 3 秒內沒有任何音訊資料就報「麥克風沒有聲音」。
- Mac：`Info.plist` 的 `NSMicrophoneUsageDescription`，主程式簽章加 `com.apple.security.device.audio-input` entitlement（hardened runtime 沒有它連授權視窗都不會出現）；狀態以 `AVCaptureDevice` 查詢與請求。Windows：讀不到裝置或被系統隱私設定擋下時分別提示。
- 音量（RMS）每 50 ms 一次給膠囊畫波形。錄音內容不存檔。
- 錄音期間把其他聲音靜音（`muteWhileRecording`），見〈錄音時靜音〉。

## 填入其他 App

專案負責人用語音輸入貼進微信後，微信帳號馬上被風控限制；他長期用 OpenLess 貼進微信沒有這個問題。決定（2026-12-11）：貼上的機制比照 OpenLess。只讀 OpenLess 的原始碼了解它呼叫哪些 API、帶什麼參數、順序與時間（它是 AGPL-3.0），程式全部自己寫。

### Mac 的做法

1. 目標 App 已經不在最前面時叫回它：`NSRunningApplication activateWithOptions:`（所有視窗＋忽略其他 App），再以 AX 設 `AXFrontmost`、對視窗設 `AXMain` 並 `AXRaise`；每 60 ms 一次、最多 8 次，到了最前面就停，8 次都不行就不貼（卡片）。還在最前面時什麼都不做（平常在微信裡說話就是這種情況）。
2. 沒有「輔助使用」權限，或「安全輸入」開著（密碼欄位）時不貼，改成卡片。
3. 保存剪貼簿（所有項目、所有型別；密碼管理工具的內容與別台裝置來的通用剪貼簿不存，見〈App 端的實作〉）。
4. `clearContents` 後寫入一個項目：`public.utf8-plain-text` 的文字，加上我們自己的型別 `dev.zoe.claude-manager.voice-paste`（每次一個新的隨機值）。不寫 `org.nspasteboard.TransientType`／`ConcealedType`，也不 `prepareForNewContents(.currentHostOnly)`。
5. Cmd+V：事件來源 `CGEventSourceCreate(kCGEventSourceStateHIDSystemState)`；V 的按下與放開兩個事件，都只帶 Command 旗標（不送 Command 鍵本身的事件），中間不停頓，`CGEventPost(kCGHIDEventTap)`；`kCGEventSourceUserData` 不設（0）。鍵碼是目前鍵盤配置裡打出 v 的那個鍵（美式配置與一般中文輸入法下就是 9，和 OpenLess 相同）。
6. 等 750 ms；剪貼簿的 `changeCount`、我們型別裡的隨機值、文字三者都沒變，才放回第 3 步存的內容。

文字裡的換行就在貼上的文字裡，不另外送 Return 或 Shift+Return，也沒有任何按鍵會按下「送出」。

### 與 OpenLess 的比較（Mac）

OpenLess 的位置是它 repo 裡的路徑，`macos/src-tauri/src/` 簡寫成 `mac/`；我們的位置以 `apps/desktop/src-tauri/src/voice/` 為起點。

| 項目 | OpenLess | 改之前 | 現在 |
|---|---|---|---|
| 事件來源狀態 | `HIDSystemState`（`mac/insertion.rs:359,384`） | `CombinedSessionState`（`insert/mac.rs` 舊第 203 行） | `HIDSystemState`（`insert/mac.rs` 的 `post_paste`） |
| 送出位置 | `kCGHIDEventTap`（`mac/insertion.rs:358,402-403`） | `kCGHIDEventTap` | 同左 |
| 事件順序 | V 按下、V 放開，兩個都設 Command 旗標；沒有 Command 鍵事件、沒有停頓（`mac/insertion.rs:386-403`） | 同左 | 同左；兩個事件都先建好再送，建不出來就一個都不送 |
| 鍵碼 | 固定 9（美式 V，`mac/insertion.rs:362`） | 依鍵盤配置找打出 v 的鍵（`insert/mac/layout.rs`） | 沿用我們的：美式與中文輸入法下就是 9；Dvorak 下固定 9 會變成 Cmd+K |
| 事件欄位 | 只有旗標，`kCGEventSourceUserData` 是 0 | `kCGEventSourceUserData` 設成固定值 `0x434D5643`，給自己的快捷鍵 tap 認，任何 App 都讀得到（舊第 207-211 行） | 不設；自己的 tap 改用下面的方法認 |
| 送出前檢查 | 「輔助使用」、安全輸入（`mac/insertion.rs:308-336`） | 同左（寫剪貼簿之前就檢查） | 同左 |
| 剪貼簿寫入 | `clearContents`＋一個項目：`public.utf8-plain-text`＋`com.openless.owned-clipboard`（JSON 隨機值），`writeObjects`（`mac/insertion/owned_clipboard/macos.rs:53-118`、`owned_clipboard.rs:12`） | `prepareForNewContents(.currentHostOnly)`＋字串＋空的 `TransientType`＋`ConcealedType`（`insert/mac/pasteboard.rs` 舊第 81-93 行） | `clearContents`＋一個項目：`public.utf8-plain-text`＋`dev.zoe.claude-manager.voice-paste`（隨機值） |
| 保存 | 只存文字（`arboard` 的 `get_text`，`openless-tauri-shared/src/insertion/clipboard_delivery.rs:139`） | 所有項目、所有型別 | 同改之前 |
| 還原時機 | 送出後等 750 ms（`mac/insertion.rs:273-275`） | 750 ms | 750 ms |
| 還原條件 | 文字相同＋標記與內容雜湊相同＋`changeCount` 相同（`clipboard_delivery.rs:85-101,180-186`） | 只看 `changeCount` | `changeCount`＋標記的隨機值＋文字 |
| 叫回目標 | 不在最前面才做，不叫回自己；8 次 ×（`activateWithOptions: 3`＋`AXFrontmost`＋`AXMain`＋`AXRaise`＋等 60 ms）（`mac/selection.rs:898-963,1351-1375`） | 一次 `activateWithOptions(AllWindows)`＋`AXFrontmost`＋`AXRaise`，之後每 20 ms 看一次、最多 500 ms | 比照 OpenLess |
| 換行與送出 | 貼上路線不送任何換行鍵；`macosNewlineMode`（負責人設 `shiftReturn`）與 `mac/newline_policy.rs` 只用在逐字輸入（`streamingInsert`，負責人關著；`mac/core_adapters.rs:2945-2957`、`mac/unicode_keystroke.rs:85-135`） | 不送 | 不送 |
| 依 App 調整 | `app/crates/openless-core/src/app_style_routing.rs` 只決定潤色風格（聊天類用輕度潤色），`platform_policy.rs` 只決定逐字輸入的換行；微信沒有特別處理 | 無 | 無 |
| 防偵測 | 沒有額外手段（沒有隨機延遲、沒有模擬 Command 鍵）；它送的事件和真實鍵盤只差來源程序（欄位 41） | — | 同 OpenLess |

- 其餘不同之處都在目標 App 收到東西之前或之後，不影響它看到的事件與剪貼簿內容：保存並還原整份剪貼簿（OpenLess 只還原文字，圖片會被換成文字或留下語音文字）；密碼管理工具的內容不還原（OpenLess 會把密碼放回剪貼簿）；填入超過 5 秒就放棄改成卡片；依鍵盤配置找 V 鍵。
- 取捨：拿掉 `TransientType`／`ConcealedType`／`.currentHostOnly` 之後，剪貼簿管理工具（Raycast、Paste 等）會記下每段語音文字，iPhone 的通用剪貼簿也可能在那 750 ms 收到；OpenLess 一樣如此。
- 自己的快捷鍵 tap 怎麼認出自己的貼上：事件不再帶標記，改成兩個條件任一成立就放行、不交給快捷鍵判斷。
  - 事件的來源程序（`kCGEventSourceUnixProcessID`）是我們自己。系統替每個程式送出的事件填上它的程序編號，真的鍵盤是 0；OpenLess 的 tap 也用這個欄位分辨真假按鍵（`mac/hotkey.rs:744,1037-1045`）。
  - 送出前先登記接下來的按鍵（鍵碼與按下／放開，依順序），tap 在 1 秒內依序對到就消掉（`hotkey/posted.rs`）。萬一系統沒有保留來源程序，自己的 Cmd+V 也不會被當成快捷鍵；登記的按鍵用完或過了 1 秒就失效，不會吃掉使用者之後的按鍵。

### Windows

| 項目 | OpenLess | 改之前 | 現在 |
|---|---|---|---|
| 預設填入方式 | TSF：它自己註冊的輸入法在目標的編輯工作階段裡直接提交文字，不經剪貼簿、不模擬按鍵（`windows/src-tauri/src/core_adapters.rs:4881-5080`、`windows_ime_ipc.rs`）；剪貼簿貼上只在使用者選「貼上」模式，或允許退回（預設不允許）時才用 | 剪貼簿＋Ctrl+V | 剪貼簿＋Ctrl+V，相當於 OpenLess 的「貼上」模式。TSF 要另做一個系統輸入法元件，沒有做 |
| Ctrl+V | 一次 `SendInput`：Ctrl 按下、V 按下、V 放開、Ctrl 放開；`wScan` 由 `MapVirtualKeyW` 算出；`dwExtraInfo` 0；只送出一部分時補放開 Ctrl（`windows/src-tauri/src/insertion.rs:319-395`） | 同樣四個事件，`wScan` 0，`dwExtraInfo` 設成固定值 | 比照 OpenLess |
| 剪貼簿寫入 | `CF_UNICODETEXT`＋自己註冊的標記格式（`windows/src-tauri/src/insertion/owned_clipboard/windows.rs:60-77`） | `CF_UNICODETEXT`＋`ExcludeClipboardContentFromMonitorProcessing`＋`CanIncludeInClipboardHistory`＝0＋`CanUploadToCloudClipboard`＝0 | `CF_UNICODETEXT`＋`dev.zoe.claude-manager.voice-paste`（隨機值）；Win+V 剪貼簿記錄因此會留下語音文字 |
| 還原 | 750 ms 後，序號＋標記＋文字相同才還原 | 750 ms 後，序號相同就還原 | 序號＋標記＋文字 |
| 自己的 hook 認出自己的按鍵 | — | `dwExtraInfo` 的標記 | 帶 `LLKHF_INJECTED`，而且是登記過的下一個按鍵（貼上）或 VK 0xE8（選單遮罩，沒有鍵盤會送；它的 `dwExtraInfo` 也改成 0） |

## 錄音時靜音

`muteWhileRecording`（預設開）：錄音期間把其他聲音（音樂、影片、通知）靜音，錄完恢復。比照 OpenLess 的 `muteDuringRecording`（2026-12-11 讀它的 `mac/audio_mute.rs`、`windows/src-tauri/src/audio_mute.rs`、`mac/core_adapters.rs:1533-1545,1680,2004`、`mac/tauri_coordinator_host.rs:1707-1712`）。

OpenLess 的做法：
- Mac：Core Audio 預設輸出裝置的靜音開關（`kAudioDevicePropertyMute`、output scope）。主元素可設就只動主元素，否則動第 1、2 聲道。記下每個開關原本是否已靜音，只打開原本沒靜音的，結束時只關掉那些，對的是同一個裝置 id。不調音量、不暫停播放器（沒有 MediaRemote、沒有媒體鍵）、不分 App。
- Windows：預設播放端點（`eRender`、`eConsole`）的 `IAudioEndpointVolume` `GetMute`／`SetMute`；結束時重新找「目前的」預設端點設回原值。
- 時機：麥克風真的開始錄音時靜音；錄音物件放掉時（麥克風停止、進入辨識之前；取消、失敗也一樣）恢復。重疊的錄音以計數共用一次靜音。
- 開始提示音：靜音開著時乾脆不播。
- 沒有處理：錄音中換了預設輸出裝置、當機或被強制結束時留在靜音、App 結束時正在錄音。

我們的做法（`apps/desktop/src-tauri/src/voice/mute/`）：
- 同樣的開關、同樣只動原本沒靜音的、同樣的時機：錄音算數時（單一修飾鍵的暫定按下過了 150 ms 之後；麥克風按鈕是立刻）靜音，麥克風停止時恢復（結束進入辨識、取消、作廢、失敗都經過這裡）；錄音中在設定裡關掉這個開關也立刻恢復。
- 提示音兩個都聽得到：開始音先播，300 ms（Windows 500 ms）後才靜音（Tink 約 80 ms 後就沒聲音了），在這之前就結束的錄音完全不靜音；結束音在聲音恢復之後才播。
- 裝置以 UID（Mac）或端點 id（Windows）記住，恢復的一定是當初靜音的那一個；錄音中換了預設裝置時新裝置不會被靜音（和 OpenLess 一樣），舊的照樣恢復。
- 不會留在靜音：
  - 靜音之前先把「靜音了哪個裝置的哪些開關」寫進資料資料夾（`cm_platform::Paths::data_dir`，App 更新紀錄的 `app-update` 旁邊）的 `app-voice/muted-output.json`，恢復後刪掉。App 啟動時、以及每次要靜音之前，發現這個檔案就先恢復；當機、被強制結束、更新時被關掉都由下次啟動處理。
  - App 結束（`RunEvent::Exit`）時立刻恢復，之後不再靜音。
  - 任何執行緒 panic 時，panic hook 先恢復再交給原本的 hook。剛好是靜音工作本身切換到一半 panic 時拿不到鎖，交給下次啟動。被捕捉的 panic 也會恢復，那一段錄音剩下的時間就不靜音。
  - 恢復時裝置不見了（例如藍牙耳機斷線）：檔案留著，裝置回來後的下一次錄音或下次啟動時恢復。
  - 靜音到一半失敗：把已經切換的關回去；關不回去就留著檔案。
- 在 `voice-mute` 這條專屬執行緒依序做，不擋錄音與介面。

## 協定（cm-proto）

型別在 `crates/cm-proto/src/voice.rs`，TypeScript 在 `apps/desktop/src/gen/proto/`（`just gen`）；介面經 `apps/desktop/src/ipc/types.ts` 取用。

| 方法 | 參數 | 回傳 | 說明 |
|---|---|---|---|
| `voice.start` | `StartVoice {session}` | `null` | 開一段辨識；daemon 立刻連上火山引擎。`session` 是 App 產生的 UUID。已有一段進行中時回 `busy`；沒有辨識的設定或金鑰時回 `voice_not_configured` |
| `voice.audio` | `VoiceAudio {session, seq, pcm}` | `null` | `pcm`：base64 的 PCM16 LE、16 kHz 單聲道，解碼後最多 64 KiB、位元組數為偶數；`seq` 從 0 連續（跳號、重複回 `invalid_request`，`expected` 帶下一個號碼）。這段已失敗時回它的錯誤；累計超過 10 分鐘回 `voice_too_long` |
| `voice.finish` | `FinishVoice {session, style?}` | `VoiceResult` | 結束錄音、等最終辨識（送出最後一包後 15 秒）、依風格潤色。`style` 省略＝`activeStyle`；找不到的風格回 `not_found`（`what: style`），這段不受影響 |
| `voice.cancel` | `VoiceTarget {session}` | `null` | 放棄這一段（包括正在等辨識或潤色的 `voice.finish`，它回 `cancelled`）；不認得的 session 也回 `null` |
| `voice.polish` | `PolishVoice {text, style?}` | `VoiceResult` | 只潤色（設定頁的「試試看」）；`text` 最多 64 KiB；不發 `voice.polishing` |
| `voice.test` | `TestVoice {part: "asr" \| "llm"}` | `VoiceTest` | 以存著的金鑰測試 |
| `voice.status` | `null` | `VoiceStatus` | 金鑰只回布林值；另帶內建風格在 App 目前語言的文字 |
| `voice.setKey` | `SetVoiceKey {part, key}` | `VoiceStatus` | `key` 必填，`null` 時刪除；1–4096 bytes、去掉頭尾空白後不得含空白或控制字元；金鑰只寫不讀 |
| `voice.models` | `ListVoiceModels {protocol, baseUrl}` | `VoiceModels` | 潤色服務列出的聊天模型，給設定頁的下拉選單。`protocol`、`baseUrl` 是表單目前的值（可能還沒存；`baseUrl` 空字串＝官方位址），金鑰用鑰匙圈裡存著的 `voice:llm`，走偏好的 `proxy`。見下方〈模型清單〉 |

方法只有 App（以及殼層的原生錄音）會用，CLI 也能呼叫；同一位使用者的 daemon socket 本來就只有他自己的程式連得上。

回傳與事件的欄位（JSON 名稱）：

- `VoiceResult`：`{transcript, text, isPolished, polishError?, asrMs, polishMs}`。`text` 是要填入的字：潤色成功時是潤色結果，否則是辨識原文。「原文」風格：`isPolished: false`、沒有 `polishError`。`asrMs`：從 `voice.finish` 到最終辨識結果；`voice.polish` 為 0。`polishMs`：潤色花的時間，沒潤色為 0。
- `polishError`（字串）：`notConfigured`（沒有模型名稱或潤色金鑰）、`keychainFailed`、`authFailed`（401／403）、`quotaExceeded`（402／429、額度或餘額）、`unreachable`（DNS、連線、TLS、代理）、`timeout`（第一個字超過 `llm.timeoutSecs`，或之後 20 秒沒有新內容）、`serviceFailed`（其他 HTTP 錯誤、格式不對的串流、模型名稱錯）、`emptyOutput`（去掉思考區塊與開場白後沒有內容）。
- `VoiceTest`：`{ok, message, latencyMs}`。`ok: false` 時 `message` 是 App 目前語言的錯誤說明（錯誤目錄的標題加提示）；`ok: true` 時，`llm` 的 `message` 是範例句潤色後的結果，`asr` 為空字串。`latencyMs` 是這次測試花的時間（失敗也算到失敗為止）。
- `VoiceModels`：`{models: [{id, name?, ownedBy?, created?}]}`。`id` 是填進 `llm.model` 的值；`name` 只在服務給了與 `id` 不同的顯示名稱時才有（Anthropic 的 `display_name`、OpenRouter 的 `name`）；`ownedBy` 是 OpenAI 相容服務的 `owned_by`；`created` 是 Unix 秒（Anthropic 的 `created_at` 換算）。
- `VoiceStatus`：`{hasAsrKey, hasLlmKey, builtinStyles}`。`builtinStyles` 是 `[{id, prompt}]`，依序 `prompt`、`light`、`raw`，是 App 目前語言的內建文字（`raw` 為空字串），不是金鑰也不是使用者的設定；`voice.setKey` 回傳同樣的內容。
- 事件 `voice.partial`：`{session, text, isFinal}`，`text` 是到目前為止的完整辨識文字（不是增量），最後一包的結果 `isFinal: true`。
- 事件 `voice.polishing`：`{session, text}`，到目前為止的潤色全文，每秒最多約 10 次。
- 兩個事件都不屬於任何帳號（`Event::instance()` 為 `None`），所有訂閱事件的用戶端都收得到，依 `session` 過濾。

同時只允許一段進行中的 session；`voice.start` 之後 30 秒沒有 `voice.audio`（且還沒 `voice.finish`）的 session 自動結束，之後對它的呼叫回 `not_found`（`what: voice session`）。辨識在 `voice.finish` 之前就失敗時，這段保留 30 秒，期間 `voice.audio`／`voice.finish` 回它的錯誤，之後自動結束；App 也可以 `voice.cancel` 立刻結束。

錯誤碼（`params.part` 為 `asr` 或 `llm`）：

| 代碼 | 何時 | 參數 |
|---|---|---|
| `voice_not_configured` | 缺設定或金鑰，或網址不能用 | `part`、`field`（`key`、`model`、`address`） |
| `voice_auth_failed` | 服務不接受金鑰 | `part` |
| `voice_quota_exceeded` | 額度、餘額或頻率限制 | `part` |
| `voice_unreachable` | DNS、連線、TLS、代理失敗 | `part`、`host`、`detail` |
| `voice_timeout` | 服務太久沒回應 | `part` |
| `voice_no_speech` | 沒有辨識到任何字 | — |
| `voice_service_failed` | 其他服務錯誤 | `part`、`code`（服務自己的錯誤碼或 HTTP 狀態）、`detail` |
| `voice_too_long` | 錄音累計超過 10 分鐘 | — |
| `voice_resource_not_granted` | 辨識的金鑰有效，但這個資源 ID 沒有為它開通（not granted／not activated） | `part`（`asr`）、`resource` |
| `voice_models_unsupported` | 服務在這個位址不提供模型清單（404、405、501，或回應不是模型清單）；介面改成讓使用者自己輸入模型名稱 | `part`（`llm`） |

潤色失敗不是錯誤：`voice.finish` 照樣回 `VoiceResult`（`text` 為辨識原文、`polishError` 說明原因）。辨識失敗才以上面的錯誤結束 `voice.finish`。

## 設定（`Preferences.voice`）

存在 daemon 的偏好設定（`prefs.get`／`prefs.update`），金鑰另存鑰匙圈（帳號 `voice:asr`、`voice:llm`）。火山引擎只用新版控制台的驗證：`voice:asr` 存的是新版控制台的 API Key，沒有 App ID 也沒有 Access Token；舊版存下、帶 `asr.appId` 的設定照常讀得回來，那個欄位直接忽略、下次存檔時消失。`prefs.update` 的 `voice` 一次換掉整份設定（少給的欄位取預設值）；daemon 先整理再檢查：補回被拿掉的內建風格（放在最前面）、內建風格的 `prompt` 是空白或任一語言的內建文字時存成空字串（＝用內建文字）、詞彙表去掉頭尾空白與重複和空項、`activeStyle` 指到不存在的風格時改回 `prompt`。超出範圍回 `invalid_request`（`key` 為 `voice.xxx`）。

| 欄位 | 預設 | 說明 |
|---|---|---|
| `enabled` | `false` | 總開關（關閉時不裝快捷鍵、不顯示麥克風按鈕） |
| `hotkey` | 平台預設 | `{kind: "single" \| "combo", key, modifiers[]}`，鍵名見下方〈快捷鍵的鍵名〉；Mac 預設 `{kind: "single", key: "RightOption", modifiers: []}`，Windows 預設 `RightControl` |
| `mode` | `auto` | `auto`／`toggle`／`hold` |
| `asr.resourceId` | `volc.seedasr.sauc.duration` | 資源 ID（`X-Api-Resource-Id`），1–128 個 `A-Z a-z 0-9 . _ -`。已知的四個（`cm_model::VOICE_ASR_RESOURCE_IDS`，介面列成選項）：`volc.seedasr.sauc.duration`（豆包流式語音辨識模型 2.0 小時版，預設）、`volc.seedasr.sauc.concurrent`（2.0 並發版）、`volc.bigasr.sauc.duration`（1.0 小時版）、`volc.bigasr.sauc.concurrent`（1.0 並發版）；其他格式正確的值也接受，給之後的新資源用 |
| `asr.endpoint` | `wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async` | `wss://`，連到這台電腦（`localhost`、`127.0.0.1`、`[::1]`）時可用 `ws://`；不可帶帳密、查詢字串或 `#`；空字串＝官方位址 |
| `llm.protocol` | `openai` | `openai`／`anthropic` |
| `llm.baseUrl` | `""` | 空字串＝依協定的官方位址（`https://api.openai.com/v1`、`https://api.anthropic.com`）；例如火山方舟 `https://ark.cn-beijing.volces.com/api/v3`。`https://`，連到這台電腦時可用 `http://`；規則同上 |
| `llm.model` | `""` | 模型名稱，最多 128 個字元、不含空白 |
| `llm.temperature` | `0.3` | 0–2 |
| `llm.maxTokens` | `4096` | 1–65536；Anthropic 必填，OpenAI 相容送 `max_tokens` |
| `llm.timeoutSecs` | `30` | 5–300；等第一個字的上限，之後 20 秒沒有新內容算逾時 |
| `styles` | 內建三種 | `[{id, name, prompt, isBuiltin}]`，1–30 個、`id` 不重複。內建：`prompt`（程式提示詞）、`light`（輕度潤色）、`raw`（原文，不潤色，`prompt` 一律為空）。內建風格的 `name` 預設空字串，介面顯示自己翻譯的名稱；改名後才有值。內建風格的 `prompt` 沒改過時是空字串，daemon 用 App 目前語言（`language`，`system` 時依系統語系）的內建文字；內建文字（四種語言）由 `voice.status` 的 `builtinStyles` 提供，介面拿來顯示、判斷有沒有改過。使用者改過才存他的文字，照原樣使用；送空字串，或送出和任一語言的內建文字相同的內容，都存回空字串（還原，之後跟著 App 語言）。自訂風格：`id` 1–64 個 `A-Z a-z 0-9 _ -`、`name` 1–40 個字、`isBuiltin: false`。`prompt` 最多 8000 個字，可含換行與 Tab。內建的可以改、可以還原，不能刪除 |
| `activeStyle` | `prompt` | 某個風格的 `id` |
| `glossary` | `[]` | 專有名詞，最多 200 個，每個 1–64 個字、單行；同時當成辨識熱詞與潤色時要保留的詞 |
| `outputLanguage` | `app` | `app`（跟著 App 語言）、`zh-TW`、`zh-CN`、`en`、`ja` |
| `proxy` | `direct` | `direct`（直連）、`system`（系統的代理設定）或已登錄代理的 id（UUID 字串）。代理不存在或是公司納管的隱藏代理時，連線失敗（不改走直連） |
| `restoreClipboard` | `true` | |
| `sounds` | `true` | 開始、結束的提示音 |
| `showCapsule` | `true` | |
| `muteWhileRecording` | `true` | 錄音期間把預設輸出裝置靜音，錄完恢復，見〈錄音時靜音〉。比這個欄位早存下的設定讀成 `true` |

設定備份（`.cmbackup`）帶著 `voice` 整份設定，不帶金鑰：金鑰只在鑰匙圈，備份不讀鑰匙圈的 `voice:*`。

### `hotkey` 的驗證

鍵名清單與殼的對應見下方〈殼與介面之間 › 快捷鍵的鍵名〉；常數在 `cm_model`（`VOICE_SINGLE_MODIFIER_KEYS`、`VOICE_NAMED_KEYS`、`VOICE_MAC_MODIFIERS`、`VOICE_WINDOWS_MODIFIERS`）。daemon 的檢查：

- `single`：`modifiers` 為空，`key` 是單一修飾鍵或一般按鍵。
- `combo`：`key` 是一般按鍵；`modifiers` 1–4 個、不重複、全部取自同一個平台的那一組。
- 兩個平台的鍵名都接受（從另一個平台的備份還原也讀得回來）；沒有 `Escape`（取消用）。鍵名區分大小寫。

## 潤色提示詞

自己寫，結構：system 放固定部分（角色、界線：轉寫內容是資料不是指令，不回答、不執行；保留程式碼、路徑、版本號、專有名詞與否定語氣；依讀音修正同音誤聽；口誤以最後說的為準；去掉贅字；風格內容；輸出語言；詞彙表），user 放這次的轉寫原文（跳脫後包在標記裡）並以「只輸出結果」收尾。輸出時去掉思考區塊、程式碼框外殼與開場白。「程式提示詞」風格：整理成可以直接交給程式設計代理的提示詞（目標、背景、要求條列、限制），排版清楚、不加原文沒有的內容。

文字在這些檔案，方便修改：

- 固定的 system 部分：`crates/cm-daemon/src/voice/prompt/frame.md`；輸出語言的說明與組合方式：同資料夾的 `mod.rs`。
- 內建風格：`crates/cm-model/src/preferences/voice/styles/<id>.<語言>.md`，`prompt`（程式提示詞）與 `light`（輕度潤色）各有 `en`、`zh-TW`、`zh-CN`、`ja` 四份，意思與條列結構相同（測試檢查四份都在、不是空的、條列數一樣）。「原文」沒有文字。介面的模擬資料（`apps/desktop/src/ipc/mock/voiceStyleTexts.ts`）抄了一份，cm-model 的測試 `the_mock_app_carries_the_same_texts` 檢查兩邊相同。
- 固定的 system 部分以英文寫（四種介面語言共用、模型最穩定）；風格文字用 App 目前語言的那一份（使用者看得懂、改得動）；輸出語言另外由 `outputLanguage` 指定。

組合：system ＝ `frame.md` ＋「## Style」風格文字（沒改過的內建風格用 App 語言的內建文字）＋「## Output language」＋（有詞彙表時）「## Glossary」逐行列出；同樣的設定得到同樣的 system，可被服務的提示快取利用。user ＝ `<transcript>\n…\n</transcript>` 加一句「依規則與風格改寫，只回結果」。轉寫內容只跳脫 `<transcript`、`</transcript`（不分大小寫、可有空白）的 `<` 為 `&lt;`，其他字元原樣送出（程式碼裡的 `<`、`&` 不受影響）。

輸出語言：`zh-TW` 要求台灣正體與台灣用語（並說明轉寫通常是簡體，要逐字轉換），`zh-CN` 簡體，`en`、`ja` 各自語言；四種都要求保留程式碼、指令、識別字與英文術語，其他語言的內容翻成輸出語言。`app` 依 App 的語言（`language`，`system` 時依系統語系）。

輸出整理（`crates/cm-daemon/src/voice/polish/clean.rs`）：去掉 `<think>…</think>`（不分大小寫；沒有結尾時去掉到最後；只有結尾時去掉它之前的全部）；第一行若是 80 字以內、以冒號結尾、以「Here is／Sure／以下是／好的…」這類開頭的開場白，或單獨的「好的。」「Sure.」，而且後面還有內容，就去掉；整段只有一個程式碼框、或整段包在 `<result>`／`<transcript>`／`<output>` 裡時拆掉外殼。整理後是空的算 `emptyOutput`。

## daemon 的實作（`crates/cm-daemon/src/voice/`）

| 檔案 | 內容 |
|---|---|
| `mod.rs` | `voice.*` 的處理、潤色的流程（「原文」不呼叫模型；失敗時回原文與 `polishError`） |
| `session.rs` | 同時一段的錄音：`seq`、10 分鐘上限、等待中的音訊（最多 64 段）、閒置結束、取消；`voice.finish` 被丟下（用戶端斷線）時整段結束 |
| `asr/` | 火山引擎：`frame.rs` 二進位協定、`request.rs` 請求參數與結果、`socket.rs` 連線與升級、`mod.rs` 收送迴圈與錯誤對應 |
| `polish/` | `openai.rs`、`anthropic.rs` 兩種協定，`sse.rs` 串流解析，`endpoint.rs` 網址，`clean.rs` 輸出整理，`mod.rs` 逾時、重試與錯誤對應 |
| `prompt/` | 提示詞 |
| `net.rs` | reqwest 用戶端、代理、網址檢查、只記主機名 |
| `keys.rs` | Keychain 的兩把金鑰 |
| `test.rs` | `voice.test` |

### 火山引擎串流語音辨識

依官方文件「大模型流式语音识别API」（雙向流式優化版 `bigmodel_async`）。

- **連線**：`GET` 升級成 WebSocket，只用新版控制台的驗證，標頭 `X-Api-Key`（鑰匙圈的 `voice:asr`）、`X-Api-Resource-Id`（`asr.resourceId`）、`X-Api-Connect-Id`（每次新的 UUID）；不送 `X-Api-App-Key`、`X-Api-Access-Key`。升級經 reqwest（HTTP/1.1，和潤色同一套代理與根憑證），再由 tokio-tungstenite 收送；不用手機遙控那種自己撥 TCP 的方式，因為「系統的代理設定」只有 reqwest 讀得到。回應的 `X-Tt-Logid` 記在 log（不是機密），連上與被拒都記，供向火山引擎查詢。連線（含升級）10 秒內要完成。
- **訊框**：4 bytes 標頭（版本 1、標頭 1 個字；訊息種類與旗標；序列化與壓縮；保留），整數大端序。
  - full client request：`0x11 0x10 0x11 0x00`＋大小＋gzip 的 JSON。
  - 音訊：`0x11 0x20 0x01 0x00`＋大小＋gzip 的 PCM；最後一包旗標 `0b0010`（`0x11 0x22 0x01 0x00`），內容是空的。不帶序號。每段 `voice.audio` 切成最多 6400 bytes（200 ms）一包。
  - 伺服器回應 `1001`：旗標 bit0 表示後面有 4 bytes 序號（負數＝最後一包），bit1 表示最後一包；之後是大小與 payload（依標頭的壓縮解開，解壓後最多 4 MiB）。錯誤 `1111`：4 bytes 錯誤碼＋大小＋訊息（UTF-8，可能是 JSON）。
- **請求參數**：

  ```json
  {"audio": {"format": "pcm", "codec": "raw", "rate": 16000, "bits": 16, "channel": 1},
   "request": {"model_name": "bigmodel", "enable_itn": true, "enable_punc": true,
               "result_type": "full", "output_zh_variant": "tw",
               "corpus": {"context": "{\"hotwords\":[{\"word\":\"Tauri\"}]}"}}}
  ```

  - `result_type` 用 `full`（文件的預設：每次回到目前為止的全文）。考慮過 `single`（增量，只回還沒定案的分句），但那要靠 `utterances` 的 `definite` 自己拼接，而優化版只在 VAD 判停或二遍識別時才給 `definite`；`full` 讓最後一包的 `result.text` 直接就是完整結果。`show_utterances` 不開（`full` 加上逐字時間會讓每次回應越來越大）；沒有 `result.text` 時才用 `utterances` 拼接。
  - `output_zh_variant: "tw"` 只在輸出語言是 `zh-TW` 時送，讓辨識結果直接是台灣正體（「原文」風格也就是正體）。
  - 熱詞：詞彙表依序放進 `corpus.context`（本身是 JSON 字串），雙向流式約 100 tokens：中日韓字一字算 1、連續的英數每 4 個字元算 1，放不下的不送。
- **時間**：開始後 30 秒沒有 `voice.audio` 結束這段；送出最後一包後 15 秒內要收到最後的結果。最後一包之後伺服器直接關閉連線、而已經有文字時，那段文字就是結果。
- **錯誤對應**：

  | 來源 | 對應 |
  |---|---|
  | 升級被拒或錯誤訊框，內容提到 not granted、not activated、not enabled、未开通 | `voice_resource_not_granted`（`resource`：送出的資源 ID） |
  | 升級回 401／403 | `voice_auth_failed`（內容提到額度時 `voice_quota_exceeded`） |
  | 升級回 402／429 | `voice_quota_exceeded` |
  | 升級回 408／504，或 10 秒沒完成 | `voice_timeout` |
  | 其他狀態碼 | `voice_service_failed`（`code` 是狀態碼） |
  | 錯誤訊框 45000002（空音訊） | `voice_no_speech` |
  | 錯誤訊框 45000081（等包逾時） | `voice_timeout` |
  | 其他錯誤碼（如 45000001 參數、45000151 格式、550xxxxx 服務內部、55000031 忙碌） | 訊息提到 quota、exceeded、insufficient、balance、rate limit、concurrency → `voice_quota_exceeded`；提到 unauthorized、authenticat、invalid token、access key、access token、app key、api key、permission → `voice_auth_failed`；否則 `voice_service_failed`（`code` 是錯誤碼） |
  | DNS、連線、TLS、代理失敗，連線中斷 | `voice_unreachable`（`host`、`detail`） |
  | 最終結果是空的 | `voice_no_speech` |

### 潤色服務

- **網址**：去掉結尾的 `/`。OpenAI 相容：已經以 `/chat/completions` 結尾就照用，否則加上它；`/v1`（或 `/api/v3`）照使用者給的，不重複加。Anthropic：以 `/v1/messages` 結尾就照用，以 `/v1` 結尾加 `/messages`，否則加 `/v1/messages`。空白的 `baseUrl` 用 `https://api.openai.com/v1`、`https://api.anthropic.com`。
- **OpenAI 相容**：`POST …/chat/completions`，`Authorization: Bearer`，`{model, messages: [system, user], max_tokens, temperature, stream: true}`。讀 SSE 的 `data:` 行，`[DONE]` 結束；只有 `choices[0].delta.content` 算文字，`reasoning_content`／`reasoning` 不算（但算有回應）；串流裡的 `{"error": …}` 算失敗。回應不是 `text/event-stream` 時當成一般 JSON，讀 `choices[0].message.content`（字串或文字段落）。
- **Anthropic**：`POST …/v1/messages`，`x-api-key`、`anthropic-version: 2023-06-01`，`{model, system, messages: [user], max_tokens, temperature, stream: true}`。事件：`content_block_start` 記下每塊的種類，只有文字塊的 `text_delta` 算文字；`thinking`、`redacted_thinking` 塊與 `thinking_delta`、`signature_delta` 略過（但算有回應）；`ping`、`message_start`、`message_delta`、`content_block_stop` 略過；`message_stop` 結束；`error` 事件依 `error.type` 對應。非串流回應讀 `content` 裡的文字塊。
- **參數被拒時改送**：回 400 而錯誤訊息提到 `max_completion_tokens`（新的 OpenAI 模型）時改送 `max_completion_tokens`；提到 `temperature`（推理模型、新的 Claude 模型不收取樣參數）時不送溫度。同一次最多改兩次。
- **時間**：從送出起 `llm.timeoutSecs` 內要有第一個內容（文字或思考），之後每次有內容重新計 20 秒，超過算 `timeout`。只有連線根本沒建立（`connect` 錯誤）時，500 ms 後重試一次。
- **上限**：請求 1 MiB、整個回應 16 MiB、SSE 單一事件 1 MiB、結果 512 KiB、錯誤內容 16 KiB。
- **錯誤對應（`polishError`）**：401／403 → `authFailed`；402／429 → `quotaExceeded`；408／504／524 → `timeout`；其他狀態碼依訊息字詞（同上）分成 `authFailed`、`quotaExceeded`，否則 `serviceFailed`。Anthropic 串流錯誤：`authentication_error`、`permission_error` → `authFailed`；`rate_limit_error`、`billing_error` → `quotaExceeded`；`timeout_error` → `timeout`；`overloaded_error` 與其他 → `serviceFailed`。
- `voice.polishing` 事件每 100 ms 最多一則，內容是整理過（去掉思考與開場白）的目前全文。

### 模型清單（`voice.models`）

- **OpenAI 相容**：`GET {位址}/models`，`Authorization: Bearer`。位址的整理和潤色相同（去掉結尾的 `/`、已經貼了 `/chat/completions` 就去掉它），所以 `https://api.deepseek.com` 與 `…/v1`、火山方舟 `https://ark.cn-beijing.volces.com/api/v3`、阿里雲百煉 `https://dashscope.aliyuncs.com/compatible-mode/v1`、Moonshot `https://api.moonshot.cn/v1`、智譜 `https://open.bigmodel.cn/api/paas/v4`、SiliconFlow `https://api.siliconflow.cn/v1`、OpenRouter `https://openrouter.ai/api/v1`、本機 Ollama／LM Studio `http://localhost:11434/v1` 都直接在後面加 `/models`。
- **Anthropic**：`GET {根}/v1/models?limit=1000`，`x-api-key`、`anthropic-version: 2023-06-01`；`has_more` 為真時以 `after_id={last_id}` 接著讀，最多 3 頁。
- **解析**（`crates/cm-daemon/src/voice/models/parse.rs`）：接受 `{data: […]}`、`{models: […]}`（Ollama 自己的 API）與最外層就是陣列；每一項的 id 依序取 `id`、`name`、`model`（也接受純字串）；顯示名稱取 `display_name` 或 `name`（和 id 一樣就不給）；`owned_by`；`created`（數字或數字字串）或 `created_at`（RFC 3339）。不認得的欄位略過；空的、含控制字元或超過 256 字的 id 略過。讀不出清單就是 `voice_models_unsupported`。
- **去掉不是聊天的模型**：id（不分大小寫）含 `embed`、`rerank`、`tts`、`whisper`、`transcribe`、`dall-e`、`gpt-image`、`moderation` 的去掉；其他一律留著（例如 `gpt-4o-audio-preview`、各家的 vision 模型）。
- **排序**：有 `created` 的在前、新的在前；其餘依 id 的自然順序（數字照數值比，`gpt-4` 在 `gpt-10` 前，不分大小寫）；同一個 id 只留一個；最多 2,000 個。
- **上限**：每頁 10 秒、回應 8 MiB；位址最多 2048 bytes，`https`（`http` 只到這台電腦）。
- **錯誤**：沒有金鑰 `voice_not_configured`（`field: key`）；位址不能用 `voice_not_configured`（`field: address`）；401／403 `voice_auth_failed`；402／429 `voice_quota_exceeded`；逾時 `voice_timeout`；連不上 `voice_unreachable`；404／405／501 或不是清單 `voice_models_unsupported`；其他 `voice_service_failed`。
- 有些服務（例如火山方舟）不提供清單或只列出部分模型：介面在 `voice_models_unsupported` 時改成手動輸入，清單不完整時也要能手動輸入。

### 驗證狀態（2026-12-10）

- 已驗證（單元測試與本機的替身伺服器，不連外網）：模型清單的網址、OpenAI／DeepSeek／OpenRouter／Ollama／Anthropic（分頁）形狀的回應與幾種壞掉的回應、非聊天模型的過濾與排序；訊框編碼與解析（依文件的範例位元組）、請求參數、結果解析、標頭、升級失敗與錯誤碼的對應、閒置與取消；兩種協定的請求內容、SSE 解析（含思考區塊、`[DONE]`、沒有 `[DONE]` 的結尾、串流中的錯誤）、非串流回應、參數被拒時改送、逾時、連線重試；提示詞組合與跳脫；輸出整理；網址正規化；session 的順序、上限、取消與閒置；金鑰的存取。
- **未以真實服務驗證**（需要使用者的金鑰）：火山引擎實際接受這些標頭與參數（`X-Api-Key`、2.0 的資源 ID、`output_zh_variant`、`corpus.context` 熱詞）、資源沒開通時實際的訊息字詞、它在驗證失敗與額度不足時實際回的狀態碼與錯誤碼、`full` 模式的實際回應節奏；OpenAI 與 Anthropic（及相容服務）實際的錯誤訊息是否觸發改送；各家 `/models` 的實際回應（DeepSeek、方舟、百煉、Moonshot、智譜、SiliconFlow、OpenRouter 只依公開文件的形狀測過）；系統代理與登記代理的實際連線。以 `#[ignore]` 測試驗證，見 `crates/cm-daemon/src/voice/live_tests.rs` 開頭的說明。

## 介面

- 設定新增一節「語音輸入」：總開關、權限狀態與授權按鈕、快捷鍵錄製、模式、辨識（API Key、資源 ID、測試）、潤色（協定、位址、金鑰、模型、溫度、最大長度、逾時、測試）、風格（清單與提示詞編輯、試試看）、詞彙表、輸出語言、代理、剪貼簿還原、提示音、膠囊。
- 對話輸入框：送出按鈕左邊的麥克風按鈕；錄音中變成停止樣式並顯示音量；結果插在游標處。
  - 程式在 `features/voice`；殼的指令與事件全在 `shell.ts`，瀏覽器預覽與測試用 `mockShell.ts`（`?mockVoice=on` 在預覽顯示麥克風，`denied`、`fail` 預覽被拒與失敗）。
  - 這種目標沒有膠囊：錄音與處理中，輸入框上方一條浮動玻璃顯示階段、聽到的文字與「Esc 取消」；頁面上沒有那個輸入框時（例如在設定頁按快捷鍵，或錄音中換了分頁），這條改在視窗下方中央，附音量。主視窗開著語音輸入就一直接收事件（`AppLayout` 的 `VoiceWindow`），不靠輸入框掛上。
  - Esc：這種目標的錄音或處理中，Esc 先取消語音，不會停掉 Claude 的回合，不論那個輸入框是否還在頁面上。失敗以通知說明，有全文時附「複製」；`polishError` 有值才提示「未潤色」並附原因（「原文」風格不提示）。
  - 屬於哪個輸入框：`voice://insert` 的 `tab`，否則按下的那個麥克風，否則快捷鍵開始時有焦點（或頁面上最後有焦點）的輸入框。那個輸入框不在頁面上時寫進它分頁的草稿並以通知附「複製」，不改填目前的輸入框；開始時頁面上沒有任何輸入框的那一段，結果以通知附「複製」。
  - 填入：取代選取的文字；只在字會黏在一起時補一個空白（中日韓文字旁不補），多行的結果自成一段；以編輯指令輸入，所以「還原」一步收回。別的輸入框正在打字時不搶焦點，直接寫入。輸入框唯讀或放不下時不填，改以通知附「複製」。
  - 麥克風權限在視窗回到前面時重讀，在系統設定允許後立刻生效。
- 膠囊：有焦點的那個螢幕下方中央的浮窗，不取得焦點；參考 Siri 的虹彩光：錄音（光球、隨聲音膨脹的光暈與聲波）→ 辨識中（即時文字）→ 潤色中（掃過的光）→ 完成後收成綠色淡出；失敗時變成偏紅的卡片（全文、複製、關閉），沒有全文的失敗是小膠囊。頁面在 `src/capsule/`，瀏覽器預覽見 `src/capsule/demo.ts`（`capsule.html?phase=recording&level=0.7` 等）。

## 殼與介面之間（指令、事件、膠囊）

這一節是 App 殼（`apps/desktop/src-tauri/src/voice/`）與介面之間的約定，名稱與欄位照寫。所有欄位 camelCase；沒有值時是 `null`，不會省略。

### 指令（只有主視窗能呼叫，`capabilities/main.json`）

| 指令 | 參數 | 回傳 | 說明 |
|---|---|---|---|
| `voice_toggle` | `{tab?: string}` | `VoiceState` | 對話輸入框的麥克風按鈕。閒置（`idle`、`done`、`failed`、`cancelled`）時開始一段錄音，目標是 App 自己的輸入框（`target: "composer"`），`tab` 原樣帶回 `voice://state` 與 `voice://insert`（最多 128 字元，介面用來認出是哪一個分頁的輸入框）；`recording` 時結束錄音；`transcribing`／`polishing`／`inserting` 時不做事。語音輸入關閉（`Preferences.voice.enabled` 為 `false`）時回 `invalid_request`。回傳呼叫後的狀態 |
| `voice_cancel` | — | `null` | 取消錄音或處理中的這一段（什麼都不填），或關掉失敗卡片 |
| `voice_state` | — | `VoiceState` | 目前的狀態，給剛掛上的元件用 |
| `voice_permissions` | — | `VoiceAccess` | 權限與快捷鍵狀態。Mac 上「輔助使用」剛被允許、快捷鍵還沒裝上時，這個指令會順便裝上 |
| `voice_request_permission` | `{kind: "microphone" \| "accessibility"}` | `VoiceAccess` | 見下方〈權限〉 |
| `voice_suspend_hotkey` | `{suspended: boolean}` | `null` | 設定頁錄製新快捷鍵時暫停全域快捷鍵：`true` 之後 hook 讓每個按鍵原樣通過（不吞組合鍵、不開始錄音、Esc 也不取消），30 秒內沒有再呼叫 `true` 就自動恢復；`false`、或主視窗失去焦點時立刻恢復。錄製期間每 10–20 秒再呼叫一次 `true` 續期。麥克風按鈕不受影響 |
| `open_system_settings` | `{pane}` | `null` | 既有指令；`pane` 多了 `microphone`（Mac：隱私權與安全性 › 麥克風；Windows：`ms-settings:privacy-microphone`），`accessibility` 原本就有 |

### 事件（主視窗以 `listen` 接收）

| 事件 | 內容 | 何時 |
|---|---|---|
| `voice://state` | `VoiceState` | 每次狀態改變；錄音中音量每 50 ms 一次。不論目標是哪裡都送給主視窗 |
| `voice://insert` | `{session: string, text: string, tab: string \| null}` | 目標是 App 自己的輸入框（`target: "composer"`）時的結果：介面插在游標處，不送出。`tab` 是 `voice_toggle` 帶來的；快捷鍵在主視窗開始的那段是 `null`，介面用開始時（`phase: "recording"`、`target: "composer"`）有焦點的那個輸入框 |
| `voice://access` | `VoiceAccess` | 快捷鍵狀態改變時（裝上、拿掉、需要「輔助使用」） |

### `VoiceState`

```ts
type VoicePhase =
  | "idle"          // 沒有進行中的一段
  | "recording"     // 錄音中：level、elapsedMs、text（即時辨識文字，可能是 null）
  | "transcribing"  // 已停止錄音，等最終辨識：text 是最後的即時文字
  | "polishing"     // 潤色中：text 是潤色到目前的全文
  | "inserting"     // 正在填入：text 是最終結果
  | "done"          // 已填入：text、isPolished、polishError
  | "failed"        // 失敗：failure；text 有值時卡片顯示全文與「複製」
  | "cancelled";    // 使用者取消（Esc、voice_cancel），什麼都沒填

interface VoiceState {
  session: string | null;        // 這一段的 UUID；idle 時 null
  phase: VoicePhase;
  target: "composer" | "app" | null; // composer：App 自己的對話輸入框；app：其他 App（貼上）
  tab: string | null;            // voice_toggle 帶來的 tab
  level: number;                 // 0–1，錄音中的音量（-60 dBFS → 0、0 dBFS → 1），其他階段 0
  elapsedMs: number;             // 從開始錄音算起
  text: string | null;
  isPolished: boolean | null;    // done：是否經過潤色
  polishError: string | null;    // done：潤色失敗而填入原文時的原因（膠囊提示「未潤色」）
  failure: VoiceFailure | null;  // failed 時才有
}

interface VoiceFailure {
  reason:
    | "microphone_requested"  // Mac 剛跳出麥克風授權詢問；允許後再按一次
    | "microphone_denied"     // 麥克風權限被拒（系統設定或 Windows 隱私權設定）
    | "microphone_missing"    // 沒有麥克風
    | "microphone_silent"     // 開始後 3 秒內沒有任何音訊資料
    | "microphone_failed"     // 其他錄音錯誤
    | "service"               // daemon 的 voice.* 失敗：code 是它的錯誤碼，message 是它的訊息
    | "secure_input"          // Mac：目標在密碼欄位（安全輸入），沒有貼上
    | "elevated_target"       // Windows：目標以系統管理員身分執行（UIPI），沒有貼上
    | "target_gone"           // 叫不回原本的 App 或視窗，沒有貼上
    | "accessibility_denied"  // Mac：沒有「輔助使用」權限，不能模擬 Cmd+V
    | "paste_failed";         // 寫入剪貼簿或模擬貼上失敗
  code: string | null;                // service：daemon 的錯誤碼，例如 voice_not_configured
  message: string | null;             // service：daemon 的訊息；其他原因為 null
  params: Record<string, string>;     // service：daemon 錯誤的 params（例如 part）；其他原因為 {}
}
```

### `VoiceAccess`

```ts
interface VoiceAccess {
  microphone: "granted" | "denied" | "notDetermined" | "restricted" | "unknown";
  accessibility: "granted" | "denied" | "notNeeded"; // Windows 一律 notNeeded
  hotkey: "off" | "active" | "needsAccessibility" | "failed";
  // off：語音輸入關閉；needsAccessibility：Mac 沒有「輔助使用」；failed：系統拒絕安裝（記錄在 gui.log）。
  // 這台電腦沒有的鍵不算錯：改用平台預設（見〈快捷鍵的鍵名〉）
}
```

### 權限

- 殼不在 App 啟動時請求任何權限。
- 麥克風：開始錄音時查詢。Mac 上還沒決定（`notDetermined`）就請 macOS 詢問，這一段以 `failure.reason: "microphone_requested"` 結束，允許後再按一次；`voice_request_permission {kind: "microphone"}` 在還沒決定時詢問並等回答，被拒或受限時打開系統設定的麥克風頁。Windows 不能詢問：隱私權設定擋下（`denied`）或讀不到（`unknown`）時打開 `ms-settings:privacy-microphone`，已允許時不做事。
- 「輔助使用」（Mac；快捷鍵與模擬貼上都需要）：`voice_request_permission {kind: "accessibility"}` 跳出系統詢問，之後 2 分鐘內每 2 秒看一次，允許了就裝上快捷鍵並送 `voice://access`。設計說使用者打開語音輸入時才請求：由設定頁在使用者打開總開關時呼叫它，殼自己不呼叫。

### 快捷鍵的鍵名

`Preferences.voice.hotkey` 的鍵名由 cm-model 定義與驗證（`crates/cm-model/src/preferences/voice/hotkey.rs`），殼把它們對到平台的按鍵：

- 單一修飾鍵（`kind: "single"`）：`LeftOption`、`RightOption`、`LeftCommand`、`RightCommand`、`LeftControl`、`RightControl`、`LeftShift`、`RightShift`、`Fn`、`RightAlt`。Windows 上 Option 是 Alt、Command 是 Win（`RightAlt` 與 `RightOption` 同一個鍵）；`Fn` 只有 Mac 收得到。
- 一般按鍵（單一或組合鍵的 `key`）：`A`–`Z`、`0`–`9`、`F1`–`F24`、`Space`、`Tab`、`Enter`、`Backspace`、`Delete`、`Insert`、`Home`、`End`、`PageUp`、`PageDown`、`ArrowUp`、`ArrowDown`、`ArrowLeft`、`ArrowRight`、`Minus`、`Equal`、`LeftBracket`、`RightBracket`、`Backslash`、`Semicolon`、`Quote`、`Comma`、`Period`、`Slash`、`Backquote`、`PrintScreen`、`ScrollLock`、`Pause`。以美式鍵盤的位置為準（Mac 的虛擬鍵碼、Windows 的 VK）。Mac：`Insert` 是 Help 鍵，`PrintScreen`／`ScrollLock`／`Pause` 是同位置的 F13／F14／F15，沒有 F21–F24。
- 組合鍵的 `modifiers`：Mac 的 `command`、`option`、`control`、`shift`，或 Windows 的 `ctrl`、`alt`、`shift`、`win`（同一組裡選 1–4 個）；不分左右。另一個平台的名稱照樣對到同一個修飾鍵（`command`＝`win`、`option`＝`alt`、`control`＝`ctrl`）。
- 這台電腦沒有的鍵（Windows 上的 `Fn`、Mac 上的 F21–F24）改用平台預設（Mac 右 Option、Windows 右 Ctrl），記錄一則警告。
- 單一修飾鍵不吞任何按鍵；單一一般按鍵與組合鍵的觸發鍵被吞掉，不送進目前的 App。Windows 上單一的 Alt 或 Win 鍵按下時，殼另外送一個沒有用途的按鍵（VK 0xE8），免得放開時打開 App 的選單列或「開始」功能表。

### 膠囊視窗

- 標籤 `voice-capsule`，載入 `capsule.html`（介面另一個 Vite 入口，參數見下一點；外觀是「跟隨系統」時殼不帶 `theme`，重新載入完成後殼再推一次目前的狀態）。透明、無邊框、永遠在最上層、不取得焦點、不出現在 Dock／工作列、所有桌面空間都看得到。頁面以透明背景鋪滿視窗。
- 位置：每一段在第一次出現時選一次螢幕，之後同一段不換（卡片沿用同一個位置）。選有焦點的那個螢幕：Mac 以「輔助使用」讀最前面 App 有焦點的視窗（`AXFocusedWindow` 的位置與大小，每次呼叫最多等 0.25 秒），讀不到時改看視窗伺服器列出的、那個 App 最前面的一般視窗（`CGWindowListCopyWindowInfo`）；App 回答「沒有有焦點的視窗」（例如點了桌面）時不猜。Windows 以 `GetForegroundWindow` → `MonitorFromWindow`，前景是桌面（`Progman`／`WorkerW`）或縮到最小時不算。這些都不算時用滑鼠所在的螢幕。查詢在另一條執行緒做，不卡主執行緒。視窗放在那個螢幕工作區（扣掉選單列、Dock、工作列）的下方中央，底邊離工作區 16 點。
- 尺寸固定 528×320（邏輯像素）：膠囊（高 48、最寬 380）與失敗卡片（400×208）都在視窗底部中央、底邊離視窗底 56，四周留給光暈。Mac 以點直接設定 `NSWindow` 的 frame（tao 的 `set_position` 會用視窗目前所在螢幕的倍率換算實體像素，跨不同倍率的螢幕時放錯位置）；Windows 以實體像素 `SetWindowPos`，移到另一個倍率的螢幕時 tao 會依新倍率改尺寸，所以到位後再設一次、顯示後再設一次。
- 頁面的語言與外觀由網址帶入：`capsule.html?lang=<zh-TW|zh-CN|ja|en>&theme=<light|dark>`，是 App 目前的介面語言與外觀；省略 `lang` 時依系統語言，省略 `theme` 時依視窗外觀。兩者改變時，殼以新網址重新載入膠囊。
- 頁面依 `phase` 與 `text` 決定畫法：`failed` 而且 `text` 有值時是卡片（全文、「複製」、「關閉」），沒有全文時是小膠囊。小膠囊在 `done` 約 0.65 秒、`cancelled` 約 0.25 秒、沒有全文的 `failed` 約 2 秒後開始淡出，殼收起視窗前已經消失。
- 外觀（`src/capsule/aura/`）：一個 WebGL 片段著色器畫整個視窗——玻璃本體、沿著邊緣流動的虹彩光（琥珀、玫瑰、紫、藍、青，依沿邊長度均勻分布）、本體外的柔和光暈、左邊的光球與錄音時的三條聲波，文字仍是 HTML，並裁在著色器畫的本體形狀內。各階段的顏色、亮度、位置都是彈簧，跟著音量（`level`）與階段平滑變化：錄音時光暈隨聲音膨脹、聲波擺動，大聲時有細小光點升起；辨識中是繞邊緣的一道光；潤色中是斜掃過玻璃的光帶與「潤色中」字上的流光；完成時收成薄荷綠、閃一下後淡出；失敗偏紅、4 秒後靜止；取消時褪成灰色。每一段從光球長出本體，換階段時本體變形、文字交叉淡入淡出。沒有 WebGL 時畫一般的厚玻璃膠囊。
- 只在畫面上時才畫：殼在視窗出現與收起時執行 `window.__cmCapsuleShown = true|false; window.dispatchEvent(new CustomEvent("cm-capsule-shown", {detail: …}))`（頁面載入完成後再說一次）；藏起來時不跑任何畫面更新。錄音與處理中跟著螢幕更新率畫，到靜止（卡片）或淡出完就停；「減少動態」時不跑動畫迴圈，只在狀態改變時畫一張靜態的。
- 只在目標是其他 App（`target: "app"`）且 `showCapsule` 開著時出現；目標是 App 自己的輸入框時由輸入框自己顯示狀態。
- 啟用語音輸入時殼就先建好、隱藏著（macOS 建立 WebView 時會請系統把 App 叫到前面；在使用者按快捷鍵的當下才建會搶走目標 App 的焦點），關閉語音輸入時關掉。
- **沒有任何 capability**：膠囊頁面不能呼叫任何指令，也不能 `listen`（Tauri 的 `listen` 本身就要 `core:event:allow-listen`）。
  - 狀態由殼推進去：殼每次執行 `window.__cmVoiceState = <VoiceState>; window.dispatchEvent(new CustomEvent("cm-voice-state", {detail: window.__cmVoiceState}))`。頁面監聽 `window` 的 `cm-voice-state` 事件，掛上時先讀 `window.__cmVoiceState`（頁面載入完成後殼會再推一次目前的狀態）。
  - 卡片的按鈕以導覽表示：「複製」＝ `window.location.assign("https://voice-capsule.invalid/copy")`，「關閉」＝ `window.location.assign("https://voice-capsule.invalid/dismiss")`。膠囊視窗自己的導覽處理攔下這兩個網址、一律取消導覽，頁面不會離開。**複製由殼做**：殼把它自己保存的這一段全文（不是頁面送來的任何資料）以一般內容寫進剪貼簿，然後收起膠囊。頁面不能、也不需要碰剪貼簿。
  - 視窗平常不接收滑鼠（點擊穿透到底下的 App），包括光暈與四周的透明部分。卡片出現時，殼每 33 ms 看一次滑鼠位置，只有在卡片的範圍內才讓視窗接收滑鼠。
  - Mac：卡片不是「不啟用 App」的面板，按下卡片的按鈕會把 Claude Manager 叫到前面；複製或關閉後殼把焦點還給原本的目標 App。
- 收起：`done` 後約 1.2 秒、`cancelled` 後約 0.6 秒，狀態同時回到 `idle`；有全文的失敗卡片留到按「複製」或「關閉」、`voice_cancel`，或下一段真的開始（單一修飾鍵要過了 150 ms 的暫定才算，Option+[ 這類組合不會讓卡片消失）；沒有全文的失敗（例如麥克風被拒）以小膠囊顯示約 2.5 秒後收起，狀態留在 `failed` 直到下一個動作。
- 單一修飾鍵的按下先算「暫定」150 ms：這段時間內按了別的鍵（例如 Option+E）就當作沒發生，不出聲、不顯示、不呼叫 daemon，錄到的聲音丟掉；超過 150 ms、放開或再按一次才算數，`voice://state` 這時才出現 `recording`（錄音本身從按下就開始）。

## App 端的實作（`apps/desktop/src-tauri/src/voice/`）

| 模組 | 內容 |
|---|---|
| `hotkey/interpreter.rs` | 純邏輯：按鍵事件（按下、放開、重複、同時按住的修飾鍵）、滑鼠按鍵與捲動，加上這一段的狀態，決定開始（`Start`，單一修飾鍵是暫定）、結束、取消（Esc）、作廢（單一修飾鍵與別的鍵、按一下滑鼠或捲動一起用，例如 Option+E、⌘＋按一下），以及要不要吞掉這個按鍵；hook 聽不見一陣子後，依系統說的觸發鍵狀態補上遺失的放開。時間以毫秒傳入 |
| `hotkey/keys.rs` | cm-model 的鍵名對到 Mac 虛擬鍵碼與 Windows VK；修飾鍵分左右 |
| `hotkey/mac.rs` | 主動的 `CGEventTap`（session 層、head insert），聽按鍵、修飾鍵、滑鼠按下與捲動（滑鼠一律放行；捲動的慣性不算），專屬執行緒跑自己的 run loop；左右修飾鍵以 flags 的裝置位元（`NX_DEVICE*KEYMASK`）分辨。自己送的 Cmd+V 以來源程序或 `hotkey/posted.rs` 的登記認出、直接放行（見〈填入其他 App〉）。callback 只跑判斷並把決定送進 channel；被系統以逾時或使用者輸入停用時重新啟用，並以 `CGEventSourceFlagsState`／`KeyState` 看觸發鍵還按著沒有，按住說話的放開不會遺失。沒有「輔助使用」時不建立；每 5 秒看一次 tap 是否還開著、權限是否還在，被拿掉時狀態改成 `needsAccessibility`（`voice://access`） |
| `hotkey/windows.rs` | `WH_KEYBOARD_LL` 與 `WH_MOUSE_LL`（滑鼠一律放行），專屬執行緒的訊息迴圈；VK 本身就分左右（`VK_RCONTROL` 等）。修飾鍵與重複按下以 `GetAsyncKeyState` 的系統狀態判斷（Win+L、Ctrl+Alt+Del 或在系統管理員視窗放開時，hook 聽不到放開）。單一 Alt／Win，以及吞掉觸發鍵時按著 Alt 或 Win 的組合鍵，送 VK 0xE8 遮罩。自己送的按鍵（帶 `LLKHF_INJECTED` 的 VK 0xE8，或登記過的 Ctrl+V）直接放行。每 5 秒比對 `GetLastInputInfo` 與 hook 最後聽到的時間，系統看到輸入而 hook 超過 5 秒沒聽到（被 Windows 拿掉）時重新安裝 |
| `capture/` | cpal 的預設輸入裝置，在專屬執行緒建立、播放、釋放串流；音訊 callback 只把樣本轉成單聲道送出。多聲道時取這一段最大聲的聲道（介面的麥克風在第 1 軌時，平均會把聲音減半）。`resample.rs` 是 Blackman 視窗的 sinc 重新取樣（降頻時先濾掉新 Nyquist 以上的頻率），`convert.rs` 轉成 PCM16 LE、切成 160 ms（2,560 個樣本、5,120 位元組）的段落，每 50 ms 算一次音量 |
| `session/` | 唯一持有狀態的工作：開始時先錄進記憶體，同時 `voice.start`；之後依序送 `voice.audio`（`seq` 從 0）；結束時等送完再 `voice.finish`；`voice.partial`／`voice.polishing` 事件只採用目前這一段的。3 秒內麥克風完全沒送來樣本報 `microphone_silent`（降噪的虛擬麥克風會送全零，照樣算有聲音）；錄到一半麥克風被拔掉時，以已錄到的部分結束並處理；約 10 分鐘自動結束並處理；填入超過 5 秒（例如剪貼簿的擁有者遲遲不給資料）改成卡片（`paste_failed`），那次貼上之後不再寫剪貼簿也不再送按鍵 |
| `insert/` | 開始時記下目標：主視窗有焦點時是輸入框，否則是最前面的 App（Mac 另外以 AX 記下它有焦點的視窗；Windows 記下前景的頂層 HWND）。貼上見〈流程〉第 4 步；Mac 叫回的方式見〈填入其他 App〉（最多約 480 ms），Windows 以 `SetForegroundWindow`（不行時暫時 `AttachThreadInput`），最多等 500 ms。Mac 保存剪貼簿所有項目與型別的資料；Windows 保存全域記憶體格式（GDI 物件格式不存，`CF_BITMAP` 由 DIB 重建；超過 64 MiB 不存），寫入與還原的條件見〈填入其他 App〉。Mac 的 Cmd+V 用目前鍵盤配置裡按著 Command 會打出 v 的那個鍵（Dvorak、Workman 等不在美式位置；沒有拉丁字母的配置用美式位置），以 Text Input Sources 在主執行緒查。剪貼簿只在能完整複製時才還原：Windows 不讀不回應的擁有者，略過系統自己產生的格式（Unicode 文字之外的 `CF_TEXT`／`CF_OEMTEXT`／`CF_LOCALE`、有 DIBV5 時的 `CF_DIB`）、GDI 與私有格式（0x200–0x3FF）、OLE 的格式；兩邊都在 1.5 秒或 64 MiB 內複製不完就不還原。密碼管理工具的內容（Mac 的 `org.nspasteboard.ConcealedType`，Windows 的 `ExcludeClipboardContentFromMonitorProcessing`、`Clipboard Viewer Ignore`、`CanIncludeInClipboardHistory`）與 Mac 從別台裝置來的 Universal Clipboard 一律不還原。Mac 上最前面是 Claude Manager 自己但主視窗沒有焦點時，不貼（卡片，`target_gone`） |
| `overlay/` | 膠囊視窗，見上方〈膠囊視窗〉。`place.rs` 是選螢幕、下方中央與卡片範圍的純幾何；`mac.rs`／`windows.rs` 找焦點所在、讀滑鼠位置、放好並顯示。Mac 以 `orderFrontRegardless` 顯示（`NSStatusWindowLevel`，所有 Space 與全螢幕 App 上），Windows 以 `SW_SHOWNOACTIVATE` 加 `HWND_TOPMOST` |
| `permissions/` | Mac：`AVCaptureDevice` 的授權狀態與詢問（在主執行緒呼叫）、`AXIsProcessTrusted`；Windows：讀 `CapabilityAccessManager\ConsentStore\microphone`（裝置、使用者、桌面應用程式三個開關） |
| `mute/` | 錄音時靜音（見〈錄音時靜音〉）：`control.rs` 是不碰系統的判斷（只動原本沒靜音的、不重複靜音、先記錄再靜音、留下的記錄先恢復），`record.rs` 是 `app-voice/muted-output.json`（最多 8 KiB、驗證後才採用，讀不懂就刪），`mac.rs` 是 Core Audio，`windows.rs` 是 `IAudioEndpointVolume`；`mod.rs` 是專屬執行緒、App 結束與 panic 時的恢復 |
| `sounds.rs` | Mac `NSSound` 的 Tink／Pop，Windows `MessageBeep`；開始音的長度（靜音要等它播完） |
| `daemon.rs` | 所有 `voice.*` 呼叫與事件、偏好的讀取都在這裡 |

- Tauri 與 tao 的焦點行為（2026-12-10 讀 tao 0.37.1、tauri 2.12.3、tauri-runtime-wry 2.12.1、wry 0.57.0 的原始碼確認）：
  - wry 在 macOS 建立任何頂層 WebView 視窗時呼叫 `NSApplication.activate()`（`wkwebview/mod.rs`），所以膠囊在語音輸入開啟時就建好；macOS 14 起 `activate()` 是合作式的，App 在背景時通常不會搶到前面，和主視窗在登入時不搶焦點一致（這點未逐一實測）。
  - tao 的 `set_visible(true)`（Tauri 的 `show()`）是 `makeKeyAndOrderFront:`；`focusable(false)` 讓 `canBecomeKeyWindow` 回 NO，但 App 不在前面時 `orderFront` 不會蓋過前面 App 的視窗，所以改用 `orderFrontRegardless`。`set_focus()` 會 `activateIgnoringOtherApps`，從不呼叫。
  - Windows：`focusable(false)` 讓 tao 加上 `WS_EX_NOACTIVATE`，但顯示時仍用 `SW_SHOW`（除非建立時就帶 `focused(false)` 而且一建立就顯示），所以自己以 `SW_SHOWNOACTIVATE` 顯示。
  - 膠囊的導覽處理（`WebviewWindowBuilder::on_navigation`）在外掛的導覽檢查之前執行，回 `false` 就不再問外掛（`manager/webview.rs`）。
- 膠囊不算「有視窗開著」：`dock` 決定 Dock 圖示時跳過它，`tauri-plugin-window-state` 不存它的位置。

## 驗證

自動測試（`cargo test -p cm-desktop`，不碰硬體、不裝 hook、不寫剪貼簿）：快捷鍵判斷（自動、切換、按住、300 ms、組合鍵、單一修飾鍵與按鍵或滑鼠一起用時作廢、吞鍵、200 ms 防彈跳、結束後 400 ms、Esc、遺失的放開與 tap 恢復後補上的放開、暫停與 30 秒自動恢復、Windows 選單遮罩的判斷）、Windows 剪貼簿要複製哪些格式、Mac 不還原的剪貼簿、Mac 依鍵盤配置找 Cmd+V 的鍵、自己送的按鍵的登記（依序、只認一次、1 秒後失效）、剪貼簿是否還是我們寫的（序號＋標記＋文字）、錄音時靜音的判斷（只恢復原本沒靜音的、重複靜音、當機後恢復、裝置拔掉後回來、靜音失敗、結束後不再靜音）與記錄檔（讀不懂或過大就刪）、Core Audio 屬性代碼、`muteWhileRecording` 的預設與舊設定、最大聲的聲道、膠囊沒有任何指令與事件權限、鍵名對應、Mac 修飾鍵的左右判斷、重新取樣（長度、直流、同頻率逐點相同、語音頻率與理想訊號比對、會折疊的頻率被濾掉、分段與一次處理相同）、PCM16、160 ms 分段、音量、剪貼簿還原的判斷、膠囊的位置與動作網址、`VoiceState` 的欄位名稱。簽章檢查另有 `python3 -I -m unittest discover -s scripts/macos -p 'test_check_signing.py'`。

需要在實機手動確認（還沒做）：

**Mac**（用 `just install` 的正式簽章版，從「應用程式」開啟）

1. 設定打開語音輸入：按「授權」後出現「輔助使用」的系統詢問；允許後 2 秒內 `voice_permissions` 的 `hotkey` 變成 `active`，不必重開 App。
2. 第一次按右 Option：出現麥克風詢問、膠囊顯示 `microphone_requested`；允許後再按一次才開始錄音。選單列出現橘色麥克風指示。
3. 在「備忘錄」：按住右 Option 說話超過 0.3 秒放開＝結束並貼上；輕按一下＝開始，再按一下＝結束。貼上後約 0.75 秒剪貼簿回到原本的內容（先複製一張圖片，確認圖片也回來）。從 1Password 複製密碼後錄音貼上：密碼不會被放回剪貼簿。切到 Dvorak 與「Dvorak – QWERTY ⌘」各試一次：貼上的是文字，不是 Cmd+K。
   - 貼進微信（用不重要的帳號或「檔案傳輸助手」）：文字進輸入框、沒有自動送出，多段文字的換行留在輸入框裡；之後幾天帳號沒有被限制。
   - 貼上之後沒有自己開始新的錄音、快捷鍵照常可用（快捷鍵設成右 ⌘ 時也試一次）。
4. 錄音時靜音：Apple Music 或瀏覽器播放音樂時開始錄音，聽到開始音後音樂停止；結束時音樂回來、再聽到結束音。原本就靜音的 Mac 錄完仍是靜音；音量不變。錄音中按 Esc、或麥克風被拔掉，音樂都回來。錄音中強制結束 App（活動監視器）後重開：音樂回來。錄音中拔掉藍牙耳機：錄完喇叭有聲音；耳機再接上後的下一次錄音前恢復成未靜音。設定關掉「錄音時將其他聲音靜音」：錄音時音樂照常。
5. 右 Option+E 打出 ´、按著右 ⌘ 點一下、按著右 Option 捲動：沒有聲音、沒有膠囊、沒有任何 `voice.*` 呼叫（`gui.log`、daemon 記錄）。失敗卡片還在時按右 Option+[：卡片留著。
6. 組合鍵（例如 ⌘⇧Space）：觸發鍵沒有送進 App；只按 ⌘Space 照常打開 Spotlight。設定頁錄製快捷鍵時按目前的快捷鍵：頁面收到按鍵、沒有開始錄音；切到別的 App 後快捷鍵立刻恢復，停在錄製畫面不動 30 秒後也恢復。
7. 錄音或處理中按 Esc：取消，Esc 沒有送進 App；閒置時 Esc 照常。
8. 膠囊：出現時目標 App 的游標與焦點不變（打字繼續進目標 App）、點擊穿透、在全螢幕 App 與其他 Space 上看得到、多螢幕時出現在最前面 App 有焦點的視窗所在的螢幕（點了桌面時是滑鼠所在的螢幕），錄到一半移動視窗或滑鼠不會換螢幕，兩個螢幕倍率不同（Retina 與 1x）時位置與大小正確；光暈與卡片四周的透明部分不擋點擊；主視窗關著且「在背景執行時隱藏 Dock 圖示」開著時，膠囊出現不會讓 Dock 圖示回來。
9. 在密碼欄位（例如「終端機」的 `sudo` 提示或 Safari 的密碼欄）：不貼，膠囊變成卡片；「複製」把全文放進剪貼簿、膠囊收起，焦點回到原本的 App；「關閉」只收起。
10. 錄音中切到別的 App 再結束：先叫回原本的 App 再貼；原本的 App 已結束時顯示卡片（`target_gone`）。
11. App 自己的對話輸入框：麥克風按鈕錄音、結果插在游標處、不送出；主視窗在前時按快捷鍵，結果進有焦點的輸入框，膠囊不出現。
12. 沒有麥克風：`microphone_missing`；錄到一半拔掉 USB 麥克風：以已錄到的部分處理並貼上；Krisp 等降噪麥克風在安靜的房間不會被當成沒聲音。錄滿 10 分鐘自動結束並處理。
13. 在剪貼簿裡放 Excel 的一大片儲存格後錄音貼上：5 秒內一定貼上或出現卡片，之後快捷鍵照常可用。
14. 在系統設定把 Claude Manager 從「輔助使用」移除：5 秒內 `voice://access` 的 `hotkey` 變成 `needsAccessibility`；按住說話時被系統停用 tap（例如長時間卡住）後放開，錄音照常結束。
15. `codesign -d --entitlements - "/Applications/Claude Manager.app"` 只有 `com.apple.security.device.audio-input`；`Contents/Helpers/Claude.app` 沒有。

**Windows**（在測試電腦）

1. 預設右 Ctrl：輕按、按住與 Esc 同 Mac；在「記事本」與 Windows 版微信貼上後剪貼簿還原（「Win+V 剪貼簿記錄」現在會留下這段文字，和 OpenLess 一樣），微信沒有自動送出。錄音時音樂停止、錄完回來（開始音在靜音前播完、結束音在恢復後播放）；原本靜音的電腦錄完仍靜音。
2. 單一右 Alt：放開後記事本的選單列沒有被叫出（VK 0xE8 遮罩）；左 Win 同樣不打開「開始」；組合鍵 Alt+Space、Win+Space 也一樣。按著右 Ctrl 點一下或捲動：不開始錄音。
3. 以系統管理員身分開記事本：不貼，卡片顯示 `elevated_target`；按卡片不會搶走焦點（`WS_EX_NOACTIVATE`）。
4. 設定 › 隱私權 › 麥克風關掉「讓桌面應用程式存取」：`voice_permissions` 的 `microphone` 是 `denied`，錄音失敗是 `microphone_denied`；「授權」打開麥克風隱私權設定。
5. 膠囊顯示時不出現在工作列與 Alt+Tab，不搶焦點，位置在前景視窗所在螢幕的下方中央、工作列之上（點了桌面時是滑鼠所在螢幕；含 100% 與 150% 兩個螢幕來回切換）；卡片四周的透明部分不擋點擊。
6. 長時間打字中，hook 沒有被 Windows 拿掉（回應夠快）；重新開機與登出後語音輸入仍正常。按著組合鍵的修飾鍵時按 Win+L 再解鎖：之後組合鍵與單鍵照常。
7. 剪貼簿是 KeePass 複製的密碼、或 4K 截圖時錄音貼上：密碼不放回；截圖放回（或在 1.5 秒內複製不完時保留結果文字，不會被清空）。Excel 的一大片儲存格：5 秒內貼上或出現卡片。

## 安全

- 新的信任邊界：使用者的聲音與文字送到使用者自己設定的第三方服務。金鑰只在 daemon 與鑰匙圈，不寫進記錄、設定備份與錯誤訊息；網址只記主機名。
- 模擬按鍵只送 Cmd+V／Ctrl+V，不送任意輸入；目標是密碼欄位（安全輸入）時不貼。送出的事件不帶我們自己的標記（比照 OpenLess）。
- 語音文字以一般剪貼簿內容寫入（比照 OpenLess，不再標成暫時內容）：剪貼簿管理工具、Win+V 記錄與通用剪貼簿可能留下它。
- 錄音時靜音只動預設輸出裝置的靜音開關，不碰別的 App；記錄檔只有裝置 UID／端點 id 與開關編號。
- Windows 無法貼進以系統管理員身分執行的視窗（UIPI）：改顯示卡片。
- 錄音只在快捷鍵或按鈕觸發後進行，膠囊與提示音讓使用者知道正在錄音。
