//! 中文模式下符號鍵的輸出
//!
//! 大千排列中 `, . / ; -` 和數字、字母都是注音鍵。符號分兩種，打法各自可以設定：
//!
//! - **主要符號**（鍵帽下排：，。；、／－＝１ｗ…）：`` ` `` 再按那個鍵，或按住右 Alt + 那個鍵
//! - **次要符號**（鍵帽上排：：＂＜＞？＿＋｛…）：Shift + 鍵（預設），
//!   或 `` ` `` / 右 Alt + Shift + 鍵（這時 Shift + 鍵改出中文標點：，。；、「」）
//!
//! `` ` `` 和右 Alt 是同一層的兩種按法：`` ` `` 先按一下，右 Alt 按住。
//! 經過 `` ` `` / 右 Alt 的一律是全形；其他符號跟著目前的全形／半形（半形就是同一個鍵的半形版）。

use serde::{Deserialize, Serialize};

use crate::config::Width;
use crate::key::shifted;

/// 主要符號（鍵帽下排）的打法
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimarySymbols {
    /// `` ` `` 再按那個鍵
    #[default]
    Backtick,
    /// 按住右 Alt + 那個鍵
    RightAlt,
    /// 兩種都可以
    Both,
}

impl PrimarySymbols {
    pub fn backtick(self) -> bool {
        matches!(self, PrimarySymbols::Backtick | PrimarySymbols::Both)
    }

    pub fn right_alt(self) -> bool {
        matches!(self, PrimarySymbols::RightAlt | PrimarySymbols::Both)
    }
}

/// 次要符號（鍵帽上排）的打法
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondarySymbols {
    /// Shift + 鍵
    #[default]
    Shift,
    /// 和主要符號同一層再加 Shift（`` ` `` / 右 Alt + Shift + 鍵）；Shift + 鍵改出中文標點
    Layer,
}

impl SecondarySymbols {
    /// Shift + 符號鍵（不經過 `` ` `` / 右 Alt）的輸出方式
    pub fn shift_style(self) -> SymbolStyle {
        match self {
            SecondarySymbols::Shift => SymbolStyle::Keyboard,
            SecondarySymbols::Layer => SymbolStyle::Chinese,
        }
    }
}

/// Shift + 符號鍵的輸出方式（舊版設定 `shift = "keyboard" | "chinese"`，讀入時轉換）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SymbolStyle {
    /// 按鍵上印的符號
    #[default]
    Keyboard,
    /// 中文標點：Shift + , → ，、Shift + . → 。、Shift + ' → ；、[ → 「
    Chinese,
}

/// ASCII 符號的全形版（U+FF01–FF5E）
fn fullwidth(c: u8) -> char {
    debug_assert!(c.is_ascii_graphic());
    char::from_u32(c as u32 + 0xFEE0).unwrap_or(c as char)
}

/// chewing 傳統的中文標點（全形）；沒有特別對照的用全形版
fn chinese_full(c: u8) -> char {
    match c {
        b'[' => '「',
        b']' => '」',
        b'{' => '『',
        b'}' => '』',
        b'\'' => '、',
        b'<' => '，',
        b'>' => '。',
        b'"' => '；',
        b'_' => '—',
        b'^' => '︿',
        _ => fullwidth(c),
    }
}

/// 中文標點的半形版：，。； 換成 , . ;，其餘就是按鍵本身
fn chinese_half(c: u8) -> char {
    match c {
        b'<' => ',',
        b'>' => '.',
        b'"' => ';',
        _ => c as char,
    }
}

/// 中文模式下這個鍵要輸出的符號；`None` 代表不是符號鍵（注音、字母），交給 chewing
///
/// `c` 是沒按 Shift 時的按鍵字元；`layer`：經過 `` ` `` 或右 Alt（照鍵帽輸出）。
pub fn symbol(c: u8, shift: bool, layer: bool, width: Width, style: SymbolStyle) -> Option<char> {
    if layer {
        // ` / 右 Alt + 任何鍵：照鍵帽輸出，但 . ' 用中文的句讀（。、）；＇ 從組字區按 ↓ 選
        if !c.is_ascii_graphic() {
            return None;
        }
        // 經過 ` / 右 Alt 一律全形，不管目前的全形／半形
        let key = if shift { shifted(c) } else { c };
        return Some(match key {
            b'.' => '。',
            b'\'' => '、',
            _ => fullwidth(key),
        });
    }
    let key = if shift {
        if c.is_ascii_alphabetic() || !c.is_ascii_graphic() {
            return None;
        }
        shifted(c)
    } else {
        // 沒按 Shift：只有不是注音的鍵（` 當前綴時不會走到這裡）
        if !matches!(c, b'[' | b']' | b'\\' | b'\'' | b'=' | b'`') {
            return None;
        }
        c
    };
    Some(match (style, width) {
        (SymbolStyle::Keyboard, Width::Full) => fullwidth(key),
        (SymbolStyle::Keyboard, Width::Half) => key as char,
        (SymbolStyle::Chinese, Width::Full) => chinese_full(key),
        (SymbolStyle::Chinese, Width::Half) => chinese_half(key),
    })
}

/// 成對的括號與引號（開, 關）
const PAIRS: [(char, char); 16] = [
    ('「', '」'),
    ('『', '』'),
    ('（', '）'),
    ('【', '】'),
    ('〔', '〕'),
    ('《', '》'),
    ('〈', '〉'),
    ('［', '］'),
    ('｛', '｝'),
    ('﹁', '﹂'),
    ('﹃', '﹄'),
    ('“', '”'),
    ('‘', '’'),
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
];

/// `text` 最後一個還沒關上的括號要用的關括號（半形的開括號也配全形的，` 打的一律全形）
///
/// 從後往前找：遇到關括號先記著，遇到對應的開括號就抵銷；第一個抵銷不掉的開括號就是答案。
pub fn closing_bracket(text: &str) -> Option<char> {
    let mut open_closers: Vec<char> = Vec::new();
    for c in text.chars().rev() {
        if PAIRS.iter().any(|&(_, close)| close == c) {
            open_closers.push(c);
        } else if let Some(&(_, close)) = PAIRS.iter().find(|&&(open, _)| open == c) {
            match open_closers.iter().rposition(|&x| x == close) {
                Some(i) => {
                    open_closers.remove(i);
                }
                None => {
                    return Some(match close {
                        ')' => '）',
                        ']' => '］',
                        '}' => '｝',
                        c => c,
                    });
                }
            }
        }
    }
    None
}

/// 相關的符號：組字區裡的符號按 ↓ 時列出的選項（同一類的全形、半形與變體）
///
/// 箭頭放在形狀相同的符號那裡（／ 是 ↗ ↙），｜ 列出全部方向
const RELATED: &[&[char]] = &[
    &[
        '｜', '|', '∣', '↑', '↓', '↕', '←', '→', '↔', '↗', '↙', '↖', '↘',
    ],
    &[
        '「', '『', '（', '【', '〔', '《', '〈', '［', '｛', '﹁', '﹃', '“', '‘',
    ],
    &[
        '」', '』', '）', '】', '〕', '》', '〉', '］', '｝', '﹂', '﹄', '”', '’',
    ],
    &['，', '、', ',', '﹐', '﹑'],
    &['。', '．', '.', '‧', '…', '⋯'],
    &['；', ';', '﹔'],
    &['：', ':', '﹕'],
    &['？', '?', '﹖'],
    &['！', '!', '﹗'],
    // ` ' 打出 、
    &['、', '＇', '\'', '‘', '’', '′'],
    &['＂', '"', '“', '”', '″'],
    &['－', '-', '—', '–', '―', '～', '~'],
    &['－', '-', '←', '→', '↔'],
    &['＿', '_', '﹏'],
    &['／', '/', '÷', '＼', '\\'],
    &['／', '/', '↗', '↙'],
    &['＼', '\\', '↖', '↘'],
    &['＝', '=', '≠', '≒', '≈', '≡'],
    &['＋', '+', '±'],
    &['＊', '*', '×', '※'],
    &['＜', '<', '≦', '«', '‹', '←'],
    &['＞', '>', '≧', '»', '›', '→'],
    &['＠', '@'],
    &['＃', '#'],
    &['＄', '$', '￥', '€', '£', '¢'],
    &['％', '%', '‰'],
    &['＆', '&'],
    &['︿', '＾', '^', '↑'],
    &['｀', '`'],
];

/// `c` 的相關符號：所有含 `c` 的那幾類（、是逗號類也是 ' 鍵打的），`c` 排第一
/// （打開選單直接 Enter 不會改掉原本的符號）；不在表裡回傳 None
pub fn related(c: char) -> Option<Vec<char>> {
    let mut out = vec![c];
    for group in RELATED.iter().filter(|g| g.contains(&c)) {
        for &x in group.iter() {
            if !out.contains(&x) {
                out.push(x);
            }
        }
    }
    (out.len() > 1).then_some(out)
}

/// `text` 的其他寫法：單一符號是同一類的符號與全形／半形，英文是大小寫與全形
pub fn variants(text: &str) -> Vec<String> {
    let half = |c: char| match c as u32 {
        u @ 0xFF01..=0xFF5E => char::from_u32(u - 0xFEE0).unwrap_or(c),
        _ => c,
    };
    let other_width = |text: &str| -> String {
        if text.chars().all(|c| c.is_ascii_graphic()) {
            text.bytes().map(fullwidth).collect()
        } else {
            text.chars().map(half).collect()
        }
    };
    let mut out = Vec::new();
    let mut chars = text.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        out.extend(related(c).unwrap_or_default().into_iter().map(String::from));
    }
    if text.chars().any(|c| c.is_ascii_alphabetic()) {
        let lower = text.to_ascii_lowercase();
        let mut title = lower.clone();
        title[..1].make_ascii_uppercase();
        out.extend([lower, title, text.to_ascii_uppercase()]);
    }
    out.push(other_width(text));
    out.retain(|t| t != text);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use SymbolStyle::*;
    use Width::*;

    #[test]
    fn closes_the_last_unclosed_bracket() {
        assert_eq!(closing_bracket("他說「你好"), Some('」'));
        assert_eq!(closing_bracket("「他說『你好"), Some('』'));
        assert_eq!(
            closing_bracket("「他說『你好』"),
            Some('」'),
            "內層關了，關外層"
        );
        assert_eq!(closing_bracket("（a）"), None, "都關了");
        assert_eq!(closing_bracket("沒有括號"), None);
        assert_eq!(closing_bracket("f(x"), Some('）'), "半形開括號配全形");
        assert_eq!(closing_bracket("【（）"), Some('】'));
    }

    #[test]
    fn related_symbols_start_with_the_symbol_itself() {
        let r = related('］').unwrap();
        assert_eq!(r[0], '］');
        assert!(r.contains(&'」') && r.contains(&'）'));
        assert_eq!(related('，').unwrap()[..2], ['，', '、']);
        assert_eq!(related('中'), None);
        // 、 在逗號類，也是 ' 鍵打的：兩類都列出
        let r = related('、').unwrap();
        assert_eq!(r[0], '、');
        assert!(r.contains(&'，') && r.contains(&'＇'));
        assert_eq!(symbol(b'\'', false, true, Full, Keyboard), Some('、'));
        assert_eq!(symbol(b'\'', false, true, Half, Keyboard), Some('、'));
        assert_eq!(symbol(b'\'', true, true, Full, Keyboard), Some('＂'));
    }

    #[test]
    fn vertical_bar_lists_every_arrow() {
        let r = related('｜').unwrap();
        assert!("↑↓←→↖↗↙↘↕↔".chars().all(|c| r.contains(&c)), "{r:?}");
        assert_eq!(related('↑').unwrap()[..2], ['↑', '｜']);
    }

    #[test]
    fn arrows_are_listed_with_the_symbol_of_the_same_direction() {
        for (symbols, arrows) in [
            ("／/", "↗↙"),
            ("＼\\", "↖↘"),
            ("－-", "←→↔"),
            ("＜<", "←"),
            ("＞>", "→"),
            ("︿＾^", "↑"),
        ] {
            for c in symbols.chars() {
                let listed: String = related(c)
                    .unwrap()
                    .into_iter()
                    .filter(|x| ('←'..='↙').contains(x))
                    .collect();
                assert_eq!(listed, arrows, "{c}");
            }
        }
    }

    fn s(c: u8, shift: bool, width: Width, style: SymbolStyle) -> Option<char> {
        symbol(c, shift, false, width, style)
    }

    #[test]
    fn keyboard_style_follows_keycaps() {
        assert_eq!(s(b',', true, Full, Keyboard), Some('＜'));
        assert_eq!(s(b'.', true, Full, Keyboard), Some('＞'));
        assert_eq!(s(b'/', true, Full, Keyboard), Some('？'));
        assert_eq!(s(b';', true, Full, Keyboard), Some('：'));
        assert_eq!(s(b'\'', true, Full, Keyboard), Some('＂'));
        assert_eq!(s(b'1', true, Full, Keyboard), Some('！'));
        assert_eq!(s(b'[', false, Full, Keyboard), Some('［'));
        assert_eq!(s(b'\'', false, Full, Keyboard), Some('＇'));
        assert_eq!(s(b'`', true, Full, Keyboard), Some('～'));
    }

    #[test]
    fn half_is_same_key_in_half_width() {
        for style in [Keyboard, Chinese] {
            assert_eq!(
                s(b',', true, Half, style),
                Some(if style == Keyboard { '<' } else { ',' })
            );
        }
        assert_eq!(s(b'\'', true, Half, Keyboard), Some('"'));
        assert_eq!(s(b'\'', true, Half, Chinese), Some(';'));
        assert_eq!(s(b'.', true, Half, Chinese), Some('.'));
        assert_eq!(s(b';', true, Half, Chinese), Some(':'));
        assert_eq!(s(b'[', false, Half, Chinese), Some('['));
    }

    #[test]
    fn chinese_style_is_chewing_table() {
        assert_eq!(s(b',', true, Full, Chinese), Some('，'));
        assert_eq!(s(b'.', true, Full, Chinese), Some('。'));
        assert_eq!(s(b'\'', true, Full, Chinese), Some('；'));
        assert_eq!(s(b';', true, Full, Chinese), Some('：'));
        assert_eq!(s(b'[', false, Full, Chinese), Some('「'));
        assert_eq!(s(b'\'', false, Full, Chinese), Some('、'));
    }

    #[test]
    fn bopomofo_letters_go_to_chewing() {
        for c in *b",./;-1a" {
            assert_eq!(s(c, false, Full, Keyboard), None, "{}", c as char);
        }
        assert_eq!(s(b'a', true, Full, Keyboard), None, "Shift + 字母是英文");
    }

    #[test]
    fn right_alt_follows_keycaps_for_every_key() {
        let ra = |c, shift, w| symbol(c, shift, true, w, Chinese);
        assert_eq!(ra(b',', false, Full), Some('，'));
        assert_eq!(ra(b'.', false, Full), Some('。'));
        assert_eq!(ra(b';', false, Full), Some('；'));
        assert_eq!(ra(b'/', false, Full), Some('／'));
        assert_eq!(ra(b'-', false, Full), Some('－'));
        assert_eq!(ra(b'=', false, Full), Some('＝'));
        assert_eq!(ra(b'1', false, Full), Some('１'));
        assert_eq!(ra(b'w', false, Full), Some('ｗ'));
        assert_eq!(ra(b'w', true, Full), Some('Ｗ'));
        assert_eq!(ra(b'[', true, Full), Some('｛'));
        assert_eq!(ra(b'-', true, Full), Some('＿'));
        assert_eq!(ra(b'=', true, Full), Some('＋'));
        // 經過 ` / 右 Alt 一律全形：半形模式也一樣
        assert_eq!(ra(b',', false, Half), Some('，'));
        assert_eq!(ra(b'1', true, Half), Some('！'));
        assert_eq!(ra(b'.', false, Half), Some('。'));
    }
}
