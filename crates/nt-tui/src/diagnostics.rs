use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub const DIAGNOSTIC_CAPACITY: usize = 256;

static NEXT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticSeverity {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticComponent {
    Application,
    Cli,
    Terminal,
    Tui,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticEvent {
    StartupFailed,
    ArgumentsInvalid,
    TerminalUnavailable,
    TerminalSetupFailed,
    EventReadFailed,
    RenderFailed,
    TerminalCleanupFailed,
    Panic,
    ConfigurationFailed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiagnosticRecord {
    pub sequence: u64,
    pub severity: DiagnosticSeverity,
    pub component: DiagnosticComponent,
    pub event: DiagnosticEvent,
    pub occurrences: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiagnosticFinalError {
    pub primary_component: DiagnosticComponent,
    pub primary_event: DiagnosticEvent,
    pub cleanup: Option<(DiagnosticComponent, DiagnosticEvent)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagnosticSnapshot {
    pub records: Vec<DiagnosticRecord>,
    pub dropped_count: u64,
    pub final_error: Option<DiagnosticFinalError>,
}

#[derive(Clone, Debug, Default)]
pub struct DiagnosticStore {
    state: Arc<Mutex<DiagnosticState>>,
}

#[derive(Debug, Default)]
struct DiagnosticState {
    records: VecDeque<DiagnosticRecord>,
    dropped_count: u64,
    final_error: Option<DiagnosticFinalError>,
}

impl DiagnosticStore {
    pub fn record(
        &self,
        severity: DiagnosticSeverity,
        component: DiagnosticComponent,
        event: DiagnosticEvent,
    ) {
        let mut state = self.lock();
        if let Some(last) = state.records.back_mut()
            && last.severity == severity
            && last.component == component
            && last.event == event
        {
            last.occurrences = last.occurrences.saturating_add(1);
            return;
        }

        let record = DiagnosticRecord {
            sequence: next_sequence(),
            severity,
            component,
            event,
            occurrences: 1,
        };
        if state.records.len() == DIAGNOSTIC_CAPACITY {
            state.records.pop_front();
            state.dropped_count = state.dropped_count.saturating_add(1);
        }
        state.records.push_back(record);
    }

    pub fn record_final_error(&self, error: DiagnosticFinalError) {
        self.lock().final_error = Some(error);
    }

    pub fn snapshot(&self) -> DiagnosticSnapshot {
        let state = self.lock();
        DiagnosticSnapshot {
            records: state.records.iter().copied().collect(),
            dropped_count: state.dropped_count,
            final_error: state.final_error,
        }
    }

    fn lock(&self) -> MutexGuard<'_, DiagnosticState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum DiagnosticFilter {
    #[default]
    All,
    Info,
    Warn,
    Error,
}

impl DiagnosticFilter {
    pub(crate) const ALL: [Self; 4] = [Self::All, Self::Info, Self::Warn, Self::Error];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::All => "Tất cả",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }

    pub(crate) const fn next(self, forward: bool) -> Self {
        let index = match self {
            Self::All => 0,
            Self::Info => 1,
            Self::Warn => 2,
            Self::Error => 3,
        };
        let next = if forward {
            (index + 1) % Self::ALL.len()
        } else {
            (index + Self::ALL.len() - 1) % Self::ALL.len()
        };
        Self::ALL[next]
    }

    pub(crate) const fn matches(self, severity: DiagnosticSeverity) -> bool {
        match self {
            Self::All => true,
            Self::Info => matches!(
                severity,
                DiagnosticSeverity::Trace | DiagnosticSeverity::Debug | DiagnosticSeverity::Info
            ),
            Self::Warn => matches!(severity, DiagnosticSeverity::Warn),
            Self::Error => matches!(severity, DiagnosticSeverity::Error),
        }
    }
}

pub(crate) const fn diagnostic_severity_label(severity: DiagnosticSeverity) -> &'static str {
    match severity {
        DiagnosticSeverity::Trace => "TRACE",
        DiagnosticSeverity::Debug => "DEBUG",
        DiagnosticSeverity::Info => "INFO",
        DiagnosticSeverity::Warn => "WARN",
        DiagnosticSeverity::Error => "ERROR",
    }
}

pub(crate) const fn diagnostic_component_label(component: DiagnosticComponent) -> &'static str {
    match component {
        DiagnosticComponent::Application => "application",
        DiagnosticComponent::Cli => "cli",
        DiagnosticComponent::Terminal => "terminal",
        DiagnosticComponent::Tui => "tui",
    }
}

pub(crate) const fn diagnostic_event_info(event: DiagnosticEvent) -> (&'static str, &'static str) {
    match event {
        DiagnosticEvent::StartupFailed => (
            "app.startup_failed",
            "Không thể khởi động tiến trình ứng dụng.",
        ),
        DiagnosticEvent::ArgumentsInvalid => {
            ("cli.arguments_invalid", "Tham số dòng lệnh không hợp lệ.")
        }
        DiagnosticEvent::TerminalUnavailable => (
            "tui.terminal_unavailable",
            "Host terminal không sẵn sàng cho chế độ tương tác.",
        ),
        DiagnosticEvent::TerminalSetupFailed => (
            "tui.terminal_setup_failed",
            "Không thể thiết lập raw mode / alternate screen.",
        ),
        DiagnosticEvent::EventReadFailed => (
            "tui.event_read_failed",
            "Đọc sự kiện từ terminal không thành công.",
        ),
        DiagnosticEvent::RenderFailed => ("tui.render_failed", "Vẽ khung hình giao diện thất bại."),
        DiagnosticEvent::TerminalCleanupFailed => (
            "tui.terminal_cleanup_failed",
            "Không thể khôi phục trạng thái terminal hoàn toàn.",
        ),
        DiagnosticEvent::Panic => (
            "app.panic",
            "Phát hiện lỗi nội bộ ngoài dự kiến; đã cô lập.",
        ),
        DiagnosticEvent::ConfigurationFailed => (
            "tui.config_failed",
            "Không đọc hoặc lưu được cấu hình giao diện cục bộ (giữ mặc định).",
        ),
    }
}

pub(crate) fn count_attention_records(snapshot: &DiagnosticSnapshot) -> usize {
    snapshot
        .records
        .iter()
        .filter(|record| {
            matches!(
                record.severity,
                DiagnosticSeverity::Warn | DiagnosticSeverity::Error
            )
        })
        .count()
}

/// Scrubs credentials, bearer tokens, URL userinfo, and secret key-value patterns before display.
pub(crate) fn redact_diagnostic_text(raw: &str) -> String {
    let mut sanitized = redact_url_userinfo(raw);
    for prefix in [
        "sk-ant-",
        "sk-proj-",
        "sk-",
        "ghp_",
        "gho_",
        "github_pat_",
        "AIza",
        "xoxb-",
        "xoxp-",
    ] {
        sanitized = redact_prefixed_token(&sanitized, prefix);
    }
    sanitized = redact_auth_schemes(&sanitized);
    for key in [
        "authorization",
        "x-api-key",
        "api-key",
        "api_key",
        "apikey",
        "token",
        "secret",
        "password",
        "passwd",
    ] {
        sanitized = redact_key_value_secret(&sanitized, key);
    }
    sanitized
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

fn redact_url_userinfo(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(scheme_pos) = rest.find("://") {
        let authority_start = scheme_pos + 3;
        output.push_str(&rest[..authority_start]);
        let after_scheme = &rest[authority_start..];
        let authority_end = after_scheme
            .find(|ch: char| ch.is_whitespace() || matches!(ch, '/' | '?' | '#' | '"' | '\''))
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        if let Some(at_pos) = authority.rfind('@') {
            output.push_str("***@");
            output.push_str(&authority[at_pos + 1..]);
        } else {
            output.push_str(authority);
        }
        rest = &after_scheme[authority_end..];
    }
    output.push_str(rest);
    output
}

fn redact_auth_schemes(input: &str) -> String {
    let mut result = input.to_owned();
    for scheme in ["bearer", "basic"] {
        let lower = result.to_ascii_lowercase();
        let mut next = String::with_capacity(result.len());
        let mut index = 0;
        while index < result.len() {
            let Some(rel) = lower[index..].find(scheme) else {
                next.push_str(&result[index..]);
                break;
            };
            let pos = index + rel;
            let prev_ok = result[..pos]
                .chars()
                .next_back()
                .is_none_or(|ch| !ch.is_ascii_alphanumeric() && ch != '_');
            let after_scheme = pos + scheme.len();
            let ws_len = result[after_scheme..]
                .find(|ch: char| !ch.is_ascii_whitespace())
                .unwrap_or(result.len() - after_scheme);
            if prev_ok && ws_len > 0 {
                next.push_str(&result[index..after_scheme]);
                next.push(' ');
                let token_start = after_scheme + ws_len;
                let tail = &result[token_start..];
                let token_end = tail
                    .find(|ch: char| ch.is_whitespace() || matches!(ch, '"' | '\'' | ',' | ';'))
                    .unwrap_or(tail.len());
                next.push_str("[REDACTED]");
                index = token_start + token_end;
            } else {
                next.push_str(&result[index..after_scheme]);
                index = after_scheme;
            }
        }
        result = next;
    }
    result
}

fn redact_prefixed_token(input: &str, prefix: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(prefix) {
        let before = &rest[..pos];
        let after = &rest[pos..];
        let prev_ok = before
            .chars()
            .next_back()
            .is_none_or(|ch| !ch.is_ascii_alphanumeric() && ch != '_');
        if prev_ok {
            let token_end = after
                .find(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '-' | '_' | '.'))
                .unwrap_or(after.len());
            if token_end > prefix.len() + 2 {
                output.push_str(before);
                output.push_str("[REDACTED]");
                rest = &after[token_end..];
                continue;
            }
        }
        output.push_str(&rest[..pos + prefix.len()]);
        rest = &rest[pos + prefix.len()..];
    }
    output.push_str(rest);
    output
}

fn redact_key_value_secret(input: &str, key: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut output = String::with_capacity(input.len());
    let mut index = 0;
    while index < input.len() {
        let Some(rel) = lower[index..].find(key) else {
            output.push_str(&input[index..]);
            break;
        };
        let pos = index + rel;
        let prev_ok = input[..pos]
            .chars()
            .next_back()
            .is_none_or(|ch| !ch.is_ascii_alphanumeric() && ch != '_');
        let after_key = pos + key.len();
        let sep_len = if input[after_key..].starts_with('=') {
            1
        } else if input[after_key..].starts_with(": ") {
            2
        } else if input[after_key..].starts_with(':') {
            1
        } else {
            0
        };
        if prev_ok && sep_len > 0 {
            output.push_str(&input[index..after_key + sep_len]);
            let tail = &input[after_key + sep_len..];
            let value_end = tail
                .find(|ch: char| ch.is_whitespace() || matches!(ch, '&' | ',' | ';'))
                .unwrap_or(tail.len());
            output.push_str("[REDACTED]");
            index = after_key + sep_len + value_end;
        } else {
            output.push_str(&input[index..after_key]);
            index = after_key;
        }
    }
    output
}

fn next_sequence() -> u64 {
    loop {
        let current = NEXT_SEQUENCE.load(Ordering::Relaxed);
        let next = current.saturating_add(1);
        if NEXT_SEQUENCE
            .compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            return current;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DIAGNOSTIC_CAPACITY, DiagnosticComponent, DiagnosticEvent, DiagnosticFinalError,
        DiagnosticSeverity, DiagnosticStore,
    };

    #[test]
    fn coalesces_repeated_safe_events_without_storing_messages() {
        let store = DiagnosticStore::default();
        store.record(
            DiagnosticSeverity::Warn,
            DiagnosticComponent::Tui,
            DiagnosticEvent::RenderFailed,
        );
        store.record(
            DiagnosticSeverity::Warn,
            DiagnosticComponent::Tui,
            DiagnosticEvent::RenderFailed,
        );

        let snapshot = store.snapshot();
        assert_eq!(snapshot.records.len(), 1);
        assert_eq!(snapshot.records[0].occurrences, 2);
        assert_eq!(snapshot.dropped_count, 0);
    }

    #[test]
    fn bounds_burst_and_counts_dropped_old_records() {
        let store = DiagnosticStore::default();
        for index in 0..(DIAGNOSTIC_CAPACITY + 44) {
            let event = if index % 2 == 0 {
                DiagnosticEvent::RenderFailed
            } else {
                DiagnosticEvent::EventReadFailed
            };
            store.record(DiagnosticSeverity::Warn, DiagnosticComponent::Tui, event);
        }

        let snapshot = store.snapshot();
        assert_eq!(snapshot.records.len(), DIAGNOSTIC_CAPACITY);
        assert_eq!(snapshot.dropped_count, 44);
        assert!(
            snapshot
                .records
                .windows(2)
                .all(|pair| { pair[0].sequence < pair[1].sequence })
        );
    }

    #[test]
    fn final_error_survives_ring_overflow_as_typed_codes() {
        let store = DiagnosticStore::default();
        let final_error = DiagnosticFinalError {
            primary_component: DiagnosticComponent::Terminal,
            primary_event: DiagnosticEvent::RenderFailed,
            cleanup: Some((
                DiagnosticComponent::Terminal,
                DiagnosticEvent::TerminalCleanupFailed,
            )),
        };
        store.record_final_error(final_error);
        for index in 0..(DIAGNOSTIC_CAPACITY + 1) {
            let event = if index % 2 == 0 {
                DiagnosticEvent::Panic
            } else {
                DiagnosticEvent::StartupFailed
            };
            store.record(
                DiagnosticSeverity::Error,
                DiagnosticComponent::Application,
                event,
            );
        }

        assert_eq!(store.snapshot().final_error, Some(final_error));
    }

    #[test]
    fn redacts_secrets_urls_and_headers_while_preserving_unicode_context() {
        let raw = "Authorization: Bearer super-secret-jwt-999 https://alice:pass123@example.com/v1 api_key=sk-ant-abc12345678 BEARER  topsecret99 x-api-key: secret-abc Authorization: CustomSecret123 lỗi kết nối";
        let scrubbed = super::redact_diagnostic_text(raw);
        assert!(!scrubbed.contains("super-secret-jwt-999"));
        assert!(!scrubbed.contains("alice:pass123"));
        assert!(!scrubbed.contains("sk-ant-abc12345678"));
        assert!(!scrubbed.contains("topsecret99"));
        assert!(!scrubbed.contains("secret-abc"));
        assert!(!scrubbed.contains("CustomSecret123"));
        assert!(scrubbed.contains("[REDACTED]"));
        assert!(scrubbed.contains("https://***@example.com/v1"));
        assert!(scrubbed.contains("lỗi kết nối"));
    }
}
