//! 打印车模的 `data/sounds.ini` 与 `sfx/engine.ini` 原文 + 解析结果。
//!
//! ```bash
//! cargo run -q --manifest-path audio/Cargo.toml --example sounds_dump -- mods/trr_porsche_992_gt3r
//! ```
//!
//! 用于核对“这个车模到底给了哪些键”，以及我们有没有漏读。

fn main() {
    let Some(root) = std::env::args().nth(1) else {
        eprintln!("usage: sounds_dump <car_dir>");
        return;
    };
    let root = std::path::PathBuf::from(root);
    // 第二个参数：ACD 解密密钥覆盖（调试用；默认由目录名推导）。
    let key = std::env::args().nth(2);

    for (label, text) in [
        ("data/sounds.ini", read_sounds(&root, key.as_deref())),
        ("sfx/engine.ini", std::fs::read_to_string(root.join("sfx/engine.ini")).ok()),
        (
            "sfx/engineINT.ini",
            std::fs::read_to_string(root.join("sfx/engineINT.ini")).ok(),
        ),
    ] {
        match text {
            Some(text) => {
                println!("===== {label} =====");
                for line in text.lines() {
                    let line = line.trim();
                    if !line.is_empty() {
                        println!("{line}");
                    }
                }
                println!();
            }
            None => println!("===== {label}：不存在 =====\n"),
        }
    }

    // 当前 key 与解密结果自检（`aero.ini` 应是明文 INI）。
    let folder = root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    println!("===== ACD 自检 =====");
    println!("folder={folder}");
    println!("derived key={}", vettura_acdata::derive_key(folder));
    let acd = root.join("data.acd");
    if acd.exists() {
        let probe = match key.as_deref() {
            Some(name) => vettura_acdata::AcdArchive::from_path_with_key(
                &acd,
                &vettura_acdata::derive_key(name),
            ),
            None => vettura_acdata::AcdArchive::from_path(&acd),
        };
        match probe {
            Ok(archive) => {
                println!("entries={}", archive.len());
                for name in archive.names().take(4) {
                    println!("  {name}");
                }
                if let Some(bytes) = archive.get("aero.ini") {
                    let head = &bytes[..bytes.len().min(60)];
                    println!("aero.ini 前 60 字节: {:?}", String::from_utf8_lossy(head));
                }
            }
            Err(error) => println!("解密失败: {error}"),
        }
    }
    println!();

    // 定位 `POSITION` 附近的原始字节：不可见前缀会让 section/key 匹配失败，
    // 而 `trim()` 打印出来看不出来。
    if let Some(bytes) = read_sounds(&root, key.as_deref())
        && let Some(at) = bytes.find("POSITION")
    {
        let start = at.saturating_sub(32);
        println!("POSITION 附近字节: {:02x?}", &bytes.as_bytes()[start..(at + 40).min(bytes.len())]);
        println!();
    }

    // 给了 key 就显示「用这个 key 解出来的配置」，否则用正常运行路径。
    let config = match (key.as_deref(), read_sounds(&root, key.as_deref())) {
        (Some(_), Some(text)) => vettura_audio::SoundConfig::from_ini(&text),
        _ => vettura_audio::SoundConfig::for_car_dir(&root),
    };
    println!("===== 解析结果 =====");
    println!("{config:#?}");
}

/// `data/sounds.ini`：未打包直接读，打包的从 `data.acd` 解密取。
fn read_sounds(root: &std::path::Path, key: Option<&str>) -> Option<String> {
    if let Ok(text) = std::fs::read_to_string(root.join("data/sounds.ini")) {
        return Some(text);
    }
    let path = root.join("data.acd");
    // 第二个参数是**车名**（会先派生 key），不是派生后的 key 字符串。
    let archive = match key {
        Some(name) => {
            let derived = vettura_acdata::derive_key(name);
            println!("key override: '{name}' -> {derived}");
            vettura_acdata::AcdArchive::from_path_with_key(&path, &derived).ok()?
        }
        None => vettura_acdata::AcdArchive::from_path(&path).ok()?,
    };
    let bytes = archive.get("sounds.ini")?;
    Some(String::from_utf8_lossy(bytes).into_owned())
}
