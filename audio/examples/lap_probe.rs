//! 用一条合成的"单圈"驾驶曲线渲染 WAV，用来听整车的音频链路。
//!
//! ```bash
//! cargo run -q --manifest-path audio/Cargo.toml --features fmod --example lap_probe -- \
//!     mods/trr_porsche_992_gt3r /tmp/lap_ext.wav ext
//! cargo run -q --manifest-path audio/Cargo.toml --features fmod --example lap_probe -- \
//!     mods/trr_porsche_992_gt3r /tmp/lap_int.wav int
//! ```
//!
//! 脚本：怠速 → 弹离合起步 → 1…6 挡各拉到 8600 → 松油（回火）→ 连续降挡 →
//! 滑行回怠速。每个换挡点都会触发换挡一次性音效和过渡层（`upsh*` / `dwsh*`）。
use std::time::Duration;

use vettura_audio::{AudioEngine, VehicleParams};

const HZ: usize = 60;

/// 一段线性插值的驾驶状态。
struct Segment {
    frames: usize,
    rpm: (f32, f32),
    throttle: (f32, f32),
    gear: i32,
    speed: (f32, f32),
    slip: f32,
    turbo: f32,
}

const fn seg(
    frames: usize,
    rpm: (f32, f32),
    throttle: (f32, f32),
    gear: i32,
    speed: (f32, f32),
    slip: f32,
    turbo: f32,
) -> Segment {
    Segment {
        frames,
        rpm,
        throttle,
        gear,
        speed,
        slip,
        turbo,
    }
}

/// 一圈的状态脚本。注释里的挡位就是 `params.gear`。
fn script() -> Vec<Segment> {
    vec![
        // 怠速暖机
        seg(90, (1200.0, 1240.0), (0.0, 0.06), 1, (0.0, 0.0), 0.0, 0.0),
        // 弹离合起步（打滑 → 牵引力控制层）
        seg(30, (1240.0, 3200.0), (0.06, 1.0), 1, (0.0, 25.0), 0.35, 0.4),
        // 1 挡拉到红线
        seg(120, (3200.0, 8600.0), (1.0, 1.0), 1, (25.0, 60.0), 0.0, 1.2),
        // 1→2
        seg(12, (8600.0, 6200.0), (1.0, 0.85), 2, (60.0, 62.0), 0.0, 1.2),
        seg(110, (6200.0, 8600.0), (0.85, 1.0), 2, (62.0, 95.0), 0.0, 1.3),
        // 2→3
        seg(12, (8600.0, 6400.0), (1.0, 0.85), 3, (95.0, 98.0), 0.0, 1.3),
        seg(110, (6400.0, 8600.0), (0.85, 1.0), 3, (98.0, 130.0), 0.0, 1.3),
        // 3→4
        seg(12, (8600.0, 6500.0), (1.0, 0.85), 4, (130.0, 133.0), 0.0, 1.3),
        seg(100, (6500.0, 8600.0), (0.85, 1.0), 4, (133.0, 170.0), 0.0, 1.3),
        // 4→5
        seg(12, (8600.0, 6600.0), (1.0, 0.85), 5, (170.0, 173.0), 0.0, 1.3),
        seg(100, (6600.0, 8600.0), (0.85, 1.0), 5, (173.0, 205.0), 0.0, 1.3),
        // 5→6
        seg(12, (8600.0, 6800.0), (1.0, 0.85), 6, (205.0, 208.0), 0.0, 1.3),
        seg(80, (6800.0, 8500.0), (0.85, 1.0), 6, (208.0, 240.0), 0.0, 1.3),
        // 弯中拖滑：打滑层应该只在这种时候出现
        seg(45, (8500.0, 8200.0), (1.0, 0.75), 6, (240.0, 232.0), 0.55, 0.9),
        // 松油（rpm > 5000 → 回火）
        seg(30, (8500.0, 8200.0), (1.0, 0.0), 6, (240.0, 238.0), 0.0, 0.2),
        // 连续降挡 6→5→4→3
        seg(10, (8200.0, 7000.0), (0.0, 0.0), 5, (238.0, 220.0), 0.0, 0.0),
        seg(10, (7000.0, 5600.0), (0.0, 0.0), 4, (220.0, 200.0), 0.0, 0.0),
        seg(10, (5600.0, 4400.0), (0.0, 0.0), 3, (200.0, 180.0), 0.0, 0.0),
        // 滑行
        seg(60, (4400.0, 1800.0), (0.0, 0.0), 3, (180.0, 120.0), 0.0, 0.0),
        // 回到怠速（风噪/胎噪随之变小）
        seg(60, (1800.0, 1200.0), (0.0, 0.0), 2, (120.0, 60.0), 0.0, 0.0),
    ]
}

fn main() {
    let car = std::env::args()
        .nth(1)
        .expect("用法: lap_probe <car dir> <out.wav> [ext|int]");
    let out = std::env::args().nth(2).expect("用法: lap_probe <car dir> <out.wav>");
    let cockpit = std::env::args().nth(3).is_some_and(|view| view == "int");
    // 第四个参数 `flyby`：车沿 -Z 从 320 m 外开过听者（原点），用来听距离衰减。
    let flyby = std::env::args().nth(4).is_some_and(|mode| mode == "flyby");

    // SAFETY: 单线程诊断程序，启动 FMOD 前设置输出。
    unsafe { std::env::set_var("VETTURA_AUDIO_WAV", &out) };
    let mut engine = match AudioEngine::start(96) {
        Ok(engine) => engine,
        Err(err) => {
            eprintln!("FMOD 不可用（需要 --features fmod 和本地 SDK）：{err}");
            return;
        }
    };
    engine.set_cache_dir(std::env::temp_dir());
    println!("loaded car: {:?}", engine.load_car(&car));
    engine.set_view(cockpit);

    // 飞越演示：车从 +320 m 驶来、越过原点再开走。
    let mut car_z = 320.0_f32;
    let mut total = 0usize;
    for segment in script() {
        for frame in 0..segment.frames {
            let t = if segment.frames <= 1 {
                1.0
            } else {
                frame as f32 / (segment.frames - 1) as f32
            };
            let lerp = |(from, to): (f32, f32)| from + (to - from) * t;
            if flyby {
                // 300 km/h ≈ 83 m/s；按 60 Hz 帧推进。
                car_z -= lerp(segment.speed) / 3.6 / HZ as f32;
                engine.set_spatial(vettura_audio::SpatialState {
                    car_position: [0.0, 0.0, car_z],
                    listener_position: [0.0, 0.0, 0.0],
                    distance_scale: 1.0,
                });
            }
            engine.set_vehicle_state(VehicleParams {
                rpm: lerp(segment.rpm),
                throttle: lerp(segment.throttle),
                load: 0.5 + 0.5 * lerp(segment.throttle),
                speed: lerp(segment.speed),
                gear: segment.gear,
                slip: segment.slip,
                tyre_load: 0.0,
                turbo_bar: segment.turbo,
            });
            engine.update().expect("update");
            std::thread::sleep(Duration::from_millis(1000 / HZ as u64));
            total += 1;
        }
    }

    let sound = engine.sound_config();
    println!(
        "sounds.ini: skid={:.2} wind={:.3}/{:.1} tyre={:.2} backfire={}..{}rpm gas<{:.2} trigger>{:.2} engine={:?}",
        sound.skid_mix_volume,
        sound.wind_volume_gain,
        sound.wind_speed_gain_1,
        sound.tyre_volume_gain,
        sound.backfire_min_rpm,
        sound.backfire_max_rpm,
        sound.backfire_max_gas,
        sound.backfire_trigger_gas,
        sound.engine_position,
    );
    println!(
        "layers: {}",
        engine
            .fallback_summary()
            .unwrap_or_else(|| "N/A".to_owned())
    );
    println!(
        "done -> {out} ({} frames, {:.1} s, view={})",
        total,
        total as f32 / HZ as f32,
        if cockpit { "int" } else { "ext" }
    );
}
