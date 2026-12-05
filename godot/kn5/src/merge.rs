//! 静态网格合并：按材质把大量小 `MeshInstance3D` 合成少数大网格。
//!
//! **为什么**：Daytona 赛道视觉模型有 3000+ 个网格，每个 `MeshInstance3D` 都是
//! 一次 draw call（实测全速行驶时 828~1876）。高速时更多护栏进入视野，CPU 主
//! 线程逼近 16.7 ms 的 60 fps 预算，表现为“护栏渲染跟不上”。按材质合并后
//! draw call 降到几百，CPU 余量充足。
//!
//! **不合并**：
//! - 湿路面层（`vettura_wet_layer`）：天气系统需要按节点切换可见性；
//! - 蒙皮网格（有 `skin` 或 `SKN` 子节点）：骨骼动画无法烘焙成静态顶点；
//! - 半透明材质：合并后透明排序粒度变粗，反而更容易闪；
//! - 不可见节点：保留原来的隐藏状态。
//!
//! 合并时把每个节点的相对变换烘焙进顶点/法线/切线，索引加偏移，UV 原样拼接。
//! 法线用 `basis.inverse().transposed()` 变换（赛道放置矩阵偶尔带旋转）。

use std::collections::HashMap;

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{ArrayMesh, ImporterMesh, Material, Mesh, MeshInstance3D, Node, Node3D, Os};
use godot::prelude::*;

use super::mesh;

/// 合并结果统计。
#[derive(Debug, Default, Clone, Copy)]
pub struct MergeStats {
    pub groups: usize,
    pub merged_nodes: usize,
    /// 合并进批次的顶点总数（日志里用来解释耗时规模）。
    pub vertices: usize,
    /// 生成了 LOD 的批次数（移动端；桌面恒为 0）。
    pub lod_batches: usize,
    /// 生成 LOD 花掉的累计时间（毫秒）。
    pub lod_ms: f64,
}

/// 只有三角面足够多的批次才值得生成 LOD：几十个三角形的批次本身就是
/// “低模”，简化不会省下多少顶点，却要付一次 meshopt 调用。
///
/// 900 索引 = 300 三角形。见 [`mesh::mesh_lod_enabled`]。
const LOD_MIN_INDICES: usize = mesh::LOD_MIN_INDICES;

/// 是否给合并批次生成网格 LOD。判定在 [`mesh::mesh_lod_enabled`] 里统一做，
/// 车模与赛道共用同一套开关。
fn mesh_lod_enabled() -> bool {
    mesh::mesh_lod_enabled()
}

/// 合并的空间块边长（米）。
///
/// 这个值决定“剔除粒度 vs draw call 数量”：
/// - 块越大，draw call 越少，但每个块跨的距离越远 —— 阴影 pass（太阳
///   只有 64 m）会把整块几百米的几何都画一遍，等于阴影里做了一次全景渲染；
/// - 块越小，剔除越准，但批次数量线性上涨。
///
/// 桌面 200 m 是实测过的平衡点；移动端太阳阴影只有 64 m，200 m 的块
/// 边缘会带进来 3 倍的额外几何，所以降到 64 m。`VETTURA_MERGE_BUCKET`
/// 可覆盖（A/B 用）。
fn spatial_bucket_m() -> f32 {
    static BUCKET: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *BUCKET.get_or_init(|| {
        let requested = std::env::var("VETTURA_MERGE_BUCKET")
            .ok()
            .and_then(|raw| raw.trim().parse::<f32>().ok())
            .unwrap_or(0.0);
        if requested >= 16.0 {
            return requested;
        }
        let mobile = std::env::var("VETTURA_FORCE_MOBILE").ok().as_deref() == Some("1")
            || Os::singleton().has_feature("mobile");
        if mobile {
            64.0
        } else {
            200.0
        }
    })
}

/// 一个批次构建出来的网格，以及生成 LOD 花的时间（0 表示没生成）。
struct BuiltMesh {
    mesh: Gd<ArrayMesh>,
    lod_ms: f64,
}

/// 把 `root` 子树里可合并的静态网格按材质合并，返回统计。
pub fn merge_static_children(root: &mut Gd<Node3D>) -> MergeStats {
    let mut instances: Vec<Gd<MeshInstance3D>> = Vec::new();
    collect_meshes(&root.clone().upcast::<Node>(), &mut instances);

    let root_inverse = root.get_global_transform().affine_inverse();
    // 分组键：材质实例 ID + 阴影投射设置 + 空间块（默认 200 m）。
    //
    // 纯按材质合并会让一个组覆盖整条赛道，视锥剔除粒度变粗、每帧绘制的
    // 三角形翻倍（Daytona 实测 1.2M → 2.3M）。按 200 m 空间块再切一刀：
    // draw call 仍比逐网格低一个数量级，同时保留“不在视野里的块被剔掉”。
    //
    // 块大小可用 `VETTURA_MERGE_BUCKET=<米>` 覆盖；移动端默认更细（见
    // `spatial_bucket_m`），因为太阳阴影只有 64 m，200 m 的块会整块挤进
    // 阴影视锥，阴影 pass 的白白多画一倍几何。
    let spatial_bucket = spatial_bucket_m();
    let mut groups: HashMap<(i64, i32, i32, i32), MergeGroup> = HashMap::new();
    let mut removable: Vec<Gd<MeshInstance3D>> = Vec::new();

    for instance in &instances {
        if !instance.is_visible_in_tree() || instance.has_meta("vettura_wet_layer") {
            continue;
        }
        let Some(mesh_resource) = instance.get_mesh() else {
            continue;
        };
        if mesh_resource.get_surface_count() != 1 {
            continue;
        }
        // 蒙皮网格：有 skin 或挂了 SKN 骨骼子节点。
        if instance.get_skin().is_some() || instance.has_node(&NodePath::from("SKN")) {
            continue;
        }
        let Some(material) = mesh_resource.surface_get_material(0) else {
            continue;
        };
        // 只合并完全不透明的材质（StandardMaterial3D.transparency == 0）。
        // 用动态属性读取，避免依赖具体材质子类的绑定。
        let transparency_value = material.get(&StringName::from("transparency"));
        let transparency = if transparency_value.get_type() == VariantType::NIL {
            0
        } else {
            transparency_value.to::<i32>()
        };
        if transparency != 0 {
            continue;
        }

        let transform = root_inverse * instance.get_global_transform();
        let cast_shadows = instance.get_cast_shadows_setting();
        // 用网格 AABB 中心的世界坐标决定空间块。
        let aabb = instance.get_aabb();
        let center = instance.get_global_transform() * aabb.center();
        let bucket_x = (center.x / spatial_bucket).floor() as i32;
        let bucket_z = (center.z / spatial_bucket).floor() as i32;
        let key = (
            material.instance_id().to_i64(),
            cast_shadows.ord(),
            bucket_x,
            bucket_z,
        );
        let entry = groups.entry(key).or_insert_with(|| MergeGroup {
            material: material.clone(),
            cast_shadows,
            vertices: Vec::new(),
            normals: Vec::new(),
            tangents: Vec::new(),
            uvs: Vec::new(),
            uv2s: Vec::new(),
            has_uv2: false,
            indices: Vec::new(),
        });
        if entry.push(&mesh_resource, transform) {
            removable.push(instance.clone());
        }
    }

    let mut stats = MergeStats::default();
    let mut total_vertices = 0usize;
    for (_, group) in groups {
        total_vertices += group.vertices.len();
        let cast_shadows = group.cast_shadows;
        let Some(built) = group.build() else {
            continue;
        };
        let mut merged = MeshInstance3D::new_alloc();
        merged.set_name(&StringName::from("merged"));
        merged.set_mesh(&built.mesh);
        merged.set_cast_shadows_setting(cast_shadows);
        root.add_child(&merged.clone().upcast::<Node>());
        stats.groups += 1;
        if built.lod_ms > 0.0 {
            stats.lod_batches += 1;
            stats.lod_ms += built.lod_ms;
        }
    }
    stats.vertices = total_vertices;
    if stats.lod_batches > 0 {
        godot_print!(
            "kn5 merge: LOD generated for {} / {} batches in {:.0} ms",
            stats.lod_batches,
            stats.groups,
            stats.lod_ms
        );
    }
    for instance in removable.iter().rev() {
        // `free()` 会删除整个子树。KN5 的节点树里 mesh 可能带子节点（子 mesh、
        // dummy、骨骼挂点），其中没被合并的（湿路面层、蒙皮、半透明…）必须
        // 提升到父级保留下来——否则会随父网格一起消失（停车场等区域“浮空/
        // 缺块”就是这么来的）。
        let children: Vec<Gd<Node>> = instance.get_children().iter_shared().collect();
        if let Some(mut parent) = instance.get_parent() {
            for child in children {
                let keep_transform = child.clone().try_cast::<Node3D>().ok().map(|node| {
                    let global = node.get_global_transform();
                    Some((node, global))
                });
                parent.add_child(&child);
                if let Some(Some((mut node, global))) = keep_transform {
                    node.set_global_transform(global);
                }
            }
            parent.remove_child(&instance.clone().upcast::<Node>());
        }
        stats.merged_nodes += 1;
        instance.clone().free();
    }
    stats
}

fn collect_meshes(node: &Gd<Node>, out: &mut Vec<Gd<MeshInstance3D>>) {
    for child in node.get_children().iter_shared() {
        match child.clone().try_cast::<MeshInstance3D>() {
            Ok(mesh) => out.push(mesh),
            Err(other) => collect_meshes(&other, out),
        }
    }
}

/// 一组同材质网格的累积几何。
///
/// 累积阶段用 Rust `Vec` 而不是 `Packed*Array`：后者每个元素都要经 FFI
/// 调用（`push`/`get`），一条赛道几百万个顶点时成为加载瓶颈。`Vec` 在
/// Rust 侧连续增长，最后用 `PackedArray::from(Vec)` 一次性移交给 Godot。
struct MergeGroup {
    material: Gd<Material>,
    cast_shadows: ShadowCastingSetting,
    vertices: Vec<Vector3>,
    normals: Vec<Vector3>,
    tangents: Vec<f32>,
    uvs: Vec<Vector2>,
    uv2s: Vec<Vector2>,
    has_uv2: bool,
    indices: Vec<i32>,
}

impl MergeGroup {
    fn push(&mut self, mesh: &Gd<Mesh>, transform: Transform3D) -> bool {
        let arrays = mesh.surface_get_arrays(0);
        let Some(vertex_variant) = arrays.get(ArrayType::VERTEX.ord() as usize) else {
            return false;
        };
        let vertices = vertex_variant.to::<PackedVector3Array>();
        let count = vertices.len();
        if count == 0 {
            return false;
        }

        let basis = transform.basis;
        // 轨道放置矩阵理论上可逆；零缩放/退化矩阵的 inverse 会产生 inf/NaN，
        // 直接用单位基，避免把 NaN 写进法线。
        let normal_basis = if basis.determinant().abs() > 1.0e-9 {
            basis.inverse().transposed()
        } else {
            Basis::IDENTITY
        };
        let base_index = self.vertices.len() as i32;
        self.vertices.reserve(count);
        self.normals.reserve(count);
        self.tangents.reserve(count * 4);
        self.uvs.reserve(count);
        self.uv2s.reserve(count);

        // `as_slice()` 直接借用 Godot 的连续缓冲，避免逐元素 `get()` 过 FFI。
        for vertex in vertices.as_slice() {
            self.vertices.push(transform * *vertex);
        }

        let normals = arrays
            .get(ArrayType::NORMAL.ord() as usize)
            .map(|value| value.to::<PackedVector3Array>());
        let normal_slice = normals.as_ref().map(|list| list.as_slice()).unwrap_or(&[]);
        for normal in normal_slice.iter().take(count) {
            self.normals.push((normal_basis * *normal).normalized());
        }
        // 法线缺失（或列表偏短）时保持老行为：缺失的顶点朝上。
        self.normals
            .resize(base_index as usize + count, Vector3::UP);

        let tangents = arrays
            .get(ArrayType::TANGENT.ord() as usize)
            .map(|value| value.to::<PackedFloat32Array>());
        let tangent_slice = tangents.as_ref().map(|list| list.as_slice()).unwrap_or(&[]);
        // 没有切线列表时逐顶点退化为 RIGHT（仍要乘上放置矩阵的基）。
        let fallback_tangent = (basis * Vector3::RIGHT).normalized();
        for index in 0..count {
            let offset = index * 4;
            let (direction, sign) = match (
                tangent_slice.get(offset),
                tangent_slice.get(offset + 1),
                tangent_slice.get(offset + 2),
            ) {
                (Some(&x), Some(&y), Some(&z)) => {
                    let sign = tangent_slice.get(offset + 3).copied().unwrap_or(1.0);
                    (Vector3::new(x, y, z), sign)
                }
                _ => (fallback_tangent, 1.0),
            };
            let world = (basis * direction).normalized();
            self.tangents
                .extend_from_slice(&[world.x, world.y, world.z, sign]);
        }

        let uvs = arrays
            .get(ArrayType::TEX_UV.ord() as usize)
            .map(|value| value.to::<PackedVector2Array>());
        let uv_slice = uvs.as_ref().map(|list| list.as_slice()).unwrap_or(&[]);
        let uv_count = uv_slice.len().min(count);
        self.uvs.extend_from_slice(&uv_slice[..uv_count]);
        self.uvs.resize(base_index as usize + count, Vector2::ZERO);

        let uv2s = arrays
            .get(ArrayType::TEX_UV2.ord() as usize)
            .map(|value| value.to::<PackedVector2Array>());
        if uv2s.is_some() {
            self.has_uv2 = true;
        }
        let uv2_slice = uv2s.as_ref().map(|list| list.as_slice()).unwrap_or(&[]);
        let uv2_count = uv2_slice.len().min(count);
        self.uv2s.extend_from_slice(&uv2_slice[..uv2_count]);
        // 个别网格只有部分 UV2：其余顶点补零，保证每个顶点都有值。
        self.uv2s.resize(base_index as usize + count, Vector2::ZERO);

        let indices = arrays
            .get(ArrayType::INDEX.ord() as usize)
            .map(|value| value.to::<PackedInt32Array>());
        match indices {
            Some(list) => {
                let values = list.as_slice();
                self.indices.reserve(values.len());
                self.indices
                    .extend(values.iter().map(|index| *index + base_index));
            }
            None => self.indices.extend(base_index..base_index + count as i32),
        }
        true
    }

    fn build(self) -> Option<BuiltMesh> {
        if self.vertices.is_empty() || self.indices.is_empty() {
            return None;
        }
        let mut arrays = mesh::empty_surface_arrays();
        mesh::set(
            &mut arrays,
            ArrayType::VERTEX,
            PackedVector3Array::from(self.vertices),
        );
        mesh::set(
            &mut arrays,
            ArrayType::NORMAL,
            PackedVector3Array::from(self.normals),
        );
        mesh::set(
            &mut arrays,
            ArrayType::TANGENT,
            PackedFloat32Array::from(self.tangents),
        );
        mesh::set(
            &mut arrays,
            ArrayType::TEX_UV,
            PackedVector2Array::from(self.uvs),
        );
        if self.has_uv2 {
            mesh::set(
                &mut arrays,
                ArrayType::TEX_UV2,
                PackedVector2Array::from(self.uv2s),
            );
        }
        let index_count = self.indices.len();
        mesh::set(
            &mut arrays,
            ArrayType::INDEX,
            PackedInt32Array::from(self.indices),
        );

        // 移动端：走 ImporterMesh 生成 LOD 索引。合并后的批次是全场最大的
        // 三角面来源，`mesh_lod_threshold` 只有存在 LOD 数据时才真正生效
        // —— 运行时用 `ArrayMesh::add_surface_from_arrays` 建的网格默认
        // 只有 LOD0，之前把阈值调到 2.0 也没有任何效果。
        if mesh_lod_enabled() && index_count >= LOD_MIN_INDICES {
            let started = std::time::Instant::now();
            if let Some(lod_mesh) = build_with_lods(&arrays, &self.material) {
                return Some(BuiltMesh {
                    mesh: lod_mesh,
                    lod_ms: started.elapsed().as_secs_f64() * 1e3,
                });
            }
            // LOD 生成失败（极少见：法线/切线数据不完整）就退回无 LOD 网格，
            // 不能为了省面数把整块赛道视觉吞掉。
        }

        let mut array_mesh = ArrayMesh::new_gd();
        array_mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
        array_mesh.surface_set_material(0, &self.material);
        Some(BuiltMesh {
            mesh: array_mesh,
            lod_ms: 0.0,
        })
    }
}

/// 用 `ImporterMesh` 建一个带 LOD 的 `ArrayMesh`。
///
/// 参数与 Godot 导入器的默认值一致：`normal_merge_angle = 25°`、
/// `normal_split_angle = 60°`。赛道是硬表面（路缘、护墙、看台台阶），
/// 角度再放大就会把方角削圆，远处一眼能看出来。
fn build_with_lods(arrays: &Array<Variant>, material: &Gd<Material>) -> Option<Gd<ArrayMesh>> {
    let mut importer = ImporterMesh::new_gd();
    importer
        .add_surface_ex(PrimitiveType::TRIANGLES, arrays)
        .material(material)
        .done();
    importer.generate_lods(25.0, 60.0, &Array::<Variant>::new());
    importer.get_mesh()
}
