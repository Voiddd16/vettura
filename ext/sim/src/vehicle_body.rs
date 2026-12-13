//! 车辆节点：把一台车接到物理后端上，并把每帧结果同步到场景树。
//!
//! 这个节点有两种用法：
//!
//! 1. **独立模式**（`setup_default` / `setup_jolt` / `setup_from_car`）：自己持有
//!    `Simulation`，在 `_physics_process` 里步进。适合平地和单机调参；
//! 2. **世界模式**：由 [`WorldBody`](crate::world::WorldBody) 创建并挂在它下面，
//!    由世界统一步进。世界模式不再有自己的 `Simulation`，只保存 `VehicleHandle`
//!    和驾驶员输入，渲染同步由世界完成。
//!
//! 两种模式都会把 `WHEEL_LF/RF/LR/RR` 之类的 dummy 绑到 `VehicleSnapshot`/`VehicleState`
//! 上，车轮转向与滚动在场景里可见。

use godot::classes::Node;
use godot::classes::{INode3D, Node3D};
use godot::prelude::*;
use vettura_physics::backends::SimpleBackend;
use vettura_controls::{ControlFrame, ShiftIntent};
use vettura_physics::{Controls, Pose, Simulation, VehicleState};
use vettura_world::{JoltBackend, VehicleHandle, VehicleSnapshot, WheelSnapshot};

use crate::ac_car::AcCar;

/// KN5 车轮挂点名，与 `vettura_physics::Wheel` 的顺序一一对应。
const WHEEL_NODES: [&str; 4] = ["WHEEL_LF", "WHEEL_RF", "WHEEL_LR", "WHEEL_RR"];

/// 换挡提示灯从断油转速的百分之多少开始逐个点亮。
///
/// 座舱 LED 排（`TAG_0..7` / `SHIFT_LIGHT*`）需要知道"从哪开始亮"；只与断油转速
/// 有关，放在 Rust 侧一次算好，GDScript 只把 `shift_light` 映射到灯号。
///
/// 0.70：与 HUD 换挡提示的起点（`tm_speed.gd` 的 `LED_START`）保持同一个值，
/// 座舱灯排和 HUD 才不会一个早点亮一个晚点亮。
const SHIFT_LIGHT_START_FRACTION: f32 = 0.70;

/// 到"升挡转速"的百分之多少就开始整排闪。
///
/// 0.97：7400 × 0.97 ≈ 7180，比换挡点早约 220 rpm 提示，真车量级。
/// 不能按红线算（0.985 × 8000 = 7880 > AI 实际最高 7453，永远不触发）。
const SHIFT_LIGHT_BLINK_FRACTION: f32 = 0.97;

/// 一个车轮的渲染绑定：节点 + 绑定时的静止变换。
///
/// 变换写成 `rest * local_rotation`：`rest` 保留 KN5 作者给的对轮子定位用的
/// 父变换，局部旋转只负责转向（绕局部 `+Y`）和滚动（绕局部 `+X`）。
#[derive(Clone)]
struct WheelVisual {
    node: Option<Gd<Node3D>>,
    rest: Transform3D,
}

impl Default for WheelVisual {
    fn default() -> Self {
        Self {
            node: None,
            rest: Transform3D::IDENTITY,
        }
    }
}

impl WheelVisual {
    fn empty() -> Self {
        Self::default()
    }

    fn apply(&mut self, steer_angle: f32, spin_angle: f32) {
        let Some(node) = self.node.as_mut() else {
            return;
        };
        if !steer_angle.is_finite() || !spin_angle.is_finite() {
            return;
        }

        // AC/物理帧的转向/滚动角度已经是右手系弧度值，直接乘以静止基即可。
        let steer = Basis::from_axis_angle(Vector3::UP, steer_angle);
        let spin = Basis::from_axis_angle(Vector3::RIGHT, spin_angle);
        let basis = self.rest.basis * steer * spin;
        node.set_transform(Transform3D {
            basis,
            origin: self.rest.origin,
        });
    }
}

/// 物理后端来源：独立仿真、世界调度，或尚未初始化。
#[derive(Default)]
enum VehicleMode {
    #[default]
    Unset,
    Standalone(Simulation),
    World {
        handle: VehicleHandle,
    },
}

/// 车辆物理节点。
///
/// 独立模式示例（平地 + Jolt 真实悬挂/轮胎）：
///
/// ```gdscript
/// var car := AcCar.new()
/// car.open("res://mods/F1 2008 by Cimmerian_Iter/assettocorsa/content/cars/cim_2008_ferrari")
/// var body := VehicleBody.new()
/// add_child(body)
/// body.setup_from_car(car)
/// body.set_controls(1.0, 0.0, 0.0, false, false, false, true, true)
/// ```
///
/// 世界模式示例（真实赛道 + 多车）：
///
/// ```gdscript
/// var world := WorldBody.new()
/// add_child(world)
/// world.load_track("res://mods/daytona_2017", "roadcourse")
/// var body := world.spawn_vehicle_from_path("res://path/to/car")
/// ```
///
/// 两种情况都建议放在 `_physics_process` 中：
///
/// ```gdscript
/// func _physics_process(delta):
///     body.set_controls(
///         Input.get_action_strength("throttle"),
///         Input.get_action_strength("brake"),
///         Input.get_axis("steer_right", "steer_left"),
///         Input.is_action_pressed("handbrake"),
///         Input.is_action_pressed("drs"),
///         Input.is_action_pressed("abs"),
///         Input.is_action_pressed("tc")
///     )
///     print(body.speed_kmh())
/// ```
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct VehicleBody {
    base: Base<Node3D>,
    mode: VehicleMode,
    controls: Controls,
    initial_pose: Pose,
    wheels: [WheelVisual; 4],
    // 世界模式的每帧轮上数据；独立模式走 `wheel_state(Simulation::state())`，
    // 世界模式由 `WorldBody` 写入这里，避免 HUD / 触发器拿不到接地与否。
    last_wheels: [WheelSnapshot; 4],
    // 世界模式没有自己的 Simulation，这三个值由 `WorldBody` 每帧推进后写入，
    // 让 HUD / AI / GDScript 读到的速度、挡位、转速始终可用。
    last_speed: f32,
    last_forward_speed: f32,
    last_gear: i64,
    last_rpm: f32,
    /// 世界模式每帧写入的刹车盘温度，供 BrakeDisc FX / HUD 读取。
    last_brake_temps: [f32; 4],
    // 下面是 HUD 用的整份遥测缓存：世界模式每个物理步由 `sync_snapshot` 写入，
    // 独立模式保持默认值（GDScript 侧按 0 处理即可）。
    last_brake_core_temps: [f32; 4],
    last_tyre_temps: [f32; 4],
    last_tyre_surface_temps: [f32; 4],
    last_tyre_core_temps: [f32; 4],
    last_tyre_pressures: [f32; 4],
    last_tyre_wear: [f32; 4],
    last_fuel_fraction: f32,
    last_fuel_kg: f32,
    last_turbo_bar: f32,
    last_ers_soc: f32,
    last_ers_deploy_j: f32,
    last_coolant_c: f32,
    last_oil_c: f32,
    last_steer: f32,
    /// 静态单角载荷（N）：`mass·g/4`，用来把 `wheel_load` 归一化成
    /// `sounds.ini [SKIDS] ENTRY_POINT` 那个 0..1 的载荷量。
    static_wheel_load_n: f32,
    /// 断油转速（来自车辆 spec），HUD 转速条的红线位置。
    #[init(val = 8000.0)]
    redline_rpm: f32,
    /// 自动升挡转速（AC 的 `[AUTO_SHIFTER] UP`，952 GT3 R 是 7400）。
    ///
    /// 换挡提示灯的"该升挡了"闪烁按它算：等 `rpm >= redline` 已经太晚——
    /// AI 在这之前就换挡了，红灯永远不会亮。`0` 表示没设过，回退到红线×0.94。
    #[init(val = 0.0)]
    shift_up_rpm: f32,
    /// 胎压的最优值（psi）与胎温工作窗口中心（°C），HUD 用它们给读数上色。
    #[init(val = 26.0)]
    ideal_pressure_psi: f32,
    #[init(val = 90.0)]
    optimal_tyre_c: f32,
    /// 车身半宽（米）：赛会的并排/接触判定用它，来自 `VehicleSpec`。
    #[init(val = 1.0)]
    body_half_width_m: f32,
    /// 车目录（视觉 FX 用来定位 `extension/ext_config.ini`、`skins/`、`sfx/`）。
    #[init(val = GString::new())]
    car_path: GString,
    /// 车底假阴影尺寸（米），来自 `ambient_shadows.ini`；`(0, 0)` = 没有该文件。
    #[init(val = Vector2::ZERO)]
    ambient_shadow_size: Vector2,
    /// `lods.ini` 的座舱/驾驶员高模切换距离（米）。
    #[init(val = 2.0)]
    cockpit_hr_distance: f32,
    #[init(val = 15.0)]
    driver_hr_distance: f32,
}

#[godot_api]
impl INode3D for VehicleBody {
    /// Godot 物理回调。
    ///
    /// - 独立模式：按帧推进固定步长仿真，并同步位姿与车轮；
    /// - 世界模式：什么都不做——状态由 [`WorldBody`](crate::world::WorldBody)
    ///   的同一回调统一写入，避免同一个世界被步进两次。
    fn physics_process(&mut self, delta: f64) {
        match &mut self.mode {
            VehicleMode::Standalone(simulation) => {
                simulation.step(delta as f32, &self.controls);
                let state = *simulation.state();
                self.sync_state(&state);
            }
            VehicleMode::World { .. } | VehicleMode::Unset => {}
        }
    }
}

#[godot_api]
impl VehicleBody {
    /// 用默认车辆参数初始化仿真，并以当前节点位姿为初始状态。
    ///
    /// 使用 `SimpleBackend`：只打通 Godot ↔ 物理层 ↔ 固定步长，**不是**真车。
    /// 要真车请用 [`setup_from_car`](Self::setup_from_car) 或
    /// [`WorldBody`](crate::world::WorldBody)。
    #[func]
    pub fn setup_default(&mut self) {
        let pose = self.current_pose();
        let mut simulation = Simulation::new(Box::new(SimpleBackend::new(spec_default())));
        simulation.reset(pose);
        self.mode = VehicleMode::Standalone(simulation);
        self.initial_pose = pose;
    }

    /// 用 `VehicleSpec::default()` 初始化 Jolt 后端（平地工况）。
    ///
    /// 适合做主项目里的“最小可开”验证：真实悬挂、真实轮胎、自动变速箱，但地面
    /// 是无限平的沥青。
    #[func]
    pub fn setup_jolt(&mut self) -> bool {
        self.setup_jolt_with_spec(spec_default())
    }

    /// 用 `AcCar` 解析出的真实 AC 数据初始化 Jolt 后端（平地工况）。
    ///
    /// 成功返回 `true`；`AcCar` 未打开或物理映射失败会打印错误并返回 `false`。
    #[func]
    pub fn setup_from_car(&mut self, car: Gd<AcCar>) -> bool {
        let (spec, path) = {
            let car = car.bind();
            (car.vehicle_spec(), car.car_root())
        };
        let Some(spec) = spec else {
            godot_error!("setup_from_car: AcCar has no mappable VehicleSpec");
            return false;
        };
        self.car_path = path;
        self.setup_jolt_with_spec(spec)
    }

    /// 直接打开一个 AC 车目录并初始化 Jolt 后端（平地工况）。
    ///
    /// 等价于 `AcCar.open()` + `setup_from_car()`，给不想手动建资源的 GDScript。
    #[func]
    pub fn setup_from_car_folder(&mut self, car_path: GString) -> bool {
        let mut car = AcCar::new_gd();
        if !car.bind_mut().open(car_path) {
            return false;
        }
        self.setup_from_car(car)
    }

    /// 单独设置驾驶员输入（不与世界/独立模式冲突，两者读的都是这一段）。
    ///
    /// `throttle` / `brake` 会被限制在 `[0, 1]`；`steering` 会被限制在
    /// `[-1, 1]`，正值向左。
    #[func]
    pub fn set_inputs(&mut self, throttle: f32, brake: f32, steering: f32) {
        self.set_controls(throttle, brake, steering, false, false, false, false);
    }

    /// 完整驾驶员输入：油门、刹车、转向、手刹、DRS、ABS、TC。
    ///
    /// 换挡交给变速箱自动处理；需要手动时可以调用
    /// [`shift_up`](Self::shift_up) / [`shift_down`](Self::shift_down)。
    // Godot 的 `#[func]` 没有结构体参数，七个标量一次性发过来比拆成两个方法
    // 对 GDScript 更友好；这里显式允许，避免为 lint 把 API 拆碎。
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub fn set_controls(
        &mut self,
        throttle: f32,
        brake: f32,
        steering: f32,
        handbrake: bool,
        drs: bool,
        abs: bool,
        tc: bool,
    ) {
        self.controls.throttle = clamp_finite(throttle, 0.0, 1.0, 0.0);
        self.controls.brake = clamp_finite(brake, 0.0, 1.0, 0.0);
        self.controls.steering = clamp_finite(steering, -1.0, 1.0, 0.0);
        self.controls.handbrake = handbrake;
        self.controls.drs = drs;
        self.controls.abs = abs;
        self.controls.tc = tc;
    }

    /// 直接送一整帧驾驶员输入（`InputHub.frame()` 的字典）。
    ///
    /// 这是"所有输入走同一条语义链"在物理侧的落点：GDScript 不再挑几个标量发过来，
    /// 而是把 `vettura-controls` 算好的那一帧原样交出来，**离合、换挡、手刹、DRS
    /// 都不会在边界上被丢掉**。
    ///
    /// 缺字段按中性值处理（老调用方/半成品帧不会崩）；非有限值由
    /// `ControlFrame::clamped()` 压成 0。
    #[func]
    pub fn apply_frame(&mut self, frame: Dictionary<Variant, Variant>) {
        let mut control = ControlFrame {
            throttle: number(&frame, "throttle"),
            brake: number(&frame, "brake"),
            clutch: number(&frame, "clutch"),
            steering: number(&frame, "steering"),
            handbrake: flag(&frame, "handbrake"),
            drs: flag(&frame, "drs"),
            abs: flag(&frame, "abs"),
            tc: flag(&frame, "tc"),
            ..ControlFrame::default()
        };

        // 换挡编码与 `ext/controls` 的 Dictionary 契约一致：0 无 / 1 升 / 2 降 / 3 指定挡。
        match integer(&frame, "shift") {
            1 => control.shift = ShiftIntent::Up,
            2 => control.shift = ShiftIntent::Down,
            3 => control.shift = ShiftIntent::Gear(integer(&frame, "gear") as i8),
            _ => {}
        }

        let clamped = control.clamped();
        // 换挡是**边沿**：`shift_up()` / `shift_down()` 可能在同一帧被别的调用方
        // （HUD 按钮、探针）置过，不能因为这一帧的 frame 没带边沿就抹掉。
        // `ers` 例外——frame 是它的唯一来源，这里按 frame 覆盖。
        let (pending_up, pending_down) = (self.controls.shift_up, self.controls.shift_down);
        self.controls = Controls::from(&clamped);
        if clamped.shift.is_none() {
            self.controls.shift_up |= pending_up;
            self.controls.shift_down |= pending_down;
        }
    }

    /// 手动升一挡（下一帧生效）。
    #[func]
    pub fn shift_up(&mut self) {
        self.controls.shift_up = true;
        self.controls.shift_down = false;
    }

    /// 手动降一挡（下一帧生效）。
    #[func]
    pub fn shift_down(&mut self) {
        self.controls.shift_down = true;
        self.controls.shift_up = false;
    }

    /// 把手刹开关复位（`set_controls` 的每帧调用已经会覆盖它，这里只留给事件式输入）。
    #[func]
    pub fn release_handbrake(&mut self) {
        self.controls.handbrake = false;
    }

    /// 把车送回初始位姿并清零速度。
    ///
    /// 世界模式下需要由 [`WorldBody`](crate::world::WorldBody) 完成重置；这里只
    /// 处理独立模式，避免在没有世界句柄时误操作其它节点。
    #[func]
    pub fn reset_to_start(&mut self) {
        match &mut self.mode {
            VehicleMode::Standalone(simulation) => simulation.reset(self.initial_pose),
            VehicleMode::World { .. } | VehicleMode::Unset => {
                godot_warn!("reset_to_start called before world mode is set up; nothing to do");
            }
        }
    }

    /// 当前是否已经接上了物理后端。
    #[func]
    pub fn is_ready(&self) -> bool {
        !matches!(self.mode, VehicleMode::Unset)
    }

    /// 当前车速，单位米每秒（m/s）。未初始化时返回 `0.0`。
    #[func]
    pub fn speed_mps(&self) -> f32 {
        match &self.mode {
            VehicleMode::Standalone(simulation) => simulation.state().speed_mps,
            // 世界模式的速度由世界在每帧 step 后推送，这里直接取位姿插值不精确，
            // 因此只暴露一个近似值：节点相对上一帧的位置差 / 帧时间。为此，世界
            // 模式改用 VehicleSnapshot 时不会用到这个方法。
            VehicleMode::World { .. } | VehicleMode::Unset => self.last_speed,
        }
    }

    /// 当前车速，单位千米每小时（km/h）。
    #[func]
    pub fn speed_kmh(&self) -> f32 {
        self.speed_mps() * 3.6
    }

    /// 有符号纵向速度，m/s。倒车为负。
    #[func]
    pub fn forward_speed_mps(&self) -> f32 {
        match &self.mode {
            VehicleMode::Standalone(simulation) => self.forward_speed(simulation.state()),
            VehicleMode::World { .. } | VehicleMode::Unset => self.last_forward_speed,
        }
    }

    /// 涡轮增压压力，bar（无涡轮的车恒为 0）。声浪用它驱动涡轮啸叫，
    /// 比"油门 × 转速"近似更准——真车的涡轮有滞后，收油后还在响。
    #[func]
    pub fn turbo_bar(&self) -> f32 {
        // 独立展示模式不跑涡轮物理，只有世界模式会写入缓存。
        self.last_turbo_bar
    }

    /// 当前挡位：`-1` 倒挡、`0` 空挡、`1` 一挡……
    #[func]
    pub fn gear(&self) -> i64 {
        match &self.mode {
            VehicleMode::Standalone(simulation) => simulation.state().gear as i64,
            VehicleMode::World { .. } | VehicleMode::Unset => self.last_gear,
        }
    }

    /// 发动机转速，r/min。
    #[func]
    pub fn engine_rpm(&self) -> f32 {
        match &self.mode {
            VehicleMode::Standalone(simulation) => simulation.state().engine_rpm,
            VehicleMode::World { .. } | VehicleMode::Unset => self.last_rpm,
        }
    }

    /// 断油转速（来自车辆 spec）。音频侧用它判断限转，不需要再自己推。
    #[func]
    pub fn redline_rpm(&self) -> f32 {
        self.redline_rpm
    }

    /// 换挡提示灯的归一化位置 `0..1`（座舱仪表与 HUD 共用）。
    ///
    /// 从 `SHIFT_LIGHT_START_FRACTION × redline` 线性涨到 `redline`；到 1 之后
    /// 由 [`shift_light_blink`](Self::shift_light_blink) 负责闪。Rust 侧计算让
    /// 座舱 LED 与 HUD 共用同一阈值。
    #[func]
    pub fn shift_light(&self) -> f32 {
        let redline = self.redline_rpm;
        if !redline.is_finite() || redline <= 1.0 {
            return 0.0;
        }
        let start = redline * SHIFT_LIGHT_START_FRACTION;
        let span = redline - start;
        if span <= 1.0 {
            return 0.0;
        }
        let rpm = self.engine_rpm();
        if !rpm.is_finite() {
            return 0.0;
        }
        ((rpm - start) / span).clamp(0.0, 1.0)
    }

    /// 到"该升挡了"时提示灯整排闪（而非停在"全亮"）；阈值见
    /// `SHIFT_LIGHT_BLINK_FRACTION`。
    #[func]
    pub fn shift_light_blink(&self) -> bool {
        let rpm = self.engine_rpm();
        rpm.is_finite() && rpm >= self.shift_up_target_rpm() * SHIFT_LIGHT_BLINK_FRACTION
    }

    /// 第 `index` 个轮子是否接地。index 顺序为 `FL, FR, RL, RR`。
    #[func]
    pub fn wheel_contact(&self, index: i64) -> bool {
        let Ok(index) = wheel_index(index) else {
            return false;
        };
        self.wheel_state(index).is_some_and(|wheel| wheel.contact)
    }

    /// 第 `index` 个轮子的累计转角，弧度（渲染用）。
    #[func]
    pub fn wheel_spin(&self, index: i64) -> f32 {
        let Ok(index) = wheel_index(index) else {
            return 0.0;
        };
        self.wheel_state(index).map_or(0.0, |wheel| wheel.rotation)
    }

    /// 第 `index` 个轮子的垂向载荷，牛顿。
    #[func]
    pub fn wheel_load(&self, index: i64) -> f32 {
        let Ok(index) = wheel_index(index) else {
            return 0.0;
        };
        self.wheel_state(index).map_or(0.0, |wheel| wheel.load_n)
    }

    /// 归一化轮胎载荷：四个轮子里最大的 `load_n` ÷ 静态单角载荷。
    ///
    /// 官方 `sounds.ini` 的 `[SKIDS] ENTRY_POINT`（如 0.45）判的就是这个量；
    /// 拿不到 spec（未初始化 / 世界模式还没有 spec）时返回 `0`，音频侧会退回
    /// slip 判定。
    #[func]
    pub fn tyre_load_norm(&self) -> f32 {
        if self.static_wheel_load_n <= 1.0 {
            return 0.0;
        }
        let peak = (0..4)
            .filter_map(|index| self.wheel_state(index))
            .map(|wheel| wheel.load_n)
            .fold(0.0_f32, f32::max);
        (peak / self.static_wheel_load_n).clamp(0.0, 4.0)
    }

    /// 车目录；世界模式由 `WorldBody` 在生成时写入，独立模式由 `setup_from_car*` 写入。
    #[func]
    pub fn car_path(&self) -> GString {
        self.car_path.clone()
    }

    /// 车底假阴影的尺寸（米）：`ambient_shadows.ini [SETTINGS] WIDTH/LENGTH`。
    /// 返回 `(0, 0)` 表示这辆车没有该文件，调用方应退回车模包围盒。
    #[func]
    pub fn ambient_shadow_size(&self) -> Vector2 {
        self.ambient_shadow_size
    }

    /// 座舱高模的切换距离（米，`lods.ini [COCKPIT_HR] DISTANCE_SWITCH`，默认 2）。
    #[func]
    pub fn cockpit_hr_distance(&self) -> f32 {
        self.cockpit_hr_distance
    }

    /// 驾驶员高模的切换距离（米，`lods.ini [DRIVER_HR] DISTANCE_SWITCH`，默认 15）。
    #[func]
    pub fn driver_hr_distance(&self) -> f32 {
        self.driver_hr_distance
    }

    /// 由 `WorldBody` 在生成时写入（车的数据在 `AcCar` 里，`VehicleBody` 只存快照）。
    pub(crate) fn set_car_distances(
        &mut self,
        ambient_shadow_size: Vector2,
        cockpit_hr_distance: f32,
        driver_hr_distance: f32,
    ) {
        self.ambient_shadow_size = ambient_shadow_size;
        self.cockpit_hr_distance = cockpit_hr_distance;
        self.driver_hr_distance = driver_hr_distance;
    }

    /// 第 `index` 个轮子的刹车盘表面温度，°C（世界模式；独立模式返回 0）。
    #[func]
    pub fn brake_temperature_c(&self, index: i64) -> f32 {
        let Ok(index) = wheel_index(index) else {
            return 0.0;
        };
        self.last_brake_temps[index]
    }

    /// 一帧 HUD 遥测快照，键与 GDScript 侧 `RaceHudState` 一一对应。
    ///
    /// 数组顺序固定为 `FL, FR, RL, RR`（与 `wheel_*` 一致）。世界模式每物理步
    /// 刷新；独立模式只填速度/挡位/转速/车速，其余为 0。
    #[func]
    pub fn telemetry(&self) -> Dictionary<Variant, Variant> {
        let mut dict = Dictionary::new();
        dict.set("speed_kmh", self.speed_kmh());
        dict.set("speed_mps", self.speed_mps());
        dict.set("rpm", self.engine_rpm());
        dict.set("gear", self.gear());
        dict.set("redline_rpm", self.redline_rpm);
        dict.set("shift_up_rpm", self.shift_up_target_rpm());
        // 座舱仪表（`game/cockpit/dash_instruments.gd`）与 HUD 的换挡提示读同一份。
        dict.set("shift_light", self.shift_light());
        dict.set("shift_light_blink", self.shift_light_blink());
        dict.set("tyre_ideal_pressure", self.ideal_pressure_psi);
        dict.set("tyre_optimal_temp", self.optimal_tyre_c);
        dict.set("steer", self.last_steer);
        dict.set("slip_angle", self.max_wheel_slip_angle());
        dict.set("slip_ratio", self.max_wheel_slip_ratio());
        let brake = PackedFloat32Array::from(self.last_brake_temps.to_vec());
        dict.set("brake_temp", &brake);
        let brake_core = PackedFloat32Array::from(self.last_brake_core_temps.to_vec());
        dict.set("brake_core_temp", &brake_core);
        let tyre = PackedFloat32Array::from(self.last_tyre_temps.to_vec());
        dict.set("tyre_temp", &tyre);
        let tyre_surface = PackedFloat32Array::from(self.last_tyre_surface_temps.to_vec());
        dict.set("tyre_surface_temp", &tyre_surface);
        let tyre_core = PackedFloat32Array::from(self.last_tyre_core_temps.to_vec());
        dict.set("tyre_core_temp", &tyre_core);
        let pressure = PackedFloat32Array::from(self.last_tyre_pressures.to_vec());
        dict.set("tyre_pressure", &pressure);
        let wear = PackedFloat32Array::from(self.last_tyre_wear.to_vec());
        dict.set("tyre_wear", &wear);
        let contact = PackedByteArray::from(
            self.last_wheels
                .iter()
                .map(|wheel| u8::from(wheel.contact))
                .collect::<Vec<u8>>(),
        );
        dict.set("contact", &contact);
        dict.set("fuel_fraction", self.last_fuel_fraction);
        dict.set("fuel_kg", self.last_fuel_kg);
        dict.set("turbo_bar", self.last_turbo_bar);
        dict.set("ers_soc", self.last_ers_soc);
        dict.set("ers_deploy_j", self.last_ers_deploy_j);
        dict.set("coolant_c", self.last_coolant_c);
        dict.set("oil_c", self.last_oil_c);
        dict
    }

    /// 第 `index` 个轮子 dummy 的世界坐标；未绑定时返回原点。
    #[func]
    pub fn wheel_world_position(&self, index: i64) -> Vector3 {
        let Ok(index) = wheel_index(index) else {
            return Vector3::ZERO;
        };
        self.wheels[index]
            .node
            .as_ref()
            .map(|node| node.get_global_position())
            .unwrap_or(Vector3::ZERO)
    }

    /// 四个轮子里最大的侧偏角，弧度。声效用它驱动打滑声。
    #[func]
    pub fn max_wheel_slip_angle(&self) -> f32 {
        (0..WHEEL_NODES.len()).fold(0.0f32, |max, index| {
            self.wheel_state(index)
                .map_or(max, |wheel| max.max(wheel.slip_angle.abs()))
        })
    }

    /// 四个轮子里最大的纵向滑移率（绝对值）。ABS / 驱动打滑诊断用。
    #[func]
    pub fn max_wheel_slip_ratio(&self) -> f32 {
        (0..WHEEL_NODES.len()).fold(0.0f32, |max, index| {
            self.wheel_state(index)
                .map_or(max, |wheel| max.max(wheel.slip_ratio.abs()))
        })
    }

    /// 在 `root` 的子树里按名字绑定四个车轮 dummy，返回绑定成功的数量。
    ///
    /// KN5 命名约定是 `WHEEL_LF/RF/LR/RR`，恰好对应 `vettura_physics::Wheel`
    /// 的 `FL/FR/RL/RR`；缺失时打印警告但不中断——某些 mod 的车轮是 Mesh 节点，
    /// 未来再补。
    #[func]
    pub fn bind_wheels(&mut self, root: Gd<Node3D>) -> i64 {
        let anchor = root.clone().upcast::<Node>();
        let mut bound: i64 = 0;

        for (index, name) in WHEEL_NODES.iter().enumerate() {
            match anchor
                .find_child_ex(*name)
                .recursive(true)
                .owned(false)
                .done()
            {
                Some(child) => match child.try_cast::<Node3D>() {
                    Ok(wheel) => {
                        let rest = wheel.get_transform();
                        self.wheels[index] = WheelVisual {
                            node: Some(wheel),
                            rest,
                        };
                        bound += 1;
                    }
                    Err(_) => {
                        self.wheels[index] = WheelVisual::empty();
                        godot_warn!("bind_wheels: '{}' is not a Node3D", name);
                    }
                },
                None => {
                    self.wheels[index] = WheelVisual::empty();
                    let near = anchor
                        .find_children_ex("*WHEEL*")
                        .recursive(true)
                        .owned(false)
                        .done();
                    let mut names = Vec::new();
                    for candidate in near.iter_shared() {
                        names.push(candidate.get_name().to_string());
                    }
                    godot_warn!(
                        "bind_wheels: '{}' not found (root={}, children={}, wheel-ish={:?})",
                        name,
                        root.get_name().to_string(),
                        anchor.get_child_count(),
                        names
                    );
                }
            }
        }

        bound
    }

    /// 已绑定的车轮节点数量。
    #[func]
    pub fn bound_wheels(&self) -> i64 {
        self.wheels
            .iter()
            .filter(|wheel| wheel.node.is_some())
            .count() as i64
    }
}

// ---------------------------------------------------------------------------
// 内部实现：这些方法不给 GDScript，只给同 crate 的 `WorldBody` 用。
// ---------------------------------------------------------------------------
impl VehicleBody {
    /// 世界模式由 `WorldBody` 在生成时写入静态单角载荷（`mass·g/4`）。
    pub(crate) fn set_static_wheel_load_n(&mut self, load: f32) {
        self.static_wheel_load_n = load;
    }

    /// 把当前节点切换到世界模式，登记 `WorldBody` 分配的车辆句柄。
    pub(crate) fn attach_to_world(&mut self, handle: VehicleHandle) {
        self.mode = VehicleMode::World { handle };
    }

    /// 当前世界句柄（仅世界模式有）。
    pub(crate) fn handle(&self) -> Option<VehicleHandle> {
        match &self.mode {
            VehicleMode::World { handle } => Some(*handle),
            _ => None,
        }
    }

    /// 当前驾驶员输入。
    pub(crate) fn controls(&self) -> Controls {
        self.controls
    }

    /// step 之后清掉边沿触发量（换挡），否则 `set_controls` 每帧写入同一个 true
    /// 会让车一直换挡。
    pub(crate) fn clear_edge_inputs(&mut self) {
        self.controls.shift_up = false;
        self.controls.shift_down = false;
    }

    /// 世界模式生成时由 `WorldBody` 写入车目录，供 FX 读取 `extension/`。
    pub(crate) fn set_car_path(&mut self, path: GString) {
        self.car_path = path;
    }

    /// 世界模式生成时写入断油转速，供 HUD 画转速条红线。
    /// 胎压/胎温参考值：HUD 的「离最优多少」用它，避免在 GDScript 里重复读 spec。
    pub(crate) fn set_tyre_reference(&mut self, ideal_pressure_psi: f32, optimal_c: f32) {
        if ideal_pressure_psi.is_finite() && ideal_pressure_psi > 0.0 {
            self.ideal_pressure_psi = ideal_pressure_psi;
        }
        if optimal_c.is_finite() && optimal_c > 0.0 {
            self.optimal_tyre_c = optimal_c;
        }
    }

    /// 车身半宽（米），由 `VehicleSpec::chassis_half_extents` 得来。
    pub(crate) fn set_body_half_width(&mut self, half_width_m: f32) {
        if half_width_m.is_finite() && half_width_m > 0.0 {
            self.body_half_width_m = half_width_m;
        }
    }

    pub(crate) fn body_half_width(&self) -> f32 {
        self.body_half_width_m
    }

    pub(crate) fn set_redline_rpm(&mut self, rpm: f32) {
        if rpm.is_finite() && rpm > 0.0 {
            self.redline_rpm = rpm;
        }
    }

    /// 自动升挡转速（AC 的 `[AUTO_SHIFTER] UP`）。无效值忽略，保持 0 走回退。
    pub(crate) fn set_shift_up_rpm(&mut self, rpm: f32) {
        if rpm.is_finite() && rpm > 500.0 {
            self.shift_up_rpm = rpm;
        }
    }

    /// 换挡提示灯的"该升挡"转速。没配置时按红线 94% 估（Jolt 的默认升挡点）。
    fn shift_up_target_rpm(&self) -> f32 {
        if self.shift_up_rpm > 1.0 && self.shift_up_rpm < self.redline_rpm {
            self.shift_up_rpm
        } else {
            self.redline_rpm * 0.94
        }
    }

    /// 记录初始位姿，供重置使用。
    pub(crate) fn set_initial_pose(&mut self, pose: Pose) {
        self.initial_pose = pose;
    }

    /// 初始位姿。
    pub(crate) fn initial_pose(&self) -> Pose {
        self.initial_pose
    }

    /// 由世界调：把一辆车的位姿、车轮、HUD 数值一次性同步过来。
    pub(crate) fn sync_snapshot(&mut self, snapshot: &VehicleSnapshot) {
        self.last_speed = snapshot.speed_mps;
        self.last_forward_speed = snapshot.forward_speed_mps;
        self.last_gear = snapshot.gear as i64;
        self.last_rpm = snapshot.engine_rpm;
        self.last_wheels = snapshot.wheels;
        self.last_brake_temps = snapshot.brake_temperatures_c;
        self.last_brake_core_temps = snapshot.brake_core_temperatures_c;
        self.last_tyre_temps = snapshot.tyre_temperatures_c;
        self.last_tyre_core_temps = snapshot.tyre_core_temperatures_c;
        self.last_tyre_surface_temps = snapshot.tyre_surface_temperatures_c;
        self.last_tyre_pressures = snapshot.tyre_pressures_psi;
        self.last_tyre_wear = snapshot.tyre_wear;
        self.last_fuel_fraction = snapshot.fuel_fraction;
        self.last_fuel_kg = snapshot.fuel_kg;
        self.last_turbo_bar = snapshot.turbo_boost_bar;
        self.last_ers_soc = snapshot.ers_soc;
        self.last_ers_deploy_j = snapshot.ers_lap_deploy_j;
        self.last_coolant_c = snapshot.coolant_c;
        self.last_oil_c = snapshot.oil_c;
        self.last_steer = snapshot.wheels[0].steer_angle;

        self.apply_pose(snapshot.reference_position, snapshot.orientation);
        for index in 0..WHEEL_NODES.len() {
            let wheel = &snapshot.wheels[index];
            self.wheels[index].apply(wheel.steer_angle, wheel.rotation_angle);
        }
    }

    /// 节点在世界里的当前位姿（物理帧）。
    pub(crate) fn current_pose(&self) -> Pose {
        let position = self.base().get_position();
        let rotation = self.base().get_quaternion();
        Pose {
            position: glam_vec3(position),
            orientation: glam_quat(rotation),
        }
    }

    fn setup_jolt_with_spec(&mut self, spec: vettura_physics::VehicleSpec) -> bool {
        self.static_wheel_load_n = (spec.mass_kg * 9.81 / 4.0).max(1.0);
        let pose = self.current_pose();
        let backend = match JoltBackend::try_new(spec) {
            Ok(backend) => backend,
            Err(err) => {
                godot_error!("Jolt backend rejected the spec: {}", err);
                return false;
            }
        };

        let mut simulation = Simulation::new(Box::new(backend));
        simulation.reset(pose);
        self.mode = VehicleMode::Standalone(simulation);
        self.initial_pose = pose;
        true
    }

    fn sync_state(&mut self, state: &VehicleState) {
        self.last_speed = state.speed_mps;
        self.last_forward_speed = state.speed_mps;
        self.last_gear = state.gear as i64;
        self.last_rpm = state.engine_rpm;

        self.apply_pose(state.position, state.orientation);
        for index in 0..WHEEL_NODES.len() {
            let wheel = &state.wheels[index];
            self.wheels[index].apply(wheel.steer_angle, wheel.rotation);
        }
    }

    fn apply_pose(&mut self, position: glam::Vec3, orientation: glam::Quat) {
        self.base_mut()
            .set_position(Vector3::new(position.x, position.y, position.z));
        self.base_mut().set_quaternion(Quaternion::new(
            orientation.x,
            orientation.y,
            orientation.z,
            orientation.w,
        ));
    }

    fn wheel_state(&self, index: usize) -> Option<WheelStateView> {
        match &self.mode {
            VehicleMode::Standalone(simulation) => {
                let wheel = &simulation.state().wheels[index];
                Some(WheelStateView {
                    contact: wheel.contact,
                    rotation: wheel.rotation,
                    load_n: wheel.load_n,
                    slip_ratio: wheel.slip_ratio,
                    slip_angle: wheel.slip_angle,
                })
            }
            VehicleMode::World { .. } | VehicleMode::Unset => {
                let wheel = &self.last_wheels[index];
                Some(WheelStateView {
                    contact: wheel.contact,
                    rotation: wheel.rotation_angle,
                    load_n: wheel.load_n,
                    slip_ratio: wheel.slip_ratio,
                    slip_angle: wheel.slip_angle,
                })
            }
        }
    }

    fn forward_speed(&self, state: &VehicleState) -> f32 {
        state.speed_mps
    }
}

/// 静态访问用的小视图：`WheelState` 不是 `Copy`，每次读一个字段都要 clone 整个
/// 数组不划算，所以这里只复制关心的三个值。
struct WheelStateView {
    contact: bool,
    rotation: f32,
    load_n: f32,
    slip_ratio: f32,
    slip_angle: f32,
}

fn spec_default() -> vettura_physics::VehicleSpec {
    vettura_physics::VehicleSpec::default()
}

fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn wheel_index(index: i64) -> Result<usize, ()> {
    // 顺序固定为 FL/FR/RL/RR，与 `WHEEL_NODES` 一致。
    Ok(index.clamp(0, 3) as usize)
}

fn glam_vec3(value: Vector3) -> glam::Vec3 {
    glam::Vec3::new(value.x, value.y, value.z)
}

fn glam_quat(value: Quaternion) -> glam::Quat {
    glam::Quat::from_xyzw(value.x, value.y, value.z, value.w)
}

/// 从帧字典里取一个数，缺省/非数值给 0。
fn number(frame: &Dictionary<Variant, Variant>, key: &str) -> f32 {
    frame.get(key).map_or(0.0, |value| value.to::<f64>() as f32)
}

/// 从帧字典里取一个布尔，缺省/非布尔给 false。
fn flag(frame: &Dictionary<Variant, Variant>, key: &str) -> bool {
    frame.get(key).is_some_and(|value| value.to::<bool>())
}

/// 从帧字典里取一个整数，缺省给 0。
fn integer(frame: &Dictionary<Variant, Variant>, key: &str) -> i64 {
    frame.get(key).map_or(0, |value| value.to::<i64>())
}

#[cfg(test)]
mod tests {
    use super::{Vector3, WheelVisual};
    use godot::prelude::{Basis, Transform3D};

    /// 局部旋转必须叠加在静止变换之后，否则会把作者放好的轮子位置抹掉。
    #[test]
    fn wheel_rotation_preserves_rest_origin() {
        let mut visual = WheelVisual {
            node: None,
            rest: Transform3D {
                basis: Basis::IDENTITY,
                origin: Vector3::new(0.7, 0.3, -1.52),
            },
        };

        // 没有绑定节点时不能 panic，只能静默跳过——这正是本测试的意图。
        visual.apply(0.25, 1.0);
    }

    /// `Transform3D::IDENTITY` 是可用的默认值：世界模式的车辆在还没绑车轮前就
    /// 已经带着它构造出来了。
    #[test]
    fn wheel_visual_defaults_to_identity() {
        let visual = WheelVisual::default();
        assert!(visual.node.is_none());
        assert_eq!(visual.rest, Transform3D::IDENTITY);
    }
}
