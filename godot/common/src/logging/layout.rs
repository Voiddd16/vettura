//! 自定义事件格式：给每条记录打上 `seq` 与相对会话时间，并顺手检测乱序。
//!
//! 为什么用「包一层 `FormatEvent`」而不是换掉整个格式化器：`fmt::Layer` 那套
//! 字段 / span / 线程名 / file:line 的输出已经很够用，只需要在最前面插一段
//! 前缀。这样既不丢现有信息，也不用手写 `Visit` 来序列化字段。

use std::fmt;

use tracing::{Event, Subscriber};
use tracing_subscriber::fmt::FmtContext;
use tracing_subscriber::fmt::format::{FormatEvent, FormatFields, Writer};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::LookupSpan;

use super::clock;

/// 采样层：**必须排在所有 sink 之前**。
///
/// `Layered` 的 `on_event` 是 inner 先执行（见 `tracing-subscriber` 的
/// `layered.rs`），而 `registry().with(a).with(b)` 里 `a` 是 inner——所以把这一层
/// 放在第一个 `.with()` 上，它就会先跑，把 `(seq, mono)` 写进 thread-local，
/// 后面所有 sink 读到同一个值。
///
/// 不做这事会怎样：同一条日志在文件里 `seq=41`、在控制台里 `seq=42`、在环形
/// 缓冲里 `seq=43`，按 seq 合并三个来源时会错位成三条不同的事件。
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
