# 發行與 App 更新

發行版在這台 Mac 上建置、以離線的發行金鑰簽章，再發布成公開倉庫 `zoefix/claude-manager` 的 GitHub Release。用戶端直接在公開倉庫開發（見〈公開倉庫：在 GitHub 開發〉），pull request 合併進 `main` 後以 `release.sh --commit <main 上的 commit>` 發布。App 從最新的 Release 讀取自己平台的更新指標，用內建的發行公鑰驗證，下載、核對後交給桌面殼安裝。Linux 的基礎映像放在同一個倉庫的另一種 Release（`linux-image-<版本>`），App 依其中簽過章的元件清單下載。GitHub 只保存、提供下載，所有文件都由發行金鑰簽章。

登入仍然走帳號伺服器（網址與伺服器公鑰取自 `justfile` 的 `bundle-production`，`release.sh` 確認它們編進了程式）。「必須更新」（最低版本）在私有後台設定，發行腳本不處理。

```
release.sh ──建置、簽章──▶ target/release-artifacts/<版本>/ ──--commit──▶ GitHub 草稿 v<版本> ──確認──▶ 發布為 latest
                                                                                                │
App（daemon）◀── releases/latest/download/latest-<平台>.json、releases/download/v<版本>/<檔名> ◀──┘
   └─ 驗證 → 桌面殼 update_install → 替換 App → 重新開啟

scripts/release/linux-image.sh ──▶ GitHub pre-release linux-image-<版本>（永遠不是 latest）
App ◀── releases/download/linux-image-<版本>/components-<平台>.json → Debian 映像
```

## 金鑰與身分

| 金鑰 | 位置 | 用途 |
|---|---|---|
| 發行金鑰（Ed25519） | 私鑰在發版的 Mac 上：`~/.local/share/claude-manager-release/updates/release-private.pem`（0600；兩人發版時同事的 Mac 也有一份，見〈兩人發版〉） | 簽發行文件、更新指標與 Linux 映像的元件清單。公鑰 `7511a75dd153c3c2 9zL2jEv3IazRnlSrIBKdSr_fyRxDOZwCgaphVxUnYB0` 內建在 App（`crates/cm-daemon/src/releases/mod.rs` 的 `RELEASE_KEYS`，可以是清單） |
| Windows 執行環境金鑰 | `~/.local/share/claude-manager-release/windows/release-private.pem` | `scripts/windows/package.py` 簽安裝程式裡的執行環境清單（`docs/windows/BUILD.md`），和 App 更新無關 |
| 伺服器簽章金鑰 | 帳號伺服器上 | 通行證；不能簽發行版、更新指標或 GitHub 上的元件清單 |
| 商店簽章金鑰（Ed25519） | 私鑰只在負責簽插件套件的 Mac 的鑰匙圈裡，不在伺服器上；公鑰寫在 `justfile` 的 `bundle-production` | 簽插件商店的套件（`docs/app-store.md`〈商店公鑰〉）。公鑰在建置時以 `CM_BUILD_STORE_KEYS` 編進 App，App 只從商店安裝它簽的套件。只放一把：同一行寫兩把時 App 一把都不認，商店的插件全都裝不了 |
| macOS 程式碼簽章憑證 | 登入鑰匙圈的「Developer ID Application: …（6ZFGXDJSXR）」：Apple 發給開發者帳號 team `6ZFGXDJSXR` 的憑證，效期 5 年，私鑰在鑰匙圈裡 | 簽 App 與裡面的每個程式（0.1.59 起；見〈Developer ID 與公證〉）。已安裝的 App 只認 Apple 的 Developer ID 憑證鏈與這個 team，不認某一張憑證，所以續發的憑證照樣能更新 |
| 公證用的 App Store Connect API 金鑰 | `~/.local/share/claude-manager-release/notary/AuthKey_<Key ID>.p8`（0600）與 `notary.json`（Key ID、Issuer ID），存進鑰匙圈的 notarytool 設定檔 `claude-manager-notary` | `xcrun notarytool` 把 App 送 Apple 公證（〈Developer ID 與公證〉）；不能簽任何東西 |
| 0.1.58 以前的自簽憑證 | 登入鑰匙圈的「Claude Manager Code Signing」（自簽、RSA 2048；SHA-1 `5031b08ec8ef3834fc5f2fe528ca77cb95a09fe0`） | 不再使用。0.1.58 以前的 App 只接受這張憑證簽的更新，所以它們要手動安裝 0.1.59（〈從自簽換成 Developer ID〉）；在大家換完以前留著，不要刪 |
| GitHub 身分 | `gh` 登入的帳號，必須在允許清單裡：`zoefix`（專案負責人）與 `fengqing-git`（一起發版的同事，`zoefix/claude-manager` 有寫入權限的協作者） | 只有這些帳號可以寫入 GitHub：推送公開倉庫的程式碼、建立與發布 Release |

- 私鑰不得複製、印出、上傳、加入版本控制，也不得自行產生新的取代。唯一的例外是〈兩人發版〉：以 `scripts/release/kit.sh` 加密匯出一份給一起發版的同事（2026-12-09 專案負責人決定，只限這個用途）。腳本只讓 `openssl` 在原處讀它：私鑰必須是自己的檔案、權限 600（或 400）、不在 repo 裡，而且它的公鑰必須是 App 信任的其中一把，否則什麼都不做。
- 簽章用 Homebrew 的 OpenSSL 3（`/opt/homebrew/opt/openssl@3/bin/openssl pkeyutl -sign -rawin`）；macOS 內建的 LibreSSL 沒有 Ed25519。
- 換金鑰：先把新公鑰加進 `RELEASE_KEYS`，發行一版同時信任新舊兩把的 App，等大家更新後再改用新金鑰簽章。
- 測試一律用臨時產生的金鑰：`CM_RELEASE_KEY` 指向它，`CM_BUILD_RELEASE_KEYS` 列出它的公鑰（建置出來的 App 只信任這把，不是正式版）。
- GitHub 寫入只能用允許清單裡的帳號。清單只有一處：`scripts/release/lib.sh` 的 `github_identities=(zoefix fengqing-git)`（2026-12-09 專案負責人決定同事用自己的帳號發布）。兩支腳本（`release.sh`、`linux-image.sh`）的每一個寫入（建立、上傳、編輯 Release）都經過同一個函式（`lib.sh` 的 `github_write`），寫入前先以 `gh api user --jq .login` 問 `gh` 現在登入的是誰，完全相同的帳號名稱在清單裡才繼續，否則停下（演練列為「a real run stops here」）；`release.sh --check` 也會提醒。腳本從不執行 `gh auth switch`、`gh auth login` 或 `gh auth logout`，也不讀 `GH_REPO`（倉庫一律明寫，`GH_HOST` 固定為 github.com）。
- **增減帳號**：改 `github_identities` 那一行（帳號名稱以空白分隔，大小寫照 GitHub 顯示的），提交、經 pull request 合併；`scripts/release/test_github_identity.py` 檢查清單只有這一處、清單內的帳號能寫、清單外的停下，所以清單改了要一起改測試裡的帳號。加帳號之前，那個帳號要先是 `zoefix/claude-manager` 有寫入權限的協作者；拿掉帳號時，同時在 GitHub 拿掉他的協作者權限（腳本的清單只是第二道關卡，GitHub 的權限才是第一道）。
- `export-public.sh push` 只用於當初的橋接提交、之後不再用，所以照舊只允許 `zoefix`（〈推送（`push`）〉）。

## 簽章文件（App 依此驗證）

三種文件都用同一個信封 `{"payload": …, "signature": …, "keyId": …}`：

- `payload`：精簡 JSON（沒有空白，非 ASCII 字元不跳脫）的 UTF-8 位元組，以 base64url 編碼、不帶 padding。
- `signature`：對**解碼後的 payload 位元組**做的 Ed25519 簽章（64 位元組），同樣是無 padding 的 base64url。
- `keyId`：發行公鑰（32 位元組）SHA-256 的前 8 位元組，16 個小寫 hex。
- 信封本身是一行 JSON 加換行，欄位之間有空白；App 只解析它，不比對位元組。

驗證步驟（`release.sh`、`linux-image.sh` 與 App 相同）：依 `keyId` 取出內建的發行公鑰（不在清單裡就拒絕）→ 對解碼後的 payload 驗 Ed25519 簽章 → 解析 JSON → `typ` 與 `v`（必須是整數 1）相符、欄位不多不少 → 檢查各欄位。用 OpenSSL 手動驗證：把公鑰包成 DER（`302a300506032b6570032100` 加上 32 位元組公鑰），`openssl pkeyutl -verify -rawin -pubin -keyform DER -inkey key.der -in payload.json -sigfile signature`。

| 檔案 | `typ` | payload |
|---|---|---|
| `<安裝檔名>.release.json` | `release` | `{"typ":"release","v":1,"version","platform","file","size","sha256","createdAt"}` |
| `latest-<平台>.json` | `latest` | `{"v":1,"typ":"latest","version","platform","file","size","sha256","createdAt","notes","patches"}`，`notes`、`patches` 可省略（`patches` 見〈增量更新〉） |
| `components-<平台>.json` | `components` | `{"v":1,"typ":"components","platform","version","components":[…],"issuedAt"}` |

```json
{"typ":"release","v":1,"version":"0.1.50","platform":"macos-arm64","file":"Claude-Manager-0.1.50-macos-arm64.zip","size":344255978,"sha256":"…","createdAt":"2026-11-28T08:00:00Z"}
{"v":1,"typ":"latest","version":"0.1.50","platform":"macos-arm64","file":"Claude-Manager-0.1.50-macos-arm64.zip","size":344255978,"sha256":"…","createdAt":"2026-11-28T08:00:00Z","notes":{"zh-TW":"…","zh-CN":"…","en":"…"}}
{"v":1,"typ":"components","platform":"macos-arm64","version":"20261021-2638","components":[{"id":"linux-base","kind":"linux-image","version":"20261021-2638","url":"https://github.com/zoefix/claude-manager/releases/download/linux-image-20261021-2638/debian-13-genericcloud-arm64-20261021-2638.tar.xz","size":214468324,"sha512":"33ffc4f1…","rawSha512":"8a342bc8…","archive":"tar.xz","release":"trixie","imageName":"debian-13-genericcloud-arm64"}],"issuedAt":"2026-11-28T08:00:00Z"}
```

- 版本是不含前置零、不含後綴的 `MAJOR.MINOR.PATCH`；App 的版本是 workspace `Cargo.toml` 的版本，等於 `apps/desktop/package.json` 的版本。平台是 `macos-arm64` 或 `windows-x64`；`size` 是位元組數，`sha256`、`sha512`、`rawSha512` 是小寫 hex；時間是 RFC 3339（UTC，`Z` 結尾，到秒）。
- **更新指標** `latest-<平台>.json` 是同一版 `.release.json` 的內容（`version`、`platform`、`file`、`size`、`sha256`、`createdAt` 完全相同），`typ` 改成 `latest`，再加上說明。App 應確認：平台是自己的；`file` 是 `Claude-Manager-<version>-macos-arm64.zip` 或 `Claude-Manager-<version>-windows-x64-setup.exe`；`size` 是正整數、不超過 2 GiB；`notes` 若有，是只含 `zh-TW`、`zh-CN`、`en` 的物件，每種語言是非空的純文字（除了換行與 tab 沒有控制字元）、最多 8000 字。整份 payload 最多約 100 KB。
- 指標從最新的 Release 讀：`https://github.com/zoefix/claude-manager/releases/latest/download/latest-<平台>.json`。安裝檔的網址由指標本身組出：`https://github.com/zoefix/claude-manager/releases/download/v<version>/<file>`，**不是**找到指標的那個 Release：只發布一個平台時，另一個平台的指標從上一版原封不動帶過來，仍指向上一版的檔案。下載後核對大小與 SHA-256。
- **元件清單**和帳號伺服器的元件清單 payload 結構相同（`crates/cm-daemon/src/auth/signed.rs` 的 `ManifestPayload`），只是 `typ` 是 `components`。清單的 `version` 是映像版本；`components` 只有一項 `kind: "linux-image"`：`version` 是 Debian 的建置版本（`YYYYMMDD-N`），`url` 是 GitHub 上的壓縮檔，`size`、`sha512` 是壓縮檔的，`rawSha512` 是解開後 `disk.raw` 的（App 解壓時核對），`archive`、`release`、`imageName` 與伺服器的清單相同。清單網址：`https://github.com/zoefix/claude-manager/releases/download/linux-image-<版本>/components-<平台>.json`；`macos-arm64` 用 arm64 映像，`windows-x64` 用 amd64 映像。

## GitHub 上的 Release

| Release | tag | 狀態 | 檔案 |
|---|---|---|---|
| App | `v<版本>`，打在公開倉庫的指定 commit | 最新（latest） | `Claude-Manager-<版本>-macos-arm64.zip`、`Claude-Manager-<版本>-windows-x64-setup.exe`、兩者的 `.release.json`、差異補丁 `Claude-Manager-<版本>-macos-arm64-from-<舊版>.cmpatch` 與 `Claude-Manager-<版本>-windows-x64-from-<舊版>-patch.exe`（每個平台最多 3 個，見〈增量更新〉）、`latest-macos-arm64.json`、`latest-windows-x64.json`、`Claude-Manager-<版本>-qemu-source.tar.xz`、`THIRD-PARTY-LICENSES.txt`、`SHA256SUMS` |
| Linux 映像 | `linux-image-<Debian 建置版本>`，例如 `linux-image-20261021-2638` | pre-release，`--latest=false` | `components-macos-arm64.json`、`components-windows-x64.json`、`debian-13-genericcloud-arm64-<版本>.tar.xz`、`debian-13-genericcloud-amd64-<版本>.tar.xz` |

- 映像的 Release 絕不能變成 latest，否則 App 的 `releases/latest/download/latest-<平台>.json` 會找不到指標。GitHub 發布草稿時若沒有指定，會把它設成 latest，所以腳本建立與發布時都帶 `--latest=false`；另外設成 pre-release，GitHub 不會把 pre-release 選為 latest。
- `Claude-Manager-<版本>-qemu-source.tar.xz` 是兩個平台所附 QEMU 的完整對應原始碼（GPL），`THIRD-PARTY-LICENSES.txt` 是程式所含 Rust crate 與 npm 套件的授權全文；兩者沒有簽章文件，由 `SHA256SUMS` 涵蓋。內容與來源見下方〈QEMU 原始碼與授權全文〉。
- `SHA256SUMS` 列出 App Release 其他所有檔案（`shasum -a 256 -c SHA256SUMS` 可核對）。說明檔 `Claude-Manager-<版本>-notes.json` 留在本機，不上傳；說明在指標裡，也是 Release 的內文。補丁旁邊的 `<補丁>.checked.json`（〈增量更新〉的〈沿用〉）也只留在本機。
- GitHub 每個檔案最多 2 GiB；超過的檔案兩支腳本都拒絕。

## 增量更新

兩版之間通常只有十幾個檔案改變，所以 Release 另附「從前幾版到這一版」的差異補丁：App 有對應自己版本的補丁就只下載它（0.1.53→0.1.54：macOS 10.8 MB，完整 zip 390 MB；Windows 12.9 MB，完整安裝程式 440 MB），任何一步失敗就改下載完整版，只退一次。

- **檔名**由 App 依版本與平台組出，不採用指標裡的任意名稱：macOS `Claude-Manager-<新版>-macos-arm64-from-<舊版>.cmpatch`；Windows `Claude-Manager-<新版>-windows-x64-from-<舊版>-patch.exe`（見下方〈Windows〉）。
- **指標**的 payload 多一個可省略的 `patches: [{"from","file","size","sha256"}]`，最多 5 項：`from` 比 `version` 舊且不重複，`file` 是上面的檔名，`size` 不大於完整版。清單不合格時 App 忽略整份清單、照常用完整版。0.1.54 以前的 App 解析指標時忽略不認得的欄位（`LatestPayload` 沒有 `deny_unknown_fields`），照常看到完整版。
- **`.cmpatch`**（`crates/cm-patch`）是 tar：第一個檔案 `manifest.json` `{"v":1,"platform","from","to","entries":[…],"removed":[…]}` 依路徑排序列出新版的**每一個**資料夾、檔案與連結 `{path, kind: file|dir|symlink, mode, size, sha256, target?, source: unchanged|patch|full, blob?}`；`removed`（可省略）依路徑排序列出舊版有、新版沒有的檔案與連結。之後依序是 `blobs/<n>.zst`：`patch` 以已安裝 App 同一路徑的檔案為 zstd reference prefix（同 `zstd --patch-from`，level 19），`full` 是整個檔案。路徑是 `/` 分隔的相對路徑，不能有 `.`、`..`、空段、`\`、`:`、控制字元，經 NFC 正規化並轉小寫後也不能重複（APFS 把組合與分解形式的字元視為同一個名稱，APFS 與 NTFS 不分大小寫），上層必須是清單裡的資料夾（不會經由連結寫入）；連結只能以開頭的 `..` 往上、不超過自己的深度，之後只往下，所以不會指到 bundle 外；`mode` 只有權限位元（≤ 0777）。
- **App**：背景服務在指標有 `from` 等於自己版本的補丁、而且這個平台的殼會套用時（macOS 與 Windows，`update::release::applies_patches`），下載補丁（同一套續傳、大小與 SHA-256 核對），介面顯示補丁的大小；`update.file` 帶 `patchFrom`。
- **macOS**：殼先確認已安裝的 App 正是 `from` 版，在原本的暫存位置依清單建出新 bundle：`unchanged` 的檔案從已安裝的 App 以 APFS clone 複製（`clonefile`，不跟隨連結、目的地已有東西就失敗；不能 clone 時改寫進以 `O_EXCL|O_NOFOLLOW` 新建的檔案），每個複製或解出的檔案立刻去掉隔離標記（在設定 mode 之前，所以唯讀的檔案與資料夾也沒問題），blob 依序解開，接著逐一核對每個檔案的大小與 SHA-256，不能多出清單沒有的東西，再做和完整版相同的簽章、憑證、bundle id 與版本檢查，交給 `swap.sh`。
- **退回完整版**：補丁本身有問題（大小或 SHA-256 不符，或發行網站回 404／410）時背景服務直接改下載完整版；連線中斷這類路上的問題照一般下載失敗回報，保留補丁與已下載的部分，下次續傳。殼套用或檢查失敗時呼叫 `update.withoutPatch`，背景服務丟掉補丁、下載完整版，殼等它下載好再照完整版安裝（介面顯示下載進度）；正好在檢查新版時背景服務會回 `not_found`，殼等檢查結束再問一次。App 位置唯讀這類完整版也會遇到的錯誤不退。背景服務重新啟動後會再試一次補丁（Windows 例外，見下方）。
- **`PATCH_SINCE`**：每個平台從哪一版起才產生補丁（`scripts/release/patches.sh` 的 `patch_since_macos_arm64`、`patch_since_windows_x64`）。
  - macOS 是 `0.1.55`，第一個會套用補丁的版本。
  - Windows 是 `0.1.63`，第一個不帶瀏覽器核心的版本。從更舊的版本（到 v0.1.62 為止）更新要移走核心與 DevTools 的 1180 個檔案，`cm-patch swap` 會先把它們逐一改名再刪，完整安裝程式則是直接刪除，所以那些版本的 App 下載完整安裝程式。
- **發行**（`release.sh`，檔案檢查完、寫指標之前）：從 GitHub 列出已發布的 `v<版本>`（只讀），由新到舊讀 `PATCH_SINCE` 到這一版之間每個 Release 的 `latest-<平台>.json` 並驗證，取指標指到的最新 3 個不同版本（只發另一平台的 Release 指向更舊的版本）。先前的執行做過、檢查過的補丁直接沿用（見〈沿用〉），其餘的才做：舊版的檔案先用 `target/release-artifacts/<舊版>/` 裡大小與 SHA-256 都符合指標的那份，否則從那個 Release 下載再核對；下載不到或不符時，發布停下，只建置不發布時提示後不做那一個補丁。每個都先在 `$CARGO_TARGET_DIR/release-patches/` 解開兩版、`cm-patch create`、`cm-patch check`（照 App 的方式套用到舊版、和新版逐檔比對）；macOS 再對結果 `codesign --verify --deep --strict` 與正式憑證檢查，Windows 見下方；通過才列進指標的 `patches`、Release 的檔案與 `SHA256SUMS`。不比完整版小的不收，macOS 新版帶 provenance／quarantine 以外的延伸屬性就停下。暫存用完即刪（每版約 2.5–3 GB；唯讀的部分先加上寫入權限）。列不出 GitHub 時，發布停下、演練列出後繼續，只建置不發布時提示後不做補丁。
- **沿用**：一個版本會執行好幾次 `release.sh`（建置、演練、發布），檢查過的補丁不再重做，發布的就是測試機試過的那個檔案（Windows 的安裝程式每次建出來位元組都不同）。全部檢查通過後，補丁旁邊寫一份以發行金鑰簽的紀錄 `<補丁>.checked.json`（`typ` 是 `checked-patch`）：平台與兩個版本，舊版檔案、新版檔案與補丁各自的檔名、大小、SHA-256，做法的摘要 `recipe`，檢查的時間。之後的執行先驗證紀錄的簽章，再看五樣是否都和這次一樣：舊版檔案等於它已發布的指標所寫的、新版檔案等於這次檢查過的、做法沒變、補丁檔的大小與 SHA-256 沒變、紀錄寫的正是這一個補丁。都一樣就用原來的檔案（列出「checked …, used as it is」），不建置 `cm-patch`、不解開兩版；有一樣不同、沒有紀錄或簽章不對，就說明原因（「the patch from … is made again: …」）並照上面整個重做、重新檢查。**帶 `--commit` 發布先前建好的檔案時不重做，直接停下**，說明是哪一個、哪一樣不對（「… cannot go out as it is: …」：大小、SHA-256、做法、來源、紀錄），檔案原封不動，因為重做的那一個還沒有人試過：先不帶 `--commit` 執行一次 `--dry-run` 重做，試過再發布；`--commit --dry-run` 列出會在這裡停下，也不重做。這次執行才建置的檔案（原本不在，或 `--rebuild`）和原本就沒有的補丁，照常做。`recipe` 是做與檢查補丁的檔案的摘要（`helper.py` 的 `PATCH_TOOLS`、`WINDOWS_PATCH_TOOLS`：`crates/cm-patch`、`Cargo.lock`、`patches.sh`、`patch_package.py`、`installer.nsi` 等），改了其中一個就重做；替身做的另算，真的執行不會用到。其餘每次照做：讀並驗證舊版的指標、檢查新版的檔案、寫並簽這一版的指標、`SHA256SUMS`、上傳與發布後的核對。這次用不到的補丁連同紀錄刪掉，但有指標或 Release 清單讀不到時先留著，下次再用。要強制重做某一個，刪掉它的檔案再執行。
- **驗證**：`scripts/release/make-patch.sh <平台> <舊版> <新版> <舊檔> <新檔> <輸出資料夾>` 用同一段程式做出並檢查一個補丁（不需金鑰、不碰 GitHub，印出路徑、大小與 SHA-256）。macOS 再用 `target/release/cm-patch apply --platform macos-arm64 --from <舊版> --to <新版> --installed <解開的舊 App> --patch <補丁> --into <不存在的路徑>` 套用，和解開的新版 `diff -r --no-dereference`、`codesign --verify --deep --strict`。2026-11-29 以 0.1.53→0.1.54 實測：補丁 10,792,960 位元組（1724 項，16 個檔案以補丁、1310 個不變），製作約 25 秒，套用約 1 秒，結果與新版逐位元組相同（內容、mode、連結），簽章與憑證檢查通過；2026-11-30 以最後的程式重做，位元組數相同、檢查通過。

### Windows

安裝資料夾只有系統管理員能寫，整個約 1.5 GB，所以不像 macOS 在旁邊建一份新的，而是由同樣提權執行的安裝程式**就地**更新。補丁本身就是安裝程式：`scripts/windows/installer.nsi` 定義 `PATCH_FROM` 建成的補丁模式，帶著 `.cmpatch`、Windows 版 `cm-patch.exe` 與新版的 `cm-runtime-service.exe`（安裝程式自己的 helper），不帶新版的檔案本身，也不帶 VC 執行階段的安裝程式（約 25 MB）。App 下載它、以簽章指標的 SHA-256 核對，提權方式與完整安裝程式相同（`/UPDATE`），所以信任鏈不變，也沒有新的提權入口。

- **為什麼這樣做**：0.1.53→0.1.54 的 Windows 版只有 8 個檔案與簽章清單改變，未壓縮約 131 MB、xz 約 33 MB，zstd 補丁 11.4 MB；瀏覽器、node、xray、QEMU 從 0.1.44 起位元組相同。安裝程式包住補丁後 12.9 MB（多出的是 helper、`cm-patch.exe`、解除安裝程式與 NSIS 本身）。在提權後就地解出，暫存檔只寫在安裝資料夾裡（使用者不能寫），提權的程式不必讀使用者可寫位置裡的大量檔案。
- **順序**（補丁模式；完整安裝程式不變）：
  1. 只接受 `/UPDATE`（雙擊執行時說明後結束），而且要有既有安裝。`--prepare-install`、有執行環境服務時 `--verify-installed-control`（同完整版，失敗是 `folder`／`verify`）。
  2. **這時 App 還在執行**：登錄的 `DisplayVersion` 必須是 `from`、`vcruntime140.dll` 必須在（完整安裝程式裝過；`cm-patch.exe` 與 helper 都要它），再執行 `cm-patch stage`：每個 `unchanged` 檔案在安裝資料夾裡核對大小與 SHA-256（測試機上 1289 個、1.3 GB 加上解出 10 個檔案共 2.8–3.4 秒，唯讀雜湊整個 2 GB 的安裝資料夾約 6 秒，所以全部雜湊而不是只看大小），要以補丁解出的檔案必須在，再把每個改變的檔案解成同一個資料夾裡的 `<名稱>.cm-patch-<編號>` 並核對大小與 SHA-256，新的資料夾先建好。任何一項失敗都刪掉寫出的東西、以 `stage=patch`、`changed=0` 結束（結束碼 3），已安裝的版本完全沒變。通過後紀錄寫 `result=running`、`stage=staged`。
  3. 之後與完整版相同：等 App 結束（180 秒）、停止背景服務、移除執行環境服務、等資料夾裡的程式都結束。這中間失敗就以 `cm-patch discard` 刪掉暫存檔，照完整版裝回服務。
  4. `cm-patch swap`：再核對一次暫存檔，依序把每個已安裝的檔案改名成 `<名稱>.cm-old-<編號>`、暫存檔改成正式名稱，接著把 `removed` 的檔案改名移開，最後才換控制檔（`claude-manager.exe`、`cm.exe`、`cm-daemon.exe`、`cm-runtime-service.exe`、`runtime-release.json`／`.sig`，順序同完整安裝程式）。任何一步失敗都依相反順序全部換回，以 `stage=swap`、`changed=0` 結束；換不回去時 `changed=1`。成功後刪掉 `.cm-old-*`，刪不掉的在下次開機時刪（`MOVEFILE_DELAY_UNTIL_REBOOT`，並設重新開機旗標）。
  5. 之後與完整版相同：`--seal-install`、`--prune-install`、寫入新的解除安裝程式與登錄、安裝執行環境服務、WebView2、Hypervisor。解除安裝程式也會刪掉中斷的補丁留在發行資料夾以外的 `.cm-patch-*`／`.cm-old-*`。
- **路徑**：補丁模式另外要求清單的每個路徑都符合簽章清單的 Windows 規則（`package.py` 的 `safe_relative`：只有 ASCII、沒有 `<>"|?*`、不以點或空白結尾、不是 `CON`、`NUL`、`COM1` 這類裝置名稱、最多 64 層），不接受連結；已安裝的資料夾或檔案是連結（含 junction）或類型與清單不符就停下。所有暫存與移開的檔案都在原本檔案旁邊。
- **殼**（`update/windows.rs`、`update/windows_patch.rs`）：提權啟動補丁安裝程式後**先不結束 App**，介面顯示「正在準備新版本的檔案…」，每 250 毫秒讀一次 `update-status.txt`：看到這次的 `stage=staged` 才照常交接、停止背景服務並結束；看到 `stage=patch` 就呼叫 `update.withoutPatch`、顯示完整版的下載進度，下載好再提權啟動完整安裝程式（Windows 會再問一次系統管理員權限）；其他失敗直接顯示原因，什麼都沒變；安裝程式沒留紀錄就結束也是失敗；10 分鐘還沒結果就照常交接（安裝程式自己做完，結果在重新開啟後顯示）。殼自己處理過的紀錄記為已顯示，下次開啟時不再出現。
- **一個版本只試一次補丁**：啟動補丁安裝程式後，殼在 `<資料>\app-update\patch-tried` 記下版本；同一版再更新時（上次沒有完成，不論原因）直接改用完整版，所以 App 重新開啟、背景服務重新啟動也不會一直重試同一個補丁。
- **發行與驗證**：`python3 -I scripts/windows/patch_package.py unpack <setup.exe> <空資料夾> --version <版本>` 以 7-Zip 解開正式安裝程式，只留下簽章清單的檔案（控制檔的 `.cm-new` 改回原名），先以 Windows 發行公鑰驗證 `runtime-release.sig`，再逐檔核對大小與 SHA-256，不能多也不能少；到 v0.1.62 為止的清單還可以有已經退役的 `browser` 角色，之後的版本有就拒絕。`make-patch.sh windows-x64 …` 與 `release.sh` 用它解開兩版、`cm-patch create`／`check`，再把舊版的複本以 `cm-patch stage`／`swap` 就地更新，以 `patch_package.py prune` 照安裝程式的 `--prune-install` 清掉搬空的資料夾，和新版 `diff -r`，最後 `patch_package.py build` 建出安裝程式，並以 7-Zip 確認它帶的 `.cmpatch`、`cm-patch.exe` 與 helper 正是建置時給的位元組。`build --test-root <資料夾>` 建出只更新那個資料夾的測試版（只有補丁步驟，不讀寫登錄、服務、捷徑或 App；檔名必須含 `test`，`release.sh` 從不使用）。
- 2026-11-30 實測 0.1.53→0.1.54（本機的 0.1.53、0.1.54 正式安裝程式）：`make-patch.sh` 約 60 秒，`.cmpatch` 11,436,032 位元組（1357 項：10 個以補丁、1289 個不變、沒有移除），安裝程式 12,904,504 位元組。測試機（Windows 11、NVMe）上把 0.1.53 解到暫存資料夾：`cm-patch stage` 2.8–3.4 秒、`swap` 0.2 秒，1299 個檔案以 .NET 的 SHA-256 逐一核對都等於 0.1.54；測試版安裝程式（`/UPDATE`）7.1–8.1 秒完成、紀錄 `result=ok`，結果同樣全部相符；先改一個不變的檔案時以 3 結束、紀錄 `stage=patch`、`changed=0`、沒有留下暫存檔；換檔時有程式占用 `cm-daemon.exe` 時以 3 結束、紀錄 `stage=swap`、`changed=0`，1299 個檔案全部回到 0.1.53。沒有實測：真正的提權提示，以補丁更新真正的安裝（服務、登錄、解除安裝程式、重新開啟），殼等 `staged` 與退回完整版的整段流程。

## Developer ID 與公證

0.1.59 起，macOS 版以 Apple 個人開發者帳號（team `6ZFGXDJSXR`）的「Developer ID Application」憑證簽章，並送 Apple 公證（notarization）：從網路下載的 App 第一次開啟時不再被 Gatekeeper 擋下，App 與背景服務在 macOS 眼中也是同一個開發者的程式（鑰匙圈與隱私權限以 Team ID 記錄）。

### 簽章（`scripts/macos/sign-app.sh`）

- **身分**：鑰匙圈裡 team `6ZFGXDJSXR` 唯一有效的「Developer ID Application」憑證（依 `security find-identity -v -p codesigning` 的名稱結尾 `(6ZFGXDJSXR)` 找；續發後同時有兩張時要以 `CM_SIGN_IDENTITY=<SHA-1>` 指定）。`CM_SIGN_IDENTITY` 也可以是別的身分或 `-`（ad hoc，沒有強化執行環境，只給本機測試）。都沒有時是 ad hoc。
- **由內而外**：QEMU、VM helper、xray、`cm-hostctl`、`cm-plugin`、`cm-plugin-host`、`cm-daemon`、`cm`、兩個桌面版小程式，最後是 App。每個都帶 `--options runtime`（強化執行環境）與 `--timestamp`（Apple 的安全時間戳記），這是公證的條件。Apple 的時間戳記伺服器偶爾不回應（`A timestamp was expected but was not found`），所以每個程式最多簽三次（間隔 2、4 秒）。
- **Entitlements**：只給需要的，每個程式的檔案在 `macos/`：

| 程式 | Entitlements | 原因 |
|---|---|---|
| `Contents/MacOS/cm-sandbox`（QEMU） | `com.apple.security.hypervisor`（`qemu.entitlements`） | `-accel hvf` 用 Hypervisor.framework；只用 HVF、不用 TCG，所以不需要 JIT |
| `Contents/MacOS/cm-plugin-host` | `com.apple.security.cs.allow-jit`（`plugin-host.entitlements`） | 把插件的 WebAssembly 編成機器碼（Wasmtime 的 Cranelift）。程式碼放在 `MAP_JIT` 記憶體，不需要 `allow-unsigned-executable-memory`；它在 Seatbelt 沙箱裡執行插件（`docs/plugin-host.md`）。daemon 與 App 本體沒有這一項 |
| `Contents/MacOS/claude-manager`（主程式） | `com.apple.security.device.audio-input`（`app.entitlements`） | 語音輸入的錄音（`docs/voice-input.md`）。強化執行環境下沒有它，macOS 連麥克風的詢問都不會出現；詢問的說明文字是 `apps/desktop/src-tauri/Info.plist` 的 `NSMicrophoneUsageDescription`（Tauri 打包時併進 App 的 Info.plist）。桌面版小程式是同一個程式的複本，但不錄音，所以不給 |
| 其他（`cm-daemon`、`cm`、`cm-vmhelper`、`cm-hostctl`、`cm-plugin`（開發者模式編譯插件，啟動的是開發者自己的工具鏈）、xray、桌面版小程式） | 無 | WebView 的 JIT 在 WebKit 自己的程序裡；沒有程式載入別的開發者的 dylib、送 Apple Events 或用 DYLD 環境變數 |

- **檢查**：`scripts/macos/check-signing.py <App> [--hardened] [--team 6ZFGXDJSXR]` 讀每個 Mach-O 的簽章：entitlements 正好是上表那份、沒有 `get-task-allow`；`--hardened` 另外要求強化執行環境、安全時間戳記，而且全部是同一個 Team ID。`sign-app.sh` 最後跑一次（具名身分時帶 `--hardened`），`release.sh` 對 zip 裡的 App 再跑一次。這些是 Apple 公證會退件的項目，沒有憑證也能先在這裡發現。

### 公證（`release.sh`，`scripts/release/macos.sh`）

1. 建置前：`xcrun notarytool history --keychain-profile <設定檔>` 必須成功（設定檔是 `CM_NOTARY_PROFILE`，預設 `claude-manager-notary`；以 `xcrun notarytool store-credentials` 或 `scripts/release/kit.sh notary` 建立，用 App Store Connect 的團隊 API 金鑰，權限 Developer，見〈兩人發版〉）。沒有時真正執行在建置前停下並說明缺什麼；演練照樣建置，App 不公證，並列為「a real run stops here」。有認證時演練也會送公證（App 只交給 Apple 檢查，不公開），所以演練建好的檔案可以直接發布。
2. 建好、簽好的 App 打成 zip，`xcrun notarytool submit … --keychain-profile <設定檔> --wait --timeout <CM_NOTARY_TIMEOUT，預設 2h>`。結果不是 `Accepted` 時以 `notarytool log` 取回 Apple 的問題清單（`scripts/release/notary.py` 列出每個程式與原因）並停下。逾時還沒有結果時，以 `notarytool info` 確認仍是 `In Progress`，說明送件編號後停下：等 `xcrun notarytool info <編號> --keychain-profile <設定檔>` 變成 `Accepted`，再以 `--rebuild` 重跑（或把 `CM_NOTARY_TIMEOUT` 設長一點）。新的 team 頭幾次送件 Apple 可能要好幾個小時：2026-12-09 第一次送一個最小的測試 App，30 分鐘後仍是 `In Progress`。
3. `xcrun stapler staple` 把票證釘在 App 上（離線也能通過 Gatekeeper），再打包成發行的 zip。
4. 檢查（建置後與沿用已建好的檔案時都做）：`xcrun stapler validate`，以及 `spctl --assess -vvv --type exec` 必須是 `accepted` 且 `source=Notarized Developer ID`。沿用的檔案沒有公證時，真正執行停下，要在 notarytool 有認證之後以 `--rebuild` 重新建置。

### 要求，而不是一張憑證

- 發行版與補丁做出的 App，以及兩個桌面版小程式，必須符合 `identifier "<bundle id>" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = "6ZFGXDJSXR"`：Apple 的 Developer ID 憑證鏈（中繼憑證與葉憑證的 Developer ID 標記）加上 team。原本釘死自簽憑證 SHA-1 的 `mac_signer_sha1` 已拿掉。
- 已安裝的 App 照舊以**它自己**的 designated requirement 檢查新版（〈安裝〉）。Developer ID 簽的 App，codesign 產生的 designated requirement 就是上面這種形式（只多了 `/* exists */` 註解），只認 team、不認某一張憑證，所以 5 年後續發的憑證（同一個 team）簽的版本照樣能從 App 內更新，`release.sh` 也不必改。`macos_signer_tests.rs` 以臨時產生的憑證驗證：requirement 只認 team 時，同一個 team 的另一張憑證通過、別的 team 被拒；釘死憑證的 requirement（自簽時代）則拒絕另一張憑證。
- 只有換 team（例如改用公司帳號）才會讓已安裝的 App 拒收，那時要像下面一樣手動重裝。

### 從自簽換成 Developer ID（0.1.58 → 0.1.59）

- 0.1.58 以前的 App 是「Claude Manager Code Signing」自簽憑證簽的，它的 designated requirement 釘死那張憑證（`certificate root = H"5031b08e…"`），所以**會拒收 0.1.59 的自動更新**（「the new app is not signed by the same certificate」），補丁也一樣。這是接受的代價：0.1.58 以前的使用者要自己從 GitHub Release 下載 0.1.59 的 zip、解開後拖進「應用程式」取代舊版（帳號與資料都在 `~/Library/Application Support`，不受影響）。Release 說明要寫這一點。
- `release.sh` 只為「舊版 App 會接受新版簽章」的版本做補丁（`scripts/release/macos.sh` 的 `accepts_update`：以舊 App 的 designated requirement 檢查新 App，和 App 自己的檢查相同），所以 0.1.59 不會附 0.1.56–0.1.58 的補丁，之後的版本照常。
- 說明自動加上重新安裝的提醒：發布（或演練）時，GitHub 上目前最新的 macOS 版本若是 0.1.58 以前（`macos.sh` 的 `mac_self_signed_last`），`release.sh` 把 `scripts/release/notes-macos-reinstall.json` 的一節接在說明每種語言的最後（沒有 `--notes` 時就只有這一節），`{version}` 換成這一版：0.1.58 以前的使用者要手動下載 zip、拖進「應用程式」重裝一次，第一次開啟被擋時到「系統設定 › 隱私權與安全性」按「強制打開」，以及鑰匙圈會再問一次。只有 macOS 的更新指標（0.1.58 的 App 在更新視窗裡看得到）與 Release 內文帶這一節，Windows 的指標照原本的說明；之後的版本不再加。
- 換過去以後，鑰匙圈的每一筆項目（登入資料、代理伺服器密碼等）在 0.1.59 第一次讀取時還會再問一次，選「永遠允許」；macOS 從此以 Team ID 記錄允許的程式，之後的更新不會再問。隱私權限（例如「區域網路」）也會因為簽章身分改變而再問一次。
- 自簽憑證在大家換完以前留在鑰匙圈，不要刪；之後不再用它簽任何東西。

### 在公證完成前發布（`--without-notarization`）

新的 team 頭幾次送公證，Apple 可能要好幾天：2026-12-09 的兩筆送件 4～6 小時後仍是 `In Progress`。2026-12-10 專案負責人決定：0.1.59 先以 Developer ID 簽章發布，公證在旁邊繼續。

```sh
./release.sh 0.1.59 --without-notarization --notes notes.json --commit <公開 commit> --dry-run
```

- **簽章一項不少**：team `6ZFGXDJSXR` 的 Developer ID、強化執行環境、時間戳記、`check-signing.py --hardened --team` 與 designated requirement 都照舊；缺憑證照樣在建置前停下。
- **不等 Apple、不 staple**：檢查完之後（這次建置的或沿用的檔案都一樣），把發行用的 zip 本身以 `xcrun notarytool submit`（不帶 `--wait`）送出，印出送件編號，記在版本資料夾的 `Claude-Manager-<版本>-macos-arm64-notarization.json`（只留在本機，不上傳）。已經有這份紀錄、Gatekeeper 已經認得公證，或是演練時都不送。notarytool 沒有認證或上傳失敗時只警告、照樣發布，之後可以自己送同一個 zip。
- **Gatekeeper**：`spctl --assess -vvv --type exec` 必須認得這是 team `6ZFGXDJSXR` 的 Developer ID 軟體：`accepted`／`source=Notarized Developer ID`（Apple 已經答覆）或 `rejected`／`source=Unnotarized Developer ID`（還沒）；其他結果照樣停下。
- **使用者看到的**：從網路下載、第一次開啟時，macOS 說無法確認開發者（或無法檢查是否含有惡意軟體），不讓開。到「系統設定 › 隱私權與安全性」，在下方找到 Claude Manager、按「強制打開」，再開一次；和 0.1.58 以前自簽版的步驟相同。App 內更新不受影響：已安裝的 App 只以自己的 designated requirement（Developer ID 加 team）檢查新版，和公證無關（`cargo test -p cm-desktop update::macos`），換上的新版也沒有隔離標記，Gatekeeper 不再檢查。
- **Apple 接受之後**：沒有釘上票證的 App，Gatekeeper 會上網依程式的 cdhash 查公證票證，所以之後下載的人直接就能開，不必重新發布；只有離線時的第一次開啟還會被擋。
- **查送件**：`xcrun notarytool info <編號> --keychain-profile claude-manager-notary`。`Accepted` 之後可以把版本資料夾裡的 zip 解開，`spctl --assess -vvv --type exec` 應該變成 `Notarized Developer ID`；`Invalid` 時以 `xcrun notarytool log <編號> --keychain-profile claude-manager-notary` 看原因，修好之後要發新版本。
- **重送同一個建置沒有幫助**：Apple 不會因此比較快，只是多一筆要等的送件；票證依程式的 cdhash 對應，等第一筆就好。`release.sh` 有紀錄時也不會再送。

### 沒有 Developer ID 憑證時的驗證

憑證與公證認證都要專案負責人在 Apple 開發者帳號建立。在那之前，可以用同一個 team 的「Apple Development」憑證走完整條本機路徑：

```sh
CM_SIGN_IDENTITY="<Apple Development 憑證的 SHA-1>" ./release.sh <版本> --platform macos --dry-run
```

演練會建置、以強化執行環境簽章、跑 `check-signing.py --hardened --team 6ZFGXDJSXR`，並在三個地方列出「a real run stops here」：`CM_SIGN_IDENTITY` 不是 Developer ID、notarytool 沒有認證（不公證）、App 不符合 Developer ID 的要求（改以「Apple 發給這個 team 的憑證」檢查）。Apple 是否接受公證，只有用真的 Developer ID 送出才知道。

## 發行腳本 `release.sh`

```sh
./release.sh <版本|patch|minor|major> [--platform macos|windows|all] [--notes notes.json]
             [--commit <公開 commit>] [--rebuild] [--yes] [--dry-run] [--without-notarization]
./release.sh --check [--platform macos|windows|all]
```

`--check` 只檢查這台 Mac 能不能發版：逐項列出缺的工具、憑證、公證設定檔、發行金鑰與 Windows 的材料（`scripts/release/preflight.sh`；`gh` 登入的帳號不在〈金鑰與身分〉的允許清單裡時另外提醒），齊全時以 0 結束，缺東西時以 1 結束，什麼都不建置、不改。

### 預設：建置、簽章、公證、檢查（不上傳）

1. 算出新版本（不能比目前的舊；等於目前版本時不改版本號），改 `Cargo.toml` 與 `package.json`，`cargo update --workspace --offline` 更新 `Cargo.lock`。
2. macOS：`just bundle-production`（正式伺服器網址、伺服器公鑰、商店公鑰、CSP 的 `frame-src`，以及檢查更新的儲存庫 `CM_BUILD_UPDATE_REPO=zoefix/claude-manager`；沒有它的建置從不檢查 App 更新；以 Developer ID 簽章，見〈Developer ID 與公證〉），送 Apple 公證並把公證票證釘在 App 上，再 `ditto -c -k --sequesterRsrc --keepParent` 打包成 `Claude-Manager-<版本>-macos-arm64.zip`（保留符號連結、程式碼簽章與票證）。
3. Windows：`pnpm build`，以 `cargo xwin build --frozen --release` 建置四個執行檔（同樣的正式網址、伺服器公鑰與商店公鑰，CSP 用 `TAURI_CONFIG`），再把審核過的執行環境（`CM_WINDOWS_STAGE`，預設 `target/windows-runtime-stage`）以 APFS clone 複製到 `target/windows-dist/release-<版本>/runtime-stage`，由 `package.py` 在這份複本裡放進這次建的程式並打包成 `Claude-Manager-<版本>-windows-x64-setup.exe`，build id 為 `cm-windows-<版本>`。審核過的執行環境裡有符號連結就停下（複製會保留連結，可能指向任何檔案）；打包成功後刪掉之前版本留下的 `release-*/runtime-stage` 複本，只留這一版的。`package.py` 會把 `scripts/windows/released-bridges.json` 列的舊版 bridge 雜湊簽進 `linux/assets.json`（`previous_helpers`，見 `docs/vm.md`〈cloud-init seed〉）；這次的 bridge 不在清單裡時，它會印出雜湊提醒。**Windows 版發布後，把那一行印出的雜湊加進清單並提交**，下一版才認得這一版出的 bridge。反過來，從清單拿掉一個 bridge（例如發現它有漏洞），之後的版本就不再讓帶著它的 seed 在換不上去時照常開機：照樣換成新的，換不上去就不開機。換不上去時每次開機都記一則警告；次數沒有上限，因為使用者選的是照常開機，而會一直換不上去的，是這台電腦本身的問題（磁碟滿、檔案被鎖）。
4. 每個檔案簽一份 `<檔名>.release.json`；放進 QEMU 原始碼封存與授權全文（見下方〈QEMU 原始碼與授權全文〉）；有 `--notes` 時寫入 `Claude-Manager-<版本>-notes.json`；有 `PATCH_SINCE` 的平台做出並檢查差異補丁，檢查過而且什麼都沒變的直接沿用（〈增量更新〉）；為建置的平台寫並簽 `latest-<平台>.json`（列出補丁）；寫 Release 內文 `github-release.md`（每種語言一節：繁體中文、简体中文、English）與 `SHA256SUMS`。
5. 執行下方的檢查，列出摘要：每個檔案的大小、SHA-256、簽章金鑰、說明有哪些語言，以及要上傳的檔案。

macOS 桌面正式版必須啟用 `tauri/custom-protocol`，由標準 Tauri 建置流程內嵌介面；只有 `cargo build --release` 的最佳化設定仍可能連向 `devUrl`。桌面 build script 會拒絕這種缺少內嵌介面的 release 建置。安裝驗收除簽章外，也須確認內嵌 `index.html` 與完整前端資源，以及真正啟動後的主視窗內容；背景服務可連線不代表介面已載入。

說明檔是 `{"zh-TW": "…", "zh-CN": "…", "en": "…"}`，至少一種語言，每種最多 8000 字、純文字（可以換行，不能有其他控制字元）；App 依自己的語言挑一種顯示。之後的執行不帶 `--notes` 時沿用資料夾裡的說明。

### `--commit`：發布到 GitHub

**發布前一定要先取得專案負責人的明確同意**，每個版本各問一次。`--commit` 是 GitHub `main` 上要打 tag 的 commit（完整 40 字元），通常是合併 pull request 之後的 `main`；程式碼依〈公開倉庫：在 GitHub 開發〉推上 GitHub，`release.sh` 不推送程式碼。

1. 開始建置前先問 GitHub（只讀）：`gh` 登入的帳號在允許清單裡（〈金鑰與身分〉）；commit 在 GitHub 上，而且在預設分支裡（`compare` 為 `identical` 或 `behind`，排除只有 fork 才有的 commit）；tag `v<版本>` 還不存在，也沒有已發布的同名 Release；Xray-core 鎖檔的上游原始碼封存（`source.url`）還在且 sha256 相同（`docs/proxies.md`）；這一版要建置的每個平台，`scripts/linux-packages` 釘住的 Linux 映像都已發布（`linux-image-<映像版本>` 裡的 `components-<平台>.json` 以發行公鑰驗證通過、映像正是那個版本、就在那個 Release 裡，壓縮檔以完整大小提供），否則新安裝的 App 無法建立帳號，要先用 `linux-image.sh` 發布映像。不是在終端機執行又沒有 `--yes` 時，在這之前就停下。
2. 這個版本的檔案已經建好（等於目前版本，且每個平台的檔案與簽章文件都在）時直接使用，不重新建置，所以發布的就是先前檢查過的那一份，差異補丁也是（不符就停下，見〈增量更新〉的〈沿用〉）；`--rebuild` 則重新建置。之後重新檢查所有檔案（同下方）並重寫指標。
3. 讀目前最新 Release 的兩份 `latest-<平台>.json`（公開網址）並驗證：版本必須比這一版舊（否則停下）；這次沒建置的平台，把它原封不動放進這一版。還沒有任何 Release 時，必須兩個平台一起發布。
4. 寫 `SHA256SUMS`，任何檔案超過 2 GiB 就停下。
5. `gh release create v<版本> --repo zoefix/claude-manager --target <commit> --draft --latest=false --title "Claude Manager <版本>" --notes-file github-release.md`，再 `gh release upload` 所有檔案；以 `gh release view --json assets,isDraft,targetCommitish` 核對：檔名一個不多一個不少、狀態 `uploaded`、大小與 `digest`（`sha256:<hex>`）和本機相同、target 是這個 commit。
6. 列出版本與平台，要輸入版本號確認（`--yes` 略過）。草稿在發布前不公開。
7. `gh release edit v<版本> --draft=false --latest`，然後核對：檔案同上、tag 指向這個 commit、`releases/latest` 是這一版；兩份指標從 `releases/download/v<版本>/` 與 `releases/latest/download/` 下載回來，和本機逐位元組相同並通過驗證（最多等 1 分鐘）；每個安裝檔、QEMU 原始碼封存與授權全文的公開網址大小正確。

**GitHub 沒有回答時會再問**（`linux-image.sh` 相同）：`gh` 的查詢，以及指標、元件清單與檔案大小的讀取，遇到連線失敗、中斷、逾時或 5xx 時，印出一行原因，隔 5 秒再問，一共 4 次；中斷的下載丟掉，從頭再下載。最後仍沒有回答就停下，說明是「GitHub did not answer」，不當成任何答案。有回答就照那個回答做，不再問。寫入（建立草稿、上傳、改說明、發布）只送一次，不重試。次數與間隔只有一處：`scripts/release/lib.sh` 的 `github_tries`、`github_pause`。

任何一步失敗就停下並說明原因。發布前失敗時留下的是不公開的草稿：用同一個 commit 重跑會沿用它（`--clobber` 重新上傳，再核對檔案）；草稿的 commit 不同、或多了別的檔案時，先在 GitHub 上刪掉草稿再重跑。已發布的版本不能再發布，要改版本號。發布後如果核對失敗，Release 已經公開，依訊息處理。

Windows 版發布後，把 `package.py` 印出的 bridge 雜湊加進 `scripts/windows/released-bridges.json` 並提交（見上方第 3 步）。

### `--dry-run`：演練

做所有本機步驟（需要時也建置），並照樣讀 GitHub（身分、commit、tag、最新 Release 的指標）；會讓真正執行停下的問題列為「a real run stops here」後繼續。所有 GitHub 寫入只印出指令，不執行。沒有 `--commit` 時，指令裡的 commit 是 `PUBLIC_COMMIT_SHA`。

### 常見做法

```sh
./release.sh patch --notes notes.json                         # 建置兩個平台、檢查，看摘要
./release.sh 0.1.50 --commit <公開 commit> --dry-run          # 演練：檢查 GitHub、印出指令
./release.sh 0.1.50 --commit <公開 commit>                    # 取得同意後：發布剛才那一份
```

### 前置條件

- macOS：`just`、`pnpm`、`cargo`、`cargo-zigbuild`（Linux 端的 bridge）、`go`（Xray-core；`scripts/xray/build.py` 會換成鎖檔指定的 Go 1.27.3，第一次要下載，原始碼與 Go 模組也是）與 Xcode 命令列工具（QEMU）。第一次建置要連線抓 QEMU 與 glib 的原始碼，約需數分鐘，之後用 `target/qemu/` 的快取（`scripts/macos/build-qemu.sh`）。`just bundle` 會以 `scripts/linux-packages/packages.py stage` 放入 Linux 首次佈建用的 Debian 套件（`Contents/Resources/linux-packages`，約 18.9 MiB；`target/linux-packages/arm64` 沒有時從 deb.debian.org 下載，逐檔比對鎖定的 SHA-256，見 `docs/instance.md`〈內附的 Debian 套件〉）。
- Windows：`cargo-xwin`、`makensis`、`7zz`（7-Zip，做補丁時解開舊版與新版的安裝程式）、`go`（同上）、`cargo-zigbuild` 與 `zig`，以及 `rustup target add x86_64-unknown-linux-musl`（`package.py` 每次從原始碼建 Linux 端的 bridge 與桌面版顯示程式；三者 `release.sh` 在開始建置前就檢查）、`mingw-w64`（Homebrew，版本須符合 `scripts/windows/qemu-build-lock.json` 的 `toolchain`，否則拒絕建置；`package.py` 以 `scripts/windows/build-qemu.sh` 建置換上的 QEMU，第一次要連線抓原始碼、約 10 分鐘，之後用 `target/qemu-windows/` 的快取，見 `docs/windows/BUILD.md`）、審核過的執行環境資料夾，以及 Windows 執行環境金鑰（`docs/windows/BUILD.md`）。
- `just bundle` 在 `tauri build` 之後以 `scripts/macos/desktop-helper.sh` 放進兩個桌面版小程式 `Contents/Helpers/Claude.app` 與 `Chrome.app`（主程式的副本，`docs/claude-desktop.md`〈Dock 與工作列〉、〈Google Chrome〉），簽章時先簽它們再簽 App。
- macOS 簽章與公證：鑰匙圈裡 team `6ZFGXDJSXR` 的「Developer ID Application」憑證（含私鑰；只能有一張，有兩張時以 `CM_SIGN_IDENTITY=<SHA-1>` 指定），以及 notarytool 的設定檔（`CM_NOTARY_PROFILE`，預設 `claude-manager-notary`），見〈Developer ID 與公證〉。缺憑證時建置前就停下；缺公證設定檔時真正執行在建置前停下，演練照樣建置、不公證。
- 發布：`gh`（作用中的帳號在〈金鑰與身分〉的允許清單裡：`zoefix` 或 `fengqing-git`）與 `curl`。
- `./release.sh --check` 一次列出上面缺的項目。

### 腳本讀的環境變數

只給發行腳本用，App 不讀：

| 變數 | 預設 | 內容 |
|---|---|---|
| `CM_RELEASE_KEY` | `~/.local/share/claude-manager-release/updates/release-private.pem` | 發行私鑰 |
| `CM_BUILD_RELEASE_KEYS` | `config.rs` 的 `RELEASE_KEYS` | App 信任的發行公鑰清單；有設時也編進 App（daemon 在編譯時讀它） |
| `CM_RELEASE_ARTIFACTS` | `target/release-artifacts` | 各版本檔案的上層資料夾 |
| `CM_WINDOWS_STAGE`、`CM_WINDOWS_RUNTIME_KEY`、`CM_WINDOWS_TARGET_DIR` | `target/windows-runtime-stage`、Windows 執行環境金鑰、`target/windows-readiness` | Windows 打包 |
| `CM_RELEASE_OPENSSL` | `/opt/homebrew/opt/openssl@3/bin/openssl` | |
| `CM_SIGN_IDENTITY` | 鑰匙圈裡 team `6ZFGXDJSXR` 唯一的 Developer ID Application 憑證 | `sign-app.sh` 簽章用的身分（SHA-1 或完整名稱，`-` 為 ad hoc）。真正的發行只接受這個 team 的 Developer ID；演練可以指定同一個 team 的 Apple Development 憑證（見〈Developer ID 與公證〉的〈沒有 Developer ID 憑證時的驗證〉） |
| `CM_NOTARY_PROFILE` | `claude-manager-notary` | `xcrun notarytool` 存在鑰匙圈的設定檔名稱 |
| `CM_NOTARY_TIMEOUT` | `2h` | 等 Apple 公證結果的上限（`notarytool --timeout` 的寫法，例如 `12h`） |
| `CM_RELEASE_FAKE_ARTIFACTS=1` | — | 只限 `--dry-run`：檔案是測試用的替身，不檢查內容（簽章、指標與 GitHub 步驟照常） |
| `CM_RELEASE_DOWNLOAD_BASE` | — | 只限 `--dry-run`：以本機替身取代 `https://github.com/zoefix/claude-manager/releases`，讀最新的指標並演練發布後的下載核對 |
| `CM_RELEASE_PATCH_SINCE` | `patches.sh` 的起始版本 | 只限 `--dry-run`：取代兩個平台的 `PATCH_SINCE`（`-` 表示不做補丁） |
| `CM_RELEASE_PATCH_TAGS` | — | 只限 `--dry-run`：以空白分隔的 tag，取代 GitHub 上已發布的 Release 清單（〈增量更新〉） |
| `CM_RELEASE_DEBIAN_BASE` | — | 只限 `linux-image.sh --dry-run`：以本機替身取代 `https://cloud.debian.org/images/cloud` |
| `CM_PUBLIC_REPO` | `/Volumes/Data/Developer/rust/claude-manager-public` | `export-public.sh` 的公開倉庫 |
| `CM_PUBLIC_DENY` | git common dir 的 `info/public-deny.txt` | `export-public.sh` 與 pre-push 檢查讀的 deny 清單（絕對路徑，見〈私有路徑與 deny 清單〉） |
| `CM_EXPORT_TEST_REMOTE`、`CM_EXPORT_TEST_GH_LOGIN` | — | 只給 `export-public.sh` 的測試：本機 bare repository 與假設的 `gh` 登入（見〈橋接提交與匯出〉） |

正式網址、伺服器公鑰、商店公鑰與檢查更新的儲存庫只取自 `justfile` 的 `bundle-production`（`scripts/release/production.sh`；儲存庫必須是 `zoefix/claude-manager`。`scripts/windows/build_windows_test.sh` 也用它，但測試版不設儲存庫、不檢查更新），預設的發行公鑰只取自 `crates/cm-daemon/src/releases/mod.rs`；兩處格式變了，或商店公鑰不是剛好一把、和它的 keyId 對不上，腳本會拒絕執行。

## 兩人發版

另一位發版的人（以下稱「同事」）在自己的 Mac 上跑同一支 `release.sh`。他需要的簽章身分與金鑰由 `scripts/release/kit.sh` 從這台 Mac 匯出成一個加密的封裝，在他的 Mac 上匯入。

**這改掉了〈金鑰與身分〉「私鑰不得複製」的規則，只限這個用途**（2026-12-09 專案負責人決定）：以 `kit.sh export` 做出的加密封裝交給同事。其他情況照舊不得複製、印出、上傳或加入版本控制。

```sh
scripts/release/kit.sh notary <AuthKey_<KeyID>.p8> --key-id <KeyID> --issuer <Issuer ID>   # 每台 Mac 一次（匯入封裝時自動做）
scripts/release/kit.sh export <輸出.dmg> [--identity <SHA-1>]                               # 這台 Mac
    [--notary-key <AuthKey_<KeyID>.p8> --key-id <KeyID> --issuer <Issuer ID>]             # 公證金鑰留在原處時
scripts/release/kit.sh import <封裝.dmg> [--platform macos|windows|all]                     # 同事的 Mac
scripts/release/kit.sh check [--platform macos|windows|all]                                 # 任何一台：能不能發版
```

### 封裝裡有什麼

| 檔案 | 內容 |
|---|---|
| `identity.p12` | team `6ZFGXDJSXR` 的「Developer ID Application」憑證與私鑰，以封裝的密碼加密 |
| `identity.cer` | 同一張憑證（公開的部分），用來讀出名稱與到期日 |
| `release/` | `~/.local/share/claude-manager-release/` 的完整複本：`updates/release-private.pem`（發行金鑰）、`windows/release-private.pem`（Windows 執行環境金鑰）、`notary/AuthKey_<KeyID>.p8` 與 `notary/notary.json`（公證用的 App Store Connect API 金鑰與它的 Key ID、Issuer ID） |
| `kit.json` | team、身分的 SHA-1、憑證名稱與到期日、建立時間、公證金鑰的 Key ID 與 Issuer ID，以及每個檔案的大小與 SHA-256；不含任何密碼或金鑰內容（`scripts/release/kit_inventory.py`） |

整個封裝是 `hdiutil` 的 AES-256 加密映像（權限 600）。Windows 的審核過執行環境、`gh` 的登入、私有的 deny 清單都不在裡面（見下方）。

### 密碼

- 在終端機輸入，不顯示；匯出時輸入兩次比對。標準輸入不是終端機時讀第一行（給測試用）。
- 腳本不接受以命令列參數或環境變數傳入密碼，不印出，也不寫進任何檔案；交給 `hdiutil` 與 Swift 輔助程式（`scripts/release/kit_identity.swift`）時都走標準輸入。至少 12 個字元；建議用密碼管理工具產生的長隨機字串。
- 同一個密碼同時加密映像與裡面的 `.p12`。

### `export`（這台 Mac）

1. 輸出檔名必須以 `.dmg` 結尾、還不存在（不覆蓋任何檔案）。
2. 在登入鑰匙圈找 team `6ZFGXDJSXR` 未過期、未撤銷的「Developer ID Application」身分；不只一個時（例如續發後新舊並存）停下並列出，以 `--identity <SHA-1>` 指定。
3. 發行資料夾必須有發行金鑰，不能有符號連結或檔案以外的東西；沒有 Windows 金鑰或公證金鑰時提示（同事就不能發 Windows 版或公證）。公證金鑰可以留在下載的地方：`--notary-key <.p8> --key-id <KeyID> --issuer <Issuer ID>` 只把它放進封裝（`release/notary/`），不複製到發行資料夾；發行資料夾已有公證金鑰時不接受這個選項。
4. 讀密碼，再以 Security.framework 只匯出那一個身分。**macOS 會詢問是否允許匯出私鑰，要輸入登入密碼並允許。**
5. 寫 `kit.json`，建立加密映像，再以同一個密碼掛載一次、核對每個檔案的 SHA-256，最後才放到輸出位置。暫存資料夾（700）與掛載在結束時一律刪除、卸載。
6. 印出封裝的大小與 SHA-256、身分與到期日、包含的發行檔案路徑。

### `import`（同事的 Mac）

1. 以密碼掛載（`-nobrowse -readonly`，掛在 `$TMPDIR` 底下的私有暫存資料夾）；密碼錯誤或不是封裝就停下。
2. 核對 `kit.json`：team、檔案正好是清單列的那些、每個的 SHA-256、沒有連結。
3. 發行資料夾裡已經有內容不同的同名檔案時，**什麼都不改就停下**，請他先移開；內容相同的略過。
4. 鑰匙圈已有這個身分就略過，否則匯入登入鑰匙圈，並讓 `/usr/bin/codesign` 可以使用它。**第一次簽章時 macOS 仍會詢問，選「永遠允許」。**
5. 發行檔案放進 `~/.local/share/claude-manager-release/`（檔案 600、資料夾 700）。
6. 身分還不被信任時提示補上 Developer ID 中繼憑證（裝 Xcode 會帶，或從 https://www.apple.com/certificateauthority/ 下載「Developer ID - G2」）。
7. 有公證金鑰時以 `xcrun notarytool store-credentials "$CM_NOTARY_PROFILE"`（預設 `claude-manager-notary`）存進他的鑰匙圈（notarytool 會向 Apple 驗證）。
8. 執行 `release.sh --check --platform <平台>`，列出還缺的工具與檔案。只是告知，不影響匯入成功與否。

### `notary`

把從 App Store Connect（使用者與存取權限 › 整合 › App Store Connect API）下載的 `.p8` 放進 `notary/AuthKey_<KeyID>.p8`（600），寫 `notary/notary.json`，再存成 keychain profile。Key ID 是 10 個字元，Issuer ID 是金鑰清單上方的 UUID。`.p8` 只能下載一次：確認 `release.sh --check` 通過後，自己刪掉「下載項目」裡那份。

### `check`

列出這台 Mac 的 Developer ID 身分（是否被信任）、公證 profile（以 `notarytool history` 問 Apple）、發行金鑰（與 Windows 執行環境金鑰）是否都在，再執行 `release.sh --check`；任何一項缺少就以 1 結束。發行資料夾沒有公證金鑰檔只是提醒：發版只需要 profile，匯出封裝時再以 `--notary-key` 帶上金鑰檔。

### 交接

- **封裝檔與密碼分兩個管道給**：例如封裝檔用隨身碟或公司檔案分享，密碼當面說或用另一個即時通訊；不要放在同一封信、同一個對話或同一個雲端資料夾。
- 同事匯入成功、`kit.sh check` 通過後，雙方刪掉傳遞用的封裝檔副本（這台 Mac 留一份放在安全的地方當備份也可以）。
- 封裝與密碼要當成私鑰本身保管：任何一個外洩都要當成全部外洩處理（見下方）。

### 同事的 Mac 要先有的

照〈前置條件〉：

- Apple Silicon 的 Mac、Xcode（或 Command Line Tools 加 Developer ID 中繼憑證）、Homebrew 的 `openssl@3`。
- macOS 版：`just`、`pnpm`、`cargo`（版本照 `rust-toolchain.toml`）、`cargo-zigbuild`、`zig`、`go`。
- Windows 版：`cargo-xwin`、`makensis`、`7zz`、`mingw-w64`（版本符合 `scripts/windows/qemu-build-lock.json`）、`rustup target add x86_64-unknown-linux-musl`、審核過的執行環境（`docs/windows/BUILD.md`，不在封裝裡，另外準備）。
- 發布：`gh` 與 `curl`（見下一節）。
- 他也要推送程式碼時：`scripts/dev/install-hooks.sh` 與私有的 deny 清單（〈私有路徑與 deny 清單〉，用不經過倉庫的方式給）。

### 誰能寫入 GitHub

- 2026-12-09 專案負責人決定：同事用**他自己的 GitHub 帳號 `fengqing-git`** 發布（他已經是 `zoefix/claude-manager` 有寫入權限的協作者），不共用 `zoefix` 的登入。
- 腳本的允許清單是 `scripts/release/lib.sh` 的 `github_identities=(zoefix fengqing-git)`（〈金鑰與身分〉寫了怎麼增減）。同事在他的 Mac 上以 `gh auth login` 登入自己的帳號（腳本從不替他登入或切換帳號），`release.sh` 與 `linux-image.sh` 的每個寫入前都會確認登入的是清單裡的帳號。GitHub 的紀錄會寫出是誰建立、發布的 Release，撤銷時也只影響他。
- 封裝不包含任何 GitHub 憑證。
- 推送程式碼：推送的帳號同樣要在清單裡；commit 的作者與提交者照舊是 zoefix 的 noreply 位址（〈推送前檢查〉的 (c) 沒變），所以同事的倉庫也要設成那個身分，並裝好推送前檢查與私有的 deny 清單。
- `export-public.sh push` 只用於當初的橋接，照舊只允許 `zoefix`。
- 發布前照舊要取得專案負責人對那一次發布的明確同意。

### 撤銷與更換

- **Developer ID 憑證外洩**：到 Apple Developer 網站（Certificates, Identifiers & Profiles）撤銷那張憑證，網站不提供時聯絡 Apple Developer Program 支援，並說明外洩的時間點。之後在 Xcode 建一張新的，重簽並公證新版本，再重做封裝。
  - App 的更新檢查只要求「Apple 的 Developer ID 憑證鏈、同一個 Team ID、同一個 bundle id」，所以用新憑證簽的版本，已安裝的 App 仍會接受（〈要求，而不是一張憑證〉）。
  - 已安裝的舊版能不能繼續開，要看 Apple 設定的撤銷日期：在那之後簽的會被 Gatekeeper 拒絕，之前簽、已公證的通常不受影響。
- **公證用的 API 金鑰外洩**：在 App Store Connect 撤銷那把金鑰，建一把新的，每台 Mac 跑一次 `kit.sh notary`，再重做封裝。舊金鑰只能用來送公證，不能簽 App。
- **發行金鑰外洩**：照〈金鑰與身分〉換金鑰（新公鑰先加進 `RELEASE_KEYS`、發行一版同時信任新舊兩把、之後改用新金鑰並拿掉舊的）；確定外洩時盡快發行不再信任舊鑰的版本。
  - macOS 的更新另外要求 Developer ID 簽章，只有發行金鑰還不夠。
  - Windows 的安裝程式沒有 Authenticode：發行金鑰加上 GitHub 寫入權限就能發出假更新，所以兩者要一起檢查。
  - Windows 執行環境金鑰照 `docs/windows/BUILD.md` 換。
- **同事不再負責發版**：請他刪掉發行資料夾、鑰匙圈裡的身分（「鑰匙圈存取」裡刪除那張憑證與私鑰）與 notary profile；在 GitHub 拿掉 `fengqing-git` 的協作者權限，並從 `github_identities` 拿掉他（〈金鑰與身分〉）；撤銷 API 金鑰。無法確認他已刪除時，照上面三項當成外洩處理。
- **換封裝密碼**：重新 `export` 一份、用新密碼交出去。舊的封裝檔仍能用舊密碼打開，所以舊密碼外洩時，要照上面換掉裡面的東西，而不是只換密碼。

## 公開倉庫：在 GitHub 開發

2026-12-09 起，用戶端直接在公開倉庫 `zoefix/claude-manager` 開發：GitHub 的 `main` 是主幹，每個分支都從它開、推到 GitHub、以 pull request 合併。之前在私有倉庫累積的歷史不公開；當時的整合成果以一次「橋接提交」接到 GitHub 的 `main`（〈橋接提交與匯出〉），之後不再匯出。後台不在這個倉庫，也不公開。

```
GitHub main ─switch -c─▶ 本機分支 ─commit（zoefix）─▶ git push（pre-push 檢查）─▶ GitHub 分支 ─PR、取得同意─▶ main
                                                                                                             │
                                                      ./release.sh <版本> --commit <main 上的 commit> ◀──────┘
```

- **推分支、開 pull request 不必另外問；合併進 `main`、發版、部署都要先取得專案負責人的明確同意**，同意只對那一次有效。不強制推送 `main`。
- 公開的 commit 作者與提交者都是 `zoefix <277453498+zoefix@users.noreply.github.com>`（倉庫本身的 `user.name`／`user.email`），保留 `Co-Authored-By: Claude …` 這類 trailer。寫入 GitHub 的帳號必須在〈金鑰與身分〉的允許清單裡（`zoefix`、`fengqing-git`）：https 推送用 `gh auth git-credential` 時，`gh api user --jq .login` 必須是其中之一。pre-push 檢查看不到 git 用哪個帳號登入，這一項要自己確認。
- 每一次推送前都會跑外洩檢查（〈推送前檢查〉）；檢查不通過就什麼都不會推出去。

### 開始一個分支

```sh
git remote add github https://github.com/zoefix/claude-manager.git       # 第一次
scripts/dev/install-hooks.sh --private-remote <私有倉庫的推送網址>         # 第一次；檢查程式改了之後再跑一次
git fetch github
git switch -c <分支> github/main             # 或 git worktree add -b <分支> <資料夾> github/main
# 修改、測試、commit（倉庫本身的身分是 zoefix）
git push -u github <分支>                    # pre-push 檢查通過才推出
gh pr create --repo zoefix/claude-manager --base main --head <分支>
```

測試：`python3 -I -m unittest discover -s scripts/release -p 'test_*.py'`，以及同樣的指令把 `-s` 換成 `scripts/dev`。

### 推送前檢查

`scripts/dev/install-hooks.sh [--repo <路徑>] [--private-remote <推送網址>]…` 在 git common dir（所有 worktree 共用）裡設定好，可以重跑：

1. `hooks/cm-push-check/`：檢查程式（`export_public.py`、`push_scan.py`、`push_check.py`）的複本，所以每個 worktree 不論 checkout 哪個分支都跑同一份。檢查程式改了要再跑一次安裝。
2. `hooks/pre-push`：沒有就建立；有、而且含這支腳本寫的區塊（`# >>> cm-push-check` 到 `# <<< cm-push-check`）時只換掉那一段；別人寫的 hook 不動，印出要放在最前面的幾行並以 1 結束。`core.hooksPath` 有設定時 git 不會執行這裡的 hook，直接停下。
3. `info/exclude`：`scripts/release/public-exclude.txt` 列的私有路徑（同樣以標記包住，重跑只換那一段，其他行保留）。公開分支的 checkout 裡就算放了 `CLAUDE.md` 這類私有檔案，`git add` 也不會加進去。已追蹤的檔案不受影響；在私有分支上要新增這些路徑底下的檔案時用 `git add -f`。
4. `info/cm-private-remotes`：`--private-remote` 給的推送網址，一行一個，`check-push` 跳過它們（私有倉庫）。其他每一次推送都檢查，包括之後新加的 remote。安裝時會列出每個 remote 會不會被檢查。
5. deny 清單還不在私有位置時提醒：在那之前每次要檢查的推送都會被拒絕。

hook 執行的是 `export-public.sh check-push <remote> <url>`（手動也可以：stdin 給 git 傳給 pre-push 的每行 `<本機 ref> <sha> <遠端 ref> <sha>`）：

- **檢查哪些 commit**：要推的 ref 底下，遠端任何 ref 都還沒有的每一個 commit。遠端已有的是 `git ls-remote` 列出的所有 ref（GitHub 上包括 pull request 的 `refs/pull/*`；GitHub 的 SSH 網址改用 https、不帶帳密列出）、這裡的 `refs/remotes/<remote>/*`，以及要更新的 ref 原本的值；列不出來時只用後兩者，提示後照樣檢查（檢查的 commit 只會變多）。annotated tag 本身的 tagger 與訊息也檢查；刪除 ref 不必檢查。
- **只看每個 commit 自己的變更**（對每個 parent 的 `git diff-tree`，不重建整棵樹）。merge 只看和每個 parent 都不同的檔案，也就是它自己解衝突的部分。命中任何一項就拒絕整次推送：
  - (a) **內容**：新增的行（任何 parent 的版本都沒有的行；二進位檔看新出現的命中）做和匯出相同的外洩檢查：私鑰區塊；GitHub、Anthropic、AWS、Slack、Cloudflare、Turnstile 的權杖；email（zoefix 的 noreply、範例與保留網域以外）；回報編號；deny 清單的樣式。新檔案另看 `.env` 與金鑰的檔名。刻意保留的測試資料依推送的那個 commit 裡的 `public-allow.txt`。公開分支裡沒有私有路徑，所以不檢查「提到私有路徑」。
  - (b) **私有路徑**：新增、修改或刪除推送的那個 commit 的 `public-exclude.txt` 列的路徑。推送的 commit 沒有 `public-exclude.txt` 或 `public-allow.txt`（不是公開倉庫的分支）時直接拒絕。
  - (c) **身分**：作者與提交者（tag 是 tagger）都必須正好是 zoefix noreply。遠端已有的 commit，以及 `public-foreign-commits.txt`（推送所在 checkout 的工作目錄那份）列出的 commit 除外。
  - (d) **訊息**：權杖、deny 樣式、回報編號；email（zoefix、範例與保留網域、Claude co-author trailer 的 Anthropic noreply 位址以外；清單裡的外來 commit 可以帶它自己的作者與提交者位址）；私有網路的網址：`scheme://` 或 `user@主機:` 接 10/8、172.16/12、192.168/16、100.64/10、169.254/16 的位址或 `.lan`、`.internal`、`.intranet`、`.corp`、`.localdomain`、`.home.arpa` 的主機，以及「私有位址:埠」。
- 拒絕時每行寫出 commit 的前 12 碼、`檔案:行`（訊息是 `message:行`）、規則與命中的內容（權杖只印開頭），依 commit 的順序，最多 60 行。所有 commit 的身分與訊息先看完，已經超過 60 項就不再看內容，所以不小心推了私有歷史時立刻停下（1929 個 commit 約 0.6 秒）。

### 私有路徑與 deny 清單

- `scripts/release/public-exclude.txt` 列私有路徑，本身公開。`scripts/release/public-deny.txt` 是私有的樣式（內部網址、帳號、本機使用者路徑、已知的回報編號），不能公開，所以放在倉庫外：預設 `$(git rev-parse --path-format=absolute --git-common-dir)/info/public-deny.txt`，`CM_PUBLIC_DENY` 可以指定別的絕對路徑。
- `check-push` 只讀這個位置，找不到就拒絕推送。`export-public.sh check`／`export`／`push` 也先讀這裡；還沒搬時暫時讀追蹤中的那份並提示（`CM_PUBLIC_DENY` 有設定時不退回）。
- 搬法：在私有倉庫、每台要推送的電腦各做一次：

  ```sh
  info="$(git rev-parse --path-format=absolute --git-common-dir)/info"
  install -m 600 scripts/release/public-deny.txt "$info/public-deny.txt"
  scripts/release/export-public.sh check --rev HEAD           # 不再提示 tracked，照樣通過
  git rm --cached scripts/release/public-deny.txt             # 在私有分支上 commit；工作目錄裡的檔案留著
  ```

  `public-exclude.txt` 繼續列著這個路徑，所以它不會被加進公開分支（(b) 會擋）。其他電腦（例如 Windows 測試機）用不經過任何倉庫的方式把檔案複製到它自己的 `info/`。

### 私有分支搬到 GitHub

`scripts/dev/transplant.sh <私有基準> <私有分支頭> <GitHub 基準> <新分支>`：把私有歷史上 `<私有基準>..<私有分支頭>` 的 first-parent 那一條依序重放到 `<GitHub 基準>` 上，成為本機的新分支（merge 變成一個 commit，內容是它對 first parent 的變更）。

- 兩邊的歷史無關，每個 commit 以 `git merge-tree --write-tree` 做三方合併（基準是它的 first parent）；三棵樹都先去掉私有路徑（GitHub 基準與私有分支頭兩份 `public-exclude.txt` 的聯集）。結果沒有變化的 commit 略過（它的變更已經在了）。
- 新 commit 的作者與提交者是 zoefix，訊息與 trailer 一字不改；作者時間沿用原本的，提交時間是現在，都記成 UTC。
- 衝突就停下：列出衝突的檔案與 `CONFLICT` 訊息，不建立分支，並說明已經重放到哪個 commit。GitHub 基準離私有基準越近衝突越少：橋接提交之後，從私有分支在橋接時的整合點開始搬。
- 只寫入物件與一個新的 ref，不碰任何 checkout、index 或 HEAD，也可以在 bare repository 執行；分支已經存在就拒絕。
- 做完後對新分支跑〈推送前檢查〉的 (a)～(d)（GitHub 基準當作遠端已有）。有命中時分支留著讓人修正，但 hook 會擋下推送，以 1 結束。印出新分支的 commit。

### 橋接提交與匯出

私有歷史只接到 GitHub 一次：取得同意後，以 `export` 把私有整合成果的檔案樹做成 GitHub `main` 上的一個 zoefix commit（沒有 trailer），再以 `push` 推送。之後開發都走上面的分支流程，不再匯出；GitHub 的 `main` 開始有帶 trailer 的 commit 之後，`export`／`push` 的「沒有 trailer」檢查會拒絕它，這是預期的。

```sh
scripts/release/export-public.sh check                                  # 只建檔案樹並做外洩檢查，什麼都不改
scripts/release/export-public.sh export [--rev <私有 rev>] [--message <訊息>]   # 印出新 commit
scripts/release/export-public.sh push                                   # 取得同意後；印出推送的 commit
```

- 匯出前先把本機公開倉庫快轉到 GitHub 的 `main`（`git fetch` 後 `git merge --ff-only origin/main`）；GitHub `main` 上不是 zoefix 或帶 trailer 的 commit 都要先列進 `public-foreign-commits.txt`（〈外來 commit〉）。
- **只能以 `zoefix` 推送。** `push` 一開始就以 `gh api user --jq .login` 確認是 `zoefix`（`lib.sh` 的 `github_write` 允許清單裡的其他帳號在這裡不算：這個指令只用於當初的橋接提交），推送前再確認一次；不是就停下。腳本從不執行 `gh auth switch`、`gh auth login` 或 `gh auth logout`。
- 不強制推送：GitHub 上的 `main` 必須是我們 `main` 的祖先。

#### 匯出（`export`）

1. 檔案樹：私有 rev（預設 `HEAD`）的 `git archive`，只含追蹤中的檔案，去掉 `scripts/release/public-exclude.txt` 列的私有路徑（`.gitignore` 的寫法，不支援 `!`）。符號連結與使用 `export-ignore`／`export-subst` 的 `.gitattributes` 一律拒絕。
2. 外洩檢查，任何一項命中就停下、公開倉庫完全不動：
   - 私鑰區塊；GitHub、Anthropic、AWS、Slack、Cloudflare、Turnstile 的權杖；`.env` 與金鑰的檔名；
   - email：zoefix 的 noreply、範例與保留網域（`example.com`、`.test`、`.invalid`、`.local` 等）以外的都算；授權與聲明檔（`LICENSE*`、`NOTICE*`、`COPYING*`、`THIRD-PARTY*`）引用的作者地址除外；
   - 回饋的回報編號（「回報」或 report 後面接 8 碼）；
   - deny 清單的樣式：內部網址、帳號、本機使用者路徑、已知的回報編號（〈私有路徑與 deny 清單〉）；
   - 提到被排除路徑的路徑或連結（從檔案所在的資料夾或倉庫根目錄算起）。

   刻意保留的測試資料（假的金鑰、redaction 測試的字串等）寫在 `scripts/release/public-allow.txt`：每行是「路徑 TAB 命中內容要符合的正規式 TAB 原因」，越窄越好；沒用到的項目會提示。訊息裡的權杖只印出開頭。
3. 公開倉庫：`CM_PUBLIC_REPO`，預設 `/Volumes/Data/Developer/rust/claude-manager-public`。第一次匯出時建立：`git init -b main`、倉庫本身的 `user.name`／`user.email` 設為 zoefix、`origin` 為 `https://github.com/zoefix/claude-manager.git`。之後每次先確認：倉庫設定只有這些、`origin` 正確、在 `main` 上、沒有未提交的變更，而且既有的 commit 全是 zoefix、沒有 trailer（清單裡的外來 commit 除外）。
4. 把檔案樹完整鏡像進去（`.git` 以外全部換掉，包括被忽略的檔案），以環境變數把作者與提交者設為 zoefix、時間記為 UTC 後 commit（不用全域設定）。檔案樹沒有變化時拒絕。確認新 commit 正好包含匯出的檔案後印出 SHA。

#### 推送（`push`）

1. `gh api user --jq .login` 必須是 `zoefix`（`gh` 用絕對路徑，環境同 `lib.sh`：不讀 `GH_REPO`，`GH_HOST` 固定為 github.com）。
2. `origin` 的網址（git 展開 `insteadOf` 之後）必須正好是 `https://github.com/zoefix/claude-manager.git`，倉庫設定只能有匯出寫的那幾項。
3. `main` 上每個 commit 的作者與提交者都必須正好是 zoefix noreply，訊息沒有任何 trailer（清單裡的外來 commit 除外）；`main` 的檔案樹再做一次外洩檢查（同樣的 deny 清單），也不能含私有路徑。
4. 抓 GitHub 的 `main`（有的話）：它的每個 commit 同樣必須全是 zoefix、沒有 trailer（清單裡的外來 commit 除外），而且是我們 `main` 的祖先。已經相同就只印出 SHA。GitHub 還沒有的清單 commit，各自的檔案樹也做一次外洩檢查。
5. 推送 `main`（不帶 `+`、不帶 `--force`、不推 tag），確認 GitHub 的 `main` 就是這個 commit，印出 SHA 給 `release.sh --commit`。

git 一律在隔離的環境執行：`GIT_CONFIG_GLOBAL=/dev/null`、`GIT_CONFIG_NOSYSTEM=1`、清掉所有 `GIT_*` 環境變數、不詢問帳密，並以 `-c credential.helper= -c credential.helper='!<gh 的絕對路徑> auth git-credential'` 只用 `gh` 的憑證；只允許 https、不執行 hook、不簽章。全域的 `url.*.insteadOf`、SSH 金鑰或鑰匙圈裡其他身分的憑證都用不上。

只給測試用：`CM_EXPORT_TEST_REMOTE` 是取代 GitHub 的本機 bare repository（必須是絕對路徑）；只有和它一起設定時，`CM_EXPORT_TEST_GH_LOGIN` 才能取代 `gh` 的登入檢查。

### 外來 commit

不是 zoefix 的 commit（貢獻者的 commit、GitHub 做的 merge）：

- **已經在 GitHub 上的**（pull request 在 GitHub 合併的，或還開著的 pull request 的 `refs/pull/*`）不再受 `check-push` 檢查，在本機合併或疊上新 commit 後推送也一樣。
- **還不在 GitHub 上的**（例如從貢獻者的 fork 直接抓來的）要先取得同意，逐一寫進 `scripts/release/public-foreign-commits.txt`：每行「完整 40 字元的小寫 SHA TAB 同意的日期（`YYYY-MM-DD`）TAB 原因」；格式不對、SHA 不完整或重複時，`check`、`export`、`push`、`check-push` 都停下。列出的 commit 不受 (c) 限制，訊息裡可以有它自己的作者與提交者位址；內容與訊息的其他檢查照舊。SHA 涵蓋內容、父 commit 與訊息，作者、時間、訊息都相同但內容不同的 commit 也不算數。
- `export`／`push` 照舊要求公開 `main` 上每個不是 zoefix 或帶 trailer 的 commit 都在清單裡（合併的 commit 有兩個父 commit 時，另一邊帶進來的 commit 也要逐一列出），`push` 另外對 GitHub 還沒有的清單 commit 做一次檔案樹的外洩檢查。清單只從推送或匯出所在 checkout 的工作目錄讀，清單本身是公開的。
- 目前列出：`0565af0b1bd3…`（2026-12-03，pull request #4）；`12679ca1d551…`、`86d1f5869b69…`、`68cbcae4b25d…` 與合併的 `7852e82a097e…`（2026-12-05，pull request #6）；`b954961ca3f9…` 與合併的 `41410dec3b51…`（2026-12-05，pull request #7）；pull request #8、#9、#11、#13 在 `0d27a087a878…` 之後的 68 個 commit（含各分支自己的合併）與合併的 `2194a9ffaeec…`、`01b0ca30b2df…`、`922ef9d8be97…`、`7f1446f7dbdf…`（2026-12-09）；`1f6e61deb7e2…` 與合併的 `efdd63ff5228…`（2026-12-09，pull request #14）；`abcaae5e9f8f…` 與合併的 `d6f53f7dc679…`（2026-12-09，pull request #15）。

### 發版

`release.sh` 不變：pull request 合併進 `main` 並取得發版的同意後，`./release.sh <版本> --commit <GitHub main 上的 commit> --dry-run`，再照〈`--commit`：發布到 GitHub〉發布。`--commit` 是完整 40 字元，必須在 GitHub 的預設分支裡。

## QEMU 原始碼與授權全文

每個 App Release 都附這兩個檔案（`THIRD-PARTY-NOTICES.md` 說明它們涵蓋什麼），放在版本資料夾裡。`release.sh` 在建置之後組好原始碼封存（沿用已建好的檔案時也一樣，通常直接取快取）並寫授權全文；沿用已建好的檔案時沿用那時寫的授權全文，沒有才重寫。`CM_RELEASE_FAKE_ARTIFACTS=1` 時兩者也是替身，必須已經在版本資料夾裡。

**`Claude-Manager-<版本>-qemu-source.tar.xz`**（約 190 MiB）：`scripts/release/qemu_source.py build` 組成。

- 內容：QEMU 在鎖檔 commit 的原始碼、建置用到的 QEMU 子專案（dtc、keycodemapdb，依 QEMU 的 wrap 檔）、glib（與它的 gvdb、pcre2 與 Meson 建置檔、proxy-libintl）、libffi、pixman、zlib、Windows 資料檔來源的官方 `qemu-11.1.0.tar.xz`，以及兩個平台的建置腳本、鎖檔、裝置清單、patch 與 Windows 版本資訊用的圖示，另附 README 說明每一份對應哪個出貨的檔案。上游檔案照下載的原樣放在 `sources/`。
- 驗證：鎖檔只釘 commit 的來源（GitHub 與 GitLab 依 commit 產生的 `.tar.gz`），SHA-256 記在 `scripts/release/qemu-source-lock.json`；pcre2 的檔案由 glib 的 wrap 檔釘住；官方原始碼也記在同一份鎖檔。不符就停下。兩個建置腳本不讀這份鎖檔，所以更新它不會讓 QEMU 重新建置。
- 改了 QEMU 的鎖檔（`scripts/macos/qemu-lock.json`、`scripts/windows/qemu-build-lock.json` 或 `qemu-source-lock.json` 的版本）之後，執行一次 `python3 -I scripts/release/qemu_source.py pin`（要連網）重新記下各封存的 SHA-256 並提交；沒有做時 `build` 會停下並提示。`pin` 另外以 `git ls-remote` 記下 glib 的 `libffi.wrap` 所跟的分支（`meson`）當時指向哪個 commit：macOS 的建置照 wrap 取那個分支，Windows 的鎖檔釘住 commit。
- 快取：下載放在 `target/qemu-source/downloads/`，組好的封存放在 `target/qemu-source/archives/`，以這支腳本、各鎖檔、patch、建置腳本與其他放進封存的檔案為鍵；這些都沒變就直接沿用（複製前核對快取檔的 SHA-256）。第一次約下載 200 MB。同樣的輸入產生同樣的位元組（排序的項目、固定的時間、擁有者與權限）。超過 2 GiB 就停下。

**`THIRD-PARTY-LICENSES.txt`**（約 2.9 MB）：`scripts/release/licenses.py generate`，只用 Python 標準函式庫、離線執行。

- 內容：Claude Manager 的 `LICENSE`、`NOTICE`；QEMU 與兩個平台連結進它的一切（見下）；Rust 標準函式庫（工具鏈的 `COPYRIGHT-library.html`）與 musl libc（Zig 所附 musl 原始碼的 `COPYRIGHT`）；每個出貨程式所含的 Rust crate；介面在執行時用到的 npm 套件；最後是不在 App 裡、由帳號的 Linux 自己下載的 Codex（照 `THIRD-PARTY-NOTICES.md` 裡的那一節）。每一項寫名稱、版本、授權（SPDX）與來源，以及套件本身帶的授權與 notice 檔（含它的版權行）；沒有這種檔案的套件，附上它的作者與 `scripts/release/license-texts/` 裡該授權的標準全文。多個套件一字不差的全文只印一次，放在檔案最後的 Shared texts。
- Rust 的範圍：`cargo tree --frozen -e normal,build` 照實際的目標與 feature 列出（`licenses.py` 的 `BUILDS`）：macOS 的 `cm-cli`、`cm-daemon`、`cm-hostctl`、`cm-plugin-host`、`cm-plugin-cli`、`cm-vmhelper`（`helper`）、`cm-desktop`（`tauri/custom-protocol`）；Windows 的 `cm-cli`、`cm-desktop`、`cm-daemon`、`cm-hostctl`、`cm-plugin-host`、`cm-plugin-cli`、`cm-runtime-service`；兩種 Linux（musl）的 `cm-guest-bridge`（`guest`）與 `cm-desktop-display`。包含 build script 與 procedural macro 用的 crate，不含 workspace 自己的 crate；`vendor/russh` 照列。`test_licenses.py` 檢查 `BUILDS` 與 `release.sh`、`justfile`、`vm-assets.sh`、`package.py` 實際建的一致。
- QEMU 的範圍（`scripts/release/qemu_licenses.py`）：QEMU 本身（`LICENSE`、`COPYING`、`COPYING.LIB`）、libfdt（dtc）、keycodemapdb、glib、gvdb、pcre2、proxy-libintl、libffi、pixman、zlib，全文逐字取自 `qemu_source.py` 快取裡核對過的原始碼（`--qemu-cache`，預設 `target/qemu-source`；只讀快取、不連網，缺檔或雜湊不符就停下）；另加 Windows 版靜態連結的 mingw-w64 與 GCC 執行階段，全文在 `scripts/release/license-texts/qemu/`（mingw-w64 的取自鎖檔版本的 Homebrew mingw-w64，`test_qemu_licenses.py` 在有安裝時比對）。`stage-binaries.sh` 先以 `qemu_source.py fetch` 補齊快取（第一次要連網），`release.sh` 用組原始碼封存時的同一份快取。QEMU 鎖檔或 wrap 多了 `COMPONENTS` 沒列的元件時會停下。
- npm 的範圍：從 `apps/desktop/package.json` 的 `dependencies` 出發，沿著各套件的 `dependencies`、已安裝的 `optionalDependencies` 與非選用的 `peerDependencies`，以 Node 的解析方式走 `node_modules`（pnpm 的連結）。
- 授權必須是 `ACCEPTED` 裡的（寬鬆授權與 MPL-2.0）；`A OR B` 只要有一個可用的選項即可，檔案會寫出實際採用的（例如 `self_cell` 的 `Apache-2.0 OR GPL-2.0-only` 採用 Apache-2.0）。其他授權、看不懂的運算式、沒有授權檔又沒有標準全文的套件都會讓它停下並列出全部問題。
- 出貨：macOS 由 `scripts/macos/stage-binaries.sh`（`just bundle`）寫進 `Contents/Resources/THIRD-PARTY-LICENSES.txt`，旁邊是 `LICENSE`、`NOTICE`（Tauri 的 bundle resources，簽章之前放入，所以在簽章範圍內）。Windows 的安裝程式不放，只靠 Release 的這個檔案。App 的「設定 › 關於與診斷 › 開放原始碼授權」在 macOS 開啟 App 內的那份（桌面殼的 `licenses_open`，路徑由殼自己決定），在 Windows 或沒有內附的建置開啟 `https://github.com/zoefix/claude-manager/releases/download/v<版本>/THIRD-PARTY-LICENSES.txt`。

## Linux 映像：`scripts/release/linux-image.sh`

```sh
scripts/release/linux-image.sh [--commit <公開 commit>] [--work <資料夾>] [--yes] [--dry-run]
```

發布 `scripts/linux-packages/{arm64,amd64}.json` 的 `image` 釘住的 Debian 映像（兩份鎖檔的版本必須相同，目前是 `20261021-2638`）。換映像時先用 `packages.py pin --image <版本>` 更新鎖檔（`docs/instance.md`），再跑這支腳本。同樣要先取得使用者同意；`--dry-run`、`--yes` 與上面相同。

1. 檢查 GitHub（只讀）：`gh` 登入的帳號在允許清單裡（〈金鑰與身分〉）；有 `--commit` 時同上檢查 commit（沒有時 tag 打在預設分支當時的最新 commit）；tag `linux-image-<版本>` 還不存在。
2. 下載 `https://cloud.debian.org/images/cloud/<release>/<版本>/SHA512SUMS`。Debian 沒有簽這個檔；它是用 HTTPS 新抓的，而且必須仍列出鎖檔 `manifest_sha512` 那份映像清單，證明和解析套件時是同一個資料夾。
3. 下載兩個 `.tar.xz` 到 `target/linux-image-release/<版本>/`（中斷可續傳；已下載的照樣重新核對）。SHA-512 必須等於 `SHA512SUMS`，不符就刪掉。
4. 用和 App 相同的方式讀出壓縮檔最上層唯一的 `disk.raw`，算出 `rawSha512`，必須等於 `SHA512SUMS` 的 `<映像名稱>.raw`。
5. 寫並簽兩份元件清單，以 App 的方式驗證（欄位、網址、大小、兩個 SHA-512）。
6. `gh release create linux-image-<版本> --draft --prerelease --latest=false`，上傳四個檔案並核對（同上）；輸入映像版本確認；`gh release edit --draft=false --prerelease --latest=false` 發布；核對檔案與 tag，確認 latest 仍是原本那一版（萬一變成這個 Release，把原本的設回 latest 並停下；問不到時也停下，不當成沒有變）；清單下載回來逐位元組相同並通過驗證，映像的公開網址大小正確。

## 檢查了什麼

| 項目 | 檢查 |
|---|---|
| 簽章 | 每份簽章文件以 App 信任的公鑰（依 `keyId`）用 OpenSSL 驗證；簽章用的私鑰本身也必須是其中一把 |
| 發行文件 | 欄位完全符合、`typ`、`v`、版本、平台、檔名、大小、SHA-256 與實際檔案相同、`createdAt` 是 RFC 3339 |
| 更新指標 | 同上，`typ` 是 `latest`，內容等於這一版的發行文件，說明等於說明檔，`patches` 等於這次做出的補丁；帶過來的上一版指標驗證通過、版本較舊 |
| 差異補丁 | 舊版檔案的大小與 SHA-256 等於那一版簽章的指標；舊版 App 會接受新版的簽章（否則不做，〈從自簽換成 Developer ID〉）；套用到舊版後和新版逐檔相同（內容、mode、連結）；macOS 結果通過 `codesign --verify --deep --strict` 與 Developer ID 的要求，Windows 兩版都符合簽章清單、就地更新舊版的複本後和新版相同、安裝程式帶的檔案正是建置時給的；比完整版小；沿用的補丁改為核對這些檢查留下的簽章紀錄（舊版、新版、做法與補丁檔都沒變，〈沿用〉）；發布後公開網址的大小正確（〈增量更新〉） |
| macOS App | 解開 zip 後 `codesign --verify --deep --strict`、簽章符合 Developer ID 的要求（`identifier "dev.zoe.claude-manager"`、Apple 的 Developer ID 憑證鏈、team `6ZFGXDJSXR`，見〈Developer ID 與公證〉）、每個 Mach-O 的 entitlements、強化執行環境、時間戳記與 Team ID（`scripts/macos/check-signing.py --hardened`）、公證票證與 Gatekeeper（`stapler validate`、`spctl` 為 `Notarized Developer ID`；`--without-notarization` 時只要求 `spctl` 認得這個 team 的 Developer ID，見〈在公證完成前發布〉）、bundle id 是 `dev.zoe.claude-manager`、`CFBundleShortVersionString` 是這個版本；每個 Mach-O 的最低 macOS 都不高於 App 的 `LSMinimumSystemVersion`（`scripts/macos/check-macos-binary.py app`）；`cm-daemon` 裡有正式伺服器網址、伺服器公鑰、商店公鑰、簽章用的發行公鑰與檢查更新的標記（`cm-build: app updates from GitHub Releases`，只有設了 `CM_BUILD_UPDATE_REPO` 的建置才有），主程式裡有伺服器網址（CSP）；桌面版小程式 `Contents/Helpers/Claude.app` 與 `Chrome.app` 的簽章分別符合 `identifier "dev.zoe.claude-manager.desktop"`、`"dev.zoe.claude-manager.chrome"` 與同樣的 Developer ID 要求、版本相同，它們的程式裡也有伺服器網址 |
| Windows | 建置後 `cm-daemon.exe`、`claude-manager.exe` 同上；安裝程式是 Windows 執行檔（`package.py` 另外驗證它簽的執行環境清單） |
| Xray-core | macOS App 裡的 `Contents/MacOS/xray` 與 Windows 執行環境資料夾裡的 `xray.exe` 都必須是 `scripts/xray/xray-lock.json` 那一份（`build.py verify`；macOS 的程式重新簽過，先把簽章正規化再比對），三個授權檔都在 |
| Xray-core 原始碼 | 發布（或演練）時先下載鎖檔的 `source.url`（上游該 commit 的原始碼封存），sha256 必須等於鎖檔的 `source.sha256`，否則什麼都不上傳 |
| QEMU 原始碼 | `qemu_source.py verify`：封存裡的 `SHA256SUMS` 與檔案相符，並含有 `scripts/release/qemu-source-lock.json` 釘住的每個上游封存與官方原始碼；每次下載都先比對釘住的 SHA-256 |
| 授權全文 | macOS App 的 `Contents/Resources/THIRD-PARTY-LICENSES.txt` 與這次寫的那份逐位元組相同，`LICENSE`、`NOTICE` 與 repo 根目錄的相同；有不認得授權的套件時 `licenses.py` 就停下 |
| GitHub | 身分、commit、tag；草稿與發布後的檔案清單、大小與 SHA-256；latest；公開網址下載回來的指標或清單，以及安裝檔、QEMU 原始碼封存與授權全文的大小（見上方） |
| Linux 映像 | 鎖檔、`SHA512SUMS`、壓縮檔與 `disk.raw` 的 SHA-512、元件清單（見上方） |

沒有檢查、也無法在這裡檢查的：

- 每次新的 Windows 發行套件仍須在實機上獨立驗證安裝、帳號保留與服務，不能以交叉編譯或舊版結果替代。
- 安裝程式本身沒有 Authenticode 簽章。macOS App 0.1.59 起有 Developer ID 簽章與公證；0.1.58 以前是自簽憑證、沒有公證，新使用者第一次從網路下載安裝時要在「系統設定 › 隱私權與安全性」允許。
- Apple 公證會不會接受，只有用真的 Developer ID 憑證送出、裝上之後才能確定。
- `scripts/windows/installer.nsi` 的「解除安裝」資訊版本號由 `package.py` 從根目錄 `Cargo.toml` 的 workspace 版本帶入（`-DAPP_VERSION`）。

## App 這一端

### 背景服務

- 啟動時、每 6 小時、以及 `update.check` 時讀自己平台的 `latest-<平台>.json`（只有手動檢查的失敗會顯示），依上方〈簽章文件〉驗證；比目前版本新時才算有更新。
- `update.download` 從 `releases/download/v<version>/<file>` 下載到 `<資料>/updates/<版本>/`：`.part` 中斷後以 `Range` 續傳，完成後核對大小與 SHA-256，不符就刪掉（`update_invalid`）；只保留一個版本，`verified.json` 記錄驗證結果。`update.file` 回答前再算一次雜湊。有對應這一版的補丁時下載的是補丁；補丁不符或發行網站沒有它才改下載完整版，連線中斷照樣續傳補丁，見〈增量更新〉。
- 最低版本在私有後台設定。帳號伺服器的任何請求回 426 `update_required` 時，狀態變成 `required` 並送出 `update.changed`：之後不能再啟動帳號（`update_required`），執行中的不受影響。最低版本取消後恢復。
- 方法、事件與錯誤碼見 `docs/protocol.md`。

### 安裝（桌面殼的 `update_install`）

介面先問使用者（會停止幾個執行中的帳號），再呼叫 `update_install`（沒有參數）：

- macOS：
  1. 取得 `update.file`，解壓（`ditto --noqtn`，不帶隔離標記）到 App 在磁碟上的位置旁邊（同一個卷宗，`.<名稱>.update-<pid>/`）。從「下載項目」或解壓縮的地方直接開啟、沒用 Finder 搬過的 App，macOS 會從唯讀的隨機位置執行（App Translocation）；這時以 Security.framework 的 `SecTranslocateIsTranslocatedURL`／`SecTranslocateCreateOriginalPathForURL` 查出原位置，更新、備份、helper 與重新開啟都用原位置。新版沒有隔離標記，重新開啟後不會再被 translocate。
     - 原位置不能寫入（唯讀卷宗或磁碟映像、沒有權限、macOS 隱私權保護拒絕，或查不出原位置）時回 `update_location_read_only`（`path`：App 在磁碟上的位置；能移到「應用程式」資料夾時另有 `applications`），什麼都不動。介面提供「在 Finder 中顯示」與「移到應用程式資料夾並重新開啟」。
  2. 檢查 `codesign --verify --deep --strict`、bundle id 與目前的 App 相同、版本相符；不符時刪掉、什麼都不動。
  3. 記下背景服務的 pid，停止所有帳號與背景服務（必須在替換之前：在執行中的背景服務底下換掉 App，它會失去鑰匙圈存取）。
  4. 交給分離的 helper（`apps/desktop/src-tauri/src/update/swap.sh`），App 結束。
  5. helper 等 App 與背景服務都結束（各最多 120 秒，否則刪掉暫存、重新開啟舊版，什麼都不動），把舊 App 移到 `.<名稱>.previous`、新的放到原位，開啟新版。上一次留下的 `.<名稱>.previous` 刪不掉時（例如另一位管理者擁有的檔案），解壓前就失敗；helper 換檔時那裡若又出現東西，也什麼都不動、重新開啟舊版，以免把舊 App 搬進那個資料夾、還原時又把它整個放回原位。
  6. 新版啟動後寫入 `<資料>/app-update/launched`（內容是版本）；helper 在 120 秒內看到就刪掉舊版，看不到就把舊版放回來並重新開啟。過程記在 `<資料>/app-update/swap.log`。
  - 目前的 App 若是用憑證簽的，新版必須符合目前 App 自己的 designated requirement（`codesign --display --requirements -` 讀出、以 `codesign -R` 檢查），否則拒絕安裝；ad hoc 簽章的 App（0.1.2 以前）沒有可沿用的要求，只檢查簽章本身。Developer ID 簽的 App 的要求是 Apple 的 Developer ID 憑證鏈加上 team，所以續發的憑證照樣通過；0.1.58 以前的自簽 App 的要求釘死自簽憑證，會拒收 Developer ID 版（〈從自簽換成 Developer ID〉）。
  - 鑰匙圈：0.1.58 以前（自簽、沒有 Team ID）每次更新後，新版第一次讀取每一筆鑰匙圈項目時 macOS 都會再問一次，因為登入鑰匙圈的 partition list 以程式的 cdhash 記錄允許的程式。0.1.59 起以 Team ID 記錄，換成 Developer ID 那一次再問一次（選「永遠允許」），之後的更新不再問。背景服務啟動時第一次讀鑰匙圈就會停在這個詢問上，App 在這段時間顯示「請允許 Claude Manager 使用鑰匙圈」的說明（`docs/desktop.md` 連線狀態 `waitingForKeychain`）。
  - 換電腦或憑證遺失：Developer ID 憑證可以在 Apple 開發者網站重新申請（同一個 team，已安裝的 App 照樣接受），或用〈兩人發版〉的加密封裝搬到另一台 Mac。
  - 移到「應用程式」資料夾（`app_move_to_applications`）：把正在執行的 App 用 `ditto` 複製到 `/Applications/.Claude Manager.app.update-<pid>/`、`xattr -d -r com.apple.quarantine` 去掉隔離標記、做和更新相同的簽章與 bundle id 檢查，之後同上第 3–6 步，放到 `/Applications/Claude Manager.app`。那裡已有同一個 bundle id 的較舊版本時先移到 `.Claude Manager.app.previous`，新的沒啟動就放回來並重新開啟原本那份；相同或更新的版本不覆蓋（永不降版），改為去掉它的隔離標記、結束後開啟那一份；bundle id 不同時拒絕（`app_move_failed`）。新的啟動後，原本那份所在的位置能寫入就刪掉它（等於搬移），唯讀時保留（等於複製）。`/Applications` 不能寫入時不提供這個動作；在「應用程式」以外被拒絕啟動的 App 則改放 `~/Applications`（見 `docs/desktop.md`〈只從「應用程式」資料夾啟動〉，那裡也說明背景服務還在執行時怎麼處理）。
- Windows（`update/windows.rs`、`scripts/windows/installer.nsi`）：下載的是補丁時，安裝程式是補丁的安裝程式，殼等它在 App 結束前準備好檔案，不合就改用完整版（〈增量更新〉的〈Windows〉）；以下是完整版。
  1. 介面顯示「正在準備更新…」；殼取得 `update.file`（安裝程式）並檢查它是 `.exe`。
  2. 「正在啟動安裝程式…」：在帳號與背景服務都還沒停之前，以主視窗為擁有者呼叫 `ShellExecuteExW`（`runas`），參數 `/UPDATE /LANG=<語言> /ATTEMPT=<這次的編號>`，所以 Windows 的系統管理員提示會出現在前景。使用者拒絕時回 `update_failed`（`reason: elevation_declined`），什麼都沒停、App 不結束，介面說明原因。
  3. 安裝程式啟動後，殼以使用者身分（不提權）啟動分離的 PowerShell helper（`update/windows_helper.ps1`，用 `-EncodedCommand` 傳入），再停止所有帳號與背景服務（介面顯示「正在停止帳號…」），然後結束 App。停止失敗也照樣結束：安裝程式自己會再停一次，資料夾裡還有程式在跑就不換檔。
  4. 安裝程式的更新模式只顯示進度頁（標題「正在將 Claude Manager 更新到 X」，步驟文字依 App 的語言），不需要任何點擊，成功後自動關閉；失敗時不跳對話框，記錄原因後立刻結束。0.1.31 以前的 App 用 `/S` 從 `…\dev.zoe.claude-manager\updates\<版本>\` 啟動安裝程式，安裝程式認得這個位置，同樣改用有進度視窗的更新模式。
  5. 安裝程式一次只能有一個在執行（具名 mutex `Global\ClaudeManagerSetup`，解除安裝程式也一樣）；第二個在互動模式下說明後結束，更新模式與靜默模式直接以 4 結束。順序：等 App 結束（最多 180 秒）→ VC 執行階段 → `--prepare-install` → `--verify-installed-control`（有執行環境服務時）→ `cm.exe daemon stop --force`（只要有既有安裝就執行、不論結果，包括先前的更新已移除服務的情況）→ 等資料夾裡的 `cm-daemon.exe`／`claude-manager.exe` 結束（60 秒）→ `cm-runtime-service.exe --uninstall` → 等資料夾裡的所有程式結束（60 秒，`wait-for-folder.ps1`）→ 換檔 → 安裝執行環境服務 → WebView2（已安裝就略過）→ Windows Hypervisor Platform。換檔之前的任何失敗都會把原本的執行環境服務裝回去，原版本完全不變。
  6. 換檔用 `SetOverwrite try`：被占用的檔案不會跳出看不到的對話框，也不會被悄悄略過，而是停止安裝並記錄 `files`。控制檔（`claude-manager.exe`、`cm.exe`、`cm-daemon.exe`、`cm-runtime-service.exe`、`runtime-release.json`／`.sig`）最後才寫成 `<名稱>.cm-new`，再一起換上（舊檔先改名為 `.cm-old-<編號>`，失敗就換回），所以中途失敗時原版本的控制檔與清單仍然一致，App 能啟動、更新能重試，`--verify-installed-control` 也不會卡住之後的安裝。
  7. 安裝程式把結果寫在 `<安裝資料夾>\installer\update-status.txt`（`attempt`、`version`、`result`=`running`／`ok`／`failed`、`stage`、`changed`、`detail`），以 `MoveFileExW` 一次換上新內容，被讀取時最多重試 5 秒；helper 讀取時允許寫入與刪除共用。移除執行環境服務後與開始換檔時各再寫一次 `running`，`changed` 在服務已移除（且沒有裝回）或檔案已開始變動時為 1，所以安裝程式中途當掉時，結果不會說原版本沒變。helper 等到這份紀錄（最多 30 分鐘；安裝程式提早結束也不等），把結果複製到 `<資料>\app-update\result.txt`、過程記在 `update.log`，再以使用者身分重新開啟 App。安裝程式本身從不開啟 App（會變成以系統管理員身分執行）。
  8. 重新開啟的 App 讀取這兩份紀錄（`update_outcome`），顯示一次「已更新到 X」或「更新到 X 沒有完成：<原因>」（原版本沒變時會說明，仍可更新時附「更新…」），看過的編號記在 `app-update/acknowledged`。
  9. 手動修復：0.1.31 以前的更新可能留下和簽章清單不符的安裝，之後 `--prepare-install` 與 `--verify-installed-control` 都會拒絕。只有使用者自己執行安裝程式（不是 `/UPDATE`、也不是 `/S`）、而且要裝的資料夾就是登記的安裝位置時，安裝程式才改用 `cm-setup-helper --prepare-repair` 檢查：資料夾的位置、擁有者與 ACL 檢查照舊，簽章清單必須仍然有效，控制檔必須仍由系統管理員擁有、ACL 可信，只是內容可以和清單不同或缺少。通過後以四種語言說明「這個資料夾裡的 Claude Manager 不完整或已被變更……重新安裝會替換所有程式檔與背景服務，帳號和資料都會保留」並問「重新安裝並覆蓋？」（預設「否」）。選「否」就中止，什麼都沒變；選「是」就照一般更新的順序停止背景服務、以 `--uninstall-for-repair`（由新的 helper 移除服務，因為舊的服務程式本身可能就是不符的那個）移除執行環境服務、等資料夾裡的程式都結束、寫入全部檔案與新的簽章清單，再重新安裝服務。更新與靜默安裝仍然一律拒絕，資料夾不安全時也照樣拒絕。
  - 舊版的問題（0.1.31 以前，2026-11-17 在測試機 Windows 11 build 28000 實測）：
    - 主因：交接用的 PowerShell 以 `spawn_detached`（`DETACHED_PROCESS`，沒有主控台）啟動，Windows PowerShell 在這種狀態下不執行指令就以 0 結束。重播 0.1.31 的交接：helper 只活了 0.6 秒，安裝程式從未啟動，App 也沒有重新開啟；App 此時已停止背景服務並結束，所以使用者看到的是 App 消失、什麼都沒發生，再開 App 仍是舊版、更新仍顯示已下載，再按一次結果相同。同一段指令改用 `CREATE_NO_WINDOW` 就會執行，因此 helper 現在用 `spawn_hidden_console`。0.1.31 以前的 App 因此無法在 App 內更新到修正版，要手動執行新版安裝程式一次。
    - 安裝程式本身：靜默安裝期間約 80 秒沒有任何畫面；`MessageBox` 沒有 `/SD`，靜默模式下仍會顯示並卡住（「背景程式仍在執行」那一個出現時執行環境服務已經被移除），而等待它的 PowerShell 用 `-Wait`、不會重新開啟 App；被占用的檔案在靜默模式下會被悄悄略過、結束代碼仍是 0，留下和簽章清單不符的安裝，之後的更新與解除安裝都會在 `--verify-installed-control` 失敗。
  - 實機驗證（同一台測試機，系統管理員帳號的 UAC 設定為不詢問直接提權）：以和 `update_install` 相同的 `start_elevated`／`spawn_hidden_console` 啟動的更新成功、進度視窗與「已更新到 0.1.32」都出現；資料夾裡有程式在跑時停在 `in_use`、服務還原、原版本不變；檔案被占用時停在 `files`、控制檔沒有被換掉、重試成功；舊版 App 的 `/S` 交接（在能執行的 PowerShell 裡）會進入有進度視窗的更新模式；靜默安裝時 App 未關閉，30 秒後以 2 結束、什麼都沒變。沒有驗證：真正的 UAC 提示與拒絕、以其他系統管理員身分提權（標準使用者）、Windows 10。
- macOS：檢查失敗時什麼都不變；停止背景服務之後才失敗時，殼重新連線，背景服務隨之重新啟動（停掉的帳號不會自動再開）。下載的是補丁時，第 1 步改成依補丁建出新 bundle（〈增量更新〉），失敗就改下載完整版再從第 1 步開始。

## 測試

| 測試 | 內容 |
|---|---|
| `python3 -I -m unittest discover -s scripts/release -p 'test_*.py'` | 發行腳本的 Python 部分。`export_public.py`：排除規則、外洩檢查的每一類與允許清單、匯出成一個 zoefix commit、沒有變化時拒絕、拒絕 trailer、作者或提交者不是 zoefix、遠端 `main` 不是祖先或有別人的 commit、推送到本機 bare repository；外來 commit 清單的格式、列出的接受、沒列的與內容不同的拒絕、GitHub 還沒有的清單 commit 照樣做外洩檢查。`qemu_source.py`：wrap 檔的讀法、下載比對與快取、同樣輸入產生同樣位元組、`verify`、鎖檔與建置鎖檔一致；`licenses.py`：授權運算式、授權檔的挑選、標準全文、相同全文只印一次、pnpm 的解析、`BUILDS` 與發行腳本一致。`helper.py`：指標與元件清單的位元組與欄位（含 `patches`，沒有補丁時位元組不變）、App 會拒絕的變化、補丁檔名與要從哪幾版做補丁、補丁的檢查紀錄與做法的摘要（用到的檔案都算進去）、說明檔、Release 內文、用 OpenSSL 與臨時金鑰簽章及驗證、私鑰檔的條件、草稿沿用規則、GitHub 檔案清單核對、`SHA512SUMS` 與 `disk.raw` 的讀法、鎖檔釘住的映像 |
| `cm-daemon` 的 `update::release`、`update::version`、`update::choice` 單元測試 | 簽章、欄位、網址與版本比較；指標的 `patches`（舊的欄位組合照樣解析、不合格的清單被忽略）、補丁檔名、要下載補丁還是完整版 |
| `cargo test -p cm-daemon --features fake --test updates` | 對著假的 GitHub：下載對應這一版的補丁、顯示補丁大小；補丁不符、發行網站沒有補丁、`update.withoutPatch` 時改下載完整版；補丁下載中斷時續傳補丁；別的版本的補丁不下載 |
| `cargo test -p cm-patch` | 清單的路徑、連結、重複（含 Unicode 組合與分解形式）與欄位規則、`removed`；在小 bundle 上做出並套用補丁（不變、補丁、整檔、刪除、連結、mode、唯讀的檔案與資料夾、去掉隔離標記），同樣輸入產生同樣位元組；複製不經由連結、不覆蓋；已安裝的檔案被改過、版本不符、tar 多或少檔案時失敗且不留東西；Windows 就地更新：stage 後 swap 得到新版並保留安裝程式的紀錄，不變的檔案被改、要補丁的檔案不對、暫存檔被改、換檔中途失敗都不改變已安裝的檔案，控制檔最後換，`discard`，拒絕 Windows 不接受的名稱 |
| `cargo test -p cm-desktop update::macos_patch` | 以小的簽章 bundle：依補丁建出並檢查新 bundle、去掉兩版共有、從已安裝 App 複製來的檔案的隔離標記、唯讀的檔案與資料夾照樣套用並清得掉；已安裝版本不符、檔案被改、補丁壞掉、簽章不過時退回完整版；位置唯讀不算補丁失敗 |
| `cargo test -p cm-desktop update::` | 用假的 App bundle 與假的開啟程式：解壓與檢查、拒絕版本不符／另一個 App／簽章被改／不是 zip、成功替換、新版沒啟動時還原、等 App 與背景服務都結束、背景服務不結束時什麼都不動；translocate 時更新原位置、唯讀位置回 `update_location_read_only`、新版不帶隔離標記；移到「應用程式」資料夾（去掉隔離標記、新的啟動後刪掉原本那份、唯讀時保留、取代舊版且失敗時還原、相同或更新的版本改開那一份、拒絕同名的其他 App、`/Applications` 鎖住時改放 `~/Applications`、已在「應用程式」裡被 translocate 的在原處重新開啟、刪不掉的 `.previous` 讓更新與移動在動手前失敗）；被拒絕的啟動（另一次啟動在「應用程式」裡時讓位、找到自己被搬到哪裡）；Windows：安裝程式參數與語言、helper 的路徑引號與 `-EncodedCommand` 編碼、紀錄的解析與只顯示一次、殼處理過的紀錄不再顯示、補丁的 `staged`／`patch`／其他失敗／沒有紀錄就結束、一個版本只試一次補丁；`update::whole`：等完整版下載好、檢查新版時的 `not_found` 等檢查結束再問一次、檢查不結束或下載失敗時停下 |
| `cargo test -p cm-desktop commands:: shell::` | 每個 `generate_handler!` 註冊的指令都在 `build.rs` 的清單裡；以 Tauri 的 mock runtime 與 App 真正產生的權限呼叫 `app_launch_blocked`（缺權限時會被拒絕）；被拒絕的啟動先寫 `launched`、連線設定不能啟動或替換背景服務 |
| `cargo test -p cm-desktop update::translocation -- --ignored` | 真的 App Translocation：用 LaunchServices 開啟有隔離標記的測試 App（`/private/tmp` 下、沒有視窗），確認 API 查出原位置、translocate 的位置唯讀；並以真的 `open` 更新它，新版從原位置啟動、沒有被 translocate。需要已登入的 Mac 工作階段 |
| `python3 -I scripts/windows/test_package.py` | 控制檔最後寫入並一起換上、解除安裝清掉中斷留下的檔案；有 `makensis` 時以小型替身內容實際編譯 `installer.nsi`；`release.sh` 打包審核過執行環境的複本、不帶 `helper-test` |
| `python3 -I scripts/windows/test_patch_package.py` | `installer.nsi` 的補丁模式：在 App 還在時準備並核對、失敗是 `stage=patch`、控制檔最後換、中途停止就丟掉暫存檔、只接受 `/UPDATE`、測試版只碰自己的資料夾；解除安裝清掉補丁留下的檔案；有 `makensis`、7-Zip 與 OpenSSL 時：以臨時金鑰簽的替身發行版建出完整安裝程式，`unpack` 還原出簽章清單的檔案、拒絕別的版本、被改過的檔案與別的金鑰，`build` 建出只帶補丁、`cm-patch.exe` 與 helper 的補丁安裝程式 |
| `python3 -I scripts/release/test_patches.py` | `patches.sh`：兩個平台從哪些版本做補丁（Windows 從 0.1.63 起，版本以數字比較）、刪除唯讀的暫存、只建置不發布時下載不到舊版就不做那個補丁、發布時停下；沿用：第二次執行不重做，舊版、新版、做法、補丁檔或紀錄有一樣不對就說明原因並重做，帶 `--commit` 時改為停下、不動檔案，讀不到指標時留著檔案 |
| `cargo test -p cm-desktop link::` | 停止背景服務後不重新連線，`resume` 之後重新連上，且只有一個 supervisor |
| `cargo test -p cm-desktop update::macos::signer_tests` | 已安裝的 App 以自己的 designated requirement 檢查新版：Developer ID App 的要求（codesign 印出的原文，含 `/* exists */` 註解）解析後能編譯、不釘死憑證；以臨時鑰匙圈裡臨時產生的自簽憑證，只認 team 的要求讓同一個 team 的另一張憑證（續發）通過、別的 team 被拒，釘死憑證的要求拒絕另一張。鑰匙圈用完刪除，不加進搜尋清單 |
| `python3 -I -m unittest discover -s scripts/macos -p 'test_check_signing.py'` | `check-signing.py`：每個程式對應哪份 entitlements（主程式有麥克風、桌面版小程式沒有）；在 ad hoc 簽的小 bundle 上，正確的 entitlements 通過，多給、少給、`get-task-allow`、沒簽章都被指出；`--hardened` 要求強化執行環境、時間戳記與 Team ID |
| `python3 -I -m unittest discover -s scripts/release -p 'test_github_identity.py'` | 允許清單：以替身 `gh`，`zoefix` 與 `fengqing-git` 的寫入照常執行；其他帳號、名稱相近的帳號、沒有登入時在寫入之前停下；演練只印出指令、身分不符列為「a real run stops here」；清單只在 `lib.sh` 一處，沒有任何腳本比對寫死的帳號或執行 `gh auth switch／login／logout` |
| `python3 -I scripts/release/test_github_answers.py` | GitHub 沒有回答時：以替身 `gh` 與 127.0.0.1 上的替身伺服器，斷線、中斷在一半、5xx 之後再問，一共 4 次、每次一行說明；四次都沒有回答就停下，不說成「不在預設分支」「沒有登入」「映像還沒發布」「不是最新版」、檔案大小不對或指標驗不過；404、403、分支不符等回答只問一次就照辦；中斷的下載從頭再來；寫入失敗不重送，而且會再問的只有讀取 |
| `python3 -I -m unittest discover -s scripts/release -p 'test_notary.py'` | `notary.py`：讀 `notarytool submit` 的結果與 `notarytool log` 的問題清單，不是預期格式時當成未知，控制字元去掉、太長的清單截斷；不等待送出的送件記下編號、檔名、大小與 SHA-256（不含本機路徑），沒有編號時不寫紀錄 |
| `python3 -I -m unittest discover -s scripts/release -p 'test_mac_release.py'` | 以替身 `xcrun`（notarytool、stapler）、`spctl`、`security` 與建置工具跑 `macos.sh`：照舊的路徑等 Apple、staple、要求票證與 `Notarized Developer ID`，不另外送件；`--without-notarization` 接受這個 team 尚未或已經公證的 Developer ID，其他判定（沒有簽章、別的 team、Apple Development）停下、演練列為「a real run stops here」；zip 只送一次、不帶 `--wait`、不 staple、記下送件，已公證或演練時不送；沒有認證或上傳失敗只警告，但缺 Developer ID 憑證照樣停下；建置與沿用的檔案走同一段檢查；說明在最新版是 0.1.58 以前時加上重新安裝的提醒（每種語言、只加一次、沒有說明時三種語言都有），之後的版本照原樣 |
| `python3 -I -m unittest discover -s scripts/release -p 'test_kit.py'` | `kit.sh`（〈兩人發版〉）：用 OpenSSL 產生的假憑證（team `6ZFGXDJSXR`）與臨時鑰匙圈，`notarytool` 與 `release.sh` 用替身，結束時還原鑰匙圈搜尋清單並刪除臨時鑰匙圈，不碰登入鑰匙圈。匯出的映像、輸出與 `kit.json` 裡沒有密碼與金鑰內容；匯入到另一個鑰匙圈與發行資料夾後身分、檔案、權限、公證 profile 都對；密碼錯誤時什麼都不變；已有不同檔案時在任何改動之前停下；不覆蓋已存在的輸出；拒絕太短的密碼與以參數傳入的密碼；有兩個身分時要求指定 |
| `python3 -I -B -m unittest discover -s scripts/codex -p 'test_*.py'` | 換 Codex 版本的程式（`docs/codex.md`〈跟著官方換版本〉），離線，不需要官方的程式：下載核對（大小、SHA-256、兩種壓縮裡的東西相同）；兩份協定的比較；從原始碼找出我們用到的方法、欄位與設定；少了一項時什麼都不寫；`release.rs` 照原樣重寫；每個場景都說它看什麼、哪些檔案靠它，而且那些檔案都在；現在的原始碼用到的，寫死的那一版都有 |

發布流程的演練不寫入 GitHub、不用正式金鑰，也不需要真的建置：

1. 在 `/Volumes/Data` 的暫存資料夾產生臨時金鑰（`openssl genpkey -algorithm ed25519`，權限 600），`CM_RELEASE_KEY` 指向它，`CM_BUILD_RELEASE_KEYS` 設為 `<keyId> <公鑰 base64url>`。
2. 在 `CM_RELEASE_ARTIFACTS/<目前版本>/` 放兩個小的替身檔案，用 `helper.py payload`、`openssl pkeyutl -sign -rawin`、`helper.py envelope` 為它們簽 `.release.json`（和 `release.sh` 的 `sign` 相同）；另放 `Claude-Manager-<目前版本>-qemu-source.tar.xz` 與 `THIRD-PARTY-LICENSES.txt` 兩個替身（不需簽章）。
3. `CM_RELEASE_FAKE_ARTIFACTS=1 ./release.sh <目前版本> --notes notes.json --commit <任意 40 字元> --dry-run`：檢查指標、`SHA256SUMS`、Release 內文與印出的 `gh` 指令；用 OpenSSL 照上方〈簽章文件〉的步驟獨立驗證每份指標。
4. 帶過來的指標與發布後的核對：以本機 HTTP 伺服器扮演 `releases/latest/download/`（先給舊版指標，之後給新的）與 `releases/download/v<版本>/`，設 `CM_RELEASE_DOWNLOAD_BASE=http://127.0.0.1:<埠>`，跑 `--platform macos --dry-run`。
5. `linux-image.sh`：本機 HTTP 伺服器扮演 Debian 的資料夾（`SHA512SUMS` 要列出鎖檔的 `manifest_sha512`，壓縮檔裡放一個小的 `disk.raw`），設 `CM_RELEASE_DEBIAN_BASE`、`CM_RELEASE_DOWNLOAD_BASE` 跑 `--dry-run --work <暫存資料夾>`；不設 `CM_RELEASE_DEBIAN_BASE` 時下載真的映像，算出的雜湊應與 `crates/cm-daemon/src/auth/components.rs` 測試裡的開發清單相同。
