use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, AudioError>;

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    #[error("sfx directory '{}' does not exist", .0.display())]
    MissingFolder(PathBuf),

    #[error("sfx directory '{}' has no car soundbank", .0.display())]
    MissingBank(PathBuf),

    #[error("sfx directory '{}' has multiple candidate banks: {}", .0.display(), .1.join(", "))]
    AmbiguousBank(PathBuf, Vec<String>),

    /// bank 不是 AC1 的 Studio bank 容器（`RIFF....FEV FMT `）。
    ///
    /// AC EVO 改用 FMOD Studio：`master_bank.bank` + `master_bank.strings.bank`，
    /// 容器和事件表都不是同一套格式，用 core system 打不开。
    #[error("soundbank '{}' is not an AC1 studio bank ({})", .0.display(), .1)]
    UnsupportedBank(PathBuf, &'static str),

    #[error("GUIDs.txt line {line} is invalid: {text:?}")]
    Guids { line: usize, text: String },

    #[error("invalid FMOD GUID: {0}")]
    Guid(String),

    #[error("unknown sound event: {0}")]
    UnknownEvent(String),

    /// 音量分组只有 `master` / `engine` / `tyres` / `effects` 四档。
    #[error("unknown mix group: {0} (expected master|engine|tyres|effects)")]
    UnknownMixGroup(String),

    #[error("FMOD runtime error: {0}")]
    Fmod(String),

    /// Built without the `fmod` feature, so no FMOD runtime is linked.
    #[error("FMOD runtime not linked; rebuild with `--features fmod`")]
    NotLinked,
}

impl AudioError {
    pub(crate) fn invalid_guids_line(line: usize, text: &str) -> Self {
        Self::Guids {
            line,
            text: text.to_owned(),
        }
    }
}
