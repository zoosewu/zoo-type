# Zoo Type

大千排列的繁體注音輸入法，Rust 核心。支援 Windows 10 / 11（64 位元，64 位元與 32 位元的 App 都能用）；macOS 15 以上已有初版 InputMethodKit 前端。

> **使用前請先知道**
>
> - 這是作者為自己客製化的輸入法，很多行為照作者的打字習慣設計，不一定適合每個人。
> - 會頻繁改版，按鍵行為可能隨版本改變。
> - 需要不同的行為，歡迎 fork 後自己調整（依 [授權](#授權) 的條款）。

## 安裝

到 [Releases](https://github.com/zoosewu/zoo-type/releases) 下載 `zoo-type-<版本>-windows-x64-setup.exe` 執行（需要系統管理員權限）。

安裝檔沒有程式碼簽章，Windows 可能顯示「Windows 已保護您的電腦」：按「其他資訊」→「仍要執行」。可以用同一頁的 `.sha256` 檔核對下載的檔案。

同一個 Release 也提供 macOS 15 以上 Apple Silicon / Intel 的輸入法 `.zip` 與 SHA256。
解壓後雙擊「安裝.command」（或執行 `sh install.sh`），再到系統設定的鍵盤輸入方式加入「動物園輸入法」。安裝、設定與發布簽章說明見 [macOS 說明](docs/macos.md)。

- 需求：[docs/requirements.md](docs/requirements.md)
- 架構：[docs/architecture.md](docs/architecture.md)
- 技術查證：[docs/research.md](docs/research.md)
- 設定檔：[docs/config.md](docs/config.md)

## 設定

右鍵點工作列右下角的輸入法圖示（中 / 英）→ 設定…：一般、快捷鍵、外觀（即時預覽）、App 規則、詞庫、學習統計與備份還原。
也可以直接編輯設定檔，見 [docs/config.md](docs/config.md)。

## 使用方式

| 操作 | 按鍵 |
|------|------|
| 切換中 / 英 | 單按 Shift（組字中切換不會送出，英文、數字直接加進組字區：第 Shift 6 Shift 章） |
| 切換標點全形 / 半形 | Shift + 空白鍵 |
| 切換繁體 / 簡體 | 預設不綁定，見 [設定檔](docs/config.md) |
| 開關遊戲模式 | Ctrl + Shift + F12 |
| 組字提示列（看不到組字時，例如 VS Code 終端機裡的 Claude Code） | Ctrl + Shift + F11：只切換目前的 App，會記住 |
| Caps Lock | 只影響英文大小寫，不切換中英（中文模式照常打注音） |
| 數字鍵盤 | 半形數字；組字中會加進組字區；候選窗開啟時可選字 |
| 開啟候選窗 | 組字後按 ↓（游標前移可選其他位置的字）。在按鍵、注音、英文、符號上列出可以換成的樣子：5 → ㄓ、之、５；／ → ↗、↙；｜ → ↑、↓、↕ |
| 改成按鍵或注音 | 打字後按 ↑：隻 → 5 → ㄓ → 隻（游標前移可換其他位置的字）；剛好也是注音的英文一樣可以換：url → 交 → ㄐㄧㄠ |
| 移動選擇框 / 換欄 | ↑ ↓ / ← →（按 ← → 會展開成多欄，所有候選一次看到） |
| 組字區移動游標 | ← → 一次跳過一個詞或英文單字，Ctrl + ← / → 一次移一個字；Backspace / Delete 一次刪一個字（中文字或英文字母） |
| 選字 | Enter（選擇框）或數字鍵 |
| 設為優先（以後都排第一） | 候選窗中 Shift + Enter |
| 忘記學習紀錄 | 候選窗中 Shift + Delete |
| 加詞 | 組字區 Shift + ← / → 選範圍，再按 Enter |
| 重新選字 | 在 App 選取已經送出的中文，按 Ctrl + Shift + /：那段文字回到組字區，可以改選字或加詞，Enter 取代原文、Esc 放棄（讀音有多種時先選讀音）。終端機不支援 |
| 自訂縮寫 | 設定程式詞庫頁加詞時讀音填英文字母（例如 tw → 台灣）；打 tw 再按空白就換成詞。縮寫剛好是注音（例如 su）時照常打注音，詞附在候選窗；英文模式只在組字中換 |
| Emoji | 候選窗中按 Tab；或打出關鍵字再按 Ctrl + Shift + ; |
| 輸出注音 | 候選窗中按 Tab，選最後的注音選項 |
| 輸入法圖示 | 工作列右下角「中 / 英」：左鍵切換、右鍵開設定、遊戲模式、重新啟動 |
| 中英混打 | 中文優先：在句首或空白之後打英文單字再按空白（例如 hello），英文會留在組字區，Enter 整句送出。英文優先：組不成注音、或音節打到一半接符號或大寫字母，就轉成英文（lo → love、my_name、myName），符號照打（google.com、it's），空白結束這個單字，` 再按符號鍵打出全形符號（hello`, → hello，）；組字區只有英文時按空白直接送出（瀏覽器網址列的 gg 搜尋也能用）；注音不必照順序（us3 → 你） |
| 英文單字學習 | 組字區用 Shift 打的英文，送出後會記住，下次打完按空白就是英文；游標停在英文單字上按 Shift + Delete 取消；在設定程式的詞庫頁加入、封鎖或移除（讀音留空） |
| AI 修正錯字 | 組字中按 Ctrl + Shift + '，修正結果出現在候選窗，Enter 採用（需在設定 → AI 啟用） |
| 送出 | Enter |
| 取消 | Esc；還沒按空白的注音按 Backspace 整個刪掉；還沒按空白的英文單字刪到上一個符號為止（`google.com` → `google.`），`, . / ; -` 前面要是 3 個字母以上的英文單字或自己加入的單字才停下，打錯的注音（`f;e`）整段刪掉 |

### 標點符號（中文模式）

數字、字母和 `, . / ; -` 不按 Shift 時是注音，所以符號照鍵帽分兩層打。經過 `` ` `` 的一律是全形；其他符號跟著目前的全形／半形（Shift + 空白鍵切換）：

| 按鍵 | 全形（預設） | 半形 |
|------|------|------|
| `` ` `` 再按 , / . / ' / ; / 1 | ， / 。 / 、 / ； / １ | 同左 |
| `` ` `` 再按 Shift + / | ？ | 同左 |
| Shift + , / . / / | ＜ / ＞ / ？ | < / > / ? |
| Shift + ; / ' | ： / ＂ | : / " |
| [ / ] | ［ / ］ | [ / ] |
| Shift + 1–0、- = [ ] | 全形版（！＠＃…＿＋｛｝） | 半形版 |

- 習慣打程式或英文的人可以切成半形：Shift 打的符號和英文鍵盤一樣，要中文標點時加 `` ` ``
- `` ` `` 再按 ]：前面有還沒關上的括號時打出對應的關括號（「你好 → 「你好」），沒有時是 ］
- 組字區裡的符號按 ↓：列出同一類的符號換掉它（］ → 」』）】…、， → 、 , ﹐…）
- `` ` `` 連按兩下打出 ｀；也可以設定成按住右 Alt + 鍵
- 想要 Shift + , 出「，」：設定程式「一般 → 次要符號」選「`` ` `` 或 右 Alt + Shift + 鍵」
- 符號選單（…、※、希臘字母）改成快捷鍵，預設不綁定
- 細節見 [docs/config.md](docs/config.md#符號鍵)

## 開發

macOS 請使用 [macOS 建置說明](docs/macos.md) 與 `sh scripts/build-macos.sh --check`。
會建置 InputMethodKit `.app`、共用引擎與工具，並執行 Swift / Rust 橋接自我測試。

```sh
sh scripts/fetch-dict.sh          # 下載 libchewing 詞庫到 assets/dict
cargo test                        # 執行測試
cargo run -p zct-core --release --example sim -- "wu0 fu4" "<enter>"   # 模擬打字
```

### 開發版與正式版

開發版「動物園輸入法 開發版」是另一套獨立的輸入法，和正式版同時安裝也互不影響：鍵盤清單裡各有一個項目、
資料各自存在 `%APPDATA%\ZooType` 與 `%APPDATA%\ZooType-dev`，開發版壞了照樣用正式版打字。

```powershell
cargo build-dev                   # 建置開發版（target/dev）
scripts/install-dev.ps1           # 以系統管理員身分安裝到 Program Files\ZooType-dev
scripts/uninstall-dev.ps1         # 移除開發版（資料保留）
```

第一次安裝開發版後，工作列可能把它的圖示顯示成「繁體」（explorer 快取了讀不到圖示的結果），重新啟動 explorer 或重新登入就會顯示「動」加 DEV 標籤。

正式版用 `scripts/build-installer.ps1` 產生安裝程式。

## 授權

本專案以 [AGPL-3.0](LICENSE) 授權。如需以 AGPL-3.0 以外的條款使用（例如閉源的商業產品），可另外取得商業授權，請透過 [GitHub Issues](https://github.com/zoosewu/zoo-type/issues) 聯絡。

下列第三方元件與資料依其各自的授權。

第三方元件：
- [libchewing](https://codeberg.org/chewing/libchewing)：LGPL-2.1-or-later
- libchewing 詞庫：LGPL-2.1-or-later；語言模型：CC-BY-4.0
- 智慧選字模型（`ngram.bin`）：CC-BY-SA-4.0，由[中文維基百科](https://zh.wikipedia.org)的字頻統計而成，詳見安裝資料夾的 THIRD-PARTY-NOTICES.txt
