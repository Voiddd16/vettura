# 迁移检查清单

> 未实现提案，非当前代码。

> 碰撞与多体世界检查项见 [`physics-collision-design.md`](physics-collision-design.md) §7。

## 使用前必读

此清单旨在确保从当前物理架构成功迁移到新架构（Jolt 为默认，Rapier3D 为可选，后端必须实现全部控制面）。请在每一步完成后勾选（☑），并在出现问题时立即暂停。

## 第一阶段：前期准备

### 1.1 环境确认
- [ ] 当前已安装 Rust toolchain (rustc 1.101+)
- [ ] Godot 4.8+ 编辑器已安装
- [ ] 已克隆项目仓库至本地
- [ ] 备份当前 `physics/` 与 `ext/sim/` 目录

### 1.2 文档审阅
- [ ] 已阅读 `docs/physics/physics-backend-abstraction.md`
- [ ] 已阅读 `docs/physics/physics-rapier3d-adapter.md`
- [ ] 已阅读 `docs/physics/physics-chrono-removal.md`
- [ ] 已阅读 `docs/physics/physics-migration-checklist.md` (如已创建)

### 1.3 工具检查
- [ ] `cargo` 工具可用
- [ ] `godot` 编辑器可用 (命令行或 GUI)
- [ ] 磁盘剩余空间 > 2GB (编译时可能需要)

## 第二阶段：Cargo.toml 修改

### 2.1 feature 矩阵调整
- [ ] 编辑 `physics/Cargo.toml`
- [ ] 将 `default` 从 `["jolt-backend", "chrono-backend"]` 修改为 `["jolt-backend"]`
- [ ] 确认 `chrono-backend` feature 已从默认中移除
- [ ] (可选) 添加 `rapier3d-backend = ["rapier3d/derive"]` 到 features 部分
- [ ] 保存文件

### 2.2 验证构建
- [ ] 运行 `cargo clean --lib`
- [ ] 运行 `cargo build --features jolt-backend`
- [ ] 确认编译成功 (无错误、无关键警告)
- [ ] 记录编译耗时

## 第三阶段：源码标记

### 3.1 统一 trait 口径（v3，见 `physics-backend-abstraction.md` §1）
- [ ] 确认 `physics::VehicleBackend`（`spec/state/reset/step(dt, &Controls)`）签名不变，`Simulation` 不变
- [ ] 逐后端核对 `Controls` 全字段覆盖与缺硬件降级（`drs` / `ers` / `gearbox` 子规格）
- [ ] 停用 `VehicleControlInterface` / `PhysicsBackend` / `VehicleDataAccess` / `PhysicsStepper` 命名
- [ ] 如引入 `BackendExtension`，只放带默认实现的技术能力查询，不作为 `VehicleBackend` supertrait

### 3.2 世界级碰撞契约
- [ ] 把现有 `world::World` 提炼为 `WorldBackend`（`JoltWorldBackend`，无行为变化）
- [ ] 碰撞分层、CCD、1/600 s 固定步长与 `ImpactEvent` 核对见 `physics-collision-design.md`

## 第四阶段：Godot 项目配置

### 4.1 project.godot 修改
- [ ] 编辑 `project.godot`
- [ ] 移除 `physics/3d/chrono_enabled` (如存在)
- [ ] 移除 `physics/3d/chrono_config_path` (如存在)
- [ ] 确认 `physics_server/3d/physics_engine = "Jolt Physics"` (或保持默认)
- [ ] 保存文件

### 4.2 Godot 编辑器重启
- [ ] 关闭 Godot 编辑器
- [ ] 重新打开项目
- [ ] 确认不再有 "Chrono" 相关的警告或错误
- [ ] 保存项目

## 第五阶段：功能验收

### 5.1 基础功能测试
- [ ] 运行 `cargo test --features jolt-backend` (如有测试)
- [ ] 在 Godot 编辑器中启动场景
- [ ] 车辆能够移动 (前进/后退)
- [ ] 方向盘转向正常工作
- [] 轮子转动 (在 Godot 中查看轮子旋转)
- [ ] 悬架压陷 (载入车辆，观察车身高度)

### 5.2 性能测试
- [ ] 启动 Godot headless 模拟: `/Applications/Godot.app/Contents/MacOS/Godot --headless --path . --quit-after 600 res://probes/baseline.tscn`
- [] 检查是否在 600 帧内退出 (每帧 ~16.7ms，总时长 ~10秒)
- [] 观察控制台输出是否无错误
- [] 测量帧率 (期望保持在目标 FPS 以内，±5%)

### 5.3 关键场景测试
- [] 起步加速 (0 -> 100 km/h)
- [] 急转弯 (测试悬架关节稳定性)
- [] 紧急刹车 (测试动力学行为)
- [] 倒车 (测试后向运动)

### 5.4 回退测试
- [ ] 有需要时：`cargo build --features jolt-backend` 再次验证
- [ ] 确认若误操作，系统能回退到上一状态

## 第六阶段：可选的 Rapier3D 启动

### 6.1 启用 Rapier3D
- [ ] 编辑 `physics/Cargo.toml`
- [ ] 添加 `rapier3d-backend` 到默认 feature 或单独指定
- [ ] `cargo build --features rapier3d-backend`
- [ ] 确认编译成功

### 6.2 Godot 配置 (如有自定义编译)
- [ ] 如有需要，自行编译 godot-rapier GDExtension
- [ ] 在 project.godot 中将 `physics_engine` 改为 "Rapier3D Physics" (若有对应插件)
- [ ] 测试基本功能 (步骤 5 中的相同项目)

### 6.3 对比测试 (Optional)
- [ ] 运行相同场景下的性能对比 (可选)
- [ ] 记录帧率差异
- [ ] 记录关节稳定性观察
- [ ] 如有显著收益，记录于文档

## 第七阶段：最终确认

### 7.1 清单完整性
- [ ] 所有上项均已勾选 (或已标记为 "不适用/暂停") 
- [ ] 团队成员已知晓变更内容
- [ ] 如有团队成员离职或加入，进行知识转移

### 7.2 团队沟通
- [ ] 已在团队会议中提及本次迁移
- [ ] 如有问题，在 issue tracker 中创建条目
- [ ] 文档已推送至仓库 (git add + git commit)

### 7.3 正式标记
- [ ] 此次迁移在 `CHANGELOG.md` 中有记录
- [ ] 版本号已适当递增 (如 v2.1.0)
- [] 已向利益相关方 (如项目经理) 汇报完成情况

## 第八阶段：碰撞与多体世界（见 `physics-collision-design.md`）
- [ ] 把 `world::World` 的静态三角网/车体/碎片/冲击事件提炼为 `WorldBackend` trait
- [ ] 核对碰撞分层与过滤：车轮射线排除自身底盘，悬架与底盘不产生双支撑
- [ ] 确认固定步长 1/600 s、高速 CCD 或护栏最小厚度、车辆禁用 sleep
- [ ] `drain_impacts()` 的 `ImpactEvent` 接入遥测/赛会事故检测（仅消费纯数据）
- [ ] 通过 TC-006～TC-010 碰撞测试，且碰撞冲量进入确定性回放校验

## 应急预案

| 问题类型 | 应对措施 |
|----------|----------|
| `cargo build` 失败 | `cargo clean && cargo build --features jolt-backend` 回退；检查错误日志 |
| Godot 导出报错 | 检查 `project.godot` 是否正确移除 Chrono 设置；如有需要，恢复原配置 |
| 车辆行为异常 | 暂时保持 Jolt 默认，在测试场景中逐步尝试新范式；如有必要，推迟新范式的全面启用 |
| 文档冲突 | 参考 git 历史记录，如有冲突以最新提交为准，及时在 issue 中沟通 |

## 记录区

**迁移开始时间**：2026-12-25  
**迁移完成时间**：  
**迁移负责人**：  
**备注**：
