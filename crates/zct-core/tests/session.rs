//! Session 整合測試（需要先執行 scripts/fetch-dict.sh 下載詞庫）

use zct_core::config::{Config, InputMode};
use zct_core::{Key, KeyEvent, KeyResult, Mods, Session, SessionOptions, Side};

const DICT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/dict");

fn open_engine(dir: &std::path::Path) -> zct_core::Engine {
    zct_core::Engine::open(std::path::Path::new(DICT), dir)
        .expect("需要先執行 scripts/fetch-dict.sh")
}

struct Harness {
    s: Session,
    t: u64,
    /// 到目前為止送出的文字
    committed: String,
    _dir: tempfile::TempDir,
}

impl Harness {
    fn new() -> Harness {
        Harness::with_config(Config::default())
    }

    fn with_config(config: Config) -> Harness {
        Harness::with_rule(config, None)
    }

    fn with_rule(config: Config, rule: Option<zct_core::AppRule>) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let engine = std::sync::Arc::new(open_engine(&dir.path().join("learning")));
        Harness::with_engine(engine, config, rule, dir)
    }

    /// 一般的測試都關掉智慧選字（T0）：測的是 chewing 與輸入法本身的行為，不受模型版本影響。
    /// T0 的測試用 [`Harness::t0`]
    fn with_engine(
        engine: std::sync::Arc<zct_core::Engine>,
        mut config: Config,
        rule: Option<zct_core::AppRule>,
        dir: tempfile::TempDir,
    ) -> Harness {
        config.candidates.language_model = false;
        Harness::build(engine, config, rule, dir)
    }

    /// 開啟智慧選字；系統詞庫沒有 ngram.bin（例如 CI）時回傳 None，測試略過
    fn t0() -> Option<Harness> {
        if !std::path::Path::new(DICT).join("ngram.bin").exists() {
            eprintln!("沒有 ngram.bin，略過 T0 測試");
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        let engine = std::sync::Arc::new(open_engine(&dir.path().join("learning")));
        Some(Harness::build(engine, Config::default(), None, dir))
    }

    fn build(
        engine: std::sync::Arc<zct_core::Engine>,
        config: Config,
        rule: Option<zct_core::AppRule>,
        dir: tempfile::TempDir,
    ) -> Harness {
        let opts = SessionOptions {
            engine,
            config,
            rule,
        };
        Harness {
            s: Session::new(&opts).expect("需要先執行 scripts/fetch-dict.sh"),
            t: 1_000,
            committed: String::new(),
            _dir: dir,
        }
    }

    /// 按下並放開一個鍵，回傳按下時的結果
    fn press(&mut self, key: Key, mods: Mods) -> KeyResult {
        self.t += 30;
        let r = self.s.process_key(&KeyEvent::down(key, mods, self.t));
        self.committed
            .push_str(r.commit.as_deref().unwrap_or_default());
        self.t += 30;
        let up = self.s.process_key(&KeyEvent::up(key, mods, self.t));
        self.committed
            .push_str(up.commit.as_deref().unwrap_or_default());
        r
    }

    /// 畫面上的文字：已送出的加上組字區
    fn text(&self) -> String {
        format!("{}{}", self.committed, self.s.preedit().text)
    }

    /// 依美式鍵盤字元輸入（大千排列）；`^` 是 ↑
    fn type_str(&mut self, keys: &str) -> Vec<KeyResult> {
        keys.bytes()
            .map(|b| match b {
                b' ' => self.press(Key::Space, Mods::NONE),
                b'^' => self.press(Key::Up, Mods::NONE),
                c => self.press(Key::Char(c), Mods::NONE),
            })
            .collect()
    }

    fn tap_shift(&mut self) -> KeyResult {
        let k = Key::Shift(Side::Left);
        self.t += 30;
        self.s
            .process_key(&KeyEvent::down(k, Mods::shift(), self.t));
        self.t += 80;
        self.s.process_key(&KeyEvent::up(k, Mods::NONE, self.t))
    }
}

#[test]
fn types_sentence_and_commits_on_enter() {
    let mut h = Harness::new();
    // ㄊㄧㄢ ㄑㄧˋ
    let rs = h.type_str("wu0 fu4");
    assert!(rs.iter().all(|r| r.eaten));
    assert_eq!(h.s.preedit().text, "天氣");
    let r = h.press(Key::Enter, Mods::NONE);
    assert!(r.eaten);
    assert_eq!(r.commit.as_deref(), Some("天氣"));
    assert!(!h.s.is_composing());
}

#[test]
fn tone_key_alone_types_the_tone_mark() {
    // 沒有在打注音、組字區也是空的：聲調鍵直接送出符號，一次就好
    let mut h = Harness::new();
    assert!(
        h.s.test_key_down(&KeyEvent::down(Key::Char(b'3'), Mods::NONE, 1)),
        "Windows 先問：要吃掉，App 不會收到 3"
    );
    let r = &h.type_str("3")[0];
    assert!(r.eaten);
    assert_eq!(r.commit.as_deref(), Some("ˇ"));
    assert!(!h.s.is_composing(), "不留在組字區");
    for (key, mark) in [("4", "ˋ"), ("6", "ˊ"), ("7", "˙")] {
        assert_eq!(h.type_str(key)[0].commit.as_deref(), Some(mark));
    }

    // 句子中間也一樣；正在打的音節照常收聲調
    let mut h = Harness::new();
    h.type_str("s834");
    assert_eq!(h.s.preedit().text, "哪ˋ");
    h.type_str("s84");
    assert_eq!(h.s.preedit().text, "哪ˋ那");
}

#[test]
fn tone_key_in_english_mode_types_the_digit() {
    let mut h = Harness::new();
    h.tap_shift();
    let r = h.type_str("3");
    assert!(!r[0].eaten);
    assert!(!h.s.is_composing());
}

#[test]
fn preedit_shows_partial_bopomofo() {
    let mut h = Harness::new();
    h.type_str("wu");
    assert_eq!(h.s.preedit().text, "ㄊㄧ");
}

#[test]
fn ctrl_comma_passes_through_when_idle() {
    // P3：VS Code 的 Ctrl+, 不能被吃掉
    let mut h = Harness::new();
    let r = h.press(Key::Char(b','), Mods::ctrl());
    assert!(!r.eaten);
    assert_eq!(r.commit, None);
}

#[test]
fn ctrl_combo_passes_through_while_composing() {
    let mut h = Harness::new();
    h.type_str("wu0");
    let before = h.s.preedit();
    let r = h.press(Key::Char(b'c'), Mods::ctrl());
    assert!(!r.eaten);
    assert_eq!(h.s.preedit(), before);
}

#[test]
fn alt_and_meta_combos_pass_through() {
    let mut h = Harness::new();
    let alt = Mods {
        alt: true,
        ..Mods::NONE
    };
    let meta = Mods {
        meta: true,
        ..Mods::NONE
    };
    assert!(!h.press(Key::Char(b'f'), alt).eaten);
    assert!(!h.press(Key::Char(b'e'), meta).eaten);
}

#[test]
fn idle_navigation_keys_pass_through() {
    let mut h = Harness::new();
    for k in [
        Key::Space,
        Key::Enter,
        Key::Backspace,
        Key::Left,
        Key::Tab,
        Key::Esc,
    ] {
        assert!(!h.press(k, Mods::NONE).eaten, "{k:?}");
    }
}

#[test]
fn shift_tap_toggles_mode_and_english_passes_through() {
    let mut h = Harness::new();
    let r = h.tap_shift();
    assert_eq!(r.mode_changed, Some(InputMode::English));
    assert!(!h.press(Key::Char(b'a'), Mods::NONE).eaten);
    assert_eq!(h.tap_shift().mode_changed, Some(InputMode::Chinese));
    assert!(h.press(Key::Char(b'a'), Mods::NONE).eaten);
}

#[test]
fn shift_tap_keeps_composition_and_types_latin_into_it() {
    // 第 Shift 6 Shift 章：組字中切英文不送出，數字與英文放進組字區
    let mut h = Harness::new();
    h.type_str("2u4"); // 第
    let first = h.s.preedit().text;
    let r = h.tap_shift();
    assert_eq!(r.mode_changed, Some(InputMode::English));
    assert!(r.commit.is_none());
    assert!(h.press(Key::Char(b'6'), Mods::NONE).eaten);
    assert_eq!(h.s.preedit().text, format!("{first}6"));
    h.tap_shift();
    h.type_str("5; "); // ㄓㄤ
    let text = h.press(Key::Enter, Mods::NONE).commit.unwrap();
    assert!(
        text.starts_with(&format!("{first}6")) && text.chars().count() == 3,
        "{text}"
    );
}

#[test]
fn shift_tap_when_empty_still_toggles_without_composition() {
    let mut h = Harness::new();
    assert_eq!(h.tap_shift().mode_changed, Some(InputMode::English));
    assert!(
        !h.press(Key::Char(b'a'), Mods::NONE).eaten,
        "沒在組字時英文直接交給 App"
    );
}

#[test]
fn english_mode_in_composition_uppercase_space_and_enter() {
    let mut h = Harness::new();
    h.type_str("ji3"); // 我
    h.tap_shift();
    h.press(Key::Space, Mods::NONE);
    h.press(Key::Char(b'o'), Mods::shift());
    h.press(Key::Char(b'k'), Mods::NONE);
    assert_eq!(h.s.preedit().text, "我 Ok");
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("我 Ok")
    );
}

#[test]
fn english_only_at_start_or_after_space() {
    // 我love：中文後面沒有空白 → 不判斷英文
    let mut h = Harness::new();
    h.type_str("ji3love ");
    assert!(
        !h.s.preedit().text.contains("love"),
        "{}",
        h.s.preedit().text
    );
    // 開頭
    let mut h = Harness::new();
    h.type_str("hello ");
    assert_eq!(h.s.preedit().text, "hello ");
}

#[test]
fn shift_letter_does_not_toggle() {
    let mut h = Harness::new();
    let shift = Key::Shift(Side::Left);
    h.s.process_key(&KeyEvent::down(shift, Mods::shift(), 10));
    h.s.process_key(&KeyEvent::down(Key::Char(b'a'), Mods::shift(), 20));
    h.s.process_key(&KeyEvent::up(Key::Char(b'a'), Mods::shift(), 30));
    let r = h.s.process_key(&KeyEvent::up(shift, Mods::NONE, 40));
    assert_eq!(r.mode_changed, None);
    assert_eq!(h.s.mode(), InputMode::Chinese);
}

#[test]
fn default_mode_from_config() {
    let mut c = Config::default();
    c.input.default_mode = InputMode::English;
    let h = Harness::with_config(c);
    assert_eq!(h.s.mode(), InputMode::English);
}

#[test]
fn space_opens_candidates_and_digit_selects() {
    let mut h = Harness::new();
    h.type_str("wu0 fu4"); // 天氣
    h.press(Key::Left, Mods::NONE); // 游標移到「氣」前
    let r = h.press(Key::Down, Mods::NONE);
    let page = r.candidates.expect("候選窗");
    assert!(!page.items.is_empty());
    println!("candidates: {:?}", page.items);
    let pick = page.items[1].clone();
    let r = h.press(Key::Char(b'2'), Mods::NONE);
    assert!(r.candidates.is_none());
    assert!(
        h.s.preedit().text.contains(&pick),
        "{:?} {pick}",
        h.s.preedit()
    );
}

#[test]
fn test_key_has_no_side_effects() {
    let mut h = Harness::new();
    h.type_str("wu");
    let before = h.s.preedit();
    for _ in 0..3 {
        assert!(h.s.test_key(&KeyEvent::down(Key::Char(b'0'), Mods::NONE, 0)));
    }
    assert_eq!(h.s.preedit(), before);
}

#[test]
fn process_key_is_fast() {
    let mut h = Harness::new();
    let keys = "wu0 fu4 ";
    let start = std::time::Instant::now();
    let n = 200;
    for _ in 0..n {
        h.type_str(keys);
        h.press(Key::Esc, Mods::NONE);
        h.s.reset();
    }
    let per_key = start.elapsed() / (n * (keys.len() as u32 + 1) * 2);
    println!("每次事件平均 {per_key:?}");
}

#[test]
fn passthrough_keys_seen_by_test_key_down_cancel_shift_tap() {
    // 英文模式下按住 Shift 打字母：字母被放行（TSF 不會呼叫 OnKeyDown），放開 Shift 不能切換
    let mut c = Config::default();
    c.input.default_mode = InputMode::English;
    let mut h = Harness::with_config(c);
    let shift = Key::Shift(Side::Left);
    assert!(!h.s.test_key_down(&KeyEvent::down(shift, Mods::shift(), 10)));
    assert!(!h.s.test_key_down(&KeyEvent::down(Key::Char(b'a'), Mods::shift(), 20)));
    let r = h.s.process_key(&KeyEvent::up(shift, Mods::NONE, 40));
    assert_eq!(r.mode_changed, None);
}

fn ctrl() -> Mods {
    Mods {
        ctrl: true,
        ..Mods::NONE
    }
}

fn open_candidates_for_qi(h: &mut Harness) -> zct_core::CandidatePage {
    h.type_str("wu0 fu4"); // 天氣
    h.press(Key::Left, ctrl()); // 游標移到「氣」前（← 會跳過整個詞）
    h.press(Key::Down, Mods::NONE).candidates.expect("候選窗")
}

#[test]
fn arrow_keys_move_highlight_and_enter_selects_it() {
    let mut h = Harness::new();
    let page = open_candidates_for_qi(&mut h);
    assert_eq!(page.highlight, 0);
    let r = h.press(Key::Down, Mods::NONE);
    assert_eq!(r.candidates.as_ref().unwrap().highlight, 1);
    let r = h.press(Key::Down, Mods::NONE);
    assert_eq!(r.candidates.as_ref().unwrap().highlight, 2);
    let r = h.press(Key::Up, Mods::NONE);
    assert_eq!(r.candidates.as_ref().unwrap().highlight, 1);
    let r = h.press(Key::Enter, Mods::NONE);
    assert!(r.candidates.is_none());
    assert_eq!(r.commit, None, "Enter 在候選窗中只選字，不送出");
    assert_eq!(h.s.preedit().text, format!("天{}", page.items[1]));
}

#[test]
fn down_past_last_item_turns_page() {
    let mut h = Harness::new();
    let page = open_candidates_for_qi(&mut h);
    assert!(page.total_pages > 1);
    let mut r = None;
    for _ in 0..page.items.len() {
        r = Some(h.press(Key::Down, Mods::NONE));
    }
    let p = r.unwrap().candidates.unwrap();
    assert_eq!((p.page, p.highlight), (1, 0));
    let p = h.press(Key::Up, Mods::NONE).candidates.unwrap();
    assert_eq!((p.page, p.highlight), (0, page.items.len() - 1));
}

#[test]
fn cursor_moves_after_selected_phrase() {
    // 今天|天氣很好 選完「天氣」→ 游標停在「很」前
    let mut h = Harness::new();
    h.type_str("wu0 fu4"); // 天氣
    h.press(Key::Home, Mods::NONE);
    assert_eq!(h.s.preedit().cursor, 0);
    h.press(Key::Down, Mods::NONE).candidates.expect("候選窗");
    h.press(Key::Char(b'1'), Mods::NONE);
    assert_eq!(h.s.preedit().cursor, 2);
}

fn half(h: &mut Harness) {
    let r = h.press(Key::Space, Mods::shift());
    assert!(r.eaten);
    assert_eq!(r.width_changed, Some(zct_core::Width::Half));
}

#[test]
fn shift_space_toggles_width() {
    let mut h = Harness::new();
    half(&mut h);
    let r = h.press(Key::Space, Mods::shift());
    assert_eq!(r.width_changed, Some(zct_core::Width::Full));
}

#[test]
fn half_width_outputs_ascii_symbols() {
    let mut h = Harness::new();
    half(&mut h);
    let cases: &[(u8, bool, &str)] = &[
        (b';', true, ":"),
        (b',', true, "<"),
        (b'.', true, ">"),
        (b'/', true, "?"),
        (b'\'', true, "\""),
        (b'[', true, "{"),
        (b']', true, "}"),
        (b'[', false, "["),
        (b']', false, "]"),
        (b'\'', false, "'"),
        (b'1', true, "!"),
    ];
    for &(c, shift, want) in cases {
        let mods = if shift { Mods::shift() } else { Mods::NONE };
        let r = h.press(Key::Char(c), mods);
        assert!(r.eaten);
        assert_eq!(
            r.commit.as_deref(),
            Some(want),
            "{} shift={shift}",
            c as char
        );
    }
}

#[test]
fn half_width_keeps_bopomofo_keys() {
    // , . / ; - 不按 Shift 時仍是注音（ㄝ ㄡ ㄥ ㄤ ㄦ）
    let mut h = Harness::new();
    half(&mut h);
    let r = h.press(Key::Char(b';'), Mods::NONE);
    assert_eq!(r.commit, None);
    assert_eq!(h.s.preedit().text, "ㄤ");
}

#[test]
fn half_width_symbol_joins_composition() {
    let mut h = Harness::new();
    half(&mut h);
    h.type_str("wu0 fu4");
    let r = h.press(Key::Char(b'/'), Mods::shift());
    assert_eq!(r.commit, None);
    assert_eq!(h.s.preedit().text, "天氣?");
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("天氣?")
    );
}

#[test]
fn full_width_is_default() {
    let mut h = Harness::new();
    let r = h.press(Key::Char(b';'), Mods::shift());
    assert_eq!(r.commit, None);
    assert_eq!(h.s.preedit().text, "：");
}

#[test]
fn symbols_follow_keycaps_by_default() {
    let mut h = Harness::new();
    h.press(Key::Char(b'\''), Mods::NONE);
    h.press(Key::Char(b','), Mods::shift());
    let r = h.press(Key::Char(b'\''), Mods::shift());
    assert!(r.eaten && r.commit.is_none(), "全形符號放進組字區");
    assert_eq!(h.s.preedit().text, "＇＜＂");
}

fn symbol_keys(primary: PrimarySymbols, secondary: SecondarySymbols) -> Config {
    let mut c = Config::default();
    c.punctuation.primary = primary;
    c.punctuation.secondary = secondary;
    c
}

use zct_core::symbols::{PrimarySymbols, SecondarySymbols};

#[test]
fn chinese_symbol_style_and_its_half_width() {
    // 次要符號改用 ` + Shift 時，Shift + 鍵出中文標點
    let mut h = Harness::with_config(symbol_keys(
        PrimarySymbols::Backtick,
        SecondarySymbols::Layer,
    ));
    h.press(Key::Char(b'\''), Mods::NONE);
    h.press(Key::Char(b','), Mods::shift());
    h.press(Key::Char(b'\''), Mods::shift());
    assert_eq!(h.s.preedit().text, "、，；");
    h.press(Key::Enter, Mods::NONE);
    // 半形：同一個鍵的半形版（以前 Shift + , 會變成 <）
    h.press(Key::Space, Mods::shift());
    assert_eq!(h.s.width(), zct_core::Width::Half);
    h.type_str("wu0 fu4");
    h.press(Key::Char(b','), Mods::shift());
    h.press(Key::Char(b'.'), Mods::shift());
    assert_eq!(h.s.preedit().text, "天氣,.");
}

/// 半形時：沒經過 ` 的符號是半形（和英文鍵盤一樣），` 再按符號鍵還是全形
#[test]
fn backtick_symbols_stay_full_width_in_half_mode() {
    let mut h = Harness::new();
    h.press(Key::Space, Mods::shift());
    assert_eq!(h.s.width(), zct_core::Width::Half);
    h.press(Key::Char(b'\''), Mods::shift());
    h.press(Key::Char(b'9'), Mods::shift());
    h.press(Key::Char(b'['), Mods::NONE);
    h.type_str("`,`.`;");
    h.press(Key::Char(b'`'), Mods::NONE);
    h.press(Key::Char(b'/'), Mods::shift());
    assert_eq!(h.text(), "\"([，。；？");
}

#[test]
fn right_alt_follows_keycaps_for_every_key() {
    let ralt = Mods {
        alt: true,
        right_alt: true,
        ..Mods::NONE
    };
    let lalt = Mods {
        alt: true,
        ..Mods::NONE
    };
    // 預設關閉：右 Alt 組合鍵交給 App
    let mut h = Harness::new();
    assert!(!h.press(Key::Char(b','), ralt).eaten);
    let mut h = Harness::with_config(symbol_keys(
        PrimarySymbols::RightAlt,
        SecondarySymbols::Shift,
    ));
    assert!(!h.press(Key::Char(b','), lalt).eaten, "左 Alt 照常交給 App");
    h.type_str("wu0 ");
    assert!(h.press(Key::Char(b','), ralt).eaten);
    h.press(Key::Char(b'.'), ralt);
    h.press(Key::Char(b'1'), ralt);
    h.press(Key::Char(b'w'), ralt);
    h.press(
        Key::Char(b'['),
        Mods {
            shift: true,
            ..ralt
        },
    );
    h.press(
        Key::Char(b'='),
        Mods {
            shift: true,
            ..ralt
        },
    );
    assert_eq!(h.s.preedit().text, "天，。１ｗ｛＋");
    assert!(h.s.right_alt_enabled());
}

#[test]
fn backtick_then_key_types_the_keycap() {
    // 預設：` 再按一個鍵 → 那個鍵帽上的字元；Shift 照樣作用
    let mut h = Harness::new();
    assert!(!h.s.right_alt_enabled(), "預設不攔右 Alt");
    let r = h.press(Key::Char(b'`'), Mods::NONE);
    assert!(r.eaten && r.candidates.is_none(), "` 不再開符號選單");
    assert_eq!(h.s.preedit().text, "`", "等下一個鍵時看得到 `");
    h.press(Key::Char(b','), Mods::NONE);
    assert_eq!(h.s.preedit().text, "，");
    for (c, shift) in [
        (b'.', false),
        (b'1', false),
        (b';', false),
        (b'[', true),
        (b'`', false),
    ] {
        h.press(Key::Char(b'`'), Mods::NONE);
        h.press(Key::Char(c), if shift { Mods::shift() } else { Mods::NONE });
    }
    assert_eq!(h.s.preedit().text, "，。１；｛｀");
    // Shift + 鍵仍是次要符號
    h.press(Key::Char(b','), Mods::shift());
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("，。１；｛｀＜")
    );
}

#[test]
fn backtick_prefix_mid_sentence_and_with_other_keys() {
    let mut h = Harness::new();
    h.type_str("wu0 fu4");
    h.press(Key::Char(b'`'), Mods::NONE);
    h.press(Key::Char(b','), Mods::NONE);
    h.type_str("ji3");
    assert_eq!(h.s.preedit().text, "天氣，我");
    // ` 後面接不是字元的鍵：` 留著當一般字元
    h.press(Key::Char(b'`'), Mods::NONE);
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("天氣，我`")
    );
    // 注音打到一半按 `：提示，不打斷注音
    h.type_str("ji");
    assert!(h.press(Key::Char(b'`'), Mods::NONE).bell);
    h.press(Key::Char(b'3'), Mods::NONE);
    assert_eq!(h.s.preedit().text, "我");
}

#[test]
fn symbol_menu_hotkey_opens_chewing_menu() {
    let mut c = Config::default();
    c.hotkeys.symbols = zct_core::hotkey::Binding::key("ctrl+shift+/");
    let mut h = Harness::with_config(c);
    let r = h.press(
        Key::Char(b'/'),
        Mods {
            ctrl: true,
            shift: true,
            ..Mods::NONE
        },
    );
    assert!(r.eaten);
    assert!(r.candidates.is_some(), "符號選單");
}

#[test]
fn legacy_symbol_settings_are_converted() {
    let c = Config::parse("[punctuation]\nshift = \"chinese\"\nright_alt = true\n").unwrap();
    assert_eq!(
        c.punctuation.effective(),
        (PrimarySymbols::Both, SecondarySymbols::Layer)
    );
    let out = toml::to_string(&c).unwrap();
    assert!(!out.contains("right_alt"), "舊欄位不再寫出：{out}");
}

#[test]
fn shift_space_passes_through_in_english_mode() {
    let mut h = Harness::new();
    h.tap_shift();
    assert!(!h.press(Key::Space, Mods::shift()).eaten);
}

// ---- M3 ----

use zct_core::{AppRule, GameMode, Output};

fn rule(f: impl FnOnce(&mut AppRule)) -> Option<AppRule> {
    let mut r = AppRule::default();
    f(&mut r);
    Some(r)
}

#[test]
fn app_rule_sets_default_mode_and_width() {
    let h = Harness::with_rule(
        Config::default(),
        rule(|r| {
            r.default_mode = Some(InputMode::English);
            r.punctuation = Some(zct_core::Width::Half);
        }),
    );
    assert_eq!(h.s.mode(), InputMode::English);
    assert_eq!(h.s.width(), zct_core::Width::Half);
}

#[test]
fn game_mode_english_passes_everything_and_ignores_shift() {
    let mut h = Harness::with_rule(
        Config::default(),
        rule(|r| r.game_mode = Some(GameMode::English)),
    );
    assert!(!h.press(Key::Char(b'w'), Mods::NONE).eaten);
    assert!(!h.press(Key::Space, Mods::shift()).eaten);
    assert_eq!(h.tap_shift().mode_changed, None);
}

#[test]
fn game_mode_keep_allows_chinese_but_shift_does_not_toggle() {
    let mut h = Harness::with_rule(
        Config::default(),
        rule(|r| r.game_mode = Some(GameMode::Keep)),
    );
    assert_eq!(h.tap_shift().mode_changed, None);
    assert!(h.press(Key::Char(b'w'), Mods::NONE).eaten);
}

#[test]
fn game_hotkey_requests_toggle_in_any_mode() {
    let mut h = Harness::new();
    let ctrl_shift = Mods {
        ctrl: true,
        shift: true,
        ..Mods::NONE
    };
    let r = h.press(Key::F(12), ctrl_shift);
    assert!(r.eaten && r.toggle_game);
    // 進入全域遊戲模式後，快捷鍵仍然有效（才能關掉）
    h.s.set_global_game(true);
    assert!(!h.press(Key::Char(b'w'), Mods::NONE).eaten);
    assert!(h.press(Key::F(12), ctrl_shift).toggle_game);
}

#[test]
fn passthrough_keys_only_in_english_game_mode() {
    let mut h = Harness::new();
    assert_eq!(h.s.passthrough_keys(), None);
    h.s.set_global_game(true);
    let keys = h.s.passthrough_keys().expect("鎖定英文時可以直接放行");
    let ev = |key, mods| zct_core::KeyEvent::down(key, mods, 0);
    let ctrl_shift = Mods {
        ctrl: true,
        shift: true,
        ..Mods::NONE
    };
    // 關掉遊戲模式的快捷鍵仍然要交給服務程序
    assert!(keys.iter().any(|b| b.matches(&ev(Key::F(12), ctrl_shift))));
    assert!(
        !keys
            .iter()
            .any(|b| b.matches(&ev(Key::Char(b'w'), Mods::NONE)))
    );

    let keep = Harness::with_rule(
        Config::default(),
        rule(|r| r.game_mode = Some(GameMode::Keep)),
    );
    assert_eq!(keep.s.passthrough_keys(), None, "保持中英時還能打中文");
}

#[test]
fn simplified_output_shows_traditional_and_converts_on_commit() {
    // 簡體模式：組字區與候選窗一律顯示繁體，送出時整句轉成簡體
    let mut c = Config::default();
    c.input.output = Output::Simplified;
    let mut h = Harness::with_config(c);
    h.type_str("wu0 fu4");
    assert_eq!(h.s.preedit().text, "天氣");
    let page = {
        h.press(Key::Left, ctrl());
        h.press(Key::Down, Mods::NONE).candidates.unwrap()
    };
    assert!(page.items.contains(&"氣".to_string()), "{:?}", page.items);
    assert!(
        !page.items.contains(&"气".to_string()),
        "簡體字不出現：{:?}",
        page.items
    );
    h.press(Key::Esc, Mods::NONE);
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("天气")
    );
}

#[test]
fn output_hotkey_toggles_when_bound() {
    let mut c = Config::default();
    c.hotkeys.output = zct_core::hotkey::Binding::key("ctrl+alt+s");
    let mut h = Harness::with_config(c);
    let r = h.press(
        Key::Char(b's'),
        Mods {
            ctrl: true,
            alt: true,
            ..Mods::NONE
        },
    );
    assert_eq!(r.output_changed, Some(Output::Simplified));
}

#[test]
fn custom_punctuation_overrides_default() {
    let mut c = Config::default();
    c.punctuation.full.insert("shift+,".into(), "《".into());
    let mut h = Harness::with_config(c);
    let r = h.press(Key::Char(b','), Mods::shift());
    assert!(r.eaten);
    // 沒有覆寫的鍵維持原本行為
    h.press(Key::Char(b'.'), Mods::shift());
    assert_eq!(h.s.preedit().text, "《＞");
}

#[test]
fn numpad_digits_pass_through_when_idle_and_join_composition() {
    let mut h = Harness::with_config(no_auto_space());
    assert!(!h.press(Key::Numpad(b'5'), Mods::NONE).eaten);
    h.type_str("wu0 "); // 天（空白 = 一聲）
    let r = h.press(Key::Numpad(b'5'), Mods::NONE);
    assert!(r.eaten && r.commit.is_none());
    assert_eq!(h.s.preedit().text, "天5");
}

#[test]
fn numpad_digit_selects_candidate() {
    let mut h = Harness::new();
    let page = open_candidates_for_qi(&mut h);
    h.press(Key::Numpad(b'3'), Mods::NONE);
    assert_eq!(h.s.preedit().text, format!("天{}", page.items[2]));
}

#[test]
fn caps_lock_does_not_affect_chinese_mode() {
    // 方案 A：Caps Lock 只影響英文大小寫，中文模式照常打注音
    let mut h = Harness::with_config(no_auto_space());
    let caps = Mods {
        caps_lock: true,
        ..Mods::NONE
    };
    for b in "wu0".bytes() {
        assert!(h.press(Key::Char(b), caps).eaten);
    }
    h.press(Key::Space, caps);
    assert_eq!(h.s.preedit().text, "天");
    assert_eq!(h.s.mode(), InputMode::Chinese);
}

#[test]
fn caps_lock_uppercases_english_in_composition() {
    // 組字中用 Shift 切到英文：Caps Lock 決定大小寫
    let mut h = Harness::new();
    h.type_str("ji3"); // 我
    h.tap_shift();
    let caps = Mods {
        caps_lock: true,
        ..Mods::NONE
    };
    h.press(Key::Char(b'o'), caps);
    h.press(Key::Char(b'k'), caps);
    assert_eq!(h.s.preedit().text, "我OK");
}

#[test]
fn on_focus_reset_restores_default_mode() {
    let mut h = Harness::with_rule(
        Config::default(),
        rule(|r| r.on_focus = Some(zct_core::config::OnFocus::Reset)),
    );
    h.tap_shift();
    assert_eq!(h.s.mode(), InputMode::English);
    h.s.focus();
    assert_eq!(h.s.mode(), InputMode::Chinese);
}

#[test]
fn on_focus_remember_keeps_mode() {
    let mut h = Harness::new();
    h.tap_shift();
    h.s.focus();
    assert_eq!(h.s.mode(), InputMode::English);
}

#[test]
fn function_keys_pass_through_while_composing() {
    let mut h = Harness::new();
    h.type_str("wu0");
    assert!(!h.press(Key::F(5), Mods::NONE).eaten);
}

// ---- M4 ----

fn candidates_for_qi(h: &mut Harness) -> Vec<String> {
    h.press(Key::Esc, Mods::NONE);
    h.press(Key::Esc, Mods::NONE);
    h.s.reset();
    open_candidates_for_qi(h).items
}

fn highlight_and(h: &mut Harness, target: &str, key: Key, mods: Mods) -> KeyResult {
    let items = candidates_for_qi(h);
    let i = items
        .iter()
        .position(|w| w == target)
        .expect("候選中要有目標字");
    for _ in 0..i {
        h.press(Key::Down, Mods::NONE);
    }
    h.press(key, mods)
}

#[test]
fn frequency_sort_puts_common_char_first() {
    // P2：「天ㄑㄧˋ」的單字候選，常用的「氣」應排在罕用的「企」之前
    let mut h = Harness::new();
    let items = candidates_for_qi(&mut h);
    let qi = items.iter().position(|w| w == "氣").unwrap();
    let qi2 = items.iter().position(|w| w == "企").unwrap();
    assert!(qi < qi2, "{items:?}");
}

#[test]
fn pin_moves_word_to_top() {
    let mut h = Harness::new();
    let r = highlight_and(&mut h, "汽", Key::Enter, Mods::shift());
    assert_eq!(r.notice.as_deref(), Some("已設為優先：汽"));
    assert!(h.s.preedit().text.ends_with('汽'));
    assert_eq!(candidates_for_qi(&mut h)[0], "汽");
}

#[test]
fn forget_undoes_pin() {
    let mut h = Harness::new();
    let before = candidates_for_qi(&mut h);
    highlight_and(&mut h, "汽", Key::Enter, Mods::shift());
    let r = highlight_and(&mut h, "汽", Key::Delete, Mods::shift());
    assert_eq!(r.notice.as_deref(), Some("已忘記：汽"));
    assert_eq!(candidates_for_qi(&mut h)[0], before[0]);
}

#[test]
fn sessions_share_learning() {
    // 不同 App（session）共用同一份學習紀錄，不會互相覆蓋
    let dir = tempfile::tempdir().unwrap();
    let engine = std::sync::Arc::new(open_engine(&dir.path().join("learning")));
    let mut a = Harness::with_engine(
        engine.clone(),
        Config::default(),
        None,
        tempfile::tempdir().unwrap(),
    );
    let mut b = Harness::with_engine(engine, Config::default(), None, dir);
    highlight_and(&mut a, "汽", Key::Enter, Mods::shift());
    assert_eq!(candidates_for_qi(&mut b)[0], "汽");
}

#[test]
fn learning_survives_save_and_reload() {
    let dir = tempfile::tempdir().unwrap();
    let learning = dir.path().join("learning");
    let engine = std::sync::Arc::new(open_engine(&learning));
    let mut h = Harness::with_engine(
        engine.clone(),
        Config::default(),
        None,
        tempfile::tempdir().unwrap(),
    );
    highlight_and(&mut h, "汽", Key::Enter, Mods::shift());
    assert!(engine.save().unwrap(), "有變更就要寫檔");
    assert!(!engine.save().unwrap(), "沒有變更就不寫");
    drop(h);
    let reloaded = std::sync::Arc::new(open_engine(&learning));
    let mut h2 = Harness::with_engine(reloaded, Config::default(), None, dir);
    assert_eq!(candidates_for_qi(&mut h2)[0], "汽");
}

#[test]
fn commit_does_not_write_files_synchronously() {
    let dir = tempfile::tempdir().unwrap();
    let learning = dir.path().join("learning");
    let engine = std::sync::Arc::new(open_engine(&learning));
    let mut h = Harness::with_engine(
        engine,
        Config::default(),
        None,
        tempfile::tempdir().unwrap(),
    );
    h.type_str("wu0 fu4");
    h.press(Key::Enter, Mods::NONE);
    assert!(!learning.join("history_dict.bin").exists());
}

#[test]
fn stats_count_chars_and_corrections() {
    let dir = tempfile::tempdir().unwrap();
    let engine = std::sync::Arc::new(open_engine(&dir.path().join("learning")));
    let mut h = Harness::with_engine(engine.clone(), Config::default(), None, dir);
    open_candidates_for_qi(&mut h);
    h.press(Key::Down, Mods::NONE);
    h.press(Key::Down, Mods::NONE);
    h.press(Key::Enter, Mods::NONE); // 選第 3 個 → 修正一次
    h.press(Key::Enter, Mods::NONE); // 送出「天器」
    let s = engine.stats();
    assert_eq!((s[0].chars, s[0].corrections), (2, 1));
}

#[test]
fn backup_keeps_latest_copies() {
    let dir = tempfile::tempdir().unwrap();
    let engine = open_engine(&dir.path().join("learning"));
    engine.add_phrase("酷音", "ㄎㄨˋ ㄧㄣ").unwrap();
    engine.save().unwrap();
    let backups = dir.path().join("backup");
    for old in ["2026-01-01", "2026-01-02", "2026-01-03"] {
        std::fs::create_dir_all(backups.join(old)).unwrap();
    }
    engine.backup(&backups, 2).unwrap();
    let mut left: Vec<_> = std::fs::read_dir(&backups)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left.len(), 2);
    assert_eq!(left[1], zct_core::engine::today());
}

#[test]
fn migrate_copies_old_learning_once() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("user_dict.csv"), "old").unwrap();
    assert!(zct_core::Engine::migrate_from(&old, &new).unwrap());
    std::fs::write(old.join("user_dict.csv"), "newer").unwrap();
    assert!(
        !zct_core::Engine::migrate_from(&old, &new).unwrap(),
        "已有資料就不覆蓋"
    );
    assert_eq!(
        std::fs::read_to_string(new.join("user_dict.csv")).unwrap(),
        "old"
    );
}

#[test]
fn shift_arrows_mark_range_and_enter_adds_phrase() {
    let mut h = Harness::new();
    h.type_str("wu0 fu4"); // 天氣，游標在最後
    h.press(Key::Left, Mods::shift());
    h.press(Key::Left, Mods::shift());
    let r = h.press(Key::Enter, Mods::NONE);
    let notice = r.notice.expect("要有加詞提示");
    assert!(notice.contains("天氣"), "{notice}");
    assert!(h.s.is_composing(), "加詞後仍在組字，不會送出");
}

// ---- M5：詞庫管理 ----

#[test]
fn add_list_ban_unban_phrase() {
    use zct_core::PhraseAction;
    let dir = tempfile::tempdir().unwrap();
    let engine = std::sync::Arc::new(open_engine(&dir.path().join("learning")));
    engine.add_phrase("酷音", "ㄎㄨˋ ㄧㄣ").unwrap();
    assert!(
        engine.add_phrase("酷音", "ㄎㄨˋ ㄧㄣ").is_err(),
        "重複加入要報錯"
    );
    assert!(
        engine.add_phrase("酷", "ㄎㄨˋ ㄧㄣ").is_err(),
        "字數與音節數不符"
    );
    assert!(
        engine.add_phrase("酷音", "ㄎㄨˋ x1").is_err(),
        "注音格式錯誤"
    );
    let list = engine.phrases();
    let e = list.iter().find(|p| p.word == "酷音").unwrap();
    assert_eq!(e.bopomofo, "ㄎㄨˋ ㄧㄣ");
    assert!(e.is_pinned(), "手動加入的詞優先");

    engine
        .phrase_action("酷音", "ㄎㄨˋ ㄧㄣ", PhraseAction::Ban)
        .unwrap();
    let e = engine
        .phrases()
        .into_iter()
        .find(|p| p.word == "酷音")
        .unwrap();
    assert_eq!(e.boost, zct_core::PhraseEntry::BANNED);
    engine
        .phrase_action("酷音", "ㄎㄨˋ ㄧㄣ", PhraseAction::Unban)
        .unwrap();
    let e = engine
        .phrases()
        .into_iter()
        .find(|p| p.word == "酷音")
        .unwrap();
    assert_eq!(e.boost, zct_core::PhraseEntry::NORMAL);
    assert!(!e.is_pinned() && !e.is_banned());

    engine
        .phrase_action("酷音", "ㄎㄨˋ ㄧㄣ", PhraseAction::Remove)
        .unwrap();
    assert!(
        engine.phrases().iter().all(|p| p.word != "酷音"),
        "移除後不在詞庫"
    );
}

#[test]
fn removed_phrase_no_longer_typed() {
    let dir = tempfile::tempdir().unwrap();
    let engine = std::sync::Arc::new(open_engine(&dir.path().join("learning")));
    engine.add_phrase("這穗", "ㄓㄜˋ ㄙㄨㄟˋ").unwrap();
    engine
        .phrase_action("這穗", "ㄓㄜˋ ㄙㄨㄟˋ", zct_core::PhraseAction::Remove)
        .unwrap();
    let mut h = Harness::with_engine(engine, Config::default(), None, dir);
    h.type_str("5k4njo4"); // ㄓㄜˋ ㄙㄨㄟˋ
    assert_ne!(h.s.preedit().text, "這穗");
}

#[test]
fn added_phrase_shows_up_when_typing() {
    let dir = tempfile::tempdir().unwrap();
    let engine = std::sync::Arc::new(open_engine(&dir.path().join("learning")));
    // ㄓㄜˋ ㄙㄨㄟˋ：自創詞「這穗」
    engine.add_phrase("這穗", "ㄓㄜˋ ㄙㄨㄟˋ").unwrap();
    let mut h = Harness::with_engine(engine, Config::default(), None, dir);
    h.type_str("5k4njo4"); // ㄓㄜˋ ㄙㄨㄟˋ
    assert_eq!(h.s.preedit().text, "這穗");
}

#[test]
fn restore_copies_backup_and_freezes_saving() {
    let dir = tempfile::tempdir().unwrap();
    let learning = dir.path().join("learning");
    let backups = dir.path().join("backup");
    let engine = open_engine(&learning);
    engine.add_phrase("酷音", "ㄎㄨˋ ㄧㄣ").unwrap();
    engine.save().unwrap();
    engine.backup(&backups, 7).unwrap();
    let day = zct_core::Engine::backups(&backups).remove(0);

    engine
        .phrase_action("酷音", "ㄎㄨˋ ㄧㄣ", zct_core::PhraseAction::Ban)
        .unwrap();
    engine.restore(&backups, &day).unwrap();
    assert!(
        !engine.save().unwrap(),
        "還原後不能再存檔，否則會蓋掉還原的檔案"
    );
    assert!(engine.restore(&backups, "../x").is_err());

    let reloaded = open_engine(&learning);
    let e = reloaded
        .phrases()
        .into_iter()
        .find(|p| p.word == "酷音")
        .unwrap();
    assert!(!e.is_banned(), "還原成備份當時（未封鎖）的狀態");
}

#[test]
fn no_backup_without_data() {
    let dir = tempfile::tempdir().unwrap();
    let engine = open_engine(&dir.path().join("learning"));
    let backups = dir.path().join("backup");
    engine.backup(&backups, 7).unwrap();
    assert!(
        zct_core::Engine::backups(&backups).is_empty(),
        "沒有資料時不建立空的備份"
    );
    engine.add_phrase("酷音", "ㄎㄨˋ ㄧㄣ").unwrap();
    engine.save().unwrap();
    engine.backup(&backups, 7).unwrap();
    assert_eq!(zct_core::Engine::backups(&backups).len(), 1);
}

// ---- M7：中英混打 ----

/// 中英混打的測試設定：候選窗附上英文（預設關）打開
fn no_auto_space() -> Config {
    let mut c = Config::default();
    c.mixed.auto_space = false;
    c.mixed.english_candidate = true;
    c
}

fn english_commit(h: &mut Harness, keys: &str) -> Option<String> {
    let mut last = None;
    for b in keys.bytes() {
        let r = match b {
            b' ' => h.press(Key::Space, Mods::NONE),
            c => h.press(Key::Char(c), Mods::NONE),
        };
        if r.commit.is_some() {
            last = r.commit;
        }
    }
    last
}

#[test]
fn c_english_word_stays_in_composition_until_enter() {
    // 句首的英文也要留在組字區
    let mut h = Harness::with_config(no_auto_space());
    assert_eq!(english_commit(&mut h, "hello "), None);
    assert_eq!(h.s.preedit().text, "hello ");
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("hello ")
    );
}

#[test]
fn c_mixed_sentence_in_composition() {
    // 我 + 空白 + love + 空白 + 你（ㄋㄧˇ）
    let mut h = Harness::new();
    assert_eq!(english_commit(&mut h, "ji3 love su3"), None);
    assert_eq!(h.s.preedit().text, "我 love 你");
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("我 love 你")
    );
}

#[test]
fn c_garbage_keys_never_become_english() {
    // 不在單字表的亂打按鍵：空白或 Enter 都不會變英文
    let mut h = Harness::new();
    h.type_str("detault ");
    assert!(!h.s.preedit().text.contains("detault"));
    let mut h = Harness::new();
    h.type_str("hello");
    let r = h.press(Key::Enter, Mods::NONE);
    assert_ne!(r.commit.as_deref(), Some("hello"), "英文只在空白鍵判斷");
}

#[test]
fn invalid_syllable_stays_with_bell() {
    // ㄍㄧˇ 組不成字：保留注音並提示，不要消失
    let mut h = Harness::new();
    h.type_str("eu");
    let r = h.press(Key::Char(b'3'), Mods::NONE);
    assert!(r.bell);
    assert_eq!(h.s.preedit().text, "ㄍㄧˇ", "聲調也留著");
    // 換一個聲調就直接取代
    h.press(Key::Char(b'4'), Mods::NONE);
    assert_eq!(h.s.preedit().text, "ㄍㄧˋ");
    // 還沒完成：Backspace 整個清掉，之後照常打字
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "");
    let r = h.press(Key::Char(b'j'), Mods::NONE); // ㄨ
    assert!(!r.bell);
    h.type_str("i3"); // ㄛˇ → 我
    assert_eq!(h.s.preedit().text, "我");
}

#[test]
fn invalid_first_tone_with_space_stays_with_bell() {
    let mut h = Harness::new();
    h.type_str("eu");
    let r = h.press(Key::Space, Mods::NONE);
    assert!(r.bell);
    assert_eq!(h.s.preedit().text, "ㄍㄧ");
}

#[test]
fn backspace_discards_only_the_syllable_rejected_by_space() {
    let mut h = Harness::new();
    h.type_str("su3fuk"); // 你ㄑㄧㄜ
    let rejected = h.press(Key::Space, Mods::NONE);
    assert!(rejected.bell);
    assert_eq!(rejected.preedit.text, "你ㄑㄧㄜ");
    assert_eq!(h.press(Key::Backspace, Mods::NONE).preedit.text, "你");
    h.type_str("fu");
    assert_eq!(h.press(Key::Backspace, Mods::NONE).preedit.text, "你");
}

#[test]
fn backspace_clears_half_typed_syllable() {
    // 相ㄑㄧㄣ：還沒完成的注音 Backspace 整個清掉；完成的字一次刪一個
    let mut h = Harness::new();
    h.type_str("vu; ");
    let first = h.s.preedit().text;
    h.type_str("fup");
    assert_eq!(h.s.preedit().text, format!("{first}ㄑㄧㄣ"));
    let r = h.press(Key::Backspace, Mods::NONE);
    assert!(r.eaten);
    assert_eq!(h.s.preedit().text, first);
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "");
}

#[test]
fn backspace_clears_unfinished_english_word() {
    // 還沒按空白的單字（中文優先時是按鍵）：Backspace 整個清掉，重打按空白照樣變英文
    for typo in ["lovw", "hellp"] {
        let mut h = Harness::new();
        english_commit(&mut h, "ji3 ");
        english_commit(&mut h, typo);
        h.press(Key::Backspace, Mods::NONE);
        assert_eq!(h.s.preedit().text, "我 ", "{typo}");
        english_commit(&mut h, "love ");
        assert_eq!(h.s.preedit().text, "我 love ", "{typo}");
    }
}

#[test]
fn backspace_clears_replaced_final() {
    // 大千重打韻母會取代：ㄠ（l）再按 o 變 ㄟ；還沒完成，Backspace 整個清掉
    let mut h = Harness::new();
    h.type_str("lo");
    assert_eq!(h.s.preedit().text, "ㄟ");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "");
}

#[test]
fn numpad_digit_goes_into_composition() {
    // 第 6 章：數字鍵盤的 6 放進組字區，整句一起送出
    let mut h = Harness::new();
    h.type_str("2u4 "); // 第 + 空白
    let r = h.press(Key::Numpad(b'6'), Mods::NONE);
    assert!(r.commit.is_none());
    h.type_str(" 5; "); // 空白 + ㄓㄤ
    let r = h.press(Key::Enter, Mods::NONE);
    let text = r.commit.unwrap();
    assert!(
        text.chars().skip(1).take(3).eq(" 6 ".chars()) && text.chars().count() == 5,
        "{text}"
    );
}

#[test]
fn space_after_complete_syllables_is_a_space_not_menu() {
    let mut h = Harness::new();
    h.type_str("ji3"); // 我
    let r = h.press(Key::Space, Mods::NONE);
    assert!(r.candidates.is_none(), "空白不開候選窗");
    assert_eq!(h.s.preedit().text, "我 ");
}

#[test]
fn left_skips_whole_english_word() {
    // 我 love 你：從最後往左 5 次到「我」前面
    let mut h = Harness::new();
    english_commit(&mut h, "ji3 love su3");
    for _ in 0..5 {
        h.press(Key::Left, Mods::NONE);
    }
    assert_eq!(h.s.preedit().cursor, 0);
}

#[test]
fn backspace_on_finished_word_deletes_one_char() {
    // 按過空白的單字：Backspace 一次刪一個字元
    let mut h = Harness::new();
    english_commit(&mut h, "ji3 love ");
    assert_eq!(h.s.preedit().text, "我 love ");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "我 love");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "我 lov");
}

#[test]
fn backspace_on_unfinished_word_deletes_one_letter() {
    let mut h = Harness::new();
    english_commit(&mut h, "ji3 love ");
    h.press(Key::Backspace, Mods::NONE); // 刪空白
    h.press(Key::Left, Mods::NONE); // 移動後就不是「剛刪完空白」
    h.press(Key::End, Mods::NONE);
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "我 lov");
}

#[test]
fn delete_on_finished_word_deletes_one_char() {
    let mut h = Harness::new();
    english_commit(&mut h, "ji3 love su3");
    h.press(Key::Home, Mods::NONE);
    h.press(Key::Right, Mods::NONE); // 我|
    h.press(Key::Right, Mods::NONE); // 空白|
    h.press(Key::Delete, Mods::NONE);
    assert_eq!(h.s.preedit().text, "我 ove 你");
}

#[test]
fn preedit_target_marks_char_after_cursor_but_not_at_end() {
    let mut h = Harness::new();
    h.type_str("wu0 fu4"); // 天氣
    assert_eq!(h.s.preedit().target, None, "游標在最後不標示");
    assert_eq!(h.s.preedit().len, 2);
    h.press(Key::Left, ctrl());
    assert_eq!(h.s.preedit().target, Some((1, 1)));
}

#[test]
fn tab_switches_to_extras_page_of_emoji_and_bopomofo() {
    let mut h = Harness::new();
    h.type_str("d9 vup "); // 開心
    h.press(Key::Home, Mods::NONE);
    let first = h.press(Key::Down, Mods::NONE).candidates.unwrap();
    // Tab → 額外選項頁；再按 Tab 回到候選字
    let extras = h.press(Key::Tab, Mods::NONE).candidates.unwrap();
    assert_eq!(extras.items.last().map(String::as_str), Some("ㄎㄞ ㄒㄧㄣ"));
    let back = h.press(Key::Tab, Mods::NONE).candidates.unwrap();
    assert_eq!(back.items, first.items);
    let extras = h.press(Key::Tab, Mods::NONE).candidates.unwrap();
    assert!(extras.items.len() > 1, "有 Emoji：{:?}", extras.items);
    // 選注音
    let n = extras.items.len();
    let digit = b'0' + (n % 10) as u8;
    assert_eq!(
        h.press(Key::Char(digit), Mods::NONE).commit.as_deref(),
        Some("ㄎㄞ ㄒㄧㄣ")
    );
}

#[test]
fn mouse_selects_the_visible_extra_instead_of_the_underlying_word() {
    let mut h = Harness::new();
    h.type_str("d9 vup ");
    h.press(Key::Home, Mods::NONE);
    h.press(Key::Down, Mods::NONE);
    let extras = h.press(Key::Tab, Mods::NONE).candidates.unwrap();
    let last = extras.items.len() - 1;
    assert!(!h.s.choose_candidate(1, last).eaten);
    assert_eq!(
        h.s.choose_candidate(0, last).commit.as_ref(),
        extras.items.last()
    );
}

#[test]
fn pinned_candidates_are_marked() {
    let mut h = Harness::new();
    highlight_and(&mut h, "汽", Key::Enter, Mods::shift());
    let page = candidates_for_qi(&mut h);
    let _ = page;
    let p = {
        h.press(Key::Esc, Mods::NONE);
        h.s.reset();
        open_candidates_for_qi(&mut h)
    };
    assert_eq!(p.items[0], "汽");
    assert!(p.pinned[0]);
    assert!(!p.pinned[1]);
}

#[test]
fn pinning_twice_does_not_overflow() {
    let mut h = Harness::new();
    highlight_and(&mut h, "汽", Key::Enter, Mods::shift());
    highlight_and(&mut h, "汽", Key::Enter, Mods::shift());
    assert_eq!(candidates_for_qi(&mut h)[0], "汽");
}

#[test]
fn c_does_not_trigger_on_valid_syllable_or_non_word() {
    let mut h = Harness::new();
    // fu = ㄑㄧ 合法音節 → 照常組成中文（七）
    h.type_str("fu ");
    assert_eq!(h.s.preedit().text, "七");
    h.s.reset();
    // xx：兩個字母、不在單字表 → 不當英文
    h.type_str("xx ");
    assert!(!h.s.preedit().text.contains("xx"));
}

#[test]
fn c_can_be_disabled() {
    let mut c = no_auto_space();
    c.mixed.english = zct_core::config::EnglishWords::Off;
    let mut h = Harness::with_config(c);
    assert_eq!(english_commit(&mut h, "hello "), None);
}

#[test]
fn b_english_option_in_candidates() {
    let mut h = Harness::with_config(no_auto_space());
    h.type_str("fu "); // ㄑㄧ 一聲（七）
    let page = h.press(Key::Down, Mods::NONE).candidates.expect("候選窗");
    assert_eq!(page.items.last().map(String::as_str), Some("fu"));
    let n = page.items.len();
    // 用數字鍵選英文選項：最後一個音節換成英文，仍在組字區
    let digit = b'0' + (n % 10) as u8;
    h.press(Key::Char(digit), Mods::NONE);
    assert_eq!(h.s.preedit().text, "fu");
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("fu")
    );
}

#[test]
fn b_english_option_keeps_previous_chinese() {
    let mut h = Harness::with_config(no_auto_space());
    h.type_str("ji3 fu "); // 我 + 空白 + ㄑㄧ（七）
    let page = h.press(Key::Down, Mods::NONE).candidates.expect("候選窗");
    let n = page.items.len();
    for _ in 0..n - 1 {
        h.press(Key::Down, Mods::NONE);
    }
    h.press(Key::Enter, Mods::NONE);
    assert_eq!(h.s.preedit().text, "我 fu");
}

#[test]
fn b_failed_syllable_option_keeps_the_previous_char() {
    // go = ㄕㄟ 沒有一聲，不會組成字；選 go 只換掉 ㄕㄟ，不能刪掉前面的「我」
    let mut h = Harness::with_config(no_auto_space());
    h.type_str("ji3go");
    assert!(h.press(Key::Space, Mods::NONE).bell, "組不成字要提示");
    assert_eq!(h.s.preedit().text, "我ㄕㄟ");
    let items = down(&mut h);
    let n = items.iter().position(|w| w == "go").unwrap() + 1;
    h.type_str(&n.to_string());
    assert_eq!(h.s.preedit().text, "我go");
}

#[test]
fn b_no_english_option_when_not_a_word() {
    let mut h = Harness::new();
    h.type_str("su3"); // ㄋㄧˇ（你）— 有聲調鍵，不是英文
    let page = h.press(Key::Down, Mods::NONE).candidates.expect("候選窗");
    assert!(page.items.iter().all(|w| w != "su3"));
}

fn pangu() -> Config {
    let mut c = Config::default();
    c.mixed.auto_space = true;
    c
}

#[test]
fn e_space_before_english_in_english_mode() {
    let mut h = Harness::with_config(pangu());
    h.type_str("ji3");
    h.press(Key::Enter, Mods::NONE); // 送出「我」
    h.tap_shift(); // 切到英文
    let r = h.press(Key::Char(b'o'), Mods::NONE);
    assert!(r.eaten);
    assert_eq!(r.commit.as_deref(), Some(" o"));
    // 之後的英文照常交給 App
    assert!(!h.press(Key::Char(b'k'), Mods::NONE).eaten);
}

#[test]
fn e_space_before_chinese_after_english_passthrough() {
    let mut h = Harness::with_config(pangu());
    h.tap_shift(); // 英文
    h.press(Key::Char(b'o'), Mods::NONE);
    h.press(Key::Char(b'k'), Mods::NONE);
    h.tap_shift(); // 中文
    h.type_str("ji3");
    let r = h.press(Key::Enter, Mods::NONE);
    assert_eq!(r.commit.as_deref(), Some(" 我"));
}

#[test]
fn e_cursor_movement_forgets_context() {
    let mut h = Harness::new();
    h.tap_shift();
    h.press(Key::Char(b'o'), Mods::NONE);
    h.press(Key::Left, Mods::NONE); // 游標移動後前文未知
    h.tap_shift();
    h.type_str("ji3");
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("我")
    );
}

// ---- M7：Emoji ----

fn ctrl_shift() -> Mods {
    Mods {
        ctrl: true,
        shift: true,
        ..Mods::NONE
    }
}

#[test]
fn emoji_from_composed_keyword() {
    let mut h = Harness::new();
    h.type_str("d9 vup "); // ㄎㄞ ㄒㄧㄣ → 開心
    assert_eq!(h.s.preedit().text, "開心");
    let r = h.press(Key::Char(b';'), ctrl_shift());
    let page = r.candidates.expect("Emoji 候選");
    assert!(!page.items.is_empty());
    let first = page.items[0].clone();
    let r = h.press(Key::Char(b'1'), Mods::NONE);
    assert_eq!(
        r.commit.as_deref(),
        Some(first.as_str()),
        "Emoji 取代關鍵字"
    );
    assert!(!h.s.is_composing());
}

#[test]
fn emoji_without_composition_lists_common_and_esc_closes() {
    let mut h = Harness::new();
    let page = h
        .press(Key::Char(b';'), ctrl_shift())
        .candidates
        .expect("常用 Emoji");
    assert_eq!(page.items[0], zct_core::emoji::COMMON[0]);
    assert!(page.total_pages > 1);
    let r = h.press(Key::Right, Mods::NONE);
    assert_eq!(r.candidates.unwrap().page, 1);
    let r = h.press(Key::Esc, Mods::NONE);
    assert!(r.candidates.is_none());
    assert!(!h.s.is_composing());
}

#[test]
fn emoji_not_found_shows_notice() {
    let mut h = Harness::new();
    h.type_str("sk7"); // ㄋㄜ˙ → 呢（不在任何 Emoji 關鍵字中）
    let r = h.press(Key::Char(b';'), ctrl_shift());
    assert!(r.candidates.is_none());
    assert!(r.notice.unwrap().contains("找不到"));
    assert!(h.s.is_composing(), "找不到時保留原本的組字");
}

#[test]
fn emoji_hotkey_passes_through_in_english_mode() {
    let mut h = Harness::new();
    h.tap_shift();
    assert!(!h.press(Key::Char(b';'), ctrl_shift()).eaten);
}

// ---- M7：同步 ----

#[test]
fn sync_export_keeps_timestamps_of_unchanged_entries() {
    let dir = tempfile::tempdir().unwrap();
    let engine = open_engine(&dir.path().join("learning"));
    engine.add_phrase("酷音", "ㄎㄨˋ ㄧㄣ").unwrap();
    let first = zct_core::sync::export(&engine, "", 100);
    assert_eq!(first, "酷音\tㄎㄨˋ ㄧㄣ\tpinned\t100\n");
    // 沒變動 → 沿用舊時間
    assert_eq!(zct_core::sync::export(&engine, &first, 200), first);
    // 變動 → 新時間
    engine
        .phrase_action("酷音", "ㄎㄨˋ ㄧㄣ", zct_core::PhraseAction::Ban)
        .unwrap();
    assert_eq!(
        zct_core::sync::export(&engine, &first, 300),
        "酷音\tㄎㄨˋ ㄧㄣ\tbanned\t300\n"
    );
}

#[test]
fn sync_between_two_machines_newest_wins() {
    let (da, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = open_engine(da.path());
    let b = open_engine(db.path());
    // A 加詞並同步
    a.add_phrase("酷音", "ㄎㄨˋ ㄧㄣ").unwrap();
    let file = zct_core::sync::export(&a, "", 100);
    assert_eq!(zct_core::sync::import(&b, &file), 1);
    assert!(
        b.phrases()
            .iter()
            .any(|p| p.word == "酷音" && p.is_pinned())
    );
    // B 之後封鎖，A 的舊紀錄與 B 的新紀錄被 union 合併
    b.phrase_action("酷音", "ㄎㄨˋ ㄧㄣ", zct_core::PhraseAction::Ban)
        .unwrap();
    let from_b = zct_core::sync::export(&b, &file, 200);
    let merged = format!("{file}{from_b}");
    assert_eq!(zct_core::sync::import(&a, &merged), 1);
    assert!(
        a.phrases()
            .iter()
            .any(|p| p.word == "酷音" && p.is_banned())
    );
    // 再匯入一次沒有變更
    assert_eq!(zct_core::sync::import(&a, &merged), 0);
}

// ---- M8：AI 修正 ----

fn ai_on() -> Config {
    let mut c = no_auto_space();
    c.ai.enabled = true;
    c
}

fn type_zai(h: &mut Harness) -> String {
    // ㄎㄜˇ ㄧˇ ㄗㄞˋ（可以在）
    h.type_str("dk3u3y94");
    h.s.preedit().text
}

#[test]
fn ai_request_then_accept_suggestion() {
    let mut h = Harness::with_config(ai_on());
    let original = type_zai(&mut h);
    let r = h.press(Key::Char(b'\''), ctrl_shift());
    assert_eq!(r.ai_request.as_deref(), Some(original.as_str()));
    assert_eq!(r.notice.as_deref(), Some("AI 修正中…"));
    assert!(h.s.set_ai_suggestion(&original, "可以再".into()));
    assert_eq!(h.s.candidates().unwrap().items, vec!["可以再"]);
    let r = h.press(Key::Enter, Mods::NONE);
    assert_eq!(r.commit.as_deref(), Some("可以再"));
    assert!(!h.s.is_composing());
}

#[test]
fn ai_suggestion_can_be_dismissed() {
    let mut h = Harness::with_config(ai_on());
    let original = type_zai(&mut h);
    h.press(Key::Char(b'\''), ctrl_shift());
    h.s.set_ai_suggestion(&original, "可以再".into());
    let r = h.press(Key::Esc, Mods::NONE);
    assert!(r.candidates.is_none());
    assert_eq!(h.s.preedit().text, original, "放棄建議後保留原本的組字");
}

#[test]
fn stale_ai_result_is_ignored() {
    let mut h = Harness::with_config(ai_on());
    let original = type_zai(&mut h);
    h.press(Key::Char(b'\''), ctrl_shift());
    h.type_str("1j4"); // 結果回來前繼續打字
    assert!(!h.s.set_ai_suggestion(&original, "可以再".into()));
    assert!(h.s.candidates().is_none());
}

#[test]
fn ai_same_as_original_is_not_shown() {
    let mut h = Harness::with_config(ai_on());
    let original = type_zai(&mut h);
    h.press(Key::Char(b'\''), ctrl_shift());
    assert!(!h.s.set_ai_suggestion(&original, original.clone()));
}

#[test]
fn ai_only_changes_chars_with_the_typed_reading() {
    let mut h = Harness::with_config(ai_on());
    let original = type_zai(&mut h); // 可以在：ㄎㄜˇ ㄧˇ ㄗㄞˋ
    h.press(Key::Char(b'\''), ctrl_shift());
    // 「已」讀音是 ㄧˇ（同音，接受）；「才」是 ㄘㄞˊ（不是使用者打的音，還原）
    assert!(h.s.set_ai_suggestion(&original, "可已才".into()));
    assert_eq!(
        h.s.candidates().unwrap().items,
        vec![format!("可已{}", original.chars().nth(2).unwrap())]
    );
    // 全部不符：丟掉
    h.press(Key::Esc, Mods::NONE);
    h.press(Key::Char(b'\''), ctrl_shift());
    assert!(!h.s.set_ai_suggestion(&original, "我們才".into()));
}

#[test]
fn ai_disabled_shows_notice() {
    let mut h = Harness::new();
    type_zai(&mut h);
    let r = h.press(Key::Char(b'\''), ctrl_shift());
    assert!(r.ai_request.is_none());
    assert!(r.notice.unwrap().contains("未啟用"));
}

#[test]
fn phrase_state_cycle_normal_pinned_banned() {
    use zct_core::PhraseAction;
    let dir = tempfile::tempdir().unwrap();
    let e = open_engine(dir.path());
    let state = |e: &zct_core::Engine| {
        let p = e.phrases().into_iter().find(|p| p.word == "酷音").unwrap();
        (p.is_pinned(), p.is_banned())
    };
    e.add_phrase("酷音", "ㄎㄨˋ ㄧㄣ").unwrap();
    assert_eq!(state(&e), (true, false), "加入即優先");
    e.phrase_action("酷音", "ㄎㄨˋ ㄧㄣ", PhraseAction::Unpin)
        .unwrap();
    assert_eq!(state(&e), (false, false), "取消優先");
    e.phrase_action("酷音", "ㄎㄨˋ ㄧㄣ", PhraseAction::Ban)
        .unwrap();
    assert_eq!(state(&e), (false, true));
    e.phrase_action("酷音", "ㄎㄨˋ ㄧㄣ", PhraseAction::Pin)
        .unwrap();
    assert_eq!(state(&e), (true, false), "封鎖後可直接設回優先");
    e.phrase_action("酷音", "ㄎㄨˋ ㄧㄣ", PhraseAction::Pin)
        .unwrap();
    assert_eq!(state(&e), (true, false), "重複設定優先不會溢位");
}

#[test]
fn left_right_expand_candidates_into_columns_and_keep_row() {
    // ㄕˋ 的候選很多：→ 換到下一欄並展開，選擇框停在同一行
    let mut h = Harness::new();
    h.type_str("g4"); // ㄕˋ
    let first = h.press(Key::Down, Mods::NONE).candidates.unwrap();
    assert!(first.columns.is_empty(), "還沒按 ← → 時不展開");
    assert!(first.total_pages > 2);
    h.press(Key::Down, Mods::NONE);
    h.press(Key::Down, Mods::NONE); // 第 3 行
    let page = h.press(Key::Right, Mods::NONE).candidates.unwrap();
    assert_eq!(page.page, 1);
    assert_eq!(page.highlight, 2, "同一行");
    assert!(page.columns.len() > 1);
    assert_eq!(page.first_column, 0);
    assert_eq!(page.columns[0], first.items);
    assert_eq!(page.columns[1], page.items);
    // Enter 選的是第二欄第 3 個
    let want = page.items[2].clone();
    h.press(Key::Enter, Mods::NONE);
    assert_eq!(h.s.preedit().text, want);
}

#[test]
fn symbol_menu_expands_into_columns_and_can_be_clicked() {
    let open = || {
        let mut h = Harness::new();
        h.press(Key::Char(b'['), Mods::NONE);
        assert_eq!(h.s.preedit().text, "［");
        let first = h.press(Key::Down, Mods::NONE).candidates.unwrap();
        assert!(first.columns.is_empty(), "還沒按 ← → 時不展開");
        assert!(first.total_pages > 1);
        h.press(Key::Down, Mods::NONE); // 第 2 行
        let page = h.press(Key::Right, Mods::NONE).candidates.unwrap();
        assert_eq!((page.page, page.highlight), (1, 1), "同一行");
        assert_eq!(page.columns.len(), page.total_pages);
        assert_eq!(page.columns[0], first.items);
        assert_eq!(page.columns[1], page.items);
        (h, page)
    };
    let (mut h, page) = open();
    h.press(Key::Enter, Mods::NONE);
    assert_eq!(h.s.preedit().text, page.items[1]);

    // 點選另一欄
    let (mut h, page) = open();
    h.s.choose_candidate(0, 3);
    assert_eq!(h.s.preedit().text, page.columns[0][3]);
}

#[test]
fn expanded_state_resets_after_selection() {
    let mut h = Harness::new();
    h.type_str("g4");
    h.press(Key::Down, Mods::NONE);
    h.press(Key::Right, Mods::NONE);
    h.press(Key::Enter, Mods::NONE);
    let page = h.press(Key::Down, Mods::NONE).candidates.unwrap();
    assert!(page.columns.is_empty());
}

#[test]
fn enter_commits_stuck_syllable_as_bopomofo() {
    // 我ㄍㄟ（組不成字卡住）+ Enter → 連同注音一起送出（chewing 0.14 的行為）
    let mut h = Harness::new();
    h.type_str("ji3eo");
    assert!(h.press(Key::Space, Mods::NONE).bell);
    let r = h.press(Key::Enter, Mods::NONE);
    assert!(r.eaten);
    assert_eq!(r.commit.as_deref(), Some("我ㄍㄟ"));
    assert!(!h.s.is_composing());
}

#[test]
fn enter_with_only_half_typed_syllable_commits_bopomofo() {
    let mut h = Harness::new();
    h.type_str("eu3"); // ㄍㄧˇ 卡住
    let r = h.press(Key::Enter, Mods::NONE);
    assert!(r.eaten, "不要把 Enter 交給 App 換行");
    assert_eq!(r.commit.as_deref(), Some("ㄍㄧˇ"));
    assert!(!h.s.is_composing());
}

#[test]
fn delete_keeps_original_behavior_while_typing_syllable() {
    // Delete 不取消注音（維持 chewing 原本行為）
    let mut h = Harness::new();
    h.type_str("eo"); // ㄍㄟ
    h.press(Key::Delete, Mods::NONE);
    assert_eq!(h.s.preedit().text, "ㄍㄟ");
}

#[test]
fn tech_abbreviations_are_english() {
    // 一般字典沒有的縮寫：repo、config、api
    for w in ["repo", "config", "api"] {
        let mut h = Harness::new();
        h.type_str(&format!("{w} "));
        assert_eq!(h.s.preedit().text, format!("{w} "), "{w}");
    }
}

#[test]
fn user_english_words_file() {
    let dir = tempfile::tempdir().unwrap();
    let words = dir.path().join("dict").join("english.txt");
    let mut engine = open_engine(&dir.path().join("learning"));
    engine.load_user_words(&words);
    assert!(words.exists(), "不存在時建立範本");
    std::fs::write(&words, "# 註解\nZctx\n").unwrap();
    let mut engine = open_engine(&dir.path().join("learning"));
    engine.load_user_words(&words);
    let mut h = Harness::with_engine(std::sync::Arc::new(engine), Config::default(), None, dir);
    h.type_str("zctx ");
    assert_eq!(h.s.preedit().text, "zctx ");
}

#[test]
fn dictionary_page_manages_english_words() {
    use zct_core::{PhraseAction, PhraseEntry};
    let dir = tempfile::tempdir().unwrap();
    let words = dir.path().join("dict").join("english.txt");
    let mut engine = open_engine(&dir.path().join("learning"));
    engine.load_user_words(&words);
    let state = |e: &zct_core::Engine, w: &str| {
        e.english_entries()
            .into_iter()
            .find(|p| p.word == w)
            .map(|p| p.boost)
    };
    // 讀音留空 = 英文單字
    engine.add_phrase("Zctw", "").unwrap();
    assert_eq!(state(&engine, "zctw"), Some(PhraseEntry::NORMAL));
    assert!(engine.is_english("zctw"));
    assert!(engine.add_phrase("zctw", "").is_err(), "已經有了");
    assert!(
        engine.add_phrase("台灣", "").is_err(),
        "讀音留空時詞要是英文"
    );
    // 封鎖 = 不當英文
    engine.phrase_action("zctw", "", PhraseAction::Ban).unwrap();
    assert_eq!(state(&engine, "zctw"), Some(PhraseEntry::BANNED));
    assert!(!engine.is_english("zctw"));
    assert!(engine.phrase_action("zctw", "", PhraseAction::Pin).is_err());
    // 移除 = 回到字典的判斷
    engine
        .phrase_action("zctw", "", PhraseAction::Remove)
        .unwrap();
    assert_eq!(state(&engine, "zctw"), None);
    // 存進檔案
    engine.add_phrase("zcty", "").unwrap();
    assert!(std::fs::read_to_string(&words).unwrap().contains("zcty"));
    // 不混進詞庫的同步匯出
    assert!(engine.phrases().iter().all(|p| !p.bopomofo.is_empty()));
}

/// 共用同一個 Engine 的第二個 Harness（模擬下一次打字）
fn again(h: &Harness) -> Harness {
    Harness::with_engine(
        h.s.engine(),
        Config::default(),
        None,
        tempfile::tempdir().unwrap(),
    )
}

#[test]
fn shift_typed_english_is_learned_after_commit() {
    let mut h = Harness::new();
    h.type_str("ji3"); // 我
    h.tap_shift();
    h.type_str(" zctq");
    h.tap_shift();
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("我 zctq")
    );
    // 下次直接打 zctq + 空白就是英文
    let mut h2 = again(&h);
    h2.type_str("zctq ");
    assert_eq!(h2.s.preedit().text, "zctq ");
}

#[test]
fn shift_english_deleted_before_commit_is_not_learned() {
    let mut h = Harness::new();
    h.type_str("ji3");
    h.tap_shift();
    h.type_str(" zctq");
    h.s.reset(); // 取消，沒有送出
    let mut h2 = again(&h);
    h2.type_str("zctq ");
    assert_ne!(h2.s.preedit().text, "zctq ");
}

#[test]
fn forget_hotkey_on_english_word_stops_auto_english() {
    let mut h = Harness::new();
    h.type_str("repo ");
    assert_eq!(h.s.preedit().text, "repo ");
    h.press(Key::Left, Mods::NONE); // 游標移到 repo 後面
    let r = h.press(Key::Delete, Mods::shift());
    assert!(r.notice.is_some_and(|n| n.contains("repo")));
    assert_eq!(h.s.preedit().text, "repo ", "文字不變，只是之後不再當英文");
    let mut h2 = again(&h);
    h2.type_str("repo ");
    assert_ne!(h2.s.preedit().text, "repo ");
}

#[test]
fn halfwidth_symbol_stays_in_composition() {
    // 半形模式下，組字中打的半形符號留在組字區，Enter 才一起送出
    let mut h = Harness::new();
    h.press(Key::Space, Mods::shift()); // 切半形
    h.type_str("ji3"); // 我
    let r = h.press(Key::Char(b'1'), Mods::shift()); // !
    assert!(r.commit.is_none());
    assert_eq!(h.s.preedit().text, "我!");
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("我!")
    );
}

#[test]
fn width_is_remembered_across_sessions() {
    // 切到別的輸入法再切回來（新的 session）全半形維持
    let mut h = Harness::new();
    let r = h.press(Key::Space, Mods::shift());
    let w = r.width_changed.expect("切換全半形");
    let h2 = again(&h);
    assert_eq!(h2.s.width(), w);
}

/// 打 ㄔㄨㄥˊ ㄎㄞ ㄐㄧ，把第一個字改成「重」後送出
fn correct_chong(h: &mut Harness) -> Option<String> {
    h.type_str("tj/6d9 ru ");
    h.press(Key::Home, Mods::NONE);
    let mut page = h.press(Key::Down, Mods::NONE).candidates.expect("候選窗");
    for _ in 0..page.total_pages {
        if let Some(i) = page.items.iter().position(|w| w == "重") {
            h.press(Key::Char(b'0' + ((i + 1) % 10) as u8), Mods::NONE);
            return h.press(Key::Enter, Mods::NONE).commit;
        }
        page = h.press(Key::Right, Mods::NONE).candidates.expect("候選窗");
    }
    None
}

#[test]
fn correction_is_learned_on_second_time() {
    let mut h = Harness::new();
    h.type_str("tj/6d9 ru ");
    assert_eq!(
        h.s.preedit().text,
        "蟲開機",
        "詞庫預設（若詞庫更新後已正確，這個測試要換例子）"
    );
    h.press(Key::Esc, Mods::NONE);
    h.s.reset();

    assert_eq!(correct_chong(&mut h).as_deref(), Some("重開機"));
    let mut h2 = again(&h);
    h2.type_str("tj/6d9 ru ");
    assert_eq!(h2.s.preedit().text, "蟲開機", "改一次還不學（保守）");
    h2.s.reset();

    assert_eq!(correct_chong(&mut h2).as_deref(), Some("重開機"));
    let mut h3 = again(&h2);
    h3.type_str("tj/6d9 ru ");
    assert_eq!(h3.s.preedit().text, "重開機", "改兩次學起來");
    // 學的是「重開機」這個詞，單獨的 ㄔㄨㄥˊ 不受影響
    h3.s.reset();
    h3.type_str("tj/6");
    assert_eq!(h3.s.preedit().text, "蟲");
}

#[test]
fn correction_undone_before_commit_is_not_counted() {
    let mut h = Harness::new();
    for _ in 0..2 {
        h.type_str("tj/6d9 ru ");
        h.press(Key::Home, Mods::NONE);
        let page = h.press(Key::Down, Mods::NONE).candidates.unwrap();
        let _ = page;
        h.press(Key::Right, Mods::NONE);
        h.press(Key::Char(b'2'), Mods::NONE); // 改成第二頁某個字
        h.s.reset(); // 沒送出
    }
    let mut h2 = again(&h);
    h2.type_str("tj/6d9 ru ");
    assert_eq!(h2.s.preedit().text, "蟲開機");
}

#[test]
fn single_char_candidates_rank_common_reading_and_hide_simplified() {
    // ㄔㄨㄥˊ：「重」（重新、重複…）排第一；簡體字（烛、蛊）不出現
    let mut h = Harness::new();
    h.type_str("tj/6");
    let page = h.press(Key::Down, Mods::NONE).candidates.unwrap();
    // 目前畫面上的字（自動選的「蟲」）排第一，其餘依常用程度：「重」緊接在後
    assert_eq!(page.items[0], h.s.preedit().text, "{:?}", page.items);
    assert_eq!(page.items[1], "重", "{:?}", page.items);
    let mut all = page.items.clone();
    for _ in 1..page.total_pages {
        all.extend(h.press(Key::Right, Mods::NONE).candidates.unwrap().items);
    }
    for c in ["烛", "蛊"] {
        assert!(!all.contains(&c.to_string()), "{c}：{all:?}");
    }
    assert!(all.contains(&"种".to_string()), "繁體也用的字保留：{all:?}");
}

#[test]
fn phrase_and_single_candidates_are_one_list() {
    // 天氣：詞（天氣、天啟…）在前，單字（天、添…）接在後面，同一份清單
    let mut h = Harness::new();
    h.type_str("wu0 fu4");
    h.press(Key::Home, Mods::NONE);
    let first = h.press(Key::Down, Mods::NONE).candidates.unwrap();
    assert_eq!(first.items[0].chars().count(), 2, "{:?}", first.items);
    let mut all = first.items.clone();
    for _ in 1..first.total_pages {
        all.extend(h.press(Key::Right, Mods::NONE).candidates.unwrap().items);
    }
    let single = all
        .iter()
        .position(|w| w.chars().count() == 1)
        .expect("有單字");
    assert!(
        all[single..].iter().all(|w| w.chars().count() == 1),
        "單字在詞之後：{all:?}"
    );
    // 選單字「添」：換算回 chewing 的單字那一組
    let i = all.iter().position(|w| w == "添").expect("添");
    h.press(Key::Esc, Mods::NONE);
    h.press(Key::Down, Mods::NONE);
    for _ in 0..i {
        h.press(Key::Down, Mods::NONE);
    }
    h.press(Key::Enter, Mods::NONE);
    assert!(
        h.s.preedit().text.starts_with('添'),
        "{}",
        h.s.preedit().text
    );
}

#[test]
fn simplified_only_chars_use_taiwan_usage() {
    let dir = tempfile::tempdir().unwrap();
    let e = open_engine(dir.path());
    assert_eq!(e.simplified_only('机'), Some('機'));
    assert_eq!(e.simplified_only('烛'), Some('燭'));
    // 台灣也常用的寫法保留
    for c in ['秘', '群', '后', '种', '機'] {
        assert_eq!(e.simplified_only(c), None, "{c}");
    }
    assert_eq!(e.to_traditional("我的手机"), "我的手機");
}

#[test]
fn composition_bar_hotkey_is_reported_in_any_mode() {
    let mut h = Harness::new();
    let ctrl_shift = Mods {
        ctrl: true,
        shift: true,
        ..Mods::NONE
    };
    let r = h.press(Key::F(11), ctrl_shift);
    assert!(r.eaten && r.toggle_composition_bar);
    h.tap_shift(); // 英文模式也能切換
    assert!(h.press(Key::F(11), ctrl_shift).toggle_composition_bar);
}

#[test]
fn auto_commit_of_long_composition_leaves_no_bopomofo() {
    // chewing 組字超過 39 字時會自動送出前面的字：長度不變，不能誤判成「注音組不成字」而把注音補回去
    let mut h = Harness::new();
    let mut committed = String::new();
    for _ in 0..45 {
        for r in h.type_str("ji3") {
            if let Some(c) = r.commit {
                committed.push_str(&c);
            }
        }
        let text = h.s.preedit().text;
        assert!(
            !text.contains('ㄨ') && !text.contains('ㄛ'),
            "注音殘留：{text}"
        );
    }
    assert!(!committed.is_empty(), "超過長度要自動送出");
    let r = h.press(Key::Enter, Mods::NONE);
    committed.push_str(&r.commit.unwrap_or_default());
    assert_eq!(committed.chars().count(), 45, "{committed}");
    assert!(committed.chars().all(|c| c == '我'));
}

#[test]
fn current_char_is_first_in_menu() {
    // 「犒」這類改選過的字：再打開選單時，現在的字排第一（犒、靠…）
    let mut h = Harness::new();
    h.type_str("d;4"); // ㄎㄠˋ
    let first = h.press(Key::Down, Mods::NONE).candidates.unwrap();
    let chosen = first.items[1].clone();
    h.press(Key::Char(b'2'), Mods::NONE);
    assert_eq!(h.s.preedit().text, chosen);
    let again = h.press(Key::Down, Mods::NONE).candidates.unwrap();
    assert_eq!(again.items[0], chosen, "{:?}", again.items);
    assert_eq!(
        again.items[1], first.items[0],
        "原本的第一個接在後面：{:?}",
        again.items
    );
}

#[test]
fn legacy_normal_boost_is_migrated() {
    // chewing 0.14.0-rc.1 之前一般自訂詞是 10，現在是 0；學到的與固頂不動
    let dir = tempfile::tempdir().unwrap();
    let learning = dir.path().join("learning");
    std::fs::create_dir_all(&learning).unwrap();
    std::fs::write(
        learning.join("user_dict.csv"),
        "酷音,ㄎㄨˋ ㄧㄣ,10\n這穗,ㄓㄜˋ ㄙㄨㄟˋ,30\n天氣,ㄊㄧㄢ ㄑㄧˋ,100\n",
    )
    .unwrap();
    let engine = open_engine(&learning);
    let boost = |w: &str| {
        engine
            .phrases()
            .into_iter()
            .find(|p| p.word == w)
            .unwrap()
            .boost
    };
    assert_eq!(boost("酷音"), zct_core::PhraseEntry::NORMAL);
    assert_eq!(boost("這穗"), zct_core::PhraseEntry::LEARNED);
    assert_eq!(boost("天氣"), zct_core::PhraseEntry::PINNED);
}

fn with_abbrevs(pairs: &[(&str, &str)]) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let engine = open_engine(&dir.path().join("learning"));
    for (abbrev, word) in pairs {
        engine.add_phrase(word, abbrev).unwrap();
    }
    Harness::with_engine(std::sync::Arc::new(engine), Config::default(), None, dir)
}

#[test]
fn abbreviation_turns_into_word_on_space() {
    // tw（ㄔㄊ）組不成注音：按空白直接換成詞，句中也可以
    let mut h = with_abbrevs(&[("tw", "動物園")]);
    h.type_str("tw ");
    assert_eq!(h.s.preedit().text, "動物園");
    h.type_str("wu0 fu4tw ");
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("動物園天氣動物園")
    );
}

#[test]
fn abbreviation_that_is_bopomofo_goes_to_candidates() {
    // su（ㄋㄧ）是合法注音：照常打注音，詞附在候選窗
    let mut h = with_abbrevs(&[("su", "動物園")]);
    h.type_str("su3");
    assert_eq!(h.s.preedit().text, "你");
    let page = h.press(Key::Down, Mods::NONE).candidates.expect("候選窗");
    let i = page
        .items
        .iter()
        .position(|w| w == "動物園")
        .expect("縮寫的詞在候選窗");
    h.press(Key::Char(b'1' + i as u8), Mods::NONE);
    assert_eq!(h.s.preedit().text, "動物園");
}

#[test]
fn abbreviation_in_english_mode_only_inside_composition() {
    let mut h = with_abbrevs(&[("tw", "動物園")]);
    h.type_str("wu0 ");
    h.tap_shift();
    h.type_str("tw ");
    assert_eq!(h.s.preedit().text, "天動物園");
    h.press(Key::Enter, Mods::NONE);
    // 沒有組字時英文模式照打英文
    let r = h.press(Key::Char(b't'), Mods::NONE);
    assert!(!r.eaten);
}

#[test]
fn abbreviation_listed_and_removed_like_phrases() {
    let dir = tempfile::tempdir().unwrap();
    let engine = open_engine(&dir.path().join("learning"));
    engine.add_phrase("動物園", "TW").unwrap();
    assert!(engine.add_phrase("動物園", "tw").is_err(), "已有");
    assert!(
        engine
            .phrases()
            .iter()
            .any(|p| p.word == "動物園" && p.bopomofo == "tw")
    );
    assert!(
        engine
            .phrase_action("動物園", "tw", zct_core::PhraseAction::Pin)
            .is_err()
    );
    engine
        .phrase_action("動物園", "tw", zct_core::PhraseAction::Remove)
        .unwrap();
    assert_eq!(engine.abbreviation("tw"), None);
    // 存檔後重新開啟仍在
    engine.add_phrase("動物園", "tw").unwrap();
    engine.save().unwrap();
    let again = open_engine(&dir.path().join("learning"));
    assert_eq!(again.abbreviation("tw").as_deref(), Some("動物園"));
}

#[test]
fn abbreviation_syncs_like_phrases() {
    let (a_dir, b_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = open_engine(a_dir.path());
    let b = open_engine(b_dir.path());
    a.add_phrase("動物園", "tw").unwrap();
    let text = zct_core::sync::export(&a, "", 100);
    assert!(text.contains("動物園\ttw\tnormal\t100"), "{text}");
    zct_core::sync::import(&b, &text);
    assert_eq!(b.abbreviation("tw").as_deref(), Some("動物園"));
    // 移除也同步
    a.phrase_action("動物園", "tw", zct_core::PhraseAction::Remove)
        .unwrap();
    let text = zct_core::sync::export(&a, &text, 200);
    zct_core::sync::import(&b, &text);
    assert_eq!(b.abbreviation("tw"), None);
}

#[test]
fn abbreviation_drops_separating_space_before_chinese_word() {
    let mut h = with_abbrevs(&[("tw", "動物園"), ("kk", "ok")]);
    // 中文模式：「我」+ 空白 + tw
    h.type_str("ji3 tw ");
    assert_eq!(h.s.preedit().text, "我動物園");
    h.press(Key::Enter, Mods::NONE);
    // 英文模式
    h.type_str("ji3");
    h.tap_shift();
    h.type_str(" tw ");
    assert_eq!(h.s.preedit().text, "我動物園");
    h.press(Key::Enter, Mods::NONE);
    // 換成的不是中文：空白留著
    h.tap_shift();
    h.type_str("ji3");
    h.tap_shift();
    h.type_str(" kk ");
    assert_eq!(h.s.preedit().text, "我 ok");
}

// ---- M9 重新選字 ----

#[test]
fn reconvert_hotkey_asks_platform_for_selection() {
    let mut h = Harness::new();
    let ctrl_shift = Mods {
        ctrl: true,
        shift: true,
        ..Mods::NONE
    };
    let r = h.press(Key::Char(b'/'), ctrl_shift);
    assert!(r.eaten && r.reconvert);
    // 組字中交給 App
    h.type_str("wu0");
    assert!(!h.press(Key::Char(b'/'), ctrl_shift).reconvert);
}

#[test]
fn reconvert_keeps_original_chars_and_enter_commits() {
    let mut h = Harness::new();
    // 「天器」不是平常會組出來的字：載入後每個字仍是原本的字
    let r = h.s.reconvert("天器");
    assert_eq!(r.preedit.text, "天器");
    assert!(h.s.is_composing());
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("天器")
    );
}

#[test]
fn reconvert_esc_puts_original_back() {
    let mut h = Harness::new();
    h.s.reconvert("天氣");
    // 改了一個字之後放棄
    h.press(Key::Home, Mods::NONE);
    h.press(Key::Down, Mods::NONE);
    h.press(Key::Char(b'2'), Mods::NONE);
    let r = h.press(Key::Esc, Mods::NONE);
    assert_eq!(r.commit.as_deref(), Some("天氣"));
    assert!(r.preedit.text.is_empty());
    assert!(!h.s.is_composing());
}

#[test]
fn reconvert_lists_readings_when_ambiguous() {
    let mut h = Harness::new();
    // 「行」有四種讀音，最常用的在前
    let r = h.s.reconvert("行");
    let page = r.candidates.expect("讀音選單");
    assert_eq!(page.items[0], "ㄒㄧㄥˊ");
    assert!(page.items.iter().any(|i| i == "ㄏㄤˊ"));
    assert!(r.preedit.text.is_empty(), "選讀音時 App 裡的選取不動");
    // Esc：什麼都不送出
    let r = h.press(Key::Esc, Mods::NONE);
    assert_eq!(r.commit, None);
    assert!(!h.s.is_composing());
    // 選讀音 → 組字區是原本的字
    h.s.reconvert("行");
    let r = h.press(Key::Char(b'2'), Mods::NONE);
    assert_eq!(r.preedit.text, "行");
    assert_eq!(
        h.press(Key::Enter, Mods::NONE).commit.as_deref(),
        Some("行")
    );
    // 只有一種讀音的詞直接載入
    assert_eq!(h.s.reconvert("銀行").preedit.text, "銀行");
}

#[test]
fn reconvert_rejects_what_it_cannot_handle() {
    let mut h = Harness::new();
    for (text, notice) in [
        ("", "先選取"),
        ("hello", "只能重新選字中文"),
        ("一二三四五六七八九十一二三四五六七八九十一", "一次最多"),
    ] {
        let r = h.s.reconvert(text);
        assert!(
            r.notice.as_deref().is_some_and(|n| n.contains(notice)),
            "{text}: {:?}",
            r.notice
        );
        assert!(!h.s.is_composing());
    }
}

#[test]
fn committed_text_remembers_its_reading() {
    let mut h = Harness::new();
    h.type_str("wu0 fu4");
    h.press(Key::Enter, Mods::NONE);
    let choices = h.s.engine().reading_choices("天氣");
    assert_eq!(choices[0], vec!["ㄊㄧㄢ".to_string(), "ㄑㄧˋ".to_string()]);
}

#[test]
fn arrows_jump_whole_chinese_words_but_delete_one_char() {
    let mut h = Harness::new();
    h.type_str("wu0 fu4"); // 天氣
    assert_eq!(h.s.preedit().cursor, 2);
    // ← 跳過整個詞，選字目標標示整個詞
    let p = h.press(Key::Left, Mods::NONE).preedit;
    assert_eq!((p.cursor, p.target), (0, Some((0, 2))));
    assert_eq!(h.press(Key::Right, Mods::NONE).preedit.cursor, 2);
    // Ctrl + ← / → 逐字移動
    let ctrl = Mods {
        ctrl: true,
        ..Mods::NONE
    };
    let r = h.press(Key::Left, ctrl);
    assert!(r.eaten, "組字中的 Ctrl + ← 不交給 App");
    assert_eq!(r.preedit.cursor, 1);
    h.press(Key::Right, ctrl);
    // Backspace 一次刪一個字
    assert_eq!(h.press(Key::Backspace, Mods::NONE).preedit.text, "天");
}

#[test]
fn ai_never_changes_pronouns() {
    let h = Harness::new();
    let syl = |v: &[&str]| v.iter().map(|s| Some(s.to_string())).collect::<Vec<_>>();
    let e = h.s.engine();
    assert_eq!(
        e.keep_same_reading("你好", &syl(&["ㄋㄧˇ", "ㄏㄠˇ"]), "妳好"),
        "你好"
    );
    assert_eq!(
        e.keep_same_reading("她在", &syl(&["ㄊㄚ", "ㄗㄞˋ"]), "他再"),
        "她再"
    );
}

// ---- T0 智慧選字（需要 assets/dict/ngram.bin；沒有時略過）----

#[test]
fn t0_picks_the_natural_sentence() {
    let Some(mut h) = Harness::t0() else { return };
    // chewing 預設是「蟲開機」
    h.type_str("tj/6d9 ru ");
    assert_eq!(h.s.preedit().text, "重開機");
}

/// 聲調決定是「哪」還是「那」：「那些」大多讀 ㄋㄚˋ，打 ㄋㄚˇ 時是「哪些」
fn tone_picks_na(h: &mut Harness) {
    // 背景載入的詞庫統計載完才有讀音資訊
    h.s.engine().char_usage('一', "ㄧ");
    h.type_str("s83vu, ");
    assert_eq!(h.s.preedit().text, "哪些");
    h.press(Key::Enter, Mods::NONE);
    h.type_str("s84vu, ");
    assert_eq!(h.s.preedit().text, "那些");
}

#[test]
fn tone_decides_between_rare_and_common_readings() {
    tone_picks_na(&mut Harness::new());
}

#[test]
fn t0_respects_the_typed_tone() {
    let Some(mut h) = Harness::t0() else { return };
    tone_picks_na(&mut h);
}

#[test]
fn t0_keeps_what_the_user_picked_and_pinned() {
    let Some(mut h) = Harness::t0() else { return };
    // 和 pin_moves_word_to_top 相同，但開著 T0：選了、設為優先的字不能被重新排序改掉
    let r = highlight_and(&mut h, "汽", Key::Enter, Mods::shift());
    assert_eq!(r.notice.as_deref(), Some("已設為優先：汽"));
    assert!(h.s.preedit().text.ends_with('汽'));
    assert_eq!(candidates_for_qi(&mut h)[0], "汽");
}

/// 「我 love 你」各游標位置按一次 Backspace / Delete：完成的單字一次一個字元
#[test]
fn word_delete_at_every_cursor_position() {
    let cases = [
        (Key::Backspace, 2, "我love 你"),
        (Key::Backspace, 4, "我 lve 你"),
        (Key::Backspace, 6, "我 lov 你"),
        (Key::Backspace, 7, "我 love你"),
        (Key::Delete, 1, "我love 你"),
        (Key::Delete, 2, "我 ove 你"),
        (Key::Delete, 4, "我 loe 你"),
        (Key::Delete, 6, "我 love你"),
    ];
    for (key, pos, want) in cases {
        let mut h = Harness::new();
        english_commit(&mut h, "ji3 love su3");
        h.press(Key::Home, Mods::NONE);
        for _ in 0..pos {
            h.press(Key::Right, ctrl());
        }
        h.press(key, Mods::NONE);
        assert_eq!(h.s.preedit().text, want, "{key:?} 游標 {pos}");
    }
}

#[test]
fn delete_removes_one_char_at_a_time() {
    let mut h = Harness::new();
    english_commit(&mut h, "ji3 love su3");
    h.press(Key::Home, Mods::NONE);
    h.press(Key::Right, Mods::NONE); // 我|
    h.press(Key::Delete, Mods::NONE);
    assert_eq!(h.s.preedit().text, "我love 你");
    h.press(Key::Delete, Mods::NONE);
    assert_eq!(h.s.preedit().text, "我ove 你");
}

#[test]
fn backspace_right_after_finished_word_in_middle_deletes_one_char() {
    // 從最後往左跳到 love 後面再 Backspace
    let mut h = Harness::new();
    english_commit(&mut h, "ji3 love su3");
    h.press(Key::Left, Mods::NONE); // |你
    h.press(Key::Left, ctrl()); // love|
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "我 lov 你");
}

fn select_config(
    side: zct_core::config::SelectSide,
    after: zct_core::config::AfterSelect,
) -> Config {
    let mut c = Config::default();
    c.candidates.select = side;
    c.candidates.after_select = after;
    c
}

/// 天氣很好，游標停在 `at`
fn tianqi_henhao(config: Config, at: usize) -> Harness {
    let mut h = Harness::with_config(config);
    h.type_str("wu0 fu4cp3cl3");
    assert_eq!(h.s.preedit().text, "天氣很好");
    h.press(Key::Home, Mods::NONE);
    for _ in 0..at {
        h.press(Key::Right, ctrl());
    }
    assert_eq!(h.s.preedit().cursor, at);
    h
}

/// 天氣|很好：前選選「天氣」、後選選「很好」；Enter 選目前的詞（不改字）後游標依設定移動
#[test]
fn select_side_and_cursor_jump_combinations() {
    use zct_core::config::{AfterSelect as A, SelectSide as S};
    let cases = [
        (S::After, A::Forward, (2, 2), 4),
        (S::After, A::Stay, (2, 2), 2),
        (S::After, A::Backward, (2, 2), 2),
        (S::Before, A::Forward, (0, 2), 2),
        (S::Before, A::Stay, (0, 2), 2),
        (S::Before, A::Backward, (0, 2), 0),
    ];
    for (side, after, target, cursor) in cases {
        let mut h = tianqi_henhao(select_config(side, after), 2);
        h.press(Key::Down, Mods::NONE);
        let p = h.s.preedit();
        assert_eq!(p.target, Some(target), "{side:?} {after:?} 選字目標");
        assert_eq!(p.cursor, 2, "{side:?} {after:?} 選字中游標不動");
        assert_eq!(
            h.s.candidates().unwrap().items[0],
            if side == S::Before {
                "天氣"
            } else {
                "很好"
            }
        );
        h.press(Key::Enter, Mods::NONE);
        let p = h.s.preedit();
        assert_eq!(p.text, "天氣很好");
        assert_eq!(p.cursor, cursor, "{side:?} {after:?} 選完游標");
    }
}

/// 邊界：前選在最前面選第一個字開始的詞、後選在最後選最後一個字；前選在最後選最後一個詞
#[test]
fn select_side_at_edges() {
    use zct_core::config::{AfterSelect as A, SelectSide as S};
    let cases = [
        (S::Before, 0, (0, 2)),
        (S::Before, 4, (2, 2)),
        (S::After, 0, (0, 2)),
        (S::After, 4, (3, 1)),
    ];
    for (side, at, target) in cases {
        let mut h = tianqi_henhao(select_config(side, A::Forward), at);
        h.press(Key::Down, Mods::NONE);
        assert!(h.s.candidates().is_some(), "{side:?} 游標 {at}");
        assert_eq!(h.s.preedit().target, Some(target), "{side:?} 游標 {at}");
    }
}

#[test]
fn before_select_esc_returns_cursor() {
    use zct_core::config::{AfterSelect as A, SelectSide as S};
    let mut h = tianqi_henhao(select_config(S::Before, A::Forward), 2);
    h.press(Key::Down, Mods::NONE);
    h.press(Key::Esc, Mods::NONE);
    assert!(h.s.candidates().is_none());
    assert_eq!(h.s.preedit().cursor, 2);
}

#[test]
fn before_select_changes_word_before_cursor() {
    // 前選換掉游標前的字：天氣很好|，選「好」以外的單字，只有最後一個字改變
    use zct_core::config::{AfterSelect as A, SelectSide as S};
    let mut h = tianqi_henhao(select_config(S::Before, A::Stay), 4);
    h.press(Key::Down, Mods::NONE);
    let items = h.s.candidates().unwrap().items;
    let single = items
        .iter()
        .position(|w| w.chars().count() == 1 && w != "好")
        .expect("單字候選");
    let word = items[single].clone();
    for _ in 0..single {
        h.press(Key::Down, Mods::NONE);
    }
    h.press(Key::Enter, Mods::NONE);
    let p = h.s.preedit();
    assert_eq!(p.text, format!("天氣很{word}"));
    assert_eq!(p.cursor, 4);
}

#[test]
fn before_select_hint_marks_word_before_cursor() {
    use zct_core::config::{AfterSelect as A, SelectSide as S};
    let h = tianqi_henhao(select_config(S::Before, A::Forward), 2);
    assert_eq!(h.s.preedit().target, Some((0, 2)));
    let h = tianqi_henhao(select_config(S::Before, A::Forward), 4);
    assert_eq!(h.s.preedit().target, None, "游標在最後不標示");
}

/// 操作習慣蓋過自己的設定，但不改掉它（切回自訂就恢復）
#[test]
fn habit_overrides_selection_settings() {
    use zct_core::config::{AfterSelect as A, Habit, SelectSide as S};
    let cases = [
        (Habit::Windows, (0, 2), 2),
        (Habit::Macos, (2, 2), 2),
        (Habit::Custom, (0, 2), 0),
    ];
    for (habit, target, cursor) in cases {
        // 自己設定的是 前選 + 移到詞前面
        let mut config = select_config(S::Before, A::Backward);
        config.candidates.habit = habit;
        let mut h = tianqi_henhao(config.clone(), 2);
        h.press(Key::Down, Mods::NONE);
        assert_eq!(h.s.preedit().target, Some(target), "{habit:?}");
        h.press(Key::Enter, Mods::NONE);
        assert_eq!(h.s.preedit().cursor, cursor, "{habit:?}");
        assert_eq!(config.candidates.select, S::Before, "自己的設定還在");
        assert_eq!(config.candidates.after_select, A::Backward);
    }
}

fn show_keys_config(typing_candidates: bool) -> Config {
    let mut c = Config::default();
    c.mixed.typing = if typing_candidates {
        zct_core::config::TypingDisplay::KeysAndChars
    } else {
        zct_core::config::TypingDisplay::Keys
    };
    c
}

/// 顯示按鍵字母：打字中組字區是字母，注音在只顯示的小視窗；打完就消失
#[test]
fn show_keys_puts_letters_in_preedit_and_bopomofo_in_popup() {
    // （按鍵, 組字區, 小視窗）
    let steps = [
        ("ji3", "我", None),
        (" ", "我 ", None),
        ("l", "我 l", Some("ㄠ")),
        ("o", "我 lo", Some("ㄟ")),
        ("v", "我 lov", Some("ㄒㄟ")),
        ("e", "我 love", Some("ㄍㄟ")),
        (" ", "我 love ", None),
        ("su", "我 love su", Some("ㄋㄧ")),
        ("3", "我 love 你", None),
    ];
    let mut h = Harness::with_config(show_keys_config(false));
    for (keys, preedit, popup) in steps {
        english_commit(&mut h, keys);
        assert_eq!(h.s.preedit().text, preedit, "{keys}");
        let page = h.s.candidates();
        match popup {
            Some(b) => {
                let page = page.unwrap_or_else(|| panic!("{keys}：沒有小視窗"));
                assert!(page.is_display_only());
                assert_eq!(page.items, vec![b.to_string()], "{keys}");
            }
            None => assert!(page.is_none(), "{keys}：小視窗應該消失"),
        }
    }
}

#[test]
fn show_keys_backspace_clears_unfinished_word() {
    let mut h = Harness::with_config(show_keys_config(false));
    english_commit(&mut h, "ji3 lovw");
    assert_eq!(h.s.preedit().text, "我 lovw");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "我 ");
    assert!(h.s.candidates().is_none(), "小視窗也消失");
}

#[test]
fn typing_candidates_list_common_chars_after_bopomofo() {
    let mut h = Harness::with_config(show_keys_config(true));
    h.s.engine().char_usage('一', "ㄧ"); // 等詞庫統計載入
    english_commit(&mut h, "su");
    let page = h.s.candidates().expect("小視窗");
    assert!(page.is_display_only());
    assert_eq!(page.items[0], "ㄋㄧ");
    assert!(page.items.len() > 1, "{:?}", page.items);
    assert!(page.items.iter().any(|w| w == "你"), "{:?}", page.items);
}

#[test]
fn show_keys_off_keeps_bopomofo_in_preedit() {
    let mut h = Harness::new();
    english_commit(&mut h, "su");
    assert_eq!(h.s.preedit().text, "ㄋㄧ");
    assert!(h.s.candidates().is_none());
}

#[test]
fn new_config_session_keeps_mode_and_shows_keys() {
    let mut h = Harness::new();
    h.tap_shift();
    assert_eq!(h.s.mode(), InputMode::English);
    assert!(h.s.is_idle());

    // 設定變更：換成新設定的 session，沿用中英狀態
    let mut fresh = Harness::with_config(show_keys_config(false));
    fresh.s.keep_state_of(&h.s);
    assert_eq!(fresh.s.mode(), InputMode::English);
    fresh.tap_shift();
    fresh.type_str("l");
    assert_eq!(fresh.s.preedit().text, "l");
    assert!(!fresh.s.is_idle());
}

#[test]
fn brand_names_become_english() {
    // 一般字典沒有品牌名：「測試 google」曾變成「測試 高」
    for word in ["google", "facebook", "github", "iphone"] {
        let mut h = Harness::new();
        h.type_str(&format!("hk4g4 {word} "));
        let text = h.s.preedit().text;
        assert!(text.ends_with(&format!("{word} ")), "{word}: {text}");
    }
}

fn english_first() -> Harness {
    let mut c = Config::default();
    c.mixed.english = zct_core::config::EnglishWords::EnglishFirst;
    Harness::with_config(c)
}

/// 英文優先：組不成注音就轉英文，之後的按鍵都是字元本身，空白結束單字；輸入法維持中文模式
#[test]
fn english_first_switches_on_invalid_bopomofo() {
    // （按鍵, 組字區）
    let cases = [
        ("love ", "love "),       // ㄠ 後面接 ㄟ：結構不可能
        ("lovr ", "lovr "),       // 打錯的字照打
        ("lov3467 ", "lov3467 "), // 聲調鍵（數字）是字元本身
        ("eu3", "eu3"),           // ㄍㄧˇ 沒有字
        ("eu3x ", "eu3x "),
        ("eu ", "eu "),    // ㄍㄧ 一聲也沒有字：空白結束單字
        ("hk4g4", "測試"), // 合法注音照常
        ("hk4g4 google ", "測試 google "),
        ("love su3", "love 你"), // 單字結束後回到注音
        ("us3", "你"),           // 注音不用照順序：ㄧㄋˇ 就是 ㄋㄧˇ
        ("8z3", "法"),           // ㄚㄈˇ → ㄈㄚˇ
        ("uu ", "uu "),          // 同一種注音打兩次（兩個介音）才是英文
    ];
    for (keys, want) in cases {
        let mut h = english_first();
        h.type_str(keys);
        assert_eq!(h.text(), want, "{keys}");
        assert_eq!(h.s.mode(), InputMode::Chinese, "{keys}");
    }
}

/// 英文優先＋Caps Lock：組字區的按鍵、轉成的英文從第一個字母就是大寫；中文照打
#[test]
fn english_first_caps_lock_uppercases_from_the_first_key() {
    let caps = Mods {
        caps_lock: true,
        ..Mods::NONE
    };
    let mut c = Config::default();
    c.mixed.english = zct_core::config::EnglishWords::EnglishFirst;
    c.mixed.typing = zct_core::config::TypingDisplay::Keys;
    let mut h = Harness::with_config(c);
    h.press(Key::Char(b'l'), caps);
    assert_eq!(h.s.preedit().text, "L", "打到一半的按鍵也是大寫");
    for b in *b"ove" {
        h.press(Key::Char(b), caps);
    }
    assert_eq!(h.s.preedit().text, "LOVE");
    h.press(Key::Space, caps);
    assert_eq!(h.text(), "LOVE ");

    let mut h = english_first();
    for b in *b"hk4" {
        h.press(Key::Char(b), caps);
    }
    assert_eq!(h.s.preedit().text, "測", "中文照打");
}

#[test]
fn english_first_backspace_clears_unfinished_word() {
    let mut h = english_first();
    h.type_str("su3 lov");
    assert_eq!(h.s.preedit().text, "你 lov");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "你 ", "還沒按空白：整個刪");
    h.type_str("love ");
    assert_eq!(h.s.preedit().text, "你 love ");
    h.press(Key::Backspace, Mods::NONE);
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "你 lov", "按過空白：一次一個字元");

    // 整個刪掉後回到注音
    let mut h = english_first();
    h.type_str("lo");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "");
    h.type_str("su3");
    assert_eq!(h.s.preedit().text, "你");
}

#[test]
fn shift_english_backspace_clears_unfinished_word() {
    // 組字中 Shift 切英文打的單字：還沒按空白時整個刪；移動過游標就是完成的字
    let mut h = Harness::new();
    h.type_str("ji3");
    h.tap_shift();
    h.type_str(" zctq");
    assert_eq!(h.s.preedit().text, "我 zctq");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "我 ");
    h.type_str("zctq");
    h.press(Key::Left, Mods::NONE);
    h.press(Key::End, Mods::NONE);
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "我 zct");
}

#[test]
fn english_first_word_keeps_shift_case_and_ends_on_other_keys() {
    let mut h = english_first();
    h.type_str("lo");
    h.press(Key::Char(b'v'), Mods::shift());
    assert_eq!(h.s.preedit().text, "loV");
    // Enter 送出整句
    let r = h.press(Key::Enter, Mods::NONE);
    assert_eq!(r.commit.as_deref(), Some("loV"));
    assert_eq!(h.s.mode(), InputMode::Chinese);
}

/// 英文優先：符號是單字的一部分（網址、檔名、縮寫），符號後面的空白才結束單字
#[test]
fn english_first_symbols_stay_in_the_word_until_space() {
    let cases = [
        ("google.com.tw ", "google.com.tw "), // .tw 本來會變成注音
        ("readme.md ", "readme.md "),
        ("e-mail ", "e-mail "),
        ("foo/bar ", "foo/bar "),
        ("hello, su3", "hello, 你"), // 符號＋空白，之後回到注音
        ("love; su3", "love; 你"),
    ];
    for (keys, want) in cases {
        let mut h = english_first();
        h.type_str(keys);
        assert_eq!(h.text(), want, "{keys}");
    }
    // Shift 的符號也一樣
    let mut h = english_first();
    h.type_str("love");
    h.press(Key::Char(b'1'), Mods::shift());
    assert_eq!(h.s.preedit().text, "love!");
    assert_eq!(h.committed, "", "還沒按空白：單字還在打");
    h.type_str(" ");
    assert_eq!(h.committed, "love! ");
}

/// 英文優先：還沒完成的單字按 Backspace 刪到上一個符號為止，符號一次刪一個；單字還有剩就接著打英文
#[test]
fn english_first_backspace_stops_at_symbols() {
    let mut h = english_first();
    h.type_str("google.com");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "google.");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "google");
    h.type_str(".tw ");
    assert_eq!(h.text(), "google.tw ", "單字還在：.tw 照樣是英文");

    let mut h = english_first();
    h.type_str("google.com");
    for _ in 0..3 {
        h.press(Key::Backspace, Mods::NONE);
    }
    assert_eq!(h.s.preedit().text, "");
    h.type_str("su3");
    assert_eq!(h.s.preedit().text, "你", "整個刪光後回到注音");

    // ` 前綴刪掉後不再等符號鍵
    let mut h = english_first();
    h.type_str("love`");
    h.press(Key::Backspace, Mods::NONE);
    h.type_str(", ");
    assert_eq!(h.text(), "love, ");
}

/// 英文優先：單字後面 ` 再按符號鍵打出全形符號，單字到此結束
#[test]
fn english_first_backtick_symbol_finishes_the_word() {
    let mut h = english_first();
    h.type_str("hello`,su3");
    assert_eq!(h.text(), "hello，你");
    // ` 後面接空白：` 留著當一般字元，空白結束單字
    let mut h = english_first();
    h.type_str("love` ");
    assert_eq!(h.text(), "love` ");
}

/// 英文優先：組字區只有英文時，單字打完（空白）就送出，App 才看得到（瀏覽器網址列的「gg 」）
#[test]
fn english_first_commits_english_only_composition() {
    let mut h = english_first();
    let rs = h.type_str("gg ");
    assert_eq!(rs[2].commit.as_deref(), Some("gg "));
    assert!(!h.s.is_composing());
    // 空白結束的不合法注音（ㄍㄧ 一聲）也一樣
    let mut h = english_first();
    h.type_str("eu ");
    assert_eq!(h.committed, "eu ");
    // 還沒打完的單字留在組字區
    let mut h = english_first();
    h.type_str("gg");
    assert_eq!(h.committed, "");
    assert_eq!(h.s.preedit().text, "gg");
}

#[test]
fn shift_english_punctuation_finishes_the_word() {
    let mut h = Harness::new();
    h.type_str("ji3");
    h.tap_shift();
    h.type_str(" zct,");
    assert_eq!(h.s.preedit().text, "我 zct,");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(
        h.s.preedit().text,
        "我 zct",
        "標點之後是完成的單字：只刪一個字元"
    );
}

#[test]
fn chinese_first_keeps_invalid_bopomofo() {
    let mut h = Harness::new();
    h.type_str("lo");
    assert_ne!(h.s.preedit().text, "lo");
    h.type_str("vr ");
    assert!(!h.s.preedit().text.contains("lovr"));
}

#[test]
fn candidate_display_labels_pins_and_the_active_column() {
    let items: Vec<_> = (0..10).map(|i| format!("候選{i}")).collect();
    let page = zct_core::CandidatePage {
        items: items.clone(),
        pinned: vec![true],
        page: 7,
        first_column: 6,
        columns: vec![vec!["上一欄".into()], vec!["舊內容".into()]],
        highlight: 9,
        total_pages: 8,
    };
    assert_eq!(page.selected_row(), Some(9));
    assert_eq!(page.row_label(0), "1★");
    assert_eq!(page.row_label(9), "0");
    assert_eq!(page.row_label(10), "");
    assert_eq!(page.visible_columns().nth(1), Some(items.as_slice()));
    let hint = zct_core::CandidatePage::display_only(vec!["ㄋㄧ".into()]);
    assert_eq!(hint.selected_row(), None);
    assert_eq!(hint.row_label(0), "");
}

#[test]
fn english_first_with_keys_shown_types_hello_after_chinese() {
    let mut c = Config::default();
    c.mixed.english = zct_core::config::EnglishWords::EnglishFirst;
    c.mixed.typing = zct_core::config::TypingDisplay::Keys;
    let mut h = Harness::with_config(c);
    h.type_str("su3cl3 hello ");
    assert_eq!(h.s.preedit().text, "你好 hello ");
}

#[test]
fn tone_turns_preceding_single_sounds_into_bopomofo() {
    // ㄐ醫恩 + ˇ → ㄐㄧㄣˇ：游標前連續的單音（注音符號、讀音只有一個注音的字）換回注音
    let mut h = Harness::new();
    h.type_str("ji3u p "); // 我 + ㄧ一聲的字 + ㄣ一聲的字
    let before = h.s.preedit().text;
    assert_eq!(before.chars().count(), 3, "{before}");
    h.press(Key::Char(b'3'), Mods::NONE);
    assert_eq!(h.s.preedit().text, "我ㄧㄣˇ", "「我」不是單音，不換");
    // 前面不是單音：只加上聲調符號
    let mut h = Harness::new();
    h.type_str("ji3"); // 我
    h.press(Key::Char(b'4'), Mods::NONE);
    assert_eq!(h.s.preedit().text, "我ˋ");
}

/// App 自己結束組字（Discord 的標題輸入框）：組好的字送出，打到一半的音節留著接著打
#[test]
fn terminated_composition_keeps_the_unfinished_syllable() {
    let c_keys = || {
        let mut c = Config::default();
        c.mixed.english = zct_core::config::EnglishWords::EnglishFirst;
        c.mixed.typing = zct_core::config::TypingDisplay::Keys;
        c
    };
    let mut h = Harness::with_config(c_keys());
    h.type_str("cj86vm"); // ㄏㄨㄚˊ + ㄒㄩ
    let r = h.s.composition_terminated();
    assert_eq!(r.commit.as_deref(), Some("華"));
    assert_eq!(r.preedit.text, "vm", "還在打的音節留著");
    h.type_str(",3");
    assert_eq!(h.s.preedit().text, "雪");

    // Discord 頻道名稱刪掉組字區的「,」（ㄝ）：音節裡的 ㄝ 還在
    let mut h = Harness::with_config(c_keys());
    h.type_str("vm,");
    assert_eq!(h.s.preedit().text, "vm,");
    assert_eq!(h.s.composition_terminated().commit, None);
    h.type_str("3");
    assert_eq!(h.s.preedit().text, "雪");
    let mut h = Harness::with_config(c_keys());
    h.type_str(",");
    assert_eq!(
        h.s.composition_terminated().preedit.text,
        ",",
        "單獨的 ㄝ 也接著打"
    );
    h.type_str(" ");
    assert_eq!(h.s.preedit().text, "ㄝ");

    // 英文優先的單字打到一半：接著打的還是英文
    let mut h = english_first();
    h.type_str("lov");
    assert_eq!(h.s.composition_terminated().commit.as_deref(), Some("lov"));
    h.type_str("e ");
    assert_eq!(h.committed, "e ");

    // 沒有組好的字：什麼都不送出
    let mut h = english_first();
    h.type_str("vm");
    assert_eq!(h.s.composition_terminated().commit, None);
    h.type_str(",3");
    assert_eq!(h.s.preedit().text, "雪");
}

/// 注音打到一半切英文再切回中文：剛才的按鍵不會跟著下一個鍵冒出來
#[test]
fn shift_tap_drops_the_unfinished_syllable_for_good() {
    let mut c = Config::default();
    c.mixed.english = zct_core::config::EnglishWords::EnglishFirst;
    c.mixed.typing = zct_core::config::TypingDisplay::Keys;
    let mut h = Harness::with_config(c);
    h.type_str(".md");
    assert_eq!(h.s.preedit().text, ".md");
    let r = h.tap_shift();
    assert!(r.preedit.text.is_empty() && r.candidates.is_none());
    let r = h.tap_shift();
    assert!(r.preedit.text.is_empty() && r.candidates.is_none());
    h.press(Key::Char(b'a'), Mods::NONE);
    assert_eq!(h.s.preedit().text, "a", "不接上剛才的 .md");
    assert_eq!(h.s.candidates().unwrap().items, vec!["ㄇ"]);
}

/// ` ] 關上前面還沒關的括號；組字區裡的和剛送出的都算
#[test]
fn backtick_bracket_closes_the_open_bracket() {
    let mut h = Harness::new();
    h.press(Key::Char(b'['), Mods::NONE);
    assert_eq!(h.s.preedit().text, "［");
    let mut h = Harness::new();
    h.type_str("`[su3`]");
    assert_eq!(h.s.preedit().text, "［你］");

    // 前面是「（組字區裡）
    let mut h = Harness::with_config(symbol_keys(
        PrimarySymbols::Backtick,
        SecondarySymbols::Layer,
    ));
    h.type_str("[su3`]");
    assert_eq!(h.s.preedit().text, "「你」");
    // 已經送出的也算
    let mut h = Harness::with_config(symbol_keys(
        PrimarySymbols::Backtick,
        SecondarySymbols::Layer,
    ));
    h.type_str("[su3");
    h.press(Key::Enter, Mods::NONE);
    h.type_str("ji3`]");
    assert_eq!(h.text(), "「你我」");
    // 沒有還沒關的括號：照鍵帽打出 ］
    let mut h = Harness::new();
    h.type_str("su3`]");
    assert_eq!(h.s.preedit().text, "你］");
}

/// 組字區裡的符號按 ↓：列出同一類的符號，選了就換掉那個符號
#[test]
fn down_on_a_symbol_lists_related_symbols() {
    let mut h = Harness::new();
    h.type_str("su3`]");
    let r = h.press(Key::Down, Mods::NONE);
    let items = r.candidates.unwrap().items;
    assert_eq!(items[0], "］", "原本的符號排第一");
    assert!(items.contains(&"」".to_string()) && items.contains(&"）".to_string()));
    let n = items.iter().position(|s| s == "」").unwrap() + 1;
    h.type_str(&n.to_string());
    assert_eq!(h.s.preedit().text, "你」");
    assert!(h.s.candidates().is_none());
    // 換完還能接著打
    h.type_str("ji3");
    assert_eq!(h.s.preedit().text, "你」我");

    // ，也是：列出 、 , ﹐…；Esc 取消不改
    let mut h = Harness::new();
    h.type_str("su3`,");
    let r = h.press(Key::Down, Mods::NONE);
    assert_eq!(r.candidates.unwrap().items[..2], ["，", "、"]);
    h.press(Key::Esc, Mods::NONE);
    assert_eq!(h.s.preedit().text, "你，");
    // 中文字照常選字
    let mut h = Harness::new();
    h.type_str("su3");
    let r = h.press(Key::Down, Mods::NONE);
    assert!(r.candidates.unwrap().items.contains(&"你".to_string()));
}

/// 依美式鍵盤打出這串字：大寫字母與上排符號用 Shift
fn type_text(h: &mut Harness, text: &str) {
    for c in text.chars() {
        let (key, shift) = match c {
            '_' => ('-', true),
            '(' => ('9', true),
            ':' => (';', true),
            '@' => ('2', true),
            c => (c.to_ascii_lowercase(), c.is_ascii_uppercase()),
        };
        let key = if key == ' ' {
            Key::Space
        } else {
            Key::Char(key as u8)
        };
        h.press(key, if shift { Mods::shift() } else { Mods::NONE });
    }
}

/// 英文優先：音節打到一半（my = ㄗㄩ）接符號或 Shift + 字母，按鍵就是英文，不會消失
#[test]
fn english_first_symbol_or_capital_turns_the_syllable_into_english() {
    for half_width in [false, true] {
        for text in [
            "my_", "my_name", "my(", "my:", "my@", "my=", "my[", "my'", "my\\", "su_", "myName",
            "My_", "MyName", "Hello", "love_",
        ] {
            let mut h = english_first();
            if half_width {
                half(&mut h);
            }
            type_text(&mut h, text);
            // 句首用 Shift 打的字母直接送出，其餘留在組字區
            assert_eq!(h.text(), text, "half={half_width}");
            let sent = if text.starts_with(char::is_uppercase) {
                &text[..1]
            } else {
                ""
            };
            assert_eq!(h.committed, sent, "{text}");
        }
    }
    // 前面的中文留著；空白結束單字，之後回到注音
    let mut h = english_first();
    type_text(&mut h, "su3my_ MyName su3");
    assert_eq!(h.s.preedit().text, "你my_ MyName 你");
    // 數字鍵盤也一樣
    let mut h = english_first();
    type_text(&mut h, "my");
    h.press(Key::Numpad(b'1'), Mods::NONE);
    assert_eq!(h.s.preedit().text, "my1");
}

/// 中文優先：音節打到一半按符號只提示，注音留著接著打
#[test]
fn chinese_first_symbol_does_not_drop_the_syllable() {
    let mut h = Harness::new();
    h.type_str("su3cl");
    for (key, mods) in [
        (Key::Char(b'-'), Mods::shift()),
        (Key::Char(b'['), Mods::NONE),
        (Key::Numpad(b'1'), Mods::NONE),
    ] {
        let r = h.press(key, mods);
        assert!(r.eaten && r.bell && r.commit.is_none(), "{key:?}");
        assert_eq!(h.s.preedit().text, "你ㄏㄠ", "{key:?}");
    }
    h.type_str("3");
    assert_eq!(h.s.preedit().text, "你好");
}

/// 還沒完成的英文按 Backspace：前面是英文單字的符號才停下，打錯的注音整段刪掉
#[test]
fn backspace_stops_only_at_symbols_after_english() {
    let cases = [
        ("google.com", "google."),
        ("google.com.tw", "google.com."),
        ("index.html", "index."),
        ("foo/bar", "foo/"),
        ("my_name", "my_"), // _ 不是注音鍵
        ("f;e", ""),
        ("ru/f", ""),
        ("5/f", ""),
        ("cl;e", ""),
        ("vu;d", ""),
        ("f;", ""),
        ("fb.com", ""),
        ("zct.rs", ""),
    ];
    for (keys, want) in cases {
        let mut h = english_first();
        type_text(&mut h, keys);
        h.press(Key::Backspace, Mods::NONE);
        assert_eq!(h.text(), want, "{keys}");
    }
    // 前面的中文留著；加進詞庫的英文不限長度
    let mut h = english_first();
    h.type_str("su3f;e");
    assert_eq!(h.s.preedit().text, "你f;e");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.s.preedit().text, "你");
    let mut h = english_first();
    h.s.engine().add_phrase("fb", "").unwrap();
    h.type_str("fb.com");
    h.press(Key::Backspace, Mods::NONE);
    assert_eq!(h.text(), "fb.");
}

/// ↑：剛打的字換成按鍵、注音，再按回到原本的字
#[test]
fn up_cycles_char_keys_and_bopomofo() {
    // （按鍵, 每按一次 ↑ 的畫面）
    let cases: [(&str, &[&str]); 8] = [
        ("zo ", &["非", "zo", "ㄈㄟ", "非", "zo"]),
        ("5 ", &["之", "5", "ㄓ", "之"]),
        ("su3cl3", &["你好", "你cl3", "你ㄏㄠˇ", "你好"]),
        ("us3", &["你", "us3", "ㄋㄧˇ", "你"]), // 按鍵照打的順序
        ("su3zo", &["你ㄈㄟ", "你非", "你zo", "你ㄈㄟ", "你非"]), // 還沒打完
        ("eu3", &["ㄍㄧˇ", "eu3", "ㄍㄧˇ", "eu3"]), // 組不成字
        ("su3`,", &["你，", "你，"]),           // 符號沒有按鍵可換
        ("hello ", &["hello ", "hello "]),
    ];
    for (keys, want) in cases {
        let mut h = Harness::new();
        h.s.engine().char_usage('一', "ㄧ"); // 等詞庫統計載入
        h.type_str(keys);
        let mut got = vec![h.text()];
        for _ in 1..want.len() {
            h.press(Key::Up, Mods::NONE);
            got.push(h.text());
        }
        assert_eq!(got, want, "{keys}");
    }
}

/// 換完接著打的還是注音：5月、ㄓ是
#[test]
fn typing_goes_on_after_up() {
    let cases = [
        ("5 ^m,4", "5月"),
        ("5 ^^g4", "ㄓ是"),
        ("su^3", "suˇ"), // 換成文字後，聲調鍵是單獨的符號
    ];
    for (keys, want) in cases {
        let mut h = Harness::new();
        h.s.engine().char_usage('一', "ㄧ"); // 等詞庫統計載入
        h.type_str(keys);
        assert_eq!(h.text(), want, "{keys}");
    }
    // 換一輪回來，和沒按過 ↑ 一樣
    let mut plain = Harness::new();
    plain.type_str("5 m,4");
    let mut h = Harness::new();
    h.type_str("5 ^^^m,4");
    assert_eq!(h.text(), plain.text());
    let mut h = Harness::new();
    h.type_str("5 ^");
    h.press(Key::Enter, Mods::NONE);
    assert_eq!(h.committed, "5");
}

/// 自己選過的字、前後的字，換一輪回來都不變；游標前移時換的是 ↓ 會選的那個字
#[test]
fn up_keeps_chosen_words() {
    let mut h = Harness::new();
    h.type_str("zo ");
    let items = h.press(Key::Down, Mods::NONE).candidates.unwrap().items;
    let n = items.iter().position(|w| w != "非").unwrap();
    let word = items[n].clone();
    h.type_str(&(n + 1).to_string());
    assert_eq!(h.s.preedit().text, word);
    h.type_str("^");
    assert_eq!(h.s.preedit().text, "zo");
    h.type_str("^^");
    assert_eq!(h.s.preedit().text, word, "選過的字還在");

    let mut h = Harness::new();
    h.type_str("wu0 fu4cp3cl3");
    let text = h.s.preedit().text;
    assert_eq!(text, "天氣很好");
    h.press(Key::Home, Mods::NONE);
    let cursor = h.s.preedit().cursor;
    h.type_str("^");
    assert_eq!(h.s.preedit().text, "wu0氣很好");
    h.type_str("^");
    assert_eq!(h.s.preedit().text, "ㄊㄧㄢ氣很好");
    h.type_str("^");
    assert_eq!(h.s.preedit().text, text);
    assert_eq!(h.s.preedit().cursor, cursor, "游標在原位");
}

/// 英文優先：打字照舊；轉成英文的單字按 ↑ 換成注音符號，再按換回來接著打
#[test]
fn english_first_up_cycles_too() {
    let mut h = english_first();
    h.type_str("su3");
    assert_eq!(h.text(), "你");
    h.type_str("^");
    assert_eq!(h.text(), "su3");
    let mut h = english_first();
    h.type_str("f;e");
    assert_eq!(h.text(), "f;e");
    h.type_str("^");
    assert_eq!(h.text(), "ㄑㄤㄍ");
    h.type_str("^u3 ");
    assert_eq!(h.text(), "f;eu3 ");
}

/// 剛好也是一個音節的英文（no、url），不管有沒有按空白，都能換成中文、英文、注音；
/// 組字區顯示按鍵時，每按一次都看得出變化
#[test]
fn up_cycles_words_that_are_also_a_syllable() {
    use zct_core::config::EnglishWords;
    let cases: [(&str, &[&str]); 7] = [
        ("no", &["no", "塞", "no", "ㄙㄟ", "塞"]),
        ("no ", &["塞", "no", "ㄙㄟ", "塞"]),
        ("url", &["url", "交", "url", "ㄐㄧㄠ", "交"]),
        ("url ", &["url ", "交", "ㄐㄧㄠ", "url "]),
        ("su3no", &["你no", "你塞", "你no", "你ㄙㄟ", "你塞"]),
        ("go", &["go", "ㄕㄟ", "go", "ㄕㄟ"]), // 一聲沒有字
        ("map ", &["map ", "ㄇㄩㄣ", "map "]),
    ];
    for english in [EnglishWords::EnglishFirst, EnglishWords::ChineseFirst] {
        for (keys, want) in cases {
            let mut c = show_keys_config(false);
            c.mixed.english = english;
            let mut h = Harness::with_config(c);
            h.s.engine().char_usage('一', "ㄧ"); // 等詞庫統計載入
            h.type_str(keys);
            let mut got = vec![h.text()];
            for _ in 1..want.len() {
                h.type_str("^");
                assert!(h.s.candidates().is_none());
                got.push(h.text());
            }
            assert_eq!(got, want, "{english:?} {keys}");
        }
    }
    // 換成英文後接著打空白，不會再變成中文
    let mut h = Harness::with_config(show_keys_config(false));
    h.s.engine().char_usage('一', "ㄧ");
    h.type_str("no^^ ");
    assert_eq!(h.text(), "no ");
    // 還沒打完就按 ↓：也列得出中文
    let mut h = Harness::with_config(show_keys_config(false));
    h.s.engine().char_usage('一', "ㄧ");
    h.type_str("no");
    assert_eq!(down(&mut h), ["塞", "no", "ㄙㄟ"]);
}

fn down(h: &mut Harness) -> Vec<String> {
    let page = h.press(Key::Down, Mods::NONE).candidates;
    page.map_or_else(Vec::new, |p| p.items)
}

/// ↓ 打開又取消（沒有改變）：接著按 ↑ 還是同一段
#[test]
fn up_goes_on_after_down_without_changes() {
    for close in [Key::Esc, Key::Enter] {
        let mut h = Harness::new();
        h.type_str("zo ^");
        for want in ["ㄈㄟ", "非", "zo", "ㄈㄟ"] {
            assert!(!down(&mut h).is_empty(), "{want}");
            h.press(close, Mods::NONE);
            assert!(h.s.candidates().is_none());
            h.type_str("^");
            assert_eq!(h.text(), want, "{close:?}");
        }
    }
    // 照打的順序也還記得
    let mut h = Harness::new();
    h.type_str("us3");
    down(&mut h);
    h.press(Key::Esc, Mods::NONE);
    h.type_str("^");
    assert_eq!(h.text(), "us3");
}

/// ↓ 在按鍵、注音、符號、英文上：列出可以換成的樣子，選了就換
#[test]
fn down_offers_other_forms_of_any_text() {
    let mut h = Harness::new();
    h.s.engine().char_usage('一', "ㄧ"); // 等詞庫統計載入
    h.type_str("5 ^");
    assert_eq!(down(&mut h), ["5", "ㄓ", "之", "５"]);
    h.type_str("2");
    assert_eq!(h.text(), "ㄓ");
    assert_eq!(down(&mut h)[..3], ["ㄓ", "之", "5"], "接著換");
    h.type_str("2");
    assert_eq!(h.text(), "之");
    assert!(down(&mut h).contains(&"隻".to_string()), "中文字照常選字");

    // 不是用 ↑ 換來的也一樣：（按鍵, 開頭的選項）
    let cases: [(&str, &[&str]); 5] = [
        ("su3`5", &["５", "5"]),
        ("su3`=", &["＝", "="]),
        ("su3zo^^", &["ㄈㄟ", "zo"]),
        ("su3zo", &["zo", "ㄈㄟ"]), // 還沒打完
        ("hello ", &[]),            // 空白
    ];
    for (keys, want) in cases {
        let mut h = Harness::new();
        h.type_str(keys);
        let items = down(&mut h);
        for w in want {
            assert!(items.contains(&w.to_string()), "{keys}: {items:?}");
        }
        assert_eq!(items.is_empty(), want.is_empty(), "{keys}: {items:?}");
    }
    // 英文單字整個換
    let mut h = english_first();
    h.type_str("su3 love ");
    h.press(Key::Left, Mods::NONE);
    h.press(Key::Left, Mods::NONE);
    assert_eq!(down(&mut h), ["love", "Love", "LOVE", "ｌｏｖｅ"]);
    h.type_str("3");
    assert_eq!(h.text(), "你 LOVE ");
    // 數字鍵盤的數字
    let mut h = Harness::new();
    h.type_str("su3");
    h.press(Key::Numpad(b'5'), Mods::NONE);
    assert_eq!(down(&mut h)[..2], ["5", "ㄓ"]);
}

/// 每一個鍵（加 Shift、右 Alt）打出來的東西按 ↓ 都有選項，而且不是 chewing 的符號分類選單
#[test]
fn down_never_opens_the_symbol_category_menu() {
    use zct_core::symbols::PrimarySymbols;
    for primary in [PrimarySymbols::Both, PrimarySymbols::RightAlt] {
        let mut c = Config::default();
        c.punctuation.primary = primary;
        let mut h = Harness::with_config(c);
        for key in *b"abcdefghijklmnopqrstuvwxyz0123456789`-=[]\\;',./" {
            for (shift, alt) in [(false, false), (true, false), (false, true), (true, true)] {
                h.s.reset();
                h.type_str("su3");
                let mods = Mods {
                    shift,
                    alt,
                    right_alt: alt,
                    ..Mods::NONE
                };
                h.press(Key::Char(key), mods);
                let what = format!("{} shift={shift} alt={alt}", key as char);
                let text = h.s.preedit().text;
                let items = down(&mut h);
                assert!(!items.iter().any(|i| i == "常用符號"), "{what}: {items:?}");
                assert!(
                    text.is_empty() || !items.is_empty(),
                    "{what}：{text} 沒有選項"
                );
            }
        }
    }
}
