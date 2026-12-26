//! Black-box contract tests for the UNSTABLE optional Rapier world backend.
//!
//! The default build only runs `default_build_compiles_without_rapier`; every
//! Rapier test is behind `feature = "unstable-rapier"` and uses only the public crate
//! API (plus the concrete-only helpers documented on `RapierWorldBackend`).

#[cfg(not(feature = "unstable-rapier"))]
#[test]
fn default_build_compiles_without_rapier() {
    // This target must compile and run without referencing any rapier3d item.
    let world = vettura_world::World::new(vettura_world::SurfaceMap::new())
        .expect("Jolt default world still constructs without the unstable-rapier feature");
    let _: vettura_world::JoltWorldBackend = world;
}

#[cfg(feature = "unstable-rapier")]
mod rapier_contract {
    use glam::{Quat, Vec3};
    use vettura_physics::{Controls, ErsMode, Pose, VehicleSpec, VehicleState};
    use vettura_world::{
        ContactEntity, DebrisShape, DebrisSnapshot, DebrisSpec, ImpactEvent, RapierWorldBackend,
        SurfaceMap, World, WorldBackend, WorldBackendError, WorldBackendResult,
    };

    const DT: f32 = 1.0 / 600.0;
    const GRAVITY: f32 = 9.80665;

    fn run<B: WorldBackend + ?Sized>(backend: &mut B, steps: usize) {
        for _ in 0..steps {
            backend.step_exact(DT).expect("step_exact(DT) must succeed");
        }
    }

    fn com(state: &VehicleState, spec: &VehicleSpec) -> Vec3 {
        state.position + state.orientation * Vec3::new(0.0, spec.cg_height_m, 0.0)
    }

    fn yaw(state: &VehicleState) -> f32 {
        let forward = state.orientation * Vec3::NEG_Z;
        (-forward.x).atan2(-forward.z)
    }

    fn assert_state_finite(state: &VehicleState, label: &str) {
        assert!(state.position.is_finite(), "{label}: position not finite");
        assert!(
            state.orientation.is_finite(),
            "{label}: orientation not finite"
        );
        assert!(
            state.linear_velocity.is_finite(),
            "{label}: linear velocity not finite"
        );
        assert!(
            state.angular_velocity.is_finite(),
            "{label}: angular velocity not finite"
        );
        assert!(state.speed_mps.is_finite(), "{label}: speed not finite");
        assert!(state.engine_rpm.is_finite(), "{label}: rpm not finite");
        for (index, wheel) in state.wheels.iter().enumerate() {
            assert!(
                wheel.rotation.is_finite(),
                "{label}: wheel {index} rotation"
            );
            assert!(
                wheel.steer_angle.is_finite(),
                "{label}: wheel {index} steer"
            );
            assert!(
                wheel.angular_velocity.is_finite(),
                "{label}: wheel {index} spin"
            );
            assert!(
                wheel.slip_ratio.is_finite(),
                "{label}: wheel {index} slip ratio"
            );
            assert!(
                wheel.slip_angle.is_finite(),
                "{label}: wheel {index} slip angle"
            );
            assert!(wheel.load_n.is_finite(), "{label}: wheel {index} load");
            assert!(wheel.load_n >= 0.0, "{label}: wheel {index} negative load");
        }
    }

    fn drive_turn(steering: f32) -> VehicleState {
        let mut backend = RapierWorldBackend::new();
        let spec = VehicleSpec::default();
        let handle = backend
            .add_vehicle(spec.clone(), Pose::default())
            .expect("add default vehicle");
        run(&mut backend, 300);
        backend
            .set_controls(
                handle,
                Controls {
                    throttle: 1.0,
                    ..Controls::default()
                },
            )
            .expect("throttle");
        run(&mut backend, 1200);
        backend
            .set_controls(
                handle,
                Controls {
                    throttle: 0.25,
                    steering,
                    ..Controls::default()
                },
            )
            .expect("steer");
        run(&mut backend, 900);
        let state = backend.vehicle_state(handle).expect("state");
        assert_state_finite(&state, "turn");
        state
    }

    #[test]
    fn backend_is_send_and_object_safe() {
        fn assert_send<T: Send + ?Sized>() {}
        assert_send::<RapierWorldBackend>();
        assert_send::<dyn WorldBackend>();
        assert_send::<Box<dyn WorldBackend>>();
        assert_send::<WorldBackendError>();

        let mut concrete = RapierWorldBackend::new();
        let dynamic: &mut dyn WorldBackend = &mut concrete;
        let handle = dynamic
            .add_vehicle(VehicleSpec::default(), Pose::default())
            .expect("vehicle via dyn");
        dynamic.step_exact(DT).expect("step via dyn");
        assert!(dynamic.vehicle_state(handle).is_some());
        assert!(dynamic.drain_impacts().is_empty());

        let mut boxed: Box<dyn WorldBackend> = Box::new(RapierWorldBackend::new());
        let handle = boxed
            .add_vehicle(VehicleSpec::default(), Pose::default())
            .expect("vehicle via boxed dyn");
        fn step_n<B: WorldBackend + ?Sized>(backend: &mut B, steps: usize) {
            for _ in 0..steps {
                backend.step_exact(DT).expect("generic step");
            }
        }
        step_n(&mut *boxed, 30);
        assert!(boxed.vehicle_state(handle).is_some());
        step_n(&mut concrete, 30);
    }

    #[test]
    fn single_car_settles_stably_on_ground() {
        let mut backend = RapierWorldBackend::new();
        let spec = VehicleSpec::default();
        let handle = backend
            .add_vehicle(spec.clone(), Pose::default())
            .expect("add vehicle");
        assert_eq!(handle.raw(), 0);
        run(&mut backend, 1800);
        let state = backend.vehicle_state(handle).expect("settled state");
        assert_state_finite(&state, "settled");
        let position = com(&state, &spec);
        assert!(
            (0.20..=0.42).contains(&position.y),
            "COM height {} outside stable ride window",
            position.y
        );
        assert!(
            state.linear_velocity.length() <= 0.05,
            "residual speed {}",
            state.linear_velocity.length()
        );
        assert!(
            state.angular_velocity.length() <= 0.05,
            "residual angular speed {}",
            state.angular_velocity.length()
        );
        assert!(state.speed_mps.abs() <= 0.05);
        assert!((state.position.x).abs() <= 0.05);
        assert!((state.position.z).abs() <= 0.05);
        assert_eq!(state.gear, 1);
        assert!(state.engine_rpm >= spec.engine.idle_rpm - 1.0e-3);
        assert!(state.engine_rpm <= spec.engine.redline_rpm + 1.0e-3);

        let quarter_weight = spec.mass_kg * GRAVITY / 4.0;
        let total_weight = spec.mass_kg * GRAVITY;
        let mut load_sum = 0.0f32;
        for (index, wheel) in state.wheels.iter().enumerate() {
            assert!(wheel.contact, "wheel {index} lost ground contact");
            assert!(
                wheel.load_n >= 0.85 * quarter_weight && wheel.load_n <= 1.15 * quarter_weight,
                "wheel {index} load {} outside quarter-weight window {quarter_weight}",
                wheel.load_n
            );
            load_sum += wheel.load_n;
        }
        assert!(
            load_sum >= 0.95 * total_weight && load_sum <= 1.05 * total_weight,
            "sum of wheel loads {load_sum} vs weight {total_weight}"
        );
        assert!(
            backend.drain_impacts().is_empty(),
            "suspension rays must not produce rigid-body impacts"
        );
    }

    #[test]
    fn throttle_accelerates() {
        let mut backend = RapierWorldBackend::new();
        let spec = VehicleSpec::default();
        let handle = backend
            .add_vehicle(spec.clone(), Pose::default())
            .expect("add vehicle");
        run(&mut backend, 300);
        let start = backend.vehicle_state(handle).expect("start state");
        backend
            .set_controls(
                handle,
                Controls {
                    throttle: 1.0,
                    ..Controls::default()
                },
            )
            .expect("throttle");
        run(&mut backend, 1800);
        let state = backend.vehicle_state(handle).expect("end state");
        assert_state_finite(&state, "accelerating");
        assert!(
            (8.0..=40.0).contains(&state.speed_mps),
            "speed {} after 3 s full throttle",
            state.speed_mps
        );
        let travelled = start.position.z - state.position.z;
        assert!(
            (10.0..=150.0).contains(&travelled),
            "forward travel {travelled} m after 3 s"
        );
        assert!(state.position.x.abs() <= 0.5);
        assert_eq!(state.gear, 1, "no automatic upshifts in this slice");
    }

    #[test]
    fn shift_edges_change_gear_once() {
        let mut backend = RapierWorldBackend::new();
        let handle = backend
            .add_vehicle(VehicleSpec::default(), Pose::default())
            .expect("add vehicle");
        assert_eq!(backend.vehicle_state(handle).expect("state").gear, 1);

        let mut set_and_step = |controls: Controls| -> i32 {
            backend.set_controls(handle, controls).expect("controls");
            run(&mut backend, 1);
            backend.vehicle_state(handle).expect("state").gear
        };

        // Down edge: 1 -> neutral 0 -> reverse -1, clamped at -1.
        let down = Controls {
            shift_down: true,
            ..Controls::default()
        };
        assert_eq!(set_and_step(down), 0);
        assert_eq!(set_and_step(Controls::default()), 0);
        assert_eq!(set_and_step(down), -1);
        assert_eq!(set_and_step(Controls::default()), -1);
        assert_eq!(set_and_step(down), -1);
        assert_eq!(set_and_step(Controls::default()), -1);

        // Up edges from reverse: -1 -> 0 -> 1 -> 2 -> 3.
        let up = Controls {
            shift_up: true,
            ..Controls::default()
        };
        assert_eq!(set_and_step(up), 0);
        assert_eq!(set_and_step(Controls::default()), 0);
        assert_eq!(set_and_step(up), 1);
        assert_eq!(set_and_step(Controls::default()), 1);
        assert_eq!(set_and_step(up), 2);
        assert_eq!(set_and_step(Controls::default()), 2);
        assert_eq!(set_and_step(up), 3);
        assert_eq!(set_and_step(Controls::default()), 3);

        // Down edge from 3 -> 2, then simultaneous edges do nothing.
        assert_eq!(set_and_step(down), 2);
        assert_eq!(set_and_step(Controls::default()), 2);
        let both = Controls {
            shift_up: true,
            shift_down: true,
            ..Controls::default()
        };
        assert_eq!(set_and_step(both), 2);
        assert_eq!(set_and_step(Controls::default()), 2);
    }

    #[test]
    fn brake_slows_without_reversing() {
        let mut backend = RapierWorldBackend::new();
        let handle = backend
            .add_vehicle(VehicleSpec::default(), Pose::default())
            .expect("add vehicle");
        run(&mut backend, 300);
        backend
            .set_controls(
                handle,
                Controls {
                    throttle: 1.0,
                    ..Controls::default()
                },
            )
            .expect("throttle");
        run(&mut backend, 1500);
        let before = backend.vehicle_state(handle).expect("before braking");
        assert_state_finite(&before, "before brake");
        let v0 = before.speed_mps;
        assert!(v0 >= 8.0, "precondition speed {v0} too low");

        backend
            .set_controls(
                handle,
                Controls {
                    brake: 1.0,
                    ..Controls::default()
                },
            )
            .expect("brake");
        run(&mut backend, 900);
        let mid = backend.vehicle_state(handle).expect("after 1.5 s braking");
        assert_state_finite(&mid, "braking");
        assert!(
            mid.speed_mps <= 0.5 * v0,
            "speed {} did not halve from {v0}",
            mid.speed_mps
        );
        assert!(
            mid.speed_mps >= -1.0,
            "braking reversed the car to {}",
            mid.speed_mps
        );
        run(&mut backend, 600);
        let end = backend.vehicle_state(handle).expect("after braking hold");
        assert_state_finite(&end, "brake hold");
        assert!(
            (-1.0..=1.0).contains(&end.speed_mps),
            "car did not stay stopped: {}",
            end.speed_mps
        );
    }

    #[test]
    fn steering_left_right() {
        let left = drive_turn(0.5);
        let left_yaw = yaw(&left);
        let left_up = left.orientation * Vec3::Y;
        assert!(left_yaw > 0.08, "left steer yaw {left_yaw} too small");
        assert!(left_up.y > 0.5, "car rolled over in left turn");

        let right = drive_turn(-0.5);
        let right_yaw = yaw(&right);
        let right_up = right.orientation * Vec3::Y;
        assert!(right_yaw < -0.08, "right steer yaw {right_yaw} too small");
        assert!(right_up.y > 0.5, "car rolled over in right turn");
    }

    #[test]
    fn handbrake_slows_car() {
        let mut backend = RapierWorldBackend::new();
        let handle = backend
            .add_vehicle(VehicleSpec::default(), Pose::default())
            .expect("add vehicle");
        run(&mut backend, 300);
        backend
            .set_controls(
                handle,
                Controls {
                    throttle: 1.0,
                    ..Controls::default()
                },
            )
            .expect("throttle");
        run(&mut backend, 900);
        let before = backend.vehicle_state(handle).expect("before handbrake");
        assert_state_finite(&before, "before handbrake");
        let v0 = before.speed_mps;
        assert!(v0 >= 5.0, "precondition speed {v0} too low");

        backend
            .set_controls(
                handle,
                Controls {
                    handbrake: true,
                    ..Controls::default()
                },
            )
            .expect("handbrake");
        run(&mut backend, 300);
        let after = backend.vehicle_state(handle).expect("after handbrake");
        assert_state_finite(&after, "after handbrake");
        assert!(
            after.speed_mps <= v0 - 1.0,
            "handbrake only changed speed from {v0} to {}",
            after.speed_mps
        );
    }

    #[test]
    fn thin_wall_collision_reports_track_object_once() {
        let mut backend = RapierWorldBackend::new();
        let spec = VehicleSpec::default();
        let handle = backend
            .add_vehicle(spec.clone(), Pose::default())
            .expect("add vehicle");
        let wall_vertices = [
            Vec3::new(-6.0, 0.0, -15.0),
            Vec3::new(6.0, 0.0, -15.0),
            Vec3::new(6.0, 2.0, -15.0),
            Vec3::new(-6.0, 2.0, -15.0),
        ];
        let wall_triangles = [[0u32, 1, 2], [0, 2, 3]];
        let wall_id = {
            let dynamic: &mut dyn WorldBackend = &mut backend;
            dynamic
                .add_static_mesh(&wall_vertices, &wall_triangles, 0.7, 0.0)
                .expect("add wall mesh")
        };
        assert_eq!(wall_id.raw(), 0);

        backend
            .set_vehicle_velocity(handle, Vec3::new(0.0, 0.0, -60.0), Vec3::ZERO)
            .expect("set velocity");
        let mut min_com_z = f32::INFINITY;
        let mut last_state = backend.vehicle_state(handle).expect("state");
        for _ in 0..300 {
            backend.step_exact(DT).expect("wall step");
            let state = backend.vehicle_state(handle).expect("state");
            assert_state_finite(&state, "wall approach");
            min_com_z = min_com_z.min(com(&state, &spec).z);
            last_state = state;
        }
        assert!(
            min_com_z > -15.0,
            "car tunnelled through the wall: min COM z {min_com_z}"
        );
        assert!(
            last_state.position.z < -10.0 && last_state.position.z > -15.0,
            "car did not reach the wall or ended past it: z {}",
            last_state.position.z
        );

        let events = backend.drain_impacts();
        assert!(!events.is_empty(), "wall impact produced no ImpactEvent");
        let wall_event = events.iter().any(|event| {
            let forward = matches!(
                (event.a, event.b),
                (ContactEntity::Vehicle(v), ContactEntity::TrackObject(id)) if v == handle && id == wall_id
            );
            let reverse = matches!(
                (event.a, event.b),
                (ContactEntity::TrackObject(id), ContactEntity::Vehicle(v)) if id == wall_id && v == handle
            );
            (forward || reverse)
                && event.normal_impulse_ns > 0.0
                && event.friction_impulse_ns >= 0.0
                && event.impact_speed_mps > 0.0
                && event.severity > 0.0
                && event.position.is_finite()
                && event.normal.is_finite()
        });
        assert!(
            wall_event,
            "no valid vehicle/track impact event: {events:?}"
        );
        for event in &events {
            assert!(
                event.a.vehicle().is_some() || event.b.vehicle().is_some(),
                "impact events must involve at least one vehicle: {event:?}"
            );
        }
        assert!(
            backend.drain_impacts().is_empty(),
            "second drain must return an empty Vec"
        );
    }

    #[test]
    fn two_vehicles_collide_and_report_both() {
        let mut backend = RapierWorldBackend::new();
        let spec = VehicleSpec::default();
        let a = backend
            .add_vehicle(spec.clone(), Pose::default())
            .expect("vehicle A");
        let b = backend
            .add_vehicle(
                spec.clone(),
                Pose {
                    position: Vec3::new(0.0, 0.0, -8.0),
                    orientation: Quat::IDENTITY,
                },
            )
            .expect("vehicle B");
        assert_eq!((a.raw(), b.raw()), (0, 1));
        run(&mut backend, 300);
        backend
            .set_vehicle_velocity(a, Vec3::new(0.0, 0.0, -18.0), Vec3::ZERO)
            .expect("A velocity");
        backend
            .set_vehicle_velocity(b, Vec3::ZERO, Vec3::ZERO)
            .expect("B velocity");
        run(&mut backend, 600);
        let state_a = backend.vehicle_state(a).expect("state A");
        let state_b = backend.vehicle_state(b).expect("state B");
        assert_state_finite(&state_a, "vehicle A after collision");
        assert_state_finite(&state_b, "vehicle B after collision");
        assert!(
            state_b.position.z < -8.0,
            "B was not pushed forward: z {}",
            state_b.position.z
        );
        assert!(
            state_b.speed_mps > 1.0,
            "B speed {} too low after impact",
            state_b.speed_mps
        );
        assert!(
            state_a.speed_mps < 17.0,
            "A lost no speed in the collision: {}",
            state_a.speed_mps
        );

        let events = backend.drain_impacts();
        let pair_event = events.iter().any(|event| {
            matches!(
                (event.a, event.b),
                (ContactEntity::Vehicle(x), ContactEntity::Vehicle(y))
                    if (x == a && y == b) || (x == b && y == a)
            ) && event.normal_impulse_ns > 0.0
                && event.impact_speed_mps > 0.0
        });
        assert!(pair_event, "no valid vehicle-vehicle event: {events:?}");
        assert!(
            backend.drain_impacts().is_empty(),
            "second drain must return an empty Vec"
        );
    }

    #[test]
    fn debris_is_pushed_and_named() {
        let mut backend = RapierWorldBackend::new();
        let handle = backend
            .add_vehicle(VehicleSpec::default(), Pose::default())
            .expect("add vehicle");
        run(&mut backend, 300);
        let debris = backend
            .add_debris(DebrisSpec {
                shape: DebrisShape::Box {
                    half_extents: Vec3::splat(0.25),
                },
                position: Vec3::new(0.0, 0.25, -5.0),
                mass_kg: 4.0,
                ..DebrisSpec::default()
            })
            .expect("add debris");
        assert_eq!(debris.raw(), 0);
        let before = backend.debris_snapshot(debris).expect("debris before");
        assert!(before.position.is_finite());
        backend
            .set_controls(
                handle,
                Controls {
                    throttle: 1.0,
                    ..Controls::default()
                },
            )
            .expect("throttle");
        run(&mut backend, 1800);
        let after = backend.debris_snapshot(debris).expect("debris after");
        assert!(after.position.is_finite());
        assert!(after.linear_velocity.is_finite());
        let displacement = (after.position - before.position).length();
        assert!(
            displacement > 0.5,
            "debris only moved {displacement} m after being hit"
        );
        assert!(!after.sleeping, "debris must never sleep in this backend");

        let events = backend.drain_impacts();
        let debris_event = events.iter().any(|event| {
            let names_debris = event.a.debris() == Some(debris) || event.b.debris() == Some(debris);
            let names_vehicle = event.a.vehicle().is_some() || event.b.vehicle().is_some();
            names_debris && names_vehicle && event.normal_impulse_ns > 0.0
        });
        assert!(debris_event, "no valid vehicle-debris event: {events:?}");
        assert!(
            backend.drain_impacts().is_empty(),
            "second drain must return an empty Vec"
        );
    }

    #[test]
    fn invalid_inputs_and_unknown_handles() {
        let mut backend = RapierWorldBackend::new();
        for bad_dt in [
            0.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            1.0e-7,
            2.0,
        ] {
            assert!(
                matches!(
                    backend.step_exact(bad_dt),
                    Err(WorldBackendError::InvalidInput(_))
                ),
                "dt {bad_dt} must be rejected"
            );
        }
        assert!(backend.step_exact(DT).is_ok());
        assert!(backend.step_exact(1.0 / 240.0).is_ok());
        // Same accepted range as Jolt's `World::step_exact`.
        assert!(backend.step_exact(1.0e-5).is_ok());
        assert!(backend.step_exact(0.1).is_ok());

        let empty_vertices: &[Vec3] = &[];
        let empty_triangles: &[[u32; 3]] = &[];
        assert!(matches!(
            backend.add_static_mesh(empty_vertices, empty_triangles, 0.9, 0.0),
            Err(WorldBackendError::InvalidInput(_))
        ));
        let bad_vertices = [Vec3::new(f32::NAN, 0.0, 0.0)];
        assert!(matches!(
            backend.add_static_mesh(&bad_vertices, &[[0, 0, 0]], 0.9, 0.0),
            Err(WorldBackendError::InvalidInput(_))
        ));
        let triangle_vertices = [
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        assert!(matches!(
            backend.add_static_mesh(&triangle_vertices, &[[0, 1, 3]], 0.9, 0.0),
            Err(WorldBackendError::InvalidInput(_))
        ));
        assert!(matches!(
            backend.add_debris(DebrisSpec {
                position: Vec3::new(f32::NAN, 0.0, 0.0),
                ..DebrisSpec::default()
            }),
            Err(WorldBackendError::InvalidInput(_))
        ));
        assert!(matches!(
            backend.add_vehicle(
                VehicleSpec {
                    mass_kg: 0.0,
                    ..VehicleSpec::default()
                },
                Pose::default()
            ),
            Err(WorldBackendError::InvalidVehicle(_))
        ));
        assert!(matches!(
            backend.add_vehicle(
                VehicleSpec::default(),
                Pose {
                    position: Vec3::new(f32::NAN, 0.0, 0.0),
                    orientation: Quat::IDENTITY,
                }
            ),
            Err(WorldBackendError::InvalidInput(_))
        ));
        assert!(matches!(
            backend.add_vehicle(
                VehicleSpec::default(),
                Pose {
                    position: Vec3::ZERO,
                    orientation: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
                }
            ),
            Err(WorldBackendError::InvalidInput(_))
        ));

        // Failed additions must not consume handle ordinals.
        let car = backend
            .add_vehicle(VehicleSpec::default(), Pose::default())
            .expect("valid vehicle after rejected additions");
        assert_eq!(car.raw(), 0);

        // Unsupported controls fail explicitly, atomically and name the field.
        backend
            .set_controls(car, Controls::default())
            .expect("default controls accepted");
        let unsupported_cases = [
            (
                Controls {
                    throttle: 1.0,
                    abs: true,
                    ..Controls::default()
                },
                "abs",
            ),
            (
                Controls {
                    throttle: 1.0,
                    tc: true,
                    ..Controls::default()
                },
                "tc",
            ),
            (
                Controls {
                    throttle: 1.0,
                    clutch: 1.0,
                    ..Controls::default()
                },
                "clutch",
            ),
            (
                Controls {
                    throttle: 1.0,
                    ers: ErsMode::Deploy,
                    ..Controls::default()
                },
                "ers",
            ),
            (
                Controls {
                    throttle: 1.0,
                    ers: ErsMode::Attack,
                    ..Controls::default()
                },
                "ers",
            ),
            (
                Controls {
                    throttle: 1.0,
                    ers: ErsMode::Harvest,
                    ..Controls::default()
                },
                "ers",
            ),
        ];
        for (controls, field) in unsupported_cases {
            let error = backend
                .set_controls(car, controls)
                .expect_err("unsupported control must be rejected");
            assert!(
                matches!(error, WorldBackendError::InvalidInput(_)),
                "unexpected error for {field}: {error:?}"
            );
            assert!(
                error.to_string().contains(field),
                "error message should name {field}: {error}"
            );
        }
        // None of the rejected calls replaced the stored zero throttle.
        run(&mut backend, 300);
        let state = backend.vehicle_state(car).expect("state");
        assert_state_finite(&state, "after rejected controls");
        assert!(
            state.speed_mps.abs() < 0.1 && state.position.z.abs() < 0.1,
            "rejected controls leaked into motion: speed {} z {}",
            state.speed_mps,
            state.position.z
        );

        // Supported / benign requests stay accepted.
        backend
            .set_controls(
                car,
                Controls {
                    drs: true,
                    handbrake: true,
                    throttle: f32::NAN,
                    ..Controls::default()
                },
            )
            .expect("drs/handbrake/Nan-throttle accepted (NaN clamped to zero)");
        backend
            .set_controls(car, Controls::default())
            .expect("default controls accepted again");

        // Unknown vehicle handle from another world's ordinal.
        let mut other_vehicles = RapierWorldBackend::new();
        let _other0 = other_vehicles
            .add_vehicle(VehicleSpec::default(), Pose::default())
            .expect("other 0");
        let other1 = other_vehicles
            .add_vehicle(VehicleSpec::default(), Pose::default())
            .expect("other 1");
        assert_eq!(other1.raw(), 1);
        let mut only_one = RapierWorldBackend::new();
        let _one = only_one
            .add_vehicle(VehicleSpec::default(), Pose::default())
            .expect("one");
        assert!(matches!(
            only_one.set_controls(other1, Controls::default()),
            Err(WorldBackendError::UnknownVehicle)
        ));
        assert!(only_one.vehicle_state(other1).is_none());

        // Unknown debris handle: ordinal 1 from a world with two debris.
        let mut debris_a = RapierWorldBackend::new();
        let _d0 = debris_a
            .add_debris(DebrisSpec::default())
            .expect("debris 0");
        let d1 = debris_a
            .add_debris(DebrisSpec::default())
            .expect("debris 1");
        assert_eq!(d1.raw(), 1);
        let mut debris_b = RapierWorldBackend::new();
        let _only = debris_b
            .add_debris(DebrisSpec::default())
            .expect("only debris");
        assert!(debris_b.debris_snapshot(d1).is_none());

        // Errors remain backend-neutral; Jolt's default world still constructs.
        assert!(World::new(SurfaceMap::new()).is_ok());
    }

    fn replay() -> (String, String, Option<DebrisSnapshot>, Vec<ImpactEvent>) {
        let mut backend = RapierWorldBackend::new();
        let spec = VehicleSpec::default();
        let first = backend
            .add_vehicle(spec.clone(), Pose::default())
            .expect("first car");
        let second = backend
            .add_vehicle(
                spec.clone(),
                Pose {
                    position: Vec3::new(2.2, 0.0, -6.0),
                    orientation: Quat::IDENTITY,
                },
            )
            .expect("second car");
        let wall_vertices = [
            Vec3::new(-8.0, 0.0, -30.0),
            Vec3::new(8.0, 0.0, -30.0),
            Vec3::new(8.0, 2.0, -30.0),
            Vec3::new(-8.0, 2.0, -30.0),
        ];
        backend
            .add_static_mesh(&wall_vertices, &[[0, 1, 2], [0, 2, 3]], 0.7, 0.0)
            .expect("wall");
        let debris = backend
            .add_debris(DebrisSpec {
                shape: DebrisShape::Box {
                    half_extents: Vec3::splat(0.25),
                },
                position: Vec3::new(0.0, 0.25, -8.0),
                mass_kg: 4.0,
                ..DebrisSpec::default()
            })
            .expect("debris");

        run(&mut backend, 300);
        backend
            .set_controls(
                first,
                Controls {
                    throttle: 1.0,
                    ..Controls::default()
                },
            )
            .expect("first throttle");
        backend
            .set_controls(
                second,
                Controls {
                    throttle: 0.6,
                    steering: 0.1,
                    ..Controls::default()
                },
            )
            .expect("second throttle");
        run(&mut backend, 600);
        backend
            .set_controls(
                first,
                Controls {
                    throttle: 0.0,
                    brake: 0.8,
                    ..Controls::default()
                },
            )
            .expect("first brake");
        backend
            .set_controls(
                second,
                Controls {
                    throttle: 0.8,
                    steering: -0.2,
                    ..Controls::default()
                },
            )
            .expect("second steer");
        run(&mut backend, 500);
        backend
            .set_controls(
                first,
                Controls {
                    throttle: 0.3,
                    steering: -0.1,
                    ..Controls::default()
                },
            )
            .expect("first resume");
        backend
            .set_controls(
                second,
                Controls {
                    brake: 0.5,
                    ..Controls::default()
                },
            )
            .expect("second brake");
        run(&mut backend, 400);

        let state_first = backend.vehicle_state(first).expect("first state");
        let state_second = backend.vehicle_state(second).expect("second state");
        let debris_state = backend.debris_snapshot(debris);
        let events = backend.drain_impacts();
        assert!(
            backend.drain_impacts().is_empty(),
            "second drain after replay must be empty"
        );
        (
            format!("{state_first:?}"),
            format!("{state_second:?}"),
            debris_state,
            events,
        )
    }

    #[test]
    fn replay_is_bit_identical() {
        let first = replay();
        // Interleave an unrelated backend so no shared/global state can hide.
        let mut noise = RapierWorldBackend::new();
        let _ = noise.add_vehicle(VehicleSpec::default(), Pose::default());
        run(&mut noise, 60);
        let second = replay();
        assert_eq!(first.0, second.0, "vehicle 1 state differs between runs");
        assert_eq!(first.1, second.1, "vehicle 2 state differs between runs");
        assert_eq!(first.2, second.2, "debris snapshot differs between runs");
        assert_eq!(
            first.3, second.3,
            "impact event stream differs between runs"
        );
    }

    #[test]
    fn aero_load_grows_with_speed() {
        let mut spec = VehicleSpec::default();
        spec.aero.wings.clear();
        spec.aero.downforce_coeff = 2.0;
        spec.aero.front_bias = 0.4;
        spec.aero.ride_height_fade = 0.0;
        spec.aero.side_force_coeff = 0.0;
        spec.aero.dirty_air_loss = 0.0;
        spec.drag_coefficient = 0.5;
        spec.frontal_area_m2 = 1.0;

        let measure = |speed: f32| -> Vec3 {
            let mut backend = RapierWorldBackend::new();
            let handle = backend
                .add_vehicle(spec.clone(), Pose::default())
                .expect("aero vehicle");
            run(&mut backend, 300);
            backend
                .set_vehicle_velocity(handle, Vec3::new(0.0, 0.0, -speed), Vec3::ZERO)
                .expect("aero velocity");
            backend.step_exact(DT).expect("aero step");
            let force = backend
                .last_aero_force_world_n(handle)
                .expect("aero force available");
            assert!(force.is_finite(), "aero force must be finite");
            force
        };

        let low = measure(10.0);
        let high = measure(40.0);
        let low_magnitude = low.length();
        let high_magnitude = high.length();
        assert!(low_magnitude > 0.0, "low-speed aero force is zero");
        assert!(high_magnitude > 0.0, "high-speed aero force is zero");
        assert!(
            high_magnitude > 10.0 * low_magnitude,
            "aero force did not grow with speed: low {low_magnitude}, high {high_magnitude}"
        );
        assert!(
            high.y < 0.0 && high.y.abs() > 0.5 * high_magnitude,
            "high-speed aero load should be downforce-dominated: {high:?}"
        );
        assert!(
            low.y < 0.0,
            "low-speed aero load should include downward force: {low:?}"
        );
    }

    // Compile-time reminder that the trait signatures stay object safe.
    fn _accepts_trait_object(_: &mut dyn WorldBackend) {}
    fn _accepts_result(_: WorldBackendResult<()>) {}
}
