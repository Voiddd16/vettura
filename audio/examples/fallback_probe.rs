//! FSB 混音验收探针：加载真实 AC bank，按 rpm 台阶渲染 WAV。
//!
//! ```bash
//! cargo run -q --manifest-path audio/Cargo.toml --features fmod --example fallback_probe -- \
//!     "mods/trr_porsche_992_gt3r" /tmp/fallback.wav
//! ```
//!
//! 每段 1 秒、rpm 从 1000 到 8000 每 1000 一段（共 8 段），油门固定 0.5。
//! 用 ffmpeg 量每段峰值/RMS：
//!
//! ```bash
//! ffmpeg -hide_banner -i /tmp/fallback.wav -af "astats=metadata=1:reset=1" -f null -
//! ```
//!
//! 验收标准：所有段峰值 ≤ -1 dBFS（limiter 生效）、相邻段响度差 < 3 dB、
//! 没有静音段（RMS 不为 0）。
use std::time::Duration;

use vettura_audio::{AudioEngine, VehicleParams};

const FRAMES_PER_STEP: usize = 60;

fn main() {
    let car = std::env::args()
        .nth(1)
        .expect("用法: fallback_probe <car dir> <out.wav>");
    let out = std::env::args()
        .nth(2)
        .expect("用法: fallback_probe <car dir> <out.wav> [throttle]");
    let throttle = std::env::args()
        .nth(3)
        .and_then(|value| value.parse::<f32>().ok())
        .unwrap_or(0.5);
    // 第四个参数：`int` = 座舱视角（走 engine_int 那套层），默认车外。
    let cockpit = std::env::args().nth(4).is_some_and(|view| view == "int");

    // SAFETY: 单线程诊断程序，启动 FMOD 前设置。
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

    let steps: Vec<f32> = (1..=8).map(|step| step as f32 * 1000.0).collect();
    for rpm in &steps {
        println!("step rpm={rpm}");
        for _ in 0..FRAMES_PER_STEP {
            engine.set_vehicle_state(VehicleParams {
                rpm: *rpm,
                throttle,
                load: 0.5,
                speed: 120.0,
                gear: 3,
                slip: 0.0,
                tyre_load: 0.0,
                turbo_bar: 0.0,
            });
            engine.update().expect("update");
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    println!(
        "layers: {}",
        engine
            .fallback_summary()
            .unwrap_or_else(|| "N/A".to_owned())
    );
    println!("done -> {out} ({} steps x 1 s)", steps.len());
}
