//! 一节跑完之后的结果。周末的编排只依赖这个结构，不依赖赛会内部状态。

use serde::{Deserialize, Serialize};

use vettura_race_control::{CarId, RaceView, SessionKind};

/// 一节（或一节里的一段）的最终结果。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionOutcome {
    /// 对应清单里的 `SessionPlan::id`。
    pub session: String,
    /// 第几段，0 起。单段会话恒为 0。
    #[serde(default)]
    pub segment: u32,
    pub kind: SessionKind,
    pub rows: Vec<OutcomeRow>,
}

/// 结果表里的一行。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeRow {
    pub car: CarId,
    /// 名次，1 起。排位赛就是圈速榜的名次。
    pub position: u32,
    /// 最快有效圈，秒。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_lap_s: Option<f64>,
    /// 完赛时间，秒。计时类会话为 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_time_s: Option<f64>,
    #[serde(default)]
    pub retired: bool,
}

impl SessionOutcome {
    /// 从赛会视图抓一份结果。
    ///
    /// `RaceView.cars` 已经按 `ClassificationMode` 排好（排位按最快圈、正赛按修正
    /// 时间），所以这里只照抄 `position`，不重新排序——重排就是第三套真相。
    pub fn from_view(session: impl Into<String>, view: &RaceView) -> Self {
        Self::from_view_at(session, 0, view)
    }

    /// 抓一份分段结果。
    pub fn from_view_at(session: impl Into<String>, segment: u32, view: &RaceView) -> Self {
        let mut rows: Vec<OutcomeRow> = view
            .cars
            .iter()
            .map(|car| OutcomeRow {
                car: car.car,
                position: car.position,
                best_lap_s: car.best_lap_s,
                total_time_s: car.finish_time_s,
                retired: car.retired,
            })
            .collect();
        rows.sort_by_key(|row| row.position);
        Self {
            session: session.into(),
            segment,
            kind: view.session.kind,
            rows,
        }
    }

    /// 按名次排好的车号。
    pub fn order(&self) -> Vec<CarId> {
        self.rows.iter().map(|row| row.car).collect()
    }

    /// 前 `count` 名（晋级用）。
    pub fn top(&self, count: u32) -> Vec<CarId> {
        let limit = count as usize;
        self.rows.iter().take(limit).map(|row| row.car).collect()
    }

    /// 有没有车被退赛。
    pub fn has_retirements(&self) -> bool {
        self.rows.iter().any(|row| row.retired)
    }
}

/// 把正序发车格的前 `count` 名倒过来，其余保持原序。
///
/// F2 的倒序发车就是这么定义的：前 10 名倒序，第 11 名起按原顺序。
/// `count` 超过车数时全部倒序。
pub fn reverse_grid(order: &[CarId], count: u32) -> Vec<CarId> {
    let mut grid = order.to_vec();
    let limit = (count as usize).min(grid.len());
    grid[..limit].reverse();
    grid
}
