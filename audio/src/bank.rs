//! AC `.bank` 里 FMOD Studio 的 autopitch 根转速。
//!
//! FSB5 fallback 用 `pitch = rpm / reference_rpm`；原先只能从采样名
//! （`6halfK` / `14Kish`）猜，猜不出就按层均分。Studio bank 把答案写在 RIFF
//! `INST` 块：乐器带 autopitch 参数 GUID + 根值，`PMLB` 再把乐器映射到
//! 「参数区间 + 采样」。解析出的 pitch 与 FMOD 自身播放一致。
//!
//! 只读解析，不依赖 FMOD SDK、不解码音频；拿不到返回空表，调用方退回启发式。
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
//! 偏移来自 AC 使用的 Studio 1.x / 2.0x 实测；字段不匹配则整条跳过。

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

/// 一张参数表（`PMLB`）里的一条：参数区间 → FSB 子采样序号。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetEntry {
    /// FSB 子采样序号（与 `Sound::get_sub_sound` 的顺序一致）。
    pub subsound: usize,
    pub start: f32,
    pub end: f32,
}

/// 挂在某个**事件**上的参数表（`PMLB`）。
///
/// FEV 把「事件 → 参数 → 采样区间」直接写在 `PMLB` 表头里：`0x00` 参数 GUID、
/// `0x20` 事件 GUID、`0x34` 起是「乐器 GUID + start + length」。所以同一辆车里
/// `rpms` 会有两张表 —— 一张挂 `engine_int`、一张挂 `engine_ext`，各自一套采样。
/// 这是 AC 的原始挂钩，比按采样名猜角色可靠得多。
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterSheet {
    /// 事件 GUID，FMOD 文本形式（带花括号、小写），与 `GUIDs.txt` 一致。
    pub event: String,
    /// 参数名（`rpms` / `throttle` / `air_pressure`…）；没有名字表时为空串。
    pub parameter: String,
    /// 条目，保持表内顺序。同一条采样可能占多个 layer 槽（例如 `idle`×5），
    /// 调用方应自己按子采样序号归并。
    pub entries: Vec<SheetEntry>,
}

/// 读出 bank 里所有参数表。
///
/// 只做只读解析：拿不到 `WAIB`/`WAV` 映射的条目会被跳过（宁可少一条，也不猜）。
pub fn parameter_sheets(bank: &[u8]) -> Vec<ParameterSheet> {
    let chunks = riff_chunks(bank);
    if chunks.is_empty() {
        return Vec::new();
    }

    let mut parameters: Vec<([u8; 16], String)> = Vec::new();
    let mut instrument_wave: Vec<([u8; 16], [u8; 16])> = Vec::new();
    let mut wave_index: Vec<([u8; 16], u16)> = Vec::new();

    for chunk in &chunks {
        match &chunk.id {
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
            b"WAIB" if chunk.payload.len() >= 32 => {
                if let (Ok(instrument), Ok(wave)) = (
                    <[u8; 16]>::try_from(&chunk.payload[..16]),
                    <[u8; 16]>::try_from(&chunk.payload[16..32]),
                ) {
                    instrument_wave.push((instrument, wave));
                }
            }
            b"WAV " if chunk.payload.len() >= 24 => {
                if let (Ok(guid), Ok(index)) = (
                    <[u8; 16]>::try_from(&chunk.payload[..16]),
                    <[u8; 2]>::try_from(&chunk.payload[22..24]),
                ) {
                    wave_index.push((guid, u16::from_le_bytes(index)));
                }
            }
            _ => {}
        }
    }

    let mut sheets = Vec::new();
    for chunk in &chunks {
        if chunk.id != *b"PMLB" || chunk.payload.len() < 52 {
            continue;
        }
        let payload = chunk.payload;
        let count = u16::from_le_bytes([payload[48], payload[49]]) as usize >> 1;
        let stride = u16::from_le_bytes([payload[50], payload[51]]) as usize;
        if stride != 24 || 52 + count * stride > payload.len() {
            continue;
        }
        // 事件 GUID 全零 = 老格式 / 没有事件维度，跳过而不是瞎猜归属。
        let Ok(event_bytes) = <[u8; 16]>::try_from(&payload[32..48]) else {
            continue;
        };
        if event_bytes.iter().all(|byte| *byte == 0) {
            continue;
        }
        let parameter = parameters
            .iter()
            .find(|(guid, _)| *guid == payload[..16])
            .map_or_else(String::new, |(_, name)| name.clone());

        let mut entries = Vec::new();
        for slot in 0..count {
            let base = 52 + slot * stride;
            let Ok(instrument) = <[u8; 16]>::try_from(&payload[base..base + 16]) else {
                continue;
            };
            let start = f32::from_le_bytes(
                payload[base + 16..base + 20]
                    .try_into()
                    .expect("PMLB start field is 4 bytes"),
            );
            let length = f32::from_le_bytes(
                payload[base + 20..base + 24]
                    .try_into()
                    .expect("PMLB length field is 4 bytes"),
            );
            if !start.is_finite() || !length.is_finite() || length <= 0.0 {
                continue;
            }
            let subsound = instrument_wave
                .iter()
                .find(|(candidate, _)| *candidate == instrument)
                .and_then(|(_, wave)| {
                    wave_index
                        .iter()
                        .find(|(candidate, _)| candidate == wave)
                        .map(|(_, index)| usize::from(*index))
                });
            let Some(subsound) = subsound else {
                continue;
            };
            entries.push(SheetEntry {
                subsound,
                start: start.max(0.0),
                end: (start + length).max(start),
            });
        }
        sheets.push(ParameterSheet {
            event: guid_text(&event_bytes),
            parameter,
            entries,
        });
    }
    sheets
}

/// 某个事件的参数表（事件名要传 `GUIDs.txt` 里的 GUID）。
pub fn sheets_for_event(bank: &[u8], event_guid: &str) -> Vec<ParameterSheet> {
    let wanted = event_guid.trim().to_ascii_lowercase();
    parameter_sheets(bank)
        .into_iter()
        .filter(|sheet| sheet.event == wanted)
        .collect()
}

/// FMOD 的 16 字节 GUID → `{8-4-4-4-12}` 文本形式（前三段按小端还原）。
fn guid_text(bytes: &[u8; 16]) -> String {
    let head = format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}",
        bytes[3],
        bytes[2],
        bytes[1],
        bytes[0],
        bytes[5],
        bytes[4],
        bytes[7],
        bytes[6],
        bytes[8],
        bytes[9],
    );
    let tail = bytes[10..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{{{head}-{tail}}}")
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
mod sheet_tests {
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

    /// 事件 GUID `{44740bb3-e599-40be-999b-1094cb6e7c23}` 的小端字节。
    const EVENT_EXT: [u8; 16] = [
        0xb3, 0x0b, 0x74, 0x44, 0x99, 0xe5, 0xbe, 0x40, 0x99, 0x9b, 0x10, 0x94, 0xcb, 0x6e, 0x7c,
        0x23,
    ];
    const PARAM_RPMS: [u8; 16] = [0x11; 16];
    const INST: [u8; 16] = [0x22; 16];
    const WAVE: [u8; 16] = [0x33; 16];

    fn bank() -> Vec<u8> {
        let mut prmb = vec![0u8; 23 + 4];
        prmb[..16].copy_from_slice(&PARAM_RPMS);
        prmb[21..23].copy_from_slice(&4u16.to_le_bytes());
        prmb[23..27].copy_from_slice(b"rpms");

        let mut inst = vec![0u8; 123];
        inst[..16].copy_from_slice(&INST);

        let mut waib = vec![0u8; 32];
        waib[..16].copy_from_slice(&INST);
        waib[16..].copy_from_slice(&WAVE);

        let mut wav = vec![0u8; 30];
        wav[..16].copy_from_slice(&WAVE);
        wav[22..24].copy_from_slice(&7u16.to_le_bytes());

        let mut pmlb = vec![0u8; 52 + 24];
        pmlb[..16].copy_from_slice(&PARAM_RPMS);
        pmlb[16..32].copy_from_slice(&PARAM_RPMS);
        pmlb[32..48].copy_from_slice(&EVENT_EXT);
        pmlb[48..50].copy_from_slice(&(1u16 << 1).to_le_bytes());
        pmlb[50..52].copy_from_slice(&24u16.to_le_bytes());
        pmlb[52..68].copy_from_slice(&INST);
        pmlb[68..72].copy_from_slice(&1000.0f32.to_le_bytes());
        pmlb[72..76].copy_from_slice(&5200.0f32.to_le_bytes());

        let mut body = Vec::new();
        body.extend(chunk(b"PRMB", &prmb));
        body.extend(chunk(b"INST", &inst));
        body.extend(chunk(b"WAIB", &waib));
        body.extend(chunk(b"WAV ", &wav));
        body.extend(chunk(b"PMLB", &pmlb));

        let mut list_payload = Vec::new();
        list_payload.extend_from_slice(b"LIST");
        list_payload.extend(body);

        let mut riff_payload = Vec::new();
        riff_payload.extend_from_slice(b"RIFF");
        riff_payload.extend(chunk(b"LIST", &list_payload));
        chunk(b"RIFF", &riff_payload)
    }

    #[test]
    fn a_sheet_carries_the_event_and_its_ranges() {
        let sheets = parameter_sheets(&bank());
        assert_eq!(sheets.len(), 1, "one PMLB in the fixture");
        let sheet = &sheets[0];
        assert_eq!(sheet.event, "{44740bb3-e599-40be-999b-1094cb6e7c23}");
        assert_eq!(sheet.parameter, "rpms");
        assert_eq!(sheet.entries.len(), 1);
        assert_eq!(sheet.entries[0].subsound, 7);
        assert_eq!(sheet.entries[0].start, 1000.0);
        assert_eq!(sheet.entries[0].end, 6200.0);
    }

    #[test]
    fn sheets_are_keyed_by_event_not_shared() {
        let bytes = bank();
        assert_eq!(sheets_for_event(&bytes, "{44740bb3-e599-40be-999b-1094cb6e7c23}").len(), 1);
        // 大小写与空白都不敏感
        assert_eq!(sheets_for_event(&bytes, " {44740BB3-E599-40BE-999B-1094CB6E7C23} ").len(), 1);
        assert!(sheets_for_event(&bytes, "{00000000-0000-0000-0000-000000000000}").is_empty());
    }

    #[test]
    fn junk_produces_no_sheets() {
        assert!(parameter_sheets(b"").is_empty());
        assert!(parameter_sheets(b"not a riff file").is_empty());
    }
}

#[cfg(test)]
mod real_bank_tests {
    use super::*;

    /// 官方 bank 与 992 mod 都带 `INST@69` 的 autopitch 根（值是 FMOD 工程里
    /// `AutopitchModulator.root`，与官方 XML 对过：1500/2000/3250/…）。
    #[test]
    #[ignore = "needs .cache/ac and mods/trr_porsche_992_gt3r"]
    fn real_banks_carry_autopitch_roots() {
        let roots = |path: &str| -> Vec<f32> {
            let bytes = std::fs::read(path).expect("bank");
            // 只统计 INST 块里的 @69 字段：范围过滤掉 1.0（= 没有 autopitch）。
            let mut found = Vec::new();
            for chunk in riff_chunks(&bytes) {
                if chunk.id == *b"INST" && chunk.payload.len() >= 73 {
                    let root = f32::from_le_bytes(chunk.payload[69..73].try_into().unwrap());
                    if (100.0..=30_000.0).contains(&root) {
                        found.push(root);
                    }
                }
            }
            found
        };
        let mod_car = roots("../mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank");
        assert!(mod_car.len() >= 8, "992 的 autopitch 根只有 {} 个", mod_car.len());
        let official = roots("../.cache/ac/cars/bmw_z4_gt3/sfx/bmw_z4_gt3.bank");
        assert!(official.len() >= 8, "官方 bank 的 autopitch 根只有 {} 个", official.len());
        // 官方 z4 的根里应该有明确的整千转速（2500/3500/4000/5000…）。
        assert!(official.iter().any(|rpm| (*rpm - 2500.0).abs() < 1.0));
        assert!(official.iter().any(|rpm| (*rpm - 5000.0).abs() < 1.0));
    }

    /// 本地的 Porsche 992 GT3 R 声音是 FEV（AC 用的旧格式）：没有 autopitch 根，
    /// 但 rpms 参数表给出了每层采样的区间。这个测试就是那条真实数据的回归。
    #[test]
    #[ignore = "needs mods/trr_porsche_992_gt3r"]
    fn engine_ext_and_engine_int_own_different_sheets() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank");
        let bytes = std::fs::read(path).expect("read the Porsche bank");

        let ext = sheets_for_event(&bytes, "{44740bb3-e599-40be-999b-1094cb6e7c23}");
        let int = sheets_for_event(&bytes, "{1ed9e177-3132-431a-a018-a49d0dcc0e3e}");
        let rpm = |sheets: &[ParameterSheet]| {
            sheets
                .iter()
                .find(|sheet| sheet.parameter == "rpms")
                .map_or(0, |sheet| sheet.entries.len())
        };
        // 车外 rpms 18 槽（含 idle×5 / decel_rear×3 的 layer 槽），车内 7 槽。
        assert_eq!(rpm(&ext), 18, "engine_ext rpms sheet");
        assert_eq!(rpm(&int), 7, "engine_int rpms sheet");
        // 车内独有的 onthrottle 由 throttle 表控，车外没有。
        assert!(ext.iter().all(|sheet| sheet.parameter != "throttle"));
        let throttle = int
            .iter()
            .find(|sheet| sheet.parameter == "throttle")
            .expect("engine_int has a throttle sheet");
        assert_eq!(throttle.entries.len(), 1);
        // 两张表的采样集合必须不同，否则说明事件轴没起作用。
        let ext_subsounds: Vec<usize> = ext.iter().flat_map(|s| s.entries.iter().map(|e| e.subsound)).collect();
        let int_subsounds: Vec<usize> = int.iter().flat_map(|s| s.entries.iter().map(|e| e.subsound)).collect();
        assert_ne!(ext_subsounds, int_subsounds);
    }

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
