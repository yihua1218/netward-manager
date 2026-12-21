# SSH 中心

登入後開啟「SSH 中心」或 `/center`。這是每個帳號獨立的 SQLite 版本庫。「資產清單」保留原始盤點與授權紀錄。舊的 YAML 指令 `netward apply` 和設定頁的資產預覽仍是分開的工作流程，兩者都不會發布到 SSH 中心。

## 整理和發布

1. 按「匯入設定」，選現有資產或讀取一個 SSH config。來源可填 `mac-config`、`t14-office` 等短名稱。多檔案請用不同來源逐次加入。檔案原文留在瀏覽器。只把要管理的主機欄位加入草稿，請勿貼入金鑰內容。
2. 用別名、位址、帳號、跳板或來源找主機。匯入器保留每一個明確的 Host 區塊和行號，支援多個別名、簡單全域值與 Host *。同名區塊分開待檢查，沒有把分散在不同區塊的設定合成生效值。Include、Match、其他萬用字元、引號、動態指令及多把累加的 IdentityFile 無法完整還原。請核對警告及來源，必要時手動補齊。重新加入來源、行號、別名和連線內容都相同的項目會略過，改動過的項目另列。
3. 篩選「重複與衝突」，比較後改名、編輯或封存。相同 HostName 的不同埠可保留不同別名。封存後仍保留資料，可從「已封存」解封。已封存項目不進入 SSH 設定。盤點的來源、別名和連線欄位都吻合且只有一筆時才顯示最近成功／失敗。失敗晚於成功或超過 90 天未成功會提醒檢查，未驗證不推定為失效。
4. 儲存草稿。比較並發布前確認差異及完整內容。發布只新增版本，所有使用同帳號的同步端都會取得相同設定。其他人或另一個視窗更新後，舊版提交會被拒絕，請先保留本機變更再重讀。回復時載入歷史版本並重新發布，客戶端再拉取。選用的 PostgreSQL 鏡像包含版本，不含裝置回報。

## 背景自動同步

在「SSH 中心 → 背景自動同步 → 配對裝置」輸入裝置名稱。配對碼限用一次，10 分鐘有效。用戶端取得 90 天有效的專用憑證，只能拉取這個帳號最新發布的有效主機與回報自身狀態。配對資料不進 PostgreSQL 鏡像。只有明確按「比較並發布」並確認後才會影響配對端。所有配對裝置使用同一份設定。

以下命令以 macOS、Linux 的私有目錄為例。請用你信任的 HTTPS 站點。HTTP 只接受 127.0.0.1 或 [::1] 本機開發位置。切勿將配對碼寫入指令、日誌、聊天或腳本。

```sh
netward auto --directory ~/.netward/laptop pair --server https://netward.example.org
netward auto --directory ~/.netward/laptop start
netward auto --directory ~/.netward/laptop status
```

在 pair 互動提示中貼上配對碼。若要使用下述備援選路，先核對端點、主機金鑰及 helper，配對命令末尾再加 `--allow-routing`。否則收到包含備援的版本時會保留舊版並回報原因。配對目錄需為空目錄，Unix 權限為 0700。Windows 請使用只有本人可讀寫的私人目錄。隱藏的 .device.json 含憑證，不要分享、提交或放到雲端同步目錄。

第一次寫入後，先在隔離設定副本核對優先順序和主機名稱。正式接入需要自行確認在 OpenSSH 主設定加入單一引用，不能把整個目錄當成設定。

```sshconfig
Include ~/.netward/laptop/netward.conf
```

之後仍使用 `ssh hostname`。只有 netward.conf 是目前生效的片段，netward.previous 是前一版。備援時 ssh -G 也會執行 TCP 檢查。

- `start` 啟動獨立背景程序，預設每 60 秒檢查一次，可加 `--interval 30` 改成 30 秒。斷線保留本機片段，復線後自動取得最新發布版。狀態頁每 5 秒讀取回報，超過 3 分鐘無回報會提示。
- `stop` 要求本機程序結束，不會刪除設定或撤銷憑證。等待 `status` 顯示 stopped 後，可用 `once` 單次同步或 `start` 重新啟動。同一目錄有鎖，不能同時運行兩個程序。
- `watch` 供前景或程序管理工具使用。沒有安裝登入啟動項。重開機後需要再執行 start，或在使用者自己的登入項目設定執行 `netward auto --directory 絕對目錄 start`。背景同步不需要 Web 保持開啟。
- 本機檔案被手動修改或移除會暫停覆寫。請另存手動內容並比對。可將已核對的上次同步內容放回，或撤銷後改用新目錄重新配對，確認新引用。若伺服器版本倒退也會停止套用。
- 網頁撤銷只停止後續授權，不刪除已下載內容。若憑證到期或撤銷，程序下次檢查收到拒絕即退出。需要再同步時請重新配對。裝置回報代表本機片段狀態，不代表已登入遠端主機。
- 用 `cargo build --locked && python3 scripts/auto-smoke.py` 在隔離目錄測試雙客戶端、草稿、發布、離線復線、手動變更和撤銷。另加 `--demo` 會複製已建置的 frontend/dist 到獨立臨時目錄，提供一次性體驗頁入口及兩個每 8 秒檢查的本機程序。請在 5 分鐘內用同一台電腦開啟 Welcome 連結，勿分享。Ctrl+C 停止體驗，臨時目錄保留在系統暫存區。體驗版請勿匯入正式資料。

## 手動同步

客戶端需有 Netward 和 OpenSSH。以下為範例，請替換網址、信箱及裝置名。使用自己信任的 HTTPS 站點。每次命令寄發一封信，從信件複製未開啟的完整登入連結到 CLI 提示，互動式輸入隱藏。沒有 --email 時使用既有未消耗的連結。勿將連結寫入參數、腳本、日誌或共用剪貼簿。

```sh
netward center --server https://netward.example.org --email me@example.org search station
netward center --server https://netward.example.org --email me@example.org edit station --port 2222
netward center --server https://netward.example.org --email me@example.org sync --client laptop --directory ~/.ssh/netward
```

搜尋和編輯使用最新草稿，請到 Web 核對及發布。sync 預設顯示差異，核對後在同一命令加 `--revision 2 --apply`，將 2 換成已確認的發布版本。若版本已改變會停止。指定只供 Netward 使用的私人目錄，請勿同時執行兩個寫入。Windows PowerShell 建議用 `--directory "$HOME/.ssh/netward"`。

只更新該目錄的 netward.conf，舊檔必須有 Netward 標頭。更新時保留前一版 netward.previous。請勿手改這兩個檔案。回報只代表客戶端聲明已寫入，不保證 OpenSSH 載入成功。離線時沿用已寫入版本。沒有背景推送或自動修改個人主檔。

首次接入先檢查現有 Host、Match、Include 及全域值的優先順序。在主設定檔的適當位置使用單一明確路徑，避免包含備份。

```sshconfig
Include ~/.ssh/netward/netward.conf
```

請先在隔離副本核對 `ssh -G -F /path/to/test-config station`。日常仍用 `ssh station`。私鑰和 known_hosts 保留在當地，跨平台有差異的 IdentityFile 可留空，另用本機設定。使用 Dropbear 的 OpenWrt 用戶端未驗證相容，不要直接套用。

## 選路原型

將同一台設備的 LAN IP 填入 HostName、Tailscale IP 填入備援，兩者要能共用 SSH 主機金鑰、帳號和埠。事先透過可信管道核對並為別名配置 known_hosts。選用此功能的同步端須加 `--allow-routing`，並確保可信 PATH 內可找到 netward，OpenSSH 支援 Match originalhost exec。含跳板的項目只能用單一路徑。

每次解析該別名時，包括 ssh -G，會由客戶端向已指定主 IP 和埠進行一次最長 700 ms 的 TCP 檢查。成功就選主 IP，否則選備援。核對 HostKeyAlias 和 StrictHostKeyChecking 的生效值。若主 IP 上有其他設備接受 TCP，主機金鑰不符應停止。這項檢查不驗證對端身分，不保證備援可達，也不修改 OS 路由。缺少 helper 也可能落到備援。請勿將不宜從外部網路嘗試的內網端點設成自動選路。

## 重跑合成驗收

- `cargo test --locked` 驗版本、租戶、回報、原生 ssh -G 搭配合成 helper 及 loopback TCP。
- `node --test frontend/catalog.test.mjs` 使用 Node 24 以上驗匯入和衝突。
- `scripts/center-test.sh` 需先完成 frontend 的 npm ci，並讓 Node 可載入 playwright 模組，安裝 Chrome。測試僅在暫存的 loopback 服務、記憶體 SQLite、測試信箱與兩個暫存目錄運作。可設 NETWARD_CENTER_SCREENSHOT 指定合成頁面截圖輸出位置。
- `scripts/postgres-restore-drill.sh` 使用本機臨時 socket-only PostgreSQL 驗證鏡像。

## 合成驗收畫面

在隔離的 Chrome 中匯入兩筆 station，依 IP 找出其中一筆並封存。另一筆改成 192.0.2.9，儲存 v1、確認差異後發布 v2。alpha、beta 是同一台測試機上的兩個臨時目錄。兩個 CLI 都拉取 v2，設定內容逐位元一致。接著由 CLI 把埠改成 2222，再用新的瀏覽器工作階段確認 v3 是草稿，兩端回報仍為 v2。

![SSH 中心的合成驗收畫面](ssh-center-example.png)
