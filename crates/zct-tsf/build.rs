//! 把圖示與版本資訊編進 DLL：Windows 工作列只認 DLL / EXE 裡的圖示資源（RT_GROUP_ICON），不認獨立的 .ico 檔
//! 圖示是第 0 個圖示群組（註冊時 IconIndex = 0）。

include!("../../res/version_rc.rs");

/// 開發版（cargo feature `dev`）用帶「DEV」標籤的圖示，描述加上「開發版」
/// 描述是「Zoo Type〔開發版〕〔what〕」（App 名稱與 zct_core::channel 相同）
fn channel_icon_and_name(what: &str) -> (std::path::PathBuf, String) {
    let dev = std::env::var("CARGO_FEATURE_DEV").is_ok();
    let res = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../zct-tsf/res");
    println!("cargo:rerun-if-changed=../zct-tsf/res/zct.ico");
    println!("cargo:rerun-if-changed=../zct-tsf/res/zct-dev.ico");
    let icon = res.join(if dev { "zct-dev.ico" } else { "zct.ico" });
    let parts = ["Zoo Type", if dev { "開發版" } else { "" }, what];
    let name = parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (icon, name)
}

fn main() {
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        // 32 位元版給 32 位元的 App 載入，安裝時改名放在 64 位元版旁邊（見 scripts/install.ps1）
        let x86 = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86");
        let (icon, name) = channel_icon_and_name(if x86 { "32 位元" } else { "" });
        let file = if x86 {
            "zoo_type_x86.dll"
        } else {
            "zoo_type.dll"
        };
        let rc = write_version_rc(&name, file, true, Some(&icon));
        embed_resource::compile_for_cdylib(rc, embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
