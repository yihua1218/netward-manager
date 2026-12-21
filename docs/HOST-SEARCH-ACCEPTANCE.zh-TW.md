# 全域 Host 搜尋候選與驗收

候選分支為 `yihua1218/netward-host-search`，基線為 `yihua1218/netward-remediation` 的 `c4adf35`。

## 操作候選

用瀏覽器開啟 [本機合成候選](http://127.0.0.1:4197/__host-search-demo)。它使用暫時帳號和記憶體 SQLite，重啟即重設資料。頂部「搜尋 Host」或 Cmd/Ctrl+K 都能開啟搜尋。輸入 `station` 比較同名端點，輸入 `studio builder` 搜尋標籤與使用者的交集。方向鍵移動，Enter 編輯，Shift+Enter 勾選，Esc 關閉目前對話框。

選兩筆後開啟「合併預覽」。網站的預覽列出所選原紀錄及將建立的設定，確認才封存原紀錄。桌面沿用本機合併規則，封存同名且連線設定完全相同的重複項目，並為連線設定不同的項目保留獨立的別名。搜尋結果也能封存與還原。桌面操作使用目前的本機草稿，按「儲存草稿」才會儲存。網站連線欄位變更會建立新紀錄並封存原紀錄，保留原端點的盤點證據。

本機網站候選可用下列指令重啟。測試服務僅監聽 loopback，API 白名單排除探查及連線流程。

```sh
(cd frontend && npm ci && npm run build)
NETWARD_HOST_SEARCH_PREVIEW=1 cargo test --locked host_search_browser -- --ignored --nocapture
```

## 驗收證據

證據位於 `target/host-search-acceptance/`，含網站和桌面的搜尋結果、合併預覽與驗收表。

- Chrome 使用實際 Rust API 與記憶體 SQLite，驗證跨頁入口、搜尋欄位、鍵盤、查詢與焦點保留、單筆編輯、多選合併、封存取消與還原。
- macOS Electron 使用真實 IPC 與暫存 profile，驗證同樣操作及草稿儲存、重新載入。測試替代系統加密層。
- Rust 一般測試共 33 項通過，預設略過 4 項。Host 搜尋瀏覽器驗收和既有 SSH 中心瀏覽器／CLI 回歸另行執行，均通過。前端建置與 4 項目錄測試通過。
- 所有新增流程使用合成資料。正式登入、裝置同步與 Windows Electron 不在本次實測範圍。

以已安裝的 Playwright、Chrome 與專案 Electron 重跑驗收。將 Playwright 的安裝目錄放在 Node 的套件搜尋路徑。

```sh
NETWARD_HOST_SEARCH_OUTPUT=output/playwright cargo test --locked host_search_browser -- --ignored --nocapture
(cd desktop && npm ci)
(cd frontend && npm exec vite build -- --base=./ --outDir ../desktop/ui --emptyOutDir)
NETWARD_HOST_SEARCH_OUTPUT=output/playwright node scripts/host-search-browser.cjs desktop
```

驗收證據已封存至 `/Volumes/Expansion/M1-Archive/Projects/TestEvidence/orca/workspaces/netward-manager/netward-host-search/target/host-search-acceptance.tar`。SHA-256 為 `10f03f98b558f3f7f4485cbff3993f09733849af589553227a8fad8b62732467`。封存後已解開逐檔比對，Disk_Usage 索引標記為 `verified_copy`，本機證據保留供候選審閱。
