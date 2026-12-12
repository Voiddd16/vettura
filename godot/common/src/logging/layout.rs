//! 自定义事件格式：给每条记录打上 `seq` 与相对会话时间，并检测乱序。
//!
//! 包一层 [`FormatEvent`] 即可在 `fmt::Layer` 现有字段 / span / 线程名 /
//! `file:line` 输出前插入前缀，无需替换格式化器或手写 `Visit`。

use std::fmt;

use tracing::{Event, Subscriber};
use tracing_subscriber::fmt::FmtContext;
use tracing_subscriber::fmt::format::{FormatEvent, FormatFields, Writer};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::LookupSpan;

use super::clock;

/// 采样层：必须排在所有 sink 之前。
///
/// `Layered::on_event` 是 inner 先执行，首个 `.with()` 的层先把 `(seq, mono)`
/// 写进 thread-local，后续 sink 读同一个值；否则各 sink 会拿到不同 seq，
/// 按 seq 合并时错位成多条事件。
pub struct ClockLayer;

impl<S: Subscriber> Layer<S> for ClockLayer {
    fn on_event(&self, _event: &Event<'_>, _ctx: Context<'_, S>) {
        clock::begin_event();
    }
}

/// 采样层的级别门。
///
/// 没有它会有个隐蔽的性能问题：`ClockLayer` 不带 filter 时永远 enabled，
/// `registry().enabled()` 就恒为真，`tracing` 的 callsite 缓存会被钉成
/// 「总是构造事件」——600Hz 物理循环里每帧一次的 `trace!` 都要白跑一遍时钟层。
/// 所以按「所有 sink 里最啰嗦的那个级别」把它挡掉。
pub struct ClockGate {
    most_verbose: tracing::Level,
}

impl ClockGate {
    pub fn new(most_verbose: tracing::Level) -> Self {
        Self { most_verbose }
    }
}

impl<S> tracing_subscriber::layer::Filter<S> for ClockGate {
    fn enabled(
        &self,
        metadata: &tracing::Metadata<'_>,
        _ctx: &Context<'_, S>,
    ) -> bool {
        // Level 的序是 ERROR > WARN > INFO > DEBUG > TRACE，越"大"越安静。
        *metadata.level() <= self.most_verbose
    }
}

/// 在默认格式前面加 `seq=` 与 `+秒.微秒` 两个字段。
pub struct ClockFormat<F> {
    inner: F,
}

impl<F> ClockFormat<F> {
    pub fn new(inner: F) -> Self {
        Self { inner }
    }
}

impl<S, N, F> FormatEvent<S, N> for ClockFormat<F>
where
    F: FormatEvent<S, N>,
    N: for<'a> FormatFields<'a> + 'static,
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let sample = clock::current();
        // 到这里才算"真的写出去了"，乱序检测放在这个位置才有意义。
        clock::init().note_emitted(sample.seq);
        // `seq` 带扩展前缀：四个扩展各有一份独立计数器，不带前缀就分不清
        // `sim:41` 和 `kn5:41` 是两回事。
        write!(
            writer,
            "[{:<8}] seq={}:{:<5} +{:>9.6}s ",
            super::phase(),
            super::extension_name(),
            sample.seq,
            sample.mono_us as f64 / 1_000_000.0
        )?;
        self.inner.format_event(ctx, writer, event)
    }
}
