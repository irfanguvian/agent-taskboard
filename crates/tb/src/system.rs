use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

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
    fn local_offset(&self) -> i64 {
        0
    }
}

pub trait WakeProbe: Send + Sync {
    fn is_fully_awake(&self) -> bool;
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
                let pid = fields.next()?.parse().ok()?;
                let ppid = fields.next()?.parse().ok()?;
                let rss_kb: u64 = fields.next()?.parse().ok()?;
                Some(ProcessRow {
                    pid,
                    ppid,
                    rss_kb: phys_footprint_kb(pid).unwrap_or(rss_kb),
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

    fn local_offset(&self) -> i64 {
        local_offset_at(self.now())
    }
}

fn local_offset_at(moment: i64) -> i64 {
    let seconds = moment as libc::time_t;
    let mut parts = std::mem::MaybeUninit::<libc::tm>::zeroed();
    if unsafe { libc::localtime_r(&seconds, parts.as_mut_ptr()) }.is_null() {
        return 0;
    }
    unsafe { parts.assume_init() }.tm_gmtoff
}

pub struct AlwaysAwake;

impl WakeProbe for AlwaysAwake {
    fn is_fully_awake(&self) -> bool {
        true
    }
}

pub struct MacWake;

#[cfg(target_os = "macos")]
const CAN_RUN_AND_SHOW: u32 = 0b11;

#[cfg(target_os = "macos")]
fn system_capabilities() -> Option<u32> {
    let library = c"/System/Library/Frameworks/IOKit.framework/IOKit";
    let name = c"IOPMConnectionGetSystemCapabilities";
    let found = unsafe {
        let library = libc::dlopen(library.as_ptr(), libc::RTLD_LAZY);
        if library.is_null() {
            return None;
        }
        libc::dlsym(library, name.as_ptr())
    };
    if found.is_null() {
        return None;
    }
    let ask = unsafe { std::mem::transmute::<*mut libc::c_void, extern "C" fn() -> u32>(found) };
    Some(ask())
}

impl WakeProbe for MacWake {
    #[cfg(target_os = "macos")]
    fn is_fully_awake(&self) -> bool {
        system_capabilities().is_some_and(|found| found & CAN_RUN_AND_SHOW == CAN_RUN_AND_SHOW)
    }

    #[cfg(not(target_os = "macos"))]
    fn is_fully_awake(&self) -> bool {
        true
    }
}

pub struct MacMemory;

impl MemoryProbe for MacMemory {
    fn free_percent(&self) -> u8 {
        static TOTAL_BYTES: OnceLock<Option<u64>> = OnceLock::new();
        let total_bytes = *TOTAL_BYTES.get_or_init(|| {
            command_text("/usr/sbin/sysctl", &["-n", "hw.memsize"])
                .and_then(|text| text.trim().parse::<u64>().ok())
        });
        let vm_stat = command_text("/usr/bin/vm_stat", &[]);
        match (vm_stat, total_bytes) {
            (Some(vm_stat), Some(total_bytes)) => {
                free_percent_from_vm_stat(&vm_stat, total_bytes).unwrap_or(0)
            }
            _ => 0,
        }
    }
}

fn command_text(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn free_percent_from_vm_stat(vm_stat: &str, total_bytes: u64) -> Option<u8> {
    let page_size: u64 = vm_stat
        .split_once("page size of ")?
        .1
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let pages = |label: &str| -> Option<u64> {
        vm_stat.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            (name.trim() == label)
                .then(|| value.trim().trim_end_matches('.').parse().ok())
                .flatten()
        })
    };
    let app = pages("Anonymous pages")?.saturating_sub(pages("Pages purgeable")?);
    let used_pages = app + pages("Pages wired down")? + pages("Pages occupied by compressor")?;
    if page_size == 0 {
        return None;
    }
    let total_pages = total_bytes / page_size;
    if total_pages == 0 {
        return None;
    }
    Some((total_pages.saturating_sub(used_pages) * 100 / total_pages) as u8)
}

#[cfg(target_os = "macos")]
pub fn phys_footprint_kb(pid: u32) -> Option<u64> {
    let pid = libc::c_int::try_from(pid).ok()?;
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    let status = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V2,
            usage.as_mut_ptr() as *mut libc::rusage_info_t,
        )
    };
    if status != 0 {
        return None;
    }
    Some(unsafe { usage.assume_init() }.ri_phys_footprint / 1024)
}

#[cfg(not(target_os = "macos"))]
pub fn phys_footprint_kb(_pid: u32) -> Option<u64> {
    None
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
