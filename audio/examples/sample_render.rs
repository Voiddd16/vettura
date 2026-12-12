//! 把 bank 里每条子采样渲染成独立 WAV（需要 FMOD SDK）。
//!
//! ```bash
//! cargo run -q --manifest-path audio/Cargo.toml --features fmod --example sample_render -- \
//!     mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank /tmp/992_samples
//! ```
//!
//! 用途：量每条采样的**真实录制转速**（基频 → `rpm = f0 × 60 / 气缸点火次数`），
//! 用来核对 `bank.rs` 从 PMLB 区间中点推出来的 pitch 参考到底偏多少。渲染走
//! `WavWriterNrt`，不按实时速度跑，整张 bank 几十秒内出完。
use std::ffi::CString;
use std::path::PathBuf;

use libfmod::{Init, Mode, OutputType, System};

fn main() {
    let bank = std::env::args().nth(1).expect("用法: sample_render <bank> <out_dir>");
    let out_dir = std::env::args().nth(2).expect("用法: sample_render <bank> <out_dir>");
    let out_dir = PathBuf::from(out_dir);
    std::fs::create_dir_all(&out_dir).expect("create out dir");

    let bytes = std::fs::read(&bank).expect("read bank");
    let automation = vettura_audio::bank::automation_by_subsound(&bytes);
    let fsb = fsb_chunks(&bytes)
        .into_iter()
        .next()
        .expect("bank has an FSB5 chunk");
    let fsb_file = std::env::temp_dir().join("vettura_sample_render.fsb");
    std::fs::write(&fsb_file, fsb).expect("write fsb");

    unsafe {
        libfmod::ffi::FMOD_Debug_Initialize(
            libfmod::ffi::FMOD_DEBUG_LEVEL_ERROR,
            libfmod::ffi::FMOD_DEBUG_MODE_TTY,
            None,
            std::ptr::null(),
        );
    }

    // 一次 system 里逐条渲染：每条单独 init/close，输出文件名各自独立。
    let probe = System::create().expect("create system");
    probe
        .init(4, Init::NORMAL, None)
        .expect("init probe system");
    let container = probe
        .create_sound(fsb_file.to_string_lossy().as_ref(), Mode::DEFAULT, None)
        .expect("open fsb");
    let count = container.get_num_sub_sounds().unwrap_or(0);
    let mut meta = Vec::new();
    for index in 0..count {
        let sound = container.get_sub_sound(index).expect("sub sound");
        let slot = usize::try_from(index).unwrap_or(0);
        meta.push((
            sound.get_name(256).unwrap_or_default(),
            sound.get_length(libfmod::ffi::FMOD_TIMEUNIT_MS).unwrap_or(0),
            automation
                .get(slot)
                .map(|entry| (entry.start_rpm, entry.end_rpm)),
        ));
    }
    let _ = probe.close();
    let _ = probe.release();

    for (index, (name, ms, range)) in meta.iter().enumerate() {
        // 默认只渲染引擎/传动这类需要变调的长采样；`VETTURA_RENDER_ALL=1`
        // 连一次性音效（换挡咔、回火）一起渲染，排查短音色时用。
        let render_all = std::env::var_os("VETTURA_RENDER_ALL").is_some();
        if !render_all && *ms < 500 {
            continue;
        }
        let file = out_dir.join(format!("{index:02}_{}.wav", sanitize(name)));
        let Ok(c_path) = CString::new(file.to_string_lossy().as_ref()) else {
            continue;
        };
        let system = System::create().expect("create system");
        if system.set_output(OutputType::WavWriterNrt).is_err() {
            eprintln!("set_output failed");
            continue;
        }
        if system
            .init(4, Init::NORMAL, Some(c_path.as_ptr() as *mut std::os::raw::c_void))
            .is_err()
        {
            eprintln!("init failed for {name}");
            continue;
        }
        let _ = system.set_dsp_buffer_size(1024, 1);
        let Ok(container) = system.create_sound(
            fsb_file.to_string_lossy().as_ref(),
            Mode::DEFAULT,
            None,
        ) else {
            eprintln!("open fsb failed for {name}");
            continue;
        };
        let Ok(sound) = container.get_sub_sound(index as i32) else {
            eprintln!("sub sound failed for {name}");
            continue;
        };
        let Ok(channel) = system.play_sound(sound, None, false) else {
            eprintln!("play failed for {name}");
            continue;
        };
        let cap = (*ms as usize / 1000 + 2) * 48;
        for _ in 0..cap {
            let _ = system.update();
            if !channel.is_playing().unwrap_or(false) {
                break;
            }
        }
        let _ = channel.stop();
        let _ = system.close();
        let _ = system.release();
        let range = range
            .map(|(start, end)| format!("{start:.0}..{end:.0}"))
            .unwrap_or_else(|| "-".to_owned());
        println!("#{index:02} {name:<20} {ms:>7} ms  bank {range:>15}  -> {file:?}");
    }
    let _ = std::fs::remove_file(fsb_file);
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect()
}

/// 切出 bank 里第一个 FSB5（按头部自描述长度取整段）。
fn fsb_chunks(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while let Some(found) = data[offset..]
        .windows(4)
        .position(|window| window == b"FSB5")
    {
        let start = offset + found;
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
