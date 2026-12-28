//! `Kn5SceneBuilder`：分帧加载的 GDScript 入口。
//!
//! 真正的任务扁平化与逐步建节点在 `vettura_godot_kn5::builder::Build`；
//! 这里只做 Godot 类型包装，保证胶水库里不出现任何 `GodotClass`。

use godot::classes::Node;
use godot::prelude::*;
use vettura_godot_common::paths::native_path;
use vettura_godot_kn5::builder::Build;
use vettura_godot_kn5::cache;
use vettura_godot_kn5::scene::SceneOptions;

/// 每帧默认预算：约 64 个节点 ≈ 一帧几毫秒，进度条又能平滑推进。
const DEFAULT_STEP_BUDGET: usize = 64;

/// 分帧加载器：把一次 `instantiate()` 切成多帧小块。
///
/// 用法（GDScript）：
///
/// ```gdscript
/// var builder := Kn5SceneBuilder.new()
/// if builder.start("res://cars/cim_2008_ferrari/cim_2008_ferrari.kn5"):
///     while not builder.step(Kn5SceneBuilder.STEP_BUDGET, self):
///         loading_bar.value = builder.progress()
///         await get_tree().process_frame
///     var car := builder.root()
/// ```
///
/// `start()` 展开任务列表（读文件 + 解析，几毫秒），贴图与几何在 `step()` 按需
/// 生成，首帧即可拿到进度。
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct Kn5SceneBuilder {
    base: Base<RefCounted>,

    build: Option<Build>,
    /// 缓存的错误信息；GDScript 侧读 `last_error()` 决定是否重试。
    error: GString,
}

#[godot_api]
impl Kn5SceneBuilder {
    /// 每帧默认处理多少个节点（`DEFAULT_STEP_BUDGET` 的脚本侧常量）。
    #[constant]
    const STEP_BUDGET: i64 = DEFAULT_STEP_BUDGET as i64;

    /// 展开一个模型的加载任务；成功返回 `true`。
    #[func]
    fn start(&mut self, path: GString) -> bool {
        self.begin(path, None, false)
    }

    /// 与 `start` 相同，但套用涂装：`livery_dir` 里的同名贴图覆盖 KN5 内嵌贴图。
    ///
    /// `livery_dir` 为空字符串时等同于 `start`（原厂外观）。
    #[func]
    fn start_with_livery(&mut self, path: GString, livery_dir: GString) -> bool {
        let raw = livery_dir.to_string();
        let dir = raw.trim();
        let livery =
            (!dir.is_empty() && std::path::Path::new(dir).is_dir()).then(|| dir.to_owned());
        self.begin(path, livery, false)
    }

    /// 完整选项入口：`livery_dir` 同 `start_with_livery`；
    /// `skip_secondary_lod = true` 用于车库/展厅，额外隐藏低模占位网格。
    #[func]
    fn start_with_options(
        &mut self,
        path: GString,
        livery_dir: GString,
        skip_secondary_lod: bool,
    ) -> bool {
        let raw = livery_dir.to_string();
        let dir = raw.trim();
        let livery =
            (!dir.is_empty() && std::path::Path::new(dir).is_dir()).then(|| dir.to_owned());
        self.begin(path, livery, skip_secondary_lod)
    }

    /// `start` / `start_with_livery` / `start_with_options` 的共同实现。
    fn begin(
        &mut self,
        path: GString,
        livery_dir: Option<String>,
        skip_secondary_lod: bool,
    ) -> bool {
        self.build = None;
        self.error = GString::new();

        let native = native_path(&path);
        let options = SceneOptions {
            skip_secondary_lod,
            ..SceneOptions::default()
        };
        let livery = livery_dir.map(std::path::PathBuf::from);
        let resources =
            cache::acquire_with_livery(std::path::Path::new(&native), livery.as_deref(), || {
                match vettura_kn5::Kn5::parse_owned(std::fs::read(&native).ok()?) {
                    Ok(model) => Some(std::sync::Arc::new(model)),
                    Err(err) => {
                        godot_error!("KN5 load failed: {}", err);
                        None
                    }
                }
            });

        let Some(resources) = resources else {
            self.error = GString::from(format!("cannot open {native}").as_str());
            return false;
        };

        self.build = Some(Build::new(resources, options));
        true
    }

    /// 处理最多 `max_nodes` 个任务，返回是否已全部完成。
    ///
    /// `0` 表示一次做完（等价于 `scene::instantiate`）。`parent` 只在第一次
    /// 调用时生效；根节点会挂到它下面。
    #[func]
    fn step(&mut self, max_nodes: i64, parent: Gd<Node>) -> bool {
        let budget = usize::try_from(max_nodes).unwrap_or(0);
        self.build
            .as_mut()
            .map(|build| build.step(budget, parent))
            .unwrap_or(true)
    }

    /// `0.0..=1.0`；未开始或已取消时为 `0.0`。
    #[func]
    fn progress(&self) -> f32 {
        self.build.as_ref().map_or(0.0, Build::progress)
    }

    /// 是否已全部完成。
    #[func]
    fn is_finished(&self) -> bool {
        self.build.as_ref().is_none_or(Build::is_finished)
    }

    /// 建好的根节点；没建完/失败时返回 `null`。
    #[func]
    fn root(&self) -> Option<Gd<Node3D>> {
        self.build.as_ref().and_then(Build::root)
    }

    /// 已解码的贴图数量——直接观察缓存是否真的命中。
    #[func]
    fn decoded_texture_count(&self) -> i64 {
        self.build
            .as_ref()
            .map_or(0, |build| build.resource_texture_count() as i64)
    }

    /// 剩余任务数（含跳过逻辑后实际会创建的节点数）。
    #[func]
    fn remaining_tasks(&self) -> i64 {
        self.build
            .as_ref()
            .map_or(0, |build| build.remaining_tasks() as i64)
    }

    /// 放弃这次加载；已创建的节点保留在场景树里。
    #[func]
    fn cancel(&mut self) {
        self.build = None;
    }

    /// 最近一次失败的原因（没有失败时为空字符串）。
    #[func]
    fn last_error(&self) -> GString {
        self.error.clone()
    }
}
