# 授權主機盤點與網路觀測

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
