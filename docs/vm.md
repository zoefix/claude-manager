# VM 子系統

這份文件說明每個帳號的 Linux VM 怎麼建立、啟動、連線與共用資料夾。

## 組成

兩個平台都用 QEMU：macOS 是 HVF（Hypervisor.framework），Windows 是 WHPX。生命週期、QMP、管理通道（SSH）共用同一份程式；只有 QEMU 怎麼啟動、資料夾怎麼共用不同。

| 元件 | 位置 | 責任 |
|---|---|---|
| `cm-vm` | `crates/cm-vm` | Hypervisor 介面、基底映像快取、帳號磁碟、cloud-init seed、QEMU 後端 |
| `cm-vmhelper` | `crates/cm-vmhelper` | macOS 每台 VM 一個：在沙箱裡啟動 QEMU、提供共用資料夾、daemon 消失就關 VM |
| `cm-virtiofs` | `crates/cm-virtiofs` | macOS 的 virtio-fs 裝置：vhost-user、virtqueue、FUSE、共用資料夾的檔案系統 |
| `cm-guest-bridge` | `crates/cm-guest-bridge` | 走 virtio-serial 的管理通道（兩個平台都有）；Windows 另有 SFTP 共用資料夾 |
| `cm-runtime-service` | `crates/cm-runtime-service` | Windows 的 SYSTEM 服務，以受限權杖啟動 QEMU，見 `docs/windows/BUILD.md` |
| `cm-guest` | `crates/cm-guest` | SSH 連線、工作階段（PTY／exec）、登入連結攔截、掛載規劃、VM 內輔助腳本、SSH 金鑰 |

| 項目 | macOS | Windows |
|---|---|---|
| 加速 | `-accel hvf`，`-machine virt`，`-cpu host` | `-accel whpx`，`-machine q35`（Windows 10 這類舊版 WHPX 且 hypervisor 支援時為 `q35,pic=off`，見下），`qemu64` 加指令集 |
| 啟動 QEMU | `cm-vmhelper`，Seatbelt 沙箱 | `cm-runtime-service`，S4U 受限權杖＋Job＋WFP（網域與 Entra ID 使用者經自己的隱藏本機輔助帳號，見 `docs/security.md`）；恢復執行前關掉 QEMU 的執行速度節流（EcoQoS），否則混合架構 CPU 上它會被排到效率核心、慢上數倍（`docs/windows/BUILD.md`） |
| 檔案與通道 | 全部是繼承的 fd | 驗證過的路徑與 loopback 埠 |
| 共用資料夾 | 自製 virtio-fs（vhost-user），Linux 掛 `virtiofs` | SFTP 走管理通道，Linux 掛 sshfs |
| SSH | virtio-serial → `cm-guest-bridge` → VM 內 127.0.0.1:22（每個 mux 框（13 B 標頭＋資料）合成一次寫入，資料上限 32 KiB − 13，剛好等於 Linux virtio_console 單次寫入上限 32 KiB（解碼端仍收到 32 KiB，新舊 bridge 互通）；寫入任務把佇列裡已有的多個框合成一次寫（總長 ≤ 32 KiB，不等待、不加計時器）；bridge 讀 sshd 與寫回各用 64 KiB 緩衝；Windows 的管理 chardev 加 `nodelay=on`，QEMU 不再把一次寫入拆成多次 send。`TCP_NODELAY`：沒有它，這台電腦送來、分成兩次以上寫進 TCP 的訊息會被 Nagle 等 sshd 的延遲 ACK，約 45 ms。反方向 sshd 只在有終端機的工作階段設 `TCP_NODELAY`，所以 bridge 每次讀完都再要求一次 `TCP_QUICKACK`（`guest/quick_ack.rs`，Linux 會自己退出這個模式）：沒有它，bridge 還在把上一段寫進 serial 時，sshd 大訊息的最後一段要等 bridge 的延遲 ACK；Windows 測試電腦上 370 KB 的回覆一來一回中位數 46.6 → 4.8 ms（p95 55.9 → 9.8），桌面版每張大畫面原本約多 30 ms。Linux 在佇列讀空時才立刻回 ACK，所以要在每次讀完時要求。這段的單元測試只在 Linux 以 `--features guest` 編譯：`cargo zigbuild --target x86_64-unknown-linux-musl -p cm-guest-bridge --no-default-features --features guest --tests`，再把 `target/x86_64-unknown-linux-musl/debug/deps/cm_guest_bridge-*`（lib 的那支）帶進任何 Linux 執行，例如以 `cm shell <帳號> -T` 送進帳號的沙箱） | 相同 |
| QEMU 來源 | 自行建置的 11.1.0，加一個修補 | 官方 Windows 安裝檔 11.1.0 |

依賴規則：

- `cm-vm`、`cm-guest`、`cm-netstack` 彼此互不依賴，由 `cm-instance` 組合。
- `cm-vm` 只交出網卡的傳輸（`NicTransport`），不知道 netstack 的存在。
- `cm-vm` 只交出連到 VM 的位元組串流（`GuestStream`），`cm-guest` 在上面跑 SSH。
- 例外：`cm-vm` 的 `real_vm`、`real_shares` 測試以 dev-dependency 使用 `cm-guest`，函式庫本身不依賴它。
- daemon 只連結 `cm-vmhelper` 的協定（`default-features = false`）。

## 程序模型（macOS）

```
cm-daemon ──(UnixStream pair, fd 0)── cm-vmhelper ──fork＋沙箱──▶ cm-sandbox（QEMU）── VM
    │  ↑ SCM_RIGHTS：Ethernet、管理通道、QMP            │  ↑ vhost-user（socketpair）
    │  └─ 只會從 helper 傳往 daemon                     └── virtio-fs 伺服器（在 helper 裡）
    └─ stderr → instances/<id>/vm/helper.log
```

- daemon 建立一對 `UnixStream`，子端成為 helper 的 stdin（fd 0），作為雙向控制 socket。
  - stdout 導向 `/dev/null`，stderr 附加寫入 `helper.log`。
  - 環境變數全部清空：helper 與 QEMU 都不需要 daemon 的環境變數。
- helper 參數：`--control-fd 0`（正常執行）、`--version`（印出協定版本 `2`）、`--stop-orphan <lock> <qemu>`（見下）。
- helper 拒絕以 root 執行，並忽略 SIGPIPE；SIGTERM、SIGINT、SIGHUP 由專用執行緒處理。
- 一個帳號只能有一台 VM：`flock(LOCK_EX|LOCK_NB)` 鎖住 `vm.lock`。
  - **QEMU 繼承這個鎖的 fd**，所以 helper 被 SIGKILL 時，鎖一直到 QEMU 結束才放開，不會有第二個 QEMU 寫同一顆磁碟。
  - `vm.lock.pid` 記著 QEMU 的 pid。下一個 helper 只有在該程序的執行檔就是這個 QEMU、而且父程序已是 launchd（孤兒）才會殺掉它；其他情況回報忙碌。拿到鎖時也會檢查一次。
  - helper 異常結束時，daemon 立刻再啟動一個 `cm-vmhelper --stop-orphan` 做同樣的檢查，不等到下次開機。
- daemon 從不主動 SIGKILL helper（`kill_on_drop` 關閉）：關閉控制 socket，helper 就會先停 QEMU 再結束。只有 helper 7 秒內沒結束才殺掉它，留下的 QEMU 由上面的孤兒檢查處理。

### 沙箱

QEMU 以 `sandbox_init`（deny-default）限制，**套用失敗就不啟動**：它只有繼承的 fd、系統函式庫、自己的執行檔、`/qemu*` 的 POSIX shm。不能讀使用者檔案、不能連網、不能啟動其他程式，也不能列出其他程序或讀它們的命令列與環境變數；磁碟與韌體都以 `-add-fd` 傳入（可寫的檔案要同時給一個唯讀 fd）。

- QEMU 在 helper 單執行緒時 fork，`sandbox_init` 在 fork 與 exec 之間才安全。
- 用到的 `dyld-support.sb` 是 Apple 的私有介面，未來的 macOS 可能改變；那時 QEMU 會開不起來（fail-closed），不會變成沒有沙箱。
- **helper 本身不在沙箱裡**（使用者於 2026-11-05 決定：這是本機程式，相容性優先）。它能碰的範圍靠路徑規則與 `*at` 操作限制；若它本身有漏洞，影響範圍就是使用者的權限。

### fail-closed

- 控制通道 EOF 或錯誤、收到 SIGTERM／SIGINT／SIGHUP、helper panic 或收到 SIGSEGV／SIGBUS／SIGABRT／SIGILL：立刻 SIGKILL QEMU，然後結束。`configure` 中途失敗時也一樣。
  - 有 5 秒硬期限，逾時 `exit(1)`。
- QEMU 因任何原因結束，helper 送出最後一則訊息後結束：
  - 結束碼 0（guest 關機；`-no-reboot` 下重開機也算）：`guest_stopped`。
  - 其他：`stopped_with_error`，附 QEMU stderr 的最後 2 KiB（單行、去掉控制字元）。
  - 強制停止完成：`stopped`。
- virtio-fs 服務回報協定錯誤：停掉 VM，不留下沒有共用資料夾的 VM。
- helper 從不自己重開 VM。收到無法解析的訊息或超過 1 MiB 的 frame，視同控制通道損壞。

## 控制協定 v4（macOS）

- frame 格式：big-endian `u32` 長度＋JSON 物件，上限 1 MiB。型別在 `cm_vmhelper::protocol`。
- JSON 以 `type` 標示種類；需要對應回覆的請求帶 `req`。

| daemon → helper | 欄位 | 回覆 |
|---|---|---|
| `configure`（第一則，只有一次） | `protocol, instance_id, cpus, memory_mib, mac, qemu, firmware, root_disk, seed_disk, uefi_vars, console_log, lock_path, owner_uid, owner_gid, shares, smbios, disk_serial, presentation, disk_identity, hidden` | `configured`＋3 個 fd（Ethernet、管理通道、QMP），或 `config_error{message}` |
| `set_shares` | `req, shares[{key, path, read_only}]`（整份替換、可重複送） | `shares_set{req}` 或 `op_failed{req, message}` |
| `force_stop` | `req` | `stopped{req}`，然後 helper 結束 |

- helper → daemon 的主動訊息：`hello{protocol, helper_version, pid}`（必須是第一則；版本不同時 daemon 拒絕使用）、`guest_stopped`、`stopped_with_error{message}`。
- v4 明確攜帶硬體呈現方式與新 VM 的機箱種類；拒絕舊 helper，避免它忽略新欄位後以錯誤控制器或機箱資料啟動。舊 JSON 缺少新增欄位仍可解碼，但不繞過協定版本檢查。
- 開機與關機要求不經過 helper：daemon 直接用 QMP 送 `cont`、`system_powerdown`，兩個平台相同。
- `set_shares` 在自己的執行緒處理，失去回應的磁碟不會耽誤 helper 對 daemon 消失的反應。

### fd 傳遞規則

- fd 只從 helper 傳往 daemon，掛在宣告它的那個 frame 上（SCM_RIGHTS）。
- daemon 端用 `recvmsg` 收取，一次最多 8 個 fd，收到後立刻設定 `FD_CLOEXEC`；少了 fd、或累積超過 8 個沒有訊息認領的 fd，都視為協定錯誤。
- **傳出的 fd，寄送端必須保留一份，直到確定對方已收到**，否則 XNU 的 unix socket 回收機制可能把傳送中的 socket 斷開。helper 留到結束才關。

### daemon 端的逾時

| 動作 | 逾時 |
|---|---|
| `hello` | 5 秒 |
| `configure` | 20 秒（含開啟共用資料夾） |
| QMP 問候、每個 QMP 指令 | 各 10 秒 |
| `set_shares` | 10 秒 |
| `force_stop`、等待 helper 結束 | 各 7 秒（helper 自己的期限是 5 秒）；逾時才 kill |

## QEMU 設定（macOS）

參數在 `crates/cm-vmhelper/src/qemu.rs`，不含任何磁碟路徑。

| 項目 | 設定 |
|---|---|
| 機器 | `-machine virt,memory-backend=cm-ram`、`-accel hvf`、`-cpu host`。沒有 TCG 可退回 |
| 記憶體 | `memory-backend-shm`：vhost-user 要能對應 guest 記憶體 |
| 開機 | `-S` 暫停啟動；`-boot menu=on,splash-time=0` 跳過韌體等按鍵的時間；韌體 `edk2-aarch64-code.fd`，變數 `uefi-vars.fd` |
| 根磁碟 | virtio-blk，raw，`cache=writeback`，`bootindex=0`，`serial=` 取自帳號的硬體 profile |
| seed 磁碟 | virtio-blk，唯讀 |
| 網卡 | 一張 virtio-net，固定 MAC，`-netdev stream`（socketpair fd），`romfile=` 為空。**沒有 user、tap、vmnet 網路的任何參數** |
| 管理通道 | virtio-serial，`org.claude-manager.management` |
| 共用資料夾 | `vhost-user-fs-pci`，tag `cm`，沒有 `bootindex`，所以韌體不會碰它 |
| 序列埠 | UART 與 virtio console 各一條 socket，連同 QEMU 的 stderr 由 helper 讀出寫進 `console.log`（只記錄、不解析）。超過 4 MiB 改名成 `.1` 重新開始，最多約 8 MiB；一直被讀取，guest 不會卡住 |
| SMBIOS | 0–4、17、41 型由帳號的硬體 profile 產生，經 helper 驗證後放進命令列（見「硬體指紋」） |
| 顯示與輸入 | 通用 VirtIO GPU、QEMU xHCI、USB HID 鍵盤與平板（`-nodefaults` 下明確建立） |
| 記憶體回收 | `virtio-balloon-pci,free-page-reporting=on`，最後一個裝置；只回報空頁，從不充氣（見 `docs/instance.md`〈Linux 釋放的記憶體〉） |

- MAC 來自帳號的硬體 profile（新帳號用該網卡廠商的真實 OUI）。VZ 時代建立的帳號沿用原本由 id 推導的位址：seed 的 `network-config` 已經綁定它，換掉就沒有網路。

### QEMU 建置

`scripts/macos/build-qemu.sh` 建到 `<target>/qemu/<版本>/`：

- 來源以 commit 鎖定（`scripts/macos/qemu-lock.json`）：QEMU 11.1.0、glib 2.86.3（靜態連結）。
- 只有 aarch64、HVF，沒有 TCG；裝置清單在 `scripts/macos/qemu-devices.mak`，只編入 VM 用到的裝置。上游只在有 TCG 時才選 `ARM_GICV3`，所以清單要明確開啟，否則 `hvf-arm-gicv3` 不存在。
- 建完檢查 `otool -L`，只能連結 macOS 內建的函式庫。
- 最低 macOS 取自 App 的 `minimumSystemVersion`（`tauri.conf.json`，目前 26.0），以 `MACOSX_DEPLOYMENT_TARGET` 建置 glib 與 QEMU，不跟著建置用的 Mac。
  - Meson 的 `has_function` 不看可用版本：用新版 SDK 建置時，`pipe2`、`dup3`（macOS 27.0 才有）也會被當成可用，在舊版 macOS 一啟動就因找不到符號而終止（0.1.17 的問題）。建置腳本在產生的 config header 裡拿掉這兩項，並以 `-Werror=unguarded-availability-new` 擋下其他沒有防護的新 API。
  - 建完以 `scripts/macos/check-macos-binary.py binary` 檢查：最低版本不得高於設定，匯入的函式也不得是 SDK 標頭標示為更新版本才有的；不符就失敗。
- 修補放在 `scripts/macos/qemu-patches/`：`0001` 處理 macOS pipe kick fd 的 `EBADF`，避免 vhost 共用資料夾啟動失敗；`0002` 讓 VirtIO GPU framebuffer 使用 sandbox 已允許的 POSIX shared memory；`0003` 讓 free page reporting 在 macOS 真的交還記憶體（`MADV_FREE`＋`MADV_FREE_REUSABLE`），並把交還的範圍從 QEMU 自己的頁表拿掉，免得 QEMU 寫過的頁再被用到時算兩次。升級 QEMU 時須重新確認，驗證方式見該目錄的 README。
- 授權：`COPYING`、`COPYING.LIB`、`edk2-licenses.txt`、glib 的授權、修補檔與 `SOURCE.txt` 跟著 App 放在 `Contents/Resources/qemu/licenses/`。
- Windows 的 QEMU 由 `scripts/windows/build-qemu.sh` 在 Mac 上以 mingw-w64 交叉建置同一版 QEMU（x86_64、WHPX、沒有 TCG，glib、pixman、zlib 靜態連結），`package.py` 用它換掉 stock 套件的主程式；修補在 `scripts/windows/qemu-patches/`：`0001`、`0002` 讓 free page reporting 在 Windows 交還記憶體並便宜地補回；`0003` 設定工作管理員顯示的名稱與圖示；`0004` 修正部分 AMD 主機上 Linux 開機時除以零（issue #3）：WHPX 原本把 AMD 快取資訊 CPUID 0x80000005／0x80000006 交給 hypervisor 回答，有些主機回報的快取行大小是 0，而 `qemu64` 沒有 TOPOEXT，Linux 會用這兩項計算快取並除以行大小。修補後這兩項仍回傳 hypervisor 的原值，只有在客體廠牌是 AMD 且某個描述非零、行大小卻是 0 時，才整項改用 QEMU CPU 模型的值；Intel 與資料正常的 AMD 主機看到的完全不變；`0005` 修正部分 Windows 11 上帳號的 Linux 起不來（issue #10）：QEMU 11.1 在使用內核態 irqchip（預設）且 WHPX 回報支援巢狀虛擬化時一定去開啟，開啟失敗就退出，而 Windows 11 23H2 開著 Hyper-V 與 VBS 時會回報支援、開啟卻回 `WHV_E_UNKNOWN_PROPERTY`（`0x80370302`）。修補是 QEMU 上游 commit 1ef95675a414，原樣不改：開啟失敗只印警告，不開巢狀虛擬化繼續啟動；客體用不到巢狀虛擬化，能開啟的主機行為不變。見 `docs/windows/BUILD.md`。
- Windows 的 APIC：QEMU 11.1 的 WHPX 在 `WHvGetCapability(ProcessorPerfmonFeatures)` 回 `WHV_E_UNKNOWN_CAPABILITY`（`0x80370300`，Windows 10 build 19044）時把系統當成舊版，而 q35 預設有 PIC，所以不讓 hypervisor 模擬 APIC（`whpx-all.c` 的條件 `allowed && !(legacy && pic_enabled && !required) && LocalApicEmulation && WHvSetVirtualProcessorInterruptControllerState2`）；APIC 留在 QEMU 使用者態，計時器和跨 vCPU 喚醒都要先回到 QEMU 行程。`-machine q35,pic=off` 讓「舊版且有 PIC」這條不成立：宿主有 `LocalApicEmulation` 且匯出該函式時 QEMU 自己開內核態 APIC，否則（或設屬性失敗）安靜地留在使用者態 APIC，不會退出，也不需要失敗回退。`cm-runtime-service` 只在三者同時成立時才傳 `q35,pic=off`：`ProcessorPerfmonFeatures` 回 `0x80370300`、`WHV_CAPABILITY_FEATURES.LocalApicEmulation`（第 1 位）為真、`WinHvPlatform.dll` 匯出 `WHvSetVirtualProcessorInterruptControllerState2`（規則是 `linux_cpu_policy::pic_off` 的純函式，成功讀取後每個行程只判斷一次）。其他情況，包括 Windows 11（能讀到 perfmon）、讀取出錯、缺 DLL，參數與原來逐字相同；讀取出錯不快取，下次啟動重讀。決定與原因各記一行：服務寫 Windows 事件記錄檔（Application，來源 `ClaudeManagerRuntime`，事件 1007，資訊等級；同一種讀取錯誤只寫一次），App 寫 `tracing` 一行。只有服務拼啟動參數，App 的 `qemu::arguments` 只做驗證且永遠是 `q35`，兩邊互不傳這個字串，所以 App、daemon、服務版本不一致時不會有合法參數被拒絕。真機（Windows 10 LTSC 2021 build 19044、i7-10700，單獨的測試 QEMU）：跨 vCPU 喚醒中位數 74 → 約 42 µs，`sleep 1 ms` 實睡 2.06 → 1.07 ms，`sleep 0.1 ms` 實睡 1.02 → 0.17 ms（`pic=off` 與 `kernel-irqchip=on` 相差不到 1%）；OVMF→GRUB→systemd 整盤開機與 OVMF 直啟內核各 20 次、0 次卡住；25 分鐘混合負載（150/150 心跳、磁碟 720 輪全對、無 RCU stall／軟死鎖／I/O 錯誤、時鐘漂移約 19 ppm）通過；客體讀到的 APIC 匯流排頻率從 1 GHz 變成 200 MHz（Hyper-V APIC），證明已生效。副作用：客體沒有 8259，Linux 日誌有 `Using NULL legacy PIC`、沒有 IRQ0 `timer` 行；固件階段 stderr 會印一次 `warning: Ignoring request for interrupt vector 0`（`whpx_send_msi`），無害。沒有在 Windows 11 實測，但 Windows 11 的命令列不變。沒測過：能力位顯示支援、但 QEMU 設屬性仍然失敗，這時會留在使用者態 APIC 而且沒有 PIC。細節見 `docs/windows/BUILD.md`。
- App 另外內附的 Xray-core（不是 VM 的一部分，給不是 SOCKS5 的代理用）的授權在 `Contents/Resources/xray-core/licenses/`：MPL 2.0 全文、編進去的 Go 模組授權與原始碼提供說明，見 `docs/proxies.md`。

簽章：QEMU 只有 `com.apple.security.hypervisor`（`macos/qemu.entitlements`），helper 不需要任何 entitlement。

## 硬體指紋

每個帳號的 Linux 都有一份機器身分（`cm_model::HardwareProfile`），建立帳號時產生；機型、序號與 UUID 之後固定不變。設定頁的「硬體」只能改其餘欄位，Linux 下次開機才套用。

- 目錄：`crates/cm-model/src/hardware/presets.json`，依 host 架構分兩組：
  - `aarch64`：Apple Silicon 機型（MacBook Air/Pro、Mac mini、Mac Studio）。記憶體是焊接的，所以沒有 DIMM 項目。
  - `x86_64`：ASUS／MSI／GIGABYTE／ASRock 桌機與 Dell／Lenovo OEM 機，含 CPU、主機板、BIOS、記憶體、硬碟、網卡、顯示卡、TPM、EDID、ACPI OEM ID。
- 目錄裡的廠牌字串、型號、BIOS 版本與日期、PCI id、EDID PnP id、ACPI OEM ID 作為機型參考；序號、UUID、WWN、MAC 另行產生。目錄資料不代表 QEMU 已套用所有對應欄位，實際支援範圍見下表。
- 新帳號使用 `HardwareProfile::generate_new(arch, seed, existing, memory_mib)`：優先不同機型、CPU 品牌、BIOS 版本與磁碟型號，再分別分配較少使用的 CPU／網卡／磁碟／顯示／USB 控制器。候選有限，用完後會重複；序號與 UUID 仍另行產生。
- `presentation` 保存已選裝置，只有本版新建立的 VM 啟用。舊資料、舊備份及沒有此欄位的匯入保持 `None`，保留原有 VirtIO 根磁碟／網卡；不自動改動現有客體的控制器。備份與含此欄位的 archive 會保留完整選型，調整 RAM 也不換控制器。
- 存在 `instances.hardware`（JSON；`0015_hardware.sql` 加欄位，遷移勾子替既有帳號補上，並沿用原本由帳號 id 推導的 MAC）。
- MAC 終身不變：`HardwareEdit` 不含 MAC——seed 的 `network-config` 用 MAC 綁定 `cm0`，換了就沒有網路。新帳號用目錄裡該網卡的 OUI。
- 可改的（`HardwareEdit`）：CPU 品牌字串、主機板資產標籤、BIOS 版本與日期、系統 SKU、硬碟 WWN。整份重新驗證：可列印 ASCII、長度上限、UUID／MAC／日期格式。
- 帳號建立後固定：機型、主機板／系統／機箱／硬碟／GPU 序號、系統與 GPU 的 UUID。`instance.update` 帶了不同的值會整筆拒絕（`invalid_request`），帶現值照常儲存；舊用戶端仍帶 `reseed` 時 daemon 忽略該欄位。例外是記憶體模組序號：插槽式機型調整 RAM 後重新 fit，序號會換新。
- **記憶體跟著 VM 的 RAM 走**（`HardwareProfile::fit_memory`）：QEMU 的 type 16／17 是依 `-m` 給的 RAM 產生的，profile 若寫「2 × 32 GB」會和 4 GiB 的客體自相矛盾。所以選機型時就排除放不下的組合（DDR5 沒有 8 GiB 以下的模組，小 RAM 會挑 DDR4 機型），並把模組換成同容量的真實型號（Kingston KVR 系列）；沒有這種容量的模組時只寫容量、不編 part number。Apple 與焊接記憶體的機型不報模組（真機也一樣）。RAM 之後被調大調小時，`instance.update` 會重新 fit。
- **新 Mac VM 使用獨立機型與 CPU 識別**：不再由 `adopt_host` 將 DMI 全部覆蓋為同一台 Mac。ARM CPU 保留 `-cpu host` 的指令能力，使用受限 MIDR 白名單指定型號；目前有 M1 Max、M2、M2 Max 的效率／效能核心識別共六種。舊 VM 仍保留通用 HVF 識別及原 DMI。
- QEMU HVF 預設 MIDR 是通用 `0x610f0000`，不是 Mac 真實 M 系列型號；DMI 處理器品牌字串與 Linux `lscpu`／`/proc/cpuinfo` 的 MIDR 識別是兩個來源。新設定同時套用 DMI 與 MIDR，但不會模擬另一顆 CPU 的效能或指令能力。
- 本版新 profile 的 `presentation.chassisType` 明確記錄機箱種類，MacBook 使用 notebook（10），桌機依機型設定；缺少此欄位的舊 profile 保留原呈現，編輯 CPU 品牌也不會自動換 MIDR 或控制器。新 Mac profile 的 MIDR 必須符合 CPU 品牌，編輯品牌字串時會同步修正。

### 送到 QEMU 的路徑

- 兩邊都由 `crates/cm-vm/src/qemu/smbios.rs` 產生 `type=N,...` 值，再各自帶著走：
  - macOS：`ConfigureRequest.smbios` → `cm-vmhelper`，helper 再驗一次（每個 type 一次、可列印 ASCII、≤512 bytes、≤8 筆）才放進命令列。
  - Windows：`Linux.smbios` → `cm-runtime-service`，同樣重驗後由 `linux_arguments` 加進命令列；根磁碟的 `serial=` 也走這條。
- macOS 的 `-machine virt` 透過 fw_cfg 把 SMBIOS 交給 edk2，Linux 從 `/sys/firmware/dmi` 讀到；Windows 的 `q35` 由 QEMU 直接產生。
- `type=0` 一定帶 `vm=off`（QEMU 預設會標記「這是虛擬機器」）和 `uefi=on`（實際是 edk2／OVMF）。這兩個選項要 QEMU 9.1 以上，`TYPE0_BOOT_FLAGS` 集中控制。
- profile 的 `smbiosVersion` 是機型參考版本，不傳成 type 0 的 `release=`（該參數代表 BIOS revision，不是 SMBIOS 規格版本）；實際 SMBIOS entry point 版本由 QEMU 決定。
- QEMU 的 type 3 字串參數無法指定機箱種類，因此新 VM 使用自行編碼、驗證且釘住的 type 3 binary table。macOS helper 僅授予自建私有檔案的完整 literal 讀取權；Windows service 僅授予該檔案的 AppContainer 讀取權，兩邊都在 QEMU 回收後清除。Windows 的 VM 資料夾只授權使用者本人與 guest，service（LocalSystem）無權刪除，因此改以建立該檔的使用者身分刪除，並還原執行緒原本的身分；刪除失敗時寫入 Windows 事件記錄（事件 1003，不含路徑與帳號）。
- 記憶體 type 17 只套用 bank、廠牌、序號、料號與速度；QEMU 依實際 `-m` 建立容量與模組數，profile 的記憶體種類欄位不會送入 SMBIOS。
- type 41 將「Onboard LAN」連到 QEMU 網卡，讓 Linux 可將介面列為內建乙太網路；NIC 的實體 PCI 廠牌與型號仍不會套用。
- 新 VM 網卡在 modern VirtIO 與 VMXNET3 間分配，根磁碟使用 NVMe，分配 Intel／Red Hat 兩組 QEMU 控制器 PCI ID，並套用 profile 的型號、序號與韌體；容量仍依帳號資源設定。E1000 因目前 cloud kernel 沒有驅動而不列入選項。
- Linux 6.12 對兩組 QEMU NVMe ID 都套用 `NVME_QUIRK_BOGUS_NID`，因此忽略已設定的 EUI／WWN，改由 vendor、型號、序號及 namespace ID 組成 `wwid`；不同 VM 的序號讓此值不同。參考 [Linux NVMe PCI quirks](https://github.com/torvalds/linux/blob/v6.12/drivers/nvme/host/pci.c#L3445)。
- 新 VM 顯示控制器在 VirtIO GPU／Bochs display 間分配，USB 控制器在 QEMU／NEC xHCI 間分配。Bochs 的 x86 option ROM 停用；sandbox 不增加檔案或網路權限。實體 GPU 序號／UUID、顯示器／USB 廠牌、TPM 與 ACPI OEM 欄位仍為參考資料。
- 目前保留 Debian cloud kernel，只驗收顯示控制器與 xHCI 的 PCI 列舉；該核心沒有對應顯示／USB 驅動，因此客體不會建立 DRM、USB HID 或 EDID 節點。QEMU 已建立標準 HID，但不能把它說成 Linux 已可使用的鍵盤／平板。
- macOS 的 shareable framebuffer 使用 `0002-macos-shareable-framebuffer-shm.patch` 改為既有 `/qemu` POSIX shared memory，不放寬 sandbox；已驗證配置／釋放與失敗路徑。由於目前 cloud kernel 無圖形驅動，這不代表客體圖形渲染通過驗收。
- 根磁碟序號最多呈現 20 bytes。序號只接受英數字、空白及 `-_.`；NVMe 型號最多 40 bytes、韌體最多 8 bytes，設定時即驗證，避免儲存後才無法開機。

### 各平台實際呈現的欄位

| 項目 | macOS（aarch64 `virt`／HVF） | Windows（x86_64 `q35`／WHPX） |
|---|---|---|
| BIOS／主機板／系統／機箱與處理器識別字串（SMBIOS 0–4） | 套用（edk2 轉給 Linux） | 套用 |
| 記憶體 SMBIOS | `-m` 決定容量與模組數；type 17 套用 bank、廠牌、序號、料號與速度 | 同左 |
| 系統 UUID | 套用 | 套用 |
| 機箱種類 | 本版新 VM 依 profile 套用；舊 VM 保留原值 | 同左 |
| 磁碟序號 | 新 VM：NVMe serial；舊 VM：virtio-blk serial | 同左 |
| 網卡 MAC | profile 的 OUI | 同左 |
| 網卡類型 | 新 VM：VirtIO modern 或 VMXNET3；type 41 標示為內建乙太網路 | 同左（尚待實機驗收） |
| 顯示與 USB | 新 VM：VirtIO／Bochs、QEMU／NEC xHCI 可在 PCI 列舉；目前 cloud kernel 無相關驅動，USB／EDID 不可讀 | 同左（尚待實機驗收） |
| CPU 識別 | 新 VM：六種 ARM MIDR 白名單；ISA 能力仍由 HVF 主機提供 | `qemu64` 的指令能力與 family/vendor 保持原設定；新 VM 品牌字串依 profile 套用（尚待實機驗收）；AMD 快取資訊只在 hypervisor 回報的行大小為 0 時改用 QEMU 的值（修補 0004） |
| profile 的實體 GPU／USB ID、EDID、TPM、ACPI OEM ID | 不套用；使用通用 QEMU 裝置，ACPI 表由 QEMU 產生 | 同左 |
| 磁碟型號／韌體／容量／WWN | 新 VM：NVMe 型號／韌體；Linux WWID 依型號／序號組成；容量依 VM 設定。舊 VM 僅 VirtIO serial | 同左（尚待實機驗收） |
| Machine ID／SSH host key | 每台不同（原本就是） | 同左 |

- `dmidecode` 與 `/sys/class/dmi/id` 可讀到已套用的機型識別；`systemd-detect-virt` 仍可能透過 CPUID、VirtIO 等資訊辨識虛擬化。
- profile 中不能由目前虛擬裝置如實呈現的實體零件欄位只作為機型資料；設定頁同時列出 Linux 客體實際看到的通用 QEMU 裝置。
- 本版新建 VM 在第一次開機前，透過無外部網路的維護 VM 與 Linux 檔案系統工具重設 root／EFI UUID、GPT disk GUID 與各分割區 GUID，並更新 `fstab`、GRUB 設定及包含舊識別值的已知未簽署 GRUB 映像（含 x86 映像裡 grub-install 留下、不會用來開機的 `grub.efi`）。x86 映像另有 BIOS 開機分割區與 `/boot/grub/i386-pc/core.img`，兩者都以壓縮形式內嵌基底的 root UUID；帳號只經 UEFI 開機，所以維護 VM 把該分割區清為零並刪除 `core.img`，arm64 沒有這兩處、不受影響。BIOS 開機分割區大於 16 MiB，或有 `core.img` 卻沒有 BIOS 開機分割區時拒絕建立。未知格式或簽署映像含舊值時也拒絕建立。磁碟大小沿用帳號資源上限（8192 GiB），不另設 512 GiB 限制；維護 VM 只取得新磁碟目錄，結束並回收後才繼續建立帳號。
- 新 CIDATA FAT volume ID 由帳號 UUID 穩定產生，不再使用固定 `1234-5678`。舊 VM、seed 升級、還原與副本匯入保留既有檔案系統／分割區及 CIDATA 身分；重新啟動不會重新產生。
- 系統版本、指令集、虛擬主機橋、管理通道、共用資料夾與記憶體回收（virtio-balloon）裝置仍可能相同。Apple 機型與 SSD 名稱繼續保留，搭配通用虛擬控制器的差異仍存在；本功能不保證每個欄位不同，亦不保證服務端無法關聯。

### 實機驗收

`crates/cm-vm/tests/hardware_real.rs` 的 ignored 測試只使用測試映像與暫存磁碟：比對兩台新 VM 的 CPU／DMI／NVMe／NIC／GPU／USB PCI ID 與機箱種類，透過隔離 Ethernet peer 驗證 ARP／ICMP，重開後檢查硬體識別與磁碟寫入保留；另逐一開機驗證六種 ARM MIDR，並驗證舊配置仍使用 VirtIO。`crates/cm-instance/tests/disk_identity_real.rs` 另驗證兩台新 VM 的檔案系統／分割區識別、重開穩定性、磁碟擴充及舊 VM 相容性。Windows 另有原生 model／service／seed／proof 測試；完整 WHPX 開機仍須使用相符的簽署 runtime 發行版驗收。

## Rust 介面（`cm-vm`）

```rust
#[async_trait]
pub trait Hypervisor: Send + Sync + 'static {
    fn caps(&self) -> HypervisorCaps;
    fn guest_bridge_seed(&self) -> Result<Option<GuestBridge>, VmError>; // seed 裡的管理通道程式
    async fn prepare(&self, spec: &VmSpec) -> Result<(), VmError>;       // 不開機，只檢查
    async fn launch(&self, spec: VmSpec) -> Result<LaunchedVm, VmError>; // QEMU 已起來、暫停中
    async fn boot_succeeded(&self, spec: &VmSpec) -> Result<(), VmError>; // SSH 通了：可以丟掉備份
}

pub struct LaunchedVm {
    pub control: Box<dyn VmControl>,             // start / request_stop / force_stop / usage
    pub nic_fds: Vec<NicTransport>,              // 與 VmSpec::nics 一一對應
    pub guest: Arc<dyn GuestChannel>,            // connect(port) -> GuestStream
    pub shares: Arc<dyn FileShareProvider>,      // guest_mounts()、apply(&ShareSet)
    pub events: mpsc::Receiver<VmEvent>,         // Running / GuestStopped / Crashed
}
```

- 呼叫順序：
  1. `launch` 回來時 QEMU 已起來、CPU 暫停（QMP `query-status` 確認過）。
  2. 呼叫端先把 `nic_fds[0]` 接上 netstack。
  3. 再呼叫 `start()`（QMP `cont`），所以不會有 frame 沒人處理。
- `VmSpec`：
  - `id`：`[A-Za-z0-9-]`，最長 64。
  - `nics`：目前只支援 1 張，MTU 1500。
  - `shares`：`ShareKey` 為 `[a-z0-9-]{1,32}`；`host_path` 必須是已正規化（canonical）的絕對路徑。
    - 後端不會自己解開 symlink，因為 guest 會掛在完全相同的路徑。
  - `state_dir`：放 `uefi-vars.fd`、`vm.lock`、`vm.lock.pid`、`console.log`、`helper.log`。
    - 啟動時建立（0700）；`helper.log` 超過 8 MiB 會先改名成 `.1`。
  - `guest_owner`：共用檔案在 Linux 裡呈現的 uid／gid。
  - `hidden`：Linux 永遠看不到的主機資料夾（Claude Manager 自己的資料夾），即使位於共用資料夾裡；VM 的整個生命週期固定，不必已經存在。
- 程式與資料的位置，由 helper 推導（`MacAssets::around_helper`）：
  - helper：`$CM_VMHELPER`（安裝好的 App 忽略），否則執行檔旁邊。
  - QEMU：helper 旁邊的 `cm-sandbox`。
    - 活動監視器與 `ps` 用這個名字列出每個帳號的 Linux；核心的程序名稱只留 16 個字元，原名 `qemu-system-aarch64` 會被截成 `qemu-system-aarc`。QEMU 的 `-name process=` 只在 Linux 有效，所以改的是程式檔名。
    - `scripts/macos/build-qemu.sh` 的快取（`target/qemu/<version>/`）保留上游的名字，`vm-assets.sh`（開發版）與 `stage-binaries.sh`（打包）放進去時才改名；改名後由 `vm-assets.sh` 或 `sign-app.sh` 簽章（只有 `com.apple.security.hypervisor`）。QEMU 找韌體與資料靠的是參數裡的路徑和自己所在的資料夾，不看檔名。
    - 0.1.39 以前的 App 裡叫 `qemu-system-aarch64`：helper 旁邊沒有 `cm-sandbox` 時改用它，所以只換了 daemon 的舊 bundle 與還沒重跑 `just helper` 的開發資料夾照常可用。
  - 韌體：`../Resources/qemu/`（App bundle）或 helper 旁邊的 `qemu/`（開發版）。
  - Linux 端的 bridge：`../Resources/linux-bridge/cm-guest-bridge` 或 helper 旁邊的 `linux-bridge/`。
- 開發版用 `just helper`：建 helper、QEMU（有快取）與 aarch64 musl 的 `cm-guest-bridge`，放進 `target/<profile>/`。
- `VmControl::usage()`：VM 在這台電腦上的程序（macOS 是 helper 與它的 QEMU，Windows 是 QEMU）與根磁碟的讀寫計數（QMP `query-blockstats`），只在被問時讀，見 `docs/instance.md`〈用量讀數〉；預設實作回 `Unsupported`。
- `GuestStream` 丟掉時會關閉該 mux 串流。
- helper 經 `cm_platform::spawn_child` 啟動：收到的 fd 在設上 close-on-exec 之前，其他執行緒同時啟動的子程序也拿不到它。

## 從 Virtualization.framework 搬到 QEMU

既有帳號在下一次啟動時自動搬移（`qemu/macos/migration.rs`），不需要使用者操作。

| 檔案 | 處理 |
|---|---|
| `disk.img` | 不動，直接用 |
| `seed.img` | 換成多帶 `cm-bridge` 與 `cm-checksums` 的 32 MiB seed；`meta-data`、`network-config`、金鑰、instance-id 都和原本相同，`user-data` 只多一條 `bootcmd` |
| `efi-vars.fd`、`machine-id.bin` | VZ 專用，QEMU 用不到；保留不刪 |
| `uefi-vars.fd` | 從模板建立（稀疏）。NVRAM 是空的也能開：UEFI 走磁碟的備用路徑 `/EFI/BOOT/BOOTAA64.EFI`（實測） |
| `keys/` | 不動 |

1. seed 沒有 `cm-bridge` 就是還沒搬移：先以 APFS clone 備份成 `disk.img.pre-qemu`、`seed.img.pre-qemu`（不支援 clone 的卷宗改用稀疏複製）。備份已存在時保留，因為它才是比較舊的狀態。
2. 換 seed：寫到 `.partial` 再改名。
3. 開機：NoCloud 每次開機都重讀 CIDATA，`bootcmd` 每次都跑，所以不必改 instance-id，也不會重跑 `users`、`ssh`、`runcmd` 這些只跑一次的模組。bootcmd 驗證雜湊、安裝 bridge、建立並啟動 `cm-sshd-management.service` 與 `cm-guest-bridge.service`。
4. SSH 通了（`boot_succeeded`）才刪備份。開機失敗時備份留著，下次再試。

- vsock 的 sshd 刻意不停用：QEMU 下用不到，但這顆磁碟仍能回到舊版 App。
- bridge 程式更新時，下次啟動同樣換 seed（不做備份），bootcmd 會裝上新版。
- 匯入舊版封存的帳號走同一條路。

## 基底映像（`cm_vm::image`）

兩種安裝方式共用同一套下載、展開與安裝流程：

- `install_pinned(&PinnedImage)`：daemon 使用。伺服器簽章的元件 manifest 指定確切的版本、`.tar.xz` 網址、大小與摘要（`ArchiveDigest`：SHA-512，Debian 公布的就是它；或 SHA-256），可另附展開後 `disk.raw` 的 SHA-512；不再解析 Debian 的 `latest`。
- `install_latest()`：解析 Debian 的 `latest`，只留給 spike 與需要真實 VM 的 ignored 測試。

### 指定版本（`install_pinned`）

1. 任何 I/O 之前先檢查輸入；不通過就直接回錯誤，也不送出任何進度事件。
   - 版本格式必須是 `YYYYMMDD-N`。
   - 網址必須是 https；http 只允許 loopback IP（`127.0.0.0/8`、`[::1]`，給測試用），`localhost` 等名稱一律拒絕。網址不得夾帶帳號密碼。
   - 大小必須大於 0，且不超過 4 GiB。
2. `<version>/` 已安裝且可讀（`image.json` 能解析、`disk.raw` 大小相符）時，只更新 `current`，不連網。
3. 下載到 `downloads/<version>.tar.xz.part`，續傳規則同下方第 3 步，另外：
   - 檔案大小必須剛好等於指定值。伺服器宣告的長度不符、實際傳來的位元組超過指定值（`TooLarge`，不等傳完就中止）、或傳完卻不足，都會刪除 `.part` 並回報錯誤。
   - `.part` 已達指定大小時直接驗證，不再連網。
   - 摘要不符時刪除 `.part`，回報 `ChecksumMismatch`。
   - 既有的完整 `.tar.xz` 必須大小與摘要都相符才沿用，否則刪除重抓。
4. 展開與安裝同下方第 4、5 步。有 `raw_sha512` 時比對展開後的 SHA-512；`image.json` 依摘要種類記錄 `archive_sha512` 或 `archive_sha256`，`archive_url` 是指定的網址。

進度事件與 `install_latest` 相同：`Resolving` → `Downloading { total: Some(size) }` → `Extracting` → `Ready`。

### 最新版（`install_latest`）

來源：`https://cloud.debian.org/images/cloud/`，base URL 可替換（鏡像站、測試）。

1. 讀 `trixie/latest/debian-13-genericcloud-arm64.json`（上限 1 MiB）。
   - 取 `items[0].data.info.version`。版本格式必須是 `YYYYMMDD-N`，因為它也是資料夾名稱。
   - 在 `items[*].data.ref` 裡只接受 `trixie/<version>/` 底下的一般檔名，從中找出 `.tar.xz` 與 `.raw`。
2. 讀 `trixie/<version>/SHA512SUMS`（上限 1 MiB）。
3. 下載 `.tar.xz` 到 `downloads/<version>.tar.xz.part`（上限 4 GiB）。
   - 已有部分檔案時，先重新雜湊既有內容，再送 `Range: bytes=N-` 續傳。
   - 伺服器回 200（不支援續傳）就從頭來；回 416 則直接驗證。
   - SHA-512 不符時刪除 `.part` 並回報錯誤。
   - 通過後改名為 `.tar.xz`。
4. 在 `spawn_blocking` 中串流展開：檔案 → xz（multi-stream）→ tar。
   - 只取唯一的頂層 `disk.raw`，其他項目略過；重複、巢狀路徑、非一般檔案都拒絕。
   - 寫入 `SparseWriter`：先設定最終大小，全為 0 的 64 KiB 區塊直接跳過。
   - 同時計算展開後的 SHA-512，和 SHA512SUMS 的 `.raw` 行比對（S1 確認兩者一致）。
5. 在 `.staging-<version>/` 完成後：
   - `disk.raw` 設為 0444，寫入 `image.json`。
   - 整個資料夾改名為 `<version>/`。
   - 以「先寫暫存檔再改名」更新 `current`，最後刪除 `.tar.xz`。
   - 任何一步失敗都會刪掉 staging 資料夾。

### `image.json`

- 欄位：`version`、`archive_url`、`raw_sha512`、`raw_checksum_verified`、`disk_size`，再加上依摘要種類擇一的 `archive_sha512` 或 `archive_sha256`。
- 兩個 archive 欄位都可省略，所以舊版只有 `archive_sha512` 的檔案仍可讀取。

### HTTP 細節

- `User-Agent: claude-manager-dev`，不帶任何個資。
- 不經任何代理（`no_proxy`），直接由 Mac 下載。
- 轉址最多 5 次，且不得改變原始請求的 scheme（https 不會被降成 http）。
- 連線逾時 15 秒，讀取逾時 60 秒。

## 帳號磁碟（`cm_vm::disk`）

- `create_instance_disk(base, disk.img, size)`：
  - 先 `clonefile`（APFS，數十毫秒，與基底共用區塊）。
  - 不支援時（`ENOTSUP`/`EXDEV`）改用以 `SEEK_DATA`／`SEEK_HOLE` 跳洞的複製。
  - 接著設為 0600，並擴大到指定大小（預設 32 GiB，必須是 512 的倍數）。
  - 全程寫在 `disk.img.partial`，完成才改名；目的地已存在就拒絕。
- `grow_disk`：只能加大，縮小會被拒絕。guest 下次開機時由 growpart＋resize_rootfs 擴大檔案系統。
- 這些函式都會阻塞，請在 `spawn_blocking` 裡呼叫。

## cloud-init seed（`cm_vm::seed`）

- 卷標 `CIDATA`，以 fatfs 建立（長檔名）。大小：macOS 含 bridge 時 32 MiB（FAT16）；Windows 含 bridge 與 .deb 時 128 MiB；沒有 bridge 時 2 MiB（FAT12，只有舊帳號與測試）。
- 權限 0600（內含主機私鑰），寫暫存檔再改名。
- Windows 每次開機前由 `seed/windows_seed.rs` 檢查 seed：`bootcmd` 不是這一版的，或 `cm-bridge` 跟這一版的 bridge 不同，就重寫一份再換上。要擋的是：能以 daemon 的使用者身分寫入 seed 的人，藉它讓 Linux 以 root 執行別的程式。
  - 下列任何一項不對都不開機：
    - 資料夾與檔案的擁有者與大小。
    - FAT 本身（`windows_seed_fat.rs`，直接讀磁區，不經 fatfs）：開機磁區描述的大小不超過 seed；根目錄第一個結束標記（開頭 0x00 的項目）之後全是 0，因為 fatfs 讀到那裡就停，Linux 6.12.115 以前的核心卻繼續讀（基底映像是 6.12.111），開機腳本會把那裡藏的 `.deb` 以 root 安裝；每個根目錄項目的叢集鏈完整、不跟別的項目共用，長度剛好是它的大小需要的。
    - `.deb` 只有這一版簽的套件，雜湊也要相符：開機腳本會以 root 安裝根目錄所有的 `.deb`。
    - 根目錄沒有兩個只差大小寫的名稱：Linux 不分大小寫，兩個都找得到。
    - `cm-bridge` 有 x86_64 ELF 的開頭；`cm-checksums` 與 seed 自己的 `cm-bridge` 和這一版的套件一致。
    - bridge 要換時，FAT 放得下新的（按叢集算）。
  - cloud-init NoCloud 讀的檔案也跟我們寫的樣子比對（`windows_seed_cloud.rs`；名稱不分大小寫，因為 Linux 也不分）。**0.1.47 只警告不擋**：這些樣子是從 2026-10-28 以來的程式歷史整理的，但更早就有公開的 Windows 版本，帳號副本也只有單元測試，真實的 seed 可能不同，帳號卻必須照樣開得了機。不符時 daemon 記一則固定文字的警告，只寫哪幾項不符（不含路徑、帳號或內容），回報問題時 `system.json` 的 `seedCloudInitWarnings` 列出每一項自 daemon 啟動以來的次數，然後照常開機。確認真實的 seed 都相符之後，再改成不開機。比對的項目：
    - `user-data`：只有我們寫過的那 17 個頂層鍵、每個鍵只出現一次；`write_files` 只寫我們寫過的 12 個路徑（含舊版開機腳本的兩個 unit），每項只有 `path`、`content`、`owner`（`root:root`）、`permissions`（`0644`）。`bootcmd` 必須跟認得的範本一字不差、`/etc/cm/seed.json` 必須是這個帳號的，這兩項跟以前一樣不符就不開機。
    - `meta-data`：只有 `instance-id` 與 `local-hostname`，而且 `instance-id` 是 `cm-<帳號 id>`。帳號副本沿用來源的 id，所以比對的是帳號記錄裡的 `network_identity`（`VmSpec::seed_identity`）：換了 `instance-id`，cloud-init 會把只跑一次的模組（`users`、`write_files`、`runcmd`）重跑一遍。
    - `network-config`：我們寫的那一種，也就是用 MAC 對應的單一靜態 IPv4 連線，不開 DHCP、RA 與 IPv6。
    - 沒有 `vendor-data`（或 `vendor-data2`）。
  - 這些只證明 seed 前後一致，不證明 seed 裡的 bridge 是我們出的：`cm-checksums` 寫的就是 seed 自己那份 bridge 的雜湊。平常不必分辨，bridge 不同就換成這一版簽的，所以 seed 裡被換過的 bridge 不會開機。
  - 其他名稱的檔案保留不動：cloud-init 與開機腳本都不讀它們（開機腳本只讀 `cm-checksums`、`cm-bridge` 與根目錄的 `.deb`）。
  - 只有在下列條件都成立時，換不上去才照常開機（記一則警告、Linux 跑原本的 bridge、下次開機再試；使用者 2026-11-27 的決定）：
    - 該換的只有 bridge，`bootcmd` 不必更新。
    - seed 裡的 bridge 是以前正式版出過的：雜湊在這一版簽章的 `linux/assets.json` 的 `previous_helpers` 裡（`scripts/windows/released-bridges.json`）。
    - 失敗的是這台電腦自己的檔案操作：建立、保護、複製、同步或換上暫存檔時磁碟滿、檔案被鎖、沒有權限。寫入暫存檔裡的 FAT 或讀回檢查時的錯誤，都可能是 seed 的內容造成的，一律不開機。
    - 原檔仍是剛檢查過的那個檔案（檔案身分相同）。
  - 其他情況照舊不開機，包括 bridge 不在清單裡、FAT 放不下新的 bridge，以及檢查完到換上之間 seed 被換成別的檔案。
  - 換上之前，暫存檔還要剛好是 seed 的大小，並再通過一次 FAT 的檢查。
  - 檢查完之後 seed 一直開著（`windows_seed::hold`，只允許別人讀：不能寫、改名或刪除），而且透過這個控制代碼再檢查一次，直到 QEMU 結束才關（跟執行環境檔案的 hold 一樣）。所以 QEMU 開機用的就是檢查過的 seed；QEMU 照樣以唯讀開它。
  - 開機中途死掉留下的 `.cm-seed-*.partial`（每個 128 MiB）在下一次要寫暫存檔前刪掉；連結只刪連結本身，資料夾不動。
  - Windows 測試電腦實測：
    - 2026-11-27 第一次：正式版 0.1.46 開機後 seed 帶舊 bridge（`b87c38bb`）；裝上新版後，第一次開機時另一個程式以只共享讀取的方式開著 seed，換不上去：照常開機（12.2 秒），記下警告，Linux 仍是舊 bridge；下一次開機換上 seed，Linux 是新 bridge；再下一次 seed 的雜湊與修改時間都沒變。
    - 2026-11-27 第二次，裝的是有 `previous_helpers` 的版本：
      - seed 從 2026-11-18 就帶 `b87c38bb` 的既有帳號，上鎖時照常開機並記下警告（系統錯誤 5），Linux 是 `b87c38bb`；解鎖後下一次換上，再下一次沒有重寫。
      - seed 帶著清單外 bridge（一個測試版的）的帳號，上鎖時拒絕開機（`vm_start_failed`），seed 沒變；解鎖後照常換上。

| 檔案 | 內容 |
|---|---|
| `meta-data` | `{"instance-id": "cm-<uuid>", "local-hostname": "<hostname>"}`；`instance-id` 是 cloud-init 的身分，主機名則是給人看的（見下方「主機名」）
| `network-config` | netplan v2：比對 MAC、`10.98.0.2/24`、預設路由與 DNS 都是 `10.98.0.1`、MTU 1500、關閉 DHCP、RA、link-local |
| `user-data` | `#cloud-config` 一行加上 JSON（JSON 也是合法 YAML），內容如下 |

帳號副本匯入時，`cm_vm::seed::rebind_copy` 只把 `user-data` 裡的帳號 UUID 換成副本的新 UUID：Linux 內的管理程式每次開機都以此向主機表明身分。`meta-data` 不變，所以 cloud-init 不會把副本當成新機器重新佈建。macOS 上舊版 App 做的副本還留著來源帳號的 UUID，所以要換的 UUID 是從 seed 讀出來的；這些副本沒換也開得了機，因為每次啟動都會把 `bootcmd` 寫成目前帳號的 UUID。

user-data 重點：

- 只建立一個使用者：
  - 名稱取自 Mac 帳號並轉成 `^[a-z][-a-z0-9_]*$`；和映像內系統帳號同名時加上 `-cm`。
  - uid 與 Mac 相同。
  - home 與 Mac 相同（`/Users/<name>`）；不是 `/Users/<name>` 形式時改用 `/home/<name>`。
  - bash、鎖住密碼、`sudo: ALL=(ALL) NOPASSWD:ALL`、只授權該帳號的 client 公鑰。
  - cloud-init 只在第一次開機寫 `~/.ssh/authorized_keys`，之後不會重寫。使用者開啟「本機 SSH 連線」時，`cm-instance` 會在這個檔案加上一行註解為 `cm-local-access` 的公鑰，也只會增刪這種行（見 `docs/instance.md`「本機 SSH 金鑰」）；client 公鑰那一行永遠不動。
- `disable_root`、`ssh_pwauth: false`、`ssh_deletekeys: true`。
- `ssh_keys` 放入 Mac 產生的 ed25519 主機金鑰，所以第一次連線就能比對主機金鑰。
  - `ssh_genkeytypes` 設為 `["ed25519"]`，因為 schema 不接受空陣列；有 `ssh_keys` 時不會另外產生金鑰。
- `locale: false`：cloud-init 不設定語系。Debian 的 `locale-gen` 不理會參數，只產生 `/etc/locale.gen` 啟用的語系（映像預設一個都沒有），所以 cloud-init 設 `en_US.UTF-8` 時 `update-locale` 以結束碼 255 失敗，首次開機變成 `status: error - done`（2026-10-14 實測）。語系改由 `cm-instance` 經 SSH 產生並設定（見 `docs/instance.md`）；`SeedConfig` 也不再有 `locale` 欄位。時區仍由 cloud-init 設定（`timezone`）。
- `bootcmd`（每次開機）：
  - 建立 `/Users`。
  - 確保有 gid 與 Mac 相同（20）的群組；Debian 已有 `dialout`。
- `write_files`：

| 路徑 | 用途 |
|---|---|
| `/etc/ssh/sshd_config.d/50-cm.conf` | `MaxSessions 256`、關閉密碼與鍵盤互動登入、`PermitRootLogin no`、`AllowTcpForwarding local`、`X11Forwarding no`、`PrintMotd no`、`UseDNS no`、`AcceptEnv LANG LC_* COLORTERM` |
| `/etc/sysctl.d/60-cm.conf` | 全部介面關閉 IPv6，`lo` 保留 |
| `/etc/systemd/timesyncd.conf.d/50-cm.conf` | `NTP=10.98.0.1`、`FallbackNTP=`、`PollIntervalMaxSec=256` |
| `/etc/systemd/resolved.conf.d/50-cm.conf` | `LLMNR=no`、`MulticastDNS=no` |
| `/etc/default/grub.d/99-cm.cfg` | kernel 參數加上 `console=hvc0` |
| `/etc/apt/apt.conf.d/80-cm-retries` | `Acquire::Retries "5"` |
| `/etc/systemd/journald.conf.d/50-cm.conf` | `SystemMaxUse=50M`、`SystemMaxFileSize=8M`、`RuntimeMaxUse=8M`、`MaxLevelStore=info`（`cm_vm::seed::JOURNALD_DROP_IN`；既有帳號由 `cm-instance` 的 `upkeep` 每次開機補上，見 `docs/instance.md`） |
| `/etc/cm/seed.json` | seed 格式版本、instance id、使用者資訊 |
| `/etc/systemd/system/cm-sshd-vsock.socket`、`cm-sshd-vsock@.service` | vsock:22 sshd（`Accept=yes`、`sshd -i`）。QEMU 下沒有 vsock、不會用到，留著讓磁碟能回到舊版 App |

- `runcmd`（只在首次開機跑一次，重要的放前面）：
  1. 把使用者加入 gid 20 的群組。
  2. `systemctl disable --now ssh.service ssh.socket`：TCP sshd 改由 `cm-sshd-management.service` 提供，只聽 127.0.0.1。
  4. `sysctl --system`、重啟 timesyncd 與 resolved。
  5. `update-grub`。
- `growpart: auto`、`resize_rootfs: true`、`package_update`／`package_upgrade` 皆為 false。
- 不在 cloud-init 安裝套件，也不加入排在 `cloud-final.service` 之後的 unit（會形成排序循環）。
- `bootcmd` 最後一條是 `mac_bootstrap::script`：掛上 seed、`sha256sum -c`、安裝 `/usr/local/libexec/cm-guest-bridge`、寫兩個 systemd unit 並啟用。每次開機都跑。

### 使用者名稱

新帳號的 Linux 使用者是常見英文名字（`crates/cm-vm/src/seed/names.rs`），不是主機帳號名稱，home 為 `/home/<名字>`，所以提示字元、`$HOME` 與記錄不會出現主機使用者的名字。同一台主機上其他帳號已用的名字與主機帳號名稱會跳過，全部用完才加數字。共用資料夾仍掛在與主機相同的路徑（例如 `/Users/<主機使用者>/…`），因為 Mac 與 Linux 的對話同步依賴相同的絕對路徑。較早建立的帳號不改名。

### 主機名

guest 的主機名在建立帳號時決定，跟著那台機器的型號與類別走（筆電、桌機、mini），不是 `cm-claude2` 這種編號：

- 產生器在 `crates/cm-vm/src/seed/hostname.rs`。候選名稱混合三種真實情況：`<使用者>-<機型>`、`<使用者>-laptop/desktop/mini`、以及發行版安裝後的預設名（`debian`、`ubuntu`、`linux`、`workstation`、`dev-box`…）。新帳號的 `<使用者>` 是上面的英文名字；舊帳號補主機名時另取一個英文名字，不用它沿用主機帳號的 Linux 使用者名稱。
- 只用 `[a-z0-9-]`，長度 ≤ 63；同一台主機上其他帳號已用的名字會跳過（掃 `instances/*/instance.json`），全部用完才加上 `-2`…`-9`。
- 建立帳號時寫進 seed（`meta-data.local-hostname`、`user-data.hostname`）與帳號記錄 `instance.json` 的 `hostname`。
- 舊帳號（記錄裡沒有 `hostname`）：下次開機由 `cm-instance::hostname::ensure` 在 Linux 內執行一次 `hostnamectl set-hostname` 並更新 `/etc/hosts` 的 `127.0.1.1`，然後寫回記錄；之後開機不會再改。失敗只記 warning，不影響開機。

## SSH 金鑰（`cm_guest::keys`）

- 每個帳號兩組 ed25519：
  - client 金鑰存在 `instances/<id>/keys/client_ed25519`（0600，資料夾 0700）。
  - 主機公鑰存在 `keys/host_ed25519.pub`。
  - 主機私鑰只寫進 seed，不另外保存。
- 以 `getrandom::fill` 取得 32 bytes 種子，再用 `Ed25519Keypair::from_seed` 產生。
  - russh 0.64 附帶的 rand_core 0.10 已沒有 `OsRng`；這個做法也讓錯誤以 `Result` 回報，而不是 panic。
- 金鑰註解只有 `cm-client`／`cm-host`，不含任何個資。已存在的金鑰不會被覆蓋。
- 「本機 SSH 連線」另外替每個開啟的帳號產生一把 ed25519（同一個 `generate_ed25519`，註解 `cm-local-access`），給這台電腦自己的 `ssh` 用。它不放在 `instances/<id>/keys/`：私鑰只存在使用者的 `~/.ssh/claude-manager.d/keys/`，公鑰授權在 Linux 的 `authorized_keys`（`docs/protocol.md`「本機 SSH 連線」）。連線對象仍是 VM 裡只聽 `127.0.0.1:22` 的同一個 sshd，主機金鑰也是同一把。

## 開機與 SSH

- `GuestChannel::connect(22)` 取得管理通道上的串流（host → virtio-serial → `cm-guest-bridge` → VM 內 127.0.0.1:22），`GuestClient::connect` 在上面跑 russh：
  - 只接受該帳號的主機金鑰；不接受憑證。不符時回 `HostKeyMismatch`。
  - 以該帳號的 client 金鑰做 public key 驗證。
  - keepalive 每 15 秒，連續 3 次沒回應就斷線；沒有閒置逾時。
  - 這條串流由獨立的 task 持續讀取（`read_ahead.rs`，最多先讀 64 MiB 等 russh 取用）：russh 等著寫出時不讀連線，兩個方向同時大量傳輸時，主機與 VM 會互等對方讀取，整條連線連同所有工作階段一起卡死。
  - 每個 channel 各自做流量控制：使用 `vendor/russh` 裡修改過的 russh 0.65.0（說明與升級方式見 `vendor/russh/CM-PATCH.md`）。視窗只在 daemon 取走資料後才重開，所以某個工作階段的輸出沒人讀（例如接到不捲動的 `less`）時，只有 Linux 裡那個程式被擋住，其他工作階段照常；原版 russh 會停下整條連線。guest 送出超過視窗的資料會直接斷線。
  - guest 主動開的 channel（session、direct／forwarded tcpip、streamlocal、X11、agent）一律以 `AdministrativelyProhibited` 拒絕；russh 預設會接受它們。
  - 錯誤裡引用 guest 的輸出（mountinfo、掛載與安裝腳本的 stderr 等）時，`GuestError::invalid` 一律收成一行、去掉控制字元與隱形的方向字元、只留最後 600 字元（`cm_guest::excerpt`）。
- 等待 SSH：
  - 前 10 秒每 250 ms 重試，之後每秒一次。
  - cloud-init 的 users 模組完成前，驗證失敗或主機金鑰不符都只代表「還沒好」，不代表錯誤。
- 每台 VM 只有一條 SSH 連線，所有工作階段都是其中的 channel。
  - 主機 MCP 伺服器的每條連線也是一個 daemon 開的 exec channel（`cm-mcp attach`），方向不變：仍然只有 daemon 開 channel。
  - `closed()` 回傳斷線原因：`ByGuest` 或 `Failed`。

### Windows：韌體變數區快滿時

- OVMF 把每次變數寫入追加在 `uefi-vars.fd` 的變數區（262,072 bytes）後面，刪掉的變數不會釋放；某次開機後剩餘少於最大變數大小（`PcdMaxVariableSize`，33,792 bytes）時，韌體在任何主控台輸出之前先整理（重寫）整個變數區，WHPX 下實測 151 秒，超過一般開機的 60 秒期限。
- QEMU 原廠的 OVMF 每次開機寫入約 4.9 KB（約 45 次開機就要整理一次），所以 Windows 版改用 `scripts/firmware/ovmf/` 重新編譯的韌體，每次開機只寫 170 bytes（韌體的 `MTC` 72 bytes 加 shim 的 `SbatLevel` 98 bytes），約 1,300 次開機才會滿；做法與雜湊見該資料夾的 README。
- 舊韌體寫滿的變數區仍會整理一次，所以 Windows 上非首次開機時，`cm-instance` 在開機計時前先讀這個檔案（只讀 16 MiB 以內的一般檔案，由 `cm_vm::uefi_variables` 解析）：剩餘少於 48 KiB 時，這次期限放寬為 300 秒，階段顯示 `tidyingFirmware`（「整理韌體設定」）取代 `waitingForLinux`。
- 門檻比觸發點高約 14 KB，涵蓋原廠韌體一次開機的寫入量（實測剩 40,116 bytes 開機正常、35,092 bytes 時觸發整理）。讀不到或看不懂檔案時照常用 60 秒；首次開機仍是 180 秒。

## 工作階段（`cm_guest`）

- `run(script, RunOpts)`：
  - 執行 `sh -s`（`sudo` 時為 `sudo -n sh -s`），script 從 stdin 送入。
  - 可設逾時，逾時會送 KILL 並關閉 channel。
  - stdout 與 stderr 各保留上限 1 MiB，超過就截斷並設 `truncated`。
  - 可逐行回呼。
- `session(SessionRequest)`：一律透過 VM 內的啟動腳本：

  ```
  exec '/usr/local/libexec/cm/session' '-t' '<token>' '-e' 'COLORTERM=truecolor' '--' '<cwd>' 'claude' '--resume'
  ```

  - 每個字都以 POSIX 單引號跳脫（`'` → `'\''`），proptest 以真正的 `sh` 來回驗證。
  - 環境變數名稱必須是 `[A-Za-z_][A-Za-z0-9_]*`；允許轉送哪些變數由呼叫端決定（白名單在 daemon）。
- PTY 模式：
  - `request_pty(term, cols, rows, [(VERASE,127),(IUTF8,1)])` 後再 exec；`resize` 送 window-change。
  - 關閉 channel 時 sshd 會掛斷該程序。
  - 只有 PTY 模式會帶 OSC token、攔截登入連結與剪貼簿寫入（OSC 52）。
- exec 模式：stdout 是 Data，stderr 是 ExtendedData(1)；支援 `eof()` 與 RFC 4254 `signal()`。
- 結束狀態：
  - `ExitStatus::Code(n)`。
  - `Signal { name, core_dumped }`。
  - `Lost`：channel 關閉時沒有收到任何狀態。
  - `SessionEvent::Exit` 一定是最後一個事件。
- 丟掉 `Session` 的事件接收端會關閉 channel。

### VM 內輔助腳本（assets v3）

`ensure_assets` 比對 `/etc/cm/assets-version`，版本不同時以一段 `sudo -n sh -s`（heredoc，每個檔案先寫暫存再改名）安裝：

| 路徑 | 內容 |
|---|---|
| `/usr/local/libexec/cm/session` | 見下方說明 |
| `/usr/local/libexec/cm/open-url` | 把網址包成 OSC 7701 寫到終端 |
| `/usr/local/bin/xdg-open` | 直接執行 `open-url` |
| `/etc/profile.d/cm.sh` | `BROWSER=/usr/local/libexec/cm/open-url`；`/etc/cm/claude-version` 存在時（帳號固定了 Claude Code 版本）`DISABLE_AUTOUPDATER=1`，`session` 也一樣（v22），沒有那個檔時 `session` 拿掉 SSH 登入時帶來、`/etc/environment` 已不再寫的值（v23，`docs/instance.md`〈Claude Code 的版本〉） |
| `/usr/local/libexec/cm/cm-mcp` | 主機 MCP 伺服器的橋接（Python 3）：`hub`、`connect`、`attach`、`write-config`，見 `docs/mcp.md` |
| `/etc/cm/assets-version` | `3`（v2：`session` 每次啟動都讀目前的系統語系；v3：加上 `cm-mcp`） |

`session` 腳本：

- 先清掉繼承來的 `LANG`、`LANGUAGE`、`LC_*`，再讀 `/etc/default/locale`：每台 VM 只有一條 SSH 連線，它的環境變數是登入時決定的，之後用 `localectl` 改的語系不會出現在新的工作階段裡。`-e` 指定的值仍會覆蓋。
- `PATH` 以 `$HOME/.local/bin` 開頭，並設定 `BROWSER` 與 `CM_OSC_TOKEN`。
- 清掉 `SSH_CONNECTION`、`SSH_CLIENT`、`SSH_TTY`。
- `infocmp "$TERM"` 失敗時改用 `xterm-256color`。
- `cd -- "$cwd"`，失敗時印出清楚訊息並以 126 結束。
- 有參數就 `exec "$@"`（找不到指令是 127），沒有參數就開登入 shell。用法錯誤是 125。

`open-url` 腳本：

- 依序嘗試寫到 `/dev/tty`；再從 `/proc/<pid>/stat` 往上找第一個 0／1／2 號 fd 是 `/dev/pts/*` 的祖先；最後才把網址印到 stderr。
- 一律以 0 結束。

### 登入連結（OSC 7701）

格式：`ESC ] 7701 ; open-url ; t=<token> ; u=<base64url(URL)，無 padding> BEL`（也接受 ST）。

- token：每個工作階段 16 random bytes 的 base64url。
- `OscInterceptor` 在輸出送給任何終端之前處理：
  - 用 memchr 找 ESC，跨 chunk 暫存不完整的序列（上限 8 KiB，超過就原樣放行）。
  - 認得的 7701 序列一律移除。
  - 只有 token 相符（固定時間比較）、scheme 為 https、網址不超過 4 KiB 時，才產生 `SessionEvent::OpenUrl`。
  - 其他情況只記一則 warning，不記網址內容。
- proptest 在任意位置切分輸入，確認結果和不切分完全一致。

### 剪貼簿寫入（OSC 52）

VM 沒有圖形介面，Linux 裡的 Claude Code 拷貝（滑鼠選取即拷貝、選取後按 Ctrl+C、`/copy`、拷貝網址）時，是寫一段 OSC 52 給終端機。同一個 `OscInterceptor`（`osc/clipboard.rs`）在 PTY 輸出中挑出這些序列，交給 daemon 決定去向（規則見 `docs/protocol.md` 的 `terminal.attach`）。

- 格式：`ESC ] 52 ; <選擇區> ; <base64> BEL`（也接受 ST），以及 tmux 的 DCS passthrough：`ESC P tmux; ESC ESC ] 52 ; … BEL ESC \`（內層 ESC 加倍，內層也可以用 ST）。選擇區是 `cpqs0-7` 中的 0–16 個字元；base64 的 padding 可有可無，中間的換行（`base64` 會折行）略過不算。
- 跨 chunk 暫存不完整的序列，上限是 1 MiB 文字的 base64 加 64 bytes（約 1.33 MiB）；超過就原樣放行。遇到不屬於序列的位元組（例如另一個 ESC 開頭的序列）立刻放行，不會因為一段沒結束的序列卡住輸出。
- 完整、格式正確，而且解碼後是 1–1 MiB 的 UTF-8、除了 tab 與換行外沒有控制字元（包括 NUL 與 ESC）的寫入，才會從輸出中移除，變成 `SessionEvent::Clipboard`，並保留原本的位元組，讓 daemon 需要時原樣送出。
- 其他 OSC 52（base64 錯誤、不是 UTF-8、含控制字元、空的、太長）原樣留在輸出裡，和以前一樣交給終端機；格式錯誤的 tmux 包裝也整段放行，裡面的序列不會被當成一般的 OSC 52。
- 讀取剪貼簿的查詢（內容含 `?`）一律移除、不產生事件，也從不回答。
- 其他 OSC（標題、超連結 OSC 8、OSC 5、OSC 520…）與其他 DCS 都不受影響；7701 照舊處理。
- `ClipboardWrite` 的 `Debug` 只印長度；log 只記長度與原因，不記內容。
- 測試：每個切分點與 proptest 任意切分的結果都和不切分一致；最長的寫入分成 32 KiB 一塊也能收下，超長的寫入暫存量不超過上限且原樣放行。

## 共用資料夾

### Mac 端（`cm-virtiofs`，在 helper 裡）

一個 `vhost-user-fs-pci` 裝置（tag `cm`），Linux 以 `mount -t virtiofs cm /mnt/cm` 掛載。`/mnt/cm` 是虛擬根目錄，每個資料夾是一個 key。

傳輸（`vhost_user/`、`virtio/`）：

- guest 記憶體以 shm mmap 進 helper。guest 可以隨時改寫，所以描述元與 ring 的欄位都只讀一次到本地再檢查；所有位址以 checked 運算換算，不會產生超出對應範圍的指標。
- 不信任 `avail.idx`，偵測 chain 迴圈，indirect 表不得巢狀，一條 chain 上限 2 MiB。不合法的 chain 回 used len 0；協定錯誤就斷線（helper 接著停 VM）。
- 沒有 eventfd：kick fd 是 pipe 讀端，call fd 是寫端（一次寫 8 bytes）。
- hiprio（FORGET）在自己的執行緒依序處理；request queue 交給 16 條 worker，滿了就先不取新的 chain。
- 更換記憶體表與 `GET_VRING_BASE` 都會等進行中的請求做完。
- 只算一次（`GuestMemory::keep_charged_once`）：macOS 按「每個對應」計算 footprint，HVF 也對應著 guest 記憶體，所以 helper 讀寫過的頁（主要是 Linux 從共用資料夾讀進 page cache 的檔案內容）會在 helper 自己頭上再算一次，Linux 留著多久就算多久。每份記憶體表有一條執行緒，每 10 秒把每個區塊用 `mach_vm_remap` 重新對應到自己原位（每次 64 MiB），helper 的頁表就只留這 10 秒內碰過的頁，壓縮標記也一起清掉。`mach_vm_remap` 在同一次持有 map lock 時換掉對應，同時碰到的執行緒會等新對應、不會撞到空洞；0.1.39 用的 `mmap(MAP_FIXED)` 對 QEMU 的 POSIX 共用記憶體做不到這點（先保留成不可存取、放掉 lock 才對應），virtio 佇列執行緒剛好讀到就 SIGBUS，整台 VM 跟著停（使用者回報）。執行緒只在重新對應的那一下持有記憶體表，表被換掉或裝置結束後自己結束；重新對應失敗時 helper 直接結束（那段記憶體已無法使用）。實測（2026-11-19，拋棄式帳號，`e2e charge`）：Linux 讀三次共用資料夾裡 768 MiB 的檔案，helper 的活動監視器「記憶體」原本 2 → 169 MB，修正後 2 → 2 MB，三次讀到的內容雜湊都和 Mac 上一致。
- `unsafe` 只在 `virtio/guest_memory.rs`、`guest_mapping.rs` 與收 fd 的 `vhost_user/socket.rs`。

檔案系統（`fuse/`、`tree/`）：

- 所有操作都是 `*at(已驗證的目錄 fd, 單一名稱, 不跟隨 symlink)`，絕不組路徑字串。LOOKUP 到 symlink 就回報 symlink，開它回 `ELOOP`。
- 根目錄從 `/` 逐段 `O_NOFOLLOW` 開啟：路徑上任何一段是 symlink 就失敗。
- 節點記 `parent + 名稱`，加上 LRU fd 快取：guest 可能快取上百萬個 inode，而行程的 fd 有上限。重開時比對 (dev, ino)，不符回 `ESTALE`。
- 開啟檔案的上限（`tree/fd_budget.rs`）：helper 建立 `SharedTree` 時，把自己的 `RLIMIT_NOFILE` 軟、硬上限都設成 Mac 整個檔案表（`kern.maxfiles`）的 1/16，介於 4096 到 32768 之間，且不超過 1/8 與 `kern.maxfilesperproc`；之後啟動的 QEMU 也繼承這個上限，無法再調高。常見的 122,880 是 7,680（其中 5,504 給 guest 開著的檔案），8 個帳號同時用滿仍留一半給 macOS。
  - 原因：macOS 讓每個行程最多開 `kern.maxfiles` 的一半。以前 helper 開到這個上限，guest 開著的檔案多少全由 guest 決定，兩個忙碌的帳號就能用完整台 Mac 的檔案表（`ENFILE`），macOS 會卡住，直到 watchdog 重新開機。
  - 0.1.42 用 1/32：122,880 的 Mac 只剩 4,096（guest 2,816），忙碌的帳號在共用資料夾建暫存檔時就拿到 `Too many open files`（使用者回報），所以改成 1/16。
  - 分配：1/4（最多 8192）給 LRU fd 快取，256 留給行程其他用途，其餘給已開啟的 handle。檔案 handle 算 1 個 fd；目錄 handle 算列目錄的 fd，加上釘住節點的 fd（同一節點只算一次）。
  - 用完時，OPEN、CREATE、OPENDIR 回 `EMFILE`；LOOKUP、GETATTR 等不需要 handle 的操作照常可用。協作的任務因此停下時，原因是 `open_files`，駕駛員與 App 都說要清掉已關閉任務的 worktree 或少同時跑幾個任務（`docs/crew.md`〈停下的原因〉，2147D2GJ）。
  - helper.log（`tree/fd_pressure.rs`）：開著的檔案用到 guest 那份的 80% 時記一則 warning（`used`、`limit`、`handles`）；被拒時記 warning，同一段忙碌期間第 1、2、4、8…次才記，但至少每 10 分鐘記一次；降到 50% 以下時記一則 info，附這段期間被拒的次數，下一段重新計算。helper 啟動時的那一則也寫出 `handle_fds` 與 `fd_cache`。
  - helper.log（`tree/refusals.rs`）：macOS 拒絕 helper 在共用資料夾裡的 LOOKUP、OPEN／OPENDIR、READ／READDIR（`EPERM`、`EACCES`）時，每個 share 的每種操作與錯誤第一次記一則 warning（`share` 是 key、`folder` 是共用資料夾本身的路徑、`operation`、`errno`），之後同一種最多每 10 分鐘記一則，附這段期間被拒的次數（`refused`）；不記資料夾裡的檔名或內容。guest 照樣收到同一個錯誤（`fuse/errno.rs`）。建立不算在內：隱藏的資料夾名稱由 tree 自己回 `EACCES`。
- 同一個 (dev, ino) 在同一個 share 裡只有一個 nodeid，所以硬連結正常（pnpm 的 `node_modules`）。回報的 ino 是 Mac 的 ino，重開機後 git index 仍有效。
- 唯讀的 share 所有寫入型操作回 `EROFS`，連 root 也一樣；跨 share 的 rename／link 回 `EXDEV`。
- Claude Manager 自己的資料夾（`configure` 的 `hidden`：資料、log 與 `claudeN` 指令所在的資料夾）在共用資料夾裡也看不到，例如共用家目錄時：每次套用分享都重新讀取它們與上層資料夾的身分（device＋inode），讀過的會保留（最多 256 個），所以在 Mac 上被搬走的仍然隱藏；共用資料夾裡的 LOOKUP 碰到其中之一或它們裡面的東西（身分相同，或依路徑位於 share 底下、不分大小寫，所以還沒建立的也算）就回 `ENOENT`，列目錄時略過，在這些名稱上建立、刪除、改名回 `EACCES`；通往它們的資料夾（例如共用家目錄時的 `Library`、`.local`）可以建立，但不能改名、也不能被檔案或連結佔用名稱（`EACCES`），以免把它們搬走或導到別處；不跟隨 symlink。
- 撤銷：`replace` 移除的 share，節點與已開啟的 handle 立刻失效。路徑與唯讀設定都沒變的 key 保留節點與 handle。
- 擁有者一律呈現 `VmSpec.guest_owner`；`chown` 只記在節點上。mode 只留 0o777 與目錄的 sticky，一律去掉 setuid／setgid。
- 能建一般檔、FIFO 與 unix socket（名稱上限 103 bytes，macOS 的 `sockaddr_un` 限制）；裝置檔回 `EPERM`。socket 只有節點：連線在 Linux 核心裡完成，碰不到 Mac。
- xattr 只有 `user.` 前綴，對應到 macOS 去掉前綴的名稱；`com.apple.*` 碰不到。Linux 新建的檔案不帶 quarantine，和其他 Mac 上建立的檔案一樣。
- Linux 的開檔旗標、`SEEK_DATA／HOLE`、errno 都有對照表，數值和 macOS 不同。
- FUSE 協商：`max_write` 1 MiB、attr 與 entry timeout 1 秒、`AUTO_INVAL_DATA`（Mac 上的修改約 1 秒內看得到）。不開 `WRITEBACK_CACHE`、`POSIX_LOCKS`。
- 查不到的名稱照舊回 `ENOENT`，不回 nodeid 0 的負向快取（2026-11-25 評估，使用者回報）：git 建檔用 `O_CREAT|O_EXCL`，Linux 核心對這種開檔一律重新 LOOKUP、不信負向快取，所以 checkout 一個請求都省不下；反而 Mac 上剛建的檔案（以及剛加上的共用資料夾，掛載腳本每 50 ms 查一次 `/mnt/cm/<key>`）在 Linux 查過一次之後最多 1 秒看不到。建 worktree 的速度改由平行 checkout 處理（`docs/delegation.md`〈建立與清理 worktree〉）。
- 名稱上限 1024 bytes（核心的 `FUSE_NAME_MAX`），因為 APFS 的 255 是字元數，中文檔名會超過 255 bytes。

和 VZ 的差別：

- 可以寫的 shared mmap 與 SQLite WAL 正常（`real_shares` 測試）。
- 共用資料夾的權限由我們自己的程式把關，不是 Apple 的。

### Guest 端（`cm_guest::mounts`）

- `mounts::plan(desired, /proc/self/mountinfo)` 是純函式：比較目前掛載與目標，產生一段 root shell script，什麼都不用做時回 `None`。
  - 會解開 mountinfo 裡的 `\040` 等跳脫字元。
  - 同一掛載點以最上層的掛載為準。
- script 內容：
  - `/mnt/cm` 沒掛就 `mount -t virtiofs cm /mnt/cm`。
  - 每個資料夾：
    - 最多等 2 秒（每 50 ms 檢查一次）讓 `/mnt/cm/<key>` 出現。
    - 補建缺少的上層資料夾：home 以下屬於使用者，其他屬於 root。
    - `mount --bind /mnt/cm/<key> <與 Mac 相同的路徑>`；唯讀時再 `mount -o remount,bind,ro`，失敗就卸載該 bind（fail-closed）。
  - 已掛但唯讀設定不同：直接 remount；要改成唯讀卻失敗時同樣卸載。
  - 同一路徑掛的是別的資料夾：先卸載再掛。
  - 不再需要的：`umount`，忙碌時改 `umount -l`；接著由深到淺刪掉空的掛載點，最多到 home 為止。
  - 對話共用（`sessions_key`）：把 `/mnt/cm/<key>` bind 到 `~/.claude/projects`。
    - 第一次啟用前先以 `runuser` 執行 `find … -exec cp -an -t <共用池>`，把原有對話複製進共用池。
      - 只複製裡面的項目：共用池是 virtio-fs 的分享根目錄，VM 內改不了它本身的時間屬性，`cp -a` 整個資料夾會回 `Operation not permitted`（M2 整合時發現）。
    - 用 `~/.claude/.cm-sessions-migrated` 標記，避免之後開機把已刪除的對話又複製回去。
- 拒絕的情況：
  - 路徑含換行或 NUL、不是正規化的絕對路徑。
  - 目標是 home 本身或其上層、或位於 `/mnt/cm` 底下。較早建立的帳號 Linux home 就是 Mac 的家目錄（`/Users/<名字>`），所以 cm-instance 規劃時先略過會蓋住它的資料夾（Mac 家目錄、`/Users`），記一則警告，其他資料夾照常掛上。
  - 目標重複、key 格式不符。
- 支援含空白與中文的路徑。
- `mounts::apply(client, desired)` 讀取 mountinfo、規劃、以 sudo 執行；每次 VM 就緒時都要重新套用。

### Windows：共用資料夾裡的 git（`cm_instance::shared_git`）

- 問題（2026-11-24 的回報）：Git for Windows 寫進 index 的 inode、擁有者是 0，change time 是建立時間；Linux 經 sshfs 看到的是 FUSE 的 inode、VM 使用者、等於修改時間的 change time。git 依預設比對這些欄位，所以在 Linux 裡每個追蹤中的檔案都被當成「可能改過」，要經 SFTP 整個讀一次再比雜湊。會寫回 index 的 `git status` 只慢第一次，但 Claude Code 與橋接程式用的是不寫回的（`--no-optional-locks`），Windows 上的 git 一動又寫回 Windows 的值，所以每次都重讀。大型專案（例如含 LFS 素材的遊戲專案）因此每段新對話的第一則訊息要等很久（推測：Claude Code 在每段對話開始時取一份 `git status` 快照放進系統提示，第一則訊息等它跑完或逾時；Claude Code 的這部分沒有驗證）。
- 做法：每次開機（`Preparing`，只在 Windows）以 root 執行 `shared_git/install.py`（首次開機裝好 git 之後再跑一次）：寫 `/etc/cm/shared-folders.gitconfig`（`core.checkStat = minimal`、`core.trustCtime = false`），並在 `/etc/gitconfig` 加一段 `[includeIf "gitdir:/mnt/cm-host/"] path = /etc/cm/shared-folders.gitconfig`。之後 Linux 的 git 對共用資料夾裡的儲存庫只比對檔案大小與修改時間的整數秒（SFTP 傳的就是這兩項），不再重讀內容。
- 只寫不同的部分；`/etc/gitconfig` 由 `git config --file … --add` 加入，原有內容不動，已有同一行就不再加；它是連結或不是一般檔案時不動並發警告。Linux 沒有 git 時只寫設定檔（首次佈建裝好 git 後補上）。失敗只發警告，不擋開機。
- 範圍：只有 `/mnt/cm-host/` 底下的儲存庫（含 Claude Code 與協作的 worktree，git 資料夾都在儲存庫裡）；Linux 自己磁碟上的照舊。協作在帳號的 Linux 裡跑的 git 也適用：它自己的 `-c` 只設 `core.hooksPath` 這類，不動這兩項。使用者自己的 `~/.gitconfig` 或儲存庫的 `.git/config` 設了這兩項時以它們為準（system 設定最先讀）。
- 取捨：大小不變、在同一秒內又改過的檔案，git 可能看不出改過（git 對比 index 還新的檔案仍會比對內容）；這是 git 為跨系統共用資料夾提供的設定。
- 驗證：`shared_git/tests.rs` 以真的 git 重現（index 在檔案有別的 inode 與 change time 時寫成，`--no-optional-locks` 的 status 每次都把 40 個檔案全部重讀），裝上之後共用資料夾裡的儲存庫重讀 0 個，Linux 自己磁碟上的仍是 40 個；共用儲存庫的 linked worktree 也讀到這兩項設定。真的 Windows 帳號與大型儲存庫尚未實測。
- 沒處理的：每個檔案仍要一次 SFTP 往返（sshfs 不快取、SFTP 伺服器逐一處理請求），檔案很多的儲存庫第一則訊息仍會慢一些，但不必再讀內容。
- 為什麼 sshfs 不開快取（`cm-guest-bridge` 的 `guest.rs`：`cache=no,dir_cache=no`、`attr_timeout`／`entry_timeout`／`negative_timeout` 都是 0、`direct_io`；從匯入起就這樣，當時的理由沒有留下，以下是現在不開的理由）：同一個資料夾兩邊都在寫，Windows 上的編輯器、Git for Windows、建置，和 Linux 裡的 Claude Code、協作的 git。SFTP 沒有「檔案改了」的通知，快取只能等時間到期（sshfs 預設 20 秒；Mac 的 virtio-fs 是 1 秒，而且內容依修改時間自動失效），期間一邊看到的是另一邊改之前的大小、時間、目錄內容甚至檔案內容：git 會漏看改動，或把舊內容提交進去；剛被另一邊刪掉或建立的鎖檔、worktree 也會看錯。所以寧可慢也不快取（使用者 2026-12-11 確認：不改掛載參數、不改 Windows 端的檔案服務、不把 git 搬到 Windows 上跑）。
- 代價（JAG18CWA、4NBMC1NP）：每次查屬性、開檔、列目錄都是一次經管理通道的 SFTP 往返，Windows 端的伺服器一台 VM 一條連線、一次處理一個請求。檔案多的儲存庫 `git status` 慢；協作以前一次合併要在 Linux 跑 4–5 次 `git worktree list`，每次把所有 worktree 的登記讀一遍，留著兩百多個 worktree 時尤其慢。
- 不改快取語義的提速（2026-12-11）：協作改在這台電腦讀 git 的 worktree 登記（`docs/crew.md`〈git〉），合併、開工、清理不再列出全部 worktree；資料夾已不在的登記在背景清理時讓 git 忘掉，已收掉任務的 worktree 可在專案設定一鍵清掉，清單短了，git 每次要讀的也少了。
- 建議的用法：檔案很多的大儲存庫（例如含大量素材的遊戲專案），只在帳號裡用的話放在帳號 Linux 自己的磁碟（例如家目錄），不經共用資料夾；建置與測試照建置的導向在這台電腦跑（`docs/host-builds.md`），不在 Linux 經 SFTP 讀每個原始檔；同一個儲存庫少同時跑幾個任務、少同時合併幾個；已收掉任務的 worktree 定期清掉。

## 首次佈建需要再確認的事項（給 `cm-instance`）

cloud-init 在執行 `runcmd` 之前就記下「已完成」，首次開機若被中斷，這些步驟就不會補跑。佈建時（經 SSH、可重試）請以冪等方式再確認：

1. 使用者在 gid 20 的群組裡。
2. `cm-sshd-management.service` 與 `cm-guest-bridge.service` 已啟用（舊 seed 才是 vsock 的 socket）。
3. `ssh.service` 已停用，而且 `/run/sshd` 存在。systemd 在 `ssh.service` 停止時會刪掉它的 runtime 資料夾 `/run/sshd`，而管理通道的 sshd 每條新連線都要用到它：首次開機 `runcmd` 停掉 `ssh.service` 時，若管理通道的 sshd 已經在跑，之後的新連線都會在送出招呼語後被斷掉（`ssh claude1` 顯示 `Connection closed by UNKNOWN port 65535`），直到重新開機。所以先寫 `/etc/systemd/system/ssh.service.d/50-cm.conf`（`RuntimeDirectoryPreserve=yes`）並 `daemon-reload`，停用後再 `install -d -m 0755 /run/sshd`。
4. `/boot/grub/grub.cfg` 含 `console=hvc0`；沒有就執行 `update-grub`。
5. `sysctl` 與 timesyncd、resolved 的設定已生效。
6. 執行 `ensure_assets`、`mounts::apply`。

## 資料位置

```
components/linux/<version>/{disk.raw (0444), image.json}
components/linux/current
downloads/<version>.tar.xz.part → <version>.tar.xz（安裝完成後刪除）
instances/<id>/vm/{disk.img (0600), seed.img (0600), uefi-vars.fd, vm.lock, vm.lock.pid, console.log, helper.log}
instances/<id>/vm/{disk.img.pre-qemu, seed.img.pre-qemu}（只在搬移中；開機成功就刪）
instances/<id>/vm/{efi-vars.fd, machine-id.bin}（VZ 時代留下的，QEMU 不用）
instances/<id>/keys/{client_ed25519 (0600), host_ed25519.pub}
```

## 安全重點

- 網路：
  - VM 只有一張接到 socketpair 的網卡，QEMU 的參數沒有 user、tap、vmnet，也沒有編進 slirp。
  - QEMU 在沙箱裡完全不能連網，`e2e` 也檢查它沒有任何 inet socket。
  - guest 關閉 IPv6、DHCP、RA、LLMNR、mDNS，也停用 TCP sshd。
- 登入：
  - SSH 只走 virtio-serial 的管理通道（VM 內只聽 127.0.0.1），只接受預先注入的主機金鑰。
  - 只允許 public key 登入；root 不能登入。
- 共用資料夾：
  - 只把明確授權的資料夾交給 virtio-fs 服務；guest 內的 root 也拿不到其他路徑。
  - Claude Manager 自己的資料夾在共用資料夾裡也對 Linux 隱藏：Mac 由 `cm-virtiofs` 處理（見〈共用資料夾〉）；Windows 由 `cm-guest-bridge` 的 SFTP 伺服器以標準路徑加檔案身分（磁碟區序號＋檔案索引）做同樣的處理，換大小寫或用 8.3 短檔名都繞不過；通往它們的資料夾不能改名、刪除或改屬性。列 `C:\` 這類目錄時，讀不到屬性的項目（例如 `pagefile.sys`）略過，不會讓整個列表失敗。
  - Mac 上不共用會蓋住 Linux 自己資料夾的路徑（`/`、`/usr`、`/mnt/cm` 等，`cm_model::LINUX_RESERVED_PATHS`），因為共用資料夾在 Linux 裡掛在相同的路徑；Windows 的資料夾在 Linux 裡是 `/mnt/cm-host/<磁碟代號>/…`（`C:\` 是 `/mnt/cm-host/c`）。
  - 路徑必須 canonical，開啟時逐段不跟隨 symlink。
- 程序隔離：
  - guest 逃出到 QEMU 也只有繼承的 fd，讀不到使用者檔案。
- 輸入上限：
  - 控制 frame 1 MiB；manifest 與 SHA512SUMS 各 1 MiB。
  - 映像 4 GiB、展開後 64 GiB。
  - OSC 7701 序列 8 KiB、網址 4 KiB；OSC 52 序列約 1.33 MiB、文字 1 MiB；`run` 的輸出各 1 MiB。
- 機密：
  - 主機私鑰只存在 seed（0600）與記憶體中的 `Zeroizing` 值。
  - `SeedKeys`、`NewInstanceKeys`、`GuestAuth` 的 `Debug` 不會印出私鑰。
  - log 不記登入網址、token、終端內容、拷貝的文字。
- fail-closed：
  - 控制通道一斷，helper 就殺掉 QEMU。
  - helper 一消失，daemon 就收到 `Crashed`。
  - 協定錯誤一律中止，不嘗試修復。

## 已知限制

- 移除共用資料夾時，VM 內正在使用它的程序會壞掉。
  - 同一個 key 若改了路徑或唯讀設定，該資料夾內已開啟的檔案也會失效。
- VM 內看到的擁有者一律是 VM 使用者；`chown` 只記在記憶體，節點被核心回收就消失。Mac 端一律是使用者本人。
- 共用資料夾裡的 unix socket 名稱不能超過 103 bytes。
- 目錄 fd 還在快取或被開著時，若在 Mac 上被搬出共用範圍，Linux 仍能存取它，直到 fd 被回收（已知取捨：逐次檢查路徑會拖慢每個操作）。
- Linux 在共用資料夾裡同時開著的檔案與目錄有上限（依 `kern.maxfiles` 而定：491520 時約 11000 個，最少約 2800 個；見〈共用資料夾〉），超過時新的開啟回 `EMFILE`；VM 自己磁碟上的檔案不受影響。
- 以 `O_APPEND` 寫入時，Mac 上若同時有程式寫同一個檔案，可能互相覆蓋（`pwritev` 不會附加，改以寫入前的檔案大小為位移）。
- 硬連結的節點只記最後一個名稱；刪掉該名稱後，其他名稱會先回 `ESTALE`，要等 Linux 重新 LOOKUP。
- helper 被直接 SIGKILL 時 QEMU 不會立刻結束，要等 daemon 的 `--stop-orphan` 或下次啟動；期間它不能連網也碰不到別的檔案。
- Mac 睡眠喚醒、受 TCC 保護的資料夾（文件、桌面、下載）會不會跳出隱私權提示，尚未實測。
- `console.log` 只從第二次開機起才有 virtio console 上的 kernel 訊息（`console=hvc0` 由首次開機的 `update-grub` 加入）；UART 上一直都有。
