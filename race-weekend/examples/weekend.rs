//! 打印一份清单跑完整个周末的结果。
//!
//! ```bash
//! cargo run --example weekend                    # 内置 f1-standard
//! cargo run --example weekend -- f1-sprint       # 换清单
//! cargo run --example weekend -- gt3-double
//! cargo run --example weekend -- kart-club
//! ```

use vettura_race_control::CarId;
use vettura_race_weekend::{
    OutcomeRow, Progress, SessionOutcome, Weekend, WeekendPlan, preset, preset_ids,
};

fn main() {
    let id = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "f1-standard".to_owned());
    let plan = match preset(&id) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    print_plan(&plan);

    // 20 台车，车号就是报名顺序。
    let entries: Vec<CarId> = (1..=20).collect();
    let mut weekend = Weekend::new(plan, entries.clone()).expect("可以开工");

    while let Ok(setup) = weekend.begin() {
        let lane = match setup.lane.advance {
            Some(advance) => format!("晋级 {advance}"),
            None => "完赛".to_owned(),
        };
        let length = match (setup.lane.laps, setup.lane.duration_s) {
            (Some(laps), _) => format!("{laps} 圈"),
            (_, Some(seconds)) => format!("{} 分钟", seconds / 60),
            _ => "不限".to_owned(),
        };
        println!(
            "\n▶ {:<18} {:<18} 第 {}/{} 段  {:<8} {:<10} 发车 {} 台",
            setup.session,
            setup.kind.as_str(),
            setup.segment + 1,
            setup.segments,
            length,
            lane,
            setup.grid.len()
        );
        println!(
            "  赛规 {}  发车顺序 {}",
            setup.ruleset,
            head(&setup.grid, 8)
        );

        // 合成一份「按发车格完赛」的结果——示例只需要把流程走通，
        // 真实比赛里这份结果来自 `RaceControl::view()`。
        let outcome = SessionOutcome {
            session: setup.session.clone(),
            segment: setup.segment,
            kind: setup.kind,
            rows: setup
                .grid
                .iter()
                .enumerate()
                .map(|(index, car)| OutcomeRow {
                    car: *car,
                    position: index as u32 + 1,
                    best_lap_s: matches!(
                        setup.kind.class(),
                        vettura_race_control::SessionClass::Practice
                            | vettura_race_control::SessionClass::Qualifying
                    )
                    .then_some(80.0 + index as f64 * 0.1),
                    total_time_s: None,
                    retired: false,
                })
                .collect(),
        };

        match weekend.finish(outcome).expect("finish") {
            Progress::NextSegment { segment, .. } => {
                println!("  → 进入第 {} 段", segment + 1);
            }
            Progress::NextSession { session, next } => match next {
                Some(next) => println!("  ✓ {session} 结束 → 下一节 {next}"),
                None => println!("  ✓ {session} 结束 → 周末收工"),
            },
        }
    }

    println!("\n===== 周末结果 =====");
    for session in weekend.plan().sessions.clone() {
        if let Some(outcome) = weekend.outcome(&session.id) {
            println!(
                "{:<18} {:<18} {} 台  前五 {}",
                session.id,
                session.kind.as_str(),
                outcome.rows.len(),
                head(&outcome.order(), 5)
            );
        }
    }
}

fn print_plan(plan: &WeekendPlan) {
    let stamp = plan.stamp();
    println!(
        "清单 {} rev{} schema{} #{:016x}  {}",
        stamp.id, stamp.revision, stamp.schema, stamp.digest, plan.name
    );
    println!("默认赛规 {}", plan.ruleset);
    println!("可用清单 {}", preset_ids().join(" / "));
    println!("\n流程：");
    for (index, session) in plan.sessions.iter().enumerate() {
        let length = match (session.laps, session.duration_s) {
            (Some(laps), _) => format!("{laps} 圈"),
            (_, Some(seconds)) => format!("{} 分钟", seconds / 60),
            _ => match session.segments.len() {
                0 => "不限".to_owned(),
                n => format!("{n} 段"),
            },
        };
        let grid = match &session.grid {
            // 第一节没有「上一节」，`previous` 实际退回报名顺序。
            vettura_race_weekend::GridSource::Named(name) if name == "previous" && index == 0 => {
                "entry（报名顺序）".to_owned()
            }
            vettura_race_weekend::GridSource::Named(name) => name.clone(),
            vettura_race_weekend::GridSource::Reversed(grid) => {
                format!("{} 倒序 {}", grid.from, grid.reverse)
            }
        };
        println!(
            "  {}. {:<18} {:<18} {:<10} 发车格 {}",
            index + 1,
            session.id,
            session.kind.as_str(),
            length,
            grid
        );
    }
}

fn head(cars: &[CarId], count: usize) -> String {
    let shown: Vec<String> = cars.iter().take(count).map(|car| car.to_string()).collect();
    if cars.len() > count {
        format!("{} …(+{})", shown.join(","), cars.len() - count)
    } else {
        shown.join(",")
    }
}
