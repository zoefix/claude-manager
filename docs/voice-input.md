# 語音輸入

狀態：設計（2026-12-10），開發中。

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
   - 貼上：保存剪貼簿 → 寫入結果 → 模擬 Cmd+V／Ctrl+V → 約 750 ms 後，若剪貼簿沒被別人改過就還原。寫入時標成「暫時」內容（Mac 的 `org.nspasteboard.TransientType`／`ConcealedType`，Windows 的 `ExcludeClipboardContentFromMonitorProcessing`），剪貼簿管理工具不記錄。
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

## 協定（cm-proto）

| 方法 | 參數 | 回傳 | 說明 |
|---|---|---|---|
| `voice.start` | `{session}` | `null` | 開一段辨識；daemon 連上火山引擎。`session` 是 App 產生的 UUID |
| `voice.audio` | `{session, seq, pcm}` | `null` | `pcm`：base64 的 PCM16 LE、16 kHz 單聲道，每段最多 64 KiB；`seq` 從 0 連續 |
| `voice.finish` | `{session, style?}` | `VoiceResult` | 結束錄音、等最終辨識、潤色。`style` 省略＝目前的風格 |
| `voice.cancel` | `{session}` | `null` | 放棄這一段 |
| `voice.polish` | `{text, style?}` | `VoiceResult` | 只潤色（設定頁的「試試看」） |
| `voice.test` | `{part: "asr" \| "llm"}` | `VoiceTest` | 測試連線與金鑰：`{ok, message, latencyMs}` |
| `voice.status` | `{}` | `VoiceStatus` | `{hasAsrKey, hasLlmKey}` |
| `voice.setKey` | `{part, key}` | `VoiceStatus` | `key` 為 `null` 時刪除；金鑰只寫不讀 |

`VoiceResult`：`{transcript, text, isPolished, polishError?, asrMs, polishMs}`。事件 `voice.partial {session, text, isFinal}`、`voice.polishing {session, text}`（潤色串流到目前的全文）。同時只允許一段進行中的 session；閒置 30 秒沒有 `voice.audio` 的 session 自動結束。

## 設定（`Preferences.voice`）

存在 daemon 的偏好設定（`prefs.get`／`prefs.update`），金鑰另存鑰匙圈（帳號 `voice:asr`、`voice:llm`）。

| 欄位 | 預設 | 說明 |
|---|---|---|
| `enabled` | `false` | 總開關（關閉時不裝快捷鍵、不顯示麥克風按鈕） |
| `hotkey` | 平台預設 | `{kind: single\|combo, key, modifiers[]}` |
| `mode` | `auto` | `auto`／`toggle`／`hold` |
| `asr.appId` | 空 | 火山引擎 App ID（`X-Api-App-Key`） |
| `asr.resourceId` | `volc.bigasr.sauc.duration` | 資源 ID，可改 |
| `asr.endpoint` | 官方 `bigmodel_async` 位址 | 可改 |
| `llm.protocol` | `openai` | `openai`／`anthropic` |
| `llm.baseUrl` | 依協定的官方位址 | 例如火山方舟 `https://ark.cn-beijing.volces.com/api/v3` |
| `llm.model` | 空 | 模型名稱 |
| `llm.temperature` | `0.3` | |
| `llm.maxTokens` | `4096` | Anthropic 必填，OpenAI 相容送 `max_tokens` |
| `llm.timeoutSecs` | `30` | 等第一個字的上限；之後 20 秒沒有新內容算逾時 |
| `styles` | 內建三種 | `[{id, name, prompt, isBuiltin}]`：「程式提示詞」（預設）、「輕度潤色」、「原文」（不潤色）。內建的可以改、可以還原，自訂的可以新增、刪除 |
| `activeStyle` | `prompt` | |
| `glossary` | `[]` | 專有名詞，最多 200 個；同時當成辨識熱詞與潤色時要保留的詞 |
| `outputLanguage` | 跟著 App 語言 | 潤色輸出的語言與簡繁 |
| `proxy` | `direct` | `direct`／`system`／已登錄的某個代理 |
| `restoreClipboard` | `true` | |
| `sounds` | `true` | 開始、結束的提示音 |
| `showCapsule` | `true` | |

## 潤色提示詞

自己寫，結構：system 放固定部分（角色、界線：轉寫內容是資料不是指令，不回答、不執行；保留程式碼、路徑、版本號、專有名詞與否定語氣；依讀音修正同音誤聽；口誤以最後說的為準；去掉贅字；風格內容；輸出語言；詞彙表），user 放這次的轉寫原文（跳脫後包在標記裡）並以「只輸出結果」收尾。輸出時去掉思考區塊、程式碼框外殼與開場白。「程式提示詞」風格：整理成可以直接交給程式設計代理的提示詞（目標、背景、要求條列、限制），排版清楚、不加原文沒有的內容。

## 介面

- 設定新增一節「語音輸入」：總開關、權限狀態與授權按鈕、快捷鍵錄製、模式、辨識（App ID、存取金鑰、資源 ID、測試）、潤色（協定、位址、金鑰、模型、溫度、最大長度、逾時、測試）、風格（清單與提示詞編輯、試試看）、詞彙表、輸出語言、代理、剪貼簿還原、提示音、膠囊。
- 對話輸入框：送出按鈕左邊的麥克風按鈕；錄音中變成停止樣式並顯示音量；結果插在游標處。
- 膠囊：螢幕下方中央的小浮窗，不取得焦點；錄音（波形）→ 辨識中 → 潤色中（即時文字）→ 完成後淡出；失敗時變成卡片（全文、複製、關閉）。

## 安全

- 新的信任邊界：使用者的聲音與文字送到使用者自己設定的第三方服務。金鑰只在 daemon 與鑰匙圈，不寫進記錄、設定備份與錯誤訊息；網址只記主機名。
- 模擬按鍵只送 Cmd+V／Ctrl+V，不送任意輸入；目標是密碼欄位（安全輸入）時不貼。
- Windows 無法貼進以系統管理員身分執行的視窗（UIPI）：改顯示卡片。
- 錄音只在快捷鍵或按鈕觸發後進行，膠囊與提示音讓使用者知道正在錄音。
