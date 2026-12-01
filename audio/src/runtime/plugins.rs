//! bank 插件（FMOD Distance Filter）的搜索与注册。
//!
//! 整个模块只在 build.rs 找到本地 SDK（`fmod_sdk_found`）时编译。

use std::env;
use std::path::PathBuf;

use libfmod::Studio;

use super::engine::fmod_error;
use crate::error::Result;

/// 注册本地 runtime 目录里的 bank 插件（当前是 FMOD Distance Filter）。
///
/// SDK 里只给插件源码，不发布二进制；`scripts/fetch_fmod.py` 会把它编到
/// `.cache/fmod/runtime/<os>/`，`scripts/pack_fmod.py` 再拷进发行目录。
/// 找不到插件时不报错：老 bank 需要它，普通 bank 不需要。
pub(super) fn load_bank_plugins(studio: &Studio) -> Result<Vec<u32>> {
    let candidates = plugin_candidates();
    if candidates.is_empty() {
        return Ok(vec![]);
    }
    let core = studio.get_core_system().map_err(fmod_error)?;
    let mut handles = vec![];
    let mut loaded: Vec<String> = vec![];

    for (stem, path) in candidates {
        if loaded.contains(&stem) {
            continue; // 前面的来源已经加载过同名插件
        }
        match core.load_plugin(&path, None) {
            Ok(handle) => {
                loaded.push(stem);
                handles.push(handle);
            }
            Err(_) => {
                // 某些环境可能已注册同名插件；这里不阻断 bank 加载。
            }
        }
    }

    Ok(handles)
}

/// 待尝试的插件：`(去重用的名字, 传给 FMOD 的路径或库名)`。
///
/// Android 上 `current_exe()` 是 `app_process64`、工作目录是 `/`，按目录扫不到
/// 任何东西；插件跟 libfmod 一起打进 APK 的 `lib/<abi>/`，bionic 的默认搜索路径
/// （nativeLibraryDir）认裸库名，所以这里直接传 `libfmod_distance_filter.so` 让
/// FMOD 去 `dlopen`。
fn plugin_candidates() -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = vec![];
    for dir in plugin_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut candidates: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| {
                            let name = name.to_ascii_lowercase();
                            name.contains("fmod") && name.contains("distance")
                        })
            })
            .collect();
        candidates.sort();
        for plugin in candidates {
            let Some(stem) = plugin.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            found.push((stem.to_owned(), plugin.to_string_lossy().to_string()));
        }
    }

    #[cfg(target_os = "android")]
    for name in ["libfmod_distance_filter.so", "fmod_distance_filter"] {
        found.push((name.to_owned(), name.to_owned()));
    }

    found
}

/// 插件搜索顺序：发行包优先，开发缓存兜底。
///
/// - `VETTURA_FMOD_PLUGIN_DIR`：显式覆盖（CI / 手动验证用）；
/// - 可执行文件同目录、`Frameworks`、`fmod` 子目录：Godot 导出的 exe 或
///   `.app/Contents/MacOS` 就在那里，`pack_fmod.py` 也是拷到这些位置；
/// - 当前工作目录下的 `fmod/`：编辑器里跑主工程时的兜底；
/// - build.rs 烘焙的 `.cache/fmod/runtime/<os>`：本地开发。
fn plugin_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = vec![];

    if let Some(dir) = env::var_os("VETTURA_FMOD_PLUGIN_DIR").filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.to_path_buf());
        dirs.push(dir.join("Frameworks"));
        dirs.push(dir.join("fmod"));
        if let Some(parent) = dir.parent() {
            dirs.push(parent.join("Frameworks"));
            dirs.push(parent.join("fmod"));
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("fmod"));
    }

    if let Some(dir) = option_env!("VETTURA_FMOD_RUNTIME_PATH") {
        dirs.push(PathBuf::from(dir));
    }

    let mut seen: Vec<PathBuf> = vec![];
    dirs.retain(|dir| {
        let keep = dir.is_dir() && !seen.contains(dir);
        if keep {
            seen.push(dir.clone());
        }
        keep
    });
    dirs
}
