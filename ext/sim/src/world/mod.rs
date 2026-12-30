//! Jolt 世界节点：主项目进入赛车模拟的入口。
//!
//! 职责：
//!
//! 1. **加载赛道**：`models*.ini` / `surfaces.ini` / `ai/fast_lane.ai` /
//!    `data/sections.ini` / `groove.ini`，把碰撞体装进 Jolt 静态网格，渲染侧
//!    优先实例化 `models.ini` 里的真实视觉 KN5（见 [`track_models`]），
//!    失败才退回同一份碰撞几何的低模 `MeshInstance3D`（见 [`track_mesh`]）；
//! 2. **生成车辆**：从 [`AcCar`](crate::ac_car::AcCar) 拿真实 `VehicleSpec`，
//!    落到 `start_pose` 或发车格上，把车模实例化到 [`VehicleBody`] 下并绑轮；
//! 3. **统一步进**：在自己的 `_physics_process` 里按固定步长推进 Jolt，再把
//!    `VehicleSnapshot` 推给每个 `VehicleBody`——子节点的 `_physics_process`
//!    不会重复步进物理；
//! 4. **计时**：用 `AiSpline` + `sections.ini` 驱动 `LapTimer`，对外只暴露
//!    圈速 / 分段 / 有效性这些标量；
//! 5. **遥测**：读 `user://telemetry.cfg`，每帧（按 `rate_hz` 节流）把车辆 /
//!    赛道 / 计时数据打成 JSON，经 UDP / TCP 发到配置的地址（见
//!    [`vettura_world::TelemetrySink`]）。
//!
//! 放在 `vettura-godot` 是因为依赖节点树与 `ProjectSettings`；`vettura-world`
//! 保持 headless，供 CLI 与测试复用。

use std::cell::RefCell;
use std::collections::VecDeque;

use godot::classes::{INode3D, MeshInstance3D, Node, Node3D};
use godot::prelude::*;
use vettura_assets::TrackModule;
use vettura_physics::Pose;
use vettura_track::racing_line::{RacingLineConfig, SpeedModel, optimize_if_faster};
use vettura_world::{
    AiDriver, AiSpline, DEFAULT_AI_SKILL, LapTimer, SurfaceKind, TELEMETRY_CONFIG_PATH,
    TelemetryConfig, TelemetryProtocol, TelemetrySample, TelemetryScope, TelemetrySink,
    VehicleHandle, VehicleSample, World,
};

use crate::ac_car::AcCar;
use crate::vehicle_body::VehicleBody;
use vettura_godot_common::paths::native_path;

mod race_session;
pub(crate) mod ruleset;
mod track_mesh;
mod track_models;
pub(crate) mod weekend;

use race_session::{RaceSession, Sample, StartConfig, StartMode};
use weekend::WeekendRun;

/// 单节模式的默认起步参数：比赛类一圈编队圈 + 静止发车，其余滚动、不跑编队圈。
/// 周末模式用清单里的显式值，不走这里。
fn default_start(kind: vettura_race_control::SessionKind) -> (StartMode, u32) {
    use vettura_race_control::SessionClass;
    match kind.class() {
        SessionClass::Race => (StartMode::Standing, 1),
        SessionClass::Sprint => (StartMode::Standing, 0),
        SessionClass::Practice | SessionClass::Qualifying => (StartMode::Rolling, 0),
    }
}

/// 输出赛道加载的四段耗时（毫秒）。成功与失败都打同一行，日志里搜
/// `WorldBody.load_track timings` 就能回答"进赛道卡黑屏卡在哪一段"。
/// 未走到的段记为 `-`，避免把"没执行"误读成 0ms。
fn report_track_load_timings(timings: &[(&'static str, f64)], failed: bool) {
    let at = |index: usize| -> String {
        timings
            .get(index)
            .map_or_else(|| "-".to_string(), |(_, ms)| format!("{ms:.1}"))
    };
    let total: f64 = timings.iter().map(|(_, ms)| *ms).sum();
    godot_print!(
        "WorldBody.load_track timings{}: parse={}ms world={}ms ai={}ms visual={}ms total={:.1}ms",
        if failed { " (failed)" } else { "" },
        at(0), at(1), at(2), at(3), total
    );
}

/// `load_track*` 的准备阶段结果：物理世界、AI 线、发车格全部就绪，但还没挂到
/// `WorldBody` 上。准备失败时调用方什么都不用回滚——旧赛道仍然完好。
struct PreparedTrack {
    track: TrackModule,
    world: World,
    lap_timer: Option<LapTimer>,
    ai_line: Option<AiSpline>,
    ai: Option<AiDriver>,
    pit_line: Option<AiSpline>,
    start_pose: Option<Pose>,
    grid_poses: Vec<Pose>,
    timings: Vec<(&'static str, f64)>,
}

/// 分帧构建中的车辆视觉模型：物理车身已生成、可驾驶；视觉节点逐帧建完后
/// 立即绑定车轮（`bind_wheels`）并挂到车身下。
struct VehicleVisualJob {
    body: Gd<VehicleBody>,
    build: vettura_godot_kn5::builder::Build,
}

/// 预热结果：解析 + AI 线/赛车线 + 维修区/发车格（纯数据，不碰 Jolt 与渲染）。
/// 由大厅选完赛道后调用 `WorldBody.preheat_track` 写入；`prepare_track` 命中后
/// 直接取走（同一路径 + 布局），避免进赛道时在主线程同步解析。
struct PreheatedTrack {
    path: String,
    layout: String,
    track: TrackModule,
    ai_line: Option<AiSpline>,
    pit_line: Option<AiSpline>,
    start_pose: Option<Pose>,
    grid_poses: Vec<Pose>,
    parse_ms: f64,
    ai_ms: f64,
}

std::thread_local! {
    static TRACK_PREHEAT: RefCell<Option<PreheatedTrack>> = const { RefCell::new(None) };
}

/// 加载并优化 `fast_lane.ai`（没有该文件或解析失败时返回 `None`，只是没有 AI 线）。
fn load_ai_line(track: &TrackModule) -> Option<AiSpline> {
    match track.load_fast_lane() {
        Ok(line) => line.map(|line| {
            // 在赛道宽度里重排一次赛车线，但只有简化圈速模型确认更快
            // 才换：AC 自己的 `fast_lane.ai` 通常已经很贴，贸然替换只会
            // 让 AI 更慢。几何退化的线原样保留。
            match optimize_if_faster(
                &line,
                &RacingLineConfig::default(),
                &SpeedModel::default(),
            ) {
                Some(optimized) => {
                    godot_print!(
                        "WorldBody: adopted optimized racing line ({} pts, {:.0} m)",
                        optimized.len(),
                        optimized.lap_length_m()
                    );
                    optimized
                }
                None => line,
            }
        }),
        Err(err) => {
            godot_warn!("WorldBody.load_track: AI line unusable: {}", err);
            None
        }
    }
}

/// 预热一条赛道的纯数据部分并写入 `TRACK_PREHEAT`（覆盖上一次）。成功返回 `true`。
/// 只做 `TrackModule::load`、AI 线/赛车线、维修区线、发车格——不创建 Jolt 世界，
/// 不碰任何 Godot 节点；这些留给进赛道时的 `load_track_physics`。
fn preheat_track_data(path: &str, layout: &str) -> bool {
    use std::time::Instant;
    let started = Instant::now();
    let layout = layout.trim();
    let stage_start = Instant::now();
    let track = if layout.is_empty() {
        TrackModule::load(path)
    } else {
        TrackModule::load_layout(path, layout)
    };
    let parse_ms = stage_start.elapsed().as_secs_f64() * 1000.0;
    let track = match track {
        Ok(track) => track,
        Err(err) => {
            godot_warn!(
                "WorldBody.preheat_track: cannot preheat '{}' ({}): {}",
                path,
                layout,
                err
            );
            return false;
        }
    };
    let ai_started = Instant::now();
    let ai_line = load_ai_line(&track);
    let ai_ms = ai_started.elapsed().as_secs_f64() * 1000.0;
    let pit_line = match track.load_pit_lane() {
        Ok(line) => line,
        Err(err) => {
            godot_warn!("WorldBody.preheat_track: pit lane unusable: {}", err);
            None
        }
    };
    let start_pose = track.start_pose().ok().flatten();
    let grid_poses = track
        .spawn_poses(GRID_SLOTS, GRID_SPACING_M)
        .unwrap_or_default();
    TRACK_PREHEAT.with(|cell| {
        *cell.borrow_mut() = Some(PreheatedTrack {
            path: path.to_string(),
            layout: layout.to_string(),
            track,
            ai_line,
            pit_line,
            start_pose,
            grid_poses,
            parse_ms,
            ai_ms,
        });
    });
    godot_print!(
        "WorldBody.preheat_track: '{}' ({}) parse={:.1}ms ai={:.1}ms total(no world)={:.1}ms",
        path,
        layout,
        parse_ms,
        ai_ms,
        started.elapsed().as_secs_f64() * 1000.0
    );
    true
}

/// 解析赛道 → 建 Jolt 世界 → AI 线与赛车线（含维修区 / 发车格）。
/// 四段计时的前三段在这里；不触碰任何现有节点/状态，所以失败时旧世界不丢。
/// 若大厅已通过 `WorldBody.preheat_track` 预热同一路径+布局，解析与 AI 部分
/// 直接取缓存（计时沿用预热时的实测值），这里只付建 Jolt 世界的开销。
fn prepare_track(path: &str, layout: &str) -> Option<PreparedTrack> {
    use std::time::Instant;
    let layout = layout.trim();
    let cached = TRACK_PREHEAT.with(|cell| {
        let mut slot = cell.borrow_mut();
        let hit = slot
            .as_ref()
            .is_some_and(|entry| entry.path == path && entry.layout == layout);
        if hit { slot.take() } else { None }
    });

    let mut timings: Vec<(&'static str, f64)> = Vec::with_capacity(3);
    let (track, parse_ms, cached_tail) = match cached {
        Some(entry) => {
            let tail = Some((
                entry.ai_line,
                entry.pit_line,
                entry.start_pose,
                entry.grid_poses,
                entry.ai_ms,
            ));
            (entry.track, entry.parse_ms, tail)
        }
        None => {
            let stage_start = Instant::now();
            let loaded = if layout.is_empty() {
                TrackModule::load(path)
            } else {
                TrackModule::load_layout(path, layout)
            };
            let parse_ms = stage_start.elapsed().as_secs_f64() * 1000.0;
            match loaded {
                Ok(track) => (track, parse_ms, None),
                Err(err) => {
                    timings.push(("parse", parse_ms));
                    report_track_load_timings(&timings, true);
                    godot_error!("WorldBody.load_track: {}", err);
                    return None;
                }
            }
        }
    };
    timings.push(("parse", parse_ms));
    let stage_start = Instant::now();

    let world = match track.create_world() {
        Ok(world) => world,
        Err(err) => {
            report_track_load_timings(&timings, true);
            godot_error!(
                "WorldBody.load_track: Jolt world rejected the track: {}",
                err
            );
            return None;
        }
    };
    timings.push(("world", stage_start.elapsed().as_secs_f64() * 1000.0));

    let lap_timer = track.lap_timer().ok().flatten();
    let (ai_line, pit_line, start_pose, grid_poses, ai_ms) = match cached_tail {
        Some((ai_line, pit_line, start_pose, grid_poses, ai_ms)) => {
            (ai_line, pit_line, start_pose, grid_poses, ai_ms)
        }
        None => {
            // AI 线（含赛车线优化）+ 维修区/发车格都归第三段：解析后、视觉前的纯数据准备。
            let ai_started = Instant::now();
            let ai_line = load_ai_line(&track);
            let ai_ms = ai_started.elapsed().as_secs_f64() * 1000.0;
            let pit_line = match track.load_pit_lane() {
                Ok(line) => line,
                Err(err) => {
                    godot_warn!("WorldBody.load_track: pit lane unusable: {}", err);
                    None
                }
            };
            let start_pose = track.start_pose().ok().flatten();
            let grid_poses = track
                .spawn_poses(GRID_SLOTS, GRID_SPACING_M)
                .unwrap_or_default();
            (ai_line, pit_line, start_pose, grid_poses, ai_ms)
        }
    };
    timings.push(("ai", ai_ms));
    let ai = ai_line.clone().map(AiDriver::new);

    Some(PreparedTrack {
        track,
        world,
        lap_timer,
        ai_line,
        ai,
        pit_line,
        start_pose,
        grid_poses,
        timings,
    })
}

/// 发车格长度（米）。`TrackModule` 自己会做坡度、净空、路面检查，这里只是告诉它
/// 想要几排。
const GRID_SLOTS: usize = 16;
/// 发车间隔（米）。
const GRID_SPACING_M: f32 = 8.0;
/// 遥测配置文件的轮询间隔（秒）：`user://telemetry.cfg` 可以在运行中被改写，
/// 每隔这么久比一次 mtime，变了就热加载。
const TELEMETRY_POLL_S: f32 = 0.5;

/// 赛车世界节点。
///
/// ```gdscript
/// var world := WorldBody.new()
/// add_child(world)
/// if world.load_track("res://mods/daytona_2017", "roadcourse"):
///     var car := world.spawn_vehicle_from_path(
///         "res://mods/F1 2008 by Cimmerian_Iter/assettocorsa/content/cars/cim_2008_ferrari"
///     )
///     car.set_controls(1.0, 0.0, 0.0, false, false, false, true, true)
/// ```
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct WorldBody {
    base: Base<Node3D>,
    world: Option<World>,
    track: Option<TrackModule>,
    track_mesh: Option<Gd<MeshInstance3D>>,
    /// 赛道真实视觉模型的容器节点（`models.ini` 里的 `*mesh*.kn5`）。
    /// 可视时替代 `track_mesh` 的低模，两者不会同时存在。
    track_models: Option<Gd<Node3D>>,
    /// 分帧构建中的赛道视觉模型（`load_track_physics` → `start_track_visual` →
    /// `step_track_visual`）。完成后结果进 `track_models`，或回退 `track_mesh`。
    track_visual: Option<track_models::TrackModelsBuild>,
    /// 分帧构建中的车辆视觉模型（`spawn_vehicle_on_grid_staged` 入队，
    /// `step_vehicle_visuals` 逐帧推进并绑定车轮）。
    vehicle_visuals: VecDeque<VehicleVisualJob>,
    /// 已完成的车辆视觉构建数 / 累计入队数（`vehicle_visuals_progress` 用）。
    vehicle_visual_done: usize,
    vehicle_visual_total: usize,
    lap_timer: Option<LapTimer>,
    /// 赛车的 AI 线：`fast_lane.ai` 存在时才有。`ai_controls` 每帧从这里求输入。
    ai: Option<AiDriver>,
    /// 原始 AI 线，供 HUD 画小地图、算名次（`ai_line_points` / `track_progress`）。
    ai_line: Option<AiSpline>,
    /// 每辆车独立的 AI 司机，索引与 `vehicles` 对齐（多车同场时不串状态）。
    ai_drivers: Vec<Option<AiDriver>>,
    start_pose: Option<Pose>,
    grid_poses: Vec<Pose>,
    vehicles: Vec<Gd<VehicleBody>>,
    primary: Option<VehicleHandle>,
    elapsed_s: f32,
    /// 遥测输出端点（`user://telemetry.cfg` 驱动；默认整体禁用）。
    telemetry: TelemetrySink,
    /// 配置文件上次的 mtime，用于检测运行中改写（热更新）。
    telemetry_cfg_mtime: Option<std::time::SystemTime>,
    /// 配置文件轮询的计时器。
    telemetry_poll_s: f32,
    /// 上次遥测采样时刻（秒），按 `rate_hz` 节流；`None` = 还没采过（首帧立即发）。
    telemetry_last_sample_s: Option<f32>,
    /// `World::impacts()` 累积缓冲的已发送游标（该缓冲从不 drain）。
    telemetry_impact_cursor: usize,
    /// 本地自动赛会；`None` = 自由驾驶，没有旗帜/判罚。
    race: Option<RaceSession>,
    /// 本地赛会用的赛规 id（`RuleSet::preset` 的键）。空 = 用 `gt3`。
    race_ruleset: String,
    /// 本地赛会的会话类型。排位赛出界只删圈时，与正赛的罚时是两套后果。
    race_session_kind: vettura_race_control::SessionKind,
    /// 赛会消费碰撞事件的游标（与遥测分开，两个消费者各自记位置）。
    race_impact_cursor: usize,
    /// `ai/pit_lane.ai`，有进站线才能判定进站。
    pit_line: Option<AiSpline>,
    /// 每辆车在进站线上的投影提示，避免每帧全表搜索。
    pit_hints: Vec<Option<usize>>,
    /// 正在走进站线的 AI（索引与车辆一致）。
    pit_mode: Vec<bool>,
    pit_drivers: Vec<Option<AiDriver>>,
    /// 外部赛会（服务器 / 自动化脚本）推送的 `race_info` 字典。HUD 只读这个
    /// 契约，不关心旗帜是本地算的还是网络来的。
    external_race: Option<Dictionary<Variant, Variant>>,
    /// 选中的周末清单 id；空 = 单节模式（设置里直接选赛制/圈数）。
    weekend_id: String,
    /// 正在跑的周末；`None` = 单节模式或还没开工。
    weekend: Option<WeekendRun>,
    /// 每车当前调校（模组 key → 值）。只存改过的项。
    car_setups: Vec<vettura_physics::CarSetup>,
    /// 每车枚举型调校（轮胎配方 id）。
    car_setup_enums: Vec<vettura_physics::CarSetupEnums>,
    /// 每车可调项声明（从车模 `setup.ini` 解析），与 `vehicles` 对齐。
    setup_items: Vec<Vec<vettura_assets::SetupItem>>,
    /// 上一节出库锁定的调校快照，换节时应用到下一节（parc fermé 继承）。
    inherited_setups: Vec<Option<vettura_physics::CarSetup>>,
    inherited_enums: Vec<Option<vettura_physics::CarSetupEnums>>,
}

#[godot_api]
impl INode3D for WorldBody {
    /// 节点就绪时读一次遥测配置。文件缺失 = 静默禁用（默认状态）。
    fn ready(&mut self) {
        self.load_telemetry_config(false);
    }

    /// Godot 物理回调：把所有车的输入推进世界，再统一同步渲染。
    fn physics_process(&mut self, delta: f64) {
        let Some(world) = self.world.as_mut() else {
            return;
        };

        // 先收输入：`VehicleBody` 存的是这一帧的 `Controls`，`set_controls` 会转成
        // Jolt 的 `DriverInput`。布尔量（换挡/DRS/ABS/TC）是边沿触发，所以在
        // step 之后要清掉，否则会一直换挡。
        for vehicle in &mut self.vehicles {
            let Some(handle) = vehicle.bind().handle() else {
                continue;
            };
            let controls = vehicle.bind().controls();
            if world.set_controls(handle, controls).is_err() {
                continue;
            }
            vehicle.bind_mut().clear_edge_inputs();
        }

        self.elapsed_s += delta as f32;
        if let Err(err) = world.step(delta as f32) {
            godot_error!("WorldBody step failed: {}", err);
            return;
        }

        for vehicle in &mut self.vehicles {
            let Some(handle) = vehicle.bind().handle() else {
                continue;
            };
            if let Some(snapshot) = world.snapshot(handle) {
                vehicle.bind_mut().sync_snapshot(snapshot);
            }
        }

        if let (Some(timer), Some(handle)) = (self.lap_timer.as_mut(), self.primary)
            && let Some(snapshot) = world.snapshot(handle)
        {
            timer.update(snapshot.reference_position, self.elapsed_s);
        }

        // 赛会每帧采样（进度/四轮路面/进站线/碰撞），规则在 `world` 借出结束后跑。
        self.update_race(delta as f32);

        // 遥测在物理步进与计时之后采样（`world` 的借用到此结束，下面重新独占 self）。
        self.poll_telemetry_config(delta as f32);
        self.emit_telemetry();
    }
}

#[godot_api]
impl WorldBody {
    /// 预热一条赛道的纯数据部分：`TrackModule::load` 解析、`fast_lane.ai` 与
    /// 赛车线优化、维修区线、发车格。**不**创建 Jolt 世界、不建任何节点。
    ///
    /// 大厅选完赛道后在空闲帧调用（`WorldBody.preheat_track(path, layout)`）；
    /// 随后同一路径+布局的 `load_track_physics` 会直接复用结果，省掉进赛道时
    /// 的同步解析。只缓存最近一条，再调用会覆盖；文件改了要重新选/预热。
    /// 预热失败返回 `false`（之后进赛道仍会走正常同步加载）。
    #[func]
    pub fn preheat_track(path: GString, layout: GString) -> bool {
        let native = native_path(&path);
        preheat_track_data(&native, &layout.to_string())
    }

    /// 加载一个 AC 赛道并创建 Jolt 世界。
    ///
    /// - `path` 可以是 `res://`（内部会 `globalize_path`）或文件系统路径；
    /// - `layout` 为空时使用 `TrackModule::load`（`models.ini` / 第一个
    ///   `models_*.ini`）； Daytona 这种多布局赛道请传 `"roadcourse"` / `"oval"`。
    ///
    /// 返回 `true` 表示赛道与碰撞体都装进了世界，可以直接 `spawn_vehicle*`。
    #[func]
    pub fn load_track(&mut self, path: GString, layout: GString) -> bool {
        self.load_track_with_options(path, layout, true)
    }

    /// 与 [`load_track`](Self::load_track) 相同，但可以选择不创建低模路面网格。
    ///
    /// 主项目自己渲染赛道时传 `false`：物理与计时完全不受影响。
    /// 这是**同步**版本（一次做完，探针/旧脚本照常用）；需要分帧进度条与可取消
    /// 请用 `load_track_physics` + `start_track_visual` + `step_track_visual`。
    #[func]
    pub fn load_track_with_options(
        &mut self,
        path: GString,
        layout: GString,
        build_visual_mesh: bool,
    ) -> bool {
        let native = native_path(&path);
        let Some(prepared) = prepare_track(&native, &layout.to_string()) else {
            return false;
        };
        let mut timings = self.adopt_prepared(prepared);
        if build_visual_mesh {
            let stage_start = std::time::Instant::now();
            self.build_track_visual_blocking();
            timings.push(("visual", stage_start.elapsed().as_secs_f64() * 1000.0));
        }
        report_track_load_timings(&timings, false);
        true
    }

    /// 分帧加载第一步：只做**物理可用**的部分——解析赛道、建 Jolt 世界、AI 线与
    /// 赛车线（含维修区 / 发车格），不实例化赛道视觉模型。返回 `true` 后可以
    /// 马上 `spawn_vehicle*` / `warm_up_vehicle`。
    ///
    /// 成功后旧赛道会被替换；**失败时旧赛道与车辆保持原样**（不再先 `unload`）。
    /// 视觉部分随后由 `start_track_visual` + 逐帧 `step_track_visual` 补齐。
    #[func]
    pub fn load_track_physics(&mut self, path: GString, layout: GString) -> bool {
        let native = native_path(&path);
        let Some(prepared) = prepare_track(&native, &layout.to_string()) else {
            return false;
        };
        let timings = self.adopt_prepared(prepared);
        report_track_load_timings(&timings, false);
        true
    }

    /// 开始分帧实例化当前赛道的视觉模型（`models.ini` 的 KN5）。要先有
    /// `load_track_physics` 装好的赛道，否则返回 `false`。没有视觉模型也算
    /// 成功：`step_track_visual` 结束时自动回退到碰撞低模路面。
    #[func]
    pub fn start_track_visual(&mut self) -> bool {
        self.cancel_track_visual();
        if self.track.is_none() {
            return false;
        }
        // 同一张赛道上重跑视觉构建时先撤掉上一次的产物，避免两份 `TrackModels`
        // 或低模网格叠在一起。
        if let Some(models) = self.track_models.take() {
            self.base_mut()
                .remove_child(&models.clone().upcast::<Node>());
            models.free();
        }
        if let Some(mesh) = self.track_mesh.take() {
            self.base_mut()
                .remove_child(&mesh.clone().upcast::<Node>());
            mesh.free();
        }
        // 切换赛道前清空跨文件贴图去重表：旧赛道的纹理不再被材质引用，
        // 缓存里的强引用会阻止它们释放。
        vettura_godot_kn5::cache::clear_texture_cache();
        let mut host = self.base().clone().upcast::<Node>();
        let track = self.track.as_ref().expect("track checked above");
        let build = track_models::TrackModelsBuild::new(track, &mut host);
        self.track_visual = Some(build);
        true
    }

    /// 推进分帧视觉构建，最多处理 `max_nodes` 个 KN5 节点（`0` = 一次做完）。
    /// 返回 `true` 表示已全部完成：视觉模型已挂到节点下，或者没有可用模型并
    /// 已回退到低模路面网格。没有进行中的构建时也返回 `true`。
    #[func]
    pub fn step_track_visual(&mut self, max_nodes: i64) -> bool {
        let Some(build) = self.track_visual.as_mut() else {
            return true;
        };
        let budget = usize::try_from(max_nodes).unwrap_or(0);
        if !build.step(budget) {
            return false;
        }
        let mut build = self.track_visual.take().expect("builder checked above");
        let result = build.take_result();
        if let Some(models) = result {
            self.track_models = Some(models);
            godot_print!(
                "WorldBody.track_visual finished: elapsed={:.1}ms",
                build.elapsed_ms()
            );
            return true;
        }
        drop(build);
        // 没有任何视觉模型：退回碰撞低模路面（与同步 `load_track` 同一策略）。
        let fallback = self
            .track
            .as_ref()
            .and_then(track_mesh::collider_mesh_instance);
        if fallback.is_none() {
            godot_warn!("WorldBody: track has no collider mesh to draw");
        }
        if let Some(mesh) = fallback {
            self.base_mut().add_child(&mesh.clone().upcast::<Node>());
            self.track_mesh = Some(mesh);
        }
        godot_print!("WorldBody.track_visual finished: no visual models, fell back to collider mesh");
        true
    }

    /// 分帧视觉构建的估算进度 `0.0..=1.0`（没有进行中的构建时返回 `1.0`）。
    #[func]
    pub fn track_visual_progress(&self) -> f32 {
        self.track_visual
            .as_ref()
            .map_or(1.0, track_models::TrackModelsBuild::progress)
    }

    /// 是否有进行中的分帧视觉构建。
    #[func]
    pub fn is_track_visual_building(&self) -> bool {
        self.track_visual.is_some()
    }

    /// 放弃进行中的视觉构建（加载页返回 / 退出时调用）：半成品容器会被撤掉，
    /// 物理世界与车辆不受影响；之后可以重新 `start_track_visual`。
    #[func]
    pub fn cancel_track_visual(&mut self) {
        // `TrackModelsBuild::drop` 负责把容器从节点树撤掉并释放。
        self.track_visual = None;
    }

    /// 同步建完整赛道视觉（`load_track_with_options` 内部用）：真实模型优先，
    /// 一个都没建出来才回退低模路面。与分帧路径共用 `TrackModelsBuild`。
    fn build_track_visual_blocking(&mut self) {
        vettura_godot_kn5::cache::clear_texture_cache();
        let models = {
            let mut host = self.base().clone().upcast::<Node>();
            let track = self.track.as_ref().expect("track installed by adopt_prepared");
            track_models::visual_models_instance(track, &mut host)
        };
        if let Some(models) = models {
            self.track_models = Some(models);
        } else {
            let fallback = self
                .track
                .as_ref()
                .and_then(track_mesh::collider_mesh_instance);
            if fallback.is_none() {
                godot_warn!("WorldBody: track has no collider mesh to draw");
            }
            if let Some(mesh) = fallback {
                self.base_mut().add_child(&mesh.clone().upcast::<Node>());
                self.track_mesh = Some(mesh);
            }
        }
    }

    /// 卸载旧状态后接管准备结果（只在 `prepare_track` 成功后调用）。
    fn adopt_prepared(&mut self, prepared: PreparedTrack) -> Vec<(&'static str, f64)> {
        self.unload();
        let PreparedTrack {
            track,
            world,
            lap_timer,
            ai_line,
            ai,
            pit_line,
            start_pose,
            grid_poses,
            timings,
        } = prepared;
        self.world = Some(world);
        self.track = Some(track);
        self.lap_timer = lap_timer;
        self.ai = ai;
        self.ai_line = ai_line;
        self.ai_drivers.clear();
        self.pit_line = pit_line;
        self.pit_hints.clear();
        self.race = None;
        self.race_impact_cursor = 0;
        self.start_pose = start_pose;
        self.grid_poses = grid_poses;
        timings
    }

    /// 当前是否已经加载了赛道与世界。
    #[func]
    pub fn is_track_loaded(&self) -> bool {
        self.world.is_some() && self.track.is_some()
    }

    /// 赛道根目录（加载时传入的路径）。
    #[func]
    pub fn track_root(&self) -> GString {
        self.track
            .as_ref()
            .map(|track| GString::from(track.root().to_string_lossy().as_ref()))
            .unwrap_or_default()
    }

    /// 赛道布局（`roadcourse` / `oval` / ...）。
    #[func]
    pub fn track_layout(&self) -> GString {
        self.track
            .as_ref()
            .and_then(TrackModule::layout)
            .map(GString::from)
            .unwrap_or_default()
    }

    /// 听者与车之间被赛道/护栏/别的车挡住的程度：`0` = 通视，`1` = 完全挡住。
    ///
    /// 走 Jolt 射线（`World::occlusion_between`），并排除这辆车自己的碰撞体——
    /// 射线终点就在车身里，不排除的话永远"被挡住"。
    #[func]
    pub fn occlusion(&self, from: Vector3, to: Vector3, vehicle: Gd<VehicleBody>) -> f32 {
        let Some(world) = self.world.as_ref() else {
            return 0.0;
        };
        let ignore = vehicle.bind().handle();
        match world.occlusion_between([from.x, from.y, from.z], [to.x, to.y, to.z], ignore) {
            Some(fraction) if fraction < 0.98 => 1.0,
            _ => 0.0,
        }
    }

    /// Jolt 世界里已安装的静态物体数量（赛道放进去后通常为 1）。
    #[func]
    pub fn track_object_count(&self) -> i64 {
        self.world
            .as_ref()
            .map_or(0, |world| world.track_object_count() as i64)
    }

    /// 当前车辆数。
    #[func]
    pub fn vehicle_count(&self) -> i64 {
        self.vehicles.len() as i64
    }

    /// 在赛道起点（或第一个可用发车格）生成一台车。
    #[func]
    pub fn spawn_vehicle(&mut self, car: Gd<AcCar>) -> Option<Gd<VehicleBody>> {
        let pose = self.spawn_pose_for(None)?;
        self.spawn_vehicle_at_pose(car, pose)
    }

    /// 直接用 AC 车目录路径生成一台车，省去手动创建 `AcCar` 资源。
    #[func]
    pub fn spawn_vehicle_from_path(&mut self, car_path: GString) -> Option<Gd<VehicleBody>> {
        let mut car = AcCar::new_gd();
        if !car.bind_mut().open(car_path) {
            godot_error!("WorldBody.spawn_vehicle_from_path: cannot open car directory");
            return None;
        }
        self.spawn_vehicle(car)
    }

    /// 在指定位置 / 朝向（绕 `+Y` 的 yaw，单位度）生成一台车。
    #[func]
    pub fn spawn_vehicle_at(
        &mut self,
        car: Gd<AcCar>,
        position: Vector3,
        yaw_deg: f32,
    ) -> Option<Gd<VehicleBody>> {
        let yaw = if yaw_deg.is_finite() {
            yaw_deg.to_radians()
        } else {
            0.0
        };
        let orientation = glam::Quat::from_rotation_y(yaw);
        let pose = Pose {
            position: glam::Vec3::new(position.x, position.y, position.z),
            orientation,
        };
        self.spawn_vehicle_at_pose(car, pose)
    }

    /// 在第 `index` 个发车格生成一台车；越界时按最近的有效格钳制。
    #[func]
    pub fn spawn_vehicle_on_grid(&mut self, car: Gd<AcCar>, index: i64) -> Option<Gd<VehicleBody>> {
        let pose = self.spawn_pose_for(Some(index))?;
        self.spawn_vehicle_at_pose(car, pose)
    }

    /// 与 `spawn_vehicle_on_grid` 相同，但车模**视觉**延后分帧构建：物理车身立即
    /// 生成、可 `warm_up_vehicle`；每帧调用 `step_vehicle_visuals` 建完后自动
    /// `bind_wheels`。加载期间用来避免每台车 ~1 s 的主线程卡顿。
    #[func]
    pub fn spawn_vehicle_on_grid_staged(
        &mut self,
        car: Gd<AcCar>,
        index: i64,
    ) -> Option<Gd<VehicleBody>> {
        let pose = self.spawn_pose_for(Some(index))?;
        self.spawn_vehicle_at_pose_impl(car, pose, true)
    }

    /// 与 `spawn_vehicle` 相同（起点 / 首格发车），但视觉延后分帧构建。
    #[func]
    pub fn spawn_vehicle_staged(&mut self, car: Gd<AcCar>) -> Option<Gd<VehicleBody>> {
        let pose = self.spawn_pose_for(None)?;
        self.spawn_vehicle_at_pose_impl(car, pose, true)
    }

    /// 推进分帧车辆视觉构建：最多处理 `max_nodes` 个 KN5 节点（`0` = 一次做完）。
    /// 车模建完后立即 `bind_wheels`；全部完成返回 `true`。
    #[func]
    pub fn step_vehicle_visuals(&mut self, max_nodes: i64) -> bool {
        let mut budget = usize::try_from(max_nodes).unwrap_or(0);
        if budget == 0 {
            budget = usize::MAX;
        }
        loop {
            let Some(job) = self.vehicle_visuals.front_mut() else {
                return true;
            };
            let before = job.build.remaining_tasks();
            let step_budget = if budget == usize::MAX { 0 } else { budget };
            let done = job
                .build
                .step(step_budget, job.body.clone().upcast::<Node>());
            let consumed = before.saturating_sub(job.build.remaining_tasks());
            budget = budget.saturating_sub(consumed);
            if !done {
                return false;
            }
            let job = self.vehicle_visuals.pop_front().expect("front checked above");
            let VehicleVisualJob { mut body, build } = job;
            match build.root() {
                Some(root) => {
                    let bound = body.bind_mut().bind_wheels(root);
                    if bound < 4 {
                        godot_warn!("WorldBody: only {} / 4 wheel dummies bound", bound);
                    }
                }
                None => godot_error!("WorldBody: car model produced no nodes"),
            }
            self.vehicle_visual_done += 1;
            if self.vehicle_visuals.is_empty() {
                return true;
            }
            if budget == 0 {
                return false;
            }
        }
    }

    /// 分帧车辆视觉构建的整体进度 `0.0..=1.0`（没有待建车辆时返回 `1.0`）。
    #[func]
    pub fn vehicle_visuals_progress(&self) -> f32 {
        if self.vehicle_visual_total == 0 || self.vehicle_visuals.is_empty() {
            return 1.0;
        }
        let pending: f32 = self
            .vehicle_visuals
            .iter()
            .map(|job| job.build.progress())
            .sum();
        ((self.vehicle_visual_done as f32 + pending) / self.vehicle_visual_total as f32)
            .clamp(0.0, 1.0)
    }

    /// 是否有尚未建完的车辆视觉模型。
    #[func]
    pub fn is_vehicle_visual_building(&self) -> bool {
        !self.vehicle_visuals.is_empty()
    }

    /// 把一台车送回它自己的初始位姿。
    #[func]
    pub fn reset_vehicle(&mut self, vehicle: Gd<VehicleBody>) {
        let (handle, pose) = {
            let bound = vehicle.bind();
            (bound.handle(), bound.initial_pose())
        };
        if let (Some(handle), Some(world)) = (handle, self.world.as_mut())
            && let Err(err) = world.reset_vehicle(handle, pose)
        {
            godot_error!("WorldBody.reset_vehicle: {}", err);
        }
    }

    /// 赛道视觉网格的显隐（真实模型或回退低模，不影响物理）。
    #[func]
    pub fn set_track_mesh_visible(&mut self, visible: bool) {
        if let Some(mesh) = self.track_mesh.as_mut() {
            mesh.set_visible(visible);
        }
        if let Some(models) = self.track_models.as_mut() {
            models.set_visible(visible);
        }
    }

    /// 开始一场本地自动赛会（单人对 AI）。倒计时结束后调用。
    ///
    /// 没有 `fast_lane.ai` 的赛道不能计时/判位，返回 `false` 并保持自由驾驶。
    #[func]
    pub fn start_race(&mut self, laps: i64) -> bool {
        self.start_race_ex(laps, 0.0)
    }

    /// 同上，但给计时会话一个时长（秒）。`duration_s <= 0` = 不限时。
    ///
    /// 练习/排位靠它结束：圈数会被忽略，到点由赛会自己挥格旗。
    #[func]
    pub fn start_race_ex(&mut self, laps: i64, duration_s: f64) -> bool {
        let kind = self.race_session_kind;
        let config = vettura_race_control::SessionConfig {
            kind,
            // 排位/练习没有「跑完 N 圈」这件事，圈数交给 0（不限）。
            total_laps: if kind.class().can_serve_penalty() {
                laps.clamp(1, 999) as u32
            } else {
                0
            },
            duration_s: (duration_s > 0.0).then_some(duration_s),
            standing_start: true,
        };
        let ruleset = self.race_ruleset_id().to_owned();
        let (start_mode, formation_laps) = default_start(kind);
        // 单节模式：设置里的赛规/赛制说了算，周末状态必须清掉。
        self.weekend = None;
        self.begin_race(
            &ruleset,
            config,
            true,
            start_mode,
            formation_laps,
            3.0,
            false,
        )
    }

    /// 按 `ruleset` + `config` 起一场赛会。`armed = false` 时先在发车格待命，
    /// 等 `arm_race()` 再开始判罚——周末换节和倒计时都靠它。
    #[allow(clippy::too_many_arguments)]
    fn begin_race(
        &mut self,
        ruleset: &str,
        config: vettura_race_control::SessionConfig,
        armed: bool,
        start_mode: StartMode,
        formation_laps: u32,
        lights_delay_s: f32,
        setup_lock: bool,
    ) -> bool {
        let Some(length) = self.ai_line.as_ref().map(AiSpline::lap_length_m) else {
            godot_warn!("WorldBody.begin_race: no ai line, race control disabled");
            return false;
        };
        if self.vehicles.is_empty() {
            return false;
        }
        let sectors = self
            .lap_timer
            .as_ref()
            .map_or(1u32, |timer| timer.sector_count().max(1) as u32);
        let mut race = match RaceSession::new(
            ruleset,
            config,
            self.vehicles.len(),
            length,
            sectors.min(255) as u8,
            StartConfig {
                mode: start_mode,
                formation_laps,
                lights_delay_s,
                setup_lock,
            },
        ) {
            Ok(race) => race,
            Err(error) => {
                godot_error!("WorldBody.begin_race: {error}");
                return false;
            }
        };
        if armed {
            race.arm();
        }
        self.pit_hints = vec![None; self.vehicles.len()];
        self.pit_mode = vec![false; self.vehicles.len()];
        self.pit_drivers = (0..self.vehicles.len()).map(|_| None).collect();
        self.race_impact_cursor = self.world.as_ref().map_or(0, |world| world.impacts().len());
        self.race = Some(race);
        godot_print!(
            "WorldBody: race started ({} laps, {:?} s, {} cars, pit={}, ruleset={}, session={}, armed={})",
            config.total_laps,
            config.duration_s,
            self.vehicles.len(),
            self.pit_line.is_some(),
            ruleset,
            config.kind.as_str(),
            armed
        );
        true
    }

    fn race_ruleset_id(&self) -> &str {
        if self.race_ruleset.is_empty() {
            "gt3"
        } else {
            self.race_ruleset.as_str()
        }
    }

    /// 绿灯：允许赛会开始推进。周末换节后必须再叫一次。
    #[func]
    pub fn arm_race(&mut self) {
        if let Some(race) = self.race.as_mut() {
            race.arm();
        }
    }

    // ---------------------------------------------------------------- 底盘调校

    /// 某车可调项声明（`key/label/tab/min/max/step/show_clicks/pos_x/pos_y/help`）。
    /// 调校页据此动态生成控件，代码里不写死任何字段名；空表 = 此车无可调项。
    #[func]
    pub fn setup_items(&self, car_index: i64) -> Array<Dictionary<Variant, Variant>> {
        let mut out = Array::new();
        let Some(items) = self.setup_items.get(car_index.max(0) as usize) else {
            return out;
        };
        for item in items {
            let mut entry = Dictionary::new();
            entry.set("key", item.key.as_str());
            entry.set("label", item.label.as_str());
            entry.set("tab", item.tab.as_str());
            entry.set("min", item.min);
            entry.set("max", item.max);
            entry.set("step", item.step);
            entry.set("show_clicks", i64::from(item.show_clicks));
            entry.set("pos_x", f64::from(item.pos_x));
            entry.set("pos_y", f64::from(item.pos_y));
            if let Some(help) = &item.help {
                entry.set("help", help.as_str());
            }
            out.push(&entry);
        }
        out
    }

    /// 某车当前调校（key → 值）。
    #[func]
    pub fn setup_for(&self, car_index: i64) -> Dictionary<Variant, Variant> {
        let mut out = Dictionary::new();
        if let Some(setup) = self.car_setups.get(car_index.max(0) as usize) {
            for (key, value) in setup {
                out.set(key.as_str(), *value);
            }
        }
        out
    }

    /// 设置一个调校项。锁定后拒绝（`false`），只允许改模组声明过的 key。
    #[func]
    pub fn set_setup(&mut self, car_index: i64, key: GString, value: f64) -> bool {
        let index = car_index.max(0) as usize;
        if self
            .race
            .as_ref()
            .is_some_and(|race| race.setup_locked(index))
        {
            godot_warn!("WorldBody.set_setup: 围场已锁定，不能改调校");
            return false;
        }
        let Some(item) = self
            .setup_items
            .get(index)
            .and_then(|items| items.iter().find(|item| item.key == key.to_string()))
        else {
            return false;
        };
        let Some(setup) = self.car_setups.get_mut(index) else {
            return false;
        };
        setup.insert(item.key.clone(), item.clamp_value(value));
        // 立刻落到物理上：重建这台车的 Jolt 车辆（handle 不变，节点照常工作），
        // 玩家在车库拖完滑杆/套用 AI 参考就能直接感受到变化。出库锁定后
        // 上面的 `setup_locked` 已经把这里挡掉了。
        self.apply_setup_to_vehicle(index);
        true
    }

    /// 把 `car_setups[car_index]` 应用到运行中的那台车：重建 Jolt 车辆与车身，
    /// `VehicleBody` 节点的 handle 保持不变。互操作细节见
    /// [`vettura_world::World::apply_vehicle_setup`]。
    fn apply_setup_to_vehicle(&mut self, car_index: usize) -> bool {
        let Some(handle) = self
            .vehicles
            .get(car_index)
            .and_then(|vehicle| vehicle.bind().handle())
        else {
            return false;
        };
        let Some(setup) = self.car_setups.get(car_index).cloned() else {
            return false;
        };
        let enums = self
            .car_setup_enums
            .get(car_index)
            .cloned()
            .unwrap_or_default();
        let Some(world) = self.world.as_mut() else {
            return false;
        };
        match world.apply_vehicle_setup(handle, &setup, &enums) {
            Ok(()) => true,
            Err(error) => {
                godot_error!("WorldBody: apply setup failed: {error}");
                false
            }
        }
    }

    /// 该车是否已锁定调校（出库后为 `true`）。
    #[func]
    pub fn setup_locked(&self, car_index: i64) -> bool {
        self.race
            .as_ref()
            .is_some_and(|race| race.setup_locked(car_index.max(0) as usize))
    }

    /// 出库锁定的调校摘要（16 位十六进制）；未锁定返回空串。
    /// 联机时服务端用它比对"正赛 setup == 排位出库 setup"。
    #[func]
    pub fn locked_setup_digest(&self, car_index: i64) -> GString {
        let Some(race) = self.race.as_ref() else {
            return GString::new();
        };
        race.locked_setup(car_index.max(0) as usize)
            .map_or_else(GString::new, |(setup, enums)| {
                GString::from(vettura_physics::setup_digest_hex(setup, enums).as_str())
            })
    }

    /// 当前调校的语义摘要（16 位十六进制），供联机比对。
    #[func]
    pub fn setup_digest(&self, car_index: i64) -> GString {
        let index = car_index.max(0) as usize;
        let setup = self.car_setups.get(index).cloned().unwrap_or_default();
        let enums = self.car_setup_enums.get(index).cloned().unwrap_or_default();
        GString::from(vettura_physics::setup_digest_hex(&setup, &enums).as_str())
    }

    // ---------------------------------------------------------------- 周末

    /// 选择周末清单（`weekend_plans()` 的取值）。空字符串 = 单节模式。
    #[func]
    pub fn set_weekend(&mut self, id: GString) -> bool {
        let id = id.to_string();
        if id.is_empty() {
            self.weekend_id.clear();
            return true;
        }
        // 先查内置再查 `<软件根目录>/config/weekends`——自定义清单和内置清单
        // 用同一套校验。
        match weekend::load_plan(&id) {
            Ok(_) => {
                self.weekend_id = id;
                true
            }
            Err(error) => {
                godot_warn!("WorldBody.set_weekend: {error}");
                false
            }
        }
    }

    #[func]
    pub fn weekend(&self) -> GString {
        GString::from(self.weekend_id.as_str())
    }

    /// 全部可用周末清单 id：内置 + `<根>/config/weekends/*.toml`（设置页下拉用）。
    #[func]
    pub fn weekend_plans(&self) -> PackedStringArray {
        PackedStringArray::from(
            weekend::plan_ids()
                .into_iter()
                .map(|id| GString::from(id.as_str()))
                .collect::<Vec<_>>(),
        )
    }

    /// 开始周末：建 `Weekend`、摆第一节的发车格、起一场**未 arm** 的赛会。
    ///
    /// 调用方（`drive.gd`）随后走倒计时，再 `arm_race()`。
    #[func]
    pub fn start_weekend(&mut self) -> bool {
        if self.ai_line.is_none() {
            godot_warn!("WorldBody.start_weekend: no ai line");
            return false;
        }
        if self.vehicles.is_empty() {
            return false;
        }
        if self.weekend_id.is_empty() {
            godot_warn!("WorldBody.start_weekend: 没有选择清单");
            return false;
        }
        let entries: Vec<u16> = (0..self.vehicles.len() as u16).collect();
        let run = match WeekendRun::new(&self.weekend_id, entries) {
            Ok(run) => run,
            Err(error) => {
                godot_error!("WorldBody.start_weekend: {error}");
                return false;
            }
        };
        self.weekend = Some(run);
        self.start_weekend_session()
    }

    /// 用当前周末的 `SessionSetup` 建赛会并摆格。返回 `false` 时周末状态保留。
    fn start_weekend_session(&mut self) -> bool {
        let Some(run) = self.weekend.as_ref() else {
            return false;
        };
        let setup = run.setup().clone();
        if !self.arrange_grid_slice(&setup.grid) {
            godot_warn!("WorldBody: 发车格摆不下 {}", setup.grid.len());
        }
        // parc fermé：本节策略要求继承时，把上一节出库快照应用到当前调校。
        if setup.setup_policy != vettura_race_weekend::SetupPolicy::Free {
            let inherited = self.inherited_setups.clone();
            let inherited_enums = self.inherited_enums.clone();
            for (index, target) in self.car_setups.iter_mut().enumerate() {
                if let Some(Some(source)) = inherited.get(index) {
                    *target = source.clone();
                }
            }
            for (index, target) in self.car_setup_enums.iter_mut().enumerate() {
                if let Some(Some(source)) = inherited_enums.get(index) {
                    *target = source.clone();
                }
            }
        }
        // 继承/沿用下来的调校要落到物理上（车已生成的情况下）。
        for index in 0..self.vehicles.len() {
            self.apply_setup_to_vehicle(index);
        }
        let start_mode = match setup.start_mode {
            vettura_race_weekend::StartMode::Standing => StartMode::Standing,
            vettura_race_weekend::StartMode::Rolling => StartMode::Rolling,
            vettura_race_weekend::StartMode::PitLane => {
                // 逐车放出需要运行时重定位车辆，world 目前没有这个接口；
                // 暂按滚动起步运行，并明确告知，不静默降级。
                godot_warn!("WorldBody: pit_lane 起步的逐车放出尚未实现，本局按滚动起步运行");
                StartMode::PitLane
            }
        };
        self.begin_race(
            &setup.ruleset,
            setup.config,
            false,
            start_mode,
            setup.formation_laps,
            setup.lights_delay_s as f32,
            setup.lock_at != vettura_race_weekend::LockAt::Never,
        )
    }

    /// 是否有周末在跑（不是「选了清单但还没开工」）。
    #[func]
    pub fn weekend_active(&self) -> bool {
        self.weekend.is_some()
    }

    /// 清单摘要（`schema/id/revision/digest`），联机握手与「上传这份清单」用。
    ///
    /// `digest` 是 16 位十六进制字符串——GDScript 的 int 是有符号 64 位，装不下 u64。
    /// 未知 id 返回空字典。
    #[func]
    pub fn weekend_stamp(&self, id: GString) -> Dictionary<Variant, Variant> {
        match weekend::stamp(&id.to_string()) {
            Ok(info) => info,
            Err(error) => {
                godot_warn!("WorldBody.weekend_stamp: {error}");
                Dictionary::new()
            }
        }
    }

    /// 导出清单的原始 TOML（含注释）。发给别人 / 上传服务端用。
    #[func]
    pub fn weekend_toml(&self, id: GString) -> GString {
        match weekend::source(&id.to_string()) {
            Ok(text) => GString::from(text.as_str()),
            Err(error) => {
                godot_warn!("WorldBody.weekend_toml: {error}");
                GString::new()
            }
        }
    }

    /// 导入一份清单文件（绝对路径、`res://`、`user://` 都行），落到
    /// `<根>/config/weekends/<id>.toml`。
    ///
    /// 校验不过、id 非法、撞内置 id 都返回 `false` 并打印原因；不会留下半个文件。
    #[func]
    pub fn import_weekend(&mut self, source: GString) -> bool {
        let path = native_path(&source);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                godot_warn!("WorldBody.import_weekend: 读不到 {path}：{error}");
                return false;
            }
        };
        match weekend::install(&text, "") {
            Ok(id) => {
                godot_print!("WorldBody: weekend `{id}` imported from {path}");
                true
            }
            Err(error) => {
                godot_warn!("WorldBody.import_weekend: {error}");
                false
            }
        }
    }

    /// 导入一份赛规：`source` 可以是**整个赛规包目录**（`ruleset.toml` + Lua）
    /// 或单个 `.toml`。落到 `<软件根目录>/config/rulesets/<id>/`。
    ///
    /// 返回 false 有两种情况，warn 里能分清：格式不合法 / 导入成功但带 Lua
    /// 脚本（当前版本没有脚本运行时，选中会被拒绝加载）。
    #[func]
    pub fn import_ruleset(&mut self, source: GString) -> bool {
        match ruleset::install_from_path(&source) {
            Ok(id) => {
                godot_print!("WorldBody: ruleset `{id}` imported");
                true
            }
            Err(error) => {
                godot_warn!("WorldBody.import_ruleset: {error}");
                false
            }
        }
    }

    /// 删掉一份自定义赛规；内置的删不掉（返回 false 并 warn）。
    #[func]
    pub fn remove_ruleset(&mut self, id: GString) -> bool {
        match ruleset::remove(&id.to_string()) {
            Ok(removed) => removed,
            Err(error) => {
                godot_warn!("WorldBody.remove_ruleset: {error}");
                false
            }
        }
    }

    /// 安装服务端下发的清单。`digest` 是服务端给的 16 位十六进制摘要，空 = 不比对。
    ///
    /// 这是联机同步的入口：服务端存整份 TOML + 摘要，客户端装上后用
    /// `weekend_stamp()` 复核，再 `set_weekend(id)` 开局。
    #[func]
    pub fn install_weekend_toml(&mut self, text: GString, digest: GString) -> bool {
        match weekend::install(text.to_string().as_str(), digest.to_string().as_str()) {
            Ok(id) => {
                godot_print!("WorldBody: weekend `{id}` installed");
                true
            }
            Err(error) => {
                godot_warn!("WorldBody.install_weekend_toml: {error}");
                false
            }
        }
    }

    /// 删除一份自定义清单；内置清单删不掉。
    #[func]
    pub fn delete_weekend(&mut self, id: GString) -> bool {
        let id = id.to_string();
        match weekend::remove(&id) {
            Ok(removed) => {
                // 删掉正在选中的清单时把选择也清掉，免得下一次开局拿到「未知清单」。
                if removed && self.weekend_id == id {
                    self.weekend_id.clear();
                }
                removed
            }
            Err(error) => {
                godot_warn!("WorldBody.delete_weekend: {error}");
                false
            }
        }
    }

    /// 本节是否已经结算、等 `weekend_advance()`。
    #[func]
    pub fn weekend_ready(&self) -> bool {
        self.weekend.as_ref().is_some_and(WeekendRun::is_ready)
    }

    /// 本节距离可以开赛还有多少秒；`-1` = 没有时间约束（或没有周末）。
    ///
    /// 只读这个，别在 GDScript 里自己减时间——清单里的时刻是绝对时间，
    /// 联机时会被服务端改写。
    #[func]
    pub fn weekend_opens_in(&self) -> f64 {
        self.weekend
            .as_ref()
            .and_then(WeekendRun::opens_in)
            .map_or(-1.0, |left| left as f64)
    }

    /// 服务端权威地指定本节开赛时刻（Unix 秒）；`0` = 回到清单里的规则。
    ///
    /// 联机时服务端算一次「几点开」，广播给所有客户端，各自调这个覆盖本地推算
    /// ——不然每台机器的「上一节结束时刻」都不同，就没人同时发车。
    #[func]
    pub fn set_weekend_opens_at(&mut self, unix: i64) {
        if let Some(run) = self.weekend.as_mut() {
            run.set_opens_at((unix > 0).then_some(unix));
        }
    }

    /// 周末进度字典，`race_info.weekend` 就是它。没有周末时返回 `{"active": false}`。
    #[func]
    pub fn weekend_info(&self) -> Dictionary<Variant, Variant> {
        match self.weekend.as_ref() {
            Some(run) => {
                let mut info = run.info();
                info.set("active", true);
                info
            }
            None => {
                let mut info = Dictionary::new();
                info.set("active", false);
                info
            }
        }
    }

    /// 跳过本节：按当前名次直接结算，不跑完。
    ///
    /// 练习赛/测试常用，也是无头冒烟测试推进周末的入口。已结算时返回 `false`。
    #[func]
    pub fn skip_weekend_session(&mut self) -> bool {
        let Some(run) = self.weekend.as_mut() else {
            return false;
        };
        if run.is_ready() {
            return false;
        }
        let Some(race) = self.race.as_ref() else {
            return false;
        };
        // 还没发车时 `RaceControl` 一帧都没收到，视图里没有车——按发车格顺序记。
        let view = race.view();
        let recorded = if view.cars.is_empty() {
            run.skip()
        } else {
            run.finish(&view)
        };
        match recorded {
            Ok(progress) => {
                godot_print!("WorldBody: weekend session skipped ({progress:?})");
                true
            }
            Err(error) => {
                godot_error!("WorldBody.skip_weekend_session: {error}");
                false
            }
        }
    }

    /// 重跑当前这一节：重新摆格、重开赛会（**未 arm**），周末进度不变。
    ///
    /// 「重置」按钮用。已经结算完的节不再重跑——那会让结果和赛会状态对不上。
    #[func]
    pub fn restart_weekend_session(&mut self) -> bool {
        let Some(run) = self.weekend.as_ref() else {
            return false;
        };
        if run.is_ready() {
            return false;
        }
        self.start_weekend_session()
    }

    /// 结算完本节之后推进到下一节/下一段；周末跑完则返回 `false` 并清空赛会。
    ///
    /// 新赛会是**未 arm** 的：调用方要重新走倒计时，再 `arm_race()`。
    #[func]
    pub fn weekend_advance(&mut self) -> bool {
        let Some(run) = self.weekend.as_mut() else {
            return false;
        };
        // 换节前先把上一节锁定的出库调校存下来，供下一节继承（parc fermé）。
        if let Some(race) = self.race.as_ref() {
            self.inherited_setups = (0..self.vehicles.len())
                .map(|i| race.locked_setup(i).map(|(setup, _)| setup.clone()))
                .collect();
            self.inherited_enums = (0..self.vehicles.len())
                .map(|i| race.locked_setup(i).map(|(_, enums)| enums.clone()))
                .collect();
        }
        match run.advance() {
            Ok(Some(_)) => self.start_weekend_session(),
            Ok(None) => {
                godot_print!("WorldBody: weekend complete ({})", run.plan_id());
                self.race = None;
                self.weekend = None;
                false
            }
            Err(error) => {
                // 「还没到开赛时刻」是正常状态，不是错误。
                godot_warn!("WorldBody.weekend_advance: {error}");
                false
            }
        }
    }

    /// 按给定顺序摆车：`order[i]` 是第 i 个发车格上的车（索引即 `CarId`）。
    ///
    /// 顺便把每辆车的 `initial_pose` 改成新格位——不然玩家按「重置」会被送
    /// 回原来的位置，下一节就乱了。
    #[func]
    pub fn arrange_grid(&mut self, order: PackedInt32Array) -> bool {
        let order: Vec<u16> = order
            .as_slice()
            .iter()
            .map(|car| (*car).clamp(0, i32::from(u16::MAX)) as u16)
            .collect();
        self.arrange_grid_slice(&order)
    }

    fn arrange_grid_slice(&mut self, order: &[u16]) -> bool {
        if self.grid_poses.is_empty() || self.vehicles.is_empty() {
            return false;
        }
        // 晋级后参赛车会变少：只摆名单里的，其余留在原地（等价于「已淘汰」）。
        if order.is_empty() || order.len() > self.vehicles.len() {
            return false;
        }
        let slots = self.grid_poses.len();
        let mut seen = vec![false; self.vehicles.len()];
        let mut moves = Vec::with_capacity(order.len());
        for (slot, car) in order.iter().enumerate() {
            let index = *car as usize;
            if index >= self.vehicles.len() || seen[index] || slot >= slots {
                return false;
            }
            seen[index] = true;
            moves.push((index, self.grid_poses[slot]));
        }
        for (index, pose) in moves {
            let Some(handle) = self.vehicles[index].bind().handle() else {
                return false;
            };
            self.vehicles[index].bind_mut().set_initial_pose(pose);
            if let Some(world) = self.world.as_mut()
                && let Err(error) = world.reset_vehicle(handle, pose)
            {
                godot_error!("WorldBody.arrange_grid: {error}");
                return false;
            }
        }
        true
    }

    /// 选择本地赛会用哪份赛规（`arcade` / `gt3` / `f1-2026`）。
    ///
    /// 在 `start_race` 之前调用；未知 id 返回 `false` 并保持原设置。
    #[func]
    pub fn set_race_ruleset(&mut self, id: GString) -> bool {
        let id = id.to_string();
        let rules = match ruleset::load(&id) {
            Ok(rules) => rules,
            Err(error) => {
                godot_warn!("WorldBody.set_race_ruleset: {error}");
                return false;
            }
        };
        // 用到脚本就当场编译一遍：坏包在**选择时**就报出来，而不是等开赛后
        // `RaceSession::new` 才炸（那时玩家已经在赛道上了）。
        if vettura_race_control::uses_scripts(&rules)
            && let Err(error) = vettura_race_control::ScriptHost::new(&rules)
        {
            godot_warn!("WorldBody.set_race_ruleset: {error}");
            return false;
        }
        self.race_ruleset = id;
        true
    }

    /// 选择本地赛会的会话类型：`practice` / `qualifying` / `race` / `sprint`。
    ///
    /// 必须在 `start_race` 之前调用。排位赛里赛道边界只删圈时、不罚时，
    /// 名次表也改成圈速榜——这些差别全部来自这一项。
    #[func]
    pub fn set_race_session(&mut self, kind: GString) -> bool {
        match kind
            .to_string()
            .parse::<vettura_race_control::SessionKind>()
        {
            Ok(parsed) => {
                self.race_session_kind = parsed;
                true
            }
            Err(message) => {
                godot_warn!("WorldBody.set_race_session: {message}");
                false
            }
        }
    }

    /// 全部可用赛制（设置页下拉用）。
    #[func]
    pub fn race_session_kinds(&self) -> PackedStringArray {
        PackedStringArray::from(
            vettura_race_control::SessionKind::ALL
                .iter()
                .map(|kind| GString::from(kind.as_str()))
                .collect::<Vec<_>>(),
        )
    }

    /// 当前会话类型。
    #[func]
    pub fn race_session(&self) -> GString {
        GString::from(self.race_session_kind.as_str())
    }

    /// 当前赛规 id 与可用列表，给设置页做下拉。
    #[func]
    pub fn race_ruleset(&self) -> GString {
        GString::from(if self.race_ruleset.is_empty() {
            "gt3"
        } else {
            self.race_ruleset.as_str()
        })
    }

    /// 全部可用赛规 id：内置 + `config/rulesets/<id>/`（也认摊平的 `<id>.toml`）。
    ///
    /// 这里列的是已安装的包（含脚本损坏或 id 与目录名不一致的包）；可用性由
    /// [`Self::set_race_ruleset`] 在选中时报出具体原因。
    #[func]
    pub fn race_rulesets(&self) -> PackedStringArray {
        PackedStringArray::from(
            ruleset::ids()
                .iter()
                .map(|id| GString::from(id.as_str()))
                .collect::<Vec<_>>(),
        )
    }

    /// 结束本地赛会，回到自由驾驶。周末状态一起丢掉。
    #[func]
    pub fn stop_race(&mut self) {
        self.race = None;
        self.weekend = None;
    }

    /// 外部赛会接口：服务器或自动化脚本把完整的 `race_info` 字典推给 HUD。
    ///
    /// 这是「赛会」与「HUD」之间唯一的契约。字典字段与 [`Self::race_info`] 一致
    /// （`active/phase/sectors/player/standings/events/...`）；推送后 `race_info()`
    /// 优先返回它，HUD 不需要知道旗帜是本地判定还是网络来的。
    #[func]
    pub fn set_race_feed(&mut self, info: Dictionary<Variant, Variant>) {
        self.external_race = Some(info);
    }

    #[func]
    pub fn clear_race_feed(&mut self) {
        self.external_race = None;
    }

    /// HUD 读取赛会状态的唯一入口；没有赛会时返回 `{"active": false}`。
    #[func]
    pub fn race_feed_active(&self) -> bool {
        self.external_race
            .as_ref()
            .is_some_and(|info| info.get("active").is_some())
            || self.race.as_ref().is_some_and(RaceSession::is_active)
    }

    #[func]
    pub fn race_active(&self) -> bool {
        self.race.as_ref().is_some_and(RaceSession::is_active)
    }

    /// 本帧赛会快照，HUD 每 0.1 s 读一次。
    #[func]
    pub fn race_info(&self) -> Dictionary<Variant, Variant> {
        if let Some(info) = self.external_race.as_ref() {
            return info.clone();
        }
        let Some(race) = self.race.as_ref() else {
            let mut info = Dictionary::new();
            info.set("active", false);
            return info;
        };
        let mut info = race.info(self.player_index());
        // 周末进度挂在同一份字典里：HUD 只认一个入口，不用关心赛制来自哪。
        let weekend = self.weekend_info();
        info.set("weekend", &weekend);
        info
    }

    fn player_index(&self) -> Option<usize> {
        let handle = self.primary?;
        self.vehicles
            .iter()
            .position(|vehicle| vehicle.bind().handle() == Some(handle))
    }

    /// 每帧推进赛会：采样 → 引擎 → 进站服务与 AI 进站决策。
    ///
    /// 采样是「事实」：位置、朝向、速度、四轮出界、进站线投影、碰撞。圈数与
    /// 累计进度在这里算，因为引擎只认「自起跑起的累计距离」。
    fn update_race(&mut self, dt: f32) {
        let Some(mut race) = self.race.take() else {
            return;
        };
        let (samples, handles, contacts) = {
            let Some(world) = self.world.as_ref() else {
                self.race = Some(race);
                return;
            };
            let Some(line) = self.ai_line.as_ref() else {
                self.race = Some(race);
                return;
            };
            let table = world.surface_map().table();
            let impacts = world.impacts();
            if impacts.len() < self.race_impact_cursor {
                self.race_impact_cursor = 0;
            }
            let fresh = &impacts[self.race_impact_cursor..];
            self.race_impact_cursor = impacts.len();

            let mut samples = Vec::with_capacity(self.vehicles.len());
            let mut handles = Vec::with_capacity(self.vehicles.len());
            for (index, vehicle) in self.vehicles.iter().enumerate() {
                let Some(handle) = vehicle.bind().handle() else {
                    handles.push(None);
                    samples.push(Sample::empty());
                    continue;
                };
                handles.push(Some(handle));
                let Some(snapshot) = world.snapshot(handle) else {
                    samples.push(Sample::empty());
                    continue;
                };
                let position = snapshot.reference_position;
                let projection = line.project(position);
                let along = projection.as_ref().map_or(0.0, |p| p.along_m);
                let lateral = projection.as_ref().map_or(0.0, |p| p.lateral_m);
                let mut wheels_off = 0u8;
                for wheel in &snapshot.wheels {
                    let on_track = table.get(wheel.surface).is_none_or(|properties| {
                        matches!(
                            properties.kind,
                            SurfaceKind::Asphalt | SurfaceKind::Concrete | SurfaceKind::Curb
                        )
                    });
                    if wheel.contact && !on_track {
                        wheels_off += 1;
                    }
                }
                let mut pit_progress = None;
                if let Some(pit) = self.pit_line.as_ref() {
                    let hint = self.pit_hints.get(index).copied().flatten();
                    if let Some(projection) = pit.project_near(position, hint, 96) {
                        self.pit_hints[index] = Some(projection.index);
                        let pit_length = pit.lap_length_m();
                        if projection.distance_m <= 8.0
                            && projection.along_m > 2.0
                            && projection.along_m < pit_length - 2.0
                        {
                            pit_progress = Some((projection.along_m / pit_length).clamp(0.0, 1.0));
                        }
                    }
                }
                let forward = snapshot.orientation * glam::Vec3::new(0.0, 0.0, -1.0);
                // 离出生点的水平距离：围场"出库"的空间判据。
                let spawn = self.vehicles[index].bind().initial_pose().position;
                let from_spawn_m = (position.x - spawn.x).hypot(position.z - spawn.z);
                samples.push(Sample {
                    position,
                    forward,
                    speed_mps: snapshot.speed_mps,
                    half_width_m: self.vehicles[index].bind().body_half_width(),
                    along_m: along,
                    lateral_m: lateral,
                    wheels_off,
                    pit_progress,
                    from_spawn_m,
                    tyre_wear: snapshot.tyre_wear.iter().copied().fold(0.0f32, f32::max),
                });
            }

            // 接触：只认两车之间的碰撞，索引即车辆下标。
            let mut contacts = Vec::new();
            for impact in fresh {
                let (Some(a), Some(b)) = (impact.a.vehicle(), impact.b.vehicle()) else {
                    continue;
                };
                let left = handles.iter().position(|handle| *handle == Some(a));
                let right = handles.iter().position(|handle| *handle == Some(b));
                if let (Some(left), Some(right)) = (left, right) {
                    contacts.push((left, right, impact.severity));
                }
            }
            (samples, handles, contacts)
        };

        // 赛程窗口到点（转播、日落、赛道关闭）：提前挥格旗，按当时名次结算。
        // 放在 `update` 之前，这样同一帧就进格旗阶段，AI 立刻收油。
        if let Some(run) = self.weekend.as_ref()
            && run.window_closed()
        {
            race.force_checkered();
        }

        // 围场锁定：车驶出车库（在赛道上且离出生点 > 2 m）那一刻快照调校。
        // 放在 update 之前，锁定与位移同帧生效。
        let exits = race.detect_garage_exits(&samples, 2.0);
        for index in exits {
            let setup = self.car_setups.get(index).cloned().unwrap_or_default();
            let enums = self.car_setup_enums.get(index).cloned().unwrap_or_default();
            if race.lock_setup(index, &setup, &enums) {
                godot_print!("WorldBody: car {index} left garage, setup locked");
            }
        }

        race.update(&samples, &contacts, dt);
        let services = race.take_services();

        // 周末：本节格旗并过了结算窗口 → 把赛会视图交给 `Weekend::finish_view`。
        // 只登记一次；下一节要等调用方（`drive.gd`）走完提示再 `weekend_advance()`。
        if race.is_over()
            && let Some(run) = self.weekend.as_mut()
            && !run.is_ready()
        {
            let view = race.view();
            match run.finish(&view) {
                Ok(progress) => godot_print!(
                    "WorldBody: weekend session {:?} recorded at {:?}",
                    run.setup().session,
                    progress
                ),
                Err(error) => godot_error!("WorldBody: weekend finish failed: {error}"),
            }
        }

        // AI 进站：磨损过半且还剩至少 3 圈时申请一次；接近入口后切到进站线驾驶。
        if let Some(pit) = self.pit_line.as_ref() {
            let entry = pit.points().first().map(|point| point.position);
            for index in 1..handles.len() {
                if race.finished(index) || race.retired(index) {
                    self.pit_mode[index] = false;
                    continue;
                }
                if !race.pit_requested(index)
                    && !race.in_pit(index)
                    && race.lap(index) + 3 < race.total_laps()
                    && let Some(sample) = samples.get(index)
                    && sample.tyre_wear > 0.55
                {
                    race.request_pit(index);
                }
                let near_entry = entry.is_some_and(|start| {
                    handles[index]
                        .and_then(|handle| {
                            self.world.as_ref().and_then(|world| world.snapshot(handle))
                        })
                        .is_some_and(|snapshot| snapshot.reference_position.distance(start) < 140.0)
                });
                if (race.pit_requested(index) && near_entry) || race.in_pit(index) {
                    self.pit_mode[index] = true;
                }
                if race.pit_serviced(index) && !race.in_pit(index) {
                    self.pit_mode[index] = false;
                }
            }
        }

        let player_invalid = self
            .player_index()
            .is_some_and(|index| race.lap_invalid(index));
        self.race = Some(race);
        if player_invalid && let Some(timer) = self.lap_timer.as_mut() {
            timer.invalidate_current_lap();
        }
        if let Some(world) = self.world.as_mut() {
            for index in services {
                if let Some(handle) = handles.get(index).copied().flatten() {
                    let _ = world.set_fuel_fraction(handle, 1.0);
                    let _ = world.reset_tyres(handle);
                    godot_print!("WorldBody: pit service complete for car {}", index);
                }
            }
        }
    }

    /// 让 AI 沿赛道线驾驶第 `index` 辆车，返回 `[油门, 刹车, 转向]`。
    ///
    /// - 返回空数组表示这条赛道没有 `fast_lane.ai`、车辆不存在或还没接上物理；
    /// - `AiDriver` 是有状态的纯追踪控制器：每次调用都以上一帧结束时的车辆位置
    ///   为准，所以调用顺序就是时间顺序，每帧调用一次即可；
    /// - 转向为 `-1..=1`，正数向左。
    #[func]
    pub fn ai_controls(&mut self, index: i64) -> PackedFloat32Array {
        let Some(world) = self.world.as_ref() else {
            return PackedFloat32Array::new();
        };
        // 湿地下 AI 必须按湿胎规划：路面的干湿插值 + 全局抓地倍率。
        let surface_grip = world.weather().road_grip_factor();
        let Some(vehicle) = self.vehicles.get(index.max(0) as usize) else {
            return PackedFloat32Array::new();
        };
        let Some(handle) = vehicle.bind().handle() else {
            return PackedFloat32Array::new();
        };
        let Some(view) = world.vehicle(handle) else {
            return PackedFloat32Array::new();
        };
        // AI 司机必须看见其他车：把其余车辆的位置与世界速度喂给它（按距离
        // 排序，`AiDriver` 只保留最近的一批）。以前这里从不调用 `set_traffic`，
        // 多车同场时 AI 完全是瞎的——只会沿理想线开进前车。
        let ego_position = view.snapshot.reference_position;
        let mut traffic: Vec<vettura_world::AiTraffic> = Vec::with_capacity(self.vehicles.len());
        for other in &self.vehicles {
            let Some(other_handle) = other.bind().handle() else {
                continue;
            };
            if other_handle == handle {
                continue;
            }
            let Some(snapshot) = world.snapshot(other_handle) else {
                continue;
            };
            traffic.push(vettura_world::AiTraffic::with_velocity(
                snapshot.reference_position,
                snapshot.linear_velocity,
            ));
        }
        traffic.sort_by(|a, b| {
            let da = a.position.distance_squared(ego_position);
            let db = b.position.distance_squared(ego_position);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        });
        // 避让横移与脱困计时按物理帧步长积分。
        let ai_dt = 1.0
            / godot::classes::Engine::singleton()
                .get_physics_ticks_per_second()
                .max(1) as f32;
        // 优先用这辆车自己的司机；旧场景（单 AI）或还没建 driver 时退回共享实例。
        let slot = index.max(0) as usize;
        let in_pit_mode =
            self.pit_mode.get(slot).copied().unwrap_or(false) && self.pit_line.is_some();
        let mut input = if in_pit_mode {
            if self.pit_drivers.get(slot).is_some_and(Option::is_none)
                && let Some(line) = self.pit_line.clone()
            {
                self.pit_drivers[slot] = Some(AiDriver::with_tuning(
                    line,
                    vettura_world::AiDriverTuning {
                        max_speed_mps: 14.0,
                        ..vettura_world::AiDriverTuning::default()
                    },
                ));
            }
            let Some(driver) = self.pit_drivers.get_mut(slot).and_then(Option::as_mut) else {
                return PackedFloat32Array::new();
            };
            driver.set_surface_grip(surface_grip.max(0.8));
            driver.set_update_dt(ai_dt);
            driver.set_traffic(&traffic);
            let mut pit_input = driver.update_view(view);
            if view.snapshot.speed_mps > 14.0 {
                pit_input.throttle = 0.0;
                pit_input.brake = pit_input.brake.max(0.55);
            }
            if let Some(race) = self.race.as_ref() {
                let progress = race.pit_progress(slot);
                if race.in_pit(slot)
                    && progress > 0.50
                    && progress < 0.78
                    && !race.pit_serviced(slot)
                {
                    pit_input.throttle = 0.0;
                    pit_input.brake = 1.0;
                }
            }
            pit_input
        } else {
            let driver = if self.ai_drivers.get(slot).is_some_and(|slot| slot.is_some()) {
                self.ai_drivers[slot].as_mut().expect("checked above")
            } else if let Some(driver) = self.ai.as_mut() {
                driver
            } else {
                return PackedFloat32Array::new();
            };
            driver.set_surface_grip(surface_grip);
            driver.set_update_dt(ai_dt);
            driver.set_traffic(&traffic);
            driver.update_view(view)
        };
        // 赛会限速：编队圈 / 黄旗 / VSC / 进站 / 完赛。
        // 玩家自己承担踏板，AI 直接按规则收油。
        if let Some(race) = self.race.as_ref() {
            let pace = race.pace_scale(slot);
            let formation_limit = race.formation_speed_limit_mps();
            let limit = race.speed_limit_mps(slot).or(formation_limit);
            if let Some(limit) = limit {
                if input.throttle > 0.0 && f64::from(view.snapshot.speed_mps) > limit + 2.0 {
                    input.throttle = 0.0;
                    input.brake = input.brake.max(0.55);
                } else if input.throttle > 0.0 {
                    input.throttle *= pace;
                }
            } else if pace < 1.0 {
                input.throttle *= pace;
            }
            if race.finished(slot) || race.retired(slot) || race.is_over() {
                input.throttle = 0.0;
                input.brake = 1.0;
            }
        }
        PackedFloat32Array::from(vec![input.throttle, input.brake, input.steering])
    }

    /// AI 线采样点（Vettura 物理帧），供 HUD 画小地图 / 雷达。
    ///
    /// `step` 是采样间隔（>=1）；`step = 8` 时一条 5 km 赛道约 500 个点，
    /// 足够画 600 px 的小地图。没有 `fast_lane.ai` 时返回空数组。
    #[func]
    pub fn ai_line_points(&self, step: i64) -> PackedVector3Array {
        let Some(line) = self.ai_line.as_ref() else {
            return PackedVector3Array::new();
        };
        let step = step.max(1) as usize;
        let mut points = PackedVector3Array::new();
        for point in line.points().iter().step_by(step) {
            let p = point.position;
            points.push(Vector3::new(p.x, p.y, p.z));
        }
        points
    }

    /// AI 线一圈长度，米。没有 AI 线时为 `0`。
    #[func]
    pub fn ai_line_length(&self) -> f32 {
        self.ai_line
            .as_ref()
            .map_or(0.0, |line| line.lap_length_m())
    }

    /// 世界坐标在 AI 线上的进度，`0..=1`（沿赛道方向）。
    ///
    /// 用于 HUD 名次 / 车距：`laps + progress` 越大越靠前。投不到线上
    /// （车飞出赛道很远）时返回 `-1`。
    #[func]
    pub fn track_progress(&self, position: Vector3) -> f32 {
        let Some(line) = self.ai_line.as_ref() else {
            return -1.0;
        };
        let length = line.lap_length_m();
        if length <= 0.0 {
            return -1.0;
        }
        let projection = line.project(glam::Vec3::new(position.x, position.y, position.z));
        projection.map_or(-1.0, |p| (p.along_m / length).clamp(0.0, 1.0))
    }

    /// 把 `index` 号车放到比赛温度：发动机/机油到工作温度，轮胎到最佳抓地温度，
    /// 刹车片到最佳效率温度。
    ///
    /// 商业竞速游戏的 AI 永远从这个状态出发——发车格上它前面已经跑过暖胎圈。
    /// 不暖胎的代价实测极大：这台 F1 在冷机下只有 55% 功率、变速箱还会因为冷胎
    /// 高滑移拒绝升挡，圈速直接慢 20% 以上。要建模暖胎过程就让他自己跑几分钟。
    #[func]
    pub fn warm_up_vehicle(&mut self, index: i64) -> bool {
        let Some(world) = self.world.as_mut() else {
            return false;
        };
        let Some(vehicle) = self.vehicles.get(index.max(0) as usize) else {
            return false;
        };
        let Some(handle) = vehicle.bind().handle() else {
            return false;
        };
        world.warm_up_vehicle(handle).is_ok()
    }

    /// 当前 AI 难度档位（AC 的 AI level），`0..=110`。
    ///
    /// 没有 AI 司机（赛道没有 `fast_lane.ai`）时返回默认档。
    #[func]
    pub fn ai_skill(&self) -> i64 {
        self.ai
            .as_ref()
            .map_or(DEFAULT_AI_SKILL.round() as i64, |driver| {
                driver.skill().round() as i64
            })
    }

    /// 运行时切换 AI 难度档位（AC 的 AI level）：`0`（新手）～ `110`（Pro）。
    ///
    /// 它缩放的是司机的能力而不是车的性能：抓地使用率、刹车时机、预瞄距离、
    /// 方向盘可用行程、贴线精度、避让幅度。`110` 是 AC 社区里那个抓地超出
    /// 物理极限的「不可战胜」档。
    #[func]
    pub fn set_ai_skill(&mut self, skill: i64) {
        if let Some(driver) = self.ai.as_mut() {
            driver.set_skill(skill as f32);
        }
    }

    /// 当前 AI 外部配速倍率（默认 `1.0`）。
    #[func]
    pub fn ai_pace(&self) -> f32 {
        self.ai.as_ref().map_or(1.0, |driver| driver.tuning().pace)
    }

    /// 外部配速倍率（`0.5..=3.0`），乘在难度档位自带的配速上。
    ///
    /// 难度 110 自带约 1.65 的配速；再传 `1.2` 可到约 1.98，用于贴近人类圈速。
    #[func]
    pub fn set_ai_pace(&mut self, pace: f32) {
        if let Some(driver) = self.ai.as_mut() {
            driver.set_pace(pace);
        }
    }

    /// 当前进行中的圈速，秒。起点线尚未越过时为 `0`。
    #[func]
    pub fn lap_time_s(&self) -> f32 {
        self.lap_timer
            .as_ref()
            .map_or(0.0, |timer| timer.lap_time_s())
    }

    /// 上一个完成圈，秒；没有完成圈时为 `-1`（GDScript 侧好判断）。
    #[func]
    pub fn last_lap_s(&self) -> f32 {
        self.lap_timer
            .as_ref()
            .and_then(LapTimer::last_lap_s)
            .unwrap_or(-1.0)
    }

    /// 最快圈，秒；没有完成圈时为 `-1`。
    #[func]
    pub fn best_lap_s(&self) -> f32 {
        self.lap_timer
            .as_ref()
            .and_then(LapTimer::best_lap_s)
            .unwrap_or(-1.0)
    }

    /// 上一个完整圈是否是有效圈（没有倒车/离线cut）。
    #[func]
    pub fn last_lap_valid(&self) -> bool {
        self.lap_timer
            .as_ref()
            .is_some_and(LapTimer::was_last_lap_valid)
    }

    /// 已完成且计数的圈数。
    #[func]
    pub fn laps(&self) -> i64 {
        self.lap_timer
            .as_ref()
            .map_or(0, |timer| timer.laps() as i64)
    }

    /// 分段数量（含起点线那一段）。
    #[func]
    pub fn sector_count(&self) -> i64 {
        self.lap_timer
            .as_ref()
            .map_or(0, |timer| timer.sector_count() as i64)
    }

    /// 当前所在分段索引。
    #[func]
    pub fn current_sector(&self) -> i64 {
        self.lap_timer
            .as_ref()
            .map_or(0, |timer| timer.sector() as i64)
    }

    /// 进行中的圈里已经完成的分段用时。
    #[func]
    pub fn sector_times_s(&self) -> PackedFloat32Array {
        self.lap_timer
            .as_ref()
            .map(|timer| timer.sector_times_s().iter().copied().collect())
            .unwrap_or_default()
    }

    /// 上一个完整圈的分段用时。
    #[func]
    pub fn last_sector_times_s(&self) -> PackedFloat32Array {
        self.lap_timer
            .as_ref()
            .map(|timer| timer.last_sector_times_s().iter().copied().collect())
            .unwrap_or_default()
    }

    /// 计时清零（保留赛道与车辆）。
    #[func]
    pub fn reset_lap_timer(&mut self) {
        self.elapsed_s = 0.0;
        if let Some(timer) = self.lap_timer.as_mut() {
            timer.reset();
        }
    }

    /// 重新读取 `user://telemetry.cfg` 并立即生效（文件缺失则整体禁用）。
    ///
    /// 配置文件通常会被自动热更新（见 `physics_process` 里的 mtime 轮询），
    /// 这个方法给 GDScript 一个手动强制重载的入口。
    #[func]
    pub fn reload_telemetry_config(&mut self) {
        self.load_telemetry_config(true);
    }

    /// 运行时直接开关遥测（不改配置文件；下次热更新会以文件内容为准）。
    #[func]
    pub fn set_telemetry_enabled(&mut self, enabled: bool) {
        let mut config = self.telemetry.config().clone();
        config.enabled = enabled;
        self.telemetry.reconfigure(config);
    }

    /// 遥测当前是否启用（读的是生效中的配置）。
    #[func]
    pub fn is_telemetry_enabled(&self) -> bool {
        self.telemetry.config().enabled
    }

    /// 赛道表面高度（用于 Grass/Rain FX 的贴地采样）。
    ///
    /// 采样点用较高的 `y`，让 `SurfaceMap` 选择该 `(x,z)` 下方最高的三角形，
    /// 桥/坡道也适用。没有赛道或没有 mesh 表面时返回 `0.0`。
    #[func]
    pub fn surface_height_at(&self, x: f32, z: f32) -> f32 {
        self.world
            .as_ref()
            .and_then(|world| {
                world
                    .surface_map()
                    .sample_height(glam::Vec3::new(x, 10_000.0, z))
            })
            .unwrap_or(0.0)
    }

    /// 赛道表面类型名（`Asphalt` / `Grass` / `Gravel` …）。
    #[func]
    pub fn surface_kind_at(&self, x: f32, z: f32) -> GString {
        self.world
            .as_ref()
            .and_then(|world| {
                let map = world.surface_map();
                let sample = map.sample(glam::Vec3::new(x, 10_000.0, z));
                map.table()
                    .get(sample.surface)
                    .map(|properties| properties.kind.name())
            })
            .map(GString::from)
            .unwrap_or_default()
    }

    /// 一次查询同时拿到表面类型编号与高度，给 Grass/Rain FX 的高频采样用。
    ///
    /// 返回 `Vector2(kind_index, height_m)`，`kind_index` 对应
    /// `vettura_track::SurfaceKind::ALL` 的下标（Grass=3、Gravel=4、Sand=5、
    /// Dirt=6）；越界/无赛道返回 `x = -1`。比 `surface_kind_at()` +
    /// `surface_height_at()` 少一次跨语言调用，也不会为每个采样点分配字符串
    /// ——`GrassFX` 的回退路径每次重建会采样十几万个点。
    #[func]
    pub fn surface_sample_at(&self, x: f32, z: f32) -> Vector2 {
        let Some(world) = self.world.as_ref() else {
            return Vector2::new(-1.0, 0.0);
        };
        let map = world.surface_map();
        let point = glam::Vec3::new(x, 10_000.0, z);
        let (sample, height) = map.sample_surface_and_height(point);
        let kind = map
            .table()
            .get(sample.surface)
            .map_or(-1.0, |properties| properties.kind.index() as f32);
        Vector2::new(kind, height.unwrap_or(0.0))
    }

    /// 该点的积水深度（米）。
    #[func]
    pub fn water_depth_at(&self, x: f32, z: f32) -> f32 {
        self.world
            .as_ref()
            .map(|world| world.surface_map().sample(glam::Vec3::new(x, 10_000.0, z)))
            .map_or(0.0, |sample| sample.water_depth_m)
    }

    /// 当前物理天气快照（给 `WeatherVisuals.sync_from_world()` 用）。
    ///
    /// `sun` 是把 `sun_w_m2` 归一化到 `0..1`（1400 W/m² = 1），`rain` /
    /// `fog` / `wetness` 与 `track::Weather` 同名同量纲。
    #[func]
    pub fn get_weather(&self) -> Dictionary<Variant, Variant> {
        let weather = self
            .world
            .as_ref()
            .map(|world| world.weather())
            .unwrap_or_default();
        let mut dict = Dictionary::new();
        dict.set("wetness", weather.wetness);
        dict.set("rain", weather.rain_intensity);
        dict.set("rain_rate", weather.rain_rate_mm_h);
        dict.set("snow", weather.snow_fraction);
        dict.set("fog", weather.fog_density);
        dict.set("sun", (weather.sun_w_m2 / 1400.0).clamp(0.0, 1.0));
        dict.set("air_c", weather.air_temperature_c);
        dict.set("track_c", weather.track_temperature_c);
        dict.set("humidity", weather.relative_humidity);
        dict.set("pressure_hpa", weather.pressure_hpa);
        dict.set("hydrology", weather.hydrology_active);
        dict.set("grip_scale", weather.grip_scale);
        dict.set("puddle_fill", weather.puddle_fill);
        dict.set("snow_cover", weather.snow_cover);
        dict.set("wind_gust", weather.wind_gust_mps);
        dict.set("wind_gust_period", weather.wind_gust_period_s);
        dict.set(
            "wind",
            Vector3::new(weather.wind.x, weather.wind.y, weather.wind.z),
        );
        dict
    }

    /// 设置物理天气（与视觉天气系统 `WeatherVisuals.set_conditions()` 配对）。
    ///
    /// 只传需要改的键；缺省的沿用当前值。改动会立刻影响抓地力、滚阻与
    /// 赛道温度演化；想让画面同步请再调用 `WeatherVisuals.sync_from_world()`。
    #[func]
    pub fn set_weather(&mut self, params: Dictionary<Variant, Variant>) {
        let Some(world) = self.world.as_mut() else {
            return;
        };
        let mut weather = world.weather();
        if let Some(value) = params.get("wetness") {
            weather.wetness = value.to::<f64>() as f32;
        }
        if let Some(value) = params.get("rain") {
            weather.rain_intensity = value.to::<f64>() as f32;
        }
        if let Some(value) = params.get("fog") {
            weather.fog_density = value.to::<f64>() as f32;
        }
        if let Some(value) = params.get("sun") {
            weather.sun_w_m2 = (value.to::<f64>() as f32).clamp(0.0, 1.0) * 1400.0;
        }
        if let Some(value) = params.get("air_c") {
            weather.air_temperature_c = value.to::<f64>() as f32;
        }
        if let Some(value) = params.get("track_c") {
            weather.track_temperature_c = value.to::<f64>() as f32;
        }
        if let Some(value) = params.get("wind") {
            let wind = value.to::<Vector3>();
            weather.wind = glam::Vec3::new(wind.x, wind.y, wind.z);
        }
        if let Some(value) = params.get("humidity") {
            weather.relative_humidity = value.to::<f64>() as f32;
        }
        if let Some(value) = params.get("pressure_hpa") {
            weather.pressure_hpa = value.to::<f64>() as f32;
        }
        if let Some(value) = params.get("rain_rate") {
            let rain_rate = value.to::<f64>() as f32;
            let snow = params
                .get("snow")
                .map_or(weather.snow_fraction, |v| v.to::<f64>() as f32);
            weather = weather.with_rain_rate(rain_rate, snow);
        } else if let Some(value) = params.get("snow") {
            weather.snow_fraction = value.to::<f64>() as f32;
        }
        if let Some(value) = params.get("grip_scale") {
            weather.grip_scale = value.to::<f64>() as f32;
        }
        if let Some(value) = params.get("puddle_fill") {
            weather = weather.with_puddle_fill(value.to::<f64>() as f32);
        }
        if let Some(value) = params.get("snow_cover") {
            weather = weather.with_snow_cover(value.to::<f64>() as f32);
        }
        if let Some(value) = params.get("wind_gust") {
            let period = params
                .get("wind_gust_period")
                .map_or(weather.wind_gust_period_s, |v| v.to::<f64>() as f32);
            weather = weather.with_wind_gust(value.to::<f64>() as f32, period);
        }
        world.set_weather(weather.clamped());
    }
}

impl WorldBody {
    /// 生成车辆：装进世界 → 造节点 → 实例化车模 → 绑轮 → 登记。
    fn spawn_vehicle_at_pose(&mut self, car: Gd<AcCar>, pose: Pose) -> Option<Gd<VehicleBody>> {
        self.spawn_vehicle_at_pose_impl(car, pose, false)
    }

    /// `staged_visual = false`：一次性实例化车模（原行为）；`true`：只做物理车身，
    /// 车模资源在这里取好（命中缓存时几乎零开销），视觉节点入队等
    /// `step_vehicle_visuals` 逐帧构建，完成后自动 `bind_wheels`。
    fn spawn_vehicle_at_pose_impl(
        &mut self,
        mut car: Gd<AcCar>,
        pose: Pose,
        staged_visual: bool,
    ) -> Option<Gd<VehicleBody>> {
        let car_path = car.bind().car_root();
        let spec = car.bind().vehicle_spec()?;
        let redline_rpm = spec.engine.redline_rpm;
        // `spec` 之后会被 move 进 `add_vehicle`，先把升挡转速取出来。
        let shift_up_rpm = spec.gearbox.auto_shift_up_rpm;
        let ideal_pressure_psi = spec.tyres.ideal_pressure_psi;
        let optimal_tyre_c = spec.tyres.thermal.optimal_c;
        // 车身半宽：赛会的并排/接触判定按真实车宽，而不是写死 1 m。
        let body_half_width = spec.chassis_half_extents().0;
        // 静态单角载荷：`wheel_load` 要靠它归一化成 `[SKIDS] ENTRY_POINT` 的 0..1。
        let static_wheel_load_n = (spec.mass_kg * 9.81 / 4.0).max(1.0);
        let handle = {
            let world = self.world.as_mut()?;
            match world.add_vehicle(spec, pose) {
                Ok(handle) => handle,
                Err(err) => {
                    godot_error!("WorldBody.spawn_vehicle: {}", err);
                    return None;
                }
            }
        };

        let mut body = VehicleBody::new_alloc();
        body.bind_mut().set_static_wheel_load_n(static_wheel_load_n);
        // 车底假阴影尺寸与 LOD 切换距离都在车的 data 里（可能是 data.acd），
        // 生成时读一次存进节点，GDScript 侧不必再碰 ACD。
        let shadow = car.bind().ambient_shadow_size();
        let cockpit_hr = car.bind().cockpit_hr_distance();
        let driver_hr = car.bind().driver_hr_distance();
        body.bind_mut().set_car_distances(
            Vector2::new(shadow.0, shadow.1),
            cockpit_hr,
            driver_hr,
        );
        body.set_position(Vector3::new(
            pose.position.x,
            pose.position.y,
            pose.position.z,
        ));
        body.set_quaternion(Quaternion::new(
            pose.orientation.x,
            pose.orientation.y,
            pose.orientation.z,
            pose.orientation.w,
        ));
        let display_name = car.bind().display_name().to_string();
        body.set_name(&StringName::from(display_name.as_str()));
        self.base_mut().add_child(&body.clone().upcast::<Node>());

        // 车模挂在车身节点下，车身节点只负责物理位姿；这样 `WHEEL_*` dummy 的
        // 静止变换就是作者值，车轮旋转不会污染车模。
        let staged_resources = if staged_visual {
            let resources = car.bind_mut().acquire_model_resources();
            if resources.is_none() {
                godot_error!(
                    "WorldBody.spawn_vehicle: car model resources unavailable; vehicle has no visual"
                );
            }
            resources
        } else {
            if let Some(root) = car.bind_mut().instantiate(body.clone().upcast::<Node>()) {
                let bound = body.bind_mut().bind_wheels(root);
                if bound < 4 {
                    godot_warn!("WorldBody: only {} / 4 wheel dummies bound", bound);
                }
            }
            None
        };
        {
            let mut bound = body.bind_mut();
            bound.attach_to_world(handle);
            bound.set_initial_pose(pose);
            bound.set_car_path(car_path);
            bound.set_redline_rpm(redline_rpm);
            bound.set_shift_up_rpm(shift_up_rpm);
            bound.set_tyre_reference(ideal_pressure_psi, optimal_tyre_c);
            bound.set_body_half_width(body_half_width);
        }

        if self.primary.is_none() {
            self.primary = Some(handle);
        }
        // 每辆车一份独立的 AI 司机：`AiDriver` 内部有上一次投影的缓存，多车共用
        // 会让后一辆车把前一辆的循迹状态覆盖掉。
        let driver = self.ai_line.as_ref().map(|line| {
            let mut driver = AiDriver::new(line.clone());
            if let Some(template) = self.ai.as_ref() {
                driver.set_skill(template.skill());
                driver.set_pace(template.tuning().pace);
            }
            driver
        });
        self.ai_drivers.push(driver);
        // 调校状态与车同生命周期：从车模 setup.ini 解析可调项（没有该文件的车得到空表）。
        let items = car
            .bind()
            .car()
            .map(|car| vettura_assets::setup_items(car.data()))
            .unwrap_or_default();
        self.setup_items.push(items);
        self.car_setups.push(vettura_physics::CarSetup::new());
        self.car_setup_enums
            .push(vettura_physics::CarSetupEnums::new());
        self.inherited_setups.push(None);
        self.inherited_enums.push(None);
        self.vehicles.push(body.clone());
        if let Some(resources) = staged_resources {
            let build = vettura_godot_kn5::builder::Build::new(
                resources,
                vettura_godot_kn5::scene::SceneOptions {
                    skip_hidden: true,
                    ..Default::default()
                },
            );
            self.vehicle_visuals.push_back(VehicleVisualJob {
                body: body.clone(),
                build,
            });
            self.vehicle_visual_total += 1;
        }
        Some(body)
    }

    /// 发车位选择：`index` 有值走发车格，否则起点优先。
    fn spawn_pose_for(&self, index: Option<i64>) -> Option<Pose> {
        if let Some(index) = index
            && !self.grid_poses.is_empty()
        {
            let last = self.grid_poses.len() as i64 - 1;
            let slot = index.clamp(0, last) as usize;
            return Some(self.grid_poses[slot]);
        }

        self.start_pose
            .or_else(|| self.grid_poses.first().copied())
            .or_else(|| self.world.as_ref().map(|_| Pose::default()))
    }

    /// 卸掉当前赛道：释放车辆、网格、世界，但保留节点本身（可再次 `load_track`）。
    fn unload(&mut self) {
        // 进行中的分帧视觉构建先取消：Drop 会把半成品 `TrackModels` 容器从
        // 节点树撤掉并释放，避免残留到下一张赛道。
        self.track_visual = None;
        // 待建的车辆视觉任务持有车身引用：必须在下面 free 车辆之前清空，
        // 否则任务里会留下悬空节点（之后 `step_vehicle_visuals` 会撞上已释放对象）。
        self.vehicle_visuals.clear();
        self.vehicle_visual_done = 0;
        self.vehicle_visual_total = 0;
        // `Gd::upcast` 会拿走所有权，先把 drain 出来的资源接走，避免和
        // `self.base_mut()` 的借用撞在一起。
        let spawned = std::mem::take(&mut self.vehicles);
        for vehicle in spawned {
            self.base_mut()
                .remove_child(&vehicle.clone().upcast::<Node>());
            vehicle.free();
        }
        if let Some(mesh) = self.track_mesh.take() {
            self.base_mut().remove_child(&mesh.clone().upcast::<Node>());
            mesh.free();
        }
        if let Some(models) = self.track_models.take() {
            self.base_mut()
                .remove_child(&models.clone().upcast::<Node>());
            models.free();
        }

        self.world = None;
        self.track = None;
        self.lap_timer = None;
        self.ai = None;
        self.ai_line = None;
        self.ai_drivers.clear();
        self.start_pose = None;
        self.grid_poses.clear();
        self.primary = None;
        self.elapsed_s = 0.0;
        // 世界换了，遥测的采样节流与碰撞游标都要清零；输出配置本身保留
        // （换赛道不应关掉遥测）。
        self.telemetry_last_sample_s = None;
        self.telemetry_impact_cursor = 0;
    }

    /// 读取 `user://telemetry.cfg` 并套用到输出端点。
    ///
    /// - `missing_is_warning = false`：首次启动文件不存在是正常状态，静默禁用；
    /// - `missing_is_warning = true`：手动重载 / 热更新时文件没了，要让人看见。
    fn load_telemetry_config(&mut self, missing_is_warning: bool) {
        let path = native_path(&GString::from(TELEMETRY_CONFIG_PATH));
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if missing_is_warning {
                    godot_warn!(
                        "WorldBody: telemetry config {} not found, telemetry disabled",
                        TELEMETRY_CONFIG_PATH
                    );
                }
                self.telemetry.reconfigure(TelemetryConfig::default());
                self.telemetry_cfg_mtime = None;
                return;
            }
            Err(err) => {
                godot_warn!(
                    "WorldBody: cannot read {}: {} (keeping previous telemetry config)",
                    TELEMETRY_CONFIG_PATH,
                    err
                );
                return;
            }
        };

        self.telemetry_cfg_mtime = std::fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .ok();

        let config = TelemetryConfig::parse(&text);
        if config.enabled && config.any_section_enabled() {
            godot_print!(
                "WorldBody: telemetry enabled -> {} {}:{} @ {} Hz, scope {:?}",
                match config.protocol {
                    TelemetryProtocol::Udp => "udp",
                    TelemetryProtocol::Tcp => "tcp",
                },
                config.host,
                config.port,
                config.rate_hz,
                config.scope
            );
        }
        self.telemetry.reconfigure(config);
    }

    /// 每 0.5 秒比一次配置文件 mtime，变了就热加载。
    fn poll_telemetry_config(&mut self, delta: f32) {
        self.telemetry_poll_s += delta;
        if self.telemetry_poll_s < TELEMETRY_POLL_S {
            return;
        }
        self.telemetry_poll_s = 0.0;

        let path = native_path(&GString::from(TELEMETRY_CONFIG_PATH));
        let mtime = std::fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .ok();
        if mtime != self.telemetry_cfg_mtime {
            self.load_telemetry_config(true);
        }
    }

    /// 按配置采样一帧并发出去（UDP 数据报 / TCP 流）。
    ///
    /// 必须在 `step` 与 `LapTimer::update` 之后调用：帧里装的是本帧最终状态。
    fn emit_telemetry(&mut self) {
        let config = self.telemetry.config().clone();
        if !config.enabled || !config.any_section_enabled() {
            return;
        }
        if !config.should_sample(self.elapsed_s, &mut self.telemetry_last_sample_s) {
            return;
        }
        let Some(world) = self.world.as_ref() else {
            return;
        };

        // `World::impacts()` 是累积缓冲且本 crate 从不 drain：这里只取游标之后的
        // 新增段，然后推进游标（与是否发送无关，避免以后打开时回灌历史）。
        if world.impacts().len() < self.telemetry_impact_cursor {
            self.telemetry_impact_cursor = 0;
        }
        let impacts = &world.impacts()[self.telemetry_impact_cursor..];
        self.telemetry_impact_cursor = world.impacts().len();

        let primary = self.primary;
        let mut samples = Vec::new();
        if config.vehicle.enabled {
            for (index, vehicle) in self.vehicles.iter().enumerate() {
                let Some(handle) = vehicle.bind().handle() else {
                    continue;
                };
                let in_scope = match &config.scope {
                    TelemetryScope::Ego => Some(handle) == primary,
                    TelemetryScope::All => true,
                    TelemetryScope::Indices(list) => list.contains(&index),
                };
                if !in_scope {
                    continue;
                }
                let snapshot = world.snapshot(handle);
                let groove = snapshot
                    .filter(|_| config.track.groove)
                    .map(|s| world.groove_progress_at(s.reference_position));
                samples.push(VehicleSample {
                    handle: handle.raw(),
                    index,
                    primary: Some(handle) == primary,
                    snapshot,
                    controls: Some(vehicle.bind().controls()),
                    groove,
                });
            }
        }

        let sample = TelemetrySample {
            time_s: self.elapsed_s,
            vehicles: samples,
            weather: if config.track.enabled && config.track.weather {
                Some(world.weather())
            } else {
                None
            },
            impacts,
            timing: if config.timing.enabled {
                self.lap_timer.as_ref()
            } else {
                None
            },
            primary: primary.map(|handle| handle.raw()),
        };
        self.telemetry.send(&sample);
    }
}

#[cfg(test)]
mod tests {
    use super::{GRID_SLOTS, GRID_SPACING_M};

    /// 发车格参数必须在 `TrackModule::spawn_poses` 的钳制范围内；写错会让发车位
    /// 全部落回线外，属于代码错误。
    const _: () = assert!(GRID_SLOTS > 0 && GRID_SPACING_M >= 2.0 && GRID_SPACING_M <= 100.0);
}
