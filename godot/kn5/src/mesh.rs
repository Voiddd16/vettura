//! KN5 网格 → Godot `ArrayMesh`。
//!
//! 轴镜像 `S`（`(x,y,z) → (-x,y,-z)`）分两半做：节点局部变换走
//! `S·M·S`（[`super::convert::kn5_transform_to_godot`]），顶点分量
//! （位置/法线/切线）乘 `S`（[`vertex_vec3`]）。链式复合后整体是
//! `S·T·v`，网格与 dummy 挂点（`WHEEL_LF`、`SUSP_LF`…）共用同一条转换
//! 路径，物理层拿到的位置与渲染结果严格一致。`S` 行列式 `+1`（绕 Y 转
//! 180°），轴镜像不影响三角形绕序；KN5 原始绕序与 Godot 正面相反是另一
//! 回事，见 [`set_indices`]。
//!
//! 参考：Content Manager 的 `Kn5RenderableObject`（顶点布局 `PNTG`）和
//! `Kn5SkinnedObject`（`PNTGW4B`）。

use std::sync::Arc;

use godot::classes::geometry_instance_3d::{ShadowCastingSetting, VisibilityRangeFadeMode};
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{
    ArrayMesh, ImporterMesh, MeshInstance3D, Node, Node3D, Os, ProjectSettings, Skeleton3D, Skin,
};
use godot::prelude::*;
use vettura_kn5::{Kn5, Mesh, MeshFlags, Node as Kn5Node, NodeKind, SkinnedMesh, Transform};

use super::cache::FileResources;
use super::convert::{MaterialParams, kn5_transform_to_godot};

/// surface 数组的槽位数量（`Mesh::ArrayType::MAX`）。
const ARRAY_TYPE_COUNT: usize = 13;

/// 静态网格 → 单 surface 的 `ArrayMesh`。
///
/// 切线按 Godot 约定写成 4 个 float（`xyz` + 副切线符号）；KN5 只存 3 个分量，
/// 符号取 `+1.0`。
///
/// `need_uv2`：模型里存在用 `txDetail` 的材质时为 `true`，此时额外写一份
/// `TEX_UV2`（= UV1，平铺倍率由材质的 `uv2_scale` 给）。Godot 的 detail 层采样
/// 第二套 UV，没有 UV2 时整张贴图会糊成一个颜色。
pub fn static_array_mesh(mesh: &Mesh, name: &str, need_uv2: bool) -> Option<Gd<ArrayMesh>> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        godot_warn!("skipping empty mesh node '{}'", name);
        return None;
    }

    let mut positions = Vec::with_capacity(mesh.vertices.len());
    let mut normals = Vec::with_capacity(mesh.vertices.len());
    let mut uvs = Vec::with_capacity(mesh.vertices.len());
    let mut tangents = Vec::with_capacity(mesh.vertices.len() * 4);
    for vertex in &mesh.vertices {
        positions.push(vertex_vec3(vertex.position));
        normals.push(vertex_vec3(vertex.normal));
        uvs.push(super::convert::uv_to_godot(vertex.uv));
        let tangent = vertex_vec3(vertex.tangent);
        tangents.extend_from_slice(&[tangent.x, tangent.y, tangent.z, 1.0]);
    }

    let mut arrays = empty_surface_arrays();
    set(
        &mut arrays,
        ArrayType::VERTEX,
        PackedVector3Array::from(positions),
    );
    set(
        &mut arrays,
        ArrayType::NORMAL,
        PackedVector3Array::from(normals),
    );
    set(
        &mut arrays,
        ArrayType::TANGENT,
        PackedFloat32Array::from(tangents),
    );
    set(
        &mut arrays,
        ArrayType::TEX_UV,
        PackedVector2Array::from(uvs.clone()),
    );
    if need_uv2 {
        set(
            &mut arrays,
            ArrayType::TEX_UV2,
            PackedVector2Array::from(uvs),
        );
    }
    set_indices(&mut arrays, &mesh.indices);

    Some(surface_from_arrays(arrays, true))
}

/// 蒙皮网格 → 带 `BONES/WEIGHTS` 的 `ArrayMesh`（无骨骼时退化为静态表面）。
///
/// `need_uv2` 语义同 [`static_array_mesh`]。
pub fn skinned_array_mesh(mesh: &SkinnedMesh, name: &str, need_uv2: bool) -> Option<Gd<ArrayMesh>> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        godot_warn!("skipping empty skinned mesh node '{}'", name);
        return None;
    }

    let mut positions = Vec::with_capacity(mesh.vertices.len());
    let mut normals = Vec::with_capacity(mesh.vertices.len());
    let mut uvs = Vec::with_capacity(mesh.vertices.len());
    let mut tangents = Vec::with_capacity(mesh.vertices.len() * 4);
    let mut bones = Vec::with_capacity(mesh.vertices.len() * 4);
    let mut weights = Vec::with_capacity(mesh.vertices.len() * 4);
    for vertex in &mesh.vertices {
        positions.push(vertex_vec3(vertex.position));
        normals.push(vertex_vec3(vertex.normal));
        uvs.push(Vector2::new(vertex.uv[0], vertex.uv[1]));
        let tangent = vertex_vec3(vertex.tangent);
        tangents.extend_from_slice(&[tangent.x, tangent.y, tangent.z, 1.0]);

        // KN5 的骨骼索引是 f32，`-1` 表示未绑定；Godot 需要固定 4 个 i32。
        let mut mapped = [0i32; 4];
        for (slot, (bone_index, weight)) in mapped.iter_mut().zip(vertex.bones()) {
            *slot = bone_index as i32;
            weights.push(weight);
        }
        bones.extend_from_slice(&mapped);
    }

    let mut arrays = empty_surface_arrays();
    set(
        &mut arrays,
        ArrayType::VERTEX,
        PackedVector3Array::from(positions),
    );
    set(
        &mut arrays,
        ArrayType::NORMAL,
        PackedVector3Array::from(normals),
    );
    set(
        &mut arrays,
        ArrayType::TANGENT,
        PackedFloat32Array::from(tangents),
    );
    set(
        &mut arrays,
        ArrayType::TEX_UV,
        PackedVector2Array::from(uvs.clone()),
    );
    if need_uv2 {
        set(
            &mut arrays,
            ArrayType::TEX_UV2,
            PackedVector2Array::from(uvs),
        );
    }
    if !mesh.bones.is_empty() {
        set(&mut arrays, ArrayType::BONES, PackedInt32Array::from(bones));
        set(
            &mut arrays,
            ArrayType::WEIGHTS,
            PackedFloat32Array::from(weights),
        );
    } else {
        godot_warn!(
            "skinned mesh '{}' has no bones; rendering it as a static surface",
            name
        );
    }
    set_indices(&mut arrays, &mesh.indices);

    // 蒙皮网格不生成 LOD：`generate_lods()` 对带骨骼的表面需要 bone transform
    // 才能正确重映射权重，这里给的是空数组，生成的 LOD1+ 会丢蒙皮。
    Some(surface_from_arrays(arrays, false))
}

/// dummy 节点 → 只带变换的 `Node3D`（挂点，例如 `WHEEL_LF`）。
pub fn dummy_instance(name: &str, transform: &Transform) -> Gd<Node3D> {
    let mut node = Node3D::new_alloc();
    node.set_transform(kn5_transform_to_godot(transform));
    node.set_name(&StringName::from(name));
    node
}

/// 静态网格节点 → 挂好网格与材质的 `MeshInstance3D`。
///
/// 返回 `None` 表示该节点不应实例化（几何数据为空）。
pub fn static_mesh_instance(
    name: &str,
    mesh: &Mesh,
    resources: &FileResources,
) -> Option<Gd<MeshInstance3D>> {
    let need_uv2 = resources.needs_uv2();
    let array_mesh = static_array_mesh(mesh, name, need_uv2)?;
    finish_instance(
        name,
        array_mesh,
        mesh.flags,
        mesh.material_index(),
        resources,
        mesh.lod_in,
        mesh.lod_out,
    )
}

/// 蒙皮网格节点 → 带 `BONES/WEIGHTS` 的 `MeshInstance3D`（无骨骼时退化为静态表面）。
pub fn skinned_mesh_instance(
    name: &str,
    mesh: &Arc<SkinnedMesh>,
    resources: &FileResources,
) -> Option<Gd<MeshInstance3D>> {
    let need_uv2 = resources.needs_uv2();
    let array_mesh = skinned_array_mesh(mesh, name, need_uv2)?;
    let mut instance = finish_instance(
        name,
        array_mesh,
        mesh.flags,
        mesh.material_index(),
        resources,
        mesh.lod_in,
        mesh.lod_out,
    )?;
    if !mesh.bones.is_empty() {
        attach_skeleton(&mut instance, mesh);
    }
    Some(instance)
}

/// 网格 + 材质 + 渲染标志 → 完成的 `MeshInstance3D`。
fn finish_instance(
    name: &str,
    mut array_mesh: Gd<ArrayMesh>,
    flags: MeshFlags,
    material_index: Option<usize>,
    resources: &FileResources,
    lod_in: f32,
    lod_out: f32,
) -> Option<Gd<MeshInstance3D>> {
    // 网格为空的节点在 `static_array_mesh` 里已被拒绝；这里只做挂载。
    let mut instance = MeshInstance3D::new_alloc();
    instance.set_name(&StringName::from(name));
    if let Some(index) = material_index {
        if resources.kn5().materials.get(index).is_some() {
            // 材质按 KN5 材质下标缓存：同一份模型里的网格共享一份材质。
            if let Some(material) = resources.material(index) {
                array_mesh.surface_set_material(0, &material);
            } else {
                godot_warn!("material {} could not be created for '{}'", index, name);
            }
        } else {
            godot_warn!(
                "material index {} is out of range (node '{}', {} materials)",
                index,
                name,
                resources.kn5().materials.len()
            );
        }
    }

    instance.set_mesh(&array_mesh);
    instance.set_visible(flags.is_visible);
    apply_detail_cull(&mut instance);
    // 树叶/草是 alpha scissor 薄片，投到 120 m 的 CSM 里会随相机移动产生
    // 阴影 acne / 边缘抖动；树本身也没有可靠的阴影深度。直接关掉它们的
    // 投影，只保留其他静态物体的阴影。`AI_LAP_*` 录视频时尤其明显。
    let foliage = material_index
        .and_then(|index| resources.kn5().materials.get(index))
        .is_some_and(|material| MaterialParams::from_material(material).foliage);
    instance.set_cast_shadows_setting(if foliage {
        ShadowCastingSetting::OFF
    } else {
        shadow_setting(flags.cast_shadows)
    });

    // 不要用 KN5 的 `lod_in`/`lod_out` 设置 `visibility_range`。
    //
    // AC 的这两个字段是“**这一级 LOD** 的可见距离范围”：超出 `lod_out` 时游戏
    // 会切换到下一级（更简的）LOD 模型继续显示。我们只加载主网格这一份几何，
    // 直接按 `lod_out` 裁掉就变成“整块网格凭空消失”——Daytona 看台的分层
    // （`gar_*_KSLAYER4` 的 `lod_out=400`）因此 400 m 外只剩上层结构、下半截
    // 消失，看上去就是观众席悬空。这两个字段保留解析（模型信息 / 未来真做
    // LOD 替换时用），但不参与渲染裁剪。
    let _ = (lod_in, lod_out);

    // AC 赛道 KN5 会把“干/湿”两套路面网格放在**完全相同的坐标**上（Daytona
    // 有 396 个 `_WET` 材质网格），由游戏按天气只渲染其中一套。我们以前两套全画，
    // 于是起跑线附近出现大面积 z-fighting 条纹/闪烁。给湿滑层打标记并默认隐藏，
    // 由天气视觉系统按湿度切换（见 `gdext/weather_visuals.gd`）。
    let wet_layer = material_index
        .and_then(|index| resources.kn5().materials.get(index))
        .is_some_and(|material| {
            let name = material.name.to_ascii_lowercase();
            name.contains("_wet") || name.ends_with("wet") || name.contains("wet_")
        });
    if wet_layer {
        instance.set_meta("vettura_wet_layer", &true.to_variant());
        // 湿层整体下移 3 mm：与干层不再共面，移动时的 z-fighting 消失；
        // 同时又保留几何——赛道边（路肩/缓冲区）往往只有湿层、没有干层
        // 替代，隐藏它们会让赛道边整圈消失、看起来悬空。3 mm 在正常视角
        // 下不可见，干燥时干层盖在上面，雨天湿层露出来。
        let mut position = instance.get_position();
        position.y -= 0.003;
        instance.set_position(position);
    }

    // 起跑/终点线的黑白格网格与路面完全共面（AABB 一模一样），深度测试会在这
    // 两套三角形之间来回翻转，表现为格子撕裂/缺角/闪烁。沿局部 Y 抬 4 mm：
    // 足够拉开深度差，又不至于让黑格与别层分离（实测 2 cm 会把黑格挡掉）。
    let start_finish = material_index
        .and_then(|index| resources.kn5().materials.get(index))
        .is_some_and(super::convert::is_start_finish_material);
    if start_finish {
        let mut position = instance.get_position();
        position.y += 0.004;
        instance.set_position(position);
    }

    Some(instance)
}

/// 细碎几何的视距裁剪（Godot 的 visibility range，也就是文档里的 HLOD 机制）。
///
/// 规则：按 AABB 对角长度算“投影到屏幕只剩 `px` 个像素”的距离
/// （`d = size · 514 / px`，由 720p、FOV 70°、`2·tan(35°) ≈ 1.4` 推出来的常数），
/// 到那个距离就直接不画。
///
/// **只裁“小东西”**：算出来的距离 ≤ [`DETAIL_CULL_MAX_M`] 才生效。反过来说，
/// 车身面板、看台、路面这些大块几何算出来是几百米到几公里，一律不裁 ——
/// 那种裁剪会在晴天下肉眼可见地“凭空少一块”。
///
/// 为什么用 visibility range 而不是 AC 的 `lod_out`：`lod_out` 是“切到下一级
/// LOD”，我们只加载了一份几何，按它裁会让整块网格消失（Daytona 看台悬空就是
/// 这么来的，见 `finish_instance` 末尾的注释）。这里的距离由几何尺寸推出，
/// 只在小到手屏幕投影不足几像素时才触发。
fn apply_detail_cull(instance: &mut MeshInstance3D) {
    let px = detail_cull_px();
    if px <= 0.0 {
        return;
    }
    let size = instance.get_aabb().size.length();
    if size <= 0.001 {
        return;
    }
    let end = size * 514.0 / px;
    if end > DETAIL_CULL_MAX_M {
        return;
    }
    instance.set_visibility_range_begin(0.0);
    instance.set_visibility_range_end(end.max(DETAIL_CULL_MIN_M));
    instance.set_visibility_range_fade_mode(VisibilityRangeFadeMode::DISABLED);
}

/// 细碎几何裁剪的“最小可见像素数”设置；`0` 表示关闭。
pub const DETAIL_CULL_SETTING: &str = "vettura/mesh_detail_cull_px";

/// 只裁投影距离落在这个范围内的物件（米）。上限保证大块几何不受影响。
const DETAIL_CULL_MAX_M: f32 = 200.0;
const DETAIL_CULL_MIN_M: f32 = 8.0;

fn detail_cull_px() -> f32 {
    let settings = ProjectSettings::singleton();
    if !settings.has_setting(DETAIL_CULL_SETTING) {
        return 0.0;
    }
    settings
        .get_setting(DETAIL_CULL_SETTING)
        .try_to::<f32>()
        .unwrap_or(0.0)
        .max(0.0)
}

/// 蒙皮网格：创建 `Skeleton3D` + `Skin`，并挂到该 `MeshInstance3D` 下。
///
/// AC 的蒙皮是 `顶点位置 × (bind矩阵 · 动画矩阵)`；把 bind 矩阵同时作为骨骼的
/// rest pose 和 Skin 的 bind pose，可以在动画为空时复现 AC 的姿态。
fn attach_skeleton(instance: &mut MeshInstance3D, mesh: &SkinnedMesh) {
    let mut skeleton = Skeleton3D::new_alloc();
    let mut skin = Skin::new_gd();
    for bone in &mesh.bones {
        let rest = kn5_transform_to_godot(&bone.transform);
        let index = skeleton.add_bone(&GString::from(bone.name.as_str()));
        skeleton.set_bone_rest(index, rest);
        skin.add_named_bind(&GString::from(bone.name.as_str()), rest);
    }

    instance.set_skin(&skin);

    let mut child = skeleton;
    child.set_name(&StringName::from("SKN"));
    instance.add_child(&child.upcast::<Node>());
    instance.set_skeleton_path(&NodePath::from("SKN"));
}

fn shadow_setting(
    cast_shadows: bool,
) -> godot::classes::geometry_instance_3d::ShadowCastingSetting {
    use godot::classes::geometry_instance_3d::ShadowCastingSetting;
    if cast_shadows {
        ShadowCastingSetting::ON
    } else {
        ShadowCastingSetting::OFF
    }
}

fn surface_from_arrays(arrays: Array<Variant>, allow_lods: bool) -> Gd<ArrayMesh> {
    let lod_mesh = if allow_lods && mesh_lod_enabled() && index_count(&arrays) >= LOD_MIN_INDICES {
        build_with_lods(&arrays)
    } else {
        None
    };
    if let Some(mesh) = lod_mesh {
        return mesh;
    }
    let mut array_mesh = ArrayMesh::new_gd();
    array_mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    array_mesh
}

/// LOD 门槛（索引数）。900 索引 = 300 三角形：再小本身就是低模，简化省不下
/// 顶点，却要付一次 meshopt 调用。
pub(crate) const LOD_MIN_INDICES: usize = 900;

/// GDScript 侧写入的运行时开关（`ProjectSettings` 的 `vettura/mesh_lod`）。
///
/// **为什么走 ProjectSettings 而不是进程内静态变量**：每个扩展各自链接一份
/// 这份胶水库，`static` 是各 dylib 独立的 —— 在 `ext/kn5` 的类里置位，`ext/sim`
/// 里的 `WorldBody` 读不到。`ProjectSettings` 属于引擎，所有扩展共享。
pub const MESH_LOD_SETTING: &str = "vettura/mesh_lod";

/// 是否为运行时构建的网格生成 LOD。
///
/// 判定顺序：`VETTURA_MESH_LOD`（开发 A/B，优先级最高）> `ProjectSettings`
/// 的 `vettura/mesh_lod`（玩家在设置 → 画面 → 几何细节里选）>
/// `VETTURA_FORCE_MOBILE` > 平台默认（移动端开、桌面关）。
///
/// 桌面默认关是因为 `generate_lods()` 是 CPU 端的 meshopt 简化，加载时按三角面
/// 数量一次性付清，而桌面几何量本来吃得下（纽北实测见 `docs/rendering.md` 3.7）。
pub(crate) fn mesh_lod_enabled() -> bool {
    match std::env::var("VETTURA_MESH_LOD").ok().as_deref() {
        Some("1") => return true,
        Some("0") => return false,
        _ => {}
    }
    let settings = ProjectSettings::singleton();
    if settings.has_setting(MESH_LOD_SETTING) {
        let value = settings.get_setting(MESH_LOD_SETTING);
        if let Ok(enabled) = value.try_to::<bool>() {
            return enabled;
        }
    }
    static PLATFORM_DEFAULT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PLATFORM_DEFAULT.get_or_init(|| {
        if std::env::var("VETTURA_FORCE_MOBILE").ok().as_deref() == Some("1") {
            return true;
        }
        Os::singleton().has_feature("mobile")
    })
}

fn index_count(arrays: &Array<Variant>) -> usize {
    arrays
        .get(ArrayType::INDEX.ord() as usize)
        .map(|value| value.to::<PackedInt32Array>().len())
        .unwrap_or(0)
}

/// 用 `ImporterMesh` 建一个带 LOD 链的 `ArrayMesh`。
///
/// 角度取 Godot 导入器的默认值（`25°` 合并、`60°` 拆分法线）：车漆/玻璃是
/// 光滑曲面，路缘和护墙是硬边，这一组默认值对两者都成立。
fn build_with_lods(arrays: &Array<Variant>) -> Option<Gd<ArrayMesh>> {
    let mut importer = ImporterMesh::new_gd();
    importer
        .add_surface_ex(PrimitiveType::TRIANGLES, arrays)
        .done();
    importer.generate_lods(25.0, 60.0, &Array::<Variant>::new());
    importer.get_mesh()
}

/// 只填 `Variant::nil()` 的 surface 数组；Godot 要求 13 个槽位都写。
pub fn empty_surface_arrays() -> Array<Variant> {
    let mut arrays = Array::new();
    for _ in 0..ARRAY_TYPE_COUNT {
        arrays.push(&Variant::nil());
    }
    arrays
}

/// 写入一个 surface 槽位（`Mesh::ArrayType` 的槽位顺序）。
pub fn set<T: godot::meta::ToGodot>(arrays: &mut Array<Variant>, slot: ArrayType, value: T) {
    arrays.set(slot.ord() as usize, &value.to_variant());
}

fn set_indices(arrays: &mut Array<Variant>, indices: &[u16]) {
    // KN5 原始绕序与 Godot 的正面方向相反。实测症状：从车外看到的是内壁
    // （车身发黑，内饰碳纤维），从驾驶位看穿车身、赞助商文字呈镜像。
    // 交换每个三角形后两个索引把正面翻回外侧；法线仍按 KN5 原值（朝外），
    // 光照不受影响。静态与蒙皮网格都经过这里，单点修复。
    let mut converted: Vec<i32> = Vec::with_capacity(indices.len());
    let (triangles, remainder) = indices.as_chunks::<3>();
    for tri in triangles {
        converted.push(tri[0] as i32);
        converted.push(tri[2] as i32);
        converted.push(tri[1] as i32);
    }
    for &index in remainder {
        converted.push(index as i32);
    }
    arrays.set(
        ArrayType::INDEX.ord() as usize,
        &PackedInt32Array::from(converted).to_variant(),
    );
}

/// KN5 顶点分量（位置/法线/切线）→ Godot 空间。
///
/// 顶点按 AC 帧存放，这里乘与节点变换同一个轴镜像 `S`；转发给
/// [`super::convert::ac_to_godot_point`]，与物理侧的点转换共用一处定义。
fn vertex_vec3(value: [f32; 3]) -> Vector3 {
    super::convert::ac_to_godot_point(value[0], value[1], value[2])
}

/// 按节点名生成 `ArrayMesh`（`Kn5File.build_array_mesh` 用）。
///
/// KN5 里同一个名字可能对应多个节点（dummy 父节点 + 同名网格子节点很常见），
/// 所以遍历整棵树、优先取第一个网格节点。
pub fn array_mesh_for(kn5: &Kn5, node_name: &str) -> Option<Gd<ArrayMesh>> {
    let mut found: Option<&Kn5Node> = None;
    kn5.walk(|node, _| {
        if node.name.eq_ignore_ascii_case(node_name) && !node.is_dummy() {
            found.get_or_insert(node);
        }
    });

    let Some(node) = found else {
        godot_warn!("KN5 mesh node '{}' not found", node_name);
        return None;
    };

    match &node.kind {
        NodeKind::Mesh(mesh) => static_array_mesh(mesh, &node.name, true),
        NodeKind::SkinnedMesh(mesh) => skinned_array_mesh(mesh, &node.name, true),
        NodeKind::Dummy { .. } => None,
    }
}
