//! 用合成帧跑一场比赛，看求值器到底产出什么。
//!
//! ```bash
//! cargo run --example simulate                        # 内置 gt3，正赛
//! cargo run --example simulate -- f1-2026             # 换内置预设
//! cargo run --example simulate -- gt3 qualifying      # 同一份赛规跑排位赛
//! cargo run --example simulate -- gt3 qualifying 8     # 8 秒排位，到点挥格旗
//! cargo run --example simulate -- examples/rulesets/weekend-cup.toml   # 加载文件
//! ```
//!
//! 第二个参数是会话类型（`practice` / `qualifying` / `race` / `sprint`，默认 `race`），
//! 第三个是计时会话的时长（秒，省略 = 不限时）。换一下就能看到同一份赛规在排位赛里
//! 「只删圈、不罚时」，以及计时会话到点自动结束。
//!
//! 这个例子同时是一道门：它只依赖本 crate 的公开 API 就能跑起来，
//! 说明 `vettura-race-control` 真的不粘 Godot / Jolt。

use vettura_race_control::{
    CarFrame, CarId, EventKind, RaceControl, RaceEvent, RuleSet, SessionConfig, SessionKind,
    TickFrame,
};

const HZ: u32 = 120;

fn main() {
    let source = std::env::args().nth(1).unwrap_or_else(|| "gt3".to_owned());
    let rules = match load(&source) {
        Ok(rules) => rules,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    let stamp = rules.stamp();
    let clock_hz = rules.clock.tick_hz;
    println!(
        "赛规 {} rev{} schema{} #{:016x}  {}",
        stamp.id, stamp.revision, stamp.schema, stamp.digest, rules.name
    );

    let kind = match std::env::args().nth(2) {
        None => SessionKind::Race,
        Some(name) => match name.parse::<SessionKind>() {
            Ok(parsed) => parsed,
            Err(message) => {
                eprintln!("{message}");
                std::process::exit(1);
            }
        },
    };
    // 排位/练习没有「跑完 N 圈」这件事，圈数交给 0（不限）。
    // 按口径判断，新加的 Hyperpole / Shootout 自动落进同一支。
    let total_laps = if kind.class().can_serve_penalty() {
        5
    } else {
        0
    };
    // 第三个参数是计时会话的时长（秒）；省略就是不限时，跑满 20 秒的模拟窗口。
    let duration_s = std::env::args()
        .nth(3)
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|seconds| *seconds > 0.0);

    let mut control = RaceControl::new(
        rules,
        SessionConfig {
            kind,
            total_laps,
            duration_s,
            standing_start: true,
        },
    )
    .expect("规则集应通过校验");
    println!(
        "tick_hz {}  会话 {}  圈数 {total_laps}\n",
        clock_hz,
        kind.as_str()
    );

    let mut cars = vec![cruising(0), cruising(1), cruising(2)];
    let mut printed = 0usize;

    for tick in 0..(HZ as u64 * 20) {
        let seconds = tick as f64 / f64::from(HZ);
        script(&mut cars, seconds);

        let mut frame = TickFrame {
            tick,
            racing: true,
            cars: cars.clone(),
            contacts: Vec::new(),
        };
        // 第 6 秒：0 号车追尾 1 号车（后车全责）。
        if tick == HZ as u64 * 6 {
            frame.contacts.push(vettura_race_control::Contact {
                a: 0,
                b: 1,
                severity: 0.62,
            });
        }
        control.update(&frame);

        for event in control.events().iter().skip(printed) {
            println!("t={seconds:5.2}  {}", describe(event));
        }
        printed = control.events().len();
    }

    println!("\n名次（修正后时间）");
    println!(
        "{:<4} {:<3} {:<4} {:>9}  time",
        "pos", "car", "lap", "penalty"
    );
    for standing in control.standings() {
        println!(
            "{:<4} {:<4} {:<4} {:>9.2}  {}",
            standing.position,
            standing.car,
            standing.lap,
            standing.pending_time_s,
            standing
                .corrected_time_s()
                .map_or_else(|| "-".to_owned(), |time| format!("{time:.2}")),
        );
    }

    let view = control.view();
    println!(
        "\nphase={:?} flag={:?} limit={:?}",
        view.session.phase, view.session.flag, view.session.speed_limit_mps
    );
    println!("\n每车状态");
    for car in &view.cars {
        let tickets: Vec<String> = car
            .penalties
            .iter()
            .map(|view| format!("{} ({}, {:?})", view.kind, view.event, view.status))
            .collect();
        println!(
            "car{:<3} P{:<3} 圈{:<3} 旗={:<7} 指令={:<12} 未服={:>5.2}s  {}",
            car.car,
            car.position,
            car.lap,
            format!("{:?}", car.flag),
            format!("{:?}", car.order),
            car.pending_time_s,
            tickets.join(" | "),
        );
    }
}

/// 参数可以是内置预设 id，也可以是一个 `.toml` 路径。
///
/// 相对路径先按当前目录找，找不到再按 crate 根找——`cargo run` 的工作目录是
/// 调用者的目录，不是 crate 目录，两种写法都该能用。
fn load(source: &str) -> Result<RuleSet, String> {
    if !source.ends_with(".toml") {
        return RuleSet::preset(source).map_err(|error| error.to_string());
    }
    let direct = std::path::Path::new(source);
    let path = if direct.exists() {
        direct.to_path_buf()
    } else {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(source)
    };
    let text =
        std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    RuleSet::from_toml(&text).map_err(|error| error.to_string())
}

fn cruising(car: CarId) -> CarFrame {
    CarFrame {
        car,
        lap: 0,
        progress_m: f64::from(car) * 30.0,
        position_m: [0.0, 0.0, -6.0 * f64::from(car)],
        forward: [0.0, -1.0],
        speed_mps: 30.0,
        lateral_m: 0.0,
        half_width_m: 1.0,
        wheels_off: 0,
        in_pit: false,
        pit_progress: 0.0,
        sector: 0,
        retired: false,
        limit_zone: true,
    }
}

/// 三个人各演一个「案发现场」：停住、切弯、维修区超速，最后追尾。
fn script(cars: &mut [CarFrame], seconds: f64) {
    for car in cars.iter_mut() {
        car.progress_m += car.speed_mps / f64::from(HZ);
        car.lap = (car.progress_m / 1000.0).floor() as u32;
    }

    // 0 号车：跑 2 秒后停在赛道上（黄旗）。
    cars[0].speed_mps = if seconds < 2.0 { 30.0 } else { 0.0 };

    // 1 号车：第 4 秒切弯——四轮出界，速度反而更快。
    // 切弯时速度明显更高，才「净得利」到罚线（`advantage_s = 0.30`）。
    let cutting = (4.0..4.5).contains(&seconds);
    cars[1].wheels_off = u8::from(cutting) * 4;
    cars[1].speed_mps = if cutting { 80.0 } else { 45.0 };

    // 2 号车：第 1.5 秒进站，第 2.5 秒出站；站内 72 km/h 超速（限速 60）。
    let in_pit = (1.5..2.5).contains(&seconds);
    cars[2].in_pit = in_pit;
    cars[2].pit_progress = if in_pit { 0.5 } else { 0.0 };
    cars[2].speed_mps = if in_pit { 20.0 } else { 40.0 };
}

fn describe(event: &RaceEvent) -> String {
    let car = event
        .car
        .map_or_else(|| "  -".to_owned(), |car| format!("car{car}"));
    match &event.kind {
        EventKind::Incident { event } => format!("{car}  检出 {event}"),
        EventKind::Penalty { event, penalty } => format!("{car}  罚单 {penalty}  ({event})"),
        EventKind::Served { penalty, .. } => format!("{car}  已服 {penalty}"),
        EventKind::Expired { penalty, .. } => format!("{car}  超期 {penalty} → 加时"),
        EventKind::Flag { flag, raised } => {
            let action = if *raised { "亮旗" } else { "撤旗" };
            format!("{car}  {action} {flag:?}")
        }
        EventKind::Phase { phase } => format!("{car}  {phase:?}"),
        EventKind::Order { order } => format!("{car}  指令 {order:?}"),
        EventKind::LapInvalid => format!("{car}  圈作废"),
        EventKind::Retired => format!("{car}  退赛"),
        EventKind::Finish { position } => format!("{car}  冲线 P{position}"),
    }
}
