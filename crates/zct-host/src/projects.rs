//! 「關於」頁的「作者的其他專案」：讀 apex-code 的專案清單 API（兩個平台共用）
//!
//! 規範：https://github.com/zoosewu/apex-code/blob/main/docs/API.md 。不認得的欄位或值一律略過。
//! 先顯示上次的資料（[`cached`]，不連網、不管多舊），超過一天才在背景更新
//! （[`refresh_list`]、[`refresh_covers`]，回傳 true 時再讀一次 [`cached`]）；更新失敗維持原樣。
//! 沒有快取又連不上時整個區塊不顯示。

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use zct_core::paths::DataRoot;

const API: &str = "https://zoosewu.github.io/apex-code/api/v1/projects.json";
/// 自己在清單裡的 id（排除）
const SELF_ID: &str = "zoo-type";
/// 「查看全部」開啟的作品集頁面
pub const ALL_URL: &str = "https://zoosewu.github.io/apex-code/";
const CACHE_FOR: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_LIST: u64 = 2 * 1024 * 1024;
const MAX_IMAGE: u64 = 1024 * 1024;
const LIST: &str = "projects.json";

/// 下載（網址, 大小上限）；測試時換成假的
type Get<'a> = &'a dyn Fn(&str, u64) -> Result<Vec<u8>, String>;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Project {
    pub name: String,
    /// 一句話介紹（繁體中文，沒有時用英文）
    pub tagline: String,
    /// 可執行的平台（「Windows · macOS」）；不認得的值略過
    pub platforms: String,
    /// 點了開啟的網址（repo）
    pub url: String,
    /// 封面小圖（在快取資料夾裡的檔案）；沒有小圖或還沒下載時是 None
    pub cover: Option<PathBuf>,
}

/// 快取資料夾：`local/cache/projects`
pub fn cache_dir(data: &DataRoot) -> PathBuf {
    data.local().join("cache").join("projects")
}

/// 上次的清單與已經下載的封面：只讀本機、不管多舊；沒有快取（或讀不懂）是 None
pub fn cached(cache: &Path) -> Option<Vec<Project>> {
    let list = read_list(cache)?;
    let with_cover = |(mut project, url): (Project, Option<String>)| {
        project.cover = url
            .and_then(|url| cover_path(cache, &url))
            .filter(|path| path.exists());
        project
    };
    Some(list.into_iter().map(with_cover).collect())
}

/// 清單超過一天（或沒有快取）就重新下載；回傳有沒有換成新的。會連網，請在背景執行緒呼叫
pub fn refresh_list(cache: &Path) -> bool {
    let expired = !fresh(&cache.join(LIST)) || read_list(cache).is_none();
    expired && download_list(cache, &crate::net::get)
}

/// 下載還沒有的封面；回傳有沒有新的。會連網，請在背景執行緒呼叫
pub fn refresh_covers(cache: &Path) -> bool {
    download_covers(cache, &crate::net::get)
}

/// 自動檢查更新時順便更新清單與封面，第一次打開「關於」頁時就有資料。
/// 不看快取多久：自動檢查本身就是一天一次
pub fn prefetch(cache: &Path) {
    download_list(cache, &crate::net::get);
    refresh_covers(cache);
}

fn read_list(cache: &Path) -> Option<Vec<(Project, Option<String>)>> {
    parse(&std::fs::read_to_string(cache.join(LIST)).ok()?).ok()
}

/// 存 API 回傳的原始 JSON；格式正確才覆蓋快取
fn download_list(cache: &Path, get: Get) -> bool {
    let download = || -> Result<(), String> {
        let bytes = get(API, MAX_LIST)?;
        parse(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)?;
        store(&cache.join(LIST), &bytes)
    };
    download()
        .inspect_err(|e| log::debug!("無法更新作者的其他專案：{e}"))
        .is_ok()
}

fn download_covers(cache: &Path, get: Get) -> bool {
    let wanted: Vec<(PathBuf, String)> = read_list(cache)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, url)| url.and_then(|url| Some((cover_path(cache, &url)?, url))))
        .collect();
    let mut changed = false;
    for (path, url) in &wanted {
        // 網址沒變就是同一張圖，不用重抓
        if !path.exists() {
            changed |= get(url, MAX_IMAGE)
                .and_then(|bytes| store(path, &bytes))
                .is_ok();
        }
    }
    if changed {
        remove_unused_covers(cache, &wanted);
    }
    changed
}

/// 圖片換了網址就是新檔案，清單不再用到的舊圖刪掉
fn remove_unused_covers(cache: &Path, wanted: &[(PathBuf, String)]) {
    for entry in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        let path = entry.path();
        let image = path
            .extension()
            .is_some_and(|e| IMAGE_EXTENSIONS.iter().any(|i| e == *i));
        if image && !wanted.iter().any(|(w, _)| *w == path) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// 先寫暫存檔再換上：服務程序與設定程式可能同時讀寫，不會讀到寫一半的檔案
fn store(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let write = || {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&temp, bytes)?;
        std::fs::rename(&temp, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&temp);
        })
    };
    write().map_err(|e: std::io::Error| e.to_string())
}

/// 還在一天內；時鐘被往回調（檔案時間在未來）時當作過期
fn fresh(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < CACHE_FOR)
}

/// 解析清單：（專案, 封面圖網址）；排除自己，順序照清單
fn parse(json: &str) -> Result<Vec<(Project, Option<String>)>, String> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let projects = value
        .get("projects")
        .and_then(|p| p.as_array())
        .ok_or("清單格式不對")?;
    let text = |v: &serde_json::Value| -> Option<String> {
        v.get("zh-TW")
            .or_else(|| v.get("en"))
            .and_then(|t| t.as_str())
            .map(str::to_owned)
    };
    Ok(projects
        .iter()
        .filter(|p| p.get("id").and_then(|i| i.as_str()) != Some(SELF_ID))
        .filter_map(|p| {
            let name = p.get("name")?.as_str()?.to_owned();
            let url = p.get("links")?.get("repo")?.as_str()?.to_owned();
            let tagline = p.get("tagline").and_then(text).unwrap_or_default();
            let platforms = p
                .get("platforms")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| platform(v.as_str()?))
                .collect::<Vec<_>>()
                .join(" · ");
            let cover = p
                .get("thumbnail")
                .and_then(|t| t.get("src"))
                .and_then(text)
                .filter(|u| u.starts_with("https://"));
            Some((
                Project {
                    name,
                    tagline,
                    platforms,
                    url,
                    cover: None,
                },
                cover,
            ))
        })
        .collect())
}

/// `platforms` 的值 → 顯示名稱（API.md 的對照表）；不認得的是 None
fn platform(id: &str) -> Option<&'static str> {
    Some(match id {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        "browser" => "瀏覽器",
        "vscode" => "VS Code",
        "docker" => "Docker",
        _ => return None,
    })
}

const IMAGE_EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];

/// 封面的快取檔案：檔名是完整網址（含 `?v=`）的雜湊，副檔名照網址（介面只認得 png、jpg）
fn cover_path(cache: &Path, url: &str) -> Option<PathBuf> {
    let file = url.split(['?', '#']).next()?.rsplit('/').next()?;
    let ext = file.rsplit_once('.')?.1.to_ascii_lowercase();
    IMAGE_EXTENSIONS
        .contains(&ext.as_str())
        .then(|| cache.join(format!("{:016x}.{ext}", fnv1a(url))))
}

/// FNV-1a：檔名要跨版本不變，標準函式庫的雜湊不保證
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_skips_self_and_unknown_fields() {
        let json = r#"{
          "apiVersion": "1.3.0", "somethingNew": true,
          "projects": [
            {"id": "zoo-type", "name": "Zoo Type", "links": {"repo": "https://github.com/zoosewu/zoo-type"}},
            {"id": "zing-explore", "name": "zing-explore", "status": "brand-new-status",
             "platforms": ["windows", "smart-fridge", "browser", "macos"],
             "tagline": {"zh-TW": "檔案總管", "en": "File explorer"},
             "links": {"repo": "https://github.com/zoosewu/zing-explore"},
             "thumbnail": {"src": {"zh-TW": "https://example.com/a.jpg?v=1", "en": "https://example.com/en.jpg?v=1"}, "width": 320, "height": 200},
             "screenshots": [{"src": {"zh-TW": "https://example.com/big.png", "en": "https://example.com/big.png"}}]},
            {"id": "no-repo", "name": "x", "links": {}},
            {"id": "en-only", "name": "en-only", "tagline": {"en": "English"},
             "links": {"repo": "https://github.com/zoosewu/en-only"}, "thumbnail": null}
          ]
        }"#;
        let list = parse(json).unwrap();
        let names: Vec<_> = list.iter().map(|(p, _)| p.name.as_str()).collect();
        assert_eq!(names, ["zing-explore", "en-only"]);
        assert_eq!(list[0].0.tagline, "檔案總管");
        assert_eq!(list[0].1.as_deref(), Some("https://example.com/a.jpg?v=1"));
        assert_eq!(list[0].0.platforms, "Windows · 瀏覽器 · macOS");
        assert_eq!(list[1].0.tagline, "English");
        assert_eq!(list[1].0.platforms, "");
        assert_eq!(list[1].1, None);
        assert!(parse("{}").is_err());
    }

    fn offline(_: &str, _: u64) -> Result<Vec<u8>, String> {
        Err("離線".into())
    }

    /// 一個專案的清單，小圖網址的版本是 `v`
    fn list(v: u32) -> Vec<u8> {
        format!(
            r#"{{"projects": [{{"id": "a", "name": "A{v}", "links": {{"repo": "https://example.com/a"}},
                "thumbnail": {{"src": {{"zh-TW": "https://example.com/a.jpg?v={v}"}}}}}}]}}"#
        )
        .into_bytes()
    }

    fn expire(cache: &Path) {
        let file = std::fs::File::options()
            .write(true)
            .open(cache.join(LIST))
            .unwrap();
        file.set_modified(SystemTime::now() - CACHE_FOR * 30)
            .unwrap();
    }

    #[test]
    fn expired_cache_is_shown_offline() {
        let dir = tempfile::tempdir().unwrap();
        let online = |url: &str, _: u64| Ok(if url == API { list(1) } else { b"jpg".to_vec() });
        assert!(download_list(dir.path(), &online));
        assert!(fresh(&dir.path().join(LIST)));
        assert_eq!(cached(dir.path()).unwrap()[0].cover, None, "先顯示文字");
        assert!(download_covers(dir.path(), &online));
        expire(dir.path());
        assert!(!fresh(&dir.path().join(LIST)), "過期了要更新");
        let before = cached(dir.path()).unwrap();
        assert!(before[0].cover.is_some());
        assert!(!download_list(dir.path(), &offline));
        assert!(!download_covers(dir.path(), &offline));
        assert_eq!(cached(dir.path()).unwrap(), before, "更新失敗維持原樣");
        // 格式不對也不覆蓋
        assert!(!download_list(dir.path(), &|_, _| Ok(b"{}".to_vec())));
        assert_eq!(cached(dir.path()).unwrap(), before);
    }

    #[test]
    fn nothing_is_shown_offline_without_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("projects");
        assert!(!download_list(&cache, &offline));
        assert!(!download_covers(&cache, &offline));
        assert_eq!(cached(&cache), None);
    }

    #[test]
    fn covers_are_keyed_by_the_full_url() {
        let dir = tempfile::tempdir().unwrap();
        let asked = std::cell::RefCell::new(Vec::new());
        let get = |url: &str, _: u64| {
            asked.borrow_mut().push(url.to_owned());
            Ok(b"jpg".to_vec())
        };
        store(&dir.path().join(LIST), &list(1)).unwrap();
        assert!(download_covers(dir.path(), &get));
        assert!(!download_covers(dir.path(), &get), "網址沒變不重抓");
        let old = cached(dir.path()).unwrap()[0].cover.clone().unwrap();
        store(&dir.path().join(LIST), &list(2)).unwrap();
        assert!(download_covers(dir.path(), &get));
        let new = cached(dir.path()).unwrap()[0].cover.clone().unwrap();
        assert_ne!(old, new);
        assert!(!old.exists(), "不再用到的舊圖刪掉");
        assert_eq!(
            *asked.borrow(),
            [
                "https://example.com/a.jpg?v=1",
                "https://example.com/a.jpg?v=2"
            ]
        );
    }
}
