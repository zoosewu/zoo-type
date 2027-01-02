//! 一個輸入 context 的輸入狀態：中英模式、Shift 判定、chewing 組字
//!
//! 按下事件的處理順序（第一個符合的生效）：
//! 1. 快捷鍵（遊戲模式任何時候都有效；全半形、繁簡只在中文模式有效）
//! 2. 遊戲模式「鎖定英文」→ 放行
//! 3. Ctrl / Alt / Win 組合鍵 → 放行（P3）
//! 4. 英文模式 → 放行
//! 5. 數字鍵盤、Caps Lock 字母、自訂標點、半形標點 → 由輸入法直接送出
//! 6. 候選窗選擇框（↑ ↓ Enter）
//! 7. 其餘交給 chewing

use std::sync::{Arc, OnceLock};

use chewing::editor::{BasicEditor, Editor, EditorKeyBehavior, LanguageMode};
use ferrous_opencc::OpenCC;
use ferrous_opencc::config::BuiltinConfig;
use serde::{Deserialize, Serialize};

use crate::apps::{AppRule, Effective};
use crate::config::{
    AfterSelect, Config, EnglishWords, GameMode, HotkeyConfig, InputMode, MixedConfig, OnFocus,
    Output, PunctuationTable, SelectSide, TypingDisplay, Width,
};
use crate::engine::Engine;
use crate::hotkey::Binding;
use crate::key::{Key, KeyEvent, Mods, ascii_event, shifted, to_chewing};
use crate::mixed::{is_cjk, is_latin, is_tone};
use crate::shift::ShiftTap;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Preedit {
    pub text: String,
    /// 游標位置（以字元計）
    pub cursor: usize,
    /// 按 ↓ 會影響的範圍（字元起點, 長度）；游標在最後、或正在打注音時為 None
    pub target: Option<(usize, usize)>,
    /// 組字區的字數（chewing 上限 39，超過時最前面的字會自動送出）
    pub len: usize,
}

/// Native renderers measure these slices with their own fonts. Both TSF and
/// IMK address the same positions in UTF-16 code units.
pub struct CompositionDisplay<'a> {
    pub before_cursor: &'a str,
    pub before_target: &'a str,
    pub target: &'a str,
    pub after_target: &'a str,
}

impl CompositionDisplay<'_> {
    pub fn cursor_utf16(&self) -> usize {
        self.before_cursor.encode_utf16().count()
    }

    pub fn target_utf16(&self) -> Option<(usize, usize)> {
        (!self.target.is_empty()).then(|| {
            (
                self.before_target.encode_utf16().count(),
                self.target.encode_utf16().count(),
            )
        })
    }
}

impl Preedit {
    pub fn display(&self) -> CompositionDisplay<'_> {
        let byte = |index| {
            self.text
                .char_indices()
                .nth(index)
                .map_or(self.text.len(), |(i, _)| i)
        };
        let (start, end) = self
            .target
            .map_or((self.text.len(), self.text.len()), |(start, len)| {
                (byte(start), byte(start.saturating_add(len)))
            });
        CompositionDisplay {
            before_cursor: &self.text[..byte(self.cursor)],
            before_target: &self.text[..start],
            target: &self.text[start..end],
            after_target: &self.text[end..],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CandidatePage {
    pub items: Vec<String>,
    /// 從 0 開始
    pub page: usize,
    pub total_pages: usize,
    /// 目前選擇框所在的項目（本頁內的索引），Enter 選它
    pub highlight: usize,
    /// 每個項目是否已固頂（候選窗標 ★）
    pub pinned: Vec<bool>,
    /// 展開多欄（選字時按過 ← / →）：每一頁一欄；空的代表沒有展開
    pub columns: Vec<Vec<String>>,
    /// `columns[0]` 是第幾頁
    pub first_column: usize,
}

impl CandidatePage {
    /// `highlight` 是這個值：只顯示、不能選（打字時的注音小視窗），不畫數字與選擇框。
    /// 用既有欄位表示，不改 IPC 的資料格式
    pub const DISPLAY_ONLY: usize = usize::MAX;

    pub fn display_only(items: Vec<String>) -> CandidatePage {
        CandidatePage {
            items,
            page: 0,
            total_pages: 1,
            highlight: CandidatePage::DISPLAY_ONLY,
            ..CandidatePage::default()
        }
    }

    pub fn row_label(&self, row: usize) -> String {
        if self.is_display_only() || row >= self.items.len() {
            return String::new();
        }
        let digit = (row + 1) % 10;
        if self.pinned.get(row) == Some(&true) {
            format!("{digit}★")
        } else {
            digit.to_string()
        }
    }

    pub fn selected_row(&self) -> Option<usize> {
        (self.highlight < self.items.len()).then_some(self.highlight)
    }

    /// The active column includes the current page's candidates and pin state.
    pub fn visible_columns(&self) -> impl Iterator<Item = &[String]> {
        self.columns.iter().enumerate().map(|(i, column)| {
            if self.page.checked_sub(self.first_column) == Some(i) {
                self.items.as_slice()
            } else {
                column.as_slice()
            }
        })
    }

    pub fn is_display_only(&self) -> bool {
        self.highlight == CandidatePage::DISPLAY_ONLY
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct KeyResult {
    /// `false` → 平台層要把按鍵交還給 App
    pub eaten: bool,
    /// 要送出到 App 的文字
    pub commit: Option<String>,
    pub preedit: Preedit,
    pub candidates: Option<CandidatePage>,
    /// 這次按鍵切換了中英狀態（平台層顯示「中 / A」提示）
    pub mode_changed: Option<InputMode>,
    /// 這次按鍵切換了標點全半形（平台層顯示「全形 / 半形」提示）
    pub width_changed: Option<Width>,
    /// 這次按鍵切換了繁簡輸出（平台層顯示「動 / 动」提示）
    pub output_changed: Option<Output>,
    /// 使用者按了遊戲模式快捷鍵；遊戲模式是全域狀態，由服務程序切換並廣播
    pub toggle_game: bool,
    /// 要顯示給使用者的短訊息（例如「加入：天氣」「已固頂：氣」）
    pub notice: Option<String>,
    /// 要送去 AI 修正的句子（服務程序在背景呼叫，結果用 [`Session::set_ai_suggestion`] 交回）
    pub ai_request: Option<String>,
    /// 要發出提示音（例如組不成字的注音：保留注音並提示，與微軟新注音相同）
    pub bell: bool,
    /// 使用者按了組字提示列快捷鍵：由服務程序切換這個 App 的設定並記住
    pub toggle_composition_bar: bool,
    /// 使用者按了重新選字快捷鍵：平台層讀取 App 中選取的文字，交給 [`Session::reconvert`]
    pub reconvert: bool,
}

#[derive(Debug, Clone)]
pub struct SessionOptions {
    /// 所有 session 共用的詞庫與學習紀錄
    pub engine: Arc<Engine>,
    pub config: Config,
    /// 目前 App 的規則（`apps.toml`）
    pub rule: Option<AppRule>,
}

#[derive(Debug)]
pub struct SessionError(String);

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "無法建立輸入 session：{}", self.0)
    }
}

impl std::error::Error for SessionError {}

/// 繁→簡轉換器：第一次使用時載入，所有 session 共用
fn simplifier() -> Option<&'static OpenCC> {
    static CC: OnceLock<Option<OpenCC>> = OnceLock::new();
    CC.get_or_init(|| OpenCC::from_config(BuiltinConfig::Tw2sp).ok())
        .as_ref()
}

/// AI 修正：等待中（suggestion = None）或已有建議
#[derive(Debug)]
struct AiPick {
    original: String,
    suggestion: Option<String>,
}

/// 候選窗最後一頁的額外選項
#[derive(Debug, Clone, PartialEq, Eq)]
enum Extra {
    Emoji(String),
    /// 整段組字的注音
    Bopomofo(String),
}

impl Extra {
    fn label(&self) -> &str {
        match self {
            Extra::Emoji(e) | Extra::Bopomofo(e) => e,
        }
    }
}

/// 不經過 chewing 的候選清單（Emoji、重新選字的讀音）：翻頁與選擇框
#[derive(Debug)]
struct ListPick {
    items: Vec<String>,
    page: usize,
    highlight: usize,
    /// 翻過頁：展開成多欄
    expanded: bool,
}

/// 展開的各欄（每一頁一欄，一次最多 6 欄）與第一欄是第幾頁
fn expanded_columns<'a>(
    items: impl Iterator<Item = &'a String>,
    per_page: usize,
    page: usize,
) -> (Vec<Vec<String>>, usize) {
    const MAX_COLUMNS: usize = 6;
    let first = page / MAX_COLUMNS * MAX_COLUMNS;
    let shown: Vec<String> = items
        .skip(first * per_page)
        .take(MAX_COLUMNS * per_page)
        .cloned()
        .collect();
    (
        shown.chunks(per_page).map(<[String]>::to_vec).collect(),
        first,
    )
}

enum ListAction {
    Stay,
    Cancel,
    /// 選了第幾項（整份清單的索引）
    Choose(usize),
}

impl ListPick {
    fn new(items: Vec<String>) -> ListPick {
        ListPick {
            items,
            page: 0,
            highlight: 0,
            expanded: false,
        }
    }

    /// ↑ ↓ 移動選擇框（超出本頁就換頁）、← → 空白翻頁並展開成多欄（停在同一行）、Enter / 數字選擇、Esc 取消
    fn key(&mut self, ev: &KeyEvent, per_page: usize) -> ListAction {
        let pages = self.items.len().div_ceil(per_page).max(1);
        let len = self.items.len();
        let page_len = |page: usize| (len - page * per_page).min(per_page);
        let chosen = match ev.key {
            Key::Esc => return ListAction::Cancel,
            Key::Down if self.highlight + 1 < page_len(self.page) => {
                self.highlight += 1;
                None
            }
            Key::Down => {
                self.page = (self.page + 1) % pages;
                self.highlight = 0;
                None
            }
            Key::Up if self.highlight > 0 => {
                self.highlight -= 1;
                None
            }
            Key::Up => {
                self.page = (self.page + pages - 1) % pages;
                self.highlight = page_len(self.page) - 1;
                None
            }
            Key::Left | Key::Right | Key::Space | Key::PageUp | Key::PageDown => {
                let forward = matches!(ev.key, Key::Right | Key::Space | Key::PageDown);
                let step = if forward { 1 } else { pages - 1 };
                self.page = (self.page + step) % pages;
                self.highlight = self.highlight.min(page_len(self.page) - 1);
                self.expanded = pages > 1;
                None
            }
            Key::Enter => Some(self.highlight),
            Key::Char(c) | Key::Numpad(c) if c.is_ascii_digit() => {
                let d = (c - b'0') as usize;
                let i = if d == 0 { 9 } else { d - 1 };
                (i < page_len(self.page)).then_some(i)
            }
            _ => None,
        };
        match chosen {
            Some(i) => ListAction::Choose(self.page * per_page + i),
            None => ListAction::Stay,
        }
    }

    fn page(&self, per_page: usize) -> CandidatePage {
        let start = self.page * per_page;
        let items = self.items[start..(start + per_page).min(self.items.len())].to_vec();
        let (columns, first_column) = if self.expanded {
            expanded_columns(self.items.iter(), per_page, self.page)
        } else {
            (Vec::new(), 0)
        };
        CandidatePage {
            pinned: vec![false; items.len()],
            items,
            page: self.page,
            total_pages: self.items.len().div_ceil(per_page).max(1),
            highlight: self.highlight,
            columns,
            first_column,
        }
    }
}

/// 重新選字：讀音有多種時先選讀音
#[derive(Debug)]
struct ReadingPick {
    text: String,
    choices: Vec<Vec<String>>,
    list: ListPick,
}

/// 重新選字一次最多幾個字
const RECONVERT_MAX: usize = 20;

#[derive(Debug)]
pub struct Session {
    engine: Arc<Engine>,
    editor: Editor,
    eff: Effective,
    /// App 規則明確指定的全半形（優先於上次切換的狀態）
    rule_width: Option<Width>,
    mode: InputMode,
    width: Width,
    output: Output,
    /// 手動快捷鍵開啟的全域遊戲模式（由服務程序設定）
    global_game: bool,
    shift: ShiftTap,
    hotkeys: HotkeyConfig,
    punct: PunctuationTable,
    per_page: usize,
    highlight: usize,
    /// ↓ 選游標後面（後選）還是前面（前選）的詞
    select_side: SelectSide,
    /// 選完字後游標的位置
    after_select: AfterSelect,
    /// 使用者按 ↓ 開始選字時的游標；選字中 chewing 的游標是選字的那個字，結束（選完或取消）後從這裡算
    select_origin: Option<usize>,
    /// 這次選字是前選：chewing 的游標是詞的最後一個字（後選是第一個字）
    select_rear: bool,
    mixed: MixedConfig,
    /// 目前這個音節的原始按鍵（中英混打判斷用）
    raw: String,
    /// 目前這段按鍵的位置可能是英文：組字開頭，或緊接在空白之後（「我 love」可以，「我love」不行）
    raw_english_ok: bool,
    /// 最後一個按鍵時 Caps Lock 開著：`raw` 顯示與轉成英文時用大寫（`raw` 本身維持小寫，查注音用）
    caps_lock: bool,
    /// 英文優先：組不成注音而轉成英文的單字還在打（按鍵都是字元本身，空白結束）
    english_word: bool,
    /// 剛用 ↑ ↓ 換了輸出的那一段：內容沒變就能接著換
    chosen: Option<OutputChoice>,
    /// ↓ 在文字上開的選單
    output_menu: Option<OutputMenu>,
    /// 剛完成的音節照打的順序的按鍵（按了別的鍵就忘記）
    last_keys: Option<String>,
    /// B：剛完成的音節按鍵也是英文單字 → 候選窗附上的英文
    english_alt: Option<String>,
    /// E：游標前最後一個字（本輸入法送出的，或交給 App 的按鍵）；未知時為 None
    last_char: Option<char>,
    emoji: Option<ListPick>,
    /// 重新選字：選讀音中
    reading: Option<ReadingPick>,
    /// 重新選字的原文：Esc 放棄時送回去（組字清空後就不需要了）
    reconvert_original: Option<String>,
    /// 這次按鍵前的組字內容與每個字的讀音：送出時記住讀音，重新選字用
    last_shape: Option<(String, Vec<Option<String>>)>,
    ai: Option<AiPick>,
    ai_enabled: bool,
    /// 候選窗目前在額外選項頁（Emoji、注音；選字時按 Tab 切換）
    extras_page: bool,
    /// 候選窗已展開成多欄（選字時按過 ← / →）
    expanded: bool,
    /// 組字區中用 Shift 切英文打的單字：正在打的與已打完的，整句送出時加入自訂英文單字
    latin_word: String,
    shift_words: Vec<String>,
    /// 這次組字中的選字修正（改成和原本不同的字），送出時確認還在才算一次
    picks: Vec<Pick>,
    /// 候選清單（選字中）：詞與單字合併成同一份，由 ZCT 自己翻頁與選擇
    menu: Option<Menu>,
    /// 按了 `，等下一個鍵換成那個鍵帽上的符號
    symbol_prefix: bool,
    /// 這個輸入 context 最近送出的文字（最多 [`RECENT_MAX`] 字；焦點離開或 App 中止組字時清掉）：
    /// ` ] 找還沒關上的括號用
    recent: String,
}

/// ` ] 往前找括號時，最多記住最近送出的幾個字
const RECENT_MAX: usize = 500;

impl Session {
    pub fn new(opts: &SessionOptions) -> Result<Session, SessionError> {
        let mut editor: Editor = opts.engine.editor(opts.config.candidates.language_model);
        let sort = opts.config.candidates.sort_by_frequency;

        let per_page = opts.config.candidates.per_page.clamp(1, 10);
        editor.set_editor_options(|o| {
            o.candidates_per_page = per_page;
            // 空白不開候選窗（↓ 才開）：注音未完成時是一聲，否則在組字區插入空白
            o.space_is_select_key = false;
            // 選完字後的游標由 ZCT 依設定移動（見 `select_menu`）
            o.auto_shift_cursor = false;
            // 全半形切換由 ZCT 自己處理，避免 chewing 吃掉 Shift+Space
            o.enable_fullwidth_toggle_key = false;
            o.sort_candidates_by_frequency = sort;
        });

        let eff = Effective::resolve(&opts.config, opts.rule.as_ref());
        Ok(Session {
            engine: opts.engine.clone(),
            editor,
            eff,
            mode: eff.default_mode,
            width: initial_width(opts, &eff),
            rule_width: opts.rule.as_ref().and_then(|r| r.punctuation),
            output: eff.output,
            global_game: false,
            shift: ShiftTap::new(
                opts.config.toggle.shift,
                opts.config.toggle.shift_tap_max_ms,
            ),
            hotkeys: opts.config.hotkeys.clone(),
            punct: opts.config.punctuation.compile().map_err(SessionError)?,
            per_page,
            highlight: 0,
            select_side: opts.config.candidates.select_side(),
            after_select: opts.config.candidates.cursor_after_select(),
            select_origin: None,
            select_rear: false,
            mixed: opts.config.mixed.clone(),
            raw: String::new(),
            raw_english_ok: false,
            caps_lock: false,
            english_word: false,
            chosen: None,
            output_menu: None,
            last_keys: None,
            english_alt: None,
            last_char: None,
            emoji: None,
            reading: None,
            reconvert_original: None,
            last_shape: None,
            ai: None,
            ai_enabled: opts.config.ai.enabled,
            extras_page: false,
            expanded: false,
            latin_word: String::new(),
            shift_words: Vec::new(),
            picks: Vec::new(),
            menu: None,
            symbol_prefix: false,
            recent: String::new(),
        })
    }

    pub fn mode(&self) -> InputMode {
        self.mode
    }

    pub fn width(&self) -> Width {
        self.width
    }

    pub fn output(&self) -> Output {
        self.output
    }

    /// 目前生效的遊戲模式：手動開啟時一律鎖定英文，否則看 App 規則
    pub fn game_mode(&self) -> GameMode {
        if self.global_game {
            GameMode::English
        } else {
            self.eff.game_mode
        }
    }

    /// 這個 App 要做的「不在輸入狀態」啟發式偵測（設定與 App 規則決定），判斷見 [`crate::detect`]
    pub fn heuristics(&self) -> crate::detect::Heuristics {
        crate::detect::Heuristics {
            fullscreen_without_caret: self.eff.detect_legacy,
            exclusive_fullscreen: self.eff.detect_fullscreen,
        }
    }

    /// 設定變更後換成新的 session：沿用中英、全半形、輸出字形與遊戲模式
    /// 沒有組字、也沒有待採用的 AI 結果：可以安全地換掉這個 session
    pub fn is_idle(&self) -> bool {
        !self.is_composing() && self.ai_suggestion().is_none()
    }

    pub fn keep_state_of(&mut self, old: &Session) {
        self.mode = old.mode;
        self.width = old.width;
        self.output = old.output;
        self.global_game = old.global_game;
    }

    /// 點輸入法圖示切換中英（組字中先送出）
    pub fn toggle_mode(&mut self) -> KeyResult {
        let mut commit = String::new();
        let text = self.flush();
        self.join(&mut commit, &text);
        self.mode = self.mode.toggled();
        let r = KeyResult {
            eaten: true,
            mode_changed: Some(self.mode),
            ..Default::default()
        };
        self.finish(r, commit)
    }

    /// Select an absolute candidate page/row from a native mouse event.
    /// Display-only typing hints and stale/out-of-range clicks are ignored.
    pub fn choose_candidate(&mut self, page: usize, row: usize) -> KeyResult {
        let ignored = || KeyResult::default();
        if self.extras_page {
            if page != 0 || row >= self.extras().len() {
                return ignored();
            }
            self.highlight = row;
            return self.process_key(&KeyEvent::down(Key::Enter, Mods::NONE, 0));
        }
        if row >= self.per_page {
            return ignored();
        }
        let Some(index) = page
            .checked_mul(self.per_page)
            .and_then(|v| v.checked_add(row))
        else {
            return ignored();
        };
        if self.ai_suggestion().is_some() {
            if index != 0 {
                return ignored();
            }
        } else if let Some(pick) = self.emoji.as_mut() {
            if index >= pick.items.len() {
                return ignored();
            }
            pick.page = page;
            pick.highlight = row;
        } else if let Some(pick) = self.reading.as_mut() {
            if index >= pick.list.items.len() {
                return ignored();
            }
            pick.list.page = page;
            pick.list.highlight = row;
        } else if let Some(menu) = self.output_menu.as_mut() {
            if index >= menu.list.items.len() {
                return ignored();
            }
            menu.list.page = page;
            menu.list.highlight = row;
        } else if self.editor.is_selecting() {
            if self.menu.as_ref().is_none_or(|m| index >= m.items.len()) {
                return ignored();
            }
            self.select_menu(index);
            return self.finish(
                KeyResult {
                    eaten: true,
                    ..Default::default()
                },
                String::new(),
            );
        } else {
            return ignored();
        }
        self.process_key(&KeyEvent::down(Key::Enter, Mods::NONE, 0))
    }

    pub fn toggle_output(&mut self) -> KeyResult {
        self.output = self.output.toggled();
        self.finish(
            KeyResult {
                eaten: true,
                output_changed: Some(self.output),
                ..Default::default()
            },
            String::new(),
        )
    }

    /// 遊戲模式鎖定英文、沒有組字時：除了回傳的這幾個快捷鍵，按鍵都交給 App，
    /// 平台層可以直接放行、不必每鍵詢問
    pub fn passthrough_keys(&self) -> Option<Vec<Binding>> {
        (self.game_mode() == GameMode::English
            && !self.is_composing()
            && self.ai_suggestion().is_none())
        .then(|| vec![self.hotkeys.game_mode, self.hotkeys.composition_bar])
    }

    pub fn set_global_game(&mut self, on: bool) {
        self.global_game = on;
    }

    /// 共用的詞庫與學習紀錄
    pub fn engine(&self) -> Arc<Engine> {
        self.engine.clone()
    }

    pub fn is_composing(&self) -> bool {
        !self.editor.is_empty()
            || self.editor.entering_syllable()
            || self.editor.is_selecting()
            || self.emoji.is_some()
            || self.reading.is_some()
            || self.output_menu.is_some()
    }

    fn chinese_hotkey(&self, ev: &KeyEvent) -> bool {
        self.mode == InputMode::Chinese
            && self.game_mode() != GameMode::English
            && (self.hotkeys.width.matches(ev)
                || self.hotkeys.output.matches(ev)
                || self.hotkeys.emoji.matches(ev)
                || self.hotkeys.ai.matches(ev)
                || self.hotkeys.symbols.matches(ev))
    }

    /// 由輸入法直接送出的文字（不經過 chewing）
    fn direct_text(&self, ev: &KeyEvent) -> Option<String> {
        if let Key::Numpad(c) = ev.key {
            // 選字時數字鍵盤也能選字，交給 chewing
            if self.editor.is_selecting() && c.is_ascii_digit() {
                return None;
            }
            return Some((c as char).to_string());
        }
        // Caps Lock 不影響中英：中文模式照常打注音，只影響英文的大小寫
        let Key::Char(_) = ev.key else { return None };
        let table = match self.width {
            Width::Full => &self.punct.full,
            Width::Half => &self.punct.half,
        };
        let plain = KeyEvent {
            mods: Mods {
                caps_lock: false,
                ..ev.mods
            },
            ..*ev
        };
        if let Some((_, out)) = table.iter().find(|(hk, _)| hk.matches(&plain)) {
            return Some(out.clone());
        }
        let Key::Char(c) = ev.key else { return None };
        let right_alt = self.right_alt_symbol(ev);
        if ev.mods.has_command_modifier() && !right_alt {
            return None;
        }
        let style = self.punct.secondary.shift_style();
        let paired = right_alt.then(|| self.paired(c, ev.mods.shift)).flatten();
        paired
            .or_else(|| crate::symbols::symbol(c, ev.mods.shift, right_alt, self.width, style))
            .map(String::from)
    }

    /// ` / 右 Alt + ]：前面有還沒關上的括號時打出對應的關括號（「 → 」）
    fn paired(&self, c: u8, shift: bool) -> Option<char> {
        (c == b']' && !shift)
            .then(|| crate::symbols::closing_bracket(&self.text_before_cursor()))
            .flatten()
    }

    /// ` 前綴：` 再按一個鍵 → 那個鍵帽上的符號（和右 Alt 相同）；回傳是否已處理這個鍵
    ///
    /// 按下 ` 時先把 ` 放進組字區，看得到正在等下一個鍵；下一個鍵不是可以打字的鍵時，` 就留著當一般字元。
    fn symbol_prefix_key(&mut self, ev: &KeyEvent, r: &mut KeyResult) -> bool {
        if std::mem::take(&mut self.symbol_prefix) {
            if let Key::Char(c) = ev.key
                && !ev.mods.has_command_modifier()
                && let Some(sym) = crate::symbols::symbol(
                    c,
                    ev.mods.shift,
                    true,
                    self.width,
                    self.punct.secondary.shift_style(),
                )
            {
                // 刪掉等待中的 `，換成符號
                self.chewing_key(Key::Backspace);
                let sym = self.paired(c, ev.mods.shift).unwrap_or(sym);
                self.insert_latin(&sym.to_string());
                return true;
            }
            return false;
        }
        if self.mode != InputMode::Chinese
            || !self.punct.primary.backtick()
            || ev.key != Key::Char(b'`')
            || ev.mods.shift
            || ev.mods.has_command_modifier()
            || self.editor.is_selecting()
        {
            return false;
        }
        if self.editor.entering_syllable() {
            // 注音打到一半：先完成或取消注音
            r.bell = true;
            return true;
        }
        self.insert_latin("`");
        self.symbol_prefix = true;
        true
    }

    /// 開啟「右 Alt」時，這是不是右 Alt（+ Shift）+ 可以打字的鍵
    fn right_alt_symbol(&self, ev: &KeyEvent) -> bool {
        self.punct.primary.right_alt()
            && ev.mods.right_alt
            && !ev.mods.ctrl
            && !ev.mods.meta
            && matches!(ev.key, Key::Char(c) if c.is_ascii_graphic())
    }

    /// 設定開啟了「右 Alt 照鍵帽輸出」（DLL 依此向 TSF 登記保留按鍵）
    pub fn right_alt_enabled(&self) -> bool {
        self.punct.primary.right_alt()
    }

    /// 只判斷「按下」事件是否會被吃掉，不改變任何狀態（給 TSF `OnTestKeyDown` 用）
    ///
    /// 放開事件請直接呼叫 [`Session::process_key`]：放開事件從不被吃掉，但 Shift 判定需要它。
    pub fn test_key(&self, ev: &KeyEvent) -> bool {
        if ev.released || ev.key.is_modifier() || ev.key == Key::Other {
            return false;
        }
        // AI 建議顯示中：Enter / 1 採用、Esc 放棄，其他鍵照常（並放棄建議）
        if self.ai_suggestion().is_some()
            && matches!(
                ev.key,
                Key::Enter | Key::Esc | Key::Char(b'1') | Key::Numpad(b'1')
            )
        {
            return true;
        }
        // Emoji、重新選字的讀音、相關符號選擇中：除了組合鍵，按鍵都由選單處理
        if self.emoji.is_some() || self.reading.is_some() || self.output_menu.is_some() {
            return !ev.mods.has_command_modifier();
        }
        if self.hotkeys.game_mode.matches(ev)
            || self.hotkeys.composition_bar.matches(ev)
            || self.chinese_hotkey(ev)
        {
            return true;
        }
        if self.game_mode() == GameMode::English {
            return false;
        }
        // 重新選字：沒在組字時才有作用（組字中交給 App）
        if self.hotkeys.reconvert.matches(ev) && !self.is_composing() {
            return true;
        }
        // 右 Alt + 注音鍵：打那個鍵本身的符號（設定開啟時）
        if self.mode == InputMode::Chinese
            && self.right_alt_symbol(ev)
            && !self.editor.is_selecting()
        {
            return true;
        }
        // 組字中 Ctrl + ← / →：在組字區逐字移動（← → 一次跳一個詞）
        if self.is_composing()
            && ev.mods.ctrl
            && !ev.mods.alt
            && !ev.mods.meta
            && matches!(ev.key, Key::Left | Key::Right)
        {
            return true;
        }
        // P3：沒有綁定的 Ctrl / Alt / Meta 組合鍵一律交給 App
        if ev.mods.has_command_modifier() {
            return false;
        }
        if self.mode == InputMode::English {
            // 組字中切到英文：按鍵繼續放進組字區，整句一起送出
            if !self.editor.is_empty() {
                return !matches!(ev.key, Key::F(_));
            }
            // E：英文模式下，緊接在中文後的第一個英數字要由輸入法補空格
            return self.space_before_latin(ev).is_some();
        }
        if self.is_composing() {
            return !matches!(ev.key, Key::F(_));
        }
        match ev.key {
            // 沒在組字時，數字鍵盤由 App 自己處理（Caps Lock 不影響中英，字母照常打注音）
            Key::Numpad(_) => false,
            // 只有字元鍵會開始組字；Enter、空白、方向鍵等交給 App
            Key::Char(_) => true,
            _ => false,
        }
    }

    /// 給 TSF `OnTestKeyDown` 用：判斷是否會吃掉；不吃的鍵仍要讓 Shift 判定看到
    ///
    /// TSF 對不吃的鍵不會再呼叫 `OnKeyDown`，若不在這裡觀察，
    /// 英文模式下「按住 Shift 打字母」放開後會被誤判成單按 Shift。重複呼叫是安全的。
    pub fn test_key_down(&mut self, ev: &KeyEvent) -> bool {
        let eat = self.test_key(ev);
        if !eat {
            self.shift.observe(ev);
            self.observe_passthrough(ev);
        }
        eat
    }

    /// 交給 App 的按鍵：記下游標前的字，供盤古之白判斷；移動游標的鍵讓前文變成未知
    fn observe_passthrough(&mut self, ev: &KeyEvent) {
        if ev.released || ev.mods.has_command_modifier() {
            return;
        }
        match ev.key {
            Key::Char(c) => {
                self.last_char = Some(if ev.mods.shift { shifted(c) } else { c } as char);
            }
            Key::Numpad(c) => self.last_char = Some(c as char),
            Key::Space => self.last_char = Some(' '),
            Key::Shift(_) | Key::Ctrl | Key::Alt | Key::Meta | Key::CapsLock | Key::F(_) => {}
            _ => self.last_char = None,
        }
    }

    /// E：英文模式下，前一個字是中文時要補空格的英數字
    fn space_before_latin(&self, ev: &KeyEvent) -> Option<char> {
        if !self.mixed.auto_space || ev.released || ev.mods.has_command_modifier() {
            return None;
        }
        if !self.last_char.is_some_and(is_cjk) {
            return None;
        }
        match ev.key {
            Key::Char(c) if c.is_ascii_alphabetic() => {
                let upper = ev.mods.shift ^ ev.mods.caps_lock;
                Some(if upper { c.to_ascii_uppercase() } else { c } as char)
            }
            Key::Char(c) | Key::Numpad(c) if c.is_ascii_digit() && !ev.mods.shift => {
                Some(c as char)
            }
            _ => None,
        }
    }

    /// 把一段文字接到送出內容後面；中英文交界依設定補空格（E：盤古之白）
    fn join(&self, out: &mut String, piece: &str) {
        let Some(first) = piece.chars().next() else {
            return;
        };
        let prev = out.chars().last().or(self.last_char);
        if self.mixed.auto_space
            && let Some(prev) = prev
            && ((is_cjk(prev) && is_latin(first)) || (is_latin(prev) && is_cjk(first)))
        {
            out.push(' ');
        }
        out.push_str(piece);
    }

    /// C：按空白時，剛打的按鍵是英文 → 回傳該單字
    ///
    /// 只在空白鍵判斷，而且必須是單字表中的單字、組不成注音。
    /// 中文優先時亂打或打錯的注音一律當中文（組不成字就保留並提示）；英文優先另見 `english_first_start`。
    fn auto_english(&self, ev: &KeyEvent) -> Option<String> {
        let raw = &self.raw;
        let ok = self.mixed.english != EnglishWords::Off
            && ev.key == Key::Space
            && !ev.mods.shift
            && !self.editor.is_selecting()
            && self.editor.entering_syllable()
            && self.raw_english_ok
            && self.engine.auto_english(raw);
        ok.then(|| self.cased(raw))
    }

    /// 音節的按鍵當成英文時的樣子：Caps Lock 開著就是大寫
    fn cased(&self, keys: &str) -> String {
        if self.caps_lock {
            keys.to_ascii_uppercase()
        } else {
            keys.to_string()
        }
    }

    /// 英文優先：這個鍵和目前的音節衝突（`l` `o` → 兩個韻母）；不必照注音順序（`us` → ㄋㄧ）
    fn english_first_start(&self, ev: &KeyEvent, was_selecting: bool) -> bool {
        let Key::Char(c) = ev.key else { return false };
        self.mixed.english == EnglishWords::EnglishFirst
            && self.mode == InputMode::Chinese
            && !was_selecting
            && !ev.mods.shift
            && !ev.mods.has_command_modifier()
            && self.editor.entering_syllable()
            && !self.raw.is_empty()
            && crate::mixed::is_bopomofo_key(c)
            && !crate::mixed::fits_one_syllable(&format!("{}{}", self.raw, c as char))
    }

    /// 音節打到一半時，這個鍵不是注音：符號（含數字鍵盤），英文優先還有 Shift + 字母
    fn interrupts_syllable(&self, ev: &KeyEvent) -> bool {
        self.editor.entering_syllable()
            && !self.editor.is_selecting()
            && (self.direct_text(ev).is_some()
                || self.mixed.english == EnglishWords::EnglishFirst
                    && ev.mods.shift
                    && !ev.mods.has_command_modifier()
                    && matches!(ev.key, Key::Char(c) if c.is_ascii_alphabetic()))
    }

    /// ↑：剛打的字（或 ↓ 會選的字）在「字 → 按鍵 → 注音」之間換，例如 隻 → `5` → ㄓ → 隻。
    /// 正在打的音節、英文優先轉出的單字也可以；沒有可以換的回傳 false
    fn cycle_output(&mut self) -> bool {
        if self.mode != InputMode::Chinese {
            return false;
        }
        let Some(c) = self.output_choice().filter(|c| c.cycle > 1) else {
            return false;
        };
        // 還在打的音節換掉之後不再回去：看起來和按鍵（或注音）一樣，會像沒有反應
        let typed = |f: &OutputForm| !matches!(f, OutputForm::Pending(_));
        let next = match c.now + 1 {
            n if n < c.cycle => n,
            _ => c.forms.iter().position(typed).unwrap_or(0),
        };
        self.apply_output(c, next);
        true
    }

    /// ↓ 在不是中文字的地方（按鍵、注音、符號、英文）與還在打的音節：列出可以換成的樣子，
    /// 現在的排第一（直接 Enter 不會改掉）；中文字與沒有選項的回傳 false
    fn open_output_menu(&mut self) -> bool {
        let Some(mut c) = self.output_choice() else {
            return false;
        };
        if matches!(c.forms[c.now], OutputForm::Char { .. }) {
            return false;
        }
        if c.forms.len() == c.cycle {
            for text in crate::symbols::variants(&c.shown) {
                c.forms.push(OutputForm::Text(text));
            }
        }
        let mut items: Vec<String> = Vec::new();
        let mut forms = Vec::new();
        // 現在的、↑ 接下來會換的、其他寫法
        let order = std::iter::once(c.now)
            .chain(c.now + 1..c.cycle)
            .chain(0..c.now.min(c.cycle))
            .chain(c.cycle..c.forms.len());
        for i in order {
            let label = match &c.forms[i] {
                OutputForm::Text(text) => text.clone(),
                OutputForm::Char { word, .. } => word.to_string(),
                OutputForm::Pending(_) => continue,
            };
            if !items.contains(&label) {
                items.push(label);
                forms.push(i);
            }
        }
        if items.len() < 2 {
            return false;
        }
        self.output_menu = Some(OutputMenu {
            choice: c,
            forms,
            list: ListPick::new(items),
        });
        true
    }

    /// 剛用 ↑ ↓ 換過、之後沒有改變的那一段，不然就是現在的目標
    fn output_choice(&self) -> Option<OutputChoice> {
        self.chosen
            .clone()
            .filter(|c| self.still_shows(c))
            .or_else(|| self.output_target())
    }

    /// 組字區和剛換好時一樣（開過選單又取消也算）
    fn still_shows(&self, c: &OutputChoice) -> bool {
        let pending = match &c.forms[c.now] {
            OutputForm::Pending(keys) => Some(keys),
            _ => None,
        };
        self.editor.entering_syllable() == pending.is_some()
            && pending.is_none_or(|keys| *keys == self.raw)
            && self.editor.cursor() == c.cursor()
            && self.editor.display() == format!("{}{}{}", c.before, c.shown, c.after)
    }

    /// 換成第 i 種輸出
    fn apply_output(&mut self, mut c: OutputChoice, i: usize) {
        if i == c.now {
            self.chosen = Some(c);
            return;
        }
        self.end_latin_word();
        if self.editor.entering_syllable() {
            self.clear_syllable();
        } else {
            self.move_cursor_to(c.at + c.shown.chars().count());
            self.delete_before_cursor(c.shown.chars().count());
        }
        c.now = i;
        c.shown = match &c.forms[i] {
            OutputForm::Text(text) => {
                self.insert_latin(text);
                text.clone()
            }
            OutputForm::Char { keys, word } => {
                for b in keys.bytes() {
                    self.chewing_key(if b == b' ' { Key::Space } else { Key::Char(b) });
                }
                word.to_string()
            }
            OutputForm::Pending(_) => String::new(),
        };
        // 前後的字、自己選過的字維持原樣
        let want: Vec<char> = format!("{}{}{}", c.before, c.shown, c.after)
            .chars()
            .collect();
        self.restore_choices(&want);
        self.move_cursor_to(c.cursor());
        if let OutputForm::Pending(keys) = &c.forms[i] {
            for b in keys.bytes() {
                self.chewing_key(Key::Char(b));
            }
            self.raw = keys.clone();
        }
        // 英文單字換回英文：接著打
        self.english_word = c.english_word && c.shown.is_ascii();
        self.chosen = Some(c);
    }

    /// 要換的是哪一段、有哪幾種輸出（第一個是現在的樣子）
    fn output_target(&self) -> Option<OutputChoice> {
        let cursor = self.editor.cursor();
        let display: Vec<char> = self.editor.display().chars().collect();
        let word = self.latin_run();
        let (at, len, forms) = if self.editor.entering_syllable() {
            if self.raw.is_empty() {
                return None;
            }
            // 接著的順序和打完的字一樣：字、按鍵、注音
            let bopomofo = self.editor.syllable_buffer_display();
            let word = self.char_form(&bopomofo);
            let mut texts = [self.cased(&self.raw), bopomofo];
            // 沒有字、組字區又本來就顯示按鍵：先換成注音才看得出變化
            if word.is_none() && self.showing_keys() {
                texts.reverse();
            }
            let mut forms = vec![OutputForm::Pending(self.raw.clone())];
            forms.extend(word);
            forms.extend(texts.map(OutputForm::Text));
            (cursor, 0, forms)
        } else if let Some(bopomofo) = self
            .english_word
            .then(|| crate::readings::symbols_of_keys(&word))
            .flatten()
        {
            let len = word.len();
            let forms = vec![OutputForm::Text(word), OutputForm::Text(bopomofo)];
            (cursor - len, len, forms)
        } else {
            let at = self.select_target()?;
            if let Some(target) = self.spaced_word_target(&display, at) {
                target
            } else if let Some(syllable) = self.editor.symbols()[at].to_syllable() {
                let syllable = syllable.to_string();
                let keys = crate::readings::keys_for(&syllable)?;
                let typed = self.last_keys.as_deref().filter(|_| at + 1 == cursor);
                let text = self.cased(typed.unwrap_or(keys.trim_end()));
                let word = *display.get(at)?;
                let forms = vec![
                    OutputForm::Char { keys, word },
                    OutputForm::Text(text),
                    OutputForm::Text(syllable),
                ];
                (at, 1, forms)
            } else {
                self.text_target(&display, at)?
            }
        };
        Some(OutputChoice {
            at,
            inside: cursor.checked_sub(at).filter(|&n| n < len),
            cycle: forms.len(),
            forms,
            now: 0,
            english_word: self.english_word,
            shown: display[at..at + len].iter().collect(),
            before: display[..at].iter().collect(),
            after: display[at + len..].iter().collect(),
        })
    }

    /// 第 `at` 個字所在的那段文字：英數字、一個音節的注音，或單獨一個符號；
    /// 剛好是一個音節時可以換成按鍵、注音與中文字
    fn text_target(&self, display: &[char], at: usize) -> Option<(usize, usize, Vec<OutputForm>)> {
        let c = *display.get(at)?;
        if c.is_whitespace() {
            return None;
        }
        let run = |same: &dyn Fn(char) -> bool| {
            let start = display[..at].iter().rposition(|&c| !same(c));
            let end = display[at..].iter().position(|&c| !same(c));
            (
                start.map_or(0, |i| i + 1),
                end.map_or(display.len(), |n| at + n),
            )
        };
        let is_bopomofo = |c: char| crate::readings::key_of_symbol(c).is_some();
        let (mut start, mut end) = if c.is_ascii_alphanumeric() {
            run(&|c| c.is_ascii_alphanumeric())
        } else if is_bopomofo(c) {
            run(&is_bopomofo)
        } else {
            (at, at + 1)
        };
        let text = |start: usize, end: usize| display[start..end].iter().collect::<String>();
        let keys_of = |text: &str| -> Option<String> {
            text.chars()
                .map(|c| crate::readings::key_of_symbol(c).or(c.is_ascii().then_some(c)))
                .collect::<Option<String>>()
                .map(|k| k.to_ascii_lowercase())
        };
        // 連在一起的注音不是一個音節：只換這一個
        let syllable = |text: &str| keys_of(text).and_then(|k| crate::mixed::one_syllable(&k));
        if is_bopomofo(c) && syllable(&text(start, end)).is_none() {
            (start, end) = (at, at + 1);
        }
        let now = text(start, end);
        let mut forms = vec![OutputForm::Text(now.clone())];
        if let Some(keys) = keys_of(&now)
            && let Some(bopomofo) = syllable(&now).or_else(|| {
                (end - start == 1)
                    .then(|| crate::readings::symbols_of_keys(&keys))
                    .flatten()
            })
        {
            let other = if is_bopomofo(c) {
                keys
            } else {
                bopomofo.clone()
            };
            forms.push(OutputForm::Text(other));
            forms.extend(self.char_form(&bopomofo));
        }
        Some((start, end - start, forms))
    }

    /// 這個讀音最常用的字
    fn char_form(&self, bopomofo: &str) -> Option<OutputForm> {
        let word = self.engine.char_for_reading(bopomofo)?;
        let keys = crate::readings::keys_for(bopomofo)?;
        Some(OutputForm::Char { keys, word })
    }

    /// 剛按空白完成的英文單字（`url `），按鍵剛好是一個音節：連同空白（就是一聲）換成中文字與注音
    fn spaced_word_target(
        &self,
        display: &[char],
        at: usize,
    ) -> Option<(usize, usize, Vec<OutputForm>)> {
        if display.get(at) != Some(&' ') || at + 1 != self.editor.cursor() {
            return None;
        }
        let start = at - self.letters_before(at);
        let word: String = display[start..at].iter().collect();
        let bopomofo = crate::mixed::one_syllable(&word.to_ascii_lowercase())?;
        let mut forms = vec![OutputForm::Text(format!("{word} "))];
        forms.extend(self.char_form(&bopomofo));
        forms.push(OutputForm::Text(bopomofo));
        Some((start, at + 1 - start, forms))
    }

    fn delete_before_cursor(&mut self, n: usize) {
        for _ in 0..n {
            self.chewing_key(Key::Backspace);
        }
    }

    /// 英文優先：把這個音節的按鍵換成英文字母放進組字區，接著打的鍵都是字元本身
    fn start_english_word(&mut self, keys: &str, ended: bool) {
        self.editor.cancel_entering_syllable();
        self.raw.clear();
        self.english_alt = None;
        self.insert_latin(&self.cased(keys));
        self.english_word = !ended;
    }

    /// 英文優先轉出的單字打到一半：字母、數字（含聲調鍵）、符號都是字元本身
    /// （網址、檔名、縮寫：`google.com`、`it's`）；空白結束這個單字（英文的符號後面本來就接空白），
    /// ` 再按符號鍵打出全形符號（「hello`,」→「hello，」）也結束單字。
    /// Backspace 刪到上一個符號為止，其他鍵結束單字後照常處理（回傳 false）
    fn english_word_key(&mut self, ev: &KeyEvent) -> bool {
        if !self.english_word {
            return false;
        }
        if ev.mods.has_command_modifier()
            || self.mode != InputMode::Chinese
            || self.editor.is_selecting()
            || self.editor.entering_syllable()
        {
            self.english_word = false;
            return false;
        }
        // ` 前綴等下一個鍵：換成符號就是中文的標點，單字到此結束；不是符號鍵就當英文接著打
        if self.symbol_prefix {
            let mut r = KeyResult::default();
            if self.symbol_prefix_key(ev, &mut r) {
                self.english_word = false;
                return true;
            }
        }
        match ev.key {
            Key::Char(b'`')
                if !ev.mods.shift && self.punct.primary.backtick() && !self.symbol_prefix =>
            {
                self.insert_latin("`");
                self.symbol_prefix = true;
            }
            Key::Char(c) => {
                let c = if c.is_ascii_alphabetic() {
                    if ev.mods.shift ^ ev.mods.caps_lock {
                        c.to_ascii_uppercase()
                    } else {
                        c
                    }
                } else if ev.mods.shift {
                    shifted(c)
                } else {
                    c
                };
                self.insert_latin(&(c as char).to_string());
            }
            Key::Numpad(c) => self.insert_latin(&(c as char).to_string()),
            Key::Space => {
                self.insert_latin(" ");
                self.english_word = false;
                self.commit_if_only_latin();
            }
            Key::Backspace => {
                self.symbol_prefix = false;
                self.english_word = self.delete_word_part_before_cursor();
            }
            _ => {
                self.english_word = false;
                return false;
            }
        }
        true
    }

    /// 英文單字打完（空白）時組字區只有英文：直接送出，不必等 Enter。
    /// App 才看得到打好的字，例如瀏覽器網址列打「gg 」切換搜尋引擎。有中文時留在組字區，還能改字
    fn commit_if_only_latin(&mut self) {
        let only_latin = !self.editor.is_empty()
            && !self.editor.entering_syllable()
            && self
                .editor
                .symbols()
                .iter()
                .all(|s| s.to_char().is_some_and(|c| c.is_ascii()));
        if only_latin {
            self.chewing_key(Key::Enter);
        }
    }

    /// 自訂縮寫：按空白時，剛打的縮寫換成詞（回傳要刪掉的字母數與詞）
    ///
    /// - 中文模式：這個音節的按鍵是縮寫、又組不成注音（`tw`）。組得成注音的（`su`）照常打注音，
    ///   詞改附在候選窗（見 `complete_segment`）
    /// - 英文模式：只在組字中，游標前連續的英文字母是縮寫（「天氣」Shift「tw」空白）
    fn abbrev_key(&self, ev: &KeyEvent) -> Option<(usize, String)> {
        if ev.key != Key::Space || ev.mods.shift || self.editor.is_selecting() {
            return None;
        }
        match self.mode {
            InputMode::Chinese => {
                if !self.editor.entering_syllable() || crate::mixed::is_syllable(&self.raw) {
                    return None;
                }
                self.engine.abbreviation(&self.raw).map(|w| (0, w))
            }
            InputMode::English => {
                if self.editor.is_empty() || self.editor.entering_syllable() {
                    return None;
                }
                let c = self.editor.cursor();
                let n = self.letters_before(c);
                let keys: String = self.editor.symbols()[c - n..c]
                    .iter()
                    .filter_map(|s| s.to_char())
                    .collect();
                self.engine.abbreviation(&keys).map(|w| (n, w))
            }
        }
    }

    /// 組字中的英文模式：要放進組字區的字元（選字中交給候選窗，數字用來選字）
    fn latin_in_composition(&self, ev: &KeyEvent) -> Option<String> {
        if self.mode != InputMode::English || self.editor.is_empty() || self.editor.is_selecting() {
            return None;
        }
        let c = match ev.key {
            Key::Char(c) if c.is_ascii_alphabetic() => {
                let upper = ev.mods.shift ^ ev.mods.caps_lock;
                if upper { c.to_ascii_uppercase() } else { c }
            }
            Key::Char(c) if ev.mods.shift => shifted(c),
            Key::Char(c) | Key::Numpad(c) => c,
            Key::Space => b' ',
            _ => return None,
        };
        Some((c as char).to_string())
    }

    /// 記下組字區中用 Shift 打的英文單字
    fn track_latin(&mut self, text: &str) {
        for c in text.chars() {
            if c.is_ascii_alphabetic() {
                self.latin_word.push(c);
            } else {
                self.end_latin_word();
            }
        }
    }

    fn end_latin_word(&mut self) {
        let word = std::mem::take(&mut self.latin_word);
        if word.len() >= 2 {
            self.shift_words.push(word);
        }
    }

    /// 整句送出：還留在送出內容裡的 Shift 英文單字，加入自訂英文單字（送出前刪掉的不算）
    fn learn_shift_words(&mut self, committed: &str) {
        self.end_latin_word();
        for word in std::mem::take(&mut self.shift_words) {
            if contains_word(committed, &word) {
                self.engine.learn_english(&word.to_ascii_lowercase());
            }
        }
    }

    /// 游標所在（或剛打完、緊接在游標前）的英文單字
    fn english_word_at_cursor(&self) -> Option<String> {
        if self.editor.is_selecting() || self.editor.entering_syllable() {
            return None;
        }
        let c = self.editor.cursor();
        if !self.sym_letter(c) && !(c > 0 && self.sym_letter(c - 1)) {
            return None;
        }
        let start = c - self.letters_before(c);
        let n = self.letters_after(start);
        let symbols = self.editor.symbols();
        let word: String = symbols[start..start + n]
            .iter()
            .filter_map(|s| s.to_char())
            .collect();
        (word.len() >= 2).then(|| word.to_ascii_lowercase())
    }

    /// 這個位置開始的按鍵可能是英文嗎：組字開頭，或前一個是空白
    fn english_position(&self) -> bool {
        let c = self.editor.cursor();
        c == 0 || self.sym_space(c - 1)
    }

    /// 把英文字母、空白或符號放進組字區（chewing 英文模式下會插入為一般字元）
    ///
    /// chewing 在組字區是空的時候，英文會直接送出而不是放進組字區；
    /// 這時先放一個「，」占位，插入英文後再刪掉它。
    fn insert_latin(&mut self, text: &str) {
        let placeholder = self.editor.is_empty();
        if placeholder {
            self.editor.process_keyevent(ascii_event(b'<')); // Shift + , → ，
        }
        self.editor
            .set_editor_options(|o| o.language_mode = LanguageMode::English);
        for ch in text.chars() {
            let ev = if ch.is_ascii() {
                ascii_event(ch as u8)
            } else {
                // 全形符號：chewing 英文模式會把任何 Unicode 按鍵原樣放進組字區
                chewing::input::KeyboardEvent::builder()
                    .ksym(chewing::input::keysym::Keysym::from_char(ch))
                    .build()
            };
            self.editor.process_keyevent(ev);
        }
        self.editor
            .set_editor_options(|o| o.language_mode = LanguageMode::Chinese);
        if placeholder {
            self.chewing_key(Key::Home);
            self.chewing_key(Key::Delete);
            self.chewing_key(Key::End);
        }
    }

    /// 沒有正在打的音節時按下的聲調鍵（大千：3 ˇ、4 ˋ、6 ˊ、7 ˙）
    fn lone_tone(&self, ev: &KeyEvent) -> Option<&'static str> {
        let Key::Char(c) = ev.key else { return None };
        if ev.mods.shift
            || ev.mods.has_command_modifier()
            || self.editor.entering_syllable()
            || self.editor.is_selecting()
        {
            return None;
        }
        Some(match c {
            b'3' => "ˇ",
            b'4' => "ˋ",
            b'6' => "ˊ",
            b'7' => "˙",
            _ => return None,
        })
    }

    /// 組字區第 i 個符號是不是英文字母 / 空白
    fn sym_letter(&self, i: usize) -> bool {
        self.editor
            .symbols()
            .get(i)
            .and_then(|s| s.to_char())
            .is_some_and(|c| c.len() == 1 && c.as_bytes()[0].is_ascii_alphabetic())
    }

    fn sym_space(&self, i: usize) -> bool {
        self.editor
            .symbols()
            .get(i)
            .and_then(|s| s.to_char())
            .is_some_and(|c| c == " ")
    }

    /// 從 i 往前（含 i）連續英文字母的長度
    fn letters_before(&self, end: usize) -> usize {
        (0..end).rev().take_while(|&i| self.sym_letter(i)).count()
    }

    fn letters_after(&self, start: usize) -> usize {
        (start..self.editor.len())
            .take_while(|&i| self.sym_letter(i))
            .count()
    }

    /// 游標左邊、同一個中文詞裡的字數（游標在詞中間時是前半段）；不在多字詞裡是 0
    fn phrase_before(&self, c: usize) -> usize {
        self.editor
            .intervals()
            .find(|it| it.start < c && c <= it.end && it.end - it.start > 1)
            .filter(|it| it.text.chars().all(crate::mixed::is_cjk))
            .map_or(0, |it| c - it.start)
    }

    /// 游標右邊、同一個中文詞裡的字數；不在多字詞裡是 0
    fn phrase_after(&self, c: usize) -> usize {
        self.editor
            .intervals()
            .find(|it| it.start <= c && c < it.end && it.end - it.start > 1)
            .filter(|it| it.text.chars().all(crate::mixed::is_cjk))
            .map_or(0, |it| it.end - c)
    }

    /// 組字區中英文單字、中文詞都當成一個單位：← → 跳過整個單字 / 詞（Ctrl + ← / → 逐字移動）；
    /// 組字區的英文單字：← → 整個跳過，Ctrl + ← → 逐字。
    /// Backspace / Delete 照 chewing 一次刪一個字元（還沒按空白的字另外處理，見 `clear_syllable`）
    fn word_key(&mut self, ev: &KeyEvent) -> bool {
        if ev.mods.shift
            || self.editor.is_selecting()
            || self.editor.entering_syllable()
            || self.editor.is_empty()
        {
            return false;
        }
        if ev.mods.ctrl && matches!(ev.key, Key::Left | Key::Right) {
            self.chewing_key(ev.key);
            return true;
        }
        let c = self.editor.cursor();
        let (key, times) = match ev.key {
            Key::Left if c > 0 && self.sym_letter(c - 1) => (Key::Left, self.letters_before(c)),
            Key::Right if self.sym_letter(c) => (Key::Right, self.letters_after(c)),
            Key::Left if self.phrase_before(c) > 1 => (Key::Left, self.phrase_before(c)),
            Key::Right if self.phrase_after(c) > 1 => (Key::Right, self.phrase_after(c)),
            // 完成（按過空白）的單字：Backspace / Delete 照 chewing 一次一個字元
            _ => return false,
        };
        for _ in 0..times {
            self.chewing_key(key);
        }
        true
    }

    /// ↓ 會作用的位置：後選是游標後的字（游標在最後時是最後一個字）；
    /// 前選是游標前的字（游標在最前面時是第一個字）
    fn select_target(&self) -> Option<usize> {
        let (c, len) = (self.editor.cursor(), self.editor.len());
        if len == 0 {
            return None;
        }
        Some(match self.select_side {
            SelectSide::Before if c > 0 => c - 1,
            _ if c < len => c,
            _ => len - 1,
        })
    }

    /// 使用者按 ↓ 開始選字
    ///
    /// chewing 的「後方選詞」選的是結束在游標所在那個字的詞，所以前選先把游標往左移一格，
    /// 選的就是結束在游標前面的詞（`今天天氣|很好` → 天氣）。
    fn start_select(&mut self) {
        let c = self.editor.cursor();
        let rear = self.select_side == SelectSide::Before && c > 0;
        self.select_origin = Some(c);
        if rear {
            self.chewing_key(Key::Left);
        }
        self.editor
            .set_editor_options(|o| o.phrase_choice_rearward = rear);
        self.chewing_key(Key::Down);
        // 其他地方（重新選字）開的選字一律是後選
        self.editor
            .set_editor_options(|o| o.phrase_choice_rearward = false);
        self.select_rear = rear && self.editor.is_selecting();
    }

    /// 選字中：長度 `n` 的候選詞在組字區的起點
    fn phrase_start(&self, n: usize) -> usize {
        let c = self.editor.cursor();
        if self.select_rear {
            (c + 1).saturating_sub(n)
        } else {
            c
        }
    }

    /// 移動游標到 `to`（不在選字中）
    fn move_cursor_to(&mut self, to: usize) {
        let to = to.min(self.editor.len());
        while self.editor.cursor() != to {
            let before = self.editor.cursor();
            self.chewing_key(if before > to { Key::Left } else { Key::Right });
            if self.editor.cursor() == before {
                break;
            }
        }
    }

    /// B：英文（或縮寫的詞）選項目前可以出現嗎（對應的是最後一個音節；候選窗必須正在選最後一個字）
    fn english_applicable(&self) -> bool {
        self.english_alt.is_some()
            && self.editor.is_selecting()
            && self.editor.cursor() + 1 == self.editor.len()
    }

    /// B：選了英文選項 → 最後一個音節換成英文（仍留在組字區）
    fn apply_english(&mut self) {
        let word = self.english_alt.take().unwrap_or_default();
        self.select_origin = None;
        let _ = self.editor.cancel_selecting();
        let len = self.editor.len();
        while self.editor.cursor() < len {
            self.chewing_key(Key::Right);
        }
        self.chewing_key(Key::Backspace);
        self.insert_latin(&word);
    }

    fn ai_suggestion(&self) -> Option<&str> {
        self.ai.as_ref()?.suggestion.as_deref()
    }

    /// 送出 AI 修正請求；回傳提示訊息
    fn request_ai(&mut self, request: &mut Option<String>) -> String {
        if !self.ai_enabled {
            return "AI 修正未啟用（設定 → AI）".into();
        }
        let text = self.editor.display();
        if text.is_empty() {
            return "先打出要修正的句子".into();
        }
        self.ai = Some(AiPick {
            original: text.clone(),
            suggestion: None,
        });
        *request = Some(text);
        "AI 修正中…".into()
    }

    /// 游標前連續的「單音」：注音符號本身，或讀音只有一個注音符號的字（醫＝ㄧ、恩＝ㄣ），依序回傳注音
    fn single_sounds_before_cursor(&self) -> String {
        let is_bopomofo = |c: char| ('\u{3105}'..='\u{3129}').contains(&c);
        let single = |s: &str| {
            let mut chars = s.chars();
            chars
                .next()
                .filter(|&c| is_bopomofo(c) && chars.next().is_none())
        };
        let symbols = self.editor.symbols();
        let mut sounds: Vec<char> = (0..self.editor.cursor())
            .rev()
            .map_while(|i| {
                let sym = &symbols[i];
                sym.to_char()
                    .and_then(|c| single(c.as_ref()))
                    .or_else(|| sym.to_syllable().and_then(|s| single(&s.to_string())))
            })
            .collect();
        sounds.reverse();
        sounds.into_iter().collect()
    }

    /// 組字區每個字的讀音（英文、符號是 None）
    pub fn syllables(&self) -> Vec<Option<String>> {
        self.editor
            .symbols()
            .iter()
            .map(|s| s.to_syllable().map(|s| s.to_string()))
            .collect()
    }

    /// 服務程序交回 AI 結果；組字內容已經改變（使用者繼續打字）時忽略。回傳是否採用為候選
    ///
    /// 只接受讀音和組字區相同的字（不是使用者打的音就不算同音錯字）；全部不符就丟掉
    pub fn set_ai_suggestion(&mut self, original: &str, suggestion: String) -> bool {
        let current = self.editor.display();
        let suggestion = self
            .engine
            .keep_same_reading(original, &self.syllables(), &suggestion);
        let valid = self.ai.as_ref().is_some_and(|a| {
            a.original == original && current == original && suggestion != original
        });
        if valid {
            self.ai = Some(AiPick {
                original: original.to_owned(),
                suggestion: Some(suggestion),
            });
        } else {
            self.ai = None;
        }
        valid
    }

    /// AI 建議顯示中的按鍵；回傳是否已處理
    fn ai_key(&mut self, ev: &KeyEvent, commit: &mut String) -> bool {
        let Some(suggestion) = self.ai_suggestion().map(str::to_owned) else {
            // 等待中按了其他鍵：組字內容會改變，等結果回來時自然失效
            return false;
        };
        match ev.key {
            Key::Enter | Key::Char(b'1') | Key::Numpad(b'1') if !ev.mods.shift => {
                self.ai = None;
                self.editor.clear();
                self.raw.clear();
                self.english_alt = None;
                self.join(commit, &suggestion);
                true
            }
            Key::Esc => {
                self.ai = None;
                true
            }
            _ => {
                self.ai = None;
                false
            }
        }
    }

    /// ↓ 在文字上開的選單的按鍵
    fn output_menu_key(&mut self, ev: &KeyEvent) {
        let per_page = self.per_page;
        let Some(menu) = self.output_menu.as_mut() else {
            return;
        };
        match menu.list.key(ev, per_page) {
            ListAction::Stay => {}
            ListAction::Cancel => self.output_menu = None,
            ListAction::Choose(i) => {
                let form = menu.forms[i];
                if let Some(menu) = self.output_menu.take() {
                    self.apply_output(menu.choice, form);
                }
            }
        }
    }

    /// 游標前的文字：最近送出的加上組字區游標前的部分
    fn text_before_cursor(&self) -> String {
        let display: String = self
            .editor
            .display()
            .chars()
            .take(self.editor.cursor())
            .collect();
        format!("{}{display}", self.recent)
    }

    /// 以目前組字內容（不含還在打的注音）當關鍵字開啟 Emoji 選擇；找不到時回傳提示
    fn open_emoji(&mut self) -> Option<String> {
        let keyword = self.editor.display();
        let items = self.engine.emoji().search(&keyword);
        if items.is_empty() {
            return Some(format!("找不到「{keyword}」的 Emoji"));
        }
        self.emoji = Some(ListPick::new(items));
        None
    }

    fn emoji_key(&mut self, ev: &KeyEvent, commit: &mut String) {
        let per_page = self.per_page;
        let Some(pick) = self.emoji.as_mut() else {
            return;
        };
        match pick.key(ev, per_page) {
            ListAction::Stay => {}
            ListAction::Cancel => self.emoji = None,
            ListAction::Choose(i) => {
                let emoji = pick.items[i].clone();
                // 關鍵字（組字內容）由 Emoji 取代
                self.emoji = None;
                self.editor.clear();
                self.raw.clear();
                self.english_alt = None;
                commit.push_str(&emoji);
            }
        }
    }

    /// 重新選字：App 中選取的文字變回組字區，每個字都選好原本的字；讀音有多種時先列讀音讓使用者選
    pub fn reconvert(&mut self, text: &str) -> KeyResult {
        let mut r = KeyResult {
            eaten: true,
            ..Default::default()
        };
        let text = text.trim();
        let problem = if self.is_composing() {
            Some("組字中不能重新選字".to_owned())
        } else if text.is_empty() {
            Some("先選取要重新選字的文字".to_owned())
        } else if text.chars().count() > RECONVERT_MAX {
            Some(format!("一次最多 {RECONVERT_MAX} 個字"))
        } else if !text.chars().all(crate::mixed::is_cjk) {
            Some("只能重新選字中文".to_owned())
        } else {
            None
        };
        if problem.is_some() {
            r.notice = problem;
            return self.finish(r, String::new());
        }
        let mut choices = self.engine.reading_choices(text);
        match choices.len() {
            0 => r.notice = Some(format!("查不到「{text}」的讀音")),
            1 => self.load_reconvert(text, &choices.remove(0)),
            _ => {
                let labels = choices.iter().map(|s| s.join(" ")).collect();
                self.reading = Some(ReadingPick {
                    text: text.to_owned(),
                    choices,
                    list: ListPick::new(labels),
                });
            }
        }
        self.finish(r, String::new())
    }

    /// 讀音選單的按鍵：選好就載入組字區；Esc 放棄（App 中的選取沒有動過）
    fn reading_key(&mut self, ev: &KeyEvent) {
        let per_page = self.per_page;
        let Some(pick) = self.reading.as_mut() else {
            return;
        };
        match pick.list.key(ev, per_page) {
            ListAction::Stay => {}
            ListAction::Cancel => self.reading = None,
            ListAction::Choose(i) => {
                let pick = self.reading.take().expect("讀音選單");
                self.load_reconvert(&pick.text, &pick.choices[i]);
            }
        }
    }

    /// 依讀音打進組字區，再把每個位置選成原本的字
    fn load_reconvert(&mut self, text: &str, syllables: &[String]) {
        self.editor.clear();
        for keys in syllables
            .iter()
            .filter_map(|s| crate::readings::keys_for(s))
        {
            for b in keys.bytes() {
                self.chewing_key(if b == b' ' { Key::Space } else { Key::Char(b) });
            }
        }
        self.restore_choices(&text.chars().collect::<Vec<_>>());
        self.chewing_key(Key::End);
        // 還原原文不算選字修正
        self.picks.clear();
        self.raw.clear();
        self.english_alt = None;
        self.reconvert_original = Some(text.to_owned());
    }

    /// 組字區的字照讀音重新打過之後，選回 `want` 的字（不算選字修正）；游標會移動
    fn restore_choices(&mut self, want: &[char]) {
        // 每次修正最左邊不一樣的位置：選從那裡開始、和原文一樣的最長候選
        for _ in 0..want.len() {
            let shown: Vec<char> = self.editor.display().chars().collect();
            let Some(pos) = (0..want.len()).find(|&i| shown.get(i) != Some(&want[i])) else {
                break;
            };
            self.chewing_key(Key::Home);
            for _ in 0..pos {
                self.chewing_key(Key::Right);
            }
            self.chewing_key(Key::Down);
            if !self.editor.is_selecting() {
                break;
            }
            self.build_menu();
            let best = self.menu.as_ref().and_then(|m| {
                m.items
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| {
                        matches!(it.kind, MenuKind::Word { .. })
                            && want[pos..].starts_with(&it.word.chars().collect::<Vec<_>>())
                    })
                    .max_by_key(|(_, it)| it.word.chars().count())
                    .map(|(i, _)| i)
            });
            match best {
                Some(i) => {
                    self.choose_menu(i);
                }
                None => {
                    let _ = self.editor.cancel_selecting();
                    self.menu = None;
                    break;
                }
            }
        }
        if self.editor.is_selecting() {
            let _ = self.editor.cancel_selecting();
        }
        self.menu = None;
    }

    /// 送出的文字記住讀音（用按鍵前的組字內容對照）
    fn remember_readings(&self, committed: &str) {
        let Some((display, syllables)) = &self.last_shape else {
            return;
        };
        if !display.starts_with(committed) {
            return;
        }
        let (mut text, mut syl) = (String::new(), Vec::new());
        let flush = |text: &mut String, syl: &mut Vec<String>| {
            if !text.is_empty() {
                self.engine
                    .remember_reading(std::mem::take(text), std::mem::take(syl));
            }
        };
        for (c, s) in committed.chars().zip(syllables) {
            match s {
                Some(s) if crate::mixed::is_cjk(c) => {
                    text.push(c);
                    syl.push(s.clone());
                }
                _ => flush(&mut text, &mut syl),
            }
        }
        flush(&mut text, &mut syl);
    }

    /// 送給 chewing 之前，依按鍵更新目前音節的原始按鍵；回傳這個鍵是否完成一個音節
    fn track_raw(&mut self, ev: &KeyEvent, was_selecting: bool) -> bool {
        match ev.key {
            Key::Char(c) if !ev.mods.shift && !was_selecting => {
                if is_tone(c) {
                    self.complete_segment();
                    if let Some(keys) = &mut self.last_keys {
                        keys.push(c as char);
                    }
                    return true;
                } else {
                    if self.raw.is_empty() {
                        self.raw_english_ok = self.english_position();
                    }
                    self.raw.push(c as char);
                    self.english_alt = None;
                }
            }
            // 有音節在組時空白 = 一聲，音節完成
            Key::Space if !was_selecting && self.editor.entering_syllable() => {
                self.complete_segment();
                return true;
            }
            Key::Space => {}
            // ↓ 開候選窗：保留英文選項
            Key::Down if !was_selecting => {}
            Key::Backspace => {
                self.raw.pop();
                self.english_alt = None;
            }
            // 候選窗中的操作（翻頁、選擇框移動）不影響英文選項
            _ if was_selecting => {}
            _ => {
                self.raw.clear();
                self.english_alt = None;
            }
        }
        false
    }

    /// 還沒按空白的字（注音、顯示成字母的按鍵）按 Backspace：整個清掉（使用者規格：以空白判斷輸入完成）
    fn clear_syllable(&mut self) {
        self.english_alt = None;
        self.raw.clear();
        self.editor.cancel_entering_syllable();
    }

    /// 緊接在游標前、沒有空白的一段英數字與半形符號
    fn latin_run(&self) -> String {
        let symbols = &self.editor.symbols()[..self.editor.cursor()];
        let run: Vec<char> = symbols
            .iter()
            .rev()
            .map_while(|s| s.to_char())
            .filter_map(|s| s.chars().next())
            .take_while(char::is_ascii_graphic)
            .collect();
        run.into_iter().rev().collect()
    }

    /// 還沒完成的英文單字按 Backspace：刪到上一個分隔的符號為止（`google.com` → `google.`），
    /// 游標前就是分隔的符號時只刪這個符號。回傳單字是不是還有剩
    ///
    /// `, . / ; -` 也是注音鍵，前面是英文單字才算分隔：打錯的注音（`f;e`）整段刪掉
    fn delete_word_part_before_cursor(&mut self) -> bool {
        let run = self.latin_run();
        let separator = |i: usize| {
            let c = run.as_bytes()[i];
            let word = run[..i]
                .rsplit(|c: char| !c.is_ascii_alphanumeric())
                .next()
                .unwrap_or_default();
            c.is_ascii_punctuation()
                && (!crate::mixed::is_bopomofo_key(c) || self.engine.is_plain_english(word))
        };
        let keep = match run.len().checked_sub(1) {
            Some(last) if separator(last) => last,
            _ => (0..run.len())
                .rev()
                .find(|&i| separator(i))
                .map_or(0, |i| i + 1),
        };
        self.delete_before_cursor(run.len() - keep);
        keep > 0
    }

    /// 音節完成：候選窗要附上的另一個選項 —— 自訂縮寫的詞優先，其次是英文單字
    fn complete_segment(&mut self) {
        let raw = std::mem::take(&mut self.raw);
        self.last_keys = (!raw.is_empty()).then(|| raw.clone());
        self.english_alt = self.engine.abbreviation(&raw).or_else(|| {
            (self.mixed.english_candidate
                && self.raw_english_ok
                && self.engine.english_candidate(&raw))
            .then(|| self.cased(&raw))
        });
    }

    pub fn process_key(&mut self, ev: &KeyEvent) -> KeyResult {
        if !ev.released {
            self.caps_lock = ev.mods.caps_lock;
        }
        let mut r = KeyResult::default();
        let mut commit = String::new();
        self.last_shape =
            (!self.editor.is_empty()).then(|| (self.editor.display(), self.syllables()));

        // 重新選字中按 Esc（沒有在選字、打注音）：放棄修改，原文送回去（不做繁簡轉換）
        if ev.key == Key::Esc
            && !ev.released
            && !self.editor.is_selecting()
            && !self.editor.entering_syllable()
            && self.emoji.is_none()
            && let Some(original) = self.reconvert_original.take()
        {
            self.editor.clear();
            self.picks.clear();
            self.last_char = original.chars().last();
            r.eaten = true;
            let mut r = self.finish(r, String::new());
            r.commit = Some(original);
            return r;
        }

        // 遊戲模式下 Shift 不切換中英
        if self.shift.observe(ev) && self.game_mode() == GameMode::Off {
            if self.editor.is_empty() || self.emoji.is_some() {
                let text = self.flush();
                self.join(&mut commit, &text);
            } else {
                // 組字中只切換中英、不送出：英文與數字接著放進組字區（「第」Shift「6」Shift「章」）
                self.end_latin_word();
                self.english_word = false;
                if self.editor.is_selecting() {
                    let _ = self.editor.cancel_selecting();
                }
                self.editor.cancel_entering_syllable();
                self.raw.clear();
                self.english_alt = None;
            }
            self.mode = self.mode.toggled();
            r.mode_changed = Some(self.mode);
        }

        if self.test_key(ev) {
            r.eaten = true;
            if self.reading.is_some() {
                self.reading_key(ev);
                return self.finish(r, commit);
            }
            if self.output_menu.is_some() {
                if !ev.released {
                    self.output_menu_key(ev);
                }
                return self.finish(r, commit);
            }
            // 剛打的按鍵順序：選字、↑ ↓ 之後還記得，按了別的鍵就忘記
            if !self.editor.is_selecting() && !matches!(ev.key, Key::Up | Key::Down | Key::Esc) {
                self.last_keys = None;
            }
            if ev.key == Key::Up
                && !ev.mods.shift
                && !ev.mods.has_command_modifier()
                && !self.editor.is_selecting()
                && self.emoji.is_none()
                && self.ai_suggestion().is_none()
                && self.cycle_output()
            {
                return self.finish(r, commit);
            }
            // Enter 送出整句之前：確認這次的選字修正
            if ev.key == Key::Enter
                && !ev.mods.shift
                && !self.editor.is_selecting()
                && self.emoji.is_none()
                && self.ai_suggestion().is_none()
            {
                self.learn_corrections();
            }
            // 正在打的注音（還沒按空白）：Backspace 整個清掉（「相ㄑㄧㄣ」→「相」）；
            // Enter 連同注音符號一起送出（「我ㄍㄟ」→「我ㄍㄟ」）
            let pending_syllable = !ev.mods.has_command_modifier()
                && self.emoji.is_none()
                && self.ai_suggestion().is_none()
                && self.editor.entering_syllable()
                && !self.editor.is_selecting();
            if pending_syllable && ev.key == Key::Backspace {
                self.clear_syllable();
                return self.finish(r, commit);
            }
            // 英文模式組字中、還沒按空白的單字：Backspace 整個刪掉；移動游標或 Delete 就算完成
            if self.mode == InputMode::English
                && !ev.released
                && !ev.mods.has_command_modifier()
                && !self.editor.is_selecting()
            {
                match ev.key {
                    Key::Backspace
                        if !ev.mods.shift
                            && !self.latin_word.is_empty()
                            && self.letters_before(self.editor.cursor())
                                >= self.latin_word.len() =>
                    {
                        for _ in 0..self.latin_word.len() {
                            self.chewing_key(Key::Backspace);
                        }
                        self.latin_word.clear();
                        return self.finish(r, commit);
                    }
                    Key::Left | Key::Right | Key::Home | Key::End | Key::Delete => {
                        self.end_latin_word()
                    }
                    _ => {}
                }
            }
            if pending_syllable && ev.key == Key::Enter && !ev.mods.shift {
                // chewing 的 Enter 先把注音變成組字區裡的符號，下面再照常送出整句
                self.chewing_key(Key::Enter);
                self.raw.clear();
                self.english_alt = None;
            }
            if ev.key == Key::Down && !self.editor.is_selecting() && self.emoji.is_none() {
                self.ai = None;
                // 中文字選字，其他的列出可以換成的樣子；chewing 在符號上開的是符號分類選單，不用它
                if !self.open_output_menu()
                    && !self.editor.entering_syllable()
                    && self
                        .select_target()
                        .is_some_and(|i| self.editor.symbols()[i].to_syllable().is_some())
                {
                    self.start_select();
                }
                return self.finish(r, commit);
            }
            if self.english_word_key(ev) || self.ai_key(ev, &mut commit) {
            } else if self.emoji.is_some() {
                self.emoji_key(ev, &mut commit);
            } else if self.symbol_prefix_key(ev, &mut r) {
            } else if self.hotkeys.symbols.matches(ev) && self.chinese_hotkey(ev) {
                // chewing 的符號選單
                self.editor.process_keyevent(ascii_event(b'`'));
            } else if self.hotkeys.ai.matches(ev) && self.chinese_hotkey(ev) {
                r.notice = Some(self.request_ai(&mut r.ai_request));
            } else if self.hotkeys.emoji.matches(ev) && self.chinese_hotkey(ev) {
                r.notice = self.open_emoji();
            } else if self.hotkeys.composition_bar.matches(ev) {
                r.toggle_composition_bar = true;
            } else if self.hotkeys.reconvert.matches(ev) && !self.is_composing() {
                r.reconvert = true;
            } else if self.hotkeys.game_mode.matches(ev) {
                let text = self.flush();
                self.join(&mut commit, &text);
                r.toggle_game = true;
            } else if let Some((letters, word)) = self.abbrev_key(ev) {
                self.editor.cancel_entering_syllable();
                for _ in 0..letters {
                    self.chewing_key(Key::Backspace);
                }
                // 換成中文詞：前面用來隔開的空白一起拿掉（「我 tw」→「我台灣」）
                let c = self.editor.cursor();
                if word.chars().next().is_some_and(crate::mixed::is_cjk)
                    && c > 0
                    && self.sym_space(c - 1)
                {
                    self.chewing_key(Key::Backspace);
                }
                self.raw.clear();
                self.english_alt = None;
                self.latin_word.clear();
                self.insert_latin(&word);
            } else if let Some(text) = self.latin_in_composition(ev) {
                self.track_latin(&text);
                self.insert_latin(&text);
            } else if self.hotkeys.forget.matches(ev)
                && let Some(word) = self.english_word_at_cursor()
            {
                // 組字區中游標停在英文單字上：之後不再把它當英文
                self.engine.forget_english(&word);
                r.notice = Some(format!("不再當英文：{word}"));
            } else if self.mode == InputMode::English && self.editor.is_empty() {
                // 只有 E（盤古之白）會走到這裡
                if let Some(c) = self.space_before_latin(ev) {
                    commit.push(' ');
                    commit.push(c);
                }
            } else if self.hotkeys.width.matches(ev) && self.chinese_hotkey(ev) {
                self.width = self.width.toggled();
                self.engine.set_width(self.width);
                r.width_changed = Some(self.width);
            } else if self.hotkeys.output.matches(ev) && self.chinese_hotkey(ev) {
                self.output = self.output.toggled();
                r.output_changed = Some(self.output);
            } else if let Some(word) = self.auto_english(ev).filter(|_| ev.key == Key::Space) {
                // C：英文單字與使用者按的空白都放進組字區
                self.editor.cancel_entering_syllable();
                self.raw.clear();
                self.insert_latin(&format!("{word} "));
            } else if self.word_key(ev) || self.extras_key(ev, &mut commit) {
            } else if let Key::Numpad(c) = ev.key
                && !self.editor.is_empty()
                && !self.editor.is_selecting()
                && !self.editor.entering_syllable()
            {
                // 組字中的數字鍵盤：放進組字區（「第 6 章」整句一起選字、送出）
                self.insert_latin(&(c as char).to_string());
            } else if self.interrupts_syllable(ev) {
                // 英文優先：音節的按鍵就是英文，這個鍵接在後面（my_name、myName）。
                // 中文優先，或右 Alt 的中文符號：提示，不打斷注音
                if self.mixed.english == EnglishWords::EnglishFirst
                    && !ev.mods.has_command_modifier()
                    && !self.raw.is_empty()
                {
                    let keys = std::mem::take(&mut self.raw);
                    self.start_english_word(&keys, false);
                    self.english_word_key(ev);
                } else {
                    r.bell = true;
                }
            } else if let Some(text) = self.direct_text(ev) {
                let ascii = text.bytes().all(|b| b.is_ascii_punctuation());
                if (!ascii || !self.editor.is_empty()) && !self.editor.is_selecting() {
                    // 符號放進組字區：全形符號一律放（和 chewing 的中文標點一致），半形符號只在組字中放
                    self.insert_latin(&text);
                } else {
                    // 組字中先送出組字，順序才正確
                    let composed = self.flush();
                    self.join(&mut commit, &composed);
                    self.join(&mut commit, &text);
                }
            } else if let Some(tone) = self.lone_tone(ev) {
                // 沒有在打注音時按聲調鍵：直接是那個符號（chewing 會把它留在注音區等下一個鍵）。
                // 組字區是空的就直接送出；有字時放進組字區，和前面的字一起送出、順序才對
                if self.editor.is_empty() {
                    self.join(&mut commit, tone);
                } else {
                    // 游標前連續的單音換回注音，接上聲調：ㄐ醫恩 + ˇ → ㄐㄧㄣˇ
                    let sounds = self.single_sounds_before_cursor();
                    for _ in 0..sounds.chars().count() {
                        self.chewing_key(Key::Backspace);
                    }
                    self.insert_latin(&format!("{sounds}{tone}"));
                }
                r.eaten = true;
            } else if let Some(notice) = self.learning_key(ev) {
                r.notice = Some(notice);
            } else if !self.navigate_candidates(ev) {
                let was_selecting = self.editor.is_selecting();
                let key = match ev.key {
                    Key::Numpad(c) => Key::Char(c),
                    k => k,
                };
                let len_before = self.editor.len();
                let was_entering = self.editor.entering_syllable();
                let raw_before = self.raw.clone();
                if self.english_first_start(ev, was_selecting) {
                    let mut keys = std::mem::take(&mut self.raw);
                    if let Key::Char(c) = key {
                        keys.push(c as char);
                    }
                    self.start_english_word(&keys, false);
                    let text = self.take_commit();
                    self.join(&mut commit, &text);
                    return self.finish(r, commit);
                }
                let completed = self.track_raw(ev, was_selecting);
                match to_chewing(key, ev.mods) {
                    Some(chewing_ev) => {
                        let was_composing = self.is_composing();
                        let behavior = self.editor.process_keyevent(chewing_ev);
                        // 音節組不成字（例如 ㄍㄧˇ）：chewing 保留注音（含聲調）讓使用者修正，這裡加上提示音
                        // 注意：組字超過 39 字時 chewing 會自動送出前面的字，長度一樣不變，
                        // 所以還要確認這次沒有自動送出
                        if completed
                            && was_entering
                            && self.editor.entering_syllable()
                            && self.editor.len() == len_before
                            && self.editor.display_commit().is_empty()
                        {
                            if self.mixed.english == EnglishWords::EnglishFirst
                                && self.mode == InputMode::Chinese
                            {
                                // 英文優先：組不成字（ㄍㄧˇ）就是英文，聲調鍵是字元本身；空白結束這個單字
                                let mut keys = raw_before;
                                let ended = key == Key::Space;
                                match key {
                                    Key::Char(c) => keys.push(c as char),
                                    Key::Space => keys.push(' '),
                                    _ => {}
                                }
                                self.start_english_word(&keys, ended);
                                if ended {
                                    self.commit_if_only_latin();
                                }
                                r.eaten = true;
                                let text = self.take_commit();
                                self.join(&mut commit, &text);
                                return self.finish(r, commit);
                            }
                            // 原始按鍵維持和畫面上的注音一致（聲調鍵也留著）
                            self.raw = raw_before;
                            if let Key::Char(c) = key {
                                self.raw.push(c as char);
                            }
                            self.english_alt = None;
                            r.bell = true;
                        } else if completed && self.editor.len() != len_before + 1 {
                            self.english_alt = None;
                        }
                        r.eaten = was_composing || behavior != EditorKeyBehavior::Ignore;
                        // 翻頁、重新開啟或關閉候選窗後，選擇框回到第一個
                        self.highlight = 0;
                    }
                    None => r.eaten = false,
                }
            }
            let text = self.take_commit();
            self.join(&mut commit, &text);
            if !self.is_composing() {
                self.raw.clear();
                self.english_alt = None;
                self.english_word = false;
            }
        }
        if !r.eaten {
            self.observe_passthrough(ev);
        }

        let notice = self.editor.notification().to_owned();
        if !notice.is_empty() && r.notice.is_none() {
            r.notice = Some(self.added_phrase_notice(&notice));
        }
        self.finish(r, commit)
    }

    /// chewing 的加詞提示（Shift + ← / → 選範圍 + Enter）：加入的詞設為優先，提示改清楚
    fn added_phrase_notice(&self, notice: &str) -> String {
        let (word, existed) = match (notice.strip_prefix("加入："), notice.strip_prefix("已有："))
        {
            (Some(w), _) => (w, false),
            (_, Some(w)) => (w, true),
            _ => return notice.to_owned(),
        };
        let word = word.trim();
        for p in self.engine.phrases().into_iter().filter(|p| p.word == word) {
            let _ = self.engine.set_phrase_state(
                &p.word,
                &p.bopomofo,
                crate::sync::PhraseState::Pinned,
                None,
            );
        }
        if existed {
            format!("已設為優先：{word}")
        } else {
            format!("已加入詞庫：{word}")
        }
    }

    fn finish(&mut self, mut r: KeyResult, commit: String) -> KeyResult {
        if !self.editor.is_selecting() {
            self.expanded = false;
            self.extras_page = false;
            self.menu = None;
            self.select_rear = false;
            // 沒選字就結束（Esc、切換中英…）：游標回到按 ↓ 之前的位置
            if let Some(origin) = self.select_origin.take() {
                self.move_cursor_to(origin);
            }
        } else if self.menu.is_none() {
            self.build_menu();
        }
        if !commit.is_empty() {
            self.last_char = commit.chars().last();
            self.recent.push_str(&commit);
            let extra = self.recent.chars().count().saturating_sub(RECENT_MAX);
            if extra > 0 {
                let cut = self.recent.char_indices().nth(extra).map_or(0, |(i, _)| i);
                self.recent.drain(..cut);
            }
            r.commit = Some(self.convert(&commit));
        }
        if self.editor.is_empty() {
            self.reconvert_original = None;
        }
        r.preedit = self.preedit();
        r.candidates = self.candidates();
        r
    }

    /// 候選窗開啟時的操作（候選清單由 ZCT 管理，見 [`Menu`]）
    ///
    /// - ↑ / ↓：移動選擇框，超出本頁就換頁
    /// - ← / →（空白、PageUp / PageDown）：換頁並展開成多欄（與微軟新注音相同），選擇框停在同一行
    /// - Enter / 數字：選字
    /// - 其他鍵（Esc 取消…）交給 chewing
    fn navigate_candidates(&mut self, ev: &KeyEvent) -> bool {
        if !self.editor.is_selecting() || ev.mods.shift || self.extras_page {
            return false;
        }
        let per_page = self.per_page;
        let Some(menu) = self.menu.as_mut() else {
            return false;
        };
        let len = menu.items.len();
        if len == 0 {
            return false;
        }
        let pages = len.div_ceil(per_page);
        let page = menu.sel / per_page;
        let page_len = |p: usize| (len - p * per_page).min(per_page);
        match ev.key {
            Key::Up => menu.sel = if menu.sel == 0 { len - 1 } else { menu.sel - 1 },
            Key::Down => menu.sel = (menu.sel + 1) % len,
            Key::Left | Key::Right | Key::Space | Key::PageUp | Key::PageDown => {
                let forward = matches!(ev.key, Key::Right | Key::Space | Key::PageDown);
                let row = menu.sel % per_page;
                let to = if forward {
                    (page + 1) % pages
                } else {
                    (page + pages - 1) % pages
                };
                menu.sel = to * per_page + row.min(page_len(to) - 1);
                self.expanded = pages > 1;
            }
            Key::Enter => {
                let i = menu.sel;
                self.select_menu(i);
            }
            Key::Char(c) | Key::Numpad(c) if c.is_ascii_digit() => {
                let d = (c - b'0') as usize;
                let row = if d == 0 { 9 } else { d - 1 };
                if row < page_len(page) {
                    self.select_menu(page * per_page + row);
                }
            }
            _ => return false,
        }
        true
    }

    /// 選取候選清單第 `i` 項：換算回 chewing 的（詞長那一組, 頁, 索引）後選字
    fn select_menu(&mut self, i: usize) {
        let pick = self.pick_at(i);
        if self.choose_menu(i) {
            self.record_pick(pick);
        }
    }

    /// 選第 i 個候選；沒有這個候選回傳 false
    fn choose_menu(&mut self, i: usize) -> bool {
        let Some(menu) = self.menu.as_ref() else {
            return false;
        };
        let Some(item) = menu.items.get(i).cloned() else {
            return false;
        };
        match item.kind {
            MenuKind::English => self.apply_english(),
            MenuKind::Word { group, index } => {
                let per_page = self.per_page;
                let menu = self.menu.as_ref().expect("menu");
                let offset = |g: usize, p: usize| menu.pages[..g].iter().sum::<usize>() + p;
                let total: usize = menu.pages.iter().sum();
                let (g, p) = menu.pos;
                let target = offset(group, index / per_page);
                let presses = (target + total - offset(g, p)) % total.max(1);
                for _ in 0..presses {
                    self.chewing_key(Key::Down);
                }
                let n = item.word.chars().count();
                let begin = self.phrase_start(n);
                let origin = self.select_origin.take();
                let _ = self.editor.select(index % per_page);
                let to = match self.after_select {
                    AfterSelect::Forward => begin + n,
                    AfterSelect::Stay => origin.unwrap_or(begin + n),
                    AfterSelect::Backward => begin,
                };
                self.move_cursor_to(to);
            }
        }
        self.menu = None;
        self.highlight = 0;
        true
    }

    /// 選字開始：依序走過 chewing 每一種詞長的候選（長的詞在前、單字在後），合併成一份清單
    ///
    /// 單字依常用程度排序（固頂或學到的字仍在最前），隱藏簡體字。
    fn build_menu(&mut self) {
        let mut groups: Vec<Vec<String>> = Vec::new();
        let mut pages: Vec<usize> = Vec::new();
        let mut wrapped = false;
        for _ in 0..12 {
            let Ok(all) = self.editor.all_candidates() else {
                break;
            };
            if groups.first() == Some(&all) {
                wrapped = true;
                break;
            }
            let n = self.editor.total_page().unwrap_or(1).max(1);
            groups.push(all);
            pages.push(n);
            // chewing：最後一頁再按 ↓ 換到下一種詞長
            for _ in 0..n {
                self.chewing_key(Key::Down);
            }
        }
        let anchor = self.editor.cursor();
        let symbols = self.editor.symbols();
        let mut items = Vec::new();
        for (group, words) in groups.iter().enumerate() {
            let mut entries: Vec<(usize, &String)> = words.iter().enumerate().collect();
            let syl = |w: &str| -> Option<Vec<chewing::zhuyin::Syllable>> {
                let n = w.chars().count();
                let start = self.phrase_start(n);
                symbols
                    .get(start..start + n)?
                    .iter()
                    .map(|s| s.to_syllable())
                    .collect()
            };
            // 只顯示繁體：含有只屬於簡體的字（机、烛…）的候選都不出現
            entries.retain(|(_, w)| w.chars().all(|c| self.engine.simplified_only(c).is_none()));
            let single = entries.first().is_some_and(|(_, w)| w.chars().count() == 1);
            if single
                && let Some(reading) =
                    syl(&entries[0].1[..]).and_then(|v| v.first().map(|s| s.to_string()))
            {
                // 使用者加權的（固頂、學到的）在前；其餘依常用程度的數量級分組，
                // 同一級維持 chewing 的順序（企 86884 / 氣 86740 同級 → 仍是「氣」在前；
                // 重 40186 比 蟲 7618 高一級 → 「重」往前）
                entries.sort_by_key(|(i, w)| {
                    let boost = syl(w)
                        .and_then(|s| self.engine.boost_of(&s, w))
                        .filter(|&b| b > crate::engine::PhraseEntry::NORMAL)
                        .unwrap_or(0);
                    let c = w.chars().next().unwrap_or_default();
                    let tier = (self.engine.char_usage(c, &reading) + 1).ilog10();
                    (std::cmp::Reverse(boost), std::cmp::Reverse(tier), *i)
                });
            }
            items.extend(entries.into_iter().map(|(index, w)| MenuItem {
                word: w.clone(),
                kind: MenuKind::Word { group, index },
            }));
        }
        // 目前畫面上正在選的那個詞（或字）排第一：打開選單直接按 Enter 不會改掉原本的內容
        //（犒 → 犒、靠…；天氣 → 天氣、…；游標在詞中間時是那個單字）
        let rear = self.select_rear;
        let current = self
            .editor
            .intervals()
            .find(|it| {
                if rear {
                    it.end == anchor + 1
                } else {
                    it.start == anchor
                }
            })
            .map(|it| it.text.to_string())
            .or_else(|| self.editor.display().chars().nth(anchor).map(String::from));
        if let Some(current) = current
            && let Some(i) = items.iter().position(|it| it.word == current)
        {
            let it = items.remove(i);
            items.insert(0, it);
        }
        // B：英文選項放在第一頁最後一格
        if self.english_applicable()
            && let Some(w) = &self.english_alt
        {
            let at = (self.per_page - 1).min(items.len());
            items.insert(
                at,
                MenuItem {
                    word: w.clone(),
                    kind: MenuKind::English,
                },
            );
        }
        let pos = if wrapped {
            (0, 0)
        } else {
            (groups.len() % pages.len().max(1), 0)
        };
        self.menu = Some(Menu {
            items,
            pages,
            pos,
            sel: 0,
        });
    }

    /// 候選窗最後一頁的額外選項：Emoji（以第一個候選詞為關鍵字）與整段注音
    fn extras(&self) -> Vec<Extra> {
        if !self.editor.is_selecting() {
            return Vec::new();
        }
        let mut out: Vec<Extra> = Vec::new();
        if let Some(word) = self.first_word() {
            let emoji = self.engine.emoji();
            if !emoji.is_empty() {
                out.extend(
                    emoji
                        .search(&word)
                        .into_iter()
                        .take(self.per_page.saturating_sub(1))
                        .map(Extra::Emoji),
                );
            }
        }
        let bopomofo = self.bopomofo_text();
        if !bopomofo.is_empty() {
            out.push(Extra::Bopomofo(bopomofo));
        }
        out
    }

    /// 整段組字的注音文字：音節之間以空白分隔，英文與符號保留原樣
    fn bopomofo_text(&self) -> String {
        let mut out = String::new();
        let mut prev_syllable = false;
        for sym in self.editor.symbols() {
            match sym.to_syllable() {
                Some(syl) => {
                    if prev_syllable {
                        out.push(' ');
                    }
                    out.push_str(&syl.to_string());
                    prev_syllable = true;
                }
                None => {
                    out.push_str(&sym.to_char().unwrap_or_default());
                    prev_syllable = false;
                }
            }
        }
        out
    }

    /// 額外選項頁的按鍵：Tab 在候選與額外頁之間切換；數字 / Enter 選取
    fn extras_key(&mut self, ev: &KeyEvent, commit: &mut String) -> bool {
        if !self.editor.is_selecting() || ev.mods.shift {
            return false;
        }
        let extras = self.extras();
        if extras.is_empty() {
            self.extras_page = false;
            // 沒有額外選項時 Tab 什麼都不做（不要交給 chewing）
            return ev.key == Key::Tab;
        }
        if ev.key == Key::Tab {
            self.extras_page = !self.extras_page;
            self.highlight = 0;
            return true;
        }
        if !self.extras_page {
            return false;
        }
        let pick = match ev.key {
            // ← → 回到候選字
            Key::Left | Key::Right | Key::PageUp | Key::PageDown => {
                self.extras_page = false;
                self.highlight = 0;
                return true;
            }
            Key::Up => {
                self.highlight = self.highlight.saturating_sub(1);
                return true;
            }
            Key::Down => {
                self.highlight = (self.highlight + 1).min(extras.len() - 1);
                return true;
            }
            Key::Esc => {
                self.extras_page = false;
                return false;
            }
            Key::Enter => Some(self.highlight),
            Key::Char(c) | Key::Numpad(c) if c.is_ascii_digit() => {
                let d = (c - b'0') as usize;
                Some(if d == 0 { 9 } else { d - 1 })
            }
            _ => return true,
        };
        let Some(extra) = pick.and_then(|i| extras.get(i)).cloned() else {
            return true;
        };
        let text = match extra {
            // Emoji 取代游標處的詞（第一個候選詞的長度）
            Extra::Emoji(e) => {
                let chars: Vec<char> = self.editor.display().chars().collect();
                let n = self.first_word().map_or(1, |w| w.chars().count());
                let start = self.phrase_start(n).min(chars.len());
                let end = (start + n).min(chars.len());
                let before: String = chars[..start].iter().collect();
                let after: String = chars[end..].iter().collect();
                format!("{before}{e}{after}")
            }
            Extra::Bopomofo(b) => b,
        };
        self.extras_page = false;
        self.editor.clear();
        self.raw.clear();
        self.english_alt = None;
        self.highlight = 0;
        self.join(commit, &text);
        true
    }

    /// 候選清單第一個詞（Emoji 關鍵字）
    fn first_word(&self) -> Option<String> {
        self.menu
            .as_ref()
            .and_then(|m| m.items.iter().find(|i| i.kind != MenuKind::English))
            .map(|i| i.word.clone())
    }

    /// 候選清單第 `index` 項：字、讀音，以及它是不是改掉了原本的字
    fn pick_at(&self, index: usize) -> Option<Pick> {
        let item = self.menu.as_ref()?.items.get(index)?;
        if item.kind == MenuKind::English {
            return None;
        }
        let word = item.word.clone();
        let n = word.chars().count();
        let start = self.phrase_start(n);
        let syllables: Vec<_> = self
            .editor
            .symbols()
            .get(start..start + n)?
            .iter()
            .map(|s| s.to_syllable())
            .collect::<Option<_>>()?;
        let current: String = self.editor.display().chars().skip(start).take(n).collect();
        Some(Pick {
            corrected: current != word,
            syllables,
            word,
        })
    }

    /// 選完字：改成和原本不同的字 = 自動選字錯了一次，送出時再確認要不要學
    fn record_pick(&mut self, pick: Option<Pick>) {
        if let Some(pick) = pick.filter(|p| p.corrected) {
            self.engine.record(0, 1);
            self.picks.push(pick);
        }
        self.engine.mark_dirty();
    }

    /// 送出前：還留在組字裡的修正各算一次（同一個修正兩次才學起來，見 `Engine::note_correction`）
    ///
    /// 單字修正和相鄰的詞一起學（重 + 開機 → 重開機），影響範圍最小；前後都沒有詞時才學單字。
    fn learn_corrections(&mut self) {
        if self.picks.is_empty() {
            return;
        }
        let picks = std::mem::take(&mut self.picks);
        let intervals: Vec<_> = self.editor.intervals().collect();
        let symbols = self.editor.symbols();
        let syllables_of =
            |it: &chewing::conversion::Interval| -> Option<Vec<chewing::zhuyin::Syllable>> {
                symbols
                    .get(it.start..it.end)?
                    .iter()
                    .map(|s| s.to_syllable())
                    .collect()
            };
        for pick in picks {
            let Some(i) = intervals.iter().position(|it| {
                *it.text == *pick.word && syllables_of(it).as_ref() == Some(&pick.syllables)
            }) else {
                continue; // 送出前又改掉了
            };
            if pick.word.chars().count() > 1 {
                self.engine.note_correction(&pick.syllables, &pick.word);
                continue;
            }
            let mut merged = false;
            let neighbors = [i.checked_sub(1).map(|p| (p, i)), Some((i, i + 1))];
            for (a, b) in neighbors.into_iter().flatten() {
                let (Some(x), Some(y)) = (intervals.get(a), intervals.get(b)) else {
                    continue;
                };
                let (Some(sx), Some(sy)) = (syllables_of(x), syllables_of(y)) else {
                    continue;
                };
                let other = if a == i { y } else { x };
                if !other.is_phrase || sx.len() + sy.len() > 4 {
                    continue;
                }
                let word = format!("{}{}", x.text, y.text);
                self.engine.note_correction(&[sx, sy].concat(), &word);
                merged = true;
            }
            if !merged {
                self.engine.note_correction(&pick.syllables, &pick.word);
            }
        }
    }

    /// 候選窗中的「忘記」「固頂」；回傳提示訊息
    fn learning_key(&mut self, ev: &KeyEvent) -> Option<String> {
        if !self.editor.is_selecting() {
            return None;
        }
        let forget = self.hotkeys.forget.matches(ev);
        let pin = self.hotkeys.pin.matches(ev);
        if !forget && !pin {
            return None;
        }
        let (syllables, word) = self.highlighted()?;
        if forget {
            self.engine.forget(&syllables, &word);
            Some(format!("已忘記：{}", self.convert(&word)))
        } else {
            // 先選字再加權：加權後候選順序會改變，選擇框的索引就不再指向同一個詞
            let i = self.menu.as_ref().map_or(0, |m| m.sel);
            self.select_menu(i);
            self.engine.pin(&syllables, &word);
            Some(format!("已設為優先：{}", self.convert(&word)))
        }
    }

    /// 選擇框所在的候選詞與它的讀音（候選詞從游標位置開始）
    fn highlighted(&self) -> Option<(Vec<chewing::zhuyin::Syllable>, String)> {
        let pick = self.pick_at(self.menu.as_ref()?.sel)?;
        Some((pick.syllables, pick.word))
    }

    fn chewing_key(&mut self, key: Key) {
        if let Some(ev) = to_chewing(key, Mods::NONE) {
            self.editor.process_keyevent(ev);
        }
    }

    /// 送出的文字：先把只屬於簡體的字換成繁體，簡體模式再整句轉成簡體
    fn convert(&self, text: &str) -> String {
        let text = self.engine.to_traditional(text);
        match (self.output, simplifier()) {
            (Output::Simplified, Some(cc)) => cc.convert(&text),
            _ => text,
        }
    }

    /// 送出目前所有組字內容（失焦、切換中英時使用）；回傳的是 chewing 原始（繁體）文字
    pub fn flush(&mut self) -> String {
        if self.editor.is_selecting() {
            let _ = self.editor.cancel_selecting();
        }
        self.learn_corrections();
        self.editor.cancel_entering_syllable();
        if !self.editor.is_empty() {
            let _ = self.editor.commit();
        }
        let text = self.take_commit();
        self.editor.clear();
        // 取消的音節的按鍵與英文單字狀態一起清掉，不然下一個鍵會接上剛才的按鍵（「.md」+「a」）
        self.raw.clear();
        self.english_alt = None;
        self.english_word = false;
        self.chosen = None;
        self.last_keys = None;
        text
    }

    /// 平台失焦時送出組字，套用與 Enter 相同的繁簡輸出轉換。
    pub fn flush_output(&mut self) -> String {
        let raw = self.flush();
        self.convert(&raw)
    }

    /// App 自己結束了組字（例如 Discord 改寫輸入框的內容）：組好的字照常送出，
    /// 打到一半的音節留著，下一個鍵接著打（不把按鍵字母或注音留在文件裡）
    pub fn composition_terminated(&mut self) -> KeyResult {
        let pending = if self.editor.entering_syllable() && !self.editor.is_selecting() {
            std::mem::take(&mut self.raw)
        } else {
            String::new()
        };
        let (english_word, raw_english_ok) = (self.english_word, self.raw_english_ok);
        let text = self.flush();
        self.reset();
        for c in pending.bytes() {
            self.chewing_key(Key::Char(c));
        }
        if self.editor.entering_syllable() {
            self.raw = pending;
            self.raw_english_ok = raw_english_ok;
        }
        // 英文優先的單字打到一半：接著打的還是英文
        self.english_word = english_word;
        self.finish(KeyResult::default(), text)
    }

    /// 丟棄組字內容與 Shift 狀態（App 中止組字時）
    pub fn reset(&mut self) {
        self.english_word = false;
        self.chosen = None;
        self.last_keys = None;
        self.editor.clear();
        self.shift.reset();
        self.highlight = 0;
        self.raw.clear();
        self.english_alt = None;
        self.last_char = None;
        self.emoji = None;
        self.reading = None;
        self.reconvert_original = None;
        self.ai = None;
        self.extras_page = false;
        self.latin_word.clear();
        self.shift_words.clear();
        self.picks.clear();
        self.menu = None;
        self.symbol_prefix = false;
        self.recent.clear();
        self.output_menu = None;
    }

    /// 切到別的輸入法再切回來（重新連線）：`on_focus = "remember"` 時沿用上次的中英狀態
    pub fn restore_mode(&mut self, mode: InputMode) {
        if self.eff.on_focus == OnFocus::Remember {
            self.mode = mode;
        }
    }

    /// 輸入焦點回到這個 context：依 `on_focus` 決定是否重設中英狀態
    pub fn focus(&mut self) {
        self.reset();
        if self.eff.on_focus == OnFocus::Reset {
            self.mode = self.eff.default_mode;
            self.width = match self.rule_width {
                Some(w) => w,
                None => self.engine.width().unwrap_or(self.eff.width),
            };
        }
    }

    /// 顯示按鍵字母：打字中的音節在組字區顯示成按下的字母，注音移到小視窗
    fn showing_keys(&self) -> bool {
        self.mixed.typing != TypingDisplay::Bopomofo
            && self.editor.entering_syllable()
            && !self.editor.is_selecting()
            && !self.raw.is_empty()
    }

    /// 打字時的小視窗：注音（開了「列出可能的字」時再加上這個注音常用的字）
    fn typing_popup(&self) -> Option<CandidatePage> {
        if !self.showing_keys() {
            return None;
        }
        let bopomofo = self.editor.syllable_buffer_display();
        let mut items = vec![bopomofo.clone()];
        if self.mixed.typing == TypingDisplay::KeysAndChars {
            let n = self.per_page.saturating_sub(1).max(1);
            items.extend(
                self.engine
                    .chars_for_syllable(&bopomofo, n)
                    .into_iter()
                    .map(String::from),
            );
        }
        Some(CandidatePage::display_only(items))
    }

    pub fn preedit(&self) -> Preedit {
        let converted: Vec<char> = self.editor.display().chars().collect();
        let syllable = if self.showing_keys() {
            self.cased(&self.raw)
        } else {
            self.editor.syllable_buffer_display()
        };
        // 前選中 chewing 的游標在詞的最後一個字上，畫面上的游標維持在按 ↓ 的位置
        let cursor = match self.select_origin {
            Some(origin) if self.select_rear => origin,
            _ => self.editor.cursor(),
        }
        .min(converted.len());
        // 自動轉換偶爾會選到只屬於簡體的字（手机）：一律顯示成繁體（一對一換字，位置不變）
        let before = self
            .engine
            .to_traditional(&converted[..cursor].iter().collect::<String>());
        let after = self
            .engine
            .to_traditional(&converted[cursor..].iter().collect::<String>());
        let shift = before.chars().count() + syllable.chars().count();
        // 選字目標：候選窗開啟時是正在選的詞；否則是 ↓ 會選的字（英文單字整個）—— 後選是游標後、前選是游標前；
        // 游標在最後（前選是最前面）或正在打注音時不標示（使用者可能根本不打算選字）
        let target = if self.editor.is_selecting() {
            let n = self
                .menu
                .as_ref()
                .and_then(|m| m.items.get(m.sel))
                .map_or(1, |i| i.word.chars().count());
            Some((self.phrase_start(n).min(converted.len()), n))
        } else if self.select_side == SelectSide::Before {
            (syllable.is_empty() && cursor > 0 && cursor < converted.len()).then(|| {
                let n = self
                    .letters_before(cursor)
                    .max(self.phrase_before(cursor))
                    .max(1);
                (cursor - n, n)
            })
        } else if syllable.is_empty() && cursor < converted.len() {
            // 英文單字、中文詞整個標示（← → 也是整個跳過）
            let n = self
                .letters_after(cursor)
                .max(self.phrase_after(cursor))
                .max(1);
            Some((shift, n))
        } else {
            None
        };
        Preedit {
            cursor: shift,
            text: format!("{before}{syllable}{after}"),
            target,
            len: converted.len(),
        }
    }

    pub fn candidates(&self) -> Option<CandidatePage> {
        if let Some(s) = self.ai_suggestion() {
            return Some(CandidatePage {
                items: vec![s.to_owned()],
                page: 0,
                total_pages: 1,
                highlight: 0,
                pinned: vec![false],
                ..Default::default()
            });
        }
        if let Some(pick) = &self.emoji {
            return Some(pick.page(self.per_page));
        }
        if let Some(pick) = &self.reading {
            return Some(pick.list.page(self.per_page));
        }
        if let Some(menu) = &self.output_menu {
            return Some(menu.list.page(self.per_page));
        }
        if !self.editor.is_selecting() {
            return self.typing_popup();
        }
        if self.extras_page {
            let extras = self.extras();
            if !extras.is_empty() {
                let items: Vec<String> = extras.iter().map(|e| e.label().to_owned()).collect();
                return Some(CandidatePage {
                    pinned: vec![false; items.len()],
                    items,
                    page: 0,
                    total_pages: 1,
                    highlight: self.highlight,
                    ..Default::default()
                });
            }
        }
        let menu = self.menu.as_ref()?;
        let per_page = self.per_page;
        let total_pages = menu.items.len().div_ceil(per_page).max(1);
        let page = menu.sel / per_page;
        let slice = &menu.items[(page * per_page).min(menu.items.len())
            ..((page + 1) * per_page).min(menu.items.len())];
        let symbols = self.editor.symbols();
        let pinned = slice
            .iter()
            .map(|it| {
                let n = it.word.chars().count();
                let start = self.phrase_start(n);
                it.kind != MenuKind::English
                    && symbols
                        .get(start..start + n)
                        .and_then(|s| {
                            s.iter()
                                .map(|s| s.to_syllable())
                                .collect::<Option<Vec<_>>>()
                        })
                        .and_then(|syl| self.engine.boost_of(&syl, &it.word))
                        .is_some_and(|b| b >= crate::engine::PhraseEntry::PINNED)
            })
            .collect();
        let (columns, first_column) = if self.expanded {
            expanded_columns(menu.items.iter().map(|i| &i.word), per_page, page)
        } else {
            (Vec::new(), 0)
        };
        Some(CandidatePage {
            items: slice.iter().map(|i| i.word.clone()).collect(),
            page,
            total_pages,
            highlight: menu.sel % per_page,
            pinned,
            columns,
            first_column,
        })
    }

    fn take_commit(&mut self) -> String {
        let text = self.editor.display_commit().to_owned();
        if !text.is_empty() {
            self.learn_shift_words(&text);
            self.remember_readings(&text);
            self.editor.ack();
            // chewing 送出時會更新學習紀錄（記憶體中），存檔交給服務程序
            self.engine.record(text.chars().count() as u64, 0);
        }
        text
    }
}

/// `text` 中有沒有完整的英文單字 `word`（前後不是英文字母）
fn contains_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphabetic())
            && !after.is_some_and(|c| c.is_ascii_alphabetic())
    })
}

/// 全半形初始值：App 規則明確指定 > 上次切換的狀態 > 設定檔預設
fn initial_width(opts: &SessionOptions, eff: &Effective) -> Width {
    match opts.rule.as_ref().and_then(|r| r.punctuation) {
        Some(w) => w,
        None => opts.engine.width().unwrap_or(eff.width),
    }
}

/// 一次選字：候選字、讀音，以及它是否改掉了原本的字
#[derive(Debug, Clone)]
struct Pick {
    syllables: Vec<chewing::zhuyin::Syllable>,
    word: String,
    corrected: bool,
}

/// 一段文字可以換成的樣子
#[derive(Debug, Clone)]
enum OutputForm {
    /// 組好的字與它的按鍵（一聲是空白）
    Char { keys: String, word: char },
    /// 還在打的音節
    Pending(String),
    /// 按鍵、注音、符號或英文
    Text(String),
}

/// ↑ ↓ 換輸出的那一段
#[derive(Debug, Clone)]
struct OutputChoice {
    /// 在組字區的位置
    at: usize,
    /// 游標在這一段裡面（或前面）的第幾個字；後面是 `None`
    inside: Option<usize>,
    forms: Vec<OutputForm>,
    /// 前幾種是 ↑ 輪流換的，其他只在 ↓ 的選單
    cycle: usize,
    now: usize,
    /// 原本是還在打的英文單字
    english_word: bool,
    /// 現在顯示的文字（還在打的音節是空的）與前後的文字
    shown: String,
    before: String,
    after: String,
}

impl OutputChoice {
    fn cursor(&self) -> usize {
        let len = self.shown.chars().count();
        self.at + self.inside.map_or(len, |n| n.min(len))
    }
}

/// ↓ 在文字上開的選單
#[derive(Debug)]
struct OutputMenu {
    choice: OutputChoice,
    /// 每一項是 `choice.forms` 的第幾個
    forms: Vec<usize>,
    list: ListPick,
}

/// 候選清單（選字中）：詞與單字合併成同一份，由 ZCT 自己翻頁與選擇
#[derive(Debug, Clone)]
struct Menu {
    items: Vec<MenuItem>,
    /// chewing 每一種詞長（長→短）的頁數；選字時用來換算要按幾次 ↓
    pages: Vec<usize>,
    /// chewing 目前停在（第幾種詞長, 第幾頁）
    pos: (usize, usize),
    /// 選擇框（清單中的絕對位置）
    sel: usize,
}

#[derive(Debug, Clone)]
struct MenuItem {
    word: String,
    kind: MenuKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuKind {
    /// chewing 第 `group` 種詞長的第 `index` 個候選
    Word { group: usize, index: usize },
    /// B：最後一個音節換成英文
    English,
}
