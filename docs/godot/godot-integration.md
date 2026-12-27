# Godot 集成

## 版本

- Godot 4.8 stable（工程 `project.godot` 的 `config/features` 为 `"4.8"`）
- `godot` crate 0.5.5，feature `api-4-7`（crate 尚未提供 `api-4-8`；GDExtension
  ABI 向后兼容，`api-4-7` 编出来的扩展在 4.8 运行时正常加载，启动日志会打印
  `API v4.7 … runtime v4.8`，这是预期的）
- `godot` crate 额外启用 `register-docs`，用于把 Rust 文档注释发布到 Godot 编辑器
- Rust 扩展产物：4 个 `libvettura_ext_*.dylib`（macOS），各由一个 `.gdextension` 加载；
  FMOD 音频另由 `addons/fmod/` 的 GDExtension 插件提供，不计入 Rust 扩展
- `.gdextension` 的 `compatibility_minimum` 保持 `"4.7"`：它声明的是**最低**支持版本，
  扩展没有用 4.8 的新 API，写 4.7 反而能让 4.7 用户继续加载

## 构建

没有 cargo workspace：每个 crate 是独立工程，kn5 / sim / render / controls 各出一个
Rust 扩展，扩展之间零依赖；FMOD 音频改由 `addons/fmod/` 插件 + GDScript `FmodAudio` 负责。

```bash
python3 scripts/build.py host            # 构建 4 个 Rust 扩展 -> target/debug/libvettura_ext_*.dylib
```

产物：

```
target/debug/libvettura_ext_kn5.dylib     # Kn5File / Kn5SceneBuilder
target/debug/libvettura_ext_sim.dylib     # AcCar / VehicleBody / WorldBody / VetturaLogger
target/debug/libvettura_ext_render.dylib  # AcVisualCompat
target/debug/libvettura_ext_controls.dylib # ControlHub
```

每个 Rust 扩展一个描述文件：`ext/kn5/vettura_kn5.gdextension`、
`ext/sim/vettura_sim.gdextension`、`ext/render/vettura_render.gdextension`、
`ext/controls/vettura_controls.gdextension`。格式一致（库名不同）：

```ini
[configuration]
entry_symbol = "gdext_rust_init"
compatibility_minimum = "4.7"
reloadable = true

[libraries]
macos = "res://target/debug/libvettura_ext_kn5.dylib"
linux.x86_64 = "res://target/debug/libvettura_ext_kn5.so"
windows.x86_64 = "res://target/debug/vettura_ext_kn5.dll"
```

`.gdextension` 里的路径相对本工程根目录解析，所以 `res://target/...` 直接可用；
Godot 4.3 起 macOS 平台按架构细分 feature tag（`macos` / `macos.arm64` /
`macos.x86_64`），所以几种写法都列了出来。`target/` 里有 `.gdignore`，Godot 的
资源系统会整目录跳过，不会去导入构建产物。

## 主项目接入（已就位）

Rust 代码已经在工程里，不需要额外链接步骤：

```bash
python3 scripts/build.py host
godot --headless --path . res://probes/baseline.tscn
```

`baseline.tscn` 是主项目接入冒烟：加载 Daytona `roadcourse`，从
`cim_2008_ferrari` 生成真实规格车辆，全油门 20 秒，输出
`[baseline] ... PASS` 并以退出码 `0` 结束。失败会 `push_error` + `quit(1)`。

> `.godot/extension_list.cfg` 记录已加载的扩展，Rust 扩展应包含 4 行：
> `res://ext/kn5/vettura_kn5.gdextension`、`res://ext/sim/vettura_sim.gdextension`、
> `res://ext/render/vettura_render.gdextension`、`res://ext/controls/vettura_controls.gdextension`。
> FMOD 由 `addons/fmod/plugin.cfg` 作为编辑器插件启用，不写入这 4 行。
>
> **新增/移动 `.gdextension` 后必须让编辑器重扫一次**（打开工程，或
> `godot --headless --path . --editor --quit`）。清单没更新时 headless 运行不会加
> 载新扩展，表现是"类不存在"（例如 `ControlHub` 缺失 → `InputHub` 降级 → 车不动），
> 而 cargo 侧一切正常——这是最容易误判成代码问题的一种。

## 编辑器代码提示与文档

各扩展的 `Cargo.toml` 都为 `godot` crate 启用了 `register-docs`：

```toml
godot = { version = "0.5.5", features = ["api-4-7", "register-docs"] }
```

这样 Rust 的 `///` 文档注释会被编译进扩展，并注册进 Godot 的文档系统。在 Godot
编辑器里写 GDScript 时：

- `Kn5File`、`AcCar`、`VehicleBody` 都会出现在自动补全中；
- 方法、函数参数、返回类型来自 `#[func]` 签名；
- 悬停说明、F1 搜索文档、信号/成员面板会显示 Rust 文档注释内容。

### 写法约定

- 类级文档写在 `#[derive(GodotClass)]` 结构体上；
- 方法文档写在 `#[func]` 上方的 `///`；
- 第一段尽量简短，Godot 会用第一段作为 brief；
- 使用 Markdown 列表/代码块即可，转换由 `godot` crate 完成；
- 未加文档注释的 `#[func]` 仍会出现在补全里，只是没有描述。

示例：

```rust
/// KN5 模型资源。
///
/// 把 Assetto Corsa 的 `.kn5` 容器解析后暴露给 Godot。
#[godot_api]
impl Kn5File {
    /// 加载一个 `.kn5` 文件；成功返回 `true`。
    #[func]
    pub fn load(&mut self, path: GString) -> bool {
        // ...
    }
}
```

### 更新提示内容

修改 Rust 文档注释后必须重新编译扩展，然后让 Godot 重新加载：

```bash
python3 scripts/build.py host
```

如果编辑器没有立即刷新脚本补全，可以重启 Godot，或用：

```bash
godot --headless --path .. --editor --quit
```

### 注意事项

- `register-docs` 需要 Godot ≥ 4.3，当前工程是 4.8，满足要求；
- 文档字符串会嵌入所有 profile（包括 `--release`）；
- 如果不想在发布包里附带说明文本，可以在发布构建中关闭 `register-docs`；
- 只有注册到 Godot 的 `#[func]` / `#[signal]` / `#[var]` 会显示；普通 Rust
  私有函数不会出现在 Godot 补全中。

## 当前类

### `Kn5File`（Resource）

```gdscript
var kn5 := Kn5File.new()
if kn5.load("res://cars/my_car.kn5"):
    print(kn5.node_count(), " nodes, ", kn5.mesh_count(), " meshes")
    print(kn5.triangle_count(), " tris, ", kn5.texture_count(), " textures")

    var root: Node3D = kn5.instantiate(self)
    print(root.get_node("WHEEL_LF").position)

    # 只要一张网格 / 一个材质时，可以单独生成
    var mesh: ArrayMesh = kn5.build_array_mesh("F2008_BODY_SF")
    var material: Material = kn5.build_material(0)
    print(kn5.dummy_position("SUSP_LF"))
```

`instantiate(parent)` 会把整棵 KN5 树搬到 `parent` 下：

- dummy 节点 → `Node3D`，保留原名字（`WHEEL_LF`、`SUSP_LF`…）；
- 网格节点 → `MeshInstance3D` + `ArrayMesh` + `StandardMaterial3D`；
- KN5 里标记为不可见的节点及其子树默认跳过；`instantiate_with_options()` 可以
  保留它们（`visible = false`），Physics 层仍可用 `find_child()` 找挂点；
- 部分车模同时带 `WINDOWS`（车外玻璃）和 `WIND_IN`（车内挡风玻璃覆盖层），
  后者常与前者几何完全重复。过去两层半透明 + 折射叠加会在座舱视角产生双影，
  构建期检测到同名/同几何的 `WIND_IN` 会直接跳过（992 GT3 R 实测）；
- KN5 的多级 LOD 是独立节点（`*_lodHI*`/`*_lodLOW*`、`*_LOW`）。我们没有
  运行时 LOD 替换，会保留主 LOD（`lod_in == 0`）并跳过 AABB 重合的低 LOD；
  否则同一位置两份几何 z-fighting，赛道边旗帜/帐篷会闪烁或看起来“悬空”；
- 树叶/草（`ksTree`/`ksGrass`/`ksFlags`）不投 CSM 阴影，并把 alpha scissor
  阈值抬到至少 0.4：alpha 薄片在 MetalFX Temporal 下投 120 m 阴影会持续抖动；
- 兄弟重名时追加 `_2`、`_3` 后缀，避免 `get_node()` 歧义。

### `AcCar`（Resource）

```gdscript
var car := AcCar.new()
if car.open("res://cars/my_car"):
    print(car.display_name(), " ", car.total_mass(), " kg")
    print(car.data_file_count(), " data files")
    print(car.model_path())          # lods.ini → 最大 .kn5
    var root: Node3D = car.instantiate(self)
```

`instantiate()` 会先解析主模型 `.kn5`（规则见 `docs/kn5/kn5-format-spec.md`）再走
`Kn5File` 的同一条实例化路径。

### `FmodAudio`（GDScript 节点，`addons/fmod` 插件）

FMOD 不再是 Rust `ext/*` 扩展类。生成的 `addons/fmod`（由 `scripts/prepare_fmod_addon.py` 从官方 2.03.16 SDK 构建）提供 `FmodServer` / `FmodEvent` 原生插件，
`game/audio/fmod_audio.gd` 的 `FmodAudio` 负责加载 bank、事件实例生命周期、车辆参数、
3D/遮挡与音量；`game/audio/sound_config.gd` 解析车模 `sounds.ini` / `engine*.ini`。

```gdscript
var audio := FmodAudio.new()
add_child(audio)
if audio.start(96):
    var car := AcCar.new()
    car.open("res://cars/my_car")
    audio.use_bundled_master_bank()       # common.strings.bank 先于 common.bank 加载
    audio.load_car_path(car.car_root(), car)
    audio.set_view(true)                  # 座舱 = _int 事件
    audio.set_vehicle_state({
        "rpm": car.engine_rpm(), "throttle": throttle, "gear": car.gear(),
    })
    audio.set_spatial($Car.global_transform, $Camera3D.global_transform, 1.0)
```

- `start(max_channels)` 在插件就绪时启动并起播常驻事件；`use_bundled_master_bank()` /
  `set_master_bank(path)` 加载总线 bank；`load_car_path(root, ac_car)` 定位并加载车 bank；
- `set_view(cockpit)` 切座舱/车外事件；`set_vehicle_state(state: Dictionary)` 每帧喂转速、
  油门、档位、滑动、增压等；`set_spatial(car, listener, distance_scale)` 与
  `set_occlusion(0..1)` 控制空间化与直达声衰减；
- `set_redline_rpm(rpm)`、`set_volume(group, 0..1)`（`master` / `engine` / `tyres` /
  `effects`）、`set_paused(bool)`、`start_event` / `stop_event` / `trigger_event`；
- `stop()` 卸载换车；`event_names()` / `event_count()` / `soundbank_path()` / `last_error()` /
  `summary()` 用于诊断。

播放、录制与 Audio Bus 接线详见 [audio-integration.md](../audio/audio-integration.md)。
`FmodServer` 不存在或启动失败时驱动层只做 warning/降级，不阻塞车辆与赛道加载；
Android 17 真机的启动问题与 16 KiB 页对齐限制也记录在该文档和 `CHANGELOG.md`。

### `VehicleBody`（Node3D）

```gdscript
extends Node3D

func _ready():
    var car := AcCar.new()
    car.open("res://mods/F1 2008 by Cimmerian_Iter/assettocorsa/content/cars/cim_2008_ferrari")
    $VehicleBody.setup_from_car(car)

func _physics_process(_delta):
    $VehicleBody.set_controls(
        Input.get_action_strength("throttle"),
        Input.get_action_strength("brake"),
        Input.get_axis("steer_right", "steer_left"),
        Input.is_action_pressed("handbrake"),
        Input.is_action_pressed("drs"),
        Input.is_action_pressed("abs"),
        Input.is_action_pressed("tc")
    )
    print($VehicleBody.speed_kmh(), $VehicleBody.gear())
```

- `setup_default()` 仍是 `SimpleBackend`，只用于验证固定步长链路；
- `setup_from_car(car)` / `setup_from_car_folder(path)` 用 Jolt 真实车辆（平地）；
- `set_controls(throttle, brake, steering, handbrake, drs, abs, tc)`；换挡默认自动；
- 读取：`speed_mps` / `speed_kmh` / `forward_speed_mps` / `gear` / `engine_rpm` /
  `wheel_contact(index)` / `wheel_spin(index)` / `wheel_load(index)` /
  `max_wheel_slip_angle()`（弧度，声效打滑层） / `max_wheel_slip_ratio()`；
- `bind_wheels(root)` 按 `WHEEL_LF/RF/LR/RR` 绑 dummy，车轮转向与滚动由快照驱动。

### `WorldBody`（Node3D）

```gdscript
var world := WorldBody.new()
add_child(world)
world.load_track("res://mods/daytona_2017", "roadcourse")
var car: VehicleBody = world.spawn_vehicle_from_path(
    "res://mods/F1 2008 by Cimmerian_Iter/assettocorsa/content/cars/cim_2008_ferrari"
)
```

`WorldBody` 拥有 Jolt `World` 和 `TrackModule`，在自己的 `_physics_process` 里统一
步进，然后把 `VehicleSnapshot` 推回每个 `VehicleBody`；子节点因此**不要**再自带
`Simulation`。赛道视觉默认用碰撞体三角网生成一张低模 `MeshInstance3D`，可用
`world.set_track_mesh_visible(false)` 关掉。圈速：`lap_time_s()` / `last_lap_s()` /
`best_lap_s()` / `laps()` / `sector_count()` / `current_sector()` /
`sector_times_s()` / `reset_lap_timer()`。

### `ControlHub`（RefCounted）

`ext/controls` 暴露的唯一类，是 GDScript 与 `vettura-controls` 之间的输入/反馈桥：
`load_profiles(text, origin)` 载入设备 profile TOML，`attach_device` / `detach_device`
管理设备，`push_sample(id, axes, buttons, tick)` 收原始采样，每物理帧调
`step(dt)` 产出规范化 `ControlFrame` 字典（含换挡边沿与 deadman）；
`compose_feedback(...)` 合成七轨触觉与受扭矩预算约束的力反馈字典交 GDScript 执行。
完整契约见 [`../plans/controls-interface.md`](../plans/controls-interface.md)。

## KN5 → 场景的实现要点

1. **网格转换**
   - `NodeKind::Mesh` → 单 surface `ArrayMesh`（`VERTEX/NORMAL/TANGENT/TEX_UV/INDEX`）；
   - `NodeKind::SkinnedMesh` → 额外写入 `BONES/WEIGHTS`，并创建 `Skeleton3D` +
     `Skin`（bind 矩阵同时作为骨骼 rest pose 与 Skin bind pose）；
   - 切线写成 Godot 约定的 4 float（`xyz` + 副切线符号，取 `+1.0`）；
   - 索引 `u16` → `PackedInt32Array`。

2. **坐标**
   - 轴镜像 `S`（`(x,y,z) → (-x,y,-z)`）分两半做：节点局部变换做 `S·M·S`
     （`kn5::convert::kn5_transform_to_godot`），顶点分量（位置/法线/切线）
     乘 `S`（`mesh.rs` 的 `vertex_vec3`）；链式复合后整体是 `S·T·v`，网格与
     物理 dummy 挂点走同一条转换，位置严格一致；
   - `S` 行列式 `+1`（绕 Y 转 180°），轴镜像不影响三角形绕序与手性。KN5 原始
     绕序与 Godot 正面相反（D3D 顺时针 vs GL 逆时针），在 `set_indices` 里统一
     翻转；这与 Content Manager 的做法不同（它只镜像 X，用 `ToIndicesFixX()`
     倒转绕序）。

3. **贴图**
   - 内嵌 DDS 原样交给 `Image::load_dds_from_buffer`；解码结果按贴图名缓存；
   - **KN5 导出器的 DDS 头千奇百怪**，Godot 会整张贴图拒绝。修复链按顺序试
     （`godot/kn5/src/texture.rs`，每一级都拿 Daytona/F1 2008 真实贴图验过）：
     0. 修自相矛盾的头（flags 没声明 PITCH/LINEARSIZE、值却非零 —— Daytona
        274 张里 42 张，看台/人群因此全黑）；
     1. 原样加载（完整链的保留压缩格式与原有 mip，省显存）；
     2. 失败则把头改成“只有基础层”（`strip_mip_levels`，payload 原样留着：
        Godot 对 mipcount=1 的输入只按基础层算账）；
     3. 再失败则把 payload 截到基础层大小；
     4. 再失败则截到“头部声明级数”刚好容纳的大小（救声明 5 级却塞了接近 12 级
        数据的那类贴图）；
   - 退化路径会解压成 RGBA8 并让 Godot 重新生成 mip，法线类贴图开启
     `renormalize`；贴图名写进 Godot 材质名，出问题一眼定位；
   - **PNG/JPEG 直接检测**（文件头 `\x89PNG` / `\xff\xd8`）交给 Godot 的
     `load_png/jpg_from_buffer`——新 mod 的 KN5 直接嵌 PNG；
   - **Rust 块解码兜底**（`vettura_kn5::decode_base_rgba`）：Godot 的 DDS 加载
     对非 4 倍数宽度等头无论怎么修都拒绝，此时在 Rust 里把 BC1/2/3/4/5 与
     未压缩的 base level 直接解成 RGBA8（`Image::create_from_data`），BC7 暂
     不支持。这是覆盖任意 mod 的最后一道防线；
   - **albedo 下限 0.35**：新 mod 常写 `ksDiffuse=0.1` 级别（AC 里靠 detail 层
     提亮），别让路面黑成一片。
   - **显存与平台**：修复链的 RGBA8 贴图按平台重压缩（桌面 S3TC / 移动 ETC2）；
     移动端超过 1024 边的贴图等比降采样，桌面保持原尺寸。原样加载成功的 DDS
     保留原压缩格式。
   - **静态网格合并**（`godot/kn5/src/merge.rs`）：加载完赛道视觉模型后按
     「材质 + 200 m 空间块」合并 `MeshInstance3D`，Daytona 从 2008 个网格压到
     773 个批次（draw call 高速时约减半），同时保留空间剔除。湿路面层/蒙皮/
     半透明/隐藏节点不合并。
   - **不要用 `lod_in`/`lod_out` 裁可见距离**：它们是“**这一级 LOD** 的可见
     范围”，超出时 AC 会切换到下一级 LOD 模型；我们只加载主网格一份几何，
     按 `lod_out` 裁掉就是整块网格消失——Daytona 看台分层 `gar_*_KSLAYER4`
     的 `lod_out=400` 会让 400 m 外观众席下半截消失、看起来悬空。字段保留
     解析，但不参与渲染裁剪。
   - **按平台画质**：主游戏由 `RenderQuality` 按后端与低端判定设抗锯齿——桌面
     MSAA 4x，移动端中高端 2x MSAA + 关 FXAA、低端关 MSAA 只留 FXAA（见
     [`rendering-pipeline-overview.md`](../rendering/rendering-pipeline-overview.md) §3.1）；
     各向异性桌面 8x、移动端 4x。`probes/weather_visuals.gd` 是旧探针口径
     （桌面 4x / 移动端关 MSAA + 4x 各向异性），不代表主游戏。
   - **跨文件贴图去重**（`godot/kn5/src/cache.rs`）：按内容哈希共享
     `ImageTexture`，赛道模组把同一张图嵌进多个 KN5 时只解一次（Nürburgring
     310 张里 60 张命中，加载时间减半）。去重表持有强引用，必须在
     `on_stage_deinit` 里清空——否则退出时在已销毁的引擎上析构 `Gd` 会崩。
   - **尺寸上限**：`VETTURA_MAX_TEXTURE`（未设 = 桌面不限，移动端 1024）。
     `Image.resize` 对压缩图像无效，必须先 `decompress` 再缩放、再按平台重压。
   - **法线贴图桌面不重压**：BC3 会量化法线方向，桌面上保留 RGBA8。

4. **材质**：`ksDiffuse/ksAmbient/ksSpecular/ksSpecularEXP/ksEmissive/ksAlphaRef`、
   `txDiffuse/txNormal/txMaps/txDetail/txNormalDetail` 与
   `BlendMode/DepthMode/isAdditive` 映射到 `StandardMaterial3D`，语义参考
    Content Manager 的 `Kn5MaterialDark*`。踩过的坑都在 `godot/kn5/src/material.rs` 的注释里，
   要点：
   - **车漆的红色来自 `txDetail`**：AC 的 `txDiffuse` 对车漆材质常常是一张灰色
     底图（`f2008_top_2_diffuse.dds`），涂装色在 `txDetail`
     （`f2008_top_2.dds`，均值 (0.45, 0.096, 0.094)），shader 按
     `uv * detailUVMultiplier` 乘回去。映射为 Godot 的 detail(MULTIPLY) +
     `uv2_scale` + 网格补一份 `TEX_UV2`（只在真有 detail 材质时生成）；
   - **`BlendMode::AlphaBlend` 不等于“表面要半透明”**：KN5 的 diffuse 贴图
     alpha 常常是别的东西（Daytona 看台那栋楼 alpha 均值 0.37，接上 ALPHA 混合
     会变成一层黑纱）。代表“整体透明”的是 `ksOpacity` / `alpha`；
   - **`isAdditive == 1` 不是“整面叠加”**：AC 只在镜面通道做叠加，映射成
     `BlendMode::ADD` 会让沥青看台、碳纤维这类深色 albedo 变黑并互相闪烁；
     `isAdditive == 2`（且不是 `ksTyres`）才是车漆 → 清漆层，但清漆强度要压到
     0.35，否则环境反射把红车漆刷成白车；
   - `ksPerPixelReflection`（护栏玻璃、看台墙面、水面、车手玻璃）在 AC 里靠
     环境反射发亮，映射成 metal + 低 roughness。

   终点线（`startfinishline` → `sfline.dds`）需要两个特判：它的网格与路面**完全
   共面**（AABB 相同），`godot/kn5/src/mesh.rs` 沿局部 Y 微抬 4 mm（2 cm 过大，会
   把黑格挡掉）；它的 `ksDiffuse = 0.3` 在 AC 的 `ksMultilayer` shader 里是多层
   混合权重而不是 albedo 系数，`convert.rs` 对该材质固定 albedo = 1.0，否则白格
   变灰、黑格被偏蓝环境光染成深蓝。`is_start_finish_material()` 按材质名匹配
   `startfinish`/`sfline`/`finishline`/`startline`，其它赛道需要时在此扩关键词。

5. **模型节点**：见上面 `instantiate()`；dummy 名保留，物理层可以按名字挂载。

6. **环境光/天空**：`project.godot` 用 `environment/defaults/default_environment`
   指向 `game_environment.tres`（完整天空渐变 + 太阳盘 + 恒定色环境光）。没有它，
   `main.tscn`（只有一盏日光）太阳照不到的地方全是死黑——看台内壁、车身底面、
   马路阴影，天空也只是默认深灰。两个 Godot 4.7 的坑（踩过别再踩）：
   - 运行时用代码建的 `AMBIENT_SOURCE_SKY` 环境实测不产生任何环境光，只有显式
     颜色照得亮，所以环境光用 `AMBIENT_SOURCE_COLOR`；
   - `.tres` 里 `Environment.sky` 必须是 `Sky` 资源，再由 `Sky.sky_material` 指向
     `ProceduralSkyMaterial`；直接把材质赋给 `sky`（Godot 3 写法）会得到 null 天空。
     `sun_disc_intensity` / `fog_color` 这类 3.x/早期 4.x 属性在 4.7 不存在，分别
     用 `energy_multiplier` / `fog_light_color`。

7. **天气视觉系统**（`probes/weather_visuals.gd` + `.tscn`）：把 `vettura-track` 的
   `Weather` 物理参数映射成画面——晴/阴天色与太阳强度、雾、`GPUParticles3D` 雨丝
   （跟随相机）、以及**干湿路面层切换**。最后一点也是“赛道起点地面闪烁”的根因：
   AC 赛道 KN5 把干/湿两套路面放在**完全相同的坐标**上（Daytona 有 396 个
   `_WET` 网格），以前两套全画 → 终点线前方路面在移动时剧烈闪烁（z-fighting）。
   现在 `godot/kn5/src/mesh.rs` 给湿滑层打 `vettura_wet_layer` 元数据并**整体下移
   3 mm**：不与干层共面（闪烁消除），又保留几何（赛道边/路肩往往只有湿层，隐藏
   会让赛道边整圈消失、车看起来悬空）。曾试过 AABB 量化配对（命中率仅 5%）和
   全部隐藏两种方案，前者无效、后者导致赛道边消失，均废弃。3 mm 在正常视角下
   不可见；干燥时干层盖在上面，湿天湿层露出来。`WorldBody.get_weather()` /
   `set_weather()` 让物理与视觉可以双向同步（`WeatherVisuals.sync_from_world()`）。
   太阳另加 `shadow_normal_bias = 0.08` 消除共面路面的自阴影条纹（acne）。
   `ai_lap.gd` 在窗口模式自动挂该节点；`AI_LAP_WEATHER=clear|overcast|rain|fog|night`
   可直接切换预设。

### 待接

- `ResourceFormatLoader`：让 `.kn5` 能像普通场景资源那样拖进编辑器；
- 按材质合并 surface，降低 draw call；
- 贴图内存策略（现在退化路径会解压成未压缩 RGBA8）；
- AC 专有 shader（树、草、玻璃、发光贴花）与 `layer` 语义；
- 皮肤（skin）系统：AC 的涂装是按 skin 换 `txDiffuse` 的贴图，现在只用 KN5
  内嵌的那一套。

## Mod 自动发现（`ModLibrary`）

游戏统一的 mod 入口是 `mods/`。autoload `game/mod_library.gd` 启动时递归扫描：

1. `ModRoots.mods_dir()`（玩家自选的模组根目录，Android 共享存储；桌面也可自选）
2. `res://mods`（开发期工程内目录）
3. `user://mods`（自动创建；Android 上是应用私有目录，放不了大车模）
4. 桌面导出版可执行文件旁的 `mods/`

移动端的根目录由 autoload `game/mod_roots.gd` 管理：`game/mod_root_picker.tscn`
只有一个主按钮，点它会调 `DisplayServer.file_dialog_show(OPEN_DIR)` 拉起**系统**
选择器（Android = SAF 的「选择文件夹」，桌面 = 原生对话框），选一个**空文件夹**
后游戏在其中创建 `mods/`，路径存 `user://settings.cfg` 的 `[mods] root`；
`root_changed` 一发，`ModLibrary` 立即重建索引。SAF 回的是
`content://.../tree/primary%3Avettura`，`ModRoots.resolve_selected_path()` 负责
映射回真实路径（`primary:` → 内部存储，`downloads:` → `Download/`，`home:` →
`Documents/`，`1A2B-3C4D:` → SD 卡；没有卷标的第三方 provider 明确拒绝）。Android 11+ 直读共享存储需要「所有文件访问」
（`MANAGE_EXTERNAL_STORAGE`），面板上带授权入口与从系统设置返回后的自动复查。
结果不用 Callable 回传，而是 autoload 上的 `root_pick_finished` 信号——选择器
开着时面板可能已经被关掉，信号没有监听者也不会打到已释放的节点。

目录识别到 mod 根后停止下钻，因此 `某车包/assettocorsa/content/cars/xxx` 这种
包结构也能找到；`skins`、`textures`、`sfx`、`ui`、`data` 等子目录不会当成新 mod。

自动分类：

| 类型 | 判定 |
| --- | --- |
| `car` | `data.acd` 或 `data/car.ini`，且目录里有 `.kn5` |
| `track` | `models.ini` / `models_<layout>.ini`（WorldBody 加载前提；布局名从文件名读取） |
| `garage` | 有 `.kn5`，但不是车辆/赛道（大厅展示场景） |

赛道条目的 `layouts` 会列出每个 `models_<layout>.ini`；`default_layout` 优先
`roadcourse` / `nordschleife` 等常见比赛布局。布局自己的预览与元信息从
`ui/<layout>/preview.png`、`ui/<layout>/ui_track.json` 读取，AI 线 / 维修区
则查 `<layout>/ai/*.ai`（Daytona、Nürburgring 都是这种结构）。

GDScript 侧用法：

```gdscript
ModLibrary.ensure_scanned()
for entry in ModLibrary.cars():
	print(entry.display_name, " -> ", entry.path)
for entry in ModLibrary.visual_scenes():   # track + garage
	print(entry.kind_label(), " ", entry.display_name)
print(ModLibrary.counts())                 # {car, track, garage}
```

车模库、车库模组选择器和大厅都复用这份索引；「导入」写入
`<模组根目录>/mods/imported_cars/`（没有根目录时退回 `user://mods/imported_cars/`），
随后 `ModLibrary.rescan()` 即可立即出现。
`ModLibrary` 只读元信息（名称/预览图路径），不解析 KN5；实际加载仍由
`Kn5SceneBuilder` / `AcCar` 按选择执行。

## 国际化（i18n）

目前支持 **简体中文（`zh_CN`）/ English（`en`）**。autoload `I18n`
（`game/i18n/i18n.gd`）用代码内字典向 `TranslationServer` 注册翻译：

- **中文原文就是 key**：静态 `.tscn` 的 `text` 不需要改成 `UI_KEY`，Godot
  Control 的 `auto_translate` 默认开启，英文 locale 下自动显示英文；
- 动态文本（名字/数字、对话框、`ItemList` / `OptionButton` 条目）必须写
  `I18n.t("中文模板", [参数])`；
- 语言设置存 `user://settings.cfg` 的 `[ui] language`：空 = 跟随系统，
  也可显式 `zh_CN` / `en`；设置 →「界面」→「语言」可切换；
- 新增可见文案时必须同步补 `I18n.EN` 的英文映射；纯日志/调试文本不用翻。

`game/i18n_smoke.tscn` 会在中英之间来回切换，断言动态/自动翻译和所有映射的
注册完整性，不依赖 `mods/`。

## 冒烟测试

分几个层次：

1. **模型管线**：`probes/kn5_probe.tscn` + `kn5_probe.gd` 用 `mods/` 下的真实
   F1 2008 mod 把三台车实例化进场景，打印节点/网格/材质/挂点统计：

   ```bash
   godot --headless --path /path/to/godot/project \
       res://probes/kn5_probe.tscn
   ```

   期望输出（示例）：`mesh instances = 125 surfaces = 125`、
   `materials = 125 with albedo = 125 with normal = 121`、
   `WHEEL_LF -> (-0.70, 0.30, -1.53)`。

2. **主项目接入**：`probes/baseline.tscn` 加载真实赛道 + 真实车，全油门 20 秒，
   打印 `[baseline] ... PASS` 并以退出码 `0` 结束。见到 `[baseline] PASS`
   就说明 `.gdextension` 的 `res://target/...` 路径、`WorldBody` / `VehicleBody`、
   `AcCar → VehicleSpec`、Jolt step、轮子绑定这条链路都是通的。

3. **游戏大厅**：`game/lobby_smoke.tscn` 加载默认车库（`mods/ltk_csr_garage`）
   与默认车，验证车库/车辆模型、环绕相机、设置弹窗和车库模组选择器都能打开，
   并断言 `ModLibrary` 至少发现一辆车与一个可展示场景；打印 `[lobby-smoke] PASS`，
   本地没有 `mods/` 时输出 SKIP 并退出 0。

4. **ModLibrary**：`game/mod_library_smoke.tscn` 在 `user://mods` 下造合成目录，
   验证递归发现与车辆/赛道/车库分类、清理后索引同步，不需要真实资产。

5. **模组根目录**：`game/mod_roots_smoke.tscn` 用 `user://` 临时目录验证
   「不存在 / 是文件 / 非空目录」三种拒绝路径、空目录建 `mods/`、写入探针、
   `[mods] root` 持久化、清除后索引同步，以及系统选择器返回值的映射
   （SAF 的 `primary:` / SD 卡卷标 tree URI、`file://`、绝对路径、下载 provider
   被拒绝）与面板能实例化；不依赖真实资产与真机。

6. **i18n**：`game/i18n_smoke.tscn` 验证中文 key、英文翻译、运行时切换与映射
   完整性（不依赖资产）。

7. **驾驶页**：`game/drive_smoke.tscn` 用真实赛道 + 真实车验证
   `WorldBody` 加载、车辆/AI 对手生成、GT7 HUD 状态、发车倒计时、重置与暂停
   设置，并实际踩 1.5 秒油门确认车会移动；本地没有 `mods/` 时 SKIP。HUD 由
   `HudManager` 按 `[ui] hud_style` 选择风格（构建期 `--hud` 筛可用集合），
   模块与数据来源见 [`game/hud/README.md`](../../game/hud/README.md)。

8. **日志链路**：`game/log_smoke.tscn` 验证 `VetturaLogger` GDScript API
   （ring/recent/dump/reload/set_level/dump_to_file），打印 `[log-smoke] PASS`；
   `LOG_SMOKE_PANIC=1` 前缀触发一次真实 Rust panic，之后 `last-crash.log`
   应包含 panic 消息 + backtrace + 环形缓冲转储（命令见
   [`logging-module-overview.md`](../logging/logging-module-overview.md) §10）。

9. **AI 整圈**：`probes/ai_lap.tscn` 让 `AiDriver` 遥控真车沿 `fast_lane.ai`
   跑完整一圈，逐秒打印遥测，结束打印 `[ai-lap] PASS`。见
   [`architecture-overview.md`](../architecture/architecture-overview.md) 的「AI 司机与 AC 难度档」。
10. **显示管线**：`game/display_smoke.tscn` 验证 `DisplayPipeline` 的能力探测、
   上采样回退、动态分辨率滞回、VRS 状态与 `engine/mods` manifest 扫描，打印
   `[display-smoke] PASS`。FSR3.1 的引擎扩展契约见 [`engine/README.md`](../../engine/README.md)。

## 录一整圈 AI 驾驶视频

`scripts/record_ai_lap.py`：**引擎 MovieWriter 直出整段视频**（`--write-movie`），
再由 ffmpeg 转 H.264/AAC；不做逐帧截图/拼帧，也不需要录屏权限。

```bash
python3 scripts/record_ai_lap.py                                  # 完整一圈，1080p60 / CRF 20
python3 scripts/record_ai_lap.py --resolution 2560x1440 --crf 18  # 高分辨率高画质
python3 scripts/record_ai_lap.py --skill 60                       # 换 AI 难度档（0..=110）
python3 scripts/record_ai_lap.py --view drone                     # 换视角（见下）
python3 scripts/record_ai_lap.py --laps 3 --best-lap              # 连跑三圈并剪出最快一圈
python3 scripts/record_ai_lap.py --livery 1_2022_st_racing_28    # 指定涂装（不传则沿用存档里已选）
python3 scripts/record_ai_lap.py --livery stock                  # 强制原厂外观
python3 scripts/record_ai_lap.py --keep-avi                       # 保留中间 AVI/WAV
```

- 录制链路：Godot `--write-movie <file>.avi` 让 MovieWriter 一边跑一边把每个
  渲染帧写进**同一个 AVI**（MJPEG 视频 + PCM 音轨），跑完只有一个连续文件；
  声音来自 FMOD 独立输出（不经 Godot 混音总线，MovieWriter 录不到），由
  `VETTURA_AUDIO_WAV` 同步写 WAV，最后按圈速 atempo 微调后混流；
- 分辨率：MovieWriter 按**根视口**录制。工程 `stretch/mode=canvas_items` 会把
  根视口固定在 1280×720，脚本在录制期间临时写 `override.cfg`（viewport =
  `--resolution`、关掉拉伸），结束后删除/还原；
- 视角（`--view` / `AI_LAP_VIEW`）：`chase` 车后、`cockpit` 驾驶位、
  `hood` 前机盖、`bumper` 前保险杠低机位、`wheel` 轮胎特写（`AI_LAP_WHEEL`
  选 `lf/rf/lr/rr`）、`drone` 无人机高空滞后跟随、`tcam` 赛道边定点机位
  追踪（车靠近时切下一个机位）、`orbit` 环绕跟拍；
- 各镜头焦段/距离/高度可用 `AI_LAP_*_FOV` 等环境变量微调，机盖与保险杠
  的局部锚点用 `AI_LAP_HOOD_X/Y/Z`、`AI_LAP_BUMPER_X/Y/Z` 适配不同车型；
- 物理走 `--fixed-fps 60`，所以视频时长 = 圈速，与机器快慢无关；
- 环境变量 `AI_LAP_TRACK` / `AI_LAP_LAYOUT` / `AI_LAP_CAR` 可换赛道与车；
- 产物落在 `build/ai_lap_<track>_<layout>_<car>_<view>_<时间戳>.mp4`；
  `scripts/run_ai_lap_test.py` 是同一条链路的全流程版（编译+测试+多视角+QA）。

## 注意事项

- Godot 是 `+X` 右、`+Y` 上、`-Z` 前；KN5 是 `+X` 左、`+Y` 上、`+Z` 前；
- 统一使用 `vettura_physics::coords::ac_to_godot`（`kn5::convert` 里的实现与它等价）；
- KN5 顶点可能上百万，转换时避免逐顶点 `Variant` 调用，使用
  `PackedVector3Array` 等批量类型；
- DDS 贴图可能 12MB+，注意显存和加载时间（退化路径会解压成 RGBA8）；
- Godot 4.8 的 GDExtension API 与 `godot` crate 版本必须匹配，升级时同步改
  `api-4-x` feature（当前 crate 只有 `api-4-7`，在 4.8 运行时按 ABI 向后兼容工作）；
- **全屏快捷键只有一条链**：4.8 内建了 `ui_toggle_fullscreen`（Alt/Option+Enter、
  macOS Ctrl+Cmd+F），而我们的 `game_fullscreen` 已经绑了 Alt+Enter 并自己走
  `GameSettings.toggle_fullscreen()`（要持久化 `[video] window_mode`、再让
  `RenderQuality` 重算 MSAA/上采样档位）。两条同时存在时一次按键切两次，
  表现为「按了没反应」，所以 `project.godot` 里关掉了引擎那条
  （`display/window/size/enable_toggle_fullscreen_shortcut=false`）。
  新增全屏入口时改 `game/input/game_input.gd`，不要再启用引擎的那条；
- **手柄陀螺仪的零位只认我们自己那份**：4.8 起引擎默认开
  `set_joy_motion_sensors_auto_calibration_enabled()`（4.7 没有），会自动把慢速转动
  当漂移归零，并且手动校准结束后自动校准会接着跑。体感视角是角速度积分、倾斜转向
  用重力中位，两套零位一起跑会互相覆盖，所以 `game_input.gd::_enable_joy_motion()`
  在打开传感器前显式关掉了引擎那套。真机想改用引擎的校准，先删那一行再 A/B。
- **`get_display_safe_area()` 的坐标系在 4.8 变了**：它现在接受 `screen` 参数、返回
  **屏幕局部**坐标（原点 0,0），而 `window_get_position()` 一直是桌面全局坐标；4.7
  及更早安全区走 `screen_get_usable_rect()`，是全局的。直接相减在双屏机器上会得到
  「右边距 = 副屏桌面偏移」这类荒谬值（实测右 497 px / 下 1280 px，HUD 被挤成一条
  并整体偏移）。`game/safe_area.gd` 已统一折算到屏幕局部；新增用窗口/屏幕坐标的代码
  先确认两边是不是一个坐标系（`layout_smoke` 里有一条边距 ≤ 画布 1/4 的护栏）。
- 节点名里的 `:` 和 `.` 会被 Godot 自己换成 `_`，`sanitize_node_name()` 提前做掉，
  保证脚本侧拿到的名字与预期一致。

## 调试

- Godot 控制台会打印 `godot_error!`；
- **Rust 侧全系统日志**：运行时同时写控制台、`user://logs/vettura.<日期>.log`
  与内存环形缓冲；级别/target 可用 `VETTURA_LOG`（或 `user://log.cfg`）调，
  GDScript 侧用 `VetturaLogger`（运行期调级别 / 读最近日志 / 导出转储）；崩溃时
  panic hook 写 `user://logs/last-crash.log`；详见 [`logging-module-overview.md`](../logging/logging-module-overview.md)；
- `python3 scripts/build.py host` 失败时先确认 `godot` crate 的 `api-4-7`
  feature；
- 扩展未加载时检查 `.gdextension` 路径和 dylib 是否存在；之前这里踩过一次坑：
  crate 目录改名后 `.gdextension` 仍指向旧路径，导致扩展静默不加载；
- 可用 `godot --headless --path .. --editor --quit` 验证扩展注册。

## 加载缓存与分帧加载

车模加载的耗时集中在**重复解码**：同一台车被 `AcCar`、`Kn5File` 或多个实例引用
时，早期实现会重新解析整份 `.kn5`、重新解压每张贴图、给每个网格节点各建一份
材质。现在由 `godot/kn5/src/cache.rs` 统一处理：

| 缓存 | 键 | 失效时机 |
| --- | --- | --- |
| 解析结果 `Arc<Kn5>` | 规范化文件路径 | 没有任何对象再引用该文件 |
| 贴图 `Gd<ImageTexture>` | KN5 贴图下标 | 同上（随条目一起释放） |
| 材质 `Gd<StandardMaterial3D>` | KN5 材质下标 | 同上 |

注册表只持 `Weak` 引用：不把贴图永久钉在显存里，也不会无限增长。线程模型是
“主线程访问”（GDExtension 方法只会在主线程被调用），跨线程误触会被 gdext 的
safeguards 当场报错。

需要把加载摊到多帧（例如加载页进度条）时用 `Kn5SceneBuilder`：

```gdscript
var builder := Kn5SceneBuilder.new()
if builder.start("res://cars/cim_2008_ferrari/cim_2008_ferrari.kn5"):
    while not builder.step(Kn5SceneBuilder.STEP_BUDGET, self):
        progress_bar.value = builder.progress()
        await get_tree().process_frame
    var car: Node3D = builder.root()
```

`start()` 只做“展开任务列表”（读文件 + 解析，通常几十毫秒），几何与贴图在
`step()` 里按需生成；`scene::instantiate()` 内部的 `Build` 与 `Kn5SceneBuilder`
是同一条代码路径，只是预算设为“一次做完”。测量脚本见
`scripts/load_probe.py`。
