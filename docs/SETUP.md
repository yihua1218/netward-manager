# 本機與服務配置

1. 複製 .env.example 為 .env 並依環境填寫，不提交 .env 或憑證。
2. 使用 Node 24 執行 npm --prefix frontend ci、npm --prefix frontend run build，再執行 cargo build --locked。
3. 用 cargo run --locked -- server --bind 127.0.0.1:4173 啟動，本機入口為 http://127.0.0.1:4173。非 loopback 部署需使用 HTTPS，PUBLIC_URL 填實際瀏覽器來源。API 僅支援同源。
4. 必須配置 SMTP 才能登入。連結最長 15 分鐘且一次性，伺服器核發最長八小時的 HttpOnly/SameSite session。登出會銷毀伺服器 session。SMTP 不可用時不會把連結印到日誌。ADMIN_EMAIL 指定管理員，角色從可信 principal 判斷。
5. 探查依 [授權主機盤點](INVENTORY-PROBING.md) 配置獨立 SSH 授權，預設不執行。助理只回傳本機固定指引，不向外部服務傳送問題、帳號或私人盤點，不存聊天內容。

PostgreSQL 是維運鏡像，不是完整災難復原備份。只配置 Netward 專用資料庫。每次鏡像以單一交易替換受管表，不包括 session、登入憑證、聊天原文、私鑰或原始 VPN 設定。舊 VPN 資料會在 SQLite 首次升級及 PostgreSQL 首次鏡像時清除。升級前另以維運程序盤點與隔離外部備份、SQLite 複本、WAL、歷史日誌及儲存層副本，應用程式不會接觸這些外部資料。

可用 scripts/postgres-restore-drill.sh 在新建、socket-only 的合成 PostgreSQL 測試叢集驗證鏡像與選定欄位還原。它不是正式還原指令。
