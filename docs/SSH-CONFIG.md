# SSH 設定的來源與操作

[SSH 中心操作指南](SSH-CENTER.zh-TW.md) 提供 /center 集中管理、重複檢查、發布、netward auto 配對及背景同步、netward center 手動同步，以及原生 SSH 選路原型。

## Web

「設定 → SSH 設定」預覽和下載只從登入租戶的有效 SQLite 資料列產生。Web 服務不讀取服務帳號現有 SSH 設定作比較基線，不能套用、備份或還原共用設定。舊端點回應 410。

下載只含經驗證的 Host、HostName、User、Port、IdentityFile 與 ProxyJump，不回放來源中的任意指令。重疊別名（含不分大小寫）及無法安全呈現的設定會明示省略。瀏覽器可提交已移除敏感資訊的文字基線，用 SHA-256 指定預覽版本並回傳 unified diff。基線不保存。若資料已變更，需重新讀取預覽。

在「資產清單」合併會依明確選定的連線欄位建立新項，並保存原項、來源、探查歷史及關聯。新項不沿用原項的授權、別名或探查成功狀態。復原時可封存新項並解封所需原項。既有匯入孤兒資料封存保留，不猜測父資料。

### 匯入支援的範圍

採明確檔案列表，不自動展開 Include。將已確認的獨立清單路徑填入 NETWARD_INITIAL_SSH_CONFIG_PATHS（逗號分隔）。每個檔案接受具體多別名 Host、Host * 預設、前置全域值與 Key=Value。保留前值優先，裸 Host 使用別名當 endpoint。Include、Match、其他通配或排除 Host、ProxyCommand 及 canonicalization 不會被求值。維運可先建立明確的靜態清單再匯入。跨檔重覆的別名拒絕，避免猜優先序。

同來源重匯使用原 source/host ID，在單一交易更新。缺檔、讀取失敗和未授權分開回報，舊觀測不因失敗被刪除。匯入不等於授權探查，仍需獨立 profile。

## CLI

本機 CLI 由專案 inventory/netward.yaml 產生設定，與 Web SQLite 不同。以 netward --repo ./repo diff --target ./isolated-baseline 比較指定基線。檔案不存在才視為空基線。用 config preview 或 apply --dry-run 檢查 YAML。CLI 的本機寫入沿用指定目標流程，Web 無法觸發它。
