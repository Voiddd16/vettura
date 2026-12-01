use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const PINNED_VERSION: &str = "20222";

fn target_os() -> String {
    env::var("CARGO_CFG_TARGET_OS").unwrap_or_default()
}

/// Rust target arch → Android ABI 目录名（SDK 与运行期缓存都按 `lib/<abi>/` 分层）。
fn android_abi() -> &'static str {
    match env::var("CARGO_CFG_TARGET_ARCH")
        .unwrap_or_default()
        .as_str()
    {
        "aarch64" => "arm64-v8a",
        "arm" => "armeabi-v7a",
        "x86_64" => "x86_64",
        "x86" => "x86",
        _ => "arm64-v8a",
    }
}

fn has_core(dir: &Path) -> bool {
    dir.join("libfmod.dylib").exists()
        || dir.join("libfmodstudio.dylib").exists()
        || dir.join("libfmod.so").exists()
        || dir.join("libfmodstudio.so").exists()
        || dir.join("fmod.dll").exists()
        || dir.join("fmodstudio.dll").exists()
        || dir.join("fmod_vc.lib").exists()
        || dir.join("fmod_vc.dll").exists()
}

/// 只找最终 cdylib 链接需要的动态库目录。
///
/// `vettura-audio/build.rs` 负责编译期定位与库符号；这里负责让 Godot 进程真正
/// dlopen 得到 runtime lib：把 SDK 缓存目录和 @loader_path 写进最终二进制 rpath。
fn locate_runtime() -> Option<PathBuf> {
    if let Some(path) = env::var_os("FMOD_SDK_PATH") {
        let path = PathBuf::from(path);
        if has_core(&path) {
            return Some(path);
        }
    }

    let host = target_os();
    // Android 的运行期库按 ABI 分层：`runtime/android/<abi>/`。
    let layers: Vec<&str> = if host == "android" {
        vec!["android", android_abi()]
    } else {
        vec![host.as_str()]
    };
    let mut candidates = vec![];
    if let Some(cache) = env::var_os("FMOD_CACHE_DIR") {
        let cache = PathBuf::from(cache);
        for base in [cache.join("runtime"), cache.join("fmod").join("runtime")] {
            let mut path = base;
            for layer in &layers {
                path = path.join(layer);
            }
            candidates.push(path);
        }
    }

    // 合并后 workspace 根就是 Godot 工程根，`.cache/fmod` 是祖先目录。
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    for ancestor in manifest.ancestors() {
        let mut path = ancestor.join(".cache").join("fmod").join("runtime");
        for layer in &layers {
            path = path.join(layer);
        }
        candidates.push(path);
    }

    if let Some(found) = candidates.iter().find(|path| has_core(path)) {
        return Some(found.clone());
    }
    None
}

fn main() {
    println!("cargo:rerun-if-env-changed=FMOD_SDK_PATH");
    println!("cargo:rerun-if-env-changed=FMOD_CACHE_DIR");
    println!("cargo:rerun-if-env-changed=FMOD_VERSION");

    if env::var("FMOD_VERSION").unwrap_or_else(|_| PINNED_VERSION.to_owned()) != PINNED_VERSION {
        println!(
            "cargo:warning=vettura-ext-audio 期望 FMOD Engine {PINNED_VERSION}；当前 FMOD_VERSION 不匹配"
        );
    }

    if env::var_os("CARGO_FEATURE_FMOD").is_none() {
        return;
    }

    let Some(runtime) = locate_runtime() else {
        println!(
            "cargo:warning=启用 fmod 但未找到 runtime 库；请先运行主工程 scripts/fetch_fmod.py"
        );
        return;
    };

    println!("cargo:rustc-link-search=native={}", runtime.display());
    // 让 cargo 在 runtime 目录变化时重跑（Android 也走这条，先声明再分流）。
    println!("cargo:rerun-if-changed={}", runtime.display());
    let _ = fs::read(runtime.join("fmod_sdk.json"));

    if target_os() == "android" {
        // Android 没有 rpath 这回事：libfmod.so 由 bionic 从 APK 的 lib/<abi>/
        // 加载，导出后 `scripts/pack_fmod.py` 负责注入并重签。
        println!(
            "cargo:warning=FMOD runtime（{}）要在导出后注入 APK：python3 scripts/pack_fmod.py --platform android --dest build/android/Vettura.apk",
            runtime.display()
        );
        return;
    }

    println!("cargo:rustc-link-arg=-Wl,-rpath,{}", runtime.display());
    println!("cargo:rustc-link-arg=-Wl,-rpath,@loader_path");
    // 发行布局：Godot 导出的 exe 与 GDExtension 同目录（@loader_path），
    // macOS 的 .app 也常把第三方 dylib 放 Contents/Frameworks。
    match target_os().as_str() {
        "macos" => {
            println!("cargo:rustc-link-arg=-Wl,-rpath,@loader_path/../Frameworks");
        }
        "linux" => {
            println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN/../lib");
        }
        _ => {}
    }
}
