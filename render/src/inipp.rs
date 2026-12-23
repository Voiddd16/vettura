//! CSP 配置方言 INIpp 的预处理层（纯 Rust，无 Lua / 无任意代码执行）。
//!
//! CSP 的 `ext_config.ini` 并非普通 INI，而是 INIpp 方言（官方 MIT 实现见
//! `ac-custom-shaders-patch/inipp`）。不先做预处理，后面所有配置解析都是错的：
//! `[SHADER_REPLACEMENT_...]`、`PROP_...` 的 `...` 还没展开成索引，`[INCLUDE]`
//! 还没内联，`$Var` 还没替换。
//!
//! 本模块把 INIpp 文本**展平为标准 INI 文本**，再交给 `vettura_acdata::Ini`：
//!
//! - ✅ 自动索引（section 与 key 的 `...` / `…`，含显式索引避让）
//! - ✅ 多节共享值 `[A, B]`
//! - ✅ 引号（`"..."`、`'...'`）、转义、`\` 行尾续行、行内注释
//! - ✅ `[INCLUDE]` / `[INCLUDE: path]` 原地展开、变量传参、去重与防环
//! - ✅ `$Var` / `${Var}` 变量替换、缺失语义、列表索引/子集/`:count` 等模式
//! - ✅ `[DEFAULTS]`、`[@INIPP] @ERASE_REFERENCED`、`ACTIVE = 0`
//! - ⛔ `$"Lua"` 表达式、`[FUNCTION:]`、`[USE:*.lua]`：按项目安全边界**不执行**，
//!   产出 [`Severity::Warning`] 诊断并保留原始值，交由上层决定降级策略
//! - ⛔ `[TEMPLATE:]` / mixin / generator：第一阶段尚未展开，产出诊断并跳过
//!
//! 规范来自 INIpp 公开 README（MIT），不涉及 GPL 代码与逆向地址。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Diagnostic {
    pub source: String,
    pub line: usize,
    pub severity: Severity,
    pub message: String,
}

impl Diagnostic {
    fn new(source: impl AsRef<str>, line: usize, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            source: source.as_ref().to_owned(),
            line,
            severity,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub allow_includes: bool,
    pub max_depth: usize,
    pub max_files: usize,
    /// 默认 true：被 `$Var` 引用过的定义键不出现在展平结果里（INIpp 默认行为）。
    pub erase_referenced: bool,
    /// 附加的 include 搜索目录（对应官方 `-i`）。
    pub search_paths: Vec<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            allow_includes: true,
            max_depth: 16,
            max_files: 128,
            erase_referenced: true,
            search_paths: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Preprocessed {
    /// 展平后的标准 INI 文本（顺序保留）。
    pub text: String,
    pub diagnostics: Vec<Diagnostic>,
    pub files: Vec<String>,
    pub sections: usize,
}

/// 展平一段 INIpp 文本（不处理 include，用于测试/单文件）。
pub fn preprocess_text(source: &str, text: &str, options: &Options) -> Preprocessed {
    let mut ctx = Context::new(options.clone());
    ctx.process_text(Path::new(source), source, text, 0, &BTreeMap::new());
    ctx.finish()
}

/// 展平一个 INIpp 文件并按 [`Options`] 解析 `[INCLUDE]`。
pub fn preprocess_file(path: &Path, options: &Options) -> Result<Preprocessed, std::io::Error> {
    let text = fs::read_to_string(path)?;
    let mut ctx = Context::new(options.clone());
    let source = path.display().to_string();
    ctx.process_text(path, &source, &text, 0, &BTreeMap::new());
    Ok(ctx.finish())
}

// ---------------------------------------------------------------------------
// 词法：逻辑行 = section 头 或 key/values
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Entry {
    key: String,
    values: Vec<String>,
    /// 原始值文本（保留引号与转义），用于 Lua 表达式原样透传与引号保真输出。
    raw: String,
    line: usize,
    /// 值整体被单引号包住：不做变量替换（INIpp 与 PHP 一致）。
    literal: bool,
    quoted: bool,
}

#[derive(Debug, Clone)]
struct SectionLine {
    name: String,
    line: usize,
    source: String,
}

#[derive(Debug, Clone)]
enum LogicalLine {
    Section(SectionLine),
    Entry(Entry),
}

fn logical_lines(source: &str, text: &str, diagnostics: &mut Vec<Diagnostic>) -> Vec<LogicalLine> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let raw: Vec<(usize, &str)> = text
        .lines()
        .enumerate()
        .map(|(i, line)| (i + 1, line.trim_end_matches('\r')))
        .collect();

    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let (line_no, first) = raw[i];
        let mut buf = first.trim_start().to_owned();
        while ends_with_continuation(&buf) && i + 1 < raw.len() {
            buf.pop();
            i += 1;
            buf.push(' ');
            buf.push_str(raw[i].1.trim());
        }
        i += 1;

        let line = strip_comment(&buf).trim().to_owned();
        if line.is_empty() {
            continue;
        }

        if let Some(rest) = line.strip_prefix('[')
            && let Some(end) = rest.rfind(']')
        {
            let name = rest[..end].trim();
            if name.is_empty() {
                diagnostics.push(Diagnostic::new(
                    source,
                    line_no,
                    Severity::Warning,
                    "空 section 名，已跳过",
                ));
                continue;
            }
            out.push(LogicalLine::Section(SectionLine {
                name: name.to_owned(),
                line: line_no,
                source: source.to_owned(),
            }));
            continue;
        }

        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if key.is_empty() {
                diagnostics.push(Diagnostic::new(
                    source,
                    line_no,
                    Severity::Warning,
                    "空键名，已跳过",
                ));
                continue;
            }
            let value = value.trim();
            let literal = value.len() >= 2
                && value.starts_with('\'')
                && value.ends_with('\'')
                && !value.ends_with("\\'");
            let quoted = value.starts_with('"') && value.ends_with('"') && value.len() >= 2;
            out.push(LogicalLine::Entry(Entry {
                key: key.to_owned(),
                values: split_values(value),
                raw: value.to_owned(),
                line: line_no,
                literal,
                quoted,
            }));
        } else {
            diagnostics.push(Diagnostic::new(
                source,
                line_no,
                Severity::Warning,
                format!("无法识别的行（缺少 '='）：{line}"),
            ));
        }
    }
    out
}

fn ends_with_continuation(line: &str) -> bool {
    let trimmed = line.trim_end();
    if !trimmed.ends_with('\\') {
        return false;
    }
    let before = &trimmed[..trimmed.len() - 1];
    let mut in_quote = false;
    let mut escaped = false;
    for c in before.chars() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            in_quote = !in_quote;
        }
    }
    !in_quote
}

/// 在引号外截断 `;` / `#` / `//` 注释。按字节索引扫描，非 ASCII 字节跳过。
fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if b == b'\\' && in_quote.is_some() {
            escaped = true;
            i += 1;
            continue;
        }
        if let Some(q) = in_quote {
            if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_quote = Some(b);
            i += 1;
            continue;
        }
        if b == b';' || b == b'#' || (b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/') {
            return &line[..i];
        }
        i += 1;
    }
    line
}

/// 逗号分隔的多值；引号内逗号不切分，`\"` 前缀的引号当普通字符。
fn split_values(value: &str) -> Vec<String> {
    let value = value.trim();
    if value.is_empty() {
        return vec![String::new()];
    }
    if value.starts_with("\\\"") {
        return vec![unescape(value)];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    for c in value.chars() {
        if escaped {
            cur.push(c);
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        if let Some(q) = in_quote {
            if c == q {
                in_quote = None;
            } else {
                cur.push(c);
            }
            continue;
        }
        if c == '"' || c == '\'' {
            in_quote = Some(c);
            continue;
        }
        if c == ',' {
            out.push(cur.trim().to_owned());
            cur.clear();
            continue;
        }
        cur.push(c);
    }
    if escaped {
        cur.push('\\');
    }
    out.push(cur.trim().to_owned());
    out
}

fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 上下文：变量、include 去重、诊断与输出节
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct OutSection {
    name: String,
    entries: Vec<Entry>,
}

struct PendingInclude {
    header: SectionLine,
    paths: Vec<String>,
    entries: Vec<Entry>,
}

struct Context {
    options: Options,
    variables: BTreeMap<String, Vec<String>>,
    referenced: BTreeSet<String>,
    sections: Vec<OutSection>,
    diagnostics: Vec<Diagnostic>,
    files: Vec<String>,
    included: BTreeSet<(String, String)>,
    /// 当前 include 调用栈（规范化路径），用于检测环并给出诊断。
    stack: Vec<String>,
    /// 显式出现过的 section 索引，供 `...` 自动索引避让。
    explicit_section_indices: HashMap<String, BTreeSet<usize>>,
    auto_section_indices: HashMap<String, usize>,
    /// 多节共享值 `[A, B]` 的目标节下标。
    multi_targets: Vec<usize>,
    /// 正在收集的 `[INCLUDE]` 节。
    pending_include: Option<PendingInclude>,
    /// 当前文件的逻辑行与游标，供 `KEY_...` 向前避让显式索引。
    lines: Vec<LogicalLine>,
    line_cursor: usize,
}

impl Context {
    fn new(mut options: Options) -> Self {
        // 兼容含自动索引的旧 `.ini` 时不需要额外开关；这里仅预留。
        options.max_depth = options.max_depth.max(1);
        Self {
            options,
            variables: BTreeMap::new(),
            referenced: BTreeSet::new(),
            sections: Vec::new(),
            diagnostics: Vec::new(),
            files: Vec::new(),
            included: BTreeSet::new(),
            stack: Vec::new(),
            explicit_section_indices: HashMap::new(),
            auto_section_indices: HashMap::new(),
            multi_targets: Vec::new(),
            pending_include: None,
            lines: Vec::new(),
            line_cursor: 0,
        }
    }

    fn process_text(
        &mut self,
        path: &Path,
        source: &str,
        text: &str,
        depth: usize,
        include_vars: &BTreeMap<String, Vec<String>>,
    ) {
        if !self.files.contains(&source.to_owned()) {
            self.files.push(source.to_owned());
        }
        let canonical = fs::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .display()
            .to_string();
        self.stack.push(canonical.clone());
        self.included.insert((canonical, String::new()));

        let parent_vars = self.variables.clone();
        let parent_refs = self.referenced.clone();
        self.variables.extend(include_vars.clone());

        let lines = logical_lines(source, text, &mut self.diagnostics);
        self.lines = lines.clone();

        // 第一遍：收集所有显式 section 索引，供 `...` 分配避让
        for line in &lines {
            if let LogicalLine::Section(s) = line
                && let (base, Some(idx)) = split_explicit_index(&s.name)
            {
                self.explicit_section_indices
                    .entry(base.to_ascii_uppercase())
                    .or_default()
                    .insert(idx);
            }
        }

        // 第二遍：按顺序处理
        for (cursor, line) in lines.into_iter().enumerate() {
            self.line_cursor = cursor;
            match line {
                LogicalLine::Section(s) => {
                    self.flush_include(path, depth);
                    self.multi_targets.clear();
                    self.begin_section(s);
                }
                LogicalLine::Entry(e) => self.add_entry(source, e),
            }
        }
        self.flush_include(path, depth);

        // `[INCLUDE]` 传参只在子文件生效；被包含文件里 `[DEFAULTS]` 等公共定义
        // 因为内联展开而继续对父文件可见。
        if !include_vars.is_empty() {
            for (k, v) in parent_vars {
                if !include_vars.contains_key(&k) {
                    self.variables.insert(k, v);
                }
            }
            self.referenced = parent_refs;
        }
        self.stack.pop();
    }

    fn flush_include(&mut self, from: &Path, depth: usize) {
        let Some(pending) = self.pending_include.take() else {
            return;
        };
        if !self.options.allow_includes {
            self.diagnostics.push(Diagnostic::new(
                &pending.header.source,
                pending.header.line,
                Severity::Info,
                "include 已禁用（单文件模式）",
            ));
            return;
        }
        let mut vars = BTreeMap::new();
        let mut paths = pending.paths.clone();
        for e in &pending.entries {
            let values = self.substitute_values(e, &pending.header.source);
            let key = e.key.to_ascii_uppercase();
            if matches!(key.as_str(), "INCLUDE" | "INCLUDES" | "FILE" | "PATH")
                || e.values.iter().any(|v| v.to_ascii_lowercase().ends_with(".ini"))
            {
                paths.extend(values);
            } else {
                vars.insert(e.key.clone(), values);
            }
        }
        for target in &paths {
            self.do_include(from, target, &vars, pending.header.line, depth);
        }
    }

    fn begin_section(&mut self, s: SectionLine) {
        let upper = s.name.to_ascii_uppercase();

        // 高级 INIpp 结构：不执行、不静默吞掉
        if upper.starts_with("TEMPLATE:")
            || upper.starts_with("MIXIN:")
            || upper.starts_with("FUNCTION:")
            || upper.starts_with("USE:")
        {
            self.diagnostics.push(Diagnostic::new(
                &s.source,
                s.line,
                Severity::Warning,
                format!("INIpp 高级结构 [{}] 暂未展开（模板/Mixin/Lua 函数）", s.name),
            ));
            return;
        }

        if upper == "@INIPP" {
            self.push_named_section(s.name);
            return;
        }

        if upper == "INCLUDE" || upper.starts_with("INCLUDE:") {
            let mut paths = Vec::new();
            if let Some((_, inline)) = s.name.split_once(':') {
                let inline = inline.trim();
                if !inline.is_empty() {
                    paths.push(inline.to_owned());
                }
            }
            self.pending_include = Some(PendingInclude {
                header: s,
                paths,
                entries: Vec::new(),
            });
            return;
        }

        // 多节共享值 `[A, B]`
        if s.name.contains(',') && !s.name.contains('"') && !s.name.contains('\'') {
            let targets = split_top_level(&s.name, ',');
            if targets.len() > 1 {
                for target in &targets {
                    let name = self.expand_section_name(target, &s.source, s.line);
                    let pos = self
                        .sections
                        .iter()
                        .position(|sec| sec.name == name)
                        .unwrap_or_else(|| {
                            let pos = self.sections.len();
                            self.sections.push(OutSection {
                                name,
                                entries: Vec::new(),
                            });
                            pos
                        });
                    self.multi_targets.push(pos);
                }
                return;
            }
        }

        let name = self.expand_section_name(&s.name, &s.source, s.line);
        self.push_named_section(name);
    }

    fn push_named_section(&mut self, name: String) {
        self.sections.push(OutSection {
            name,
            entries: Vec::new(),
        });
    }

    fn add_entry(&mut self, source: &str, e: Entry) {
        if let Some(pending) = &mut self.pending_include {
            pending.entries.push(e);
            return;
        }

        let values = self.substitute_values(&e, source);
        self.record_variables(&e.key, &values);

        // key 自动索引：`PROP_...` / `KEY_...`，先避开本节（及共享目标）显式索引
        let key = self.expand_key(&e.key, source, e.line);
        let entry = Entry {
            key,
            values,
            raw: e.raw.clone(),
            line: e.line,
            literal: e.literal,
            quoted: e.quoted,
        };

        if !self.multi_targets.is_empty() {
            for &pos in &self.multi_targets {
                self.sections[pos].entries.push(entry.clone());
            }
        } else if let Some(last) = self.sections.last_mut() {
            last.entries.push(entry);
        }
    }

    fn expand_section_name(&mut self, raw: &str, source: &str, line: usize) -> String {
        let raw = raw.trim();
        let ellipsis = raw.ends_with("...") || raw.ends_with('…');
        if !ellipsis {
            return raw.to_owned();
        }
        let mark = if raw.ends_with("...") { 3 } else { '…'.len_utf8() };
        let base = raw[..raw.len() - mark].trim_end();
        let used = self
            .explicit_section_indices
            .entry(base.to_ascii_uppercase())
            .or_default()
            .clone();
        let next = self
            .auto_section_indices
            .entry(base.to_ascii_uppercase())
            .or_insert(0);
        while used.contains(next) {
            *next += 1;
        }
        let idx = *next;
        *next += 1;
        let _ = (source, line);
        format!("{base}{idx}")
    }

    /// 把 `PROP_...` 展平成 `PROP_0`；普通键原样返回。
    fn expand_key(&mut self, raw: &str, source: &str, line: usize) -> String {
        let ellipsis = raw.ends_with("...") || raw.ends_with('…');
        if !ellipsis {
            return raw.to_owned();
        }
        let mark = if raw.ends_with("...") { 3 } else { '…'.len_utf8() };
        let prefix = raw[..raw.len() - mark].trim_end().to_ascii_uppercase();
        let base = prefix.trim_end_matches('_').to_ascii_uppercase();
        // 扫描当前写入目标中已显式出现的同前缀索引
        let mut used = BTreeSet::new();
        let targets: Vec<usize> = if self.multi_targets.is_empty() {
            (self.sections.len().saturating_sub(1)..self.sections.len()).collect()
        } else {
            self.multi_targets.clone()
        };
        for pos in targets {
            for e in &self.sections[pos].entries {
                let u = e.key.to_ascii_uppercase();
                if u.starts_with(&prefix)
                    && let Ok(idx) = u[prefix.len()..].parse::<usize>()
                {
                    used.insert(idx);
                }
            }
        }
        // 同节后续行里显式写出的 `KEY_0` 也要避让
        for line in self.lines.iter().skip(self.line_cursor + 1) {
            let LogicalLine::Entry(e) = line else { break };
            let u = e.key.to_ascii_uppercase();
            if u.starts_with(&prefix)
                && let Ok(idx) = u[prefix.len()..].parse::<usize>()
            {
                used.insert(idx);
            }
        }
        // 同一 section 内多次 `...` 需要递增：当前 entries 里已生成的自动索引也在 used 中
        let mut idx = 0;
        while used.contains(&idx) {
            idx += 1;
        }
        let _ = (source, line);
        format!("{base}_{idx}")
    }

    fn do_include(&mut self, from: &Path, include: &str, vars: &BTreeMap<String, Vec<String>>, line: usize, depth: usize) {
        if depth >= self.options.max_depth {
            self.diagnostics.push(Diagnostic::new(
                from.display().to_string(),
                line,
                Severity::Warning,
                "include 深度超过上限",
            ));
            return;
        }
        let include = include.trim().trim_matches('"').trim_matches('\'').replace('\\', "/");
        let Some(resolved) = self.resolve_include(from, &include) else {
            self.diagnostics.push(Diagnostic::new(
                from.display().to_string(),
                line,
                Severity::Warning,
                format!("include 文件不存在：{include}"),
            ));
            return;
        };
        if self.files.len() >= self.options.max_files {
            self.diagnostics.push(Diagnostic::new(
                from.display().to_string(),
                line,
                Severity::Warning,
                "include 文件数达到上限",
            ));
            return;
        }
        let canonical = fs::canonicalize(&resolved)
            .unwrap_or_else(|_| resolved.clone())
            .display()
            .to_string();
        let var_sig = vars
            .iter()
            .map(|(k, v)| format!("{k}={}", v.join(",")))
            .collect::<Vec<_>>()
            .join(";");
        if self.stack.contains(&canonical) {
            self.diagnostics.push(Diagnostic::new(
                from.display().to_string(),
                line,
                Severity::Warning,
                "检测到 include 循环，已跳过",
            ));
            return;
        }
        // 同一文件只 include 一次；传参不同则允许重复
        if !self.included.insert((canonical, var_sig)) {
            return;
        }
        let Ok(text) = fs::read_to_string(&resolved) else {
            self.diagnostics.push(Diagnostic::new(
                from.display().to_string(),
                line,
                Severity::Warning,
                format!("include 文件读取失败：{include}"),
            ));
            return;
        };
        let source = resolved.display().to_string();
        self.process_text(&resolved, &source, &text, depth + 1, vars);
    }

    fn resolve_include(&self, from: &Path, include: &str) -> Option<PathBuf> {
        let candidate = Path::new(include);
        if candidate.is_absolute() {
            return candidate.is_file().then(|| candidate.to_path_buf());
        }
        let bases = std::iter::once(from.parent().unwrap_or_else(|| Path::new(".")))
            .chain(self.options.search_paths.iter().map(PathBuf::as_path));
        for base in bases {
            let p = base.join(candidate);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    fn record_variables(&mut self, key: &str, values: &[String]) {
        if !key.is_empty() {
            self.variables.insert(key.to_owned(), values.to_vec());
        }
    }

    fn substitute_values(
        &mut self,
        entry: &Entry,
        source: &str,
    ) -> Vec<String> {
        if entry.literal {
            return entry.values.clone();
        }
        if entry.raw.starts_with("$\"") || entry.raw.starts_with("$'") {
            self.diagnostics.push(Diagnostic::new(
                source,
                entry.line,
                Severity::Warning,
                "INIpp Lua 表达式未执行（项目禁止任意代码执行），保留原值",
            ));
            return vec![entry.raw.clone()];
        }
        entry
            .values
            .iter()
            .map(|value| self.substitute_one(value))
            .collect()
    }

    fn substitute_one(&mut self, value: &str) -> String {
        let mut out = String::with_capacity(value.len());
        let mut chars = value.char_indices().peekable();
        while let Some((idx, c)) = chars.next() {
            if c != '$' {
                out.push(c);
                continue;
            }
            if chars.peek().is_some_and(|(_, next)| *next == '$') {
                chars.next();
                out.push('$');
                continue;
            }
            let braced = chars.peek().is_some_and(|(_, next)| *next == '{');
            if braced {
                chars.next(); // consume '{'
            }
            let mut expr = String::new();
            for (_, ch) in chars.by_ref() {
                if braced {
                    if ch == '}' {
                        break;
                    }
                    expr.push(ch);
                } else if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' {
                    expr.push(ch);
                } else {
                    break;
                }
            }
            if expr.is_empty() {
                out.push('$');
                if braced {
                    out.push('{');
                }
                continue;
            }
            match self.eval_variable(&expr, braced) {
                Some(replacement) => out.push_str(&replacement),
                None => {
                    // `${Missing}` 展开为空；`$Missing` 原样保留
                    if !braced {
                        out.push('$');
                        out.push_str(&expr);
                    }
                }
            }
            let _ = idx;
        }
        out
    }

    fn lookup_var(&self, name: &str) -> Option<&Vec<String>> {
        if let Some(v) = self.variables.get(name) {
            return Some(v);
        }
        let lower = name.to_ascii_lowercase();
        self.variables
            .iter()
            .find(|(k, _)| k.to_ascii_lowercase() == lower)
            .map(|(_, v)| v)
    }

    /// `${Name:modifier}` / `${Name:1}` / `${Name:1:2}` / `${Name::3}`。
    fn eval_variable(&mut self, expr: &str, braced: bool) -> Option<String> {
        let (name, rest) = match expr.split_once(':') {
            Some((n, r)) => (n.trim(), Some(r.trim())),
            None => (expr.trim(), None),
        };
        let _ = braced;
        let var = self.lookup_var(name)?.clone();
        self.referenced.insert(name.to_owned());
        let Some(modifier) = rest else {
            return Some(var.join(","));
        };

        let parts = modifier.split(':').map(str::trim).collect::<Vec<_>>();
        let mode = parts
            .iter()
            .copied()
            .find(|p| matches!(*p, "count" | "length" | "exists" | "vec2" | "vec3" | "vec4" | "?"));
        match mode {
            Some("count") => return Some(var.len().to_string()),
            Some("length") => return Some(var.iter().map(String::len).sum::<usize>().to_string()),
            Some("exists") => {
                let target = if parts.len() >= 2 {
                    self.eval_subset(&var, &parts)?
                } else {
                    var.clone()
                };
                return Some(if target.is_empty() { "0" } else { "1" }.to_owned());
            }
            Some("?") => return Some(var.join(",")),
            Some(vec @ ("vec2" | "vec3" | "vec4")) => {
                let n = (vec.as_bytes()[3] - b'0') as usize;
                let mut out = Vec::with_capacity(n);
                for k in 0..n {
                    let v = var.get(k).map(String::as_str).unwrap_or("0");
                    out.push(format!("{}", v.trim().parse::<f64>().unwrap_or(0.0)));
                }
                return Some(out.join(","));
            }
            _ => {}
        }

        // 子集：`start:length` 或 `::end`；索引从 1 开始，支持负数（从末尾）
        let subset = self.eval_subset(&var, &parts)?;
        Some(subset.join(","))
    }

    fn eval_subset(&self, var: &[String], parts: &[&str]) -> Option<Vec<String>> {
        let (start, len) = if parts.len() >= 2 && parts[0].is_empty() {
            // `::2`：从头取到索引 2（含）
            let end = parse_index(parts[1], var.len())?;
            (1, end)
        } else if let Some(first) = parts.first().and_then(|p| p.parse::<i64>().ok()) {
            let start = if first == 0 {
                1
            } else {
                parse_index(parts[0], var.len())?
            };
            if parts.get(1).is_some_and(|p| p.is_empty()) {
                // `1::3`：从 1 到 3（不含 3）；`1::-1` 到末尾前一项
                let end = parts
                    .get(2)
                    .and_then(|p| p.parse::<i64>().ok())
                    .unwrap_or(var.len() as i64 + 1);
                let end = if end < 0 { var.len() as i64 + 1 + end } else { end };
                (start, (end - start as i64).max(0) as usize)
            } else if let Some(second) = parts.get(1).and_then(|p| p.parse::<i64>().ok()) {
                if second < 0 {
                    let end = var.len() as i64 + 1 + second;
                    (start, (end - start as i64).max(0) as usize)
                } else {
                    (start, second as usize)
                }
            } else {
                (start, 1)
            }
        } else {
            return Some(Vec::new());
        };
        let start_idx = (start as i64 - 1).max(0) as usize;
        Some(var.iter().skip(start_idx).take(len).cloned().collect())
    }

    fn finish(mut self) -> Preprocessed {
        // `[@INIPP] @ERASE_REFERENCED = 0`
        if let Some(flag) = self
            .sections
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case("@INIPP"))
            .and_then(|s| {
                s.entries
                    .iter()
                    .find(|e| e.key.eq_ignore_ascii_case("@ERASE_REFERENCED"))
            })
            && is_zero(&flag.values)
        {
            self.options.erase_referenced = false;
        }

        // `ACTIVE = 0` 的最终阶段：清空该节除 ACTIVE 以外的所有键值
        for section in &mut self.sections {
            if section
                .entries
                .iter()
                .any(|e| e.key.eq_ignore_ascii_case("ACTIVE") && is_zero(&e.values))
            {
                section
                    .entries
                    .retain(|e| e.key.eq_ignore_ascii_case("ACTIVE"));
            }
        }

        let mut text = String::new();
        let mut sections = 0;
        for section in &self.sections {
            if section.name.eq_ignore_ascii_case("@INIPP")
                || section.name.eq_ignore_ascii_case("DEFAULTS")
            {
                continue;
            }
            let entries = if self.options.erase_referenced {
                section
                    .entries
                    .iter()
                    .filter(|e| !self.referenced.contains(&e.key))
                    .collect::<Vec<_>>()
            } else {
                section.entries.iter().collect()
            };
            text.push('[');
            text.push_str(&section.name);
            text.push_str("]\n");
            for e in entries {
                text.push_str(&e.key);
                text.push('=');
                let rendered = if e.quoted {
                    e.values
                        .iter()
                        .map(|v| format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"")))
                        .collect::<Vec<_>>()
                        .join(",")
                } else {
                    e.values.join(",")
                };
                text.push_str(&rendered);
                text.push('\n');
            }
            text.push('\n');
            sections += 1;
        }
        Preprocessed {
            text,
            diagnostics: self.diagnostics,
            files: self.files,
            sections,
        }
    }
}

fn is_zero(values: &[String]) -> bool {
    values
        .first()
        .is_some_and(|v| v.eq_ignore_ascii_case("0") || v.eq_ignore_ascii_case("false"))
}

fn parse_index(text: &str, len: usize) -> Option<usize> {
    let n = text.parse::<i64>().ok()?;
    let resolved = if n < 0 { len as i64 + 1 + n } else { n };
    (resolved >= 1).then_some(resolved as usize)
}

/// 拆分 `[A, B]` 这类顶层逗号列表（不拆引号内逗号）。
fn split_top_level(text: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quote: Option<char> = None;
    for c in text.chars() {
        if let Some(q) = in_quote {
            if c == q {
                in_quote = None;
            }
            cur.push(c);
            continue;
        }
        if c == '"' || c == '\'' {
            in_quote = Some(c);
            cur.push(c);
            continue;
        }
        if c == sep {
            out.push(cur.trim().to_owned());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    out.push(cur.trim().to_owned());
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

/// 把 `[SECTION_12]` 拆成 `(base="SECTION_", Some(12))`。
fn split_explicit_index(name: &str) -> (&str, Option<usize>) {
    let trimmed = name.trim();
    let Some(idx_start) = trimmed.rfind(|c: char| c.is_ascii_digit()) else {
        return (trimmed, None);
    };
    let mut start = idx_start;
    while start > 0 && trimmed.as_bytes()[start - 1].is_ascii_digit() {
        start -= 1;
    }
    let digits = &trimmed[start..idx_start + 1];
    let Ok(idx) = digits.parse::<usize>() else {
        return (trimmed, None);
    };
    if start == 0 || !trimmed[..start].ends_with('_') {
        return (trimmed, None);
    }
    (&trimmed[..start], Some(idx))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flatten(text: &str) -> Preprocessed {
        preprocess_text("test.ini", text, &Options::default())
    }

    #[test]
    fn auto_indexes_sections_and_values() {
        let out = flatten(
            "[SECTION_...]\nPROP_... = value 1\nPROP_... = value 2\n\
             [SECTION_...]\nPROP_... = value 1\n",
        );
        assert_eq!(
            out.text,
            "[SECTION_0]\nPROP_0=value 1\nPROP_1=value 2\n\n[SECTION_1]\nPROP_0=value 1\n\n"
        );
    }

    #[test]
    fn explicit_indices_are_respected() {
        let out = flatten(
            "[SECTION_3]\nKEY=3\n[SECTION_...]\nKEY=4\n[OTHER_0]\nKEY_...=1\nKEY_...=2\nKEY_0=3\n",
        );
        assert!(out.text.contains("[SECTION_3]\nKEY=3"));
        assert!(out.text.contains("[SECTION_0]\nKEY=4"));
        assert!(out.text.contains("[OTHER_0]\nKEY_1=1\nKEY_2=2\nKEY_0=3"));
    }

    #[test]
    fn shared_section_values_apply_to_all() {
        let out = flatten("[SECTION_0]\nKEY = 0\n[SECTION_1]\nKEY = 1\n[SECTION_0, SECTION_1]\nSHARED = VALUE\n");
        assert!(out.text.contains("[SECTION_0]\nKEY=0\nSHARED=VALUE"));
        assert!(out.text.contains("[SECTION_1]\nKEY=1\nSHARED=VALUE"));
    }

    #[test]
    fn quotes_escapes_and_continuation() {
        let out = flatten(
            "[SECTION]\nKEY_0 = \"value, with; \\\"all\\\" [sorts] of=//symbols\"\n\
             KEY_1 = \\\"here, quotes do nothing\"\n\
             KEY_3 = and\\, this\\, is\\, a\\, single\\, value\n\
             [GRASS_FX]\nGRASS_MATERIALS = grass, grass_ext, \\\n  gras_brd_ext, grs-brd\n",
        );
        let k0 = out.text.lines().find(|l| l.starts_with("KEY_0=")).unwrap();
        assert!(k0.contains("value, with;"));
        assert!(k0.contains("of=//symbols"));
        assert!(k0.contains("\\\"all\\\""));
        assert!(out.text.contains("KEY_3=and, this, is, a, single, value\n"));
        assert!(out.text.contains("GRASS_MATERIALS=grass,grass_ext,gras_brd_ext,grs-brd"));
    }

    #[test]
    fn variables_and_subset_modes() {
        let out = flatten(
            "[DEFAULTS]\nPointInSpace = 12.3, 14.6, -25.2\n\
             [SECTION_0]\nPOINT = $PointInSpace\nCOORD_X = ${PointInSpace:1}\nCOORD_LAST = ${PointInSpace:-1}\n\
             NUMBER_OF_DIMENSIONS = ${PointInSpace:count}\nHAS_FOURTH = ${PointInSpace:4:exists}\n\
             COORDS_XY = ${PointInSpace::2}\nMISSING_1 = $NotDefined\nMISSING_2 = ${NotDefined}\n",
        );
        assert!(out.text.contains("POINT=12.3,14.6,-25.2"));
        assert!(out.text.contains("COORD_X=12.3"));
        assert!(out.text.contains("COORD_LAST=-25.2"));
        assert!(out.text.contains("NUMBER_OF_DIMENSIONS=3"));
        assert!(out.text.contains("HAS_FOURTH=0"));
        assert!(out.text.contains("COORDS_XY=12.3,14.6"));
        assert!(out.text.contains("MISSING_1=$NotDefined"));
        assert!(out.text.contains("MISSING_2=\n"));
        assert!(!out.text.contains("PointInSpace="));
    }

    #[test]
    fn active_zero_drops_section_content() {
        let out = flatten("[SHADER_REPLACEMENT_0]\nACTIVE = 0\nMATERIALS = body\nSHADER = ksPerPixel\n");
        assert!(out.text.contains("[SHADER_REPLACEMENT_0]\nACTIVE=0\n\n"));
        assert!(!out.text.contains("MATERIALS="));
    }

    #[test]
    fn lua_expressions_are_reported_not_executed() {
        let out = flatten("[TEST]\nSQUARE_ROOT_OF_TWO = $\" sqrt(2) \"\n");
        assert!(out.text.contains("$\" sqrt(2) \""));
        assert!(out.diagnostics.iter().any(|d| d.message.contains("Lua 表达式")));
    }
}
