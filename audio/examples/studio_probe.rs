//! Studio 后端探针：用 AC 自己的 `common.bank` 当 master，验证车 bank 的事件能播。
//!
//! ```bash
//! cargo run -q --manifest-path audio/Cargo.toml --features fmod --example studio_probe -- \
//!     .cache/ac/sfx .cache/ac/sfx/common.bank .cache/ac/sfx/common.strings.bank \
//!     mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank engine_ext
//! ```
//!
//! 验证四件事（历史上卡在第 1 条）：
//! 1. 加载 `common.bank` 后 `getBusCount() > 0`（车 bank 单独加载时是 0）；
//! 2. 车 bank 的事件能用 GUID 或路径查到；
//! 3. 实例启动后保持 `Playing`，不再是 `invalid handle (30)`；
//! 4. master 电平表有能量（真的出声，而不是"事件在跑但静音"）。
use std::path::{Path, PathBuf};
use std::time::Duration;

use libfmod::{ffi, Guid, StopMode, Studio};

/// `{8-4-4-4-12}` 文本 → FMOD GUID。
fn guid_from_text(text: &str) -> Option<Guid> {
    let trimmed = text.trim().trim_matches(|ch| ch == '{' || ch == '}');
    let parts: Vec<&str> = trimmed.split('-').collect();
    if parts.len() != 5 {
        return None;
    }
    let tail = format!("{}{}", parts[3], parts[4]);
    if tail.len() != 16 {
        return None;
    }
    let mut data_4 = [0_u8; 8];
    for (index, byte) in data_4.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&tail[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(Guid {
        data_1: u32::from_str_radix(parts[0], 16).ok()?,
        data_2: u16::from_str_radix(parts[1], 16).ok()?,
        data_3: u16::from_str_radix(parts[2], 16).ok()?,
        data_4,
    })
}

/// 在 `GUIDs.txt` 里找以 `/<name>` 结尾的那一行，取它的 GUID。
fn guid_for_event(guids: &Path, name: &str) -> Option<Guid> {
    let text = std::fs::read_to_string(guids).ok()?;
    let suffix = format!("/{name}");
    text.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let guid = fields.next()?;
        let path = fields.next()?;
        if path.ends_with(&suffix) {
            guid_from_text(guid)
        } else {
            None
        }
    })
}

/// 把 `GUIDs.txt` 里登记的总线与事件逐条回查，打印**真实**的参数范围与总线音量。
///
/// 后端只按这份表接线：表里没有的参数不设，表里没有的总线不做增益。
fn dump(studio: &Studio, guids: &Path) {
    let Ok(text) = std::fs::read_to_string(guids) else {
        println!("读不到 {}", guids.display());
        return;
    };
    let mut buses = Vec::new();
    let mut banks = Vec::new();
    let mut events = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let (Some(guid_text), Some(path)) = (fields.next(), fields.next()) else {
            continue;
        };
        let Some(guid) = guid_from_text(guid_text) else {
            continue;
        };
        if path.starts_with("bus:/") {
            buses.push((guid, path.to_owned()));
        } else if path.starts_with("bank:/") {
            banks.push((guid, path.to_owned()));
        } else if path.starts_with("event:/") {
            events.push((guid, path.to_owned()));
        }
    }

    println!("== bus {} 条 ==", buses.len());
    for (guid, path) in &buses {
        match studio.get_bus_by_id(guid.clone()) {
            Ok(bus) => println!(
                "  {path:<32} 音量={:?} 静音={:?}",
                bus.get_volume().map(|(volume, _)| volume),
                bus.get_mute()
            ),
            Err(err) => println!("  {path:<32} 未注册（{err}）"),
        }
    }
    println!("== bank {} 条 ==", banks.len());
    for (guid, path) in &banks {
        match studio.get_bank_by_id(guid.clone()) {
            Ok(bank) => println!(
                "  {path:<32} bus={:?} event={:?}",
                bank.get_bus_count(),
                bank.get_event_count()
            ),
            Err(err) => println!("  {path:<32} 未加载（{err}）"),
        }
    }
    println!("== event {} 条 ==", events.len());
    for (guid, path) in &events {
        let Ok(description) = studio.get_event_by_id(guid.clone()) else {
            println!("  {path:<44} 未注册");
            continue;
        };
        let count = description
            .get_parameter_description_count()
            .unwrap_or(0);
        let params: Vec<String> = (0..count)
            .filter_map(|index| description.get_parameter_description_by_index(index).ok())
            .map(|parameter| {
                // 内置参数（Distance / Event Cone Angle …）是 READONLY：由 3D 属性算，
                // 不能 `setParameterValue`。打上标记，免得以后又去手设。
                let builtin = parameter.flags & ffi::FMOD_STUDIO_PARAMETER_READONLY != 0;
                format!(
                    "{}[{:.3}..{:.3}]{}",
                    parameter.name,
                    parameter.minimum,
                    parameter.maximum,
                    if builtin { "(内置)" } else { "" }
                )
            })
            .collect();
        println!("  {path:<44} 参数={}", params.join(" "));
    }
    println!("done");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let car_bank = args.get(1).map_or_else(
        || "mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank".to_owned(),
        Clone::clone,
    );
    let common_bank = args
        .get(2)
        .map_or_else(|| ".cache/ac/sfx/common.bank".to_owned(), Clone::clone);
    let strings_bank = args
        .get(3)
        .map_or_else(|| ".cache/ac/sfx/common.strings.bank".to_owned(), Clone::clone);
    let event_name = args
        .get(4)
        .map_or_else(|| "engine_ext".to_owned(), Clone::clone);
    // AC 的 bank 引用了自己的 "FMOD Distance Filter" DSP：不先加载它，车 bank 会以
    // `A requested output, dsp unit type or codec was not available (54)` 失败。
    let plugin = args
        .get(5)
        .map_or_else(|| ".cache/fmod/runtime/macos/libfmod_distance_filter.dylib".to_owned(), Clone::clone);
    // `--render <out.wav>`：用 WavWriterNrt 离线渲染同一段 rpm 台阶，作为自混音的对照。
    let render = args
        .iter()
        .position(|arg| arg == "--render")
        .and_then(|index| args.get(index + 1))
        .cloned();
    // `--rpm <n>`：只跑一个固定转速（用来和自混音逐点对比基频，免得对时间轴）。
    let fixed_rpm = args
        .iter()
        .position(|arg| arg == "--rpm")
        .and_then(|index| args.get(index + 1))
        .and_then(|value| value.parse::<f32>().ok());

    let car_bank = PathBuf::from(car_bank);
    let car_id = car_bank
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_owned();
    let guids = car_bank.with_file_name("GUIDs.txt");

    let studio = match Studio::create() {
        Ok(studio) => studio,
        Err(err) => {
            eprintln!("Studio 创建失败：{err}");
            return;
        }
    };
    // 离线渲染时先切到 NRT 输出，路径经 extradriverdata 传给驱动。
    let mut render_path: Option<std::ffi::CString> = None;
    if let Some(out) = &render {
        let Ok(handle) = studio.get_core_system() else {
            eprintln!("取 core system 失败");
            return;
        };
        if let Err(err) = handle.set_output(libfmod::OutputType::WavWriter) {
            eprintln!("set_output(WavWriterNrt) 失败：{err}");
            return;
        }
        let Ok(path) = std::ffi::CString::new(out.as_str()) else {
            eprintln!("输出路径含 NUL：{out}");
            return;
        };
        render_path = Some(path);
    }
    let driver_data = render_path
        .as_ref()
        .map_or(std::ptr::null_mut(), |path| path.as_ptr().cast_mut().cast());
    if let Err(err) = studio.initialize(
        96,
        ffi::FMOD_STUDIO_INIT_NORMAL,
        ffi::FMOD_INIT_NORMAL,
        Some(driver_data),
    ) {
        eprintln!("Studio 初始化失败（本机可能没有输出设备）：{err}");
        return;
    }

    // ⓪ 插件必须在任何 bank 之前加载（bank 里写着插件名）。
    if Path::new(&plugin).exists() {
        match studio.get_core_system().and_then(|core| core.load_plugin(&plugin, Some(0))) {
            Ok(handle) => println!("plugin        加载成功 handle={handle}  {plugin}"),
            Err(err) => println!("plugin        加载失败：{err}"),
        }
    } else {
        println!("plugin        跳过（{plugin} 不存在）");
    }

    // ① master bank：混音树在这里。
    let common = match studio.load_bank_file(&common_bank, ffi::FMOD_STUDIO_LOAD_BANK_NORMAL) {
        Ok(bank) => bank,
        Err(err) => {
            eprintln!("加载 {common_bank} 失败：{err}");
            return;
        }
    };
    println!(
        "common.bank   bus={:?} event={:?}",
        common.get_bus_count(),
        common.get_event_count()
    );

    if Path::new(&strings_bank).exists() {
        match studio.load_bank_file(&strings_bank, ffi::FMOD_STUDIO_LOAD_BANK_NORMAL) {
            Ok(bank) => println!("strings.bank  bus={:?} event={:?}", bank.get_bus_count(), bank.get_event_count()),
            Err(err) => println!("strings.bank  加载失败：{err}"),
        }
    }

    // ② 车 bank。
    let car = match studio.load_bank_file(car_bank.to_string_lossy().as_ref(), ffi::FMOD_STUDIO_LOAD_BANK_NORMAL) {
        Ok(bank) => bank,
        Err(err) => {
            eprintln!("加载车 bank 失败：{err}");
            return;
        }
    };
    println!(
        "car.bank      bus={:?} event={:?}",
        car.get_bus_count(),
        car.get_event_count()
    );

    // `--dump`：把 bank 里真实存在的事件参数表与总线表打全，供后端接线对照。
    if args.iter().any(|arg| arg == "--dump") {
        dump(&studio, &guids);
        let _ = studio.release();
        return;
    }

    // ③ 查事件：先按路径，失败再按 GUID（有 strings bank 时路径才通）。
    let path = format!("event:/cars/{car_id}/{event_name}");
    let description = match studio.get_event(&path) {
        Ok(description) => {
            println!("get_event    命中路径 {path}");
            description
        }
        Err(err) => {
            println!("get_event    路径失败（{err}），改用 GUIDs.txt");
            let Some(guid) = guid_for_event(&guids, &event_name) else {
                eprintln!("{} 里没有 {event_name}", guids.display());
                return;
            };
            match studio.get_event_by_id(guid) {
                Ok(description) => {
                    println!("getEventByID 命中 {event_name}");
                    description
                }
                Err(err) => {
                    eprintln!("getEventByID 失败：{err}");
                    return;
                }
            }
        }
    };

    let parameter_count = description
        .get_parameter_description_count()
        .unwrap_or(0);
    println!("event         参数数={parameter_count}");
    for index in 0..parameter_count {
        if let Ok(parameter) = description.get_parameter_description_by_index(index) {
            println!(
                "  参数 {:<16} [{:>7.0} .. {:>7.0}] 默认 {:.1}",
                parameter.name, parameter.minimum, parameter.maximum, parameter.defaultvalue
            );
        }
    }

    // ④ 建实例并起播。
    let instance = match description.create_instance() {
        Ok(instance) => instance,
        Err(err) => {
            eprintln!("createInstance 失败：{err}");
            return;
        }
    };
    let _ = instance.set_parameter_by_name("rpms", 1000.0, false);
    if let Err(err) = description.load_sample_data() {
        println!("loadSampleData：{err}");
    }
    if let Err(err) = instance.start() {
        eprintln!("start 失败：{err}");
        return;
    }

    // ⑤ master 电平表：证明真的出声。
    let master = studio
        .get_core_system()
        .and_then(|core| core.get_master_channel_group())
        .and_then(|group| group.get_dsp(0));
    let meter = match master {
        Ok(dsp) => {
            let _ = dsp.set_metering_enabled(true, true);
            Some(dsp)
        }
        Err(err) => {
            println!("电平表不可用（{err}），只看播放状态");
            None
        }
    };

    let steps: Vec<f32> = match fixed_rpm {
        Some(rpm) => vec![rpm],
        None => (1000..=8000).step_by(1000).map(|rpm| rpm as f32).collect(),
    };
    for rpm in steps {
        let mut peak = 0.0_f32;
        // 固定转速时多跑一会儿，好让参数平滑与采样淡入稳定下来。
        let frames = if fixed_rpm.is_some() { 150 } else { 60 };
        for _ in 0..frames {
            if let Err(err) = instance.set_parameter_by_name("rpms", rpm, true) {
                eprintln!("setParameterValue(rpms) 失败：{err}");
                break;
            }
            if let Err(err) = studio.update() {
                eprintln!("studio.update 失败：{err}");
                break;
            }
            if let Some(dsp) = &meter
                && let Ok((info, _)) = dsp.get_metering_info()
            {
                let channels = usize::try_from(info.numchannels).unwrap_or(0).min(32);
                for level in info.peaklevel.iter().take(channels) {
                    peak = peak.max(*level);
                }
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        let state = instance
            .get_playback_state()
            .map_or_else(|err| format!("err({err})"), |state| format!("{state:?}"));
        let db = if peak > 1e-9 {
            20.0 * peak.log10()
        } else {
            f32::NEG_INFINITY
        };
        println!("rpm={rpm:6.0}  状态={state:<10} 峰值={db:7.1} dBFS  有效={}", instance.is_valid());
    }

    let _ = instance.stop(StopMode::Immediate);
    let _ = instance.release();
    // NRT 的 WavWriter 在释放时才写回头部——不 release 会得到一个没有 fmt/data 的文件。
    if render.is_some() {
        let _ = studio.release();
    }
    println!("done（Playing 且峰值 > -60 dBFS 才算真的通了）");
}
