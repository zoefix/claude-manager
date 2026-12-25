# 代理協定與 Xray-core

狀態：設計定案，實作中（2026-11-16，分支 `feat/proxy-protocols`，預計 0.1.31）。

帳號的出口代理除了 SOCKS5，還支援 HTTP(S)、Shadowsocks、VMess、VLESS、Trojan、Hysteria 2 與 WireGuard。單獨的 SOCKS5（沒有前置節點，也不先經過別的代理）照舊由閘道直接連；其他協定，以及前面還有一段的 SOCKS5，交給 App 內附、未經修改的 [Xray-core](https://github.com/XTLS/Xray-core)，在這台電腦上由 daemon 啟動，閘道再經它出去。

## 協定

| 協定 | 走法 | 備註 |
|---|---|---|
| SOCKS5 | 閘道直連（原生） | `socks5://`、`socks://`、`socks5h://`、`host:port[:user:pass]` |
| SOCKS5 經前置節點 | Xray-core | 前置節點寫在貼上的 Xray outbound JSON 裡，見〈SOCKS5 經前置節點〉 |
| 任何協定，先經過另一個代理 | Xray-core | 選一個已存的代理，見〈先經過哪個代理〉；這台電腦用 UDP 連的不行 |
| HTTP、HTTPS | Xray-core | CONNECT 代理 |
| Shadowsocks | Xray-core | AEAD（`aes-128-gcm`、`aes-256-gcm`、`chacha20-ietf-poly1305` 等）與 2022（`2022-blake3-*`） |
| VMess、VLESS、Trojan | Xray-core | 傳輸層 RAW（TCP）、XHTTP、WebSocket、HTTPUpgrade、gRPC、mKCP；安全層 TLS（uTLS 指紋）或 REALITY；VLESS 的 Vision 流控 |
| Hysteria 2 | Xray-core | QUIC（UDP）；salamander 混淆、跳埠 |
| WireGuard | Xray-core | 第三層隧道；名稱在隧道裡解析（見〈保證〉） |

Xray-core 沒有的協定不支援：TUIC、AnyTLS、Snell、ShadowTLS、Hysteria（第 1 版）、SSH、NaiveProxy、Tor。

## 連結怎麼讀

使用者貼上分享連結或一段 Xray outbound JSON，`cm-proxy-link` 解析成：

- **看得到的部分**：協定、節點的 host:port、名稱，以及一段不含機密的簡述 `detail`（例如「REALITY · Vision」「XHTTP · TLS」「QUIC · salamander」）。UUID、密碼、金鑰、short id、帶 token 的路徑一律不進簡述。
- **機密的部分**（`CoreSpec`）：Xray 設定片段 `{"outbounds":[…]}`，入口的 outbound 標成 `proxy`；片段內的串接只能用 `proxySettings` 或 `sockopt.dialerProxy` 指向片段裡的其他 outbound。不能有 freedom、blackhole、dns、loopback 等 outbound，不能綁介面或位址。壓縮後最多 1536 bytes。

讀得懂的連結：`vless://`、`vmess://`（v2rayN 的 base64 JSON 與標準格式）、`trojan://`、`ss://`（SIP002 與舊式 base64）、`hysteria2://`／`hy2://`、`http(s)://`、`socks5://` 等、`wireguard://`，參數依 [XTLS 的分享連結標準](https://github.com/XTLS/Xray-core/discussions/716)。每個參數怎麼對到 Xray 的欄位寫在 `crates/cm-proxy-link`；Xray-core 做不到的參數（例如已移除的 `allowInsecure`，JSON 裡設成 `true` 也算）直接拒絕並說明，不默默忽略。

貼上 JSON 時，伺服器照 Xray 的讀法取：直接寫在 `settings` 裡的 `address` 優先，其次是協定自己的清單（VLESS、VMess 是 `vnext`，Trojan、Shadowsocks、HTTP、SOCKS 是 `servers`）；別的協定的清單不算。介面顯示的就是實際連線的伺服器。

XHTTP 的 `downloadSettings` 只能是另一條 XHTTP 連線，`network`（或 `method`）與 `address` 都要寫：Xray-core 一律用 XHTTP 開這條下載連線，寫成別的傳輸、沒寫（等於 RAW）或沒有位址，它在第一次連線時就會結束，所以先拒絕。`security` 只能不寫、留空、`none`、`tls` 或 `reality`。

設定名照 Xray 的讀法比對：它解碼 JSON 時不分大小寫，U+017F 與 U+212A 也算 `s` 與 `k`，底線與連字號則算不同的名稱。`crates/cm-proxy-link/src/names.rs` 先把每一層認得的名稱改成 Xray 的寫法（標頭對照表除外），之後的檢查、簡述與儲存都用改好的這一份；同一個物件裡同一個設定寫了兩次就拒絕。程式要找新的設定時，名稱要加進那份清單；測試會掃過原始碼，確認用到的設定名都在清單裡。

## SOCKS5 經前置節點

靜態 IP 的供應商多半只給一台 SOCKS5（`ip:port:user:pass`）。要先經過自己的節點、再從那台 SOCKS5 出去，可以把兩者各存成一個代理，在「先經過」裡選（〈先經過哪個代理〉）；也可以貼上兩段 outbound，存成一個代理，出口那一段的 `dialerProxy` 寫前置節點的 `tag`：

```json
{"outbounds":[
  {"protocol":"socks","tag":"static-ip",
   "settings":{"address":"203.0.113.10","port":1080,"user":"alice","pass":"…"},
   "streamSettings":{"sockopt":{"dialerProxy":"front"}}},
  {"protocol":"shadowsocks","tag":"front",
   "settings":{"address":"ss.example.com","port":8388,"method":"aes-128-gcm","password":"…"}}
]}
```

- **出口是哪一段**：沒有別段經過它的那一段，和順序、名稱無關，前置節點的 `tag` 可以是用戶端預設的 `proxy`。前置節點可以是任何支援的協定，也可以再經過下一個，最多 8 段；舊寫法 `proxySettings` 也接受。
- **誰去連**：單獨的 SOCKS5 照舊由閘道直連，只有帶 `dialerProxy` 的交給 Xray-core：它連前置節點，再經前置節點連那台 SOCKS5。出口自己的主機名稱交給前置節點解析，目的地的名稱原樣交給出口，兩者都不在主機上解析；WireGuard 的 `endpoint` 例外，見〈絕不繞過前置節點〉。
- **看得到的部分**：協定仍是 `socks5`，位址是出口的位址，簡述是 `chained`（出口自己有 TLS 時是 `TLS · chained`），介面寫成「經前置節點」。前置節點的協定與位址不顯示。
- **一台伺服器、一組帳密**：直接寫在 `settings` 裡，或 `servers` 只有一台、`users` 最多一組。帳密的欄位是 `user` 與 `pass`；Xray-core 不讀 `username`、`password`，會變成不帶帳密去連，所以貼上時就拒絕。前置節點是 SOCKS5 時，貼上也照這一條檢查；以前存著的節點不重新要求。
- **不用 `mux`**：貼上的 SOCKS5（出口或前置節點）帶 `mux` 時會去掉。它把多條連線併成一條，要伺服器也是 Xray 才拆得開。
- **DNS 與 UDP**：和單獨的 SOCKS5 一樣。Linux 的 DNS 查詢由閘道改用 TCP，走完兩跳去問；其他 UDP 一律回 ICMP 不可達。閘道從不用 SOCKS5 的 UDP ASSOCIATE，出口不支援 UDP 也沒有影響。
- **改設定**：名稱可以直接改；位址、帳密與前置節點都屬於那段 JSON，要改就整段重貼。

### 絕不繞過前置節點

記錄（簡述 `detail`）與鑰匙圈（`proxy-core:<uuid>`）說的要一致，`proxy_upstream::saved_core` 是唯一決定的地方，連線、改位址或帳密、備份與帳號副本都問它：

| 簡述 | 存著的節點 | 結果 |
|---|---|---|
| 沒有 | 沒有 | 單獨的 SOCKS5，閘道直連 |
| 有 | SOCKS5 經前置節點 | 經 Xray-core |
| 有 | 沒有，或是別的協定 | 拒絕：`proxy_link_invalid`（`front_unclear`），不連線 |
| 沒有 | SOCKS5 經前置節點，或讀不懂 | 同上 |
| 沒有 | 別的協定 | 以前換成 SOCKS5 時沒刪掉的節點：照舊直連，記一行警告 |

換成單獨的 SOCKS5 時（編輯或還原備份），先確定節點已從鑰匙圈刪掉才存記錄，刪不掉就不改。

XHTTP 另外開的下載連線（`downloadSettings`）也要經過前置節點：Xray-core 預設不讓它跟著 `dialerProxy` 走，會從這台電腦直接連出去。貼上的節點還有下一段時，存的時候會在它的 `sockopt` 寫上 `penetrate`，兩條連線就都走前置節點。所有協定都一樣。這項規則之前存的節點，存著的內容不變，啟動 Xray-core 時才補上（`CoreSpec::engine_json`）。

WireGuard 要先經過前置節點、`endpoint` 又寫主機名稱時，Xray-core 在這台電腦上查它的 IP，再經前置節點連過去；查詢本身不經前置節點。不想讓這台電腦用的 DNS 看到這個名稱，就直接寫 IP。

## 先經過哪個代理

代理可以先經過另一個已存的代理再連出去：這台電腦 → 前置 → 出口。出口是帳號選的那一個，前置是先經過的那一個；前置自己也可以有前置，整條叫路線。新增或編輯代理時選「先經過」；命令列只能在新增時給：`cm proxy add … --front <代理>`。

### 怎麼存

- 只記「先經過誰」：`proxies.front_id`（migration 0078）指向前置，空的就是直接連線。前置的位址與機密只在它自己那裡存一份，所以改了前置，經過它的代理都跟著變。
- 隱藏代理沒有前置，也不當前置，由資料表的 CHECK 與 trigger 擋下。
- 貼上的 JSON 自帶前置節點（簡述有 `chained`）是代理自己的一部分，和 `front_id` 無關。兩者可以並存：這台電腦 → 選的前置 → 自帶的前置節點 → 出口。

### 路線怎麼接

帳號、SSH 路線、語音輸入、代理檢查、匯出帳號與公司代理的複製，都從 `proxy_upstream::load` 取得怎麼連：

- **沒有前置**：和沒有這個功能時一模一樣，單獨的 SOCKS5 由閘道直連，其他各自一個節點。
- **有前置**：`CoreSpec::join` 把每一段的 outbound 從出口排到最外面的前置，各自的 `dialerProxy` 指向下一段，合成一個節點交給一個 Xray-core；只有最外面那一台由這台電腦直接連。單獨的 SOCKS5 在路線裡寫成 `socks` outbound；XHTTP 的下載連線一律寫上 `penetrate`，以前存的節點也是。接好的節點照樣通過所有檢查，但不儲存，所以不受 1536 bytes 限制。
- **一條路線一個 Xray-core**，以（出口的代理 id、接好內容的雜湊）為單位：同一個前置給三個出口用，就是三個。
- **絕不繞過前置**：任何一段讀不出來、繞圈或太長，都回報錯誤、不連線，不會改成直接連出口。單獨的 SOCKS5 讀不到帳密時照舊會去試，因為伺服器會拒絕；在路線裡看不到這個拒絕，所以也是錯誤，參數 `proxy` 是少了帳密的那一段。
- **改到一半也不繞過**：機密在鑰匙圈、記錄在資料庫，是先後寫入的。一次儲存同時換了節點與前置時，先存前置，再換節點，最後存其餘欄位；沒存成就先放回節點，再放回前置，節點放不回去時前置留著。讀的一方讀完機密後再核對一次記錄，變了就重讀，所以不會拿舊記錄（沒有前置）去連新節點。

### 名稱、DNS 與 UDP

- 這台電腦只解析它直接連的那一台（最外面的前置）的主機名稱。從那裡往出口，每一台的名稱由前一台解析，目的地的名稱原樣交給出口。前一台是 WireGuard 時，名稱經它的隧道查（〈保證〉）。例外是自帶前置節點的 WireGuard：`endpoint` 寫主機名稱時，仍在這台電腦上查（〈絕不繞過前置節點〉）。
- Linux 的 DNS 查詢由閘道改用 TCP，走完整條路線、從出口問出去；其他 UDP 一律回 ICMP 不可達。和沒有前置時一樣。

### 不能選的情況

新增代理、換前置或換連結時，daemon 檢查它自己和所有經過它的代理的路線，不合就回 `proxy_front_invalid`，什麼都不改。`reason` 是原因，`proxy` 是路線不合的那一個：

| `reason` | 規則 |
|---|---|
| `loop` | 不能繞回自己 |
| `too_many` | 前面最多 4 個代理（`limit`），前置的前置也算 |
| `servers` | 整條路線最多 8 台伺服器（`limit`），自帶的前置節點也算 |
| `udp` | 這台電腦用 UDP 連的代理不能有前置：Hysteria 2、WireGuard、mKCP，以及 `alpn` 只有 `h3` 的 XHTTP（只有下載連線這樣也算）；自帶前置節點的，看最外面的那個前置節點。前置不一定帶得了 UDP，例如 HTTP 代理就不行。它們自己可以當前置 |

隱藏代理不能選，回 `proxy_managed`。介面不列出會繞圈、太長與隱藏的代理。

### 改了前置誰會斷線

改一個代理，影響的是它自己和所有直接或間接經過它的代理：用到其中任何一個的執行中帳號與 SSH 路線立刻改走新的路線，舊連線全部中斷，不需要重新啟動。換掉、加上或拿掉前置也一樣。儲存前，介面寫明會中斷哪些帳號。只改名稱時接好的內容不變，帳號不會斷線。

### 測試連線怎麼分段

`proxy.test` 與 `proxy.testDraft` 先測整條路線，成功就結束。Xray-core 在連出去之前就回報連線成功，整條不通時只看得到連線斷掉。所以失敗是 `proxy_unreachable` 或 `proxy_timeout`、路線又不只一台伺服器（自帶的前置節點也算）時，再查是哪一段，最多多花 10 秒。`exit_ip_unavailable` 不查：有查詢服務回應過，表示每一台都通。

- 從出口那一端去掉 1 台、2 台……，剩下的部分各用一個短命的 Xray-core，同時各查一次出口 IP（只問平常的三個服務，不問 `claude.ai`）。
- 出口是單純的 SOCKS5（外面沒有 TLS 或其他傳輸）時，再經前面那幾台連到它，用帳密登入一次。帳密只經過前面那幾台，和平常使用時一樣。

| 前面那幾台 | 登入出口 | 結論 |
|---|---|---|
| 不通 | 沒有回應 | `proxy_front_unreachable`：壞的是從這台電腦往外數，第一台不通的 |
| 通 | 沒有回應 | `proxy_exit_unreachable` |
| 不論 | 帳密被拒 | `proxy_auth_failed` |
| 不論 | 成功 | `proxy_exit_no_internet`：出口自己連不上網際網路 |

- 出口是其他協定時沒有登入這一步，只分得出是前面不通還是出口不通。
- 參數 `proxy` 是出口（草稿是 `主機:連接埠`）；`front` 是壞掉的那個前置，出口沒有回應時是緊鄰出口的前置。前置自帶的前置節點壞了，算在那個前置名下；出口自帶的沒有名稱，那時沒有 `front`。
- 時間到了就用已經知道的下結論，還下不了結論時回原來的錯誤；Xray-core 起不來時是 `proxy_core_failed`。隱藏代理不分段。

### 刪除

- 還有代理經過它時不能刪除：`proxy_in_use`，參數 `proxies` 是那些代理的名稱。
- 刪除帳號時選了「一併刪除代理伺服器」，而還有代理經過它，就留下它，只刪除帳號。

### 備份、匯出帳號與公司代理

- **備份**：每個代理多一個 `front`。有任何代理設了前置時才寫 version 4；讀取時檢查前置在同一份備份裡、不繞圈、前面不超過 4 個，也沒有隱藏代理，不合就是 `backup_corrupt`。還原後，不在備份裡的代理若因此前面超過 4 個，整份不還原（`proxy_front_invalid`）。
- **匯出帳號**：副本只帶一個代理，所以寫進接好的整條路線，格式就是自帶前置節點的代理：SOCKS5 出口是 schema 5，其他協定是 schema 4。前置的密碼也在加密的檔案裡，匯出畫面會寫明。匯入後是一個自帶前置節點的代理，沒有 `front_id`。接好的超過 1536 bytes 時匯入的電腦存不下，寫檔之前就拒絕：`proxy_front_invalid`（`export_size`）。
- **公司代理的複製**：帳號開始由公司管理時，隱藏的那一份是接好的整條路線。超過 1536 bytes 時和複製失敗一樣處理：帳號照樣鎖住，留在原來的代理，之後再試；日誌不含位址。

## 時區與語言跟隨代理

帳號的時區與語言預設跟著代理的出口。網頁看得到時區，所以它要和出口一致，也絕不能是這台電腦的（網頁會因此知道使用者在哪裡）。查出口、決定時區、寫進 Linux 都由 daemon 做，App 有沒有開著都一樣。時區還沒由帳號現在這個代理的出口確認以前，帳號不會啟動；任何情況都不改用這台電腦的時區，也不拿 UTC 頂替。

### 帳號的四種狀態

| 狀態 | `region_follow` | `followProxyRegion` | 時區 | 語言 |
|---|---|---|---|---|
| 還沒定 | `NULL` | 沒有這個鍵 | 啟動前先等 App 說 | 不動 |
| 只跟時區 | `timezone` | 沒有這個鍵 | 跟隨 | 不動 |
| 時區和語言都跟 | `both` | `true` | 跟隨 | 跟隨 |
| 自己選 | `own` | `false` | 使用者的 | 使用者的 |

- **新帳號**（`instance.create`）：照 `followProxyRegion`。沒帶它時，給了 `timezone` 是自己選，沒給就是都跟。說 `false` 卻沒給 `timezone` 會被拒絕（`invalid_request`）：帳號沒有時區可用。
- **改設定**（`instance.update`）：`followProxyRegion` 是 `true` 時改成都跟，並立刻查出口（5 分鐘內查到過就直接用）；`false` 是自己選。沒帶它而給了新的 `timezone` 或 `locale`，也是自己選。時區還沒確認過的跟隨帳號要改成自己選，得一起給 `timezone`，否則同樣被拒絕：它現在的時區沒有人選過，也沒有代理確認過。帳號啟動中不能改時區與語言（`busy`），要先停止。
- **舊帳號**：0.1.66 與更早的版本只有 App 記得帳號有沒有跟隨，升級後是還沒定，等 App 把它記的告訴 daemon。帳號要啟動而還沒人說過時，最多等 10 秒，然後先當作只跟時區，原本的時區留在 `region_before`。之後 App 說是自己選的，就放回原本的時區；說是跟隨的，就改成都跟。

### 什麼叫已確認

`isTimezoneSettled` 是 `true` 有兩種情況：時區是自己選的，或者帳號**現在這個代理**的出口確認過它（`region_proxy_id` 就是帳號的 `proxy_id`）。

- 回到還沒確認：帳號換了代理；代理的位址、連結、帳密或前置變了，它經過的前置代理有這些改變也算；公司換了隱藏的代理。
- 代理只改名字不影響。帳號開始由公司管理、原本的代理換成內容相同的隱藏副本時也不影響：出口是同一個。

### 啟動時

- **還沒確認**：先查出口，查到才繼續。這在所有事之前，包括下載 Linux 映像與開啟終端機、Claude、Chrome，階段是 `checkingProxy`。查不到就隔 2 秒再查，之後每 5 秒一次，總共最多 45 秒（舊帳號等 App 說的時間也算在內）；停止帳號會立刻取消。再試也一樣的立刻失敗：帳密被拒、連結或前置不能用、鑰匙圈讀不出來。30 秒內查到過的直接用，所以同一個代理上接連啟動的帳號只查一次。
- **已確認**：Linux 照常啟動，同時查一次；在就緒以前查到的，就緒以前就套用。查不到不擋啟動，之後照〈執行中〉再查。
- **自己選**：不查。

不論哪一種，Linux 起來後都要真的換成帳號的時區才開放。沒換成就再給它幾次（馬上一次，之後隔 2、5、10 秒，合計最多 2 分鐘），還是不行就把 Linux 停掉，啟動失敗（`timezone_not_set`）。只有語言設不上時照常開放。

失敗時回的是代理本來的錯誤（`proxy_unreachable`、`proxy_timeout`、`proxy_auth_failed` 等）。代理能用、卻查不出它的出口在哪裡，才是 `proxy_location_unknown`；使用者可以再試一次，或自己選時區。只放行少數網站的代理會讓查詢逾時，看起來和不通一樣，所以 45 秒的最後 5 秒留給一個問題：代理到底連不連得上。SOCKS5 是經它連一次 `api.anthropic.com:443`，帳號只有 Codex 時是 `chatgpt.com:443`（只連線，不送資料；被它拒絕也算有回應），經 Xray-core 的用帳號閘道平常的探測。

### 以 Claude 看到的出口為準

有的代理按網站分流（例如 Clash、mihomo 的規則模式）：一般網站和 Claude 從兩個不同的國家出去。所以出口問兩邊：平常的查詢服務說一般網站看到的，`https://claude.ai/cdn-cgi/trace` 說 Claude 看到的。時區、語言與畫面上的出口都用 Claude 看到的那個。每個代理各有一份 `cm_instance::ExitWatch` 決定哪個算數、什麼時候問，只在記憶體裡。

- **只在有人經它用 Claude 時**：走這個代理的帳號裡只要有一個有 Claude，就照下面幾條，同一個代理上只有 Codex 的帳號也用 Claude 看到的出口。都只有 Codex 時，一般網站看到的就是出口，`claude.ai` 一次都不問（`region/claude.rs`）。還沒有帳號走的代理照其他帳號看：全部帳號都沒有 Claude 才不問。帳號加回或移除 Claude 以後立刻再查一次。
- **選了誰就只問誰**：新增帳號，或替一個帳號新增代理時，視窗說出替哪幾家測（`providers`），每一家各自知道要問誰：沒選 Claude 就不問 `claude.ai`，選了才問。換了選擇就重新測。這樣測到的只給那個視窗看；和走這個代理的帳號看的不是同一種出口時，不拿來改它們的時區。
- **照帳號的路去問**：帳號連網站時，名稱由閘道經代理問 resolver，代理只收到 IPv4 位址。分流的規則對名稱與位址可能不同，所以問 `claude.ai` 也這樣連（[instance.md](instance.md)〈出口 IP〉）。
- **盡量少問**：代理還沒問過、恢復正常、平常看到的出口變了、平常的查詢服務忽然都不回應，或使用者按測試時才問，其他時候一小時一次。每種情況問誰，見 [security.md](security.md)〈什麼時候會問誰〉。
- **看到以後**：平常的出口沒變，Claude 的就繼續算數；代理只放行 `claude.ai`、平常的一直沒有回應時也一樣。平常的出口變了就再問；問不到時，兩邊原本在不同國家的仍用 Claude 上次的，其他的用平常的。
- **還沒看到**：`claude.ai` 沒有回應或回了別的，就用平常的出口，不會因此把帳號擋在外面。時區已經確認過的帳號多等一下：`claude.ai` 連續三次沒有回應（隔 2、5 秒再試），才照平常的出口改時區；使用者替這個出口做的修正不用等。還沒確認的帳號不等它再試：最多多等第一次的 10 秒，就照平常的出口啟動。
- **畫面怎麼說**：兩邊在不同國家時（`ProxyCheck.isSplit`），帳號設定的「連線」用一句話說明：這個代理依網站分流、Claude 從哪個國家出去、時區以 Claude 的為準。同一個國家裡的分流不說，時區照樣用 Claude 的。

仍然看不出來的：

- Claude 還用別的主機（例如 `api.anthropic.com`）。代理把它們和 `claude.ai` 分到不同出口時，只看得到 `claude.ai` 的。
- 只有 Codex 的帳號：只知道一般網站看到的出口，不知道 OpenAI 看到的是不是同一個。
- 只有 Claude 的出口換了、平常的沒換：一小時內，或按測試時才知道。
- 依時間或每條連線換出口的代理：看到的只是問的那一次。

### 怎麼決定時區與語言

依序採用第一個有答案的：

1. 使用者替同一個出口位址做的修正（`proxy_location_override`）。出口換了位址，修正就不算；代理沒有分流時，替一般網站看到的位址做的也算，畫面也照樣顯示（`ProxyCheck.othersIp`），改了城市再存仍記在原來那個位址。
2. 出口自己的時區，也就是位置服務回的 IANA 名稱。`UTC`、`Etc/GMT-9`、`CET` 這種不是地名的不算。
3. 只知道國家時用那個國家的：帳號現在的時區就屬於那個國家時不動，否則用那裡最多人用的。

Linux 不認得前兩條的名稱時，改用那個國家最多人用的。時區與國家都不知道，就是查不到（`proxy_location_unknown`）。語言照出口的國家，只有常見的 16 個國家有對應，其他國家與 Linux 沒有的語言維持原樣。各國的時區與語言在 `crates/cm-daemon/src/region/countries.rs`，App 的 `regionDefaults.ts` 要和它一致，由測試比對。

時區有舊名稱：Debian 把它們移到 `tzdata-legacy`，帳號的 Linux 沒有，Windows 上 App 的清單卻有 18 個只列舊名稱（例如 `Asia/Calcutta`）。所以交給 Linux 時一律換成現在的名稱（`region/zone_names.rs`），自己選的、更早的版本存下的、從備份還原的都一樣；帳號的設定仍是選的那個名稱。

### 執行中

- **立刻查**：Linux 起來時、帳號換了代理或代理的設定變了時、代理恢復正常時。
- **定時查**：有跟隨它的帳號在執行時，每 5 分鐘一次。查不到時隔 2、5、10、30、60 秒再查，之後回到每 5 分鐘一次。查不到不改時區，也不停止帳號：執行中換了代理的帳號，在查到以前照舊用原本的時區（下次啟動才會擋）。
- **一個代理同時只查一次**，結果給用它、跟隨它的每個帳號。App 裡按的測試（`proxy.test`）與 App 自己的檢查（`proxy.recheck`）查到的也算，帳號沒在執行也一樣；還沒儲存的設定（`proxy.testDraft`）不算，替別的程式助手測、看的不是同一種出口的也不算。
- **位置少問**：每次都查出口位址，同一個出口位址的位置一天只問一次。例外是只知道國家、而那個國家有好幾個時區：先用上面第 3 條的，再照查不到時的間隔問；沒有時區的答案留 1 分鐘，所以位置服務最多每分鐘被問一次。
- **套用**：時區變了立刻寫進執行中的 Linux（[instance.md](instance.md)〈時區與語系〉），之後開的工作階段都是新的。已經在跑的程式不會重開：開著的 Claude Code 可能要重新啟動才換成新的時區（沒有實測），Chrome 見 [browser.md](browser.md)。

### 問誰、給它什麼

都由這台電腦上的 daemon 經帳號的代理問（只信任內建根憑證），沒有一個是直接連的；代理不通就是查不到，不改走別的路。請求不帶 User-Agent 與 cookie：看不出是哪個程式，也不冒充別的程式。

| 問什麼 | 依序問 | 它知道什麼 |
|---|---|---|
| Claude 看到的出口 | `claude.ai`（〈以 Claude 看到的出口為準〉） | 只有連線從出口來 |
| 一般網站看到的出口 | Cloudflare、ipify、Amazon（[instance.md](instance.md)〈出口 IP〉） | 只有連線從出口來 |
| 出口在哪裡 | `ipwho.is`，沒有答案時 `get.geojs.io`（GeoJS） | 只有出口位址 |

位置服務合計每秒最多一個請求。公司管理的隱藏代理照樣查，但 log 與錯誤都不含它的位址、出口與名稱。

### 一直查不到的代理

有的代理只放行少數幾個網站。放行 `claude.ai` 就夠了：出口用它說的，位置服務連不到時照它說的國家決定時區。上面這些全都連不到，出口就永遠查不出來。這種帳號要自己選時區：選了以後不再查出口，也不再擋啟動。

## Xray-core 在哪裡跑、為什麼

```
Linux／SSH 路線／檢查 ─ 帳號閘道（cm-netstack）─ SOCKS5 ─ 127.0.0.1:<隨機埠> Xray-core ─ 節點
```

- **在主機，不在 Linux 裡**：VM 唯一的出口仍是帳號閘道；Linux 看不到節點的位址與機密。SSH 路線、代理檢查與出口 IP 查詢用同一個閘道，一份實作。
- **每個代理一個 Xray-core**：以（代理 id、設定的雜湊）為單位，所有用到它的帳號、SSH 路線與檢查共用，用到才啟動、最後一個使用者放開約 30 秒後停止。代理改了設定就是另一個 Xray-core；舊的等用它的人換過去才停。有前置的代理是整條路線一個（〈先經過哪個代理〉）。試連草稿（`proxy.testDraft`）與分段測試用自己的短命 Xray-core。
- **啟動方式**：程式在 daemon 旁邊（`xray`／`xray.exe`；開發版可用 `CM_PROXY_CORE` 指定）。macOS 用 `spawn_child`、Windows 用 job object，登記在 `ChildRegistry`，daemon 結束時一併結束；環境變數清空；設定只經 stdin 給（`xray run -c stdin:`，讀到 EOF 才開始，所以寫完要關掉 stdin），不出現在命令列或檔案。
- **設定只有一條路**：一個只聽 127.0.0.1 的 SOCKS 入站（`auth: password`，每次啟動隨機的 24 bytes 帳密，`udp: false`）加使用者的節點；唯一的路由規則把這個入站的所有連線交給節點，`policy` 只把每個等級的閒置上限設成一天（預設 5 分鐘會切斷閒著的連線）。沒有 freedom 或 direct outbound，沒有 `api`、`stats`、`dns`，不需要 geoip／geosite 檔，log 全關（`access`、`error` 為 `none`，`loglevel` 為 `none`）。
- **就緒**：寫完設定後約 20–40 ms 入站開始接受連線；5 秒內沒有完成 SOCKS5 握手就回 `proxy_core_failed`（找不到程式也是）。設定錯誤時程式以 23 結束、埠被占用時以 255 結束，各留一行原因。Xray-core 異常結束時，只要還有人用就以 1、2、5、10、30 秒的間隔重啟。
- **健康**：Xray-core 的 SOCKS 入站在連到節點之前就回 CONNECT 成功（REP 0x00），節點或目的地連不上時才把連線關掉。所以閘道對這類代理把「回了成功卻在任何回應前就關閉」當成失敗，探測目標（第一個 DNS resolver:53）這樣失敗就算代理故障，健康度才會變成 Down、背景探測才會啟動；出口檢查把它歸為 `proxy_unreachable`。

## 保證

- **閘道仍是唯一出口**：Xray-core 只接受閘道的連線，只經使用者的節點出去。
- **名稱不在主機上解析**：Linux 的名稱照舊交給節點（SOCKS5 ATYP 3 進 Xray-core，它原樣送給節點）。主機只解析它直接連的那個節點的主機名稱。WireGuard 必須自己把名稱變成 IP：Xray-core 用 outbound 的 `remoteDNS`（預設 1.1.1.1 等）經隧道查詢，不經主機的解析器。
- **Xray-core 不在就沒有網路**：沒有任何旁路；Xray-core 停了或重啟中，閘道的新連線一律失敗，健康度顯示 Down。
- **公司管理的隱藏代理不外洩**：位址與機密不進介面、日誌、資料庫、備份與報告；Xray-core 的輸出可能含伺服器、UUID、SNI、金鑰，只分類與計數，從不原樣寫進日誌。即使 log 全關，它啟動時仍會在 stdout 印版本與已棄用功能的警告。

## 已知限制

- **Xray-core 開的 socket**：除了 127.0.0.1 的 SOCKS 入站，Hysteria 2、WireGuard 與 mKCP 各有一個聽在所有介面隨機埠的 UDP socket（QUIC 與 WireGuard 本身的做法，只接受節點的封包）。
- **HTTPS 代理**：本機測試中，伺服器協商成 HTTP/2 時 Xray-core 的 HTTP outbound 連不上 Xray 自己的 HTTP 入站，協商成 HTTP/1.1 時正常。
- **帳號執行中的狀態分不出是哪一段**：路線不只一台伺服器時（經前置節點，或先經過別的代理），前置連不上、出口連不上、出口的帳密錯誤，看起來都是連不上（`proxy_unreachable`），因為 Xray-core 在連到出口之前就回報連線成功。測試連線才會分段（〈測試連線怎麼分段〉）。單獨的 SOCKS5 照舊分得出帳密錯誤。
- **mKCP**：Xray-core 26 把 mKCP 的偽裝標頭與 seed 移到 `finalmask`，舊伺服器可能需要 `mkcp-legacy` 遮罩；只驗證過新版對新版。
- 2026-11-16 在 macOS 以本機迴路驗證過 VLESS（REALITY＋Vision、TLS＋WebSocket、XHTTP＋REALITY、XHTTP＋TLS、gRPC、HTTPUpgrade、mKCP）、VMess（RAW、WebSocket＋TLS）、Trojan、Shadowsocks 2022 與 AEAD、Hysteria 2（有無 salamander）、WireGuard（隧道內 DNS）、SOCKS5 與 HTTPS 上游，並以使用者的真實 VLESS REALITY＋Vision 節點取得預期的出口 IP；Windows 上的執行要另外驗收。

## 機密與資料

- 資料表 `proxies` 多了 `protocol`（預設 `socks5`）與 `detail`（migration 0031）。單獨的 SOCKS5 沒有 `detail`，經前置節點的一定有。`front_id`（migration 0078）是先經過的代理的 id。隱藏代理維持 `protocol='socks5'`、`detail` 與 `front_id` 為空：協定本身也是資訊，有沒有前置節點由密封資料的版本決定。
- `CoreSpec` 存在系統鑰匙圈／認證管理員的 `proxy-core:<uuid>`，經前置節點的 SOCKS5 也是（兩段的帳密都在裡面）；單獨一台的 SOCKS5 帳密照舊在 `proxy:<uuid>`，先經過別的代理也一樣。接好的路線含每一段的機密，只在記憶體裡，經 stdin 交給 Xray-core。隱藏代理的密封資料多一種帶版本的格式，舊格式照樣讀得到，總長不超過 2048 bytes。
- **這台電腦上沒有存著**（設定從另一台電腦搬來，或鑰匙圈那一項被刪掉）和讀不出來是兩回事：都是 `keychain_failed`，前者帶 `reason: not_stored`，App 請使用者重新填一次，而不是解鎖鑰匙圈再試。SOCKS5 記著有帳密卻沒有存著時也一樣，不會不帶帳密去試；記錄本來就說不用帳密的照常直連。經前置節點的 SOCKS5 沒有節點時，照〈絕不繞過前置節點〉回 `front_unclear`。

## 相容性

- 帳號搬移檔：只有代理不是 SOCKS5 時才用 schema 4，SOCKS5 經前置節點時才用 schema 5（舊 App 會乾淨地拒絕）；單獨的 SOCKS5 照舊是 2／3。先經過別的代理時寫的是接好的路線，依出口的協定是 4 或 5。
- 備份：有非 SOCKS5 代理時才寫 version 2，有經前置節點的 SOCKS5 時才寫 version 3，有先經過別的代理的才寫 version 4（舊 App 會拒絕整份備份，不會還原成直連）；讀取四種都接受。
- 資料庫：認得前置節點與 `front_id` 的版本都帶 migration 0078。0.1.66 與更早的 App 沒有這個遷移，會拒絕打開這份資料庫，所以不會認不得前置而直接連出口。
- 跟不跟隨代理：`instances` 的 `region_follow`、`region_proxy_id`、`region_before` 在 migration 0079。既有的帳號三個都是空的，就是還沒定（〈帳號的四種狀態〉）。
- 公司的代理：0.1.31 由交付的 `WireAccount.proxyLink` 送來；0.1.32 起改由郵箱清單送（`POST /v1/monitoring/events` 回應的 `proxies`，`proxy` 或 `proxyLink`，見 [monitoring.md](monitoring.md)「公司管理的代理」），App 不再讀交付的那一份。連結一律由 App 端的 `cm-proxy-link` 解析，規則同使用者貼上的連結。
- `PROTOCOL_VERSION` 維持 4，變更都是新增欄位。

## 建置與授權

- **版本**：Xray-core 26.11.9（commit `676eaf6`），Go 1.27.3，`CGO_ENABLED=0`，上游發布用的參數（`-trimpath -buildvcs=false -gcflags=all=-l=4`，`-ldflags "-X github.com/xtls/xray-core/core.build=676eaf6 -s -w -buildid="`），全部釘在 `scripts/xray/xray-lock.json`。建出的 darwin/arm64 與 windows/amd64 程式和 XTLS 在 GitHub 發布的逐位元組相同。
- **建置**：`scripts/xray/build.py build` 下載釘住雜湊的原始碼，取得它編譯的 Go 模組（以 go.sum 驗證），再從原始碼包離線建置兩個平台，兩者都必須和鎖檔的 sha256 一模一樣；同時產生授權資料夾與原始碼包。`just xray` 把程式放到 `target/<profile>/xray`（daemon 旁邊）；`just bundle` 會自動做。Windows 由 `scripts/windows/package.py` 放到 `cm-daemon.exe` 旁邊。
- **升級**：改鎖檔的版本、commit、原始碼雜湊、Go 版本與 `ldflags` 裡的短 commit，確認 `upstream_build` 仍是上游 `.github/workflows/release.yml` 的建置參數，執行 `build.py build --update-lock`，和 XTLS 發布的程式比對雜湊，檢查 `cm-proxy-link` 的欄位對照與設定名的讀法是否仍成立（`CM_PROXY_CORE=<新版程式> cargo test -p cm-proxy-link --test xray_check`），再建一次確認重現。
- **授權**：Mozilla Public License 2.0。Xray-core 是獨立程式，App 只經命令列、stdin 與 socket 和它溝通，不連結、不修改。
- **App 裡的授權檔**：macOS 在 `Contents/Resources/xray-core/licenses/`，Windows 在安裝資料夾的 `xray-core\licenses\`，內容是 MPL 2.0 全文（`LICENSE`）、編進去的 Go 模組授權（`THIRD-PARTY-NOTICES.txt`，其中 `github.com/juju/ratelimit` 是附靜態連結例外的 LGPLv3）與原始碼提供說明（`SOURCE.txt`）。Windows 安裝程式的授權頁在 QEMU 之後列出 Xray-core 的原始碼提供說明與 MPL 全文。
- **原始碼提供**：指向 Xray-core 官方的這個版本（`https://github.com/XTLS/Xray-core/releases/tag/v26.11.9`），並寫明 commit 與原始碼封存的網址和 sha256；`build.py` 自己做的原始碼包只用來確認離線重建結果相同，不對外發布。`release.sh --push` 會先下載上游的原始碼封存比對 sha256，上游不再提供同一份時就停止。
- **發布檢查**：`release.sh` 確認 App 裡的 Xray-core 就是鎖檔那一份（macOS 的程式重新簽過，比對時先把簽章正規化）、授權檔齊全。
