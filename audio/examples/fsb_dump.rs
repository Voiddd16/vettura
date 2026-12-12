//! 打印一个 AC `<car>.bank` 内嵌 FSB5 的**逐子采样清单**（需要 FMOD SDK）。
//!
//! ```bash
//! cargo run -q --manifest-path audio/Cargo.toml --features fmod --example fsb_dump -- \
//!     mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank
//! ```
//!
//! 每条输出：FSB 序号 / 子采样序号 / 名字 / 时长 / 采样率，后面接 `bank.rs`
//! 解析出的 rpm 区间与 autopitch 根。这是"这辆车到底有哪些声音、每个声音多长"
//! 的唯一权威来源——`roles.rs` 的 Loop / OneShot 判定就看这里的时长。
use std::path::PathBuf;

use libfmod::{Init, Mode, System};

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("用法: fsb_dump <car.bank>");
    let bytes = std::fs::read(&path).expect("read bank");
    let automation = vettura_audio::bank::automation_by_subsound(&bytes);

    unsafe {
        libfmod::ffi::FMOD_Debug_Initialize(
            libfmod::ffi::FMOD_DEBUG_LEVEL_ERROR,
            libfmod::ffi::FMOD_DEBUG_MODE_TTY,
            None,
            std::ptr::null(),
        );
    }
    let system = System::create().expect("create FMOD system");
    system
        .init(64, Init::NORMAL | Init::RIGHTHANDED_3D, None)
        .expect("init FMOD");

    let dir = std::env::temp_dir();
    let mut files: Vec<PathBuf> = Vec::new();
    let mut global = 0usize;
    for (index, fsb) in fsb_chunks(&bytes).into_iter().enumerate() {
        let file = dir.join(format!("vettura_fsb_dump_{index}.fsb"));
        std::fs::write(&file, fsb).expect("write fsb");
        files.push(file.clone());
        let container = match system.create_sound(file.to_string_lossy().as_ref(), Mode::DEFAULT, None)
        {
            Ok(sound) => sound,
            Err(err) => {
                println!("FSB #{index}: open failed ({err:?})");
                continue;
            }
        };
        let count = container.get_num_sub_sounds().unwrap_or(0);
        println!("FSB #{index}: {count} subsounds");
        for sub in 0..count {
            let sound = container.get_sub_sound(sub).expect("sub sound");
            let name = sound.get_name(256).unwrap_or_default();
            let ms = sound.get_length(libfmod::ffi::FMOD_TIMEUNIT_MS).unwrap_or(0);
            let pcm = sound
                .get_length(libfmod::ffi::FMOD_TIMEUNIT_PCM)
                .unwrap_or(0);
            let rate = if ms > 0 {
                pcm as f64 * 1000.0 / ms as f64
            } else {
                0.0
            };
            let entry = automation.get(global);
            let range = entry
                .map(|entry| format!("{:6.0}..{:6.0}", entry.start_rpm, entry.end_rpm))
                .unwrap_or_else(|| "        —     ".to_owned());
            let root = entry
                .and_then(|entry| entry.root_rpm)
                .map(|root| format!("{root:.0}"))
                .unwrap_or_else(|| "—".to_owned());
            println!(
                "  #{global:02} fsb#{index}/sub{sub:02} {name:<22} {:>7} ms  {:>6.0} Hz  {pitch:<12} root {root}",
                ms,
                rate,
                pitch = range,
            );
            global += 1;
        }
    }

    let _ = system.close();
    let _ = system.release();
    for file in files {
        let _ = std::fs::remove_file(file);
    }
}

/// 切出 bank 里所有 FSB5（与 `engine.rs::fsb_chunks` 同一规则：按头部自描述长度取整段）。
fn fsb_chunks(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while let Some(found) = data[offset..]
        .windows(4)
        .position(|window| window == b"FSB5")
    {
        let start = offset + found;
        // 头部：magic(4) version(4) numSamples(4) hdrSize(4) nameSize(4) dataSize(4) mode(4) zero(4) hash(16)
        let Some(header) = data.get(start..start + 0x3C) else {
            break;
        };
        let read = |at: usize| {
            u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]) as usize
        };
        let total = 0x3C + read(0x0C) + read(0x10) + read(0x14);
        let Some(chunk) = data.get(start..start + total) else {
            break;
        };
        out.push(chunk);
        offset = start + total;
    }
    out
}
