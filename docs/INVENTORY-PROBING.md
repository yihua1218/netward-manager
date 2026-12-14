# 授權主機盤點與網路觀測

## 操作員本機 CLI

在持有既有 OpenSSH 設定的操作員機器上，從 Netward 專案根目錄執行：

```sh
cargo run --locked -- workstation --local
cargo run --locked -- --json workstation --ssh server --ssh build
cargo run --locked -- --json workstation --local --ssh server
cargo run --locked -- --json workstation --windows-ssh T14_ALIAS
```

每個 `--ssh ALIAS` 都是一次獨立選取，也可以單獨使用 `--local`。別名依本機 OpenSSH 規則解析。直接填入的名稱也可能依 OpenSSH 規則成為主機名，因此只傳入已逐一核准的入口。CLI 依次觀測選取的目標，JSON 為陣列。同一 HostName 的不同別名和連接埠保有各自的結果。完成全部必要觀測時退出碼為 0。遇到部分失敗仍會先輸出各站結果，退出碼為 1。既有 Web 維運流程見下節。

OpenSSH 使用操作員本機的設定及驗證方式，包括本機 SSH agent、金鑰與互動提示。私鑰留在原位，由 OpenSSH 正常使用。連線前使用 `ssh -G` 解析設定，包括既有設定中的 `Include` 與 `Match`，所以應使用自己信任的設定檔及其本機輔助程式。CLI 要求已受信任的 known_hosts 資料，禁用 DNS 主機金鑰信任、localhost 免驗例外、自動更新主機金鑰、外部 known-hosts 指令、SSH 共用連線、GSSAPI 認證委派及 agent、X11、埠與 tunnel 轉送。若生效設定需要 ProxyJump 或 ProxyCommand，該站回報 `proxy_unsupported` 並跳過。主機名稱 canonicalization 關閉，直接入口應使用有效的 HostName。

本機用 `/bin/sh` 執行，Unix SSH 採集用新 session 執行固定的 `sh -s`。輸出記下採集起迄 UTC、SSH alias 及解析的端點／埠／帳號、觀測到的主機名與執行帳號。SSH 的 `execution: ok` 表示 CLI 收到固定採集程式的完整回應。各節獨立記錄狀態，`empty` 是成功取得的空路由表，`missing`、`unsupported`、`invalid_output`、`error`、`denied` 和 `unavailable` 表示不同的證據缺口。每筆預設路由保留 `is_default`、閘道、介面、scope、table 與 metric 等可觀測欄位。macOS 的 IPv6 閘道 zone 與 on-link 值可分別查看。每個 SSH session 的採集含驗證時間上限為 120 秒，直接連線階段的 OpenSSH timeout 為 5 秒。

Linux／OpenWrt 目標需提供支援 address 和雙棧路由表的 `ip`，macOS 目標需提供 `ifconfig` 與 `netstat`。共用解析器讀取觀測到的路由表，部分平台或工具版本可能回報不支援或輸出格式錯誤。Windows 支援範圍為從 Unix 發起的 SSH 目標，需有 Windows PowerShell、NetTCPIP 與 NetAdapter 模組。

`--windows-ssh T14_ALIAS` 使用操作員已授權的實際 SSH 別名，直接進入 Windows 採集。一般 `--ssh` 要先取得明確的 Windows `uname -s` 識別，無法辨識時可選明確的平台入口。Windows 端採用固定的 `powershell.exe -NoLogo -NoProfile -NonInteractive -EncodedCommand`，腳本先確認是 Windows 再執行唯讀查詢。Windows 入口沿用同一套 SSH known_hosts、禁止 proxy 及轉送規則。

Windows 介面與位址由 `Get-NetIPInterface`、`Get-NetIPAddress` 採集。雙棧路由使用 `Get-NetRoute -PolicyStore ActiveStore`，採集目前帳號與預設網路區隔可見的資料。每筆路由使用 index 與位址族對照介面，保留 `NextHop`、index、已有的 zone、`metric`（路由 metric）及可查到的 `interface_metric`。各筆預設路由各自保留。索引數與 `Get-NetAdapter` 的可見及含隱藏網卡數獨立呈現。隱藏網卡數取兩次查詢的差額，僅在兩筆成功且數字相容時提供。各節查詢分別回報空、權限拒絕、失敗或不支援。沒有 Windows 本機發起端或 Web 入口。

Linux／OpenWrt 以多行 `ip address` 保留全部介面，並用 `ip -o address show` 的相同介面、位址族及本機位址補齊可唯一確認的位址資料。點對點連線的本機位址和 peer prefix 各自保留。IPv6 `anycast` 以原有型別及路由表保留，預設路由統計排除 anycast。

主機名稱先讀 `hostname`，若命令不存在、失敗或輸出空白，改讀 `uname -n`。兩者都是唯讀查詢。

macOS 以 `netstat -rn -f inet` 及 `netstat -rn -f inet6` 採集，保留旗標、link-layer gateway 和可解析的到期秒數。`route_view` 記錄命令、採集程序可見範圍和互斥的資料列分類。旗標 `L` 是 link-layer 項目，`W` 是 cloned route，兩者都有時單獨歸類。只有 `H` 而無 `L` 或 `W` 的列保留為 host route。系統全量一律標為 `unverified`。在此範圍內成功採集與解析仍可退出 0，操作員需要系統層對照時應在原生終端另查。

輸出若有無法解析的列，CLI 以 `excluded_rows` 顯示原因及筆數。有可用資料時狀態為 `partial`，整節無可用資料時為 `invalid_output`。路由表的欄位標題、家族標題與空白列屬於表格排版。作業系統未提供給採集程序的資料列沒有可量測的解析排除數，應查 `route_view.system_wide_completeness`。

### CLI 驗證

- 本機 macOS 透過 CLI 實測 JSON 和文字輸出，介面、IPv4 與 IPv6 路由三節均成功，兩種位址族皆保有多筆預設路由。
- 離線 OpenSSH fixture 經 `ssh -G` 驗證同 HostName 不同埠的解析、拒絕 proxy 設定和 SSH 安全選項。Linux／OpenWrt 與 macOS 的解析 fixture 涵蓋單節失敗、空表、缺失、格式錯誤、multipath、scoped default 和 on-link gateway。
- Windows fixture 驗證 Unicode、index 與位址族關聯、不同 metric、同名介面、多預設、網卡數和部分失敗。PowerShell 合成命令驗證框架與狀態輸出。T14 的 14 個 IP 介面索引、85／43 路由和 2／1 筆預設是先前原生命令的參考值，操作員應以當下同窗口數字對照。這次 CLI 尚未在 T14 實機驗收。
- 真機 SSH 驗收由已獲授權的操作員執行 `--ssh server --ssh build`，逐站核對 `execution`、`endpoint.port`、執行帳號及三個網路分節。協調者已完成 `c19233b65` 的兩站對照，本次複查使用本機與合成資料。

### 路由完整性複查

- macOS 在同一 Orca 終端，shell 直接執行原生 `netstat -rn` 為 IPv4 37、IPv6 86。由 Netward 或 Python 啟動原生工具均為 18／81。shell 視圖有 19 筆 IPv4 `W` 列（17 筆同時有 `L`）與 5 筆 IPv6 `L`、`W` 列，採集程序視圖兩族皆無 `W` 列。清空環境變數、調整標準輸入和標準錯誤、由 shell 直接啟動子 shell 都做過對照。改用 `-ranW` 可使原生 shell 增列，但 Python 子程序的視圖仍是 18／81。採集程序同份輸出逐列對照為 18／18 和 81／81，沒有解析排除。差異發生在原生程式回傳資料的範圍，具體由哪一項 macOS 權限機制決定尚未確認。
- 協調者已驗證 DIR-2660 介面 23 個、IPv4 52／52、IPv6 55／55（含 12 筆 anycast）。其 `hostname` 退出 127 而 `uname -n` 成功，新增的 hostname fallback 已以合成命令測試，實機整合由協調者複查。

## 操作入口

1. 登入同源的 Netward UI。在「資產清單 → SSH 主機」用「新增主機」或由管理員在「設定」匯入已整理的 SSH 清單。每個別名、帳號、端點、連接埠、跳板和來源都保留為獨立設定。候選只表示同來源同連線設定，或可能同一設備，不會自動合併。
2. 在伺服器端為要探查的資料列明確建立授權。可從 /api/networks 回傳的 hosts[].id 取得 ID。未列入授權，或端點與連線欄位不符，服務不發出 SSH 請求。
3. 在「資產清單」勾選 1–100 筆有效資料列，再按「探查登入」。這不是網段掃描。進度分完整、部分及未能驗證。伺服器不會把盤點的 Key 路徑或任意 SSH 選項當作執行權限。
4. 到「網路」展開個別主機。先看可達證據及登入，再看每項嘗試時間、最後有效時間、來源、介面與 IPv4/IPv6 路由。失敗的整類觀測保留上次有效資料。多筆 scoped default 各自列出，不猜測「勝出」閘道，不以全域 lookup 取代路由表。PlantUML 使用同樣的觀測模型。

## 維運預先授權

NETWARD_PROBE_PROFILES 指向唯讀的 JSON 陣列。下列端點是文件保留位址，請勿直接用它探查。

    [
      {
        "owner": "operator@example.invalid",
        "entry_id": "1a0ccf41-4cbb-429f-a142-2bf966ae728a",
        "endpoint": "2001:db8::10",
        "user": "observer",
        "port": 22,
        "alias": "station-10",
        "identity_file": "/etc/netward-probe/keys/station-10",
        "known_hosts": "/etc/netward-probe/known_hosts",
        "proxy_jump": null,
        "audit_keys": false,
        "import_config": false
      }
    ]

NETWARD_PROBE_SSH_CONFIG 是唯讀絕對路徑，直接連時可指向空檔。有跳板時，proxy_jump 必須與盤點相符，填寫最多三個逗號分隔的明確別名。SSH 專用設定檔只允許明確 Host 區塊。每個跳板必須有自己的 HostName、User、IdentityFile、UserKnownHostsFile，及 GlobalKnownHostsFile /dev/null、StrictHostKeyChecking yes、IdentitiesOnly yes、BatchMode yes。不支援此檔案裡的 Include、Match、ProxyCommand 或萬用 Host。設定與金鑰不得參照服務帳號的 ~/.ssh。以唯讀掛載提供給獨立的最低權限服務帳號，並離線核對主機金鑰。探查不轉送 agent、X11、埠或 SSH 診斷原文。

audit_keys 預設關閉。只盤點指定遠端帳號當前的 authorized_keys 文字，保留 OpenSSH SHA-256 指紋及撤銷，不評估動態授權指令、SSH server 政策或公鑰是否真的能登入。import_config 預設關閉，開啟後才能明確匯入該主機的 ~/.ssh/config。只保存安全解析結果與文件狀態，不保存全文。兩項授權互不相依。

## 平台與資料的界線

| 平台 | 支援 | 未知或限制 |
| --- | --- | --- |
| Linux／OpenWrt | ip address、IPv4 與 IPv6 路由表，保留 family、介面、scope、route table、metric。eth0@ifN 對照 eth0。OpenWrt 另觀測 lease、neighbor 與可用的 bridge FDB/VLAN。 | 缺工具或權限會保留歷史結果。未以流量驗證路由。DHCPv6 未具可讀來源不表示零。 |
| macOS | ifconfig -a 與兩張 netstat -rn family 表。admin UP 和 link status 分列，缺 link 狀態是未知。保留實體與 utun 各自的 IPv6 scoped default。 | 型態可含介面名稱線索。沒有實機或自訂輸出驗證。 |
| Windows | 可記錄已授權 SSH 回應，並嘗試辨識 Windows。 | Windows 介面及路由解析不支援，不寫空快照。 |

OpenVPN 只回傳設定存在、mode、已知 protocol、介面類型、整數 port 和可精確對應的 systemd 服務狀態。OpenWrt UCI 只驗存在，不讀內容。內嵌憑證、多行金鑰、遠端端點、push 和進程命令列不回傳。服務 active 不是隧道、對端或路由可用，無法確認的欄位為 unknown。

資料代表指定時間、指定帳號及平台可取得的觀測。相同私網 CIDR 不表示同一網段，未能驗證連線不表示主機離線。
