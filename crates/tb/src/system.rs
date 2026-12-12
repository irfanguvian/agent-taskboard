use std::path::Path;
use std::process::{Command, Stdio};

pub trait MemoryProbe: Send + Sync {
    fn free_percent(&self) -> u8;
}

pub trait Lavish: Send + Sync {
    fn export(&self, page: &Path, dest: &Path) -> anyhow::Result<()>;
    fn end(&self, page: &Path) -> anyhow::Result<()>;
}

pub trait Notifier: Send + Sync {
    fn notify(&self, title: &str, body: &str);
}

pub trait Clock: Send + Sync {
    fn now(&self) -> i64;
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessRow {
    pub pid: u32,
    pub ppid: u32,
    pub rss_kb: u64,
    pub elapsed_secs: Option<i64>,
    pub command: String,
}

pub trait ProcessTable: Send + Sync {
    fn rows(&self) -> anyhow::Result<Vec<ProcessRow>>;
}

pub struct PsTable;

impl ProcessTable for PsTable {
    fn rows(&self) -> anyhow::Result<Vec<ProcessRow>> {
        let output = Command::new("ps")
            .args(["-A", "-ww", "-o", "pid=,ppid=,rss=,etime=,command="])
            .output()?;
        if !output.status.success() {
            anyhow::bail!("ps failed");
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                Some(ProcessRow {
                    pid: fields.next()?.parse().ok()?,
                    ppid: fields.next()?.parse().ok()?,
                    rss_kb: fields.next()?.parse().ok()?,
                    elapsed_secs: parse_elapsed(fields.next()?),
                    command: fields.collect::<Vec<_>>().join(" "),
                })
            })
            .collect())
    }
}

pub fn parse_elapsed(text: &str) -> Option<i64> {
    let (days, clock) = match text.split_once('-') {
        Some((days, clock)) => (days.parse::<i64>().ok()?, clock),
        None => (0, text),
    };
    let mut seconds = 0;
    for part in clock.split(':') {
        seconds = seconds * 60 + part.parse::<i64>().ok()?;
    }
    Some(days * 86_400 + seconds)
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0)
    }
}

pub struct MacMemory;

impl MemoryProbe for MacMemory {
    fn free_percent(&self) -> u8 {
        Command::new("/usr/sbin/sysctl")
            .args(["-n", "kern.memorystatus_level"])
            .output()
            .ok()
            .and_then(|output| {
                String::from_utf8_lossy(&output.stdout)
                    .trim()
                    .parse::<u8>()
                    .ok()
            })
            .unwrap_or(0)
    }
}

const LAVISH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

pub struct LavishCli;

impl LavishCli {
    fn run(args: &[&str]) -> anyhow::Result<()> {
        let mut child = Command::new("npx")
            .args(["-y", "lavish-axi"])
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let deadline = std::time::Instant::now() + LAVISH_TIMEOUT;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                anyhow::bail!(
                    "lavish-axi {} timed out after {} s",
                    args.first().unwrap_or(&""),
                    LAVISH_TIMEOUT.as_secs()
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        if !status.success() {
            anyhow::bail!("lavish-axi {} failed", args.first().unwrap_or(&""));
        }
        Ok(())
    }
}

impl Lavish for LavishCli {
    fn export(&self, page: &Path, dest: &Path) -> anyhow::Result<()> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Self::run(&[
            "export",
            &page.to_string_lossy(),
            "--out",
            &dest.to_string_lossy(),
        ])
    }

    fn end(&self, page: &Path) -> anyhow::Result<()> {
        Self::run(&["end", &page.to_string_lossy()])
    }
}

pub struct MacNotifier;

fn applescript_text(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

fn run_and_reap(program: &str, args: &[&str]) {
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

impl Notifier for MacNotifier {
    fn notify(&self, title: &str, body: &str) {
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            applescript_text(body),
            applescript_text(title)
        );
        run_and_reap("osascript", &["-e", &script]);
        run_and_reap("afplay", &["/System/Library/Sounds/Glass.aiff"]);
    }
}
