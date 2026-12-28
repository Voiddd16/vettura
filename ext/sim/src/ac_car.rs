use std::rc::Rc;
use std::sync::Arc;

use godot::classes::{Node, Node3D, Resource};
use godot::prelude::*;
use vettura_assets::CarFolder;
use vettura_physics::VehicleSpec;

use vettura_godot_kn5::scene::SceneOptions;

/// “原厂外观”的哨兵值：GDScript 的 `OptionButton` / 列表面板需要一个非空 id
/// 来表示“不套涂装”，持久化时仍写成空字符串。
pub const STOCK_LIVERY: &str = "__stock__";

/// Assetto Corsa 车辆目录资源。
///
/// 打开一个车目录，自动选择 `data.acd` 或已解包的 `data/` 目录，并把 INI /
/// LUT 数据映射为物理参数；同时负责解析主模型 `.kn5`（`lods.ini` 优先，否则取
/// 目录下体积最大的文件）。
///
/// 用法示例：
///
/// ```gdscript
/// var car := AcCar.new()
/// if car.open("res://cars/my_car"):
///     print(car.display_name(), " ", car.total_mass())
///     var root := car.instantiate(self)
///     print(root.get_node("WHEEL_LF").position)
/// ```
#[derive(GodotClass)]
#[class(tool, init, base = Resource)]
pub struct AcCar {
    base: Base<Resource>,

    #[init(val = GString::new())]
    path: GString,

    /// 当前涂装 id（`skins/<id>` 目录名）；空字符串 = 原厂外观。
    #[init(val = GString::new())]
    livery: GString,

    car: Option<CarFolder>,
}

#[godot_api]
impl AcCar {
    /// 打开一个车目录。
    ///
    /// 成功后返回 `true`；失败会打印错误并返回 `false`。
    #[func]
    pub fn open(&mut self, path: GString) -> bool {
        match CarFolder::open(vettura_godot_common::paths::native_path(&path)) {
            Ok(car) => {
                self.path = path;
                self.car = Some(car);
                true
            }
            Err(err) => {
                godot_error!("AC car load failed: {}", err);
                self.car = None;
                false
            }
        }
    }

    /// 当前是否已成功打开车目录。
    #[func]
    pub fn is_open(&self) -> bool {
        self.car.is_some()
    }

    /// 已解密/已读取的数据文件数量。
    #[func]
    pub fn data_file_count(&self) -> i64 {
        self.car.as_ref().map_or(0, |car| car.data().len() as i64)
    }

    /// 查询某个数据文件是否存在，例如 `car.ini`。
    #[func]
    pub fn has_data_file(&self, name: GString) -> bool {
        self.car
            .as_ref()
            .is_some_and(|car| car.data().get(&name.to_string()).is_some())
    }

    /// 读取某个数据文件的文本内容（`data/` 或 `data.acd` 里的都算），例如 `sounds.ini`。
    ///
    /// 按 lossy UTF-8 返回：不少 AC 车模的 INI 注释是 GBK，硬解码会整份失败；
    /// 文件不存在或尚未打开时返回空字符串。
    #[func]
    pub fn read_data_text(&self, name: GString) -> GString {
        self.car
            .as_ref()
            .and_then(|car| car.data().get(&name.to_string()))
            .map(|bytes| GString::from(String::from_utf8_lossy(bytes).as_ref()))
            .unwrap_or_default()
    }

    /// 发现车模声音：读 `sfx/GUIDs.txt` + 定位 `<car_id>.bank`。
    ///
    /// 每次调用都重新解析；音频运行时不会每帧调，按需解析比在 `open()` 里
    /// 强制所有车做 IO 更轻。
    pub fn sound_manifest(&self) -> Option<vettura_audio::SoundManifest> {
        let car = self.car.as_ref()?;
        vettura_audio::SoundManifest::discover(car.root())
            .ok()
            .flatten()
    }

    /// 是否有可加载的 `.bank`。
    #[func]
    pub fn has_sound(&self) -> bool {
        self.sound_manifest().is_some()
    }

    /// 车模 bank 路径；没有声音时为空字符串。
    #[func]
    pub fn soundbank_path(&self) -> GString {
        self.sound_manifest()
            .map(|manifest| GString::from(manifest.bank_path().to_string_lossy().as_ref()))
            .unwrap_or_default()
    }

    /// FMOD 事件名列表（来自 `sfx/GUIDs.txt`）。
    #[func]
    pub fn sound_event_names(&self) -> PackedStringArray {
        self.sound_manifest()
            .map(|manifest| {
                manifest
                    .event_names()
                    .into_iter()
                    .map(GString::from)
                    .collect::<PackedStringArray>()
            })
            .unwrap_or_default()
    }

    /// FMOD 事件数量。
    #[func]
    pub fn sound_event_count(&self) -> i64 {
        self.sound_manifest()
            .map_or(0, |manifest| manifest.events().len() as i64)
    }

    /// 第 `index` 个事件名。
    #[func]
    pub fn sound_event_name(&self, index: i64) -> GString {
        self.sound_manifest()
            .and_then(|manifest| manifest.events().get(index.max(0) as usize).cloned())
            .map(|event| GString::from(event.name.as_str()))
            .unwrap_or_default()
    }

    /// 第 `index` 个事件 GUID。
    #[func]
    pub fn sound_event_guid(&self, index: i64) -> GString {
        self.sound_manifest()
            .and_then(|manifest| manifest.events().get(index.max(0) as usize).cloned())
            .map(|event| GString::from(event.guid.as_str()))
            .unwrap_or_default()
    }

    /// 车辆总质量，单位千克（kg）。未打开时返回 `0.0`。
    #[func]
    pub fn total_mass(&self) -> f64 {
        self.vehicle_spec()
            .map(|spec| spec.mass_kg as f64)
            .unwrap_or(0.0)
    }

    /// 轴距，单位米（m）。未打开时返回 `0.0`。
    #[func]
    pub fn wheelbase(&self) -> f64 {
        self.vehicle_spec()
            .map(|spec| spec.wheelbase_m as f64)
            .unwrap_or(0.0)
    }

    /// 打开时传入的车目录（`res://` / `user://` / 绝对路径原样返回）。
    ///
    /// 视觉 FX 用它定位 `extension/ext_config.ini`、`skins/`、`sfx/`。
    #[func]
    pub fn car_root(&self) -> GString {
        self.path.clone()
    }

    /// 车辆显示名，来自 `car.ini`；未打开时为空字符串。
    #[func]
    pub fn display_name(&self) -> GString {
        self.vehicle_spec()
            .map(|spec| GString::from(spec.name.as_str()))
            .unwrap_or_default()
    }

    /// 把车目录映射为 `VehicleSpec`。
    ///
    /// 内部在每次调用时重新解析 INI；如果映射失败会返回 `None` 并打印错误。
    pub fn vehicle_spec(&self) -> Option<VehicleSpec> {
        let car = self.car.as_ref()?;
        match car.vehicle_spec() {
            Ok(spec) => Some(spec),
            Err(err) => {
                godot_error!("AC physics mapping failed: {}", err);
                None
            }
        }
    }

    /// 车底假阴影尺寸（米）：`ambient_shadows.ini [SETTINGS] WIDTH/LENGTH`。
    /// 返回 `(0, 0)` 表示这辆车没有该文件。
    pub fn ambient_shadow_size(&self) -> (f32, f32) {
        self.car
            .as_ref()
            .map(|car| car.ambient_shadow_size())
            .unwrap_or((0.0, 0.0))
    }

    /// `lods.ini [COCKPIT_HR] DISTANCE_SWITCH`（默认 2 m）。
    pub fn cockpit_hr_distance(&self) -> f32 {
        self.car
            .as_ref()
            .map(|car| car.cockpit_hr_distance())
            .unwrap_or(2.0)
    }

    /// `lods.ini [DRIVER_HR] DISTANCE_SWITCH`（默认 15 m）。
    pub fn driver_hr_distance(&self) -> f32 {
        self.car
            .as_ref()
            .map(|car| car.driver_hr_distance())
            .unwrap_or(15.0)
    }

    /// 主模型 `.kn5` 的路径（`lods.ini` 优先，否则目录下体积最大的 `.kn5`）。
    ///
    /// 找不到时返回空字符串。
    #[func]
    pub fn model_path(&self) -> GString {
        match self.car.as_ref().and_then(CarFolder::main_model_path) {
            Some(path) => GString::from(path.to_string_lossy().as_ref()),
            None => GString::new(),
        }
    }

    /// 取车模的共享资源（解析结果 + 贴图/材质缓存），给分帧实例化用。
    ///
    /// `WorldBody` 先拿资源，再用 `vettura_godot_kn5::builder::Build` 逐帧建节点；
    /// 与 [`instantiate`](Self::instantiate) 共用同一份按路径/涂装缓存。
    pub(crate) fn acquire_model_resources(
        &mut self,
    ) -> Option<Rc<vettura_godot_kn5::cache::FileResources>> {
        let path = self.car.as_ref().and_then(CarFolder::main_model_path)?;
        let livery_dir = self.resolved_livery_dir();

        // 与 `Kn5File` 共用同一份按文件路径的缓存：同一台车被多个对象引用时
        // 只解析一次、每张贴图只解码一次。涂装作为缓存键的一部分，换涂装会
        // 重新解覆盖贴图（原厂缓存仍然保留，切回去不用再解码）。
        vettura_godot_kn5::cache::acquire_with_livery(&path, livery_dir.as_deref(), || {
            match vettura_kn5::Kn5::parse_owned(std::fs::read(&path).ok()?) {
                Ok(model) => Some(Arc::new(model)),
                Err(err) => {
                    godot_error!("AC car model load failed for '{}': {}", path.display(), err);
                    None
                }
            }
        })
    }

    /// 把车模实例化到 `parent` 下，返回根节点。
    ///
    /// 找不到主模型时返回 `null` 并打印错误。
    #[func]
    pub fn instantiate(&mut self, parent: Gd<Node>) -> Option<Gd<Node3D>> {
        self.instantiate_with_options(parent, true)
    }

    /// 与 `instantiate` 相同，但可以选择保留 KN5 里标记为不可见的节点。
    #[func]
    pub fn instantiate_with_options(
        &mut self,
        mut parent: Gd<Node>,
        skip_hidden: bool,
    ) -> Option<Gd<Node3D>> {
        let resources = self.acquire_model_resources()?;
        let options = SceneOptions {
            skip_hidden,
            ..SceneOptions::default()
        };
        let root = vettura_godot_kn5::scene::instantiate(&resources, &mut parent, None, options);
        if root.is_none() {
            godot_error!("AC car model produced no nodes");
        }
        root
    }

    /// 当前涂装 id；空字符串表示原厂外观。
    #[func]
    pub fn livery(&self) -> GString {
        self.livery.clone()
    }

    /// 设置涂装（`skins/<id>` 的目录名）；返回 `false` 表示该涂装不存在。
    ///
    /// 传空字符串或 `"__stock__"` 恢复原厂外观。设置后下一次 `instantiate*()`
    /// 生效——已经建好的节点不会重新贴图（调用方需要重建车模）。
    #[func]
    pub fn set_livery(&mut self, id: GString) -> bool {
        let id = id.to_string();
        let id = id.trim();
        if id.is_empty() || id == STOCK_LIVERY {
            self.livery = GString::new();
            return true;
        }
        if self.car.as_ref().and_then(|car| car.skin_dir(id)).is_none() {
            godot_warn!("AC car livery '{}' not found under skins/", id);
            return false;
        }
        self.livery = GString::from(id);
        true
    }

    /// 当前涂装的显示名（`ui_skin.json` 的 `skinname`）；原厂外观返回空字符串。
    #[func]
    pub fn livery_name(&self) -> GString {
        let id = self.livery.to_string();
        if id.is_empty() {
            return GString::new();
        }
        self.car
            .as_ref()
            .and_then(|car| car.skins().into_iter().find(|skin| skin.id == id))
            .map(|skin| GString::from(skin.name.as_str()))
            .unwrap_or_else(|| self.livery.clone())
    }

    /// 涂装目录的绝对路径；没有涂装/目录不存在时为空字符串。
    ///
    /// `Kn5SceneBuilder.start_with_livery()` 需要它来做贴图覆盖。
    #[func]
    pub fn livery_dir(&self, id: GString) -> GString {
        let id = id.to_string();
        self.car
            .as_ref()
            .and_then(|car| car.skin_dir(id.trim()))
            .map(|dir| GString::from(dir.to_string_lossy().as_ref()))
            .unwrap_or_default()
    }

    /// 可用涂装列表：`[{id, name, preview}, …]`，按显示名排序。
    ///
    /// `preview` 是预览图的绝对路径（可能为空），GDScript 侧用
    /// `Image.load_from_file()` 读。
    #[func]
    pub fn liveries(&self) -> Array<Dictionary<Variant, Variant>> {
        let Some(car) = self.car.as_ref() else {
            return Array::new();
        };
        let mut out: Array<Dictionary<Variant, Variant>> = Array::new();
        for skin in car.skins() {
            let mut entry = Dictionary::new();
            let id = GString::from(skin.id.as_str());
            let name = GString::from(skin.name.as_str());
            let preview = skin
                .preview
                .as_ref()
                .map(|path| GString::from(path.to_string_lossy().as_ref()))
                .unwrap_or_default();
            entry.set("id", &id);
            entry.set("name", &name);
            entry.set("preview", &preview);
            out.push(&entry);
        }
        out
    }

    /// 把当前涂装解析成目录；涂装被删掉时静默回退原厂（不阻断加载）。
    fn resolved_livery_dir(&self) -> Option<std::path::PathBuf> {
        let id = self.livery.to_string();
        if id.is_empty() {
            return None;
        }
        let car = self.car.as_ref()?;
        let dir = car.skin_dir(&id);
        if dir.is_none() {
            godot_warn!("AC car livery '{}' disappeared; using the stock look", id);
        }
        dir
    }

    /// 访问底层车目录，给未来的网格/物理桥接使用。
    ///
    /// 当前没有暴露为 `#[func]`，因为 `CarFolder` 不是 Godot 类型。
    #[allow(dead_code)]
    pub fn car(&self) -> Option<&CarFolder> {
        self.car.as_ref()
    }
}
