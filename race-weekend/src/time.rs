//! RFC3339 与 Unix 秒互转。
//!
//! 为什么不用 `chrono`：这个 crate 的依赖只有 `serde` / `toml` / `thiserror`，
//! 为了「把 `2026-12-05T14:00:00+08:00` 变成一个整数」引一个带时区数据库的
//! 依赖不值。赛程只需要**绝对时刻**，不需要时区名、夏令时、本地化——那属于
//! 客户端展示层。
//!
//! 支持的范围是 1970-01-01 到 9999-12-31，足够比赛程用。
//!
//! ```text
//! 2026-12-05T14:00:00+08:00   → 1796450400
//! 2026-12-05T06:00:00Z        → 1796450400   （同一个时刻）
//! ```

/// 允许的最早时刻：2000-01-01T00:00:00Z。
///
/// 早于它基本只有一种可能：把毫秒当秒、或者把 `1970` 当成「没填」。
pub const MIN_UNIX: i64 = 946_684_800;

/// 允许的最晚时刻：2100-01-01T00:00:00Z。
///
/// 晚于它多半也是单位写错（毫秒是 13 位）。
pub const MAX_UNIX: i64 = 4_102_444_800;

/// 解析 RFC3339 时间。
///
/// 接受的形式：
///
/// - `2026-12-05T14:00:00+08:00`（带偏移，最常用）
/// - `2026-12-05T06:00:00Z`（UTC）
/// - `2026-12-05t06:00:00z` / `2026-12-05 06:00:00Z`（大小写与分隔符宽容）
/// - `2026-12-05T06:00:00.250Z`（小数秒，按截断处理——赛程不需要毫秒）
pub fn parse_rfc3339(text: &str) -> Result<i64, String> {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() < 19 {
        return Err(format!(
            "`{text}` 太短，至少要写成 `2026-12-05T14:00:00Z` 这样"
        ));
    }

    let year = number(bytes, 0, 4, text)?;
    expect(bytes, 4, b'-', text)?;
    let month = number(bytes, 5, 2, text)?;
    expect(bytes, 7, b'-', text)?;
    let day = number(bytes, 8, 2, text)?;

    // 日期与时间之间：`T`（标准）、`t`（宽容）、空格（给人写的清单）。
    if !matches!(bytes[10], b'T' | b't' | b' ') {
        return Err(format!("`{text}` 的日期和小时之间要用 `T` 隔开"));
    }
    let hour = number(bytes, 11, 2, text)?;
    expect(bytes, 13, b':', text)?;
    let minute = number(bytes, 14, 2, text)?;
    expect(bytes, 16, b':', text)?;
    let second = number(bytes, 17, 2, text)?;

    // 小数秒：吞掉，不进结果。
    let mut cursor = 19;
    if bytes.get(cursor) == Some(&b'.') {
        cursor += 1;
        let start = cursor;
        while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
            cursor += 1;
        }
        if cursor == start {
            return Err(format!("`{text}` 的小数点后面没有数字"));
        }
    }

    let offset_minutes = match bytes.get(cursor) {
        Some(b'Z' | b'z') => {
            cursor += 1;
            0
        }
        Some(sign @ (b'+' | b'-')) => {
            let hours = number(bytes, cursor + 1, 2, text)?;
            expect(bytes, cursor + 3, b':', text)?;
            let minutes = number(bytes, cursor + 4, 2, text)?;
            if hours > 23 || minutes > 59 {
                return Err(format!("`{text}` 的时区偏移超出 ±23:59"));
            }
            cursor += 6; // `+HH:MM`
            let total = hours * 60 + minutes;
            if *sign == b'-' { -total } else { total }
        }
        _ => {
            return Err(format!(
                "`{text}` 缺时区，末尾要写 `Z` 或 `+08:00`——不然不同机器理解不同"
            ));
        }
    };
    if cursor != bytes.len() {
        return Err(format!("`{text}` 末尾有多余内容"));
    }

    if !(1..=12).contains(&month) {
        return Err(format!("`{text}` 的月份 {month} 不合法"));
    }
    if day < 1 || day > i64::from(days_in_month(year, month as u32)) {
        return Err(format!("`{text}` 的日期 {day} 不合法"));
    }
    // 闰秒写成 60 是合法的，但我们不追踪闰秒表，按 59 处理。
    if hour > 23 || minute > 59 || second > 60 {
        return Err(format!("`{text}` 的时刻不合法"));
    }

    let days = days_from_civil(year, month as u32, day as u32);
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second.min(59);
    Ok(seconds - offset_minutes * 60)
}

/// 格式化成 UTC 的 RFC3339（`1970-01-01T00:00:00Z`）。
///
/// 输出永远是 `Z`，不还原原清单里的偏移——同一个时刻只有一种写法，
/// 摘要和双端比对才不会因为「+08:00 还是 Z」打架。
pub fn format_rfc3339(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let rest = unix.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

/// 某年某月有多少天。
fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// 公历日期 → 距 1970-01-01 的天数（Howard Hinnant 的 `days_from_civil`）。
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400; // [0, 399]
    let mp = (i64::from(month) + 9) % 12; // 3 月 = 0
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe - 719_468
}

/// 距 1970-01-01 的天数 → 公历日期。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    (
        if month <= 2 { year + 1 } else { year },
        month as u32,
        day as u32,
    )
}

fn number(bytes: &[u8], from: usize, len: usize, text: &str) -> Result<i64, String> {
    let slice = bytes
        .get(from..from + len)
        .ok_or_else(|| format!("`{text}` 太短"))?;
    let mut value = 0i64;
    for byte in slice {
        if !byte.is_ascii_digit() {
            return Err(format!("`{text}` 第 {} 位应该是数字", from + 1));
        }
        value = value * 10 + i64::from(byte - b'0');
    }
    Ok(value)
}

fn expect(bytes: &[u8], at: usize, want: u8, text: &str) -> Result<(), String> {
    match bytes.get(at) {
        Some(found) if *found == want => Ok(()),
        _ => Err(format!(
            "`{text}` 第 {} 位应该是 `{}`",
            at + 1,
            char::from(want)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_point_at_the_same_moment() {
        let shanghai = parse_rfc3339("2026-12-05T14:00:00+08:00").unwrap();
        let utc = parse_rfc3339("2026-12-05T06:00:00Z").unwrap();
        assert_eq!(shanghai, utc);
        assert_eq!(format_rfc3339(shanghai), "2026-12-05T06:00:00Z");
    }

    #[test]
    fn negative_offsets_work() {
        let east = parse_rfc3339("2026-03-01T12:00:00-05:00").unwrap();
        let utc = parse_rfc3339("2026-03-01T17:00:00Z").unwrap();
        assert_eq!(east, utc);
    }

    #[test]
    fn fraction_and_space_separator_are_accepted() {
        let a = parse_rfc3339("2026-12-05 06:00:00.250Z").unwrap();
        let b = parse_rfc3339("2026-12-05T06:00:00Z").unwrap();
        assert_eq!(a, b, "小数秒截断，不影响整秒");
    }

    #[test]
    fn round_trip_covers_leap_days() {
        for text in [
            "2024-02-29T00:00:00Z",
            "2026-01-01T00:00:00Z",
            "2026-12-31T23:59:59Z",
            "1999-12-31T23:59:59Z",
        ] {
            let unix = parse_rfc3339(text).unwrap();
            assert_eq!(format_rfc3339(unix), text, "{text}");
        }
    }

    #[test]
    fn rejects_the_usual_mistakes() {
        assert!(parse_rfc3339("2026-12-05T14:00:00").is_err(), "缺时区");
        assert!(parse_rfc3339("2026-13-05T14:00:00Z").is_err(), "月份 13");
        assert!(parse_rfc3339("2026-02-30T14:00:00Z").is_err(), "2 月 30");
        assert!(
            parse_rfc3339("2025-02-29T14:00:00Z").is_err(),
            "平年 2 月 29"
        );
        assert!(parse_rfc3339("2026-12-05T25:00:00Z").is_err(), "25 点");
        assert!(parse_rfc3339("2026-12-05").is_err(), "只有日期");
        assert!(parse_rfc3339("明天下午").is_err());
    }
}
