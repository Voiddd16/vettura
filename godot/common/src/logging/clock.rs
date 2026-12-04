//! 会话时钟：给每条记录一个**可排序**的 `(seq, mono)`，并给一次运行一个独立目录。
//!
//! # 为什么不能只靠墙钟
//!
//! `SystemTime` 会被 NTP 校时、用户手动改时间、DST 拨回去影响，日志里出现
//! "后面的事件时间更早"就是这么来的。所以：
//!
//! - `mono` 用 `Instant`（单调，永不倒退），相对**会话起点**计微秒；
//! - `wall` 只在会话起点采一次，之后的墙钟由 `起点 + mono` 推算；
//! - `seq` 是一个全局原子计数，给并发事件一个**线性化全序**。
//!
//! # seq 到底保证了什么
//!
//! 它保证「所有线程看到的顺序一致」，**不保证**「和物理世界的纳秒级先后一致」。
//! 两条事件若在程序中并发，seq 会给它们排个先后，这个先后是任意的但稳定的。
//! 对调试够用；对复现物理时序不够——那要看 `tick`。
//!
//! # 采样点与跨 sink 一致性
//!
//! `seq`/`mono` 必须在**同一次事件分发里只采一次**，否则同一条日志在
//! 文件、控制台、环形缓冲里会带着三个不同的 seq，按 seq 合并时会错位。
//! 做法：`ClockLayer` 排在所有 sink 之前（`Layered` 是 inner 先执行），
//! 它的 `on_event` 采样并写进 thread-local；后面的 sink 只读不采。
//!
//! # 乱序检测
//!
//! 采样（分配 seq）与真正写出之间有窗口：线程 A 拿到 seq=5 后被抢占，线程 B
//! 拿 seq=6 先写出去，接着 A 才写 5。文件里就会出现"5 在 6 后面"。
//! 这不是 bug 也不可避免，但**不能静默**：`note_emitted` 用 `fetch_max` 记下
//! 见过的最大 seq，谁比它小就计一次乱序，会话结束时报出来。

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// 一条记录的时间戳。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    /// 全局自增序号（从 1 开始），并发下的线性化全序。
    pub seq: u64,
    /// 相对会话起点的微秒数（单调，永不倒退）。
    pub mono_us: u64,
}

/// 进程级会话时钟。四个扩展各自一份（`tracing` 的 dispatcher 是静态链接进
/// 每个 dylib 的），但它们用同一个 pid 与同一天推出同一个目录名，所以不会
/// 各写各的目录。
pub struct SessionClock {
    seq: AtomicU64,
    mono_base: Instant,
    started_wall_ms: u128,
    max_emitted: AtomicU64,
    out_of_order: AtomicU64,
    dir_name: String,
}

static CLOCK: OnceLock<SessionClock> = OnceLock::new();

/// 取（必要时创建）进程级会话时钟。
pub fn init() -> &'static SessionClock {
    CLOCK.get_or_init(|| {
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        SessionClock {
            seq: AtomicU64::new(0),
            mono_base: Instant::now(),
            started_wall_ms: wall,
            max_emitted: AtomicU64::new(0),
            out_of_order: AtomicU64::new(0),
            dir_name: format!("{}_{}", utc_day(wall), std::process::id()),
        }
    })
}

/// 已经建过就返回，不建（避免只读路径意外初始化时钟）。
pub fn session() -> Option<&'static SessionClock> {
    CLOCK.get()
}

impl SessionClock {
    /// 分配一个新序号并取当前单调时间。
    pub fn sample(&self) -> Sample {
        // Relaxed 足够：我们只要一个唯一且各线程一致的全序，不需要额外同步语义。
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        Sample {
            seq,
            mono_us: self.mono_base.elapsed().as_micros() as u64,
        }
    }

    /// 记录"这条已经写出"，并检测乱序（写出的 seq 比见过的最大值还小）。
    pub fn note_emitted(&self, seq: u64) {
        let previous_max = self.max_emitted.fetch_max(seq, Ordering::Relaxed);
        if seq < previous_max {
            self.out_of_order.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// 已检测到的乱序条数。
    pub fn out_of_order(&self) -> u64 {
        self.out_of_order.load(Ordering::Relaxed)
    }

    /// 会话目录名：`<UTC 日期>_<pid>`。
    ///
    /// 用「日期 + pid」而不是「精确启动时刻」是必须的：四个扩展各自初始化一次
    /// 时钟，毫秒级的差异会让它们建出四个目录，把一次运行拆成四份。
    pub fn dir_name(&self) -> &str {
        &self.dir_name
    }

    /// 会话起点的墙钟（毫秒，Unix epoch）。给人看的时间由它 + `mono` 推算。
    pub fn started_wall_ms(&self) -> u128 {
        self.started_wall_ms
    }
}

// ---------------------------------------------------------------- thread-local

thread_local! {
    /// 当前事件的时间戳。由 [`begin_event`] 写入，之后的 sink 用 [`current`] 读。
    static SLOT: Cell<Option<Sample>> = const { Cell::new(None) };
}

/// 采样并覆盖 TLS（每个事件开始时调一次，**必须先于任何 sink**）。
pub fn begin_event() -> Sample {
    let sample = init().sample();
    SLOT.with(|slot| slot.set(Some(sample)));
    sample
}

/// 读当前事件的时间戳；没有就现采一个（例如单测或环形缓冲独立使用时）。
pub fn current() -> Sample {
    SLOT.with(|slot| slot.get()).unwrap_or_else(|| init().sample())
}

// ---------------------------------------------------------------- 日期

/// Unix epoch 毫秒 → `YYYY-MM-DD`（UTC）。
///
/// 不引 `chrono`：这里只要一个日期字符串，标准库 + Howard Hinnant 的
/// `civil_from_days` 就够了，也免得给四个扩展各带一个日期库。
fn utc_day(wall_ms: u128) -> String {
    let days = (wall_ms / 86_400_000) as i64;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// 自 1970-01-01 起的天数 → (年, 月, 日)。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    // 把纪元挪到 0000-03-01，让闰年落在四年周期的末尾。
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]，3 月为 0
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 判断一个目录名是不是我们生成的会话目录（`YYYY-MM-DD_<pid>`）。
///
/// 只有匹配这个严格形状的才会被自动清理——`dir` 指向用户自己的目录时，
/// 宁可不删也不能误删。
pub fn is_session_dir(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.len() < 12 {
        return false;
    }
    let digit = |index: usize| bytes.get(index).is_some_and(u8::is_ascii_digit);
    digit(0)
        && digit(1)
        && digit(2)
        && digit(3)
        && bytes[4] == b'-'
        && digit(5)
        && digit(6)
        && bytes[7] == b'-'
        && digit(8)
        && digit(9)
        && bytes[10] == b'_'
        && bytes[11..].iter().all(u8::is_ascii_digit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        // 闰日：2024-02-29 是 epoch 第 19782 天。
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    }

    #[test]
    fn utc_day_formats_zero_padded() {
        assert_eq!(utc_day(0), "1970-01-01");
        assert_eq!(utc_day(86_400_000), "1970-01-02");
    }

    #[test]
    fn session_dir_shape_is_strict() {
        assert!(is_session_dir("2026-12-04_41234"));
        assert!(!is_session_dir("2026-12-04"));
        assert!(!is_session_dir("my-saves_1234"));
        assert!(!is_session_dir("2026-12-04_41234_backup"));
        assert!(!is_session_dir("logs"));
        assert!(!is_session_dir("2026-12-04_"));
    }

    #[test]
    fn seq_is_monotonic_and_unique() {
        let sample_a = init().sample();
        let sample_b = init().sample();
        assert!(sample_b.seq > sample_a.seq);
        assert!(sample_b.mono_us >= sample_a.mono_us);
    }

    #[test]
    fn out_of_order_is_counted() {
        let clock = init();
        let before = clock.out_of_order();
        clock.note_emitted(1_000_000);
        clock.note_emitted(999_999); // 比见过的最大值小 → 记一次乱序
        assert!(clock.out_of_order() > before);
    }

    #[test]
    fn begin_event_fills_slot_for_followers() {
        let sample = begin_event();
        assert_eq!(current().seq, sample.seq, "同一事件里后续 sink 必须读到同一个 seq");
    }
}
