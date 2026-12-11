# Netward Manager 修正與合成驗收

範圍為 Orca 隔離工作樹 `/Users/yihua/orca/workspaces/netward-manager/netward-remediation`，分支 `yihua1218/netward-remediation`，前輪審查基線 `5f76b7caa876421587342b0103a54dff5b8b4652`。未切換或修改原 main，未接觸實機、正式 SSH 設定、正式資料庫、設備、帳號、服務或部署，未推送。本文的地址、帳號、觀測及郵件皆為合成資料。

## 逐項對照

| 項目 | 修正與驗證 | 未驗或邊界 |
| --- | --- | --- |
| P0 身分、角色、租戶、CORS | 同源、預設私有路由。角色從已驗證 session 的信箱與服務設定判定，Web 不接受 email 作為 principal。客人僅有明列入口，summary 不讀租戶資料，init 僅管理員。助理改本機固定指引，沒有外送、聊天原文儲存或帶對話的評分。測試含客人、待驗信箱、雙租戶、一般／管理員、登入及登出。 | 外部反向代理及實際 HTTPS 未驗。 |
| P0 登入憑證生命週期 | Magic link SHA-256 摘要、15 分鐘、寫入交易中一次性消耗，取用後才建立使用者。8 小時同源 Cookie，HttpOnly、SameSite，非 loopback 部署必須 HTTPS。登出銷毀 session。用測試郵箱驗投遞、版本與回應最小化，用 SQLite 併發測一次性、過期及舊 token 清除。 | SMTP 真實傳送及 TLS relay 未驗。 |
| P0 共用 SSH 設定 | Web 備份、列舉、套用及還原淘汰，舊端點回應 410。預覽不讀共用 HOME，不輸出原始指令，只允許明確欄位。Web 寫檔的備份失敗、版本競態及位元還原不適用。 | 本機 CLI 是獨立來源；未對正式設定寫入或還原。 |
| P0 探查權限與 VPN 資料 | 只使用明確選取且逐筆授權的 owner、UUID、端點、使用者、埠與跳板。獨立配置及金鑰、固定腳本、嚴格 host key、清空執行環境、停用 agent／轉送。VPN 遠端最小輸出，入庫解析 fail-closed。合成 Shell fixture 驗多行佔位符、端點、檔名及 UCI 原文不外傳。SQLite 舊欄移除，PostgreSQL 合成鏡像驗舊欄與憑證／原文排除。 | 既有外部副本、日誌、儲存層影像、實際跳板和真實設備未驗。 |
| P1 部分探查與失敗保留 | 顯示可達證據、登入、網路、VPN、OpenWrt 及選擇性的 keys，分成功、確認空、未知、不支援、被拒或錯誤。成功才交易式替換，失敗留下有效結果及時間。HTTP 工作流合成驗授權掃描、拒絕、寫入失敗回滾、部分成功，瀏覽器驗歷史標示。 | 未用真機驗工具、權限、取樣時差與品牌差異。 |
| P1 重匯、孤兒 | 重匯使用持久 source ID、交易更新及實際落地筆數。缺檔和讀取失敗分開。保留且封存無可信父項的舊資料。測試同來源重匯、欄位存在、部分匯入失敗回滾及孤兒升級。 | 舊資料若無可證的父項需要人工對照。沒有自動刪除從來源消失的歷史項目。 |
| P1 去重與合併 | 連線候選含來源、endpoint、帳號、埠、金鑰、跳板，另標可能同設備而非合併承諾。保留選擇的完整連線欄位，新代表列保留原資料及關聯，原項可解封且保留探查歷史。合成測不同埠不合併、IPv6、所選各欄與歷史。 | 新代表列需重新授權與探查。設備線索不能證明同一實機。 |
| P1 SSH 匯入、來源、真 diff | 明確 SSH 清單、具體多 alias、裸 alias、全域與 Host * 的前值優先、Key=Value。未解析 Include/Match 等則拒絕該交易，明確清單是替代入口。Web 用 SQLite 與使用者提供的基線做帶版本統一差異。本機 CLI 用 YAML 與指定本機目標。fixtures 測新增、移除、不變及不支援語意。 | 不自動展開 Include、Match、一般萬用或動態設定。需由維運準備清單。 |
| P1 authorized_keys／VPN | Key audit 明確 opt-in，解析含引號的 options，以 OpenSSH SHA-256 紀錄指紋；成功快照才標撤銷，保留重授權後的撤銷事件。VPN 列設定存在及精確服務狀態，隧道／對端／路由未知。fixtures 驗多筆、撤銷、格式錯誤及 inactive/active。 | 不驗動態授權政策、真實金鑰、真機 VPN 流量或隧道。 |
| P2 拓樸及平台 | 表、Web/PlantUML 拓樸由同一觀測模型及版本產生，不以匯入來源或固定 /24 推測網段，不跨站合併相同 CIDR。權限內報表只顯示有效主機。Linux/OpenWrt 合成驗文字路由、/25、eth0@ifN、兩個 IPv4 default、IPv6 有路由無 default、main/local。macOS 合成驗多個 scoped IPv6 default、admin UP 與未知 link 分列。OpenWrt DHCPv4/v6 fixture 保留來源，使用路由器 ID 與 MAC 觀測標記，不報唯一設備數。 | Windows 只嘗試辨識登入平台，介面與路由明示不支援。未驗實機、跨平台歷史格式、OpenWrt 可選來源完整性或實際轉發。 |
| 依賴與 CI | Node 24 LTS、Cargo locked、SQLx 0.8.6、Axios 1.22.0、serde_yaml_ng 0.10.0。舊 YAML 和範例做 round trip。CI 加入合成測試、PostgreSQL 還原演練及容器 smoke。 | 沒有遠端執行 CI。 npm audit 仍報非本次定向項目。 |

## 執行證據

- `cargo fmt --check`、`cargo build --release --locked`、`cargo test --locked` 均通過。單元及契約測試 13 個通過。另有 1 個需 PostgreSQL 的測試預設略過，下項獨立通過。
- `scripts/postgres-restore-drill.sh`。PostgreSQL 14.23，隔離 socket-only 叢集。驗合成舊欄清除、排除 session／憑證／原文、範例 VPN 重新鏡像刪除，並將一組 IPv6 scoped route 還原至第二個空 SQLite。不是完整災害復原演練。
- Node v24.24.0、`npm ci`、`npm run build` 通過，Vite 有 bundle 大小警告。npm audit 全部套件 1 moderate、4 high，僅 production 依賴 1 moderate，歸於 i18next，本次未全面更新。
- Mac 本機以 locked release 合成啟動 HTTP smoke 通過，包括 SPA、公開 about、guest 空 summary、inventory/networks/probe-status 需登入。CLI 合成基線驗證真 diff。Chromium 全新工作階段直接開啟 fragment 連結登入，驗網路頁、歷史／未知 link／兩筆 IPv6 scoped default、表與拓樸的相同快照版本，及登出後私人 UI 消失。
- 容器 smoke 未驗。此工作環境無 /var/run/docker.sock 連線，未啟動或更動其他服務。由可用的 Docker 環境執行 `docker build -t netward-smoke:local .`，再執行 `scripts/container-smoke.sh netward-smoke:local`。相同檢查已接入 CI。

操作請參閱 [授權主機盤點](INVENTORY-PROBING.md)、[SSH 設定](SSH-CONFIG.md) 與 [環境設定](SETUP.md)。工作站真機覆蓋率、SMTP 真實投遞、容器、正式部署及正式還原不在已通過範圍。
