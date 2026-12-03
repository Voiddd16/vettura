//! 打印一个 AC `.bank` 里解析出的逐采样转速区间与 autopitch 根（不需要 FMOD SDK）。
//!
//! ```bash
//! cargo run -q -p vettura-audio --example bank_roots -- mods/trr_porsche_992_gt3r/sfx/*.bank
//! ```

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: bank_roots <car.bank>");
        std::process::exit(2);
    };
    let bytes = std::fs::read(&path).expect("read bank");
    let automation = vettura_audio::bank::automation_by_subsound(&bytes);
    println!("{path}: {} automated subsounds", automation.len());
    for index in 0..4096 {
        if let Some(entry) = automation.get(index) {
            println!(
                "  subsound {index:3}: {:6.0}..{:6.0} rpm, root {}",
                entry.start_rpm,
                entry.end_rpm,
                entry
                    .root_rpm
                    .map(|root| format!("{root:.0}"))
                    .unwrap_or_else(|| "—".to_owned())
            );
        }
    }
}
