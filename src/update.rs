use super::*;
use serde_json::Value;
use sha2::{Digest, Sha256};
pub static INFO: Mutex<String> = Mutex::new(String::new());
fn version(s: &str) -> Option<[u32; 3]> {
    s.trim_start_matches('v')
        .split('.')
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()
        .ok()?
        .try_into()
        .ok()
}
fn fetch(url: &str) -> Option<Vec<u8>> {
    let out = cmd("curl.exe")
        .args([
            "--proto",
            "=https",
            "-fsSL",
            "--max-time",
            "60",
            "--max-filesize",
            "52428800",
            url,
        ])
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}
fn update() -> Option<String> {
    let data: Value = serde_json::from_slice(&fetch(
        "https://api.github.com/repos/Reuz0201/ReuzOverlay/releases/latest",
    )?)
    .ok()?;
    let tag = data["tag_name"].as_str()?;
    let v = version(tag)?;
    if v <= version(env!("CARGO_PKG_VERSION"))? {
        return Some("Установлена последняя версия".into());
    }
    if tag != format!("v{}.{}.{}", v[0], v[1], v[2]) {
        return None;
    }
    let a = data["assets"]
        .as_array()?
        .iter()
        .find(|x| x["name"] == "ReuzOverlay.exe")?;
    let bytes = fetch(&format!(
        "https://github.com/Reuz0201/ReuzOverlay/releases/download/{tag}/ReuzOverlay.exe"
    ))?;
    if !bytes.starts_with(b"MZ")
        || format!("sha256:{:x}", Sha256::digest(&bytes)) != a["digest"].as_str()?
    {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let tmp = exe.with_extension("download");
    let bak = exe.with_extension("old");
    fs::write(&tmp, bytes).ok()?;
    if bak.exists() {
        fs::remove_file(&bak).ok()?
    }
    fs::rename(&exe, &bak).ok()?;
    if fs::rename(tmp, &exe).is_err() {
        let _ = fs::rename(bak, exe);
        return None;
    }
    Some(format!("{tag} · перезапустите приложение"))
}
pub fn check() {
    *INFO.lock().unwrap() = "Проверка обновлений…".into();
    let msg = update().unwrap_or_else(|| "GitHub Releases недоступен".into());
    *INFO.lock().unwrap() = msg;
}
#[test]
fn releases() {
    assert!(version("v0.10.0") > version("0.2.0"));
    assert_eq!(version("v0.3.0-beta"), None);
}
