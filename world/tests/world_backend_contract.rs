//! `WorldBackend` Phase A 契约测试：对象安全 / `Send` / 行为保持。
//!
//! 只走公开 API。所有"适配端"调用都显式经 `&mut dyn WorldBackend` 或
//! `Box<dyn WorldBackend>`，避免误调 `World` 的固有同名方法。

use glam::{Quat, Vec3};
use vettura_physics::{Controls, Pose, VehicleSpec};
use vettura_world::{
    ContactEntity, DebrisShape, DebrisSpec, JoltWorldBackend, SurfaceMap, World, WorldBackend,
    WorldBackendError,
};

/// 规范固定步长（600 Hz）。
const DT: f32 = 1.0 / 600.0;
/// 既有碰撞场景使用的步长（240 Hz）。
const DT240: f32 = 1.0 / 240.0;

fn assert_send<T: Send + ?Sized>() {}

/// 经泛型约束推进 `steps` 步；`?Sized` 让 `&mut dyn WorldBackend` 也能直接传入。
fn step_n<B: WorldBackend + ?Sized>(backend: &mut B, dt: f32, steps: usize) {
    for step in 0..steps {
        backend
            .step_exact(dt)
            .unwrap_or_else(|error| panic!("step {step} failed: {error}"));
    }
}

fn throttle_controls(throttle: f32) -> Controls {
    Controls {
        throttle,
        ..Controls::default()
    }
}

/// T1：`WorldBackend: Send` 且对象安全；同一泛型助手可接具体后端与 trait object。
#[test]
fn world_backend_is_send_and_object_safe() {
    assert_send::<World>();
    assert_send::<dyn WorldBackend>();
    assert_send::<Box<dyn WorldBackend>>();
    assert_send::<WorldBackendError>();

    // 拥有式 trait object（`Box<dyn WorldBackend>` 自身满足 `Send`），可真实推进物理。
    let mut boxed: Box<dyn WorldBackend> = Box::new(World::new(SurfaceMap::new()).unwrap());
    step_n(&mut *boxed, DT, 2);

    // 同一泛型助手接具体 `&mut World`，再接 `&mut dyn WorldBackend`。
    let mut world = World::new(SurfaceMap::new()).unwrap();
    step_n(&mut world, DT, 2);
    let dynamic: &mut dyn WorldBackend = &mut world;
    let handle = dynamic
        .add_vehicle(VehicleSpec::default(), Pose::default())
        .unwrap();
    step_n(dynamic, DT, 2);
    assert!(dynamic.vehicle_state(handle).is_some());
}

/// T2：`JoltWorldBackend` 是 `World` 的零成本类型别名，两种调用路径看到同一状态。
#[test]
fn jolt_world_backend_alias_is_world() {
    let mut backend: JoltWorldBackend = World::new(SurfaceMap::new()).unwrap();
    let handle = World::add_vehicle(&mut backend, VehicleSpec::default(), Pose::default()).unwrap();
    let as_world: &World = &backend;
    assert_eq!(handle.raw(), 0);
    assert!(World::vehicle_state(as_world, handle).is_some());
    assert!(WorldBackend::vehicle_state(&backend, handle).is_some());

    // 别名也能以 trait 方式使用。
    WorldBackend::set_controls(&mut backend, handle, throttle_controls(1.0)).unwrap();
    WorldBackend::step_exact(&mut backend, DT).unwrap();
    assert!(backend.vehicle_state(handle).is_some());
}

/// T3：`Box<dyn WorldBackend>` 上多车共存；只给 h0 油门时只有 h0 前进，h1 保持静止。
#[test]
fn multi_vehicle_controls_and_state_through_dyn() {
    let mut boxed: Box<dyn WorldBackend> = Box::new(World::new(SurfaceMap::new()).unwrap());
    let backend: &mut dyn WorldBackend = &mut *boxed;

    let h0 = backend
        .add_vehicle(VehicleSpec::default(), Pose::default())
        .unwrap();
    let h1 = backend
        .add_vehicle(
            VehicleSpec::default(),
            Pose {
                position: Vec3::new(3.0, 0.0, -8.0),
                orientation: Quat::IDENTITY,
            },
        )
        .unwrap();
    assert_ne!(h0, h1);
    assert_eq!((h0.raw(), h1.raw()), (0, 1));

    // 4 s 落地稳定。
    step_n(backend, DT, 2400);
    let start0 = backend.vehicle_state(h0).expect("h0 should exist after settling");
    let start1 = backend.vehicle_state(h1).expect("h1 should exist after settling");

    // 只给 h0 油门；h1 保持默认（全零）输入。
    backend.set_controls(h0, throttle_controls(1.0)).unwrap();
    step_n(backend, DT, 1800);

    let end0 = backend.vehicle_state(h0).expect("h0 should still exist");
    let end1 = backend.vehicle_state(h1).expect("h1 should still exist");

    let forward0 = start0.position.z - end0.position.z;
    assert!(
        forward0 > 0.5,
        "h0 should move forward along -Z: {:?} -> {:?}",
        start0.position,
        end0.position
    );
    assert!(
        end0.speed_mps > 0.0 && end0.linear_velocity.length() > 0.0,
        "h0 should be moving: speed={} velocity={:?}",
        end0.speed_mps,
        end0.linear_velocity
    );

    let drift1 = Vec3::new(
        end1.position.x - start1.position.x,
        0.0,
        end1.position.z - start1.position.z,
    )
    .length();
    assert!(
        drift1 < 0.05,
        "h1 should stay put (controls were only sent to h0), moved {drift1} m: {:?} -> {:?}",
        start1.position,
        end1.position
    );
    assert!(
        end1.linear_velocity.length() < 0.05,
        "h1 should not inherit h0's throttle: velocity={:?}",
        end1.linear_velocity
    );
    // 两车状态各归各的：h0 已离开起点，h1 仍在原位附近。
    assert!((end0.position - start0.position).length() > 0.5);
    assert!((end1.position - start1.position).length() < 0.05);
}

/// T4：经 dyn 安装静态三角网，车辆撞墙后冲击点名 `TrackObject(wall)`，drain 只消费一次。
#[test]
fn static_mesh_impacts_and_drain_through_dyn() {
    let mut world = World::new(SurfaceMap::new()).unwrap();
    let backend: &mut dyn WorldBackend = &mut world;

    let car = backend
        .add_vehicle(VehicleSpec::default(), Pose::default())
        .unwrap();

    // 朝向来车（+Z 法线）的竖直四边形墙，位于 z = -15。
    let vertices = [
        Vec3::new(-6.0, 0.0, -15.0),
        Vec3::new(6.0, 0.0, -15.0),
        Vec3::new(6.0, 2.0, -15.0),
        Vec3::new(-6.0, 2.0, -15.0),
    ];
    let triangles = [[0, 1, 2], [0, 2, 3]];
    let wall_id = backend
        .add_static_mesh(&vertices, &triangles, 0.7, 0.0)
        .unwrap();
    assert_eq!(wall_id.raw(), 0);

    // 先落地稳定。
    step_n(backend, DT240, 240);

    // `set_vehicle_velocity` 是 concrete-only 扩展，不在 trait 内；用它准备 20 m/s 来车。
    World::set_vehicle_velocity(&mut world, car, Vec3::new(0.0, 0.0, -20.0), Vec3::ZERO).unwrap();

    let backend: &mut dyn WorldBackend = &mut world;
    step_n(backend, DT240, 240);

    let impacts = backend.drain_impacts();
    let wall_hits: Vec<_> = impacts
        .iter()
        .filter(|impact| {
            matches!(impact.a, ContactEntity::TrackObject(id) if id == wall_id)
                || matches!(impact.b, ContactEntity::TrackObject(id) if id == wall_id)
        })
        .collect();
    assert!(
        !wall_hits.is_empty(),
        "expected an impact naming the static mesh {wall_id:?}, got {impacts:?}"
    );
    assert!(
        wall_hits
            .iter()
            .any(|impact| impact.normal_impulse_ns > 0.0 && impact.severity > 0.0),
        "wall impact should carry a positive normal impulse and severity, got {wall_hits:?}"
    );

    // 第二次 drain 必为空：事件只消费一次。
    let second = backend.drain_impacts();
    assert!(
        second.is_empty(),
        "second drain should be empty, got {second:?}"
    );
}

/// T5：经 dyn 生成碎片；车辆撞上碎片后碎片位移，冲击事件点名该碎片句柄。
#[test]
fn debris_spawn_and_car_impact_through_dyn() {
    let mut world = World::new(SurfaceMap::new()).unwrap();
    let backend: &mut dyn WorldBackend = &mut world;

    let car = backend
        .add_vehicle(VehicleSpec::default(), Pose::default())
        .unwrap();
    // 先让车落地稳定。
    step_n(backend, DT240, 240);

    let debris = backend
        .add_debris(DebrisSpec {
            shape: DebrisShape::Box {
                half_extents: Vec3::new(0.25, 0.25, 0.25),
            },
            position: Vec3::new(0.0, 0.25, -5.0),
            mass_kg: 4.0,
            ..DebrisSpec::default()
        })
        .unwrap();
    assert_eq!(debris.raw(), 0);

    // concrete-only 验证手段：trait 本身只承诺 `add_debris` 返回有效句柄。
    assert_eq!(world.debris_count(), 1);
    assert_eq!(world.debris_handles().collect::<Vec<_>>(), vec![debris]);
    let before = world.debris_snapshot(debris).unwrap().position;

    let backend: &mut dyn WorldBackend = &mut world;
    backend.set_controls(car, throttle_controls(1.0)).unwrap();
    // 3 s 油门直冲碎片（复现既有 `a_car_can_hit_debris_and_the_contact_names_it`）。
    step_n(backend, DT240, 720);
    let impacts = backend.drain_impacts();

    let after = world.debris_snapshot(debris).unwrap().position;
    assert!(
        (after - before).length() > 0.5,
        "the car did not move the debris: {before:?} -> {after:?}"
    );
    assert!(
        impacts
            .iter()
            .any(|event| event.a.debris() == Some(debris) || event.b.debris() == Some(debris)),
        "no impact event named the debris {debris:?}: {impacts:?}"
    );
    assert!(
        world.drain_impacts().is_empty(),
        "drained impacts should not be reported again"
    );
}

/// T6：trait 调用返回中性错误；非法步长/网格/碎片输入折叠为 `InvalidInput`，
/// 已移除车辆句柄映射为 `UnknownVehicle`，状态读取返回 `None`。
#[test]
fn neutral_errors_from_trait_calls() {
    let mut world = World::new(SurfaceMap::new()).unwrap();
    let backend: &mut dyn WorldBackend = &mut world;

    let car = backend
        .add_vehicle(VehicleSpec::default(), Pose::default())
        .unwrap();

    assert!(
        matches!(backend.step_exact(0.0), Err(WorldBackendError::InvalidInput(_))),
        "dt = 0 must be invalid input"
    );
    assert!(
        matches!(
            backend.step_exact(f32::NAN),
            Err(WorldBackendError::InvalidInput(_))
        ),
        "NaN dt must be invalid input"
    );
    assert!(
        matches!(
            backend.add_static_mesh(&[], &[], 0.9, 0.0),
            Err(WorldBackendError::InvalidInput(_))
        ),
        "empty static mesh must be invalid input"
    );
    assert!(
        matches!(
            backend.add_debris(DebrisSpec {
                position: Vec3::new(f32::NAN, 0.0, 0.0),
                ..DebrisSpec::default()
            }),
            Err(WorldBackendError::InvalidInput(_))
        ),
        "non-finite debris position must be invalid input"
    );
    assert!(
        backend.vehicle_state(car).is_some(),
        "car should still exist after rejected inputs"
    );

    // `remove_vehicle` 是 concrete-only 操作，不在 trait 内；移除后句柄失效。
    world.remove_vehicle(car).unwrap();

    let backend: &mut dyn WorldBackend = &mut world;
    assert_eq!(
        backend.set_controls(car, Controls::default()),
        Err(WorldBackendError::UnknownVehicle),
        "controls for a removed vehicle must map to UnknownVehicle"
    );
    assert!(
        backend.vehicle_state(car).is_none(),
        "a removed vehicle has no state"
    );
}

/// T8：行为保持双跑。`direct` 全程走 `World` 固有方法，`adapted` 全程经
/// `&mut dyn WorldBackend`；句柄、车辆状态、碎片快照与冲击事件必须完全一致。
#[test]
fn world_backend_matches_direct_world_bit_for_bit() {
    let mut direct = World::new(SurfaceMap::new()).unwrap();
    let mut adapted = World::new(SurfaceMap::new()).unwrap();

    let spec = VehicleSpec::default();
    let pose0 = Pose::default();
    let pose1 = Pose {
        position: Vec3::new(3.0, 0.0, -8.0),
        orientation: Quat::IDENTITY,
    };

    // 1) 两辆车，相同顺序与位姿。
    let direct_cars = [
        direct.add_vehicle(spec.clone(), pose0).unwrap(),
        direct.add_vehicle(spec.clone(), pose1).unwrap(),
    ];
    let adapted_cars = {
        let backend: &mut dyn WorldBackend = &mut adapted;
        [
            backend.add_vehicle(spec.clone(), pose0).unwrap(),
            backend.add_vehicle(spec.clone(), pose1).unwrap(),
        ]
    };

    // 2) 同一竖直四边形静态网格（direct 用固有方法，adapted 用 trait 方法）。
    let vertices = [
        Vec3::new(-6.0, 0.0, -15.0),
        Vec3::new(6.0, 0.0, -15.0),
        Vec3::new(6.0, 2.0, -15.0),
        Vec3::new(-6.0, 2.0, -15.0),
    ];
    let triangles = [[0, 1, 2], [0, 2, 3]];
    let direct_wall = direct
        .add_static_mesh(&vertices, &triangles, 0.7, 0.0)
        .unwrap();
    let adapted_wall = {
        let backend: &mut dyn WorldBackend = &mut adapted;
        backend.add_static_mesh(&vertices, &triangles, 0.7, 0.0).unwrap()
    };

    // 3) 同一碎片（direct 用 `spawn_debris`，adapted 用 trait `add_debris`）。
    let debris_spec = DebrisSpec {
        shape: DebrisShape::Box {
            half_extents: Vec3::new(0.25, 0.25, 0.25),
        },
        position: Vec3::new(0.0, 0.25, -4.0),
        mass_kg: 4.0,
        ..DebrisSpec::default()
    };
    let direct_debris = direct.spawn_debris(debris_spec).unwrap();
    let adapted_debris = {
        let backend: &mut dyn WorldBackend = &mut adapted;
        backend.add_debris(debris_spec).unwrap()
    };

    // 4) 900 步（1/600 s，共 1.5 s）：车 0 给油门 1.0，车 1 给油门 0.3。
    let inputs = [throttle_controls(1.0), throttle_controls(0.3)];
    {
        let backend: &mut dyn WorldBackend = &mut adapted;
        for _ in 0..900 {
            direct.set_controls(direct_cars[0], inputs[0]).unwrap();
            direct.set_controls(direct_cars[1], inputs[1]).unwrap();
            direct.step_exact(DT).unwrap();

            backend.set_controls(adapted_cars[0], inputs[0]).unwrap();
            backend.set_controls(adapted_cars[1], inputs[1]).unwrap();
            backend.step_exact(DT).unwrap();
        }
    }

    // 句柄分配完全一致。
    for (direct_handle, adapted_handle) in direct_cars.iter().zip(adapted_cars.iter()) {
        assert_eq!(direct_handle.raw(), adapted_handle.raw());
    }
    assert_eq!(direct_wall.raw(), adapted_wall.raw());
    assert_eq!(direct_debris.raw(), adapted_debris.raw());

    // 车辆状态逐位一致（`VehicleState` 未 derive `PartialEq`；Debug 对 f32 输出
    // 可往返的精确十进制，场景有限值，故 Debug 串逐字节相等等价于逐位一致）。
    for (direct_handle, adapted_handle) in direct_cars.iter().zip(adapted_cars.iter()) {
        let direct_state = direct.vehicle_state(*direct_handle).unwrap();
        let adapted_state = adapted.vehicle_state(*adapted_handle).unwrap();
        assert_eq!(
            format!("{direct_state:?}"),
            format!("{adapted_state:?}"),
            "vehicle state diverged for handle {direct_handle:?}"
        );
    }

    // 碎片快照与冲击事件序列逐项相等。
    assert_eq!(
        direct.debris_snapshot(direct_debris),
        adapted.debris_snapshot(adapted_debris)
    );
    let direct_impacts = direct.drain_impacts();
    let adapted_impacts = adapted.drain_impacts();
    assert!(
        !direct_impacts.is_empty(),
        "scenario should exercise the impact buffer"
    );
    assert_eq!(direct_impacts, adapted_impacts);

    // 第二次 drain 两端均为空。
    assert!(direct.drain_impacts().is_empty());
    assert!(adapted.drain_impacts().is_empty());
}
