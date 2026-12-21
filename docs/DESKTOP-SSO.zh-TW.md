# Netward 桌面版與共用登入

## 操作入口

- 正式站 https://netward.yihua.app/ 透過系統瀏覽器登入。在共用 Auth 選擇 Passkey，完成本人驗證並確認 Netward Manager。共用 Auth 也可提供核准信箱驗證。網站使用各帳號獨立的資料，並不會自動讀取個人 SSH 設定。
- macOS Apple Silicon 版開啟 Netward.app。Windows x64 版先解開完整 ZIP，在解壓目錄執行 Netward.exe。這是測試版本，Mac 使用本機 ad hoc 簽名，無 Apple 公證，Windows 未做程式碼簽署。請先比對 SHA256SUMS，勿停用系統安全保護。
- 桌面版有獨立離線草稿和歷史。按「儲存草稿」時使用 Electron safeStorage 透過作業系統加密，系統可能要求金鑰圈權限。只在程式中修改尚未儲存的內容，關閉時可能遺失。網頁的隔離草稿、桌面草稿、正式站版本互相獨立。桌面草稿不會自動上傳。
- 「開啟網站登入」使用預設瀏覽器。要接收正式發布版，在網站建立配對碼，回桌面「裝置同步」貼上一次性碼。App 開著才會檢查更新，每分鐘一次。只寫入使用者家目錄下 .netward/desktop/netward.conf 與上一版，不修改原有 SSH config。需先確認內容和順序再手動 Include。支援靜態端點與簡單跳板，含自動備援或進階跳板的設定請改用支援該設定的 CLI 客戶端。請避免同時讓兩個程序管理同一目錄。
- 正式站停用本機 Email magic link。舊版 netward center 命令仍需獨立 magic link 站點。正式站請由瀏覽器編輯與發布，搭配 netward auto 配對。

## AI 整理（0.3.0）

在自己的私人終端執行以下指令。由 bunker 執行 Netward 的同一位使用者輸入設定。

```sh
ssh -t bunker 'python3 ~/.local/share/netward/configure-openai.py'
```

輸入自己的 Netward SSO 登入信箱，模型與網址預設為 `gpt-4.1-mini` 和 `https://api.openai.com/v1/chat/completions`。接受預設值各按一次 Enter。最後在隱藏輸入提示貼上專用 API Key。請勿把 Key 放進聊天、命令列、版本庫或桌面 App。自訂 Endpoint 將收到該 Key，只能使用可信任服務的專用憑證。程式只呼叫 Chat Completions POST，依此配置專案權限並確認模型可用。未驗證實際供應商帳戶或費用。

設定工具以 0700 目錄及 0600 明文檔案 `~/.config/netward/openai.json` 保存，請限制該服務帳號與磁碟備份的存取。每次請求重讀，換 Key 可重跑同一指令，無須重啟。移走檔案即可停用，請另在平台撤銷舊 Key。僅 SSO 正式模式且信箱符合時啟用，Web 選單顯示模型表示設定可讀，實際選擇並合併成功才能確認模型可用。

在 [正式 SSH 中心](https://netward.yihua.app/center) 登入，開啟「AI 自動整理」。Web 直接使用。桌面版請先儲存未完成的草稿再退出舊版，開啟 0.3.0。每台電腦各自在網站點「建立 AI 配對碼」，10 分鐘內到桌面版「AI 自動整理」貼上，點「配對 AI」。系統加密保存獨立裝置憑證，有效 90 天。網站可依前八碼「撤銷 AI」。換 Key 不會撤銷裝置。此授權與 SSH 同步分離，不會同步設定或開啟 SSH 權限。

1. 點「AI 自動整理」，可先展開匿名候選確認內容。依不分大小寫的同名群組整理整個工作區，搜尋列不會限制範圍。
2. 可選本機優先第一筆，或按「AI 選擇並合併」。後端限制每 10 秒一筆、每次最多 64 組共 256 個候選，收到無效答案時保留工作區。實際呼叫可能產生費用。
3. AI 僅能選擇已存在的候選 ID。送出的模型內容只有欄位相等關係、匿名序號及次數。未傳 SSH 原文、實際地址、帳號、Alias、身分檔路徑或金鑰。模型無法驗證主機身分或可達性。連線欄位相同的項目只留一筆，其他封存。不同設定保留，次要入口自動加 -alt2 等後綴。匯入未涵蓋的 LocalForward、HostKeyAlias、BindAddress 等語意無法參與比對。
4. 可按「還原合併前工作區」或從歷史載入舊版。AI 不會發布、改主檔或發出 SSH 連線。只有正式站的明確發布動作會讓配對端接收新設定。

## 部署與交接

正式站使用 bunker VM 使用者層級 netward.service。PUBLIC_URL 固定為 https://netward.yihua.app ，NETWARD_YIHUA_SSO=true。Netward 專屬 OIDC client_id 為 netward，僅註冊 https://netward.yihua.app/api/auth/callback 。使用授權碼、PKCE S256、瀏覽器綁定的一次性 state 與 nonce，驗證 ID token、UserInfo subject 與已驗證信箱。新登入建立對應的 subject 綁定。共用 Auth 的一般用戶端不保證回傳特定驗證方法，因此不能據此宣稱強制 Passkey。

入口 Netward 專屬 Host/SNI 規則限制 Cloudflare 來源，使用專屬 TLS 信任及 X-Netward-Edge。憑證和密鑰只留在受限設定，不提交。origin 憑證於 2027-12-19 到期，需提前輪替並同步更新入口信任。保留其他規則時只移除 NETWARD 標註區塊即可撤下入口。修改 HAProxy 前後應檢查現行版本、差異、設定驗證與 HTTP 回應，避免還原整份舊檔蓋掉他人更新。核對共用 Auth 登入時不要把 URL 的授權碼、cookie 或 token 存進報告。

## 建置與測試

從根目錄執行，需 Node 24 以上。桌面套件不應包含 data、.env、SSH 主檔或任何使用者資料。

```sh
(cd frontend && npm ci && npx tsc -b && npx vite build --base ./ --outDir ../desktop/ui --emptyOutDir)
(cd desktop && npm ci && npm run package)
codesign --force --deep --sign - target/desktop/Netward-darwin-arm64/Netward.app
codesign --verify --deep --strict target/desktop/Netward-darwin-arm64/Netward.app
node --test frontend/catalog.test.mjs
node scripts/desktop-smoke.cjs target/desktop/Netward-darwin-arm64/Netward.app/Contents/MacOS/Netward
```

桌面 smoke 需可載入 playwright，使用暫存使用者目錄與攔截的合成 API 回應，不使用個人金鑰。Windows 實機與作業系統加密權限、真實模型、個人 Passkey 及回跳需分別驗收。
