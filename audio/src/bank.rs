//! AC `.bank` 里 FMOD Studio 的 **autopitch 根转速**。
//!
//! 为什么需要它：FSB5 fallback 用 `pitch = rpm / reference_rpm` 播放采样，
//! `reference_rpm` 原来只能猜（从采样名里的 `6halfK` / `14Kish` 解析，解析不出
//! 就按层均分）。Studio bank 其实把答案写在 RIFF 的 `INST` 块里：每个乐器
//! （instrument）带一个 autopitch 参数 GUID 和它的根值，`PMLB` 再把乐器映射
//! 到「参数区间 + 采样」。有了它，fallback 的 pitch 和 FMOD 自己播放时逐点
//! 一致，而不是靠名字碰运气。
//!
//! 这里只做**只读解析**，不依赖 FMOD SDK，也不解码音频；拿不到就返回空表，
//! 调用方退回原来的启发式。
//!
//! 结构参考（FMOD Studio bank，little-endian）：
//!
//! - `INST`：`head GUID(16) | volume f32 | pitch f32 | loop i32 | ... |
//!   autopitch 参数 GUID(16) @53 | root f32 @69 | ...`
//! - `PMLB`：`参数 GUID(16) | ... | count u16 @48（条目数 ×2）| stride u16 @50 |
//!   条目 @52：乐器 GUID(16) + start f32 + length f32`
//! - `WAIB`：`乐器 GUID(16) | 波形 GUID(16)`
//! - `WAV `：`波形 GUID(16) | ... | subsound index u16 @22`
//!
//! 这些偏移是 AC 用的 FMOD 版本（Studio 1.x / 2.0x）实测值；字段不匹配时
//! 整条跳过，不做「尽力猜」。

/// 一个 bank 里，按 FSB5 子采样序号索引的转速信息。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SampleAutomation {
    /// 采样在 rpm 参数上的区间 `[start, end)`：区间外的转速不该播它。
    pub start_rpm: f32,
    pub end_rpm: f32,
    /// Studio bank 的 autopitch 根转速；FEV（AC 常用的旧格式）没有这个字段。
    pub root_rpm: Option<f32>,
}

/// 一个 bank 的逐采样转速表。
#[derive(Debug, Clone, Default)]
pub struct BankAutomation {
    entries: Vec<Option<SampleAutomation>>,
}

impl BankAutomation {
    pub fn get(&self, index: usize) -> Option<SampleAutomation> {
        self.entries.get(index).copied().flatten()
    }

    /// 解析出多少条可用记录（诊断用）。
    pub fn len(&self) -> usize {
        self.entries.iter().filter(|entry| entry.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// 从整个 `.bank` 字节里取出「子采样序号 → autopitch 根转速」。
///
/// 解析失败（不是 RIFF、块被截断、没有 autopitch）都只是返回空表。
pub fn automation_by_subsound(bank: &[u8]) -> BankAutomation {
    let chunks = riff_chunks(bank);
    if chunks.is_empty() {
        return BankAutomation::default();
    }

    let mut wave_index: Vec<([u8; 16], u16)> = Vec::new();
    let mut instrument_wave: Vec<([u8; 16], [u8; 16])> = Vec::new();
    let mut instrument_root: Vec<([u8; 16], f32)> = Vec::new();
    let mut parameters: Vec<([u8; 16], String)> = Vec::new();
    let mut sheets: Vec<&[u8]> = Vec::new();

    for chunk in &chunks {
        match &chunk.id {
            b"WAV " if chunk.payload.len() >= 24 => {
                if let (Ok(guid), Ok(index)) = (
                    <[u8; 16]>::try_from(&chunk.payload[..16]),
                    <[u8; 2]>::try_from(&chunk.payload[22..24]),
                ) {
                    wave_index.push((guid, u16::from_le_bytes(index)));
                }
            }
            b"WAIB" if chunk.payload.len() >= 32 => {
                if let (Ok(instrument), Ok(wave)) = (
                    <[u8; 16]>::try_from(&chunk.payload[..16]),
                    <[u8; 16]>::try_from(&chunk.payload[16..32]),
                ) {
                    instrument_wave.push((instrument, wave));
                }
            }
            b"INST" if chunk.payload.len() >= 73 => {
                let Ok(guid) = <[u8; 16]>::try_from(&chunk.payload[..16]) else {
                    continue;
                };
                let root = f32::from_le_bytes(
                    chunk.payload[69..73]
                        .try_into()
                        .expect("INST root field is 4 bytes"),
                );
                // 0 / NaN / 离谱值：不是 autopitch 根，别拿它当转速。
                if root.is_finite() && (100.0..=30_000.0).contains(&root) {
                    instrument_root.push((guid, root));
                }
            }
            b"PRMB" if chunk.payload.len() >= 25 => {
                let Ok(guid) = <[u8; 16]>::try_from(&chunk.payload[..16]) else {
                    continue;
                };
                let length = u16::from_le_bytes([chunk.payload[21], chunk.payload[22]]) as usize;
                if 23 + length <= chunk.payload.len()
                    && let Ok(name) = std::str::from_utf8(&chunk.payload[23..23 + length])
                {
                    parameters.push((guid, name.to_owned()));
                }
            }
            b"PMLB" if chunk.payload.len() >= 52 => sheets.push(chunk.payload),
            _ => {}
        }
    }

    if sheets.is_empty() {
        return BankAutomation::default();
    }

    let mut entries: Vec<Option<SampleAutomation>> = Vec::new();
    for sheet in sheets {
        // 一个 bank 里每个参数（rpms / throttle / drivetrain_speed…）都有一张
        // PMLB；只有 rpms 那张的区间是转速，别的参数不能拿来卡引擎采样。
        if !is_rpm_sheet(sheet, &parameters) {
            continue;
        }
        let count = u16::from_le_bytes([sheet[48], sheet[49]]) as usize >> 1;
        let stride = u16::from_le_bytes([sheet[50], sheet[51]]) as usize;
        if stride != 24 || 52 + count * stride > sheet.len() {
            continue;
        }
        for entry in 0..count {
            let base = 52 + entry * stride;
            let Ok(guid) = <[u8; 16]>::try_from(&sheet[base..base + 16]) else {
                continue;
            };
            let start = f32::from_le_bytes(
                sheet[base + 16..base + 20]
                    .try_into()
                    .expect("PMLB start field is 4 bytes"),
            );
            let length = f32::from_le_bytes(
                sheet[base + 20..base + 24]
                    .try_into()
                    .expect("PMLB length field is 4 bytes"),
            );
            if !start.is_finite() || !length.is_finite() {
                continue;
            }
            let end = start + length;
            let sane_range = start >= 0.0 && length > 0.0 && end <= 30_000.0;
            let root = instrument_root
                .iter()
                .find(|(instrument, _)| *instrument == guid)
                .map(|(_, root)| *root);
            if !sane_range && root.is_none() {
                continue;
            }
            let Some(index) = instrument_wave
                .iter()
                .find(|(instrument, _)| *instrument == guid)
                .and_then(|(_, wave)| {
                    wave_index
                        .iter()
                        .find(|(candidate, _)| candidate == wave)
                        .map(|(_, index)| usize::from(*index))
                })
            else {
                continue;
            };
            if index > 4096 {
                continue;
            }
            if entries.len() <= index {
                entries.resize(index + 1, None);
            }
            entries[index] = Some(SampleAutomation {
                start_rpm: start.max(0.0),
                end_rpm: end.max(start + 1.0),
                root_rpm: root,
            });
        }
    }

    BankAutomation { entries }
}

/// 这张 PMLB 是否描述 rpm 参数。
///
/// 有 `PRMB` 名字表时按名字（`rpms`）判断；没有名字表的老 bank 退回「区间
/// 上界超过 1000」的启发式——throttle/brake 这类 0..1 的参数会被排除。
fn is_rpm_sheet(sheet: &[u8], parameters: &[([u8; 16], String)]) -> bool {
    if !parameters.is_empty() {
        let Some((_, name)) = parameters
            .iter()
            .find(|(guid, _)| sheet.len() >= 16 && guid[..] == sheet[..16])
        else {
            return false;
        };
        return name.eq_ignore_ascii_case("rpms") || name.eq_ignore_ascii_case("rpm");
    }
    let count = u16::from_le_bytes([sheet[48], sheet[49]]) as usize >> 1;
    let stride = u16::from_le_bytes([sheet[50], sheet[51]]) as usize;
    if stride != 24 || 52 + count * 24 > sheet.len() {
        return false;
    }
    (0..count).any(|entry| {
        let base = 52 + entry * stride;
        let length = f32::from_le_bytes(
            sheet[base + 20..base + 24]
                .try_into()
                .expect("PMLB length field is 4 bytes"),
        );
        length.is_finite() && length > 1000.0
    })
}

struct Chunk<'a> {
    id: [u8; 4],
    payload: &'a [u8],
}

/// 扁平化 RIFF/LIST，只保留叶块；`LIST` 的 form type 跳过。
fn riff_chunks(data: &[u8]) -> Vec<Chunk<'_>> {
    fn walk<'a>(data: &'a [u8], out: &mut Vec<Chunk<'a>>) {
        let mut offset = 0usize;
        while offset + 8 <= data.len() {
            let id: [u8; 4] = match data[offset..offset + 4].try_into() {
                Ok(id) => id,
                Err(_) => break,
            };
            let size = u32::from_le_bytes(
                data[offset + 4..offset + 8]
                    .try_into()
                    .expect("chunk size field is 4 bytes"),
            ) as usize;
            let start = offset + 8;
            let Some(end) = start.checked_add(size).filter(|end| *end <= data.len()) else {
                break;
            };
            let payload = &data[start..end];
            match &id {
                b"RIFF" | b"LIST" if payload.len() >= 4 => walk(&payload[4..], out),
                _ => out.push(Chunk { id, payload }),
            }
            offset = end + (size & 1);
        }
    }

    let mut chunks = Vec::new();
    walk(data, &mut chunks);
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(id);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    fn instrument(guid: [u8; 16], param: [u8; 16], root: f32) -> Vec<u8> {
        let mut payload = vec![0u8; 73];
        payload[..16].copy_from_slice(&guid);
        payload[53..69].copy_from_slice(&param);
        payload[69..73].copy_from_slice(&root.to_le_bytes());
        chunk(b"INST", &payload)
    }

    fn bank() -> Vec<u8> {
        let instrument_guid = [1u8; 16];
        let wave_guid = [2u8; 16];
        let param_guid = [3u8; 16];

        let mut waib = vec![0u8; 32];
        waib[..16].copy_from_slice(&instrument_guid);
        waib[16..].copy_from_slice(&wave_guid);

        let mut wav = vec![0u8; 30];
        wav[..16].copy_from_slice(&wave_guid);
        wav[22..24].copy_from_slice(&2u16.to_le_bytes());

        let mut pmlb = vec![0u8; 52 + 24];
        pmlb[0..4].copy_from_slice(b"rpms");
        pmlb[48..50].copy_from_slice(&(1u16 << 1).to_le_bytes());
        pmlb[50..52].copy_from_slice(&24u16.to_le_bytes());
        pmlb[52..68].copy_from_slice(&instrument_guid);
        pmlb[68..72].copy_from_slice(&1000.0f32.to_le_bytes());
        pmlb[72..76].copy_from_slice(&4000.0f32.to_le_bytes());

        let mut body = Vec::new();
        body.extend(instrument(instrument_guid, param_guid, 7200.0));
        body.extend(chunk(b"WAIB", &waib));
        body.extend(chunk(b"WAV ", &wav));
        body.extend(chunk(b"PMLB", &pmlb));

        let mut list_payload = Vec::new();
        list_payload.extend_from_slice(b"LIST");
        list_payload.extend(body);
        let list = chunk(b"LIST", &list_payload);

        let mut riff_payload = Vec::new();
        riff_payload.extend_from_slice(b"RIFF");
        riff_payload.extend(list);
        chunk(b"RIFF", &riff_payload)
    }

    #[test]
    fn reads_the_autopitch_root_of_a_subsound() {
        let automation = automation_by_subsound(&bank());
        assert_eq!(automation.len(), 1);
        let entry = automation.get(2).expect("subsound 2 has automation");
        assert_eq!(entry.root_rpm, Some(7200.0));
        assert_eq!(entry.start_rpm, 1000.0);
        assert_eq!(entry.end_rpm, 5000.0);
        assert_eq!(automation.get(0), None);
    }

    #[test]
    fn an_fev_bank_without_autopitch_still_gives_the_rpm_interval() {
        // FEV 的 INST 只有 123 字节，没有 autopitch 根；PMLB 的区间仍然可用。
        let mut data = bank();
        let root_offset = data
            .windows(4)
            .position(|window| window == 7200.0f32.to_le_bytes())
            .expect("fixture root is present");
        data[root_offset..root_offset + 4].copy_from_slice(&0.0f32.to_le_bytes());

        let automation = automation_by_subsound(&data);
        let entry = automation.get(2).expect("interval survives a missing root");
        assert_eq!(entry.root_rpm, None);
        assert_eq!(entry.start_rpm, 1000.0);
        assert_eq!(entry.end_rpm, 5000.0);
    }

    #[test]
    fn junk_or_truncated_banks_produce_no_automation() {
        assert!(automation_by_subsound(b"").is_empty());
        assert!(automation_by_subsound(b"not a riff file").is_empty());
        let full = bank();
        assert!(automation_by_subsound(&full[..full.len() / 2]).is_empty());
    }
}

#[cfg(test)]
mod real_bank_tests {
    use super::*;

    /// 本地的 Porsche 992 GT3 R 声音是 FEV（AC 用的旧格式）：没有 autopitch 根，
    /// 但 rpms 参数表给出了每层采样的区间。这个测试就是那条真实数据的回归。
    #[test]
    #[ignore = "needs mods/trr_porsche_992_gt3r"]
    fn a_real_fev_bank_exposes_rpm_ranges() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank");
        let bytes = std::fs::read(path).expect("read the Porsche bank");
        let automation = automation_by_subsound(&bytes);
        assert!(
            automation.len() >= 10,
            "expected engine layers, got {}",
            automation.len()
        );
        let ranges: Vec<(f32, f32)> = (0..64)
            .filter_map(|index| automation.get(index))
            .map(|entry| (entry.start_rpm, entry.end_rpm))
            .collect();
        assert!(
            ranges
                .iter()
                .any(|(start, end)| *start <= 1200.0 && *end <= 1300.0),
            "no idle layer: {ranges:?}"
        );
        assert!(
            ranges.iter().any(|(_, end)| *end >= 8800.0),
            "no high-rpm layer: {ranges:?}"
        );
    }
}
