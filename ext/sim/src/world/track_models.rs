//! 赛道视觉模型：把 `models.ini` 里的非碰撞 KN5 实例化成 Godot 节点。
//!
//! 物理层（`TrackModule`）只吃碰撞几何，渲染层则需要 `*mesh*.kn5` 这类带贴图
//! 的视觉模型。这里按 `models.ini` 的放置表逐个加载：跳过 `collision*.kn5`
//! （物理已经装好）与 `acstobjects.kn5`（AC 编辑器用的起终点/维修区标记，
//! 比赛视图里不显示），文件缺失或解析失败只给 warning 并跳过——赛道目录里
//! 引用不存在的灯效模型（如 Daytona 的 `daytonalightson.kn5`）很常见，
//! 不应该让整条赛道加载失败。
//!
//! 放置矩阵直接用 [`vettura_assets::TrackModule`] 给出的 Godot 帧变换
//! （`euler_deg_to_mat4` 已做坐标系共轭），与物理共用同一份数学，保证路面
//! 与碰撞体贴合。一个模型失败不影响其余模型；全部失败时调用方回退到
//! [`super::track_mesh`] 的低模路面。


use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{MeshInstance3D, Node, Node3D};
use godot::prelude::*;
use vettura_assets::TrackModule;

use vettura_godot_kn5::builder::Build;
use vettura_godot_kn5::cache;
use vettura_godot_kn5::convert::matrix_to_transform3d;
use vettura_godot_kn5::scene::SceneOptions;

/// 一个候选视觉模型的静态信息（路径、放置变换、进度权重）。
struct Candidate {
    file: String,
    path: PathBuf,
    stem: String,
    transform: Transform3D,
    weight: f64,
}

/// 正在构建的单个模型：一个 `Build` + 它的放置 wrapper。
struct ActiveModel {
    file: String,
    wrapper: Gd<Node3D>,
    build: Build,
    weight: f64,
}

/// 分帧构建 `models.ini` 的视觉模型（移动端进入性能的一部分）。
///
/// 与 `Kn5SceneBuilder` 共用 [`vettura_godot_kn5::builder::Build`]：每个模型
/// 按 `max_nodes` 个 KN5 节点切片推进，全部模型完成后才做材质合批与贴图去重
/// 统计。进度按文件大小加权（解码耗时与 KN5 体积强相关），并叠加当前模型的
/// 节点进度。`new` 时就挂好 `TrackModels` 容器，所以加载途中就能看到先建好的
/// 部分；放弃构建（`Drop`）会把容器连同半成品一起撤掉。
pub(crate) struct TrackModelsBuild {
    parent: Gd<Node>,
    container: Gd<Node3D>,
    pending: VecDeque<Candidate>,
    active: Option<ActiveModel>,
    options: SceneOptions,
    loaded: usize,
    skipped: usize,
    total_weight: f64,
    done_weight: f64,
    started: Instant,
    finished: bool,
    result: Option<Gd<Node3D>>,
    /// 模型全部建完后的分步合批任务；`None` = 尚未进入或已结束。
    merge: Option<vettura_godot_kn5::merge::MergeJob>,
    /// 是否已经评估过收尾（打印统计 / 决定是否合批）。
    models_finalized: bool,
    /// `VETTURA_LOAD_TRACE=1`：打印单次步进里超过 20 ms 的慢动作（解析/建节点/合批）。
    trace: bool,
}

impl TrackModelsBuild {
    /// 收集 `track.models()` 里的可视模型并挂好 `TrackModels` 容器。
    pub(crate) fn new(track: &TrackModule, parent: &mut Gd<Node>) -> Self {
        let started = Instant::now();
        let mut container = Node3D::new_alloc();
        container.set_name("TrackModels");
        // 先挂进场景树：`merge_static_children()` 要用 `get_global_transform()`，
        // 节点不在树里时 Godot 会返回 identity 并刷 "!is_inside_tree()" 错误。
        parent.add_child(&container.clone().upcast::<Node>());

        let mut pending: VecDeque<Candidate> = VecDeque::new();
        let mut skipped = 0usize;
        let mut total_weight = 0.0f64;
        for entry in track.models() {
            let lower = entry.file.to_ascii_lowercase();
            // 物理模型不渲染：`physics.kn5` 里是路面/护墙的碰撞网格（很多是
            // 未贴图的灰模/白模），画出来就是两侧巨大的橙/白墙。
            // `spawns_*.kn5` / `sounds.kn5` 是发车点与音源标记，同样不该出现在画面里。
            if entry.is_collider()
                || lower.contains("physics")
                || lower.contains("spawns")
                || lower.contains("sounds")
            {
                continue;
            }
            // `acstobjects.kn5` 是 AC 编辑器放的实例标记（起终点/维修区 digital
            // marker），共用一张 node.dds 图集，里面有红色禁止通行符号。AC 自己
            // 在比赛视图里不显示它们；我们这边会渲染成终点线附近一排巨大的
            // 黑底红杠牌子。跳过这个文件，其它视觉模型照常加载。
            if entry.file.eq_ignore_ascii_case("acstobjects.kn5") {
                continue;
            }
            let mut path = track.root().join(&entry.file);
            if !path.is_file() {
                // mod 常见的文件名笔误（`models.ini` 写 `marshals.kn5`，目录里是
                // `marshal.kn5`）。尝试单复数互换，找到就用——比整块模型跳过强。
                if let Some(fixed) = singular_plural_variant(&path) {
                    godot_warn!(
                        "WorldBody: track model '{}' not found; using '{}' instead",
                        entry.file,
                        fixed.file_name().unwrap_or_default().to_string_lossy()
                    );
                    path = fixed;
                } else {
                    godot_warn!(
                        "WorldBody: track model '{}' not found; skipping visual",
                        entry.file
                    );
                    skipped += 1;
                    continue;
                }
            }
            let stem = path
                .file_stem()
                .map(|raw| {
                    vettura_godot_kn5::convert::sanitize_node_name(&raw.to_string_lossy())
                })
                .unwrap_or_else(|| entry.file.clone());
            let weight = std::fs::metadata(&path)
                .map(|meta| meta.len() as f64)
                .unwrap_or(1.0)
                .max(1.0);
            total_weight += weight;
            pending.push_back(Candidate {
                file: entry.file.clone(),
                path,
                stem,
                transform: matrix_to_transform3d(entry.transform()),
                weight,
            });
        }
        Self {
            parent: parent.clone(),
            container,
            pending,
            active: None,
            options: SceneOptions {
                skip_hidden: true,
                ..SceneOptions::default()
            },
            loaded: 0,
            skipped,
            total_weight,
            done_weight: 0.0,
            started,
            finished: false,
            result: None,
            merge: None,
            models_finalized: false,
            trace: std::env::var("VETTURA_LOAD_TRACE").ok().as_deref() == Some("1"),
        }
    }

    /// 已完成的估算比例 `0.0..=1.0`：模型构建占 90%，分步合批占最后 10%。
    pub(crate) fn progress(&self) -> f32 {
        if self.finished {
            return 1.0;
        }
        if let Some(merge) = &self.merge {
            return 0.9 + 0.1 * merge.progress();
        }
        let model_fraction = if self.total_weight <= 0.0 {
            if self.pending.is_empty() && self.active.is_none() {
                1.0
            } else {
                0.0
            }
        } else {
            let active = self
                .active
                .as_ref()
                .map_or(0.0, |model| model.weight * model.build.progress() as f64);
            ((self.done_weight + active) / self.total_weight).clamp(0.0, 1.0) as f32
        };
        0.9 * model_fraction
    }

    /// 取走建好的容器；没有可用视觉模型时返回 `None`（调用方回退低模）。
    pub(crate) fn take_result(&mut self) -> Option<Gd<Node3D>> {
        self.result.take()
    }

    /// 从开始到现在的耗时（毫秒），用于完成日志。
    pub(crate) fn elapsed_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    fn cancel_inner(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.active = None;
        self.pending.clear();
        self.merge = None;
        self.remove_container();
        self.result = None;
    }

    fn remove_container(&mut self) {
        self.parent
            .remove_child(&self.container.clone().upcast::<Node>());
        self.container.clone().free();
    }

    /// 推进最多 `max_nodes` 个工作项（模型阶段 = KN5 节点，合批阶段 = 扫描/构建/
    /// 移除各算一项；`0` = 一次做完：后续所有模型与合批）。返回是否全部完成。
    pub(crate) fn step(&mut self, max_nodes: usize) -> bool {
        if self.finished {
            return true;
        }
        let mut budget = if max_nodes == 0 { usize::MAX } else { max_nodes };
        let trace = self.trace;
        // 阶段一：分帧实例化所有视觉模型。
        while self.active.is_some() || !self.pending.is_empty() {
            if self.active.is_none() {
                let Some(candidate) = self.pending.pop_front() else {
                    break;
                };
                match self.begin_model(candidate) {
                    Some(model) => self.active = Some(model),
                    None => self.skipped += 1,
                }
            }
            let Some(model) = self.active.as_mut() else {
                continue;
            };
            let before = model.build.remaining_tasks();
            let step_budget = if budget == usize::MAX { 0 } else { budget };
            let build_started = Instant::now();
            let done = model
                .build
                .step(step_budget, model.wrapper.clone().upcast::<Node>());
            let build_ms = build_started.elapsed().as_secs_f64() * 1e3;
            let consumed = before.saturating_sub(model.build.remaining_tasks());
            if trace && build_ms >= 20.0 {
                godot_print!(
                    "[track visual] slow build step: '{}' consumed {} node(s) in {:.1} ms",
                    model.file,
                    consumed,
                    build_ms
                );
            }
            budget = budget.saturating_sub(consumed);
            if !done {
                return false;
            }
            let model = self.active.take().expect("active model checked above");
            self.done_weight += model.weight;
            if model.build.root().is_some() {
                apply_shadow_policy(&model.wrapper.clone().upcast::<Node>());
                self.loaded += 1;
            } else {
                // 一个节点都没建出来（空模型 / 根任务失败）：撤掉空 wrapper。
                godot_warn!(
                    "WorldBody: track model '{}' produced no nodes; skipping visual",
                    model.file
                );
                self.container
                    .remove_child(&model.wrapper.clone().upcast::<Node>());
                model.wrapper.free();
                self.skipped += 1;
            }
            if budget == 0 && !self.pending.is_empty() {
                return false;
            }
        }

        // 阶段二：收尾（打印统计 / 决定是否合批）与分步合批。
        if !self.models_finalized {
            self.begin_finalize();
        }
        if self.finished {
            return true;
        }
        if budget == 0 {
            // 模型刚好用完了这一帧的预算：合批留到下一帧，别再卡当前帧。
            return false;
        }
        let Some(merge) = self.merge.as_mut() else {
            return true;
        };
        let merge_budget = if budget == usize::MAX { 0 } else { budget };
        let merge_started = Instant::now();
        let merge_done = merge.step(merge_budget);
        let merge_ms = merge_started.elapsed().as_secs_f64() * 1e3;
        if trace && merge_ms >= 20.0 {
            godot_print!(
                "[track visual] slow merge step: {:.1} ms (budget {} item(s), progress {:.2})",
                merge_ms,
                merge_budget,
                merge.progress()
            );
        }
        if !merge_done {
            return false;
        }
        self.finish_after_merge();
        true
    }

    /// 开始一个模型：读文件并解析（同文件命中 `cache::acquire` 时零开销），
    /// 建 wrapper 与 `Build`。失败返回 `None`（调用方计入 skipped）。
    fn begin_model(&mut self, candidate: Candidate) -> Option<ActiveModel> {
        let Candidate {
            file,
            path,
            stem,
            transform,
            weight,
        } = candidate;
        // 与车模同一份按文件路径的缓存：同一文件只解析一次、贴图只解码一次。
        let acquire_started = Instant::now();
        let resources = cache::acquire(&path, || {
            match vettura_kn5::Kn5::parse_owned(std::fs::read(&path).ok()?) {
                Ok(model) => Some(Arc::new(model)),
                Err(err) => {
                    godot_warn!(
                        "WorldBody: track model '{}' parse failed: {}; skipping visual",
                        file,
                        err
                    );
                    None
                }
            }
        });
        let acquire_ms = acquire_started.elapsed().as_secs_f64() * 1e3;
        if self.trace && acquire_ms >= 20.0 {
            godot_print!(
                "[track visual] slow open: '{}' took {:.1} ms (read+parse or cache hit)",
                file,
                acquire_ms
            );
        }
        let resources = resources?;

        // 放在单独的 wrapper 节点下：wrapper 只带 `models.ini` 的放置变换，
        // KN5 根节点自带的变换原样保留在里面，两层相乘正好等于
        // `放置 · KN5 局部`，与物理侧 `放置 · 顶点` 一致。
        let mut wrapper = Node3D::new_alloc();
        wrapper.set_name(&StringName::from(stem.as_str()));
        wrapper.set_transform(transform);
        self.container
            .add_child(&wrapper.clone().upcast::<Node>());
        let build = Build::new(resources, self.options);
        Some(ActiveModel {
            file,
            wrapper,
            build,
            weight,
        })
    }

    /// 所有模型都处理完后的第一帧：没有可用模型就撤容器并返回 `None`（调用方
    /// 回退低模）；否则打印统计并启动分步合批（或按 `VETTURA_NO_MERGE` 跳过）。
    fn begin_finalize(&mut self) {
        self.models_finalized = true;
        if self.loaded == 0 {
            self.finished = true;
            self.remove_container();
            self.result = None;
            return;
        }
        godot_print!(
            "WorldBody: {} track visual models loaded ({} skipped) in {:.1}s",
            self.loaded,
            self.skipped,
            self.started.elapsed().as_secs_f32()
        );
        // 跨文件贴图去重统计：Nürburgring 这种把同一张图嵌进多个 KN5 的模组，
        // 这里能看到实际共享了多少张（省下的显存）。
        cache::log_texture_dedup_stats();

        // 按材质合并静态网格：几千个 `MeshInstance3D` → 几百个 draw call，
        // 解决高速行驶时 CPU 主线程被护栏等小网格的绘制提交拖慢的问题。
        // `VETTURA_NO_MERGE=1` 可关闭合并，用于 A/B 排查合并引入的渲染问题。
        let merge_disabled = std::env::var("VETTURA_NO_MERGE")
            .map(|value| !value.is_empty() && value != "0")
            .unwrap_or(false);
        if merge_disabled {
            self.finished = true;
            self.result = Some(self.container.clone());
            return;
        }
        // 按材质合并静态网格：几千个 `MeshInstance3D` → 几百个 draw call，
        // 解决高速行驶时 CPU 主线程被护栏等小网格的绘制提交拖慢的问题。
        // 合批本身也分步推进，避免把分帧省下来的主线程时间一次还回去。
        self.merge = Some(vettura_godot_kn5::merge::MergeJob::new(&self.container));
    }

    /// 分步合批结束：打印与原先一致的汇总日志，把容器作为结果交出。
    fn finish_after_merge(&mut self) {
        let Some(job) = self.merge.take() else {
            return;
        };
        let stats = job.stats();
        godot_print!(
            "WorldBody: merged {} static meshes into {} material batches ({} verts) in {:.0} ms",
            stats.merged_nodes,
            stats.groups,
            stats.vertices,
            job.busy_ms()
        );
        self.finished = true;
        self.result = Some(self.container.clone());
    }
}

impl Drop for TrackModelsBuild {
    fn drop(&mut self) {
        self.cancel_inner();
    }
}

/// 把 `track.models()` 里所有可视模型实例化到 `parent` 下，返回容器节点。
///
/// 一次性版本：内部走 [`TrackModelsBuild`] 的无限预算 `step`，与分帧加载
/// 共用同一条代码路径。返回 `None` 表示一个模型都没加载成功（全部缺失/损坏），
/// 调用方应退回低模。
pub(crate) fn visual_models_instance(
    track: &TrackModule,
    parent: &mut Gd<Node>,
) -> Option<Gd<Node3D>> {
    let mut build = TrackModelsBuild::new(track, parent);
    while !build.step(0) {}
    build.take_result()
}


/// 文件不存在时尝试单复数互换（`marshals.kn5` ↔ `marshal.kn5`）。
fn singular_plural_variant(path: &std::path::Path) -> Option<std::path::PathBuf> {
    let stem = path.file_stem()?.to_string_lossy();
    let extension = path.extension().unwrap_or_default();
    let candidates = if let Some(base) = stem.strip_suffix('s') {
        vec![base.to_string()]
    } else {
        vec![format!("{stem}s")]
    };
    candidates
        .into_iter()
        .map(|name| path.with_file_name(format!("{name}.{}", extension.to_string_lossy())))
        .find(|candidate| candidate.is_file())
}

/// 贴地/涂装类材质的关键字：路面、路肩、标线、草地、场坪、赛道胶、天空环。
///
/// 这些网格跨度数公里且近共面，定向光阴影图的深度精度不够，路面会投到自己
/// 身上形成细密的自遮挡条纹（shadow acne），起跑区尤其明显——所以只对它们
/// 关掉投影。
const GROUND_MATERIAL_KEYS: [&str; 22] = [
    "road",
    "asph",
    "tarmac",
    "kerb",
    "line",
    "startfinish",
    "sfline",
    "grass",
    "grasi",
    "grassbrd",
    "astroturf",
    "carpet",
    "gravel",
    "sand",
    "dirt",
    "terrain",
    "conc",
    "apron",
    "groove",
    "sky",
    "hori",
    "bkb",
];

/// 赛道视觉网格的投影策略：**贴地面关投影，其余物体保留 KN5 的 `cast_shadows`**。
///
/// 过去这里对整棵子树一律关投影，路面条纹是没有了，但路边所有结构都失去了
/// 接触阴影——纽北 24h 营地帐篷、GP 看台、房车在明亮地面上看起来像“悬空/离地
/// 有缝”（实测反馈）。现在只关掉 [`GROUND_MATERIAL_KEYS`] 命中的贴地面与湿层，
/// 看台/建筑/帐篷/围栏/灯杆/赛道边车辆照常投射，接触处有阴影后自然“落地”。
///
/// 尺寸过滤：投影通道每个 split 都要重画一遍几何，锥桶/垃圾桶/小旗这类道具
/// 加起来只有几十个像素的阴影，不值得进 shadow pass——底面短边 < 1.5 m 且
/// 高度 < 1 m 的小物件保持不投射。合并按 (材质, 投影标志, 200 m 块) 分组，
/// 所以这个开关只影响批次划分，不会退化成逐物体 draw call。
fn apply_shadow_policy(node: &Gd<Node>) {
    if let Ok(mut mesh) = node.clone().try_cast::<MeshInstance3D>()
        && !keeps_shadow(&mesh)
    {
        mesh.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    }
    for child in node.get_children().iter_shared() {
        apply_shadow_policy(&child);
    }
}

/// 引擎侧取材质名/AABB，判定规则本身在 [`keeps_shadow_in`]（可在单测里跑）。
fn keeps_shadow(mesh: &Gd<MeshInstance3D>) -> bool {
    let wet_layer = mesh.has_meta("vettura_wet_layer");
    let size = mesh.get_aabb().size;
    let Some(mesh_resource) = mesh.get_mesh() else {
        return false;
    };
    let mut names: Vec<String> = Vec::new();
    for surface in 0..mesh_resource.get_surface_count() {
        if let Some(material) = mesh_resource.surface_get_material(surface) {
            names.push(material.get_name().to_string());
        }
    }
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    keeps_shadow_in(&refs, size, wet_layer)
}

/// 投影判定（纯数据，便于单测）。
///
/// 关投影的情形：湿路面层、贴地/涂装材质（[`GROUND_MATERIAL_KEYS`]）、小道具。
/// 其余按 KN5 的 `cast_shadows`（`finish_instance` 已经写好）保持不动。
pub(crate) fn keeps_shadow_in(material_names: &[&str], size: Vector3, wet_layer: bool) -> bool {
    if wet_layer {
        return false;
    }
    if material_names.iter().any(|name| is_ground_material(name)) {
        return false;
    }
    // 小道具：底面短边 < 1.5 m 且高度 < 1 m（锥桶/垃圾桶/小旗）。
    let footprint = size.x.min(size.z);
    !(footprint < 1.5 && size.y < 1.0)
}

/// 单个材质名是否属于“贴在地面上的那一层”（路面/路肩/草地/场坪/天空环…）。
pub(crate) fn is_ground_material(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    GROUND_MATERIAL_KEYS.iter().any(|key| lower.contains(key))
}

#[cfg(test)]
mod tests {
    use super::{Vector3, keeps_shadow_in};

    /// 纽北 24h 营地的帐篷、GP 看台必须投射阴影：没有接触阴影时它们看起来
    /// 像浮在地面上（用户反馈的“离地有缝”）。
    #[test]
    fn structures_keep_their_shadows() {
        let size = Vector3::new(6.0, 3.0, 6.0);
        assert!(keeps_shadow_in(&["tents"], size, false));
        assert!(keeps_shadow_in(&["Details"], size, false));
        assert!(keeps_shadow_in(&["metals"], size, false));
        assert!(keeps_shadow_in(&["containers"], size, false));
    }

    /// 路面/路肩/草地/场坪是阴影 acne 的来源，必须关投影；湿层同理。
    #[test]
    fn ground_layers_do_not_cast() {
        let size = Vector3::new(400.0, 2.0, 400.0);
        for name in [
            "ROAD_DARK",
            "asph-new_b",
            "tarmac_detail_7",
            "kerb_red",
            "ROAD_LINES",
            "GRASI",
            "grass009",
            "CONC_WET",
            "startfinishline",
            "groove_1",
            "BKB",
        ] {
            assert!(!keeps_shadow_in(&[name], size, false), "{name}");
        }
        assert!(!keeps_shadow_in(&["details_at"], size, true));
    }

    /// 小道具不进 shadow pass；细长但高的围栏仍然投射。
    #[test]
    fn small_props_are_skipped_but_fences_cast() {
        assert!(!keeps_shadow_in(
            &["CONE_I01"],
            Vector3::new(0.4, 0.6, 0.4),
            false
        ));
        assert!(keeps_shadow_in(
            &["FENCEB"],
            Vector3::new(40.0, 2.0, 0.2),
            false
        ));
    }
}
