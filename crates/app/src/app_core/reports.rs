//! Error reports and exports (P06): Help › Export Protocol Trace… and Export Log…, written where
//! the save dialog says; an error notice with Report… for each error the reports port lists;
//! Send and Open GitHub issue from the error report dialog; Check for Updates; the console's
//! Clear.
//!
//! A report leaves the computer only through the user's Send, and an issue only through the
//! user's Open GitHub issue, which carries the error and its ID, never project data.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::ReportReason;
use openspindle_ports::host::{FileFilter, HostError, ReportDetails};

/// How long an error's notice shows: long enough to reach its Report….
const REPORT_NOTICE: Duration = Duration::from_secs(10);
/// OpenSpindle's new issue page and releases.
const NEW_ISSUE_URL: &str = "https://github.com/openspindle/openspindle/issues/new";
const RELEASES_URL: &str = "https://github.com/openspindle/openspindle/releases";
/// An issue's text travels in its URL: the stack is cut short, the Error ID finds the rest.
const STACK_LINES: usize = 12;

/// What Help exports to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Export {
    ProtocolTrace,
    Log,
}

/// Background work of this area, for its result.
pub(super) enum ReportOp {
    /// An export written to the file of this name.
    Exported(Export, String),
    /// A report sent.
    Sent,
    /// An issue page opened.
    IssueOpened,
    /// The releases page opened.
    ReleasesOpened,
}

impl Core {
    pub(super) fn help(&mut self, cmd: HelpCmd) {
        match cmd {
            HelpCmd::ExportProtocolTrace(None) => self.ask_file(FilePurpose::Export(Export::ProtocolTrace)),
            HelpCmd::ExportLog(None) => self.ask_file(FilePurpose::Export(Export::Log)),
            HelpCmd::ExportProtocolTrace(Some(path)) => self.export_now(Export::ProtocolTrace, path),
            HelpCmd::ExportLog(Some(path)) => self.export_now(Export::Log, path),
            HelpCmd::CheckForUpdates => {
                let task = self.new_task("Check for Updates");
                self.open_url(task, RELEASES_URL.to_owned(), ReportOp::ReleasesOpened);
            }
        }
    }

    pub(super) fn report(&mut self, cmd: ReportCmd) {
        match cmd {
            ReportCmd::Send(id) => self.send_report(id),
            ReportCmd::OpenIssue(id) => match self.services.reports.details(id) {
                Some(details) => {
                    let task = self.new_task("Open GitHub issue");
                    self.open_url(task, issue_url(&details), ReportOp::IssueOpened);
                }
                None => self.refuse_with(ReportReason::NoLongerListed),
            },
        }
    }

    /// Clears the console's view: it shows only lines that come after this.
    pub(super) fn clear_console(&mut self) {
        if let Some(last) = self.state.machine.console.back() {
            self.state.job.console_cleared = Some(last.sequence);
        }
    }

    fn export_now(&mut self, export: Export, path: PathBuf) {
        let task = self.new_task(export.label());
        self.export_to(export, path, task);
    }

    /// Writes `export` to `path`, which the save dialog chose: the protocol trace as it is now,
    /// or the whole log.
    pub(super) fn export_to(&mut self, export: Export, path: PathBuf, task: TaskId) {
        let name =
            path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let trace = match export {
            Export::ProtocolTrace => Some(self.services.machine.protocol_trace()),
            Export::Log => None,
        };
        let reports = self.services.reports.clone();
        let files = self.services.files.clone();
        let inbox = self.inbox.clone();
        let task_handle = self.spawn(async move {
            let bytes = match trace {
                Some(entries) => Ok(Arc::from(format_trace(&entries).into_bytes())),
                None => reports.log_bytes(None).await,
            };
            let result = match bytes {
                Ok(bytes) => files.write(path, bytes).await,
                Err(error) => Err(error),
            };
            let result = result.map_err(|error| error.to_string());
            let op = ReportOp::Exported(export, name);
            inbox.post(Event::Done(Box::new(move |core| core.report_done(task, op, result)))).await;
        });
        self.io_tasks.push(task_handle);
    }

    fn send_report(&mut self, id: String) {
        let task = self.new_task("Send report");
        self.state.reports.sending = Some(id.clone());
        let reports = self.services.reports.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = reports.send(id).await.map_err(|error| error.to_string());
            let op = ReportOp::Sent;
            inbox.post(Event::Done(Box::new(move |core| core.report_done(task, op, result)))).await;
        });
    }

    /// Opens `url` in the browser through the root's dialogs.
    fn open_url(&mut self, task: TaskId, url: String, op: ReportOp) {
        let dialogs = self.services.dialogs.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = dialogs.open_url(url).await.map_err(|error: HostError| error.to_string());
            inbox.post(Event::Done(Box::new(move |core| core.report_done(task, op, result)))).await;
        });
    }

    fn report_done(&mut self, task: TaskId, op: ReportOp, result: Result<(), String>) {
        let status = match &result {
            Ok(()) => TaskStatus::Succeeded,
            Err(error) => TaskStatus::Failed(error.clone().into()),
        };
        self.finish_task(task, status);
        match (op, result) {
            (ReportOp::Exported(_, name), Ok(())) => {
                self.notice(NoticeLevel::Success, ProjectReason::Saved { name: Some(name) })
            }
            (ReportOp::Exported(export, _), Err(error)) => {
                self.notice(NoticeLevel::Error, export.failed(error))
            }
            (ReportOp::Sent, result) => {
                self.state.reports.sending = None;
                if let Err(error) = result {
                    self.notice(NoticeLevel::Error, ReportReason::NotSent { error });
                }
            }
            (ReportOp::IssueOpened, Err(error)) => {
                self.notice(NoticeLevel::Error, ReportReason::IssueNotOpened { error })
            }
            (ReportOp::ReleasesOpened, Err(error)) => {
                self.notice(NoticeLevel::Error, ReportReason::ReleasesNotOpened { error })
            }
            (ReportOp::IssueOpened | ReportOp::ReleasesOpened, Ok(())) => {}
        }
    }
}

/// The error reports this run, as the reports port lists them.
pub(super) struct ReportFeed {
    listed: watch::Receiver<Arc<[ReportSummary]>>,
}

impl ReportFeed {
    pub(super) fn new(services: &Services) -> Self {
        Self { listed: services.reports.reports() }
    }
}

impl Area for ReportFeed {
    /// Takes in the reports the port lists now, with a notice for each new one: "Error", its
    /// message and Report…. The same error again replaces its notice.
    fn follow(&mut self, cx: &mut Cx) -> bool {
        if !self.listed.has_changed().unwrap_or(false) {
            return false;
        }
        let listed = self.listed.borrow_and_update().clone();
        let before = std::mem::replace(&mut cx.state.reports.reports, listed.clone());
        for report in listed.iter().filter(|report| before.iter().all(|old| old.id != report.id)) {
            let title = report.title.clone();
            cx.state.notices.retain(|notice| {
                let is_report = matches!(
                    notice.action,
                    Some(Command::Shell(ShellCmd::OpenDialog(Dialog::ErrorReport(_))))
                );
                !(is_report && notice.description.as_ref() == Some(&Reason::Text(title.clone())))
            });
            let open = Command::Shell(ShellCmd::OpenDialog(Dialog::ErrorReport(report.id.clone())));
            cx.notice_with(NoticeLevel::Error, "Error", |notice| {
                notice.description = Some(title.into());
                notice.action = Some(open);
                notice.action_label = Some("Report…".into());
                notice.expires_after = Some(REPORT_NOTICE);
            });
        }
        true
    }
}

impl Export {
    /// The menu item's words, for its task and the save dialog's title.
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::ProtocolTrace => "Export Protocol Trace",
            Self::Log => "Export Log",
        }
    }

    /// What a failed export's notice starts with.
    fn failed(self, error: String) -> ReportReason {
        match self {
            Self::ProtocolTrace => ReportReason::TraceNotExported { error },
            Self::Log => ReportReason::LogNotExported { error },
        }
    }

    /// The file name the save dialog suggests, stamped with the time in UTC
    /// ("openspindle-protocol-2026-10-17-14-03-12.txt").
    pub(super) fn file_name(self) -> String {
        let stamp = utc_stamp(unix_ms());
        match self {
            Self::ProtocolTrace => format!("openspindle-protocol-{stamp}.txt"),
            Self::Log => format!("openspindle-{stamp}.log"),
        }
    }

    pub(super) fn filter(self) -> FileFilter {
        match self {
            Self::ProtocolTrace => FileFilter::new("Protocol trace", &["txt"]),
            Self::Log => FileFilter::new("Log", &["log"]),
        }
    }
}

/// One line per entry: its time in UTC, its direction's mark and its text, with control
/// characters escaped.
fn format_trace(entries: &[openspindle_ports::TraceEntry]) -> String {
    let mut text = String::new();
    for entry in entries {
        let quoted = serde_json::to_string(&entry.text).unwrap_or_default();
        let escaped = quoted.get(1..quoted.len().saturating_sub(1)).unwrap_or("");
        let (date, seconds) = utc_date(entry.at);
        let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
        let ms = entry.at % 1000;
        text.push_str(&format!(
            "{date}T{h:02}:{m:02}:{s:02}.{ms:03}Z {} {escaped}\n",
            entry.direction.mark()
        ));
    }
    if text.is_empty() {
        text.push('\n');
    }
    text
}

/// A new GitHub issue about a report, filled in with what the app knows of it: its message, the start of its stack, its Error ID and the app's version.
fn issue_url(details: &ReportDetails) -> String {
    let trace = match details.context.is_empty() {
        true => details.message.clone(),
        false => details.context.lines().take(STACK_LINES).collect::<Vec<_>>().join("\n"),
    };
    let body = [
        "### What happened",
        "",
        "<!-- What were you doing when the error appeared? -->",
        "",
        "### Error",
        "",
        "```",
        &trace,
        "```",
        "",
        &format!("- Error ID: `{}`", details.summary.id),
        &format!(
            "- OpenSpindle {}, {} {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
        "",
        "<!-- Please attach the log: Download log in the error dialog, or Help › Export Log. -->",
    ]
    .join("\n");
    let title: String = details.message.chars().take(120).collect();
    format!("{NEW_ISSUE_URL}?title={}&body={}", encoded(&title), encoded(&body))
}

/// `text` for a URL's query (`application/x-www-form-urlencoded`, as `URLSearchParams` writes it).
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(char::from(byte)),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The date and time of `millis` (since the Unix epoch) in UTC, "2026-10-17-14-03-12".
fn utc_stamp(millis: u64) -> String {
    let (date, seconds) = utc_date(millis);
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    format!("{date}-{h:02}-{m:02}-{s:02}")
}

/// The calendar date of `millis` in UTC ("2026-10-17"), and the seconds into that day.
fn utc_date(millis: u64) -> (String, u64) {
    let seconds = millis / 1000;
    let days = (seconds / 86_400) as i64;
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (format!("{year:04}-{month:02}-{day:02}"), seconds % 86_400)
}
