//! 分步实例化：把一次加载切成多帧可执行的小块。
//!
//! 车模加载的耗时集中在单帧里（几十 MB 的几何 + 贴图解压 + 上百个节点），
//! 直接 `instantiate()` 会让游戏卡住几百毫秒到几秒。[`Build`] 先把整棵树
//! **扁平化**成任务列表（顺序 = 深度优先前序，父任务永远排在子任务前面），
//! 之后每次只处理 `max_nodes` 个任务，进度随时可读。
//!
//! [`super::scene::instantiate`] 就是“一次做完所有任务”的包装——这样常规
//! 用法和分步用法走同一条代码路径，不会出现两套行为不同的实现。

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glam::Vec3;
use godot::classes::Node;
use godot::prelude::*;
use vettura_kn5::{Kn5, Mesh, Node as Kn5Node, NodeKind, SkinnedMesh, Transform};

use super::cache::FileResources;
use super::convert::{sanitize_node_name, unique_name};
use super::mesh;
use super::scene::SceneOptions;

/// 扁平化后的一个待建节点。
struct Task {
    name: String,
    active: bool,
    /// 网格自身的可见性（KN5 `is_visible && is_renderable`）；dummy 恒为 true。
    visible: bool,
    /// 父任务的下标；`None` 表示这是根任务。
    parent: Option<usize>,
    kind: TaskKind,
}

/// 任务的几何负载。
///
/// 网格句柄是 `Arc` 克隆（引用计数 +1），所以任务列表不需要自引用树，
/// 也不会为了分步加载而复制顶点。
enum TaskKind {
    Dummy(Transform),
    Static(Arc<Mesh>),
    Skinned(Arc<SkinnedMesh>),
}

/// 一次（可分步的）实例化过程。
pub struct Build {
    resources: Rc<FileResources>,
    tasks: Vec<Task>,
    /// 下一个待处理任务的下标。
    next: usize,
    /// 任务下标 → 已创建的节点；父节点被跳过时空着，子树随之跳过。
    slots: Vec<Option<Gd<Node3D>>>,
    /// 按父任务分组的兄弟名去重集合。
    taken: HashMap<Option<usize>, HashSet<String>>,
    root: Option<Gd<Node3D>>,
    /// 根节点挂到哪个父节点下（第一次 `step` 时记下）。
    host: Option<Gd<Node>>,
    /// 根任务的自定义名字（`None` 用 KN5 根节点名）。
    root_name: Option<String>,
    finished: bool,
}

impl Build {
    pub fn new(resources: Rc<FileResources>, options: SceneOptions) -> Self {
        let (tasks, skipped_low_lod) = flatten(resources.kn5(), options);
        if skipped_low_lod > 0 {
            godot_print!(
                "[kn5] skipped {} secondary low-LOD mesh(es) in '{}'",
                skipped_low_lod,
                resources.kn5().root.name
            );
        }
        let slots = vec![None; tasks.len()];
        Self {
            resources,
            tasks,
            next: 0,
            slots,
            taken: HashMap::new(),
            root: None,
            host: None,
            root_name: None,
            finished: false,
        }
    }

    /// 覆盖根节点名字（空表示用 KN5 根节点名）。
    pub fn with_root_name(mut self, name: Option<String>) -> Self {
        self.root_name = name;
        self
    }

    /// 已处理进度，`0.0..=1.0`。
    pub fn progress(&self) -> f32 {
        if self.tasks.is_empty() {
            return 1.0;
        }
        (self.next.min(self.tasks.len())) as f32 / self.tasks.len() as f32
    }

    /// 是否已全部完成。
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// 处理最多 `max_nodes` 个任务；返回是否已全部完成。
    ///
    /// `parent` 只在第一次调用时生效（根节点的宿主）；`max_nodes` 为 `0` 时
    /// 表示“不限量”，一次做完——[`super::scene::instantiate`] 用的就是这个。
    pub fn step(&mut self, max_nodes: usize, parent: Gd<Node>) -> bool {
        if self.finished {
            return true;
        }
        if self.host.is_none() {
            self.host = Some(parent);
        }

        let mut budget = if max_nodes == 0 {
            usize::MAX
        } else {
            max_nodes
        };
        while self.next < self.tasks.len() && budget > 0 {
            let index = self.next;
            self.next += 1;
            budget -= 1;
            self.build_task(index);
        }

        self.finished = self.next >= self.tasks.len();
        self.finished
    }

    /// 建好的根节点（还没建完或根任务失败时为 `None`）。
    pub fn root(&self) -> Option<Gd<Node3D>> {
        self.root.clone()
    }

    /// 建第 `index` 个任务对应的节点。
    fn build_task(&mut self, index: usize) {
        // 逐个字段解构，避免“整块借用 self”与“改 taken”互相打架。
        let Self {
            resources,
            tasks,
            slots,
            taken,
            root,
            host,
            root_name,
            ..
        } = self;

        let Some(task) = tasks.get(index) else {
            return;
        };
        let parent_slot = task.parent;

        // 父任务没有建成节点（不可见、几何为空或构建失败）：整棵子树跳过。
        let parent_node =
            parent_slot.and_then(|parent| slots.get(parent).and_then(Option::as_ref).cloned());
        if parent_slot.is_some() && parent_node.is_none() {
            return;
        }

        let raw = if index == 0 {
            root_name.clone().unwrap_or_else(|| task.name.clone())
        } else {
            task.name.clone()
        };
        let base = sanitize_node_name(&raw);
        let mut siblings = taken.get(&parent_slot).cloned().unwrap_or_default();
        let name = unique_name(&base, &mut siblings);
        taken.insert(parent_slot, siblings);

        let node: Option<Gd<Node3D>> = match &task.kind {
            TaskKind::Dummy(transform) => Some(mesh::dummy_instance(&name, transform).upcast()),
            TaskKind::Static(mesh) => {
                mesh::static_mesh_instance(&name, mesh, resources).map(Gd::upcast)
            }
            TaskKind::Skinned(mesh) => {
                mesh::skinned_mesh_instance(&name, mesh, resources).map(Gd::upcast)
            }
        };

        let Some(mut node) = node else {
            return;
        };
        // 湿滑路面层（`_WET`）在 `finish_instance` 里已默认隐藏，不要被 KN5
        // 的 active 标志重新打开——它由天气系统按湿度切换。
        if !node.has_meta("vettura_wet_layer") {
            node.set_visible(task.active && task.visible);
        }

        if let Some(mut parent_node) = parent_node {
            parent_node.add_child(&node.clone().upcast::<Node>());
        } else if let Some(mut host) = host.as_ref().cloned() {
            host.add_child(&node.clone().upcast::<Node>());
        }

        if index == 0 {
            *root = Some(node.clone());
        }
        slots[index] = Some(node);
    }
}

/// 深度优先前序展开整棵树；返回任务列表与被跳过的次级 LOD 网格数。
fn flatten(kn5: &Kn5, options: SceneOptions) -> (Vec<Task>, usize) {
    // 部分 AC 车模同时带 `WINDOWS`（车外玻璃）和 `WIND_IN`（车内挡风玻璃
    // 覆盖层）。后者常与前者几何完全重复，过去两层都按半透明 + 折射渲染时，
    // 从座舱里看出去会出现明显的双影/重影（992 GT3 R 实测 3708 顶点 /
    // 6992 三角面完全一致）。我们没有 AC/CSP 那套车内雨滴/脏污 shader，
    // 重复层没有额外信息，直接在构建期跳过；只有几何确实不同才保留。
    let exterior_windows = kn5
        .root
        .find_node("WINDOWS")
        .and_then(|node| node.as_mesh())
        .filter(|mesh| mesh.flags.is_visible && mesh.is_renderable)
        .map(|mesh| (mesh.vertices.len(), mesh.indices.len()));

    let mut tasks = Vec::with_capacity(kn5.node_count());
    let mut stack: Vec<(&Kn5Node, Option<usize>)> = vec![(&kn5.root, None)];

    // KN5 里每一级 LOD 常常是独立节点（`*_lodHI*` / `*_lodLOW*`、`*_LOW`），
    // 且都标着 visible/renderable。`lod_in > 0` 表示这一级从该距离起替代主
    // LOD；我们不做运行时 LOD 切换。默认沿用保守规则：只跳过与主 LOD 包围盒
    // 重合的重复低模，保留只在远距离出现的补充几何。车库/展厅调用方可以传
    // `skip_secondary_lod` 强制隐藏所有次级低模（包括方块概括的低模占位体），
    // 但仅在模型确实有主 LOD 时生效，极少数只导出低模的模型仍能显示。
    let skip_secondary_lod = options.skip_secondary_lod && has_primary_lod(kn5);
    let high_lod = if skip_secondary_lod {
        HashMap::new()
    } else {
        collect_high_lod_aabbs(kn5)
    };
    let mut skipped_low_lod = 0usize;

    while let Some((node, parent)) = stack.pop() {
        // 与 `scene.rs` 的文档一致：只有 active && is_visible && is_renderable
        // 的网格才渲染。`is_renderable=false` 是 AC 的物理/辅助网格标记
        // （例如 Nordschleife 的 `nords.kn5` 护墙），画出来会是大块未贴图墙面。
        let (kind, visible) = match &node.kind {
            NodeKind::Dummy { transform } => (TaskKind::Dummy(*transform), true),
            NodeKind::Mesh(mesh) => {
                let duplicate_windscreen = node.name.eq_ignore_ascii_case("WIND_IN")
                    && exterior_windows.is_some_and(|(vertices, indices)| {
                        mesh.vertices.len() == vertices && mesh.indices.len() == indices
                    });
                let duplicate_lod = if skip_secondary_lod {
                    mesh.lod_in > 0.0
                } else {
                    mesh.lod_in > 0.0
                        && mesh_aabb_key(mesh).is_some_and(|key| {
                            high_lod
                                .get(&key)
                                .is_some_and(|&triangles| triangles >= mesh.triangle_count())
                        })
                };
                if duplicate_lod {
                    skipped_low_lod += 1;
                }
                (
                    TaskKind::Static(Arc::clone(mesh)),
                    mesh.flags.is_visible
                        && mesh.is_renderable
                        && !duplicate_windscreen
                        && !duplicate_lod,
                )
            }
            // SkinnedMesh 没有 is_renderable 字段，只尊重 is_visible。
            NodeKind::SkinnedMesh(mesh) => {
                let duplicate_lod = skip_secondary_lod && mesh.lod_in > 0.0;
                if duplicate_lod {
                    skipped_low_lod += 1;
                }
                (
                    TaskKind::Skinned(Arc::clone(mesh)),
                    mesh.flags.is_visible && !duplicate_lod,
                )
            }
        };
        // 根节点无条件保留；其余节点在 `skip_hidden` 下过滤不可见网格。
        if parent.is_some() && options.skip_hidden && (!node.active || !visible) {
            continue;
        }

        let index = tasks.len();
        tasks.push(Task {
            name: node.name.clone(),
            active: node.active,
            visible,
            parent,
            kind,
        });

        // 反序入栈，保证弹出顺序 = 文件里的兄弟顺序。
        for child in node.children.iter().rev() {
            stack.push((child, Some(index)));
        }
    }

    (tasks, skipped_low_lod)
}

/// 网格 AABB 的 1 m 量化键；同一 LOD 的不同导出通常只差几厘米到几十厘米。
type AabbKey = (i32, i32, i32, i32, i32, i32);

fn mesh_aabb_key(mesh: &Mesh) -> Option<AabbKey> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for point in mesh.positions() {
        min = min.min(point);
        max = max.max(point);
    }
    if !min.is_finite() || !max.is_finite() {
        return None;
    }
    let quantize = |value: f32| value.round() as i32;
    Some((
        quantize(min.x),
        quantize(min.y),
        quantize(min.z),
        quantize(max.x),
        quantize(max.y),
        quantize(max.z),
    ))
}

/// 主 LOD（`lod_in == 0`）的 AABB → 三角面数上限。
fn collect_high_lod_aabbs(kn5: &Kn5) -> HashMap<AabbKey, usize> {
    let mut out: HashMap<AabbKey, usize> = HashMap::new();
    kn5.root.walk(
        &mut |node, _depth| {
            let NodeKind::Mesh(mesh) = &node.kind else {
                return;
            };
            if mesh.lod_in > 0.0 {
                return;
            }
            let Some(key) = mesh_aabb_key(mesh) else {
                return;
            };
            let triangles = mesh.triangle_count();
            out.entry(key)
                .and_modify(|value| *value = (*value).max(triangles))
                .or_insert(triangles);
        },
        0,
    );
    out
}

/// 模型里是否存在常驻主 LOD（`lod_in <= 0`）网格。
fn has_primary_lod(kn5: &Kn5) -> bool {
    let mut found = false;
    kn5.root.walk(
        &mut |node, _depth| {
            if found {
                return;
            }
            found = match &node.kind {
                NodeKind::Mesh(mesh) => mesh.lod_in <= 0.0,
                NodeKind::SkinnedMesh(mesh) => mesh.lod_in <= 0.0,
                NodeKind::Dummy { .. } => false,
            };
        },
        0,
    );
    found
}

impl Build {
    /// 诊断用：当前缓存里已解码的贴图数。
    pub fn resource_texture_count(&self) -> usize {
        self.resources.decoded_texture_count()
    }

    /// 还没处理的任务数。
    pub fn remaining_tasks(&self) -> usize {
        self.tasks.len().saturating_sub(self.next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vettura_kn5::{MeshFlags, Vertex};

    fn mesh_node(name: &str, lod_in: f32, offset: f32) -> Kn5Node {
        let vertex = |x: f32, y: f32, z: f32| Vertex {
            position: [x + offset, y, z],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 0.0],
            tangent: [1.0, 0.0, 0.0],
        };
        Kn5Node {
            name: name.to_owned(),
            active: true,
            kind: NodeKind::Mesh(Arc::new(Mesh {
                flags: MeshFlags {
                    cast_shadows: true,
                    is_visible: true,
                    is_transparent: false,
                },
                vertices: vec![
                    vertex(0.0, 0.0, 0.0),
                    vertex(1.0, 0.0, 0.0),
                    vertex(0.0, 1.0, 0.0),
                ],
                indices: vec![0, 1, 2],
                material: u32::MAX,
                layer: 0,
                lod_in,
                lod_out: 1000.0,
                bounding_sphere_center: [0.0; 3],
                bounding_sphere_radius: 0.0,
                is_renderable: true,
            })),
            children: Vec::new(),
        }
    }

    #[test]
    fn default_only_skips_duplicate_lod_with_matching_bounds() {
        let root = root_node(vec![
            mesh_node("main", 0.0, 0.0),
            mesh_node("duplicate_low", 25.0, 0.0),
            mesh_node("far_only", 25.0, 10.0),
        ]);
        let kn5 = Kn5 {
            version: 6,
            header_extra: None,
            textures: Vec::new(),
            materials: Vec::new(),
            root,
        };
        let (tasks, skipped) = flatten(&kn5, SceneOptions::default());
        assert_eq!(skipped, 1);
        let names: Vec<&str> = tasks.iter().map(|task| task.name.as_str()).collect();
        assert_eq!(names, vec!["root", "main", "far_only"]);
    }

    #[test]
    fn garage_option_skips_all_secondary_lod() {
        let root = root_node(vec![
            mesh_node("main", 0.0, 0.0),
            mesh_node("placeholder_low", 25.0, 10.0),
        ]);
        let kn5 = Kn5 {
            version: 6,
            header_extra: None,
            textures: Vec::new(),
            materials: Vec::new(),
            root,
        };
        let options = SceneOptions {
            skip_secondary_lod: true,
            ..SceneOptions::default()
        };
        let (tasks, skipped) = flatten(&kn5, options);
        assert_eq!(skipped, 1);
        let names: Vec<&str> = tasks.iter().map(|task| task.name.as_str()).collect();
        assert_eq!(names, vec!["root", "main"]);
    }

    #[test]
    fn keeps_low_lod_when_model_has_no_primary_lod() {
        let root = root_node(vec![mesh_node("only_low", 25.0, 0.0)]);
        let kn5 = Kn5 {
            version: 6,
            header_extra: None,
            textures: Vec::new(),
            materials: Vec::new(),
            root,
        };
        let options = SceneOptions {
            skip_secondary_lod: true,
            ..SceneOptions::default()
        };
        let (tasks, skipped) = flatten(&kn5, options);
        assert_eq!(skipped, 0);
        let names: Vec<&str> = tasks.iter().map(|task| task.name.as_str()).collect();
        assert_eq!(names, vec!["root", "only_low"]);
    }

    fn root_node(children: Vec<Kn5Node>) -> Kn5Node {
        Kn5Node {
            name: "root".to_owned(),
            active: true,
            kind: NodeKind::Dummy {
                transform: [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                ],
            },
            children,
        }
    }
}
