# controls/ — `vettura-controls`

驾驶输入的**规范语义层**。纯 Rust，不依赖 Godot、不依赖任何平台 API，
所以全部手感逻辑都能 headless 测。

它不回答"设备是谁"（那是平台层的事：GDScript 侧的 `Input`/`InputEvent`，
将来 FFB 是 `ext/controls` 的原生后端），只回答三件事：

1. 一帧控制长什么样；
2. 原始轴怎么变成语义；
3. 反馈怎么算、往哪发。

## 模块地图

| 文件 | 职责 | 关键类型 |
| --- | --- | --- |
| `src/control.rs` | 控制帧语义（符号/单位/倒车/换挡边沿/ERS） | `ControlFrame`、`ControlSource`、`ShiftIntent`、`ErsMode` |
| `src/shaping.rs` | 单轴整形：归一 → 反转 → 死区 → 曲线 → 饱和 | `AxisShape` |
| `src/profile.rs` | 设备 profile：轴/按键映射、组合踏板、换挡机构、三级覆盖、TOML 校验 | `Profile`、`ProfileSet`、`DeviceMatch`、`Channel`、`Action` |
| `src/aggregate.rs` | 多设备聚合：主控制器独占、超时释放、离散并集、换挡边沿 | `Aggregator`、`DeviceInfo`、`RawSample` |
| `src/feedback.rs` | 反馈：齿条扭矩 + 七轨触觉 + 扭矩预算 + 下发插槽 | `FeedbackFrame`、`TactileChannels`、`TorqueBudget`、`TactileSink`、`SinkRegistry` |
| `tests/frame_contract.rs` | 跨模块契约（序列化往返、600 帧恶心输入、预算上限） | — |

## 写死的约定（改之前先看测试）

- `steering` **正值 = 左**（与 `physics::Controls`、AC 数据一致）；
- `throttle`/`brake`/`clutch` 在 `0..=1`，**倒车靠 `ShiftIntent` + 油门方向，不用负油门**；
- 离散意图是**边沿**：同一 tick 多个设备按了也只生效一次；
- 反馈里 `|FFB + LFE| <= 上限`，失联必须 `release()` 回中。

## 多设备规则

| 项 | 规则 |
| --- | --- |
| 轴 | **主控制器独占**（last-*change*-wins），不逐轴求和 |
| 抢控制权 | 谁的输入**变化**最新谁赢（按住不放不算变化）；并列时保持原主控 |
| 超时释放 | 主控制器"没有输入"超过 3 s 就让位（`with_idle_timeout`） |
| 离散意图 | 并集：任何设备的按键都算 |
| 换挡 | 边沿 + 同 tick 去重 |

> 为什么"变化"与"有输入"要分开两个计时器：只用前者，长期按住油门会被判成空闲；
> 只用后者，按住油门的设备会永远霸占控制权、第二个设备抢不过来。

## profile 文件格式

```toml
[[profile]]
id = "moza-r3"                 # 必填，日志/覆盖/按设备记忆都用它
steering_lock_deg = 900.0      # 可选，缺省用车型默认
shift = "sequential"           # auto | sequential | h_pattern
gears = 6                      # 仅 h_pattern

[profile.device]               # 全部缺省 = 永不匹配（不会吃掉别的设备）
guid_prefix = "03000000"
name_contains = "MOZA R3"
vid = 0x346e
pid = 0x0004

[profile.axes.steering]        # steering | throttle | brake | clutch | look_x | look_y
axis = 0
min = -1.0
center = 0.0
max = 1.0
deadzone = 0.02
curve = 1.4
saturation = 1.0
invert = false

[profile.buttons]              # shift_up | shift_down | handbrake | drs | abs | tc
shift_up = 4
shift_down = 5

# 组合踏板（一根轴同时表达油门与刹车）
[[profile.splits]]
axis = 3
low_is_throttle = true
center = 0.0
```

校验（未知通道/动作、轴下标越界、缺 `id`）在解析期完成，返回结构化
`ProfileError`，不是运行时才发现某根轴永远是 0。

## 接 Wheel LFE 的空间在哪

七轨触觉（`TactileChannels`）是**语义**，不是传输方式。同一个 `tactile` 可以：

1. 内联进扭矩（`FeedbackFrame::compose`，任何一台有 FFB 的轮，零厂商依赖）；
2. 投成手柄双马达 / 手机震动（`RumbleCommand`）；
3. 走厂商私有通道（TrueForce / FullForce / iRacing Wheel LFE / 360 Hz）。

第 3 条只需要实现一个 `TactileSink`：

```rust
impl TactileSink for WlfeSink {
    fn capabilities(&self) -> u32 { CAP_FFB | CAP_TACTILE_VENDOR }
    fn submit(&mut self, command: &TorqueCommand, frame: &FeedbackFrame) { /* 私有 HID 报文 */ }
    fn release(&mut self) { /* 扭矩归零报文：直驱轮不回中会伤人 */ }
}
```

然后 `SinkRegistry::register(device, Box::new(sink))`。
**上层一行不改**，也不需要动引擎——这正是不魔改引擎的原因。

## 边界

- **不依赖** godot、不依赖 `physics`/`world`（反向依赖会挡住它们以后用这里的类型）；
- **不做**设备发现、不做文件 IO、不做日志（平台层与 GDScript 负责）；
- **不做**渲染与 HUD（`game/` 负责）。

`ErsMode` 目前与 `physics::spec::ErsMode` 同构但各自定义，下一阶段把 `physics`
改成 `pub use vettura_input::ErsMode`，届时全项目只剩一个枚举。改其中一处必须同步另一处。

## 验证

```bash
cargo test  --manifest-path controls/Cargo.toml
cargo clippy --manifest-path controls/Cargo.toml --all-targets -- -D warnings
python3 scripts/build/build.py check     # 会连这个 crate 一起检查
```
