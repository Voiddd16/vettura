//! 双叉臂硬点解算的几何测试：静置姿态、压缩外倾、主销几何、瞬心与镜像对称。

use glam::Vec3;
use vettura_physics::{CornerGeometry, CornerSide, SuspensionGeometry, WishboneHardpoints};

/// 一个可信的前角：下摆臂长、上摆臂短，两者都向车外下垂，
/// 主销后倾约 3.8°、内倾约 5.7°，带一根转向拉杆。
fn front_corner() -> WishboneHardpoints {
    WishboneHardpoints {
        car_top_front: Vec3::new(0.26, 0.18, 0.12),
        car_top_rear: Vec3::new(0.26, 0.18, -0.12),
        car_bottom_front: Vec3::new(0.36, -0.05, 0.15),
        car_bottom_rear: Vec3::new(0.36, -0.05, -0.15),
        tyre_top: Vec3::new(0.09, 0.14, -0.02),
        tyre_bottom: Vec3::new(0.06, -0.16, 0.0),
        car_steer: Some(Vec3::new(0.38, -0.035, 0.10)),
        tyre_steer: Some(Vec3::new(0.10, -0.135, 0.09)),
    }
}

fn mirrored(hardpoints: &WishboneHardpoints) -> WishboneHardpoints {
    let flip = |point: Vec3| Vec3::new(-point.x, point.y, point.z);
    WishboneHardpoints {
        car_top_front: flip(hardpoints.car_top_front),
        car_top_rear: flip(hardpoints.car_top_rear),
        car_bottom_front: flip(hardpoints.car_bottom_front),
        car_bottom_rear: flip(hardpoints.car_bottom_rear),
        tyre_top: flip(hardpoints.tyre_top),
        tyre_bottom: flip(hardpoints.tyre_bottom),
        car_steer: hardpoints.car_steer.map(flip),
        tyre_steer: hardpoints.tyre_steer.map(flip),
    }
}

fn derived(
    hardpoints: WishboneHardpoints,
    side: CornerSide,
    camber_deg: f32,
) -> SuspensionGeometry {
    let geometry = CornerGeometry::new(hardpoints, side, camber_deg.to_radians())
        .expect("hardpoints should solve");
    geometry
        .derive(0.33)
        .expect("geometry should derive a usable suspension curve")
}

#[test]
fn a_plausible_corner_solves_and_reports_its_steering_axis() {
    let geometry = derived(front_corner(), CornerSide::Left, -2.0);

    let caster_deg = geometry.caster_rad.to_degrees();
    let kpi_deg = geometry.kingpin_inclination_rad.to_degrees();
    assert!(
        (2.0..8.0).contains(&caster_deg),
        "caster should be a few degrees back, got {caster_deg}"
    );
    assert!(
        (2.0..10.0).contains(&kpi_deg),
        "KPI should lean the top in, got {kpi_deg}"
    );

    // 短上摆臂 + 长下摆臂：压缩时外倾变负。
    assert!(
        geometry.camber_gain_rad_per_m < -0.05,
        "bump should gain negative camber, got {}",
        geometry.camber_gain_rad_per_m
    );
    assert!(geometry.camber_gain_rad_per_m > -4.0);

    // 主销接地点在接触点前方 → 正拖距；偏移距是有限的小量。
    assert!(
        geometry.caster_trail_m > 0.0 && geometry.caster_trail_m < 0.1,
        "trail {}",
        geometry.caster_trail_m
    );
    assert!(geometry.scrub_radius_m.abs() < 0.1);

    // 静态外倾就是输入值，压缩 2 cm 后应落到负方向。
    assert!((geometry.camber_rad(0.0).to_degrees() + 2.0).abs() < 1e-3);
    assert!(geometry.camber_rad(0.02) < geometry.camber_rad(0.0));

    // 侧倾中心：左轮中线在 +0.8 m（track 1.6）。
    let roll_centre = geometry
        .roll_centre_height_m(0.33, 0.8)
        .expect("front view instant centre should exist");
    // 摆臂在 front view 收敛得比较陡，侧倾中心因此偏高——但必须是地面以上的
    // 有限值，而不是把轮心当基准的坐标。
    assert!(
        (0.10..0.50).contains(&roll_centre),
        "roll centre {roll_centre} m above the ground"
    );

    // 纵向铰轴（前后铰点等高）不产生几何抗俯仰：瞬心在无穷远，返回 None。
    assert!(geometry.anti_pitch_fraction(2.8, 0.5).is_none());
}

#[test]
fn the_solver_returns_the_pose_it_was_asked_for() {
    let geometry = CornerGeometry::new(front_corner(), CornerSide::Left, 0.0)
        .expect("hardpoints should solve");

    let rest = geometry.solve(0.0, 0.33).expect("rest pose");
    assert!(rest.hub_travel_m.abs() < 1e-5);
    assert!((rest.camber_rad).abs() < 1e-5);
    assert!(
        (rest.steer_rad).abs() < 1e-4,
        "static toe {}",
        rest.steer_rad
    );

    for travel in [-0.04, -0.01, 0.01, 0.04] {
        let pose = geometry
            .solve_at_travel(travel, 0.33)
            .unwrap_or_else(|| panic!("travel {travel} should solve"));
        assert!(
            (pose.hub_travel_m - travel).abs() < 1e-3,
            "asked {travel}, got {}",
            pose.hub_travel_m
        );
    }
}

#[test]
fn bump_steer_is_small_and_flips_with_the_side() {
    let left = derived(front_corner(), CornerSide::Left, -2.0);
    let right = derived(mirrored(&front_corner()), CornerSide::Right, -2.0);

    assert!(
        left.bump_steer_rad_per_m.abs() < 0.2,
        "bump steer {} rad/m",
        left.bump_steer_rad_per_m
    );
    // 镜像的转向节臂：同样的压缩把两轮拉向相反方向。
    assert!(
        (left.bump_steer_rad_per_m + right.bump_steer_rad_per_m).abs() < 1e-3,
        "{} vs {}",
        left.bump_steer_rad_per_m,
        right.bump_steer_rad_per_m
    );
}

#[test]
fn mirrored_corners_agree_on_everything_but_scrub() {
    let left = derived(front_corner(), CornerSide::Left, -2.0);
    let right = derived(mirrored(&front_corner()), CornerSide::Right, -2.0);

    assert!((left.camber_gain_rad_per_m - right.camber_gain_rad_per_m).abs() < 1e-3);
    assert!((left.caster_rad - right.caster_rad).abs() < 1e-4);
    assert!((left.kingpin_inclination_rad - right.kingpin_inclination_rad).abs() < 1e-4);
    assert!((left.caster_trail_m - right.caster_trail_m).abs() < 1e-4);
    // 偏移距是带符号的「主销接地点在内侧为正」：两侧的物理符号相同。
    assert!(
        (left.scrub_radius_m - right.scrub_radius_m).abs() < 1e-3,
        "{} vs {}",
        left.scrub_radius_m,
        right.scrub_radius_m
    );
}

#[test]
fn degenerate_hardpoints_are_rejected_instead_of_guessed() {
    let mut coincident = front_corner();
    coincident.tyre_top = Vec3::ZERO;
    coincident.tyre_bottom = Vec3::ZERO;
    assert!(CornerGeometry::new(coincident, CornerSide::Left, 0.0).is_none());

    let mut horizontal_kingpin = front_corner();
    horizontal_kingpin.tyre_top = Vec3::new(0.09, -0.16, 0.0);
    assert!(CornerGeometry::new(horizontal_kingpin, CornerSide::Left, 0.0).is_none());

    let mut non_finite = front_corner();
    non_finite.car_top_front = Vec3::new(f32::NAN, 0.0, 0.0);
    assert!(CornerGeometry::new(non_finite, CornerSide::Left, 0.0).is_none());
}

#[test]
fn a_rear_corner_without_a_tie_rod_still_solves() {
    let mut rear = front_corner();
    rear.car_steer = None;
    rear.tyre_steer = None;
    let geometry = CornerGeometry::new(rear, CornerSide::Left, 0.0).expect("rear corner");
    let geometry = geometry.derive(0.34).expect("rear geometry");
    assert!(geometry.bump_steer_rad_per_m.abs() < 1e-6);
    assert!(geometry.camber_gain_rad_per_m < 0.0);
}

#[test]
fn an_inclined_wishbone_axis_gives_a_geometric_anti_dive_share() {
    // 前铰点比后铰点高 2 cm：侧视铰轴前高后低，才有抗俯仰几何。
    let mut inclined = front_corner();
    inclined.car_bottom_front.y += 0.06;
    inclined.car_top_front.y += 0.01;
    // 后轴没有转向拉杆；抗俯仰只取决于摆臂铰轴，与 toe link 无关。
    inclined.car_steer = None;
    inclined.tyre_steer = None;
    let geometry = derived(inclined, CornerSide::Left, -2.0);

    let anti = geometry
        .anti_pitch_fraction(2.8, 0.5)
        .expect("inclined axes should meet in side view");
    assert!(
        (0.0..=0.5).contains(&anti),
        "anti pitch share should be bounded, got {anti}"
    );
    assert!(
        geometry
            .side_view_angle_rad
            .is_some_and(|angle| angle > 0.0),
        "the instant centre should sit above the contact patch"
    );
}
