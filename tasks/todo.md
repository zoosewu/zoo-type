# ZCT 開發計畫

已完成 M0～M8.3（Windows 版日常可用），細節與檢討見 [archive.md](archive.md)。

## 零散待辦
- [x] x86 DLL：PCMan（32 位元）完全不能用，因為 32 位元 App 只能載入 32 位元的輸入法 DLL；改成一起出 `zoo_type_x86.dll` 並註冊兩邊，install.ps1 註冊後檢查兩邊的 COM 登錄，CI 做 32 位元的 clippy 與測試（2026-12-12，取代 2026-11-13「只出 64 位元」的決定）
- [ ] 待使用者實測：PCMan 能打中文（候選窗位置、送出的字）
- [-] ARM64 DLL：仍不做。安裝檔允許裝在 Windows on ARM（x64compatible），那裡的原生 ARM64 App 會和 PCMan 一樣完全不能用；要支援時需要 ARM64X 或另一份 DLL
- [-] Discord 頻道名稱：組字區顯示按下的字母時，Discord 刪掉組字裡的「, . / ; -」並結束組字；輸入法在結束時換成組好的字回報成功，Discord 畫面卻不跟著改，留下「華vm雪」。可靠的修法是組字區不顯示這些符號鍵（改顯示 ㄝ ㄡ ㄥ ㄤ ㄦ，或 App 規則讓 Discord 顯示注音）；使用者決定先不改（2026-12-03）
- [x] 實測：設定程式本身能用 ZCT 打中文（Slint 輸入法支援）（原 M5 設定程式與候選窗主題）
- [x] 服務程序還沒啟動時，最前面幾個按鍵會漏給 App：DLL 啟動服務程序後在同一次按鍵裡等它就緒（最多 1.5 秒）（原 M8.2：打字回饋修正）
- [x] 設定程式詞庫頁加上英文單字清單（目前可用 Shift+Delete 或直接編輯 dict/english.txt）（原 M8.2：打字回饋修正）
- [x] 手動遊戲模式時 DLL 直接放行、不經 IPC（現在每鍵仍問服務程序，正常 <1ms，服務卡住最多 100ms）（原 M8.2：打字回饋修正）
- [x] tsf_probe 會把快捷鍵切換的結果寫進使用者真正的 `apps.toml` → 改用獨立的資料資料夾（`ZCT_HOME`）
- [x] 升級 chewing 0.14.0-rc.1（2026-11-13）：打錯的注音由 chewing 保留（含聲調）；注音打到一半按 Enter 連同注音送出；一般自訂詞加權 10 → 0（讀檔時轉換）
- [x] 實測「右 Alt + 注音鍵」：TSF 是否把 Alt 組合鍵交給輸入法、放開 Alt 會不會讓 App 選單取得焦點

## M10 Release 與 GitHub Actions（repo：zoo-type；分支 `m10`；初版完成前不發 release）

前置：已完成（M8.3 合併回 main）。按鍵診斷保留（`local/debug-keys` 存在才記錄非字元鍵）

### 0. 新舊版本並存（取代協定向下相容；使用者決定 2026-11-08）
- [x] 每個版本裝在 `Program Files\ZCT\<版本資料夾>\`，根目錄 `current.txt` 記錄目前版本與協定版本
- [x] 連線名稱與單一實例 mutex 帶協定版本：不同協定的服務程序可以同時存在
- [x] 舊版服務程序：協定相同 → 讓位給新版；協定不同 → 唯讀（不存學習、不寫設定、不同步），沒有連線時結束
- [x] `zct-service --protocol` 印出協定版本（安裝程式寫 current.txt 用）
- [x] install-dev.ps1：裝到 `dev-<日期時間>-<commit>`、不強制結束服務程序；舊版整個資料夾刪除或排到重開機刪除
- [x] 實機驗證（2026-11-09）：連續安裝兩次；開著的 VS Code 照常輸入、舊服務程序幾秒內讓位、log 沒有「協定版本不符」、使用中的舊版排到重開機刪除

### 1. 正式安裝程式（Inno Setup，`installer/zoo-type.iss`）
- [x] 安裝位置固定 `{autopf}\ZCT\<版本>`（與開發版相同的根目錄，可互相覆蓋）
- [x] 檔案：zct_tsf.dll、zct-service.exe、zct-settings.exe、dict/*、授權檔、THIRD-PARTY-NOTICES.txt
- [x] 安裝：複製到版本資料夾 → install.ps1 System（regsvr32、current.txt、清除舊版）→ install.ps1 User 以安裝者本人身分（鍵盤清單第一位、登入自動啟動、開始功能表「動物園輸入法 設定」）；不要求關閉程式
- [x] 升級：裝到新的版本資料夾（與 install-dev.ps1 共用 install.ps1），不覆蓋被載入中的檔案
- [x] 解除安裝：uninstall.ps1（結束服務 → regsvr32 /u → 從鍵盤清單移除 → 刪除或排程刪除）；使用者資料保留
- [x] 授權聲明：installer/THIRD-PARTY-NOTICES.txt（libchewing LGPL 靜態連結 → 原始碼公開即符合）
- [x] Slint 授權：設定程式「關於」頁放 AboutSlint（使用者決定 2026-11-13；已有）
- [x] install-dev.ps1 保留給開發用；安裝邏輯共用 scripts/install.ps1、uninstall.ps1
- [x] 免管理員安裝：不可行（實驗 2026-11-13）。TIP 只寫在 HKCU（COM 類別 + CTF\TIP 語言設定檔）時，
  `InstallLayoutOrTip` 回報成功但語言清單沒有它，而且 TSF 會把 HKCU 的語言設定檔當殘留刪掉；HKCU 只是已在 HKLM 登記的 TIP 的個人設定

### 2. CI（`.github/workflows/ci.yml`，push / PR）
- [x] windows-latest：fetch-dict.sh → fmt 檢查 → clippy -D warnings → test → build release
- [x] 快取 cargo（rust-cache）與詞庫資料（以 fetch-dict.sh 內容為 key）

### 3. Release（`.github/workflows/release.yml`，推送 v* 標籤）
- [x] 檢查標籤版本 = Cargo.toml workspace 版本（不一致就失敗）
- [x] 建置 + 測試 → iscc 產生 `zootype-<版本>-windows-x64-setup.exe` → SHA256
- [x] 用 gh CLI 建立 GitHub Release，附上安裝檔與 SHA256，自動產生變更說明
- [x] 未做程式碼簽章：下載時 SmartScreen 會警告（README 說明；之後可考慮簽章）

### 4. macOS（目前開發重點；安裝發佈需要先完成 M6）
- [x] 共用引擎建置入口：`scripts/build-macos.sh`（正式版 / 開發版；建置範圍與限制見 `docs/macos.md`）
- [x] macOS CI：共用引擎、AI 用戶端、模擬器與評測工具的 Clippy、測試與 release 建置
- [x] Release workflow：macOS arm64 / x64 命令列工具與詞庫打包、SHA256；Windows 與 macOS 全部成功後統一發布
- [x] M6 初版：InputMethodKit 前端（Swift）+ cbindgen C ABI 接 zct-core；組字、候選、送字、學習、App 規則與 .app 安裝
- [ ] macOS 桌面驗收：TextEdit / Safari / VS Code / Terminal、候選窗定位、多螢幕與安全輸入
- [ ] macOS 後續功能：多欄／滑鼠選字、設定 GUI、AI、git 同步
- [x] release.yml macOS job：.app 與 install.sh 打包為 .zip，安裝到 ~/Library/Input Methods
- [ ] 簽章 / 公證需要 Apple Developer 帳號（未公證的 pkg 會被 Gatekeeper 擋，需手動允許）

### 5. 自動更新
設計（使用者確認 2026-11-14）：免 UAC 更新 = 安裝時建立 SYSTEM 排程工作 + 安裝檔數位簽章（ed25519）
- [x] 簽章工具 `zct-release`：`keygen`（產生金鑰，私鑰給 GitHub Secrets `ZOO_TYPE_SIGNING_KEY`）、`sign`
  - 簽的內容：`zoo-type-update-v1` + 版號 + 安裝檔 SHA256；`.sig` 檔記版號與簽章（防止拿舊版的合法安裝檔降級）
- [x] release.yml 用私鑰簽安裝檔，上傳 `.sig`
- [x] `zoo-type-updater.exe`（裝在 Program Files，以 SYSTEM 執行）：把待安裝的檔案複製到受保護的資料夾 → 驗證簽章（內建公鑰）
  與版號比目前新 → `/VERYSILENT` 執行安裝檔；任何一步失敗就不安裝
- [x] 安裝程式建立排程工作「動物園輸入法 更新」：SYSTEM 執行 updater，一般使用者可以啟動（SDDL 給 Authenticated Users 執行權）；解除安裝時移除
- [x] 以 SYSTEM 靜默更新時略過安裝程式的「使用者部分」；服務程序啟動時把登入自動啟動改成目前版本的路徑
- [x] 服務程序（只有正式版）：開機後幾分鐘、之後每天查 GitHub Releases latest（不含 pre-release）；
  有新版就下載安裝檔與 `.sig` 到 `%ProgramData%\ZooType\update`
- [x] 輸入法圖示右鍵選單「更新到 vX」（協定加上更新狀態）→ 服務程序啟動排程工作
- [x] 實機驗證（2026-11-14）：本機 0.1.0 → 簽章的 0.1.1-test.1；一般使用者啟動排程工作、不跳 UAC 升級成功；竄改簽章的被拒絕；服務程序修正登入自動啟動、清掉已裝的待安裝檔
- [x] 線上路徑（GitHub 查詢、下載、選單「更新到 vX」）：0.1.1-test.1 → 0.1.1 實機驗證通過（查到新版、下載並驗簽、選單更新不跳 UAC、登入時啟動改到 0.1.1、圖示用固定路徑、inbox 清空）
- [x] 開發版與正式版分開：zct-core 的 `dev` feature（`cargo build-dev`），CLSID、語言設定檔、名稱、資料 / 安裝資料夾、管道、mutex、認證名稱都不同；install.ps1 / uninstall.ps1 加 `-Channel` 並確認程式是同一套
- [x] 開發版不自動更新
- [x] 設定程式「自動檢查更新」開關（預設開）
- [x] `scripts/release.ps1 <版本>`：改版號、commit、打標籤

### 6. 驗證
- [x] 本機產生安裝檔並實際安裝（2026-11-09）：資料夾、current.txt、註冊、鍵盤清單、自動啟動、捷徑、解除安裝登記、舊版排程刪除都正確
- [x] 解除安裝 / 從正式版升級各測一次（升級：自動更新 0.1.0 → 0.1.1；解除安裝 0.1.1：檔案、排程工作、登錄、鍵盤清單都清掉，使用者資料保留。補上：ProgramData 的下載資料夾、TIP 留下的空機碼、使用中的檔案先改名到 .trash，解除安裝後馬上重裝同一版不必重開機）
- [x] 推到 GitHub 後先推一個測試標籤（例如 v0.2.0-rc.1）確認 release 流程

## M9 選取文字加入詞庫、重新選字（規劃）
流程：在 App 選取文字 → 按快捷鍵 → （讀音有多種時）候選窗先列讀音 → 那段文字變成組字區，原本的字都在、每個字已選好 →
照平常的方式改選字、Shift + ← / → 選範圍按 Enter 加詞、Enter 送出取代原文；Esc 放棄時放回原文。

- [x] 讀音：`Readings` 列出一段文字的多種讀音（整詞的各種讀音依頻率 + 切詞組合），服務程序共用系統詞庫的 tsi.csv（第一次用到才載入）
- [x] 最近送出的文字記住讀音（環狀緩衝），重新選字時優先用（最準）
- [x] Session：`reconvert(text, 讀音)` → 依讀音餵按鍵（暫時切成大千鍵盤，不受使用者的鍵盤配置影響），再把每個位置選成原本的字；
      記住原文，Esc 時送出原文；讀音選擇用候選窗（同 Emoji 選擇的模式）
- [x] 快捷鍵 `hotkeys.reconvert`；KeyResult 要求 DLL 讀取選取範圍 → `Request::Reconvert { text }`
- [x] DLL：edit session 讀取選取文字（上限 20 字，只取中文）；在選取範圍上開始組字，組字文字取代選取內容
- [x] 暫時性 context（傳統 Win32 編輯框，TSF 讀不到原有文字）：直接問焦點的 Edit / RichEdit 控制項；其他讀不到的 App 提示「先選取」。剪貼簿退路之後再評估
- [x] 文件、設定程式快捷鍵頁、tsf_probe 實機驗證（完整 TSF 的 RichEdit 與傳統編輯框：取代、Esc、只選中間、讀音選單）
- [x] 使用者實測：一般 App 正常；VS Code 終端機（herdr、Claude Code）不行：終端機的選取只是畫面上的標示，不是可以取代的文字，App 也不提供給輸入法

## M8 T1：背景自動修正同音錯字（規劃）
實際數據（2026-11-08～15）：約 3,500 字、修正 34 次，首選正確率約 99.0%。

- [x] AI 結果只接受讀音和組字區相同的字（不符的字還原成原本的字；全部不符就丟掉）
- [x] 本機模型：LM Studio（lms CLI，E:\Apps\LmStudio）+ Qwen（RTX 4070 Ti SUPER 16GB）
- [x] 評測加上 AI 模式：整份語料逐句送 AI，統計修好幾句、改壞幾句、平均延遲；比較模型與 prompt
- [ ] 門檻：改壞的句子要接近 0（寧可漏修），延遲 < 1 秒，才往下做 T1
- [ ] T1：組字停頓一段時間且達一定字數 → 背景送 AI；建議回來時標示在候選窗，按鍵採用；繼續打字就丟掉舊結果
- [ ] 設定：自動檢查開關、停頓時間（AI 頁）；依 App 停用；送往非本機端點時標示
- [ ] 文件

### 評測紀錄
- 2026-11-15 qwen3.5-9b-uncensored-hauhaucs-aggressive（LM Studio）：預設 prompt 99.42% → 98.92%（修好 3、改壞 9、失敗 10，平均 2.2 秒）；保守 prompt 99.21%（修好 5、改壞 8，2.2 秒）。常把「在」改成「再」、「你」改成「妳」→ 不可用
- 2026-11-15 qwen/qwen3.5-4b（官方）+ 保守 prompt + 不改代名詞：99.42% → 99.64%（修好 3、改壞 0、失敗 5）✅ 準確度達標。延遲 2.36 秒是遊戲占用顯卡時量的，待重測
- reasoning_effort=none 在 LM Studio 有效（不加：思考 551 tokens、17.6 秒）

## M8 T0：內建語言模型重新排序（規劃，2026-11-15）
做法：包住 chewing 的轉換引擎（`ConversionEngine` 是公開介面），chewing 產生前幾名候選句，
T0 用自己訓練的字 n-gram 語言模型重新打分、選最通順的當首選。純查表，每次按鍵 < 1 ms，不需要 GPU 或 LM Studio。
語料：中文維基百科（CC BY-SA，轉台灣正體）+ 本機 LLM 針對易錯同音字生成的句子。模型隨安裝程式發布，標示來源。

- [ ] 語料：下載維基 dump（不進 repo，放 `.corpus/`），抽出內文、OpenCC 轉台灣正體、切句，保留一份做評測不參與訓練
- [x] `zct-train`：字 3～4-gram 計數 + 平滑（Kneser-Ney 或 stupid backoff）+ 修剪，輸出幾 MB 的二進位模型
- [x] zct-core：模型載入（mmap 或一次讀入）、句子打分；包住 ChewingEngine 的 ConversionEngine 重新排序 n-best
- [ ] 評測：擴大評測語料（維基保留集 + 現有 111 句 + 口語句子）；首選正確率要高於現在、任何一類都不能變差才啟用
- [ ] LLM 補強：用 qwen3.5-4b 針對在/再、交/教、的/得/地… 生成口語句子，加進訓練語料
- [ ] 設定開關（預設開，評測通過後）、文件、授權標示（CC BY-SA 來源）

### T0 評測紀錄
- 維基第 1 份（1.13 億字）4-gram，114 MB。自寫 111 句 / 維基保留 1,000 句：不用 T0 99.42% / 95.39%；權重 0.3：99.06% / 96.99%；0.6：98.92% / 97.25%
- 異體字合併（臺＝台、賬＝帳…）前，自寫語料會被改成臺、宣佈、賬單 → 合併後改善
- 口語仍變差（再／在、訂、繳、祝）→ LLM 補強：qwen3.5-4b 生成 720 組 × 15 句（約 1 萬句），權重 10
- 加門檻（T0 要明顯更好才推翻 chewing 首選）：權重 1.0、門檻 0.5 → 自寫 99.42%（不變）、維基 500 句 96.06% → 97.83%
- 模型格式 v2：32 位元指紋 + 量化分數（5 bytes / 筆）

## 之後
- M6 macOS 前端（使用者決定延後）
- M8 AI（T0 → T1 → T2）、選字準確率評測

## 0.1.5 英文輸入與選字方式（規格確認 2026-11-18）

### 已在 0.1.4（另含設定「關於」的手動檢查更新）
- [x] ~~打字中 Backspace 一次退一個按鍵；完成後的英文單字整個刪~~（記反了，2026-11-21 改正）
- [x] 以空白判斷輸入完成：還沒按空白的字（注音、英文單字）Backspace 整個刪；完成的字 Backspace / Delete 一次一個字元

### A. 組字區顯示按鍵字母＋打字視窗（設定可開關，套用所有輸入）
- [x] 打字中組字區顯示原始按鍵字母（`我 lov`），完成後中文換成字、英文留字母（設定「組字區顯示按鍵字母」，預設關）
- [x] 沒開「額外候選區」：旁邊只跳注音（ㄒㄟ），完成後消失
- [x] 開「額外候選區」（設定「打字時列出可能的字」）：小視窗是注音＋這個注音各聲調常用的字（tsi.csv 統計）
- [x] Windows（候選窗畫成一列純文字）與 macOS（FFI display_only、面板 notice 列）；只顯示的頁面用 highlight = usize::MAX 表示，不改 IPC 格式、不升協定

### B. 英文判斷：中文優先／英文優先（取代 `mixed.auto_english` 開關，舊設定轉換）
- [x] 中文優先：現在的規則（單字表內、組不成注音才變英文）
- [x] 英文優先：組不成注音就轉英文 —— 結構不可能（`lo`）與沒有這個字（ㄍㄧˇ）都算；不在單字表的字也直接輸出
- [x] 自動轉出的英文只影響這個單字，輸入法維持中文模式；整體中英切換仍是 Shift
- [x] 英文狀態下 `, . / ; -` 與 `3 4 6 7` 直接輸出字元本身（使用者決定 2026-11-18）；空白結束這個單字
- [x] 大千「重打韻母取代」在英文優先下會變成轉英文（使用者已知）

### C. 選字方式（進階，兩個選項，預設維持現況）
- [x] 選字對象：前選（游標前面的詞，Windows）／後選（游標後面的詞，macOS）—— `今天天氣|很好` 前選「天氣」、後選「很好」
- [x] 選完游標：往後跳（Windows，現況）／不動（macOS）／往前跳（移到選好的詞前面）
- [x] 邊界：前選在最前面選第一個字開始的詞、後選在最後選最後一個字；6 種組合、Esc 還原游標都有測試
- [x] 操作習慣（自訂／Windows／macOS）：選 Windows（前選＋移到詞後面）或 macOS（後選＋不動）時兩項灰階顯示固定值，自己的設定保留，切回自訂就恢復（使用者要求 2026-11-18）

### D. 設定簡化（使用者決定 2026-11-19：除了移掉「自訂」以外照建議）
- [x] 「英文單字判斷」一個選項：關／中文優先／英文優先（`mixed.english`；舊 `auto_english = false` 轉成關）
- [x] 「打字時顯示」一個選項：注音／字母＋注音小視窗／字母＋注音與常用字（`mixed.typing`，取代 show_keys、typing_candidates；未發布過，不轉換）
- [x] 全螢幕偵測合成一個開關（`detect.fullscreen`；舊兩個欄位轉換：任一關掉就關）
- [x] 操作習慣選 Windows／macOS 時隱藏「選字對象」「選字後游標」（不再灰階顯示）
- [x] 少用的設定收進預設收合的「進階」：主要／次要符號、按住上限、切回 App 時、輸出繁簡、依常用程度排序、全螢幕偵測（目錄欄位 `advanced`，Windows 與 macOS 共用）

### 共通
- [x] macOS self-test 改成檢查每個欄位都在某一頁、讀得到值（不寫死欄位數）
- [ ] 每項先寫測試表格；做完裝開發版實測

## 接入 zoo-release v1（2026-11-28 使用者確認：簽章過渡期兩種都發；下一版 0.1.11）

規範：https://github.com/zoosewu/zoo-release（ADOPTION / RELEASE / UPDATE / UI / LICENSING）

### A. 發布流程
- [x] 之後的 commit 用慣例式提交（`feat(...)`、`fix(...)`…，說明用中文）；`release.ps1` 的版號 commit 改成 `chore(release): vX.Y.Z`
- [x] `release.yml`：保留 Windows / macOS 的建置、測試、打包，上傳 `release-*` artifact；發布改用 `zoo-release/.github/workflows/release.yml@v1`
      （移除自己的 Release、sha256、說明；`platforms`：windows-x86_64 / darwin-aarch64 / darwin-x86_64）
- [x] 版本以 tag 為準：建置時把 tag 的版號寫進 Cargo.toml（取代「tag 與 Cargo.toml 一致」檢查）
- [x] Release 說明的固定文字（Windows / macOS 安裝方式、ngram.bin）移到 `.github/release-notes.md`
- [x] 簽章：新增不含版號的更新檔（`zoo-type-windows-x64-setup.exe`、`zoo-type-macos-arm64.zip`、`zoo-type-macos-x64.zip`）由 zoo-release 用共用金鑰簽、寫進 latest.json；
      含版號的檔名＋舊格式 `.sig`（`ZOO_TYPE_SIGNING_KEY`）照發給已安裝的 0.1.x，過幾版後移除
- [x] 測試：`publish: false` 推 `v0.0.0-test.1`，確認草稿後刪掉草稿與 tag，再移除 `publish: false`（2026-11-28 完成：四個建置與 release job 都成功）
- [ ] 使用者：在 zoo-type repo 設定 `ZOO_SIGNING_KEY`、`ZOO_SIGNING_PASSWORD`

### B. 更新機制與 UI
- [x] `zct_host::update` 改用 `zoo-update`：讀 `releases/latest/download/latest.json`（不再用 GitHub API）、minisign 驗證＋sha256、只接受本 repo 的下載網址、不降版
- [x] 狀態存 `local/update-state.json`（last_check / latest / skipped）；`auto_check` 沿用設定檔 `[update] auto_check`
- [x] 時機：啟動 1 分鐘後（距上次成功檢查不到 24 小時就沿用結果）、每 24 小時、手動不受限；自動檢查失敗不顯示
- [x] 提示：主版或次版較新 → 輸入法選單顯示「有新版本 vX」，點了開啟設定的「關於」頁；只有修補版較新 → 只在「關於」頁顯示
- [x] Windows 安裝檔 updater（SYSTEM 排程工作）改用 zoo-update 驗證；共用金鑰也簽其他專案，另外確認安裝檔版本資訊的產品名稱與版號（installer 加上 VersionInfo）
- [x] 「關於」頁（Windows Slint、macOS）：名稱＋版本＋［檢查更新］、一句話介紹、狀態列（檢查中…／已是最新版（上次檢查：今天 14:31）／有新版本 vX［版本說明］［更新］／正在下載 vX N%［取消］／無法檢查更新［重試］）、自動檢查更新開關、版本說明 · 原始碼 · 回報問題 · 授權 AGPL-3.0、作者的其他專案（apex-code API，讀取失敗整區不顯示）
- [x] 用詞照 UI.md 第 3 節（選單與設定頁的現有文字一併改）

### C. 授權（已是 AGPL-3.0-only）
- [x] README「授權」段落加上商業授權說明
- [x] `CONTRIBUTING.md`（貢獻授權）、`.github/pull_request_template.md`（同意勾選行）、`.github/workflows/contributor-license.yml`
- [ ] 使用者：repo 分支保護把 `contributor-license / agreement` 設為必要檢查
- [x] 回報：libchewing 與詞庫是 LGPL-2.1-or-later（不是 GPL／AGPL，但閉源商業版要允許替換函式庫）

### D. CLAUDE.md 加入 zoo-release 段落（原文照貼）
- [x] 完成

### E. 回報

## macOS 待驗證（Windows 先改、CI 編譯通過；等使用者到 macOS 實測時一起看）
- [ ] zoo-release 更新：選單「檢查更新」「有新版本 vX」開啟設定的「關於」頁；「關於」頁的狀態列與按鈕（版本說明／更新／取消／重試／手動下載）、連結、作者的其他專案（apex-code API 上線後）
- [ ] zoo-release 版面圖對齊：「關於」頁名稱＋版本（次要文字）、「檢查更新」靠右；狀態列的上次檢查時間是次要文字、下載時顯示進度條＋百分比；「自動檢查更新」在狀態列下方（頁首不再有說明文字）；其他專案在分隔線下方、兩欄卡片、點整張卡片開啟；卡片下方的可執行平台、標題旁的「查看全部」
- [ ] 從 0.1.11 自動更新到下一版：latest.json、共用金鑰簽章、取消下載
- [ ] App 名稱改成「Zoo Type」：輸入法選單、設定視窗標題與側欄、「關於」頁、選單列「Zoo Type 設定…」顯示 Zoo Type（Info.plist 的 ZooTypeAppName）；輸入方式清單仍是「動物園輸入法」；.app 檔名仍是「動物園輸入法.app」，從舊版自動更新照常成功
- [x] 不用 sudo 執行 install.sh 註冊成功（0.1.7，11/27 實測）
- [ ] 壓縮包的「安裝.command」雙擊能否通過 Gatekeeper
- [ ] 選單更新項目：檢查更新中… → 下載更新 N% → 更新到 vX → 正在安裝 vX…（`zct_menu_items` 改簽名）
- [ ] 打字時的注音小視窗（FFI `display_only`，面板 notice 列）
- [ ] 設定視窗：「▸ 進階」收合、操作習慣非自訂時隱藏選字對象與選字後游標、儲存後收合的值不被改掉
- [ ] 英文優先、打字時顯示三種模式、舊設定（auto_english、legacy_fullscreen）轉換
- [ ] 共用主機層（第 1 步）：設定變更後換 session、組字提示列快捷鍵（由共用層寫 apps.toml）、切回 App 沿用中英、AI 修正、提示文字改成「中／A」「動／动」「遊戲模式：開／關」
- [ ] 共用主機層（第 2 步）：存檔、備份、自動與手動同步、更新前凍結／失敗回復、搬移資料位置都改走共用層；同步狀態多了日期
- [ ] 共用主機層（第 3 步）：更新改由共用層查詢、下載（固定檔名 local/update/update.zip）、驗證與排程；設定畫面的狀態文字、立即檢查、安裝流程
- [ ] 共用主機層（第 4 步）：不在輸入狀態的判斷改由共用規則（安全輸入、全螢幕遊戲、App 規則 detect = false）
- [ ] 共用主機層（第 5 步）：設定視窗一般頁的分區標題（輸入／候選字／中英混打）、說明文字改成與 Windows 相同、數字欄位範圍、右 Option 的用詞
- [ ] 候選窗排版改用共用層（與 Windows 相同）：直式、橫式、多欄（其他欄淡色、欄間不留空）、組字列多了「N 字」、注音小視窗、滑鼠點選、面板位置、提示泡泡時間
- [ ] 輸入法選單照共用清單：更新到 vX／中文模式／簡體輸出／遊戲模式／設定…／重新啟動（重新開啟引擎並重讀設定，取代「重新載入設定」）
- [ ] 設定視窗：快捷鍵逐項說明、外觀／同步／AI 的標題與說明改成和 Windows 相同、文字欄位的空白提示
- [ ] App 規則編輯：選項文字改成和 Windows 相同（沿用全域、保留中英狀態、自動偵測），遊戲模式沒設定就是「關」，空白提示

## 共用主機層：平台只負責 UI 與 IO（規劃 2026-11-20，待使用者確認）

現況：Windows 的 `zct-service/conn.rs` 與 macOS 的 `zct-ffi` + Swift 各自實作同一套「主機」邏輯，已經出現分歧
（例：切換提示 Windows 是「中／A／動／动／遊戲模式／一般模式」，macOS 是「中文／英文／繁體／簡體／遊戲模式：開／關」；
終端機清單 Windows 在 Rust、macOS 在 Swift；Windows 同步自己一套迴圈，macOS 用 SyncWorker）。

新 crate `zct-host`（zct-service 與 zct-ffi 共用，依賴 core / ai / preferences / update）：

### 1. HostSession（一個輸入 context）
- [x] 狀態提示文字（中英、全半形、繁簡、遊戲模式、組字提示列）統一一套
- [x] AI 請求：背景執行、結果信箱、按鍵後丟棄舊結果、失敗與「沒有錯字」提示
- [x] 設定變更後在沒有組字時換 session（設定版本號），沿用中英等狀態
- [x] 遊戲模式全域切換
- [x] 組字提示列：App 規則 > 終端機清單（兩平台合併）> 全域；快捷鍵寫回 apps.toml
- [x] 切回 App 沿用中英（依程序記住）
- [x] Windows conn.rs 只剩 IPC 轉送與候選窗指令；FFI 只剩 C ABI 轉換；Swift 刪掉對應邏輯

### 2. HostRuntime（每個程序一個）
- [x] 資料目錄探索與舊資料搬移、建立預設設定、開啟引擎（含自訂英文單字）
- [x] 設定檔監看與重新載入（取代 service/settings.rs；macOS 改成同一套，不再每個 session 讀檔）
- [x] 存檔、備份、同步排程（Windows 改用共用 SyncWorker）
- [x] 凍結／恢復（更新、還原、搬移資料）

### 3. 更新
- [x] 共用：查 GitHub 最新版、挑平台與架構對應的檔案、限制大小下載、簽章與版本驗證、自動檢查排程
- [x] 平台只留安裝（Windows 執行安裝程式、macOS 替換 .app）

### 4. 不在輸入狀態的偵測
- [x] 判斷規則放共用層（安全輸入、全螢幕、沒有游標、沒有文字 context），平台只收集訊號

### 5. 設定畫面
- [x] 分區標題、說明文字、進階、鎖定都放進共用目錄（唯一來源）
- [x] Windows「一般」頁改由目錄產生（目前手寫對應，新設定要兩邊各寫一次）

### 共通
- [ ] 每一步：先把現有 conn.rs / FFI 測試搬到 zct-host，行為不變再刪舊碼；Windows 實測、macOS 靠 CI 並記入待驗證

## UI 共用：平台只負責畫（規劃 2026-11-22，待使用者確認）

現況：候選窗的排版（直式、橫式、多欄、只顯示的一列、★、選擇框、滑鼠點擊範圍）、彈出位置（下面放不下改到上面、不超出螢幕）、
提示泡泡 0.8 秒、組字提示列固定位置、輸入法選單、設定的快捷鍵／外觀／同步／AI／App 規則頁，兩邊各寫一份。

### A. 候選窗排版（最大、最容易不一致）
- [x] 共用排版：輸入候選頁、外觀設定、平台量好的文字寬高 → 輸出要畫的東西（框、選擇框、文字與位置）、視窗大小、滑鼠點擊範圍
- [x] 共用彈出位置：游標位置、視窗大小、螢幕範圍 → 視窗位置（下面放不下改到上面、左右不超出）
- [x] Windows Direct2D 與 macOS AppKit 只照結果畫；間距、圓角、數字大小比例等常數只留一份

### B. 組字提示列與提示泡泡
- [x] 組字提示列的位置：組字開始時固定，組字結束才跟著游標；App 剛回報不出位置時沿用舊位置（共用）
- [x] 提示泡泡顯示多久（共用）

### C. 輸入法選單
- [x] 共用選單內容（項目、文字、勾選、能不能按）：中英、繁簡、遊戲模式、設定、重新載入、更新到 vX；兩邊用詞統一

### D. 設定的其他頁
- [x] Windows 的快捷鍵、外觀、同步、AI 頁改由設定目錄產生（和一般頁一樣），拿掉手寫的對應
- [x] App 規則頁的編輯表單改由設定目錄（app_fields）產生
