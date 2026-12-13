use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use vettura_acdata::{AcdArchive, Ini, Lut};

use crate::error::{AssetError, Result};
use crate::physics_mapping;

/// Where a car's data files came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataSource {
    Acd(PathBuf),
    Directory(PathBuf),
}

/// All data files of a car, keyed by relative path (`engine.ini`, `tyres.ini`, ...).
#[derive(Debug, Clone)]
pub struct CarData {
    source: DataSource,
    files: BTreeMap<String, Vec<u8>>,
}

impl CarData {
    pub fn load(car_root: &Path) -> Result<Self> {
        let acd_path = car_root.join("data.acd");
        if acd_path.is_file() {
            let archive = AcdArchive::from_path(&acd_path)?;
            let files = archive
                .entries
                .into_iter()
                .map(|entry| (entry.name, entry.data))
                .collect();
            return Ok(Self {
                source: DataSource::Acd(acd_path),
                files,
            });
        }

        let data_dir = car_root.join("data");
        if data_dir.is_dir() {
            let mut files = BTreeMap::new();
            read_directory(&data_dir, &data_dir, &mut files)?;
            return Ok(Self {
                source: DataSource::Directory(data_dir),
                files,
            });
        }

        Err(AssetError::MissingData(car_root.to_owned()))
    }

    pub fn source(&self) -> &DataSource {
        &self.source
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.files
            .get(name)
            .or_else(|| self.files.get(&normalize_key(name)))
            .map(Vec::as_slice)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    pub fn text(&self, name: &str) -> Result<&str> {
        let bytes = self
            .get(name)
            .ok_or_else(|| AssetError::MissingFile(name.to_owned()))?;
        std::str::from_utf8(bytes).map_err(|_| AssetError::NotText(name.to_owned()))
    }

    pub fn ini(&self, name: &str) -> Result<Ini> {
        Ok(Ini::parse(self.text(name)?))
    }

    pub fn lut(&self, name: &str) -> Result<Lut> {
        Ok(Lut::parse(self.text(name)?))
    }
}

fn read_directory(root: &Path, dir: &Path, files: &mut BTreeMap<String, Vec<u8>>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            read_directory(root, &path, files)?;
        } else if path.is_file() {
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            files.insert(relative, std::fs::read(&path)?);
        }
    }
    Ok(())
}

/// Normalize a lookup key so that Windows-style backslash paths can be found
/// in the forward-slash map produced by [`read_directory`].
///
/// The in-memory map always stores relative paths with `/` separators; the
/// caller may still pass a Windows path (e.g. from an INI list), so we try the
/// original key first and only fall back to this normalized form.
fn normalize_key(name: &str) -> String {
    name.replace('\\', "/")
}

/// Whether `path` is an existing regular file with a `.kn5` extension
/// (case-insensitive, so `body.KN5` also counts).
fn is_kn5_file(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("kn5"))
}

/// A car folder on disk.
#[derive(Debug, Clone)]
pub struct CarFolder {
    root: PathBuf,
    data: CarData,
}

/// 一个 AC 涂装：`skins/<目录名>/` 里放 `ui_skin.json`、预览图，以及要覆盖
/// 车模内嵌贴图的同名 `.dds`。
///
/// 贴图覆盖由 `vettura-godot` 的 `kn5::cache::Livery` 在读 KN5 贴图时按文件名
/// 命中；这里只负责把 `skins/` 扫成可选的列表（名字 + 预览图）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skin {
    /// 目录名。AC 自己也是用目录名标识涂装，所以直接当持久化 id。
    pub id: String,
    /// `ui_skin.json` 的 `skinname`，缺失/为空时回退目录名。
    pub name: String,
    /// 选择界面的预览图（`preview.jpg` / `preview.png` / `livery.png`）。
    pub preview: Option<PathBuf>,
}

impl Skin {
    /// 只用来在日志里指代涂装；真正的目录要用 [`CarFolder::skin_dir`]。
    pub fn label(&self) -> String {
        format!("{} ({})", self.name, self.id)
    }
}

impl CarFolder {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_owned();
        let data = CarData::load(&root)?;
        Ok(Self { root, data })
    }

    /// 扫描 `skins/` 下的涂装，按显示名排序；隐藏目录（`.` 开头）跳过。
    ///
    /// 没有 `skins/` 目录时返回空列表（很多车模只带一个原厂外观，这是常态）。
    /// 目录里没有 `ui_skin.json` 的也保留——AC 允许涂装只有贴图，用目录名当名字。
    pub fn skins(&self) -> Vec<Skin> {
        let dir = self.root.join("skins");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut skins: Vec<Skin> = entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter_map(|entry| {
                let id = entry.file_name().to_string_lossy().to_string();
                if id.starts_with('.') {
                    return None;
                }
                let skin_dir = entry.path();
                Some(Skin {
                    name: skin_name(&skin_dir, &id),
                    preview: skin_preview(&skin_dir),
                    id,
                })
            })
            .collect();
        skins.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });

        // 很多 mod 的 `ui_skin.json` 里 `skinname` 全是车队/品牌名（Porsche 992
        // 那台 18 套涂装有 4 套都叫 "Porsche AG"）。重名时补上目录名，选择界面
        // 才分得清是哪一套。
        let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for skin in &skins {
            *counts.entry(skin.name.to_lowercase()).or_insert(0) += 1;
        }
        for skin in &mut skins {
            if counts
                .get(&skin.name.to_lowercase())
                .is_some_and(|count| *count > 1)
            {
                skin.name = format!("{} · {}", skin.name, skin.id);
            }
        }
        skins
    }

    /// 按 id 解析涂装目录；不接受空串、路径分隔符或 `..`（id 来自设置文件，
    /// 不能变成任意路径读取）。
    pub fn skin_dir(&self, id: &str) -> Option<PathBuf> {
        let id = id.trim();
        if id.is_empty() || id == "." || id == ".." {
            return None;
        }
        if id.contains('/') || id.contains('\\') || id.contains('\0') {
            return None;
        }
        let dir = self.root.join("skins").join(id);
        dir.is_dir().then_some(dir)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn data(&self) -> &CarData {
        &self.data
    }

    pub fn load_kn5(&self, relative: &str) -> Result<vettura_kn5::Kn5> {
        Ok(vettura_kn5::Kn5::from_path(self.root.join(relative))?)
    }

    /// 主模型 `.kn5` 的路径（渲染用车模，不含 `collider.kn5`）。
    ///
    /// 规则与 AcTools 的 `AcPaths.GetMainCarFilename`（Content Manager）一致：
    ///
    /// 1. `lods.ini` 的 `[LOD_HR] FILE` 或 `[LOD_0] FILE` 优先；
    /// 2. 否则取车目录下体积最大的 `*.kn5`——`collider.kn5` 与 `*_lodb.kn5`
    ///    通常远小于完整车模，所以按体积取最大值刚好挑中主模型。
    ///
    /// `lods.ini` 条目存在但不指向一个真实的 `*.kn5` 文件时（指向别的扩展名、
    /// 文件缺失）继续走第 2 步，让被写坏的 mod 仍能显示。
    ///
    /// 找不到任何 `.kn5` 时返回 `None`（例如只剩 collider 的残包）。
    ///
    /// 参见：<https://github.com/ac-custom-shaders/actools/blob/master/src/Paths.cs>
    pub fn main_model_path(&self) -> Option<PathBuf> {
        if let Ok(lods) = self.data.ini("lods.ini") {
            for (section, key) in [("LOD_HR", "FILE"), ("LOD_0", "FILE")] {
                if let Some(file) = lods
                    .get(section, key)
                    .map(str::trim)
                    .filter(|file| !file.is_empty())
                {
                    let candidate = self.root.join(file);
                    if is_kn5_file(&candidate) {
                        return Some(candidate);
                    }
                }
            }
        }

        std::fs::read_dir(&self.root)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("kn5"))
            })
            // 读不到 metadata 的文件（坏符号链接、权限问题）直接跳过，
            // 而不是当成 0 字节参与比较——否则它会顶掉真正的最小模型。
            .filter_map(|path| {
                let len = std::fs::metadata(&path).ok()?.len();
                Some((path, len))
            })
            .max_by_key(|(_, len)| *len)
            .map(|(path, _)| path)
    }

    /// `lods.ini` 里每级 LOD 的可见距离（米），下标就是 LOD 级别：
    /// `(IN, OUT)`。缺 `lods.ini` 时返回空表（调用方用引擎自己的 LOD 阈值）。
    ///
    /// AC 的语义：`IN` 是开始显示的距离、`OUT` 是消失的距离，都是**相机到车**的距离。
    pub fn lod_distances(&self) -> Vec<(f32, f32)> {
        let Ok(lods) = self.data.ini("lods.ini") else {
            return Vec::new();
        };
        let mut levels = Vec::new();
        for index in 0..8 {
            let section = format!("LOD_{index}");
            let near = lods
                .get(&section, "IN")
                .and_then(|text| text.trim().parse::<f32>().ok());
            let far = lods
                .get(&section, "OUT")
                .and_then(|text| text.trim().parse::<f32>().ok());
            if near.is_none() && far.is_none() {
                break;
            }
            levels.push((near.unwrap_or(0.0), far.unwrap_or(f32::MAX)));
        }
        levels
    }

    /// `lods.ini [COCKPIT_HR] DISTANCE_SWITCH`：座舱高模的切换距离，AC 默认 2 m。
    pub fn cockpit_hr_distance(&self) -> f32 {
        self.lods_distance("COCKPIT_HR").unwrap_or(2.0)
    }

    /// `lods.ini [DRIVER_HR] DISTANCE_SWITCH`：驾驶员高模的切换距离，AC 默认 15 m。
    pub fn driver_hr_distance(&self) -> f32 {
        self.lods_distance("DRIVER_HR").unwrap_or(15.0)
    }

    fn lods_distance(&self, section: &str) -> Option<f32> {
        self.data
            .ini("lods.ini")
            .ok()?
            .get(section, "DISTANCE_SWITCH")
            .and_then(|text| text.trim().parse::<f32>().ok())
            .filter(|value| *value > 0.0)
    }

    /// `ambient_shadows.ini [SETTINGS] WIDTH/LENGTH`：车底假阴影的尺寸（米）。
    ///
    /// AC 用这两个值给 `body_shadow.png` 那块四边形定尺寸（默认 2.0 × 4.0），
    /// 而不是车模包围盒——影子要比车略大、略长。返回 `(0, 0)` 表示没有该文件。
    pub fn ambient_shadow_size(&self) -> (f32, f32) {
        let Ok(ini) = self.data.ini("ambient_shadows.ini") else {
            return (0.0, 0.0);
        };
        let read = |key: &str| {
            ini.get("SETTINGS", key)
                .and_then(|text| text.trim().parse::<f32>().ok())
                .filter(|value| *value > 0.0)
        };
        (read("WIDTH").unwrap_or(0.0), read("LENGTH").unwrap_or(0.0))
    }

    /// Map `car.ini` / `engine.ini` / `tyres.ini` onto the backend-neutral spec.
    ///
    /// This is intentionally conservative: values that are not understood yet
    /// fall back to `VehicleSpec::default()` and are logged at debug level.
    pub fn vehicle_spec(&self) -> Result<vettura_physics::VehicleSpec> {
        physics_mapping::spec_from_car(&self.root, &self.data)
    }
}

/// 涂装显示名：`ui_skin.json` 的 `skinname`，缺失/为空时用目录名。
fn skin_name(dir: &Path, id: &str) -> String {
    let Ok(bytes) = std::fs::read(dir.join("ui_skin.json")) else {
        return id.to_owned();
    };
    let text = String::from_utf8_lossy(&bytes);
    json_string_field(&text, "skinname")
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| id.to_owned())
}

/// 涂装预览图：CM/AC 习惯用 `preview.jpg`，部分 mod 只给 `livery.png`。
fn skin_preview(dir: &Path) -> Option<PathBuf> {
    ["preview.jpg", "preview.jpeg", "preview.png", "livery.png"]
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

/// 从 JSON 文本里取一个字符串字段。
///
/// 只为 `ui_skin.json` 服务：不引入 serde，处理 `\"` / `\\` / `\/` 三种转义即可
/// （`skinname` 里出现 `\uXXXX` 的极少，原样保留也比解析失败强）。
fn json_string_field(text: &str, key: &str) -> Option<String> {
    let text = text.trim_start_matches('\u{feff}');
    let pattern = format!("\"{key}\"");
    let start = text.find(&pattern)? + pattern.len();
    let rest = &text[start..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    let mut chars = rest.strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('/') => out.push('/'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => return None,
            },
            other => out.push(other),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 唯一的临时目录（测试并行也不撞名）。
    fn temp_car(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vettura-skins-{}-{}-{tag}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join("data/car.ini"), "[BASIC]\nTOTALMASS=1200\n").unwrap();
        dir
    }

    #[test]
    fn scans_skins_with_names_and_previews() {
        let root = temp_car("scan");
        std::fs::create_dir_all(root.join("skins/Zeta Team")).unwrap();
        std::fs::write(
            root.join("skins/Zeta Team/ui_skin.json"),
            "{\n  \"skinname\": \"Zeta Team\",\n  \"number\": \"9\"\n}",
        )
        .unwrap();
        std::fs::write(root.join("skins/Zeta Team/preview.jpg"), b"jpg").unwrap();
        std::fs::create_dir_all(root.join("skins/alpha")).unwrap();
        // 与 Zeta Team 同名的第二套涂装：显示名要补目录名区分。
        std::fs::create_dir_all(root.join("skins/Zeta Team 2")).unwrap();
        std::fs::write(
            root.join("skins/Zeta Team 2/ui_skin.json"),
            "{\"skinname\": \"Zeta Team\"}",
        )
        .unwrap();
        std::fs::write(root.join("skins/alpha/livery.png"), b"png").unwrap();
        // 隐藏目录不算涂装。
        std::fs::create_dir_all(root.join("skins/.git")).unwrap();

        let car = CarFolder::open(&root).unwrap();
        let skins = car.skins();
        assert_eq!(skins.len(), 3, "{skins:?}");
        // 按显示名排序：alpha 没有 ui_skin.json，用目录名。
        assert_eq!(skins[0].id, "alpha");
        assert_eq!(skins[0].name, "alpha");
        assert_eq!(
            skins[0].preview.as_deref(),
            Some(root.join("skins/alpha/livery.png").as_path())
        );
        // 同名的两套补上目录名。
        assert_eq!(skins[1].id, "Zeta Team");
        assert_eq!(skins[1].name, "Zeta Team · Zeta Team");
        assert_eq!(
            skins[1].preview.as_deref(),
            Some(root.join("skins/Zeta Team/preview.jpg").as_path())
        );
        assert_eq!(skins[2].id, "Zeta Team 2");
        assert_eq!(skins[2].name, "Zeta Team · Zeta Team 2");

        assert_eq!(
            car.skin_dir("Zeta Team"),
            Some(root.join("skins/Zeta Team"))
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn skin_dir_rejects_path_traversal() {
        let root = temp_car("traversal");
        std::fs::create_dir_all(root.join("skins/ok")).unwrap();
        let car = CarFolder::open(&root).unwrap();
        assert!(car.skin_dir("ok").is_some());
        for bad in ["", "..", ".", "../data", "a/b", "a\\b", "missing"] {
            assert!(car.skin_dir(bad).is_none(), "{bad}");
        }
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn json_field_tolerates_bom_and_escapes() {
        assert_eq!(
            json_string_field("\u{feff}{\"skinname\":\"A \\\"B\\\"\"}", "skinname").as_deref(),
            Some("A \"B\"")
        );
        assert_eq!(json_string_field("{\"number\":\"3\"}", "skinname"), None);
    }
}
