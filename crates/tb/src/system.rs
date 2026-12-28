use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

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
        let share = compressed_share().unwrap_or(1.0);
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
                    rss_kb: phys_footprint_kb(pid)
                        .map_or(rss_kb, |footprint| held_kb(rss_kb, footprint, share)),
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

const FREE_KEPT_FOR: Duration = Duration::from_secs(60);

#[derive(Clone, Copy)]
struct FreeReading {
    percent: u8,
    at: Instant,
}

fn newest_reading(
    fresh: Option<u8>,
    before: Option<FreeReading>,
    now: Instant,
) -> Option<FreeReading> {
    let is_young = |reading: &FreeReading| now.duration_since(reading.at) <= FREE_KEPT_FOR;
    let fresh = fresh.map(|percent| FreeReading { percent, at: now });
    fresh.or(before.filter(is_young))
}

impl MemoryProbe for MacMemory {
    fn free_percent(&self) -> u8 {
        static LAST_GOOD: Mutex<Option<FreeReading>> = Mutex::new(None);
        let fresh = read_free_percent();
        let Ok(mut last_good) = LAST_GOOD.lock() else {
            return fresh.unwrap_or(0);
        };
        *last_good = newest_reading(fresh, *last_good, Instant::now());
        last_good.map_or(0, |reading| reading.percent)
    }
}

fn read_free_percent() -> Option<u8> {
    static TOTAL_BYTES: OnceLock<u64> = OnceLock::new();
    if TOTAL_BYTES.get().is_none() {
        let total_bytes = command_text("/usr/sbin/sysctl", &["-n", "hw.memsize"])?;
        let _ = TOTAL_BYTES.set(total_bytes.trim().parse().ok()?);
    }
    free_percent_from_vm_stat(&command_text("/usr/bin/vm_stat", &[])?, *TOTAL_BYTES.get()?)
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

fn held_kb(resident_kb: u64, footprint_kb: u64, compressed_share: f64) -> u64 {
    let in_ram = footprint_kb.min(resident_kb);
    in_ram + ((footprint_kb - in_ram) as f64 * compressed_share) as u64
}

#[cfg(target_os = "macos")]
#[allow(deprecated)]
fn compressed_share() -> Option<f64> {
    static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
    let host = *HOST.get_or_init(|| unsafe { libc::mach_host_self() });
    let mut found = std::mem::MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = libc::HOST_VM_INFO64_COUNT;
    let status = unsafe {
        libc::host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            found.as_mut_ptr() as libc::host_info64_t,
            &mut count,
        )
    };
    if status != libc::KERN_SUCCESS {
        return None;
    }
    let pages = unsafe { found.assume_init() };
    let full_size = pages.total_uncompressed_pages_in_compressor;
    (full_size > 0).then(|| (f64::from(pages.compressor_page_count) / full_size as f64).min(1.0))
}

#[cfg(not(target_os = "macos"))]
fn compressed_share() -> Option<f64> {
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

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    const NO_MORE_FILES: &str = "TB_TEST_NO_MORE_FILES";

    #[test]
    fn compressed_memory_counts_at_the_size_it_takes_in_ram() {
        assert_eq!(held_kb(750_000, 1_750_000, 0.25), 1_000_000);
        assert_eq!(held_kb(300_000, 200_000, 0.25), 200_000);
        assert_eq!(held_kb(750_000, 1_750_000, 1.0), 1_750_000);
    }

    #[test]
    fn the_compressed_share_is_the_one_vm_stat_shows() {
        let vm_stat = command_text("/usr/bin/vm_stat", &[]).unwrap();
        let pages = |label: &str| -> f64 {
            let line = vm_stat.lines().find(|line| line.starts_with(label));
            let count = line.unwrap().rsplit(' ').next().unwrap();
            count.trim_end_matches('.').parse().unwrap()
        };
        let stored = pages("Pages stored in compressor");
        let Some(share) = compressed_share() else {
            assert_eq!(stored, 0.0);
            return;
        };
        let shown = pages("Pages occupied by compressor") / stored;
        assert!((share - shown).abs() < 0.05, "{share}, vm_stat {shown}");
    }

    #[test]
    fn a_kept_free_ram_value_is_gone_after_a_minute() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let percent = |reading: Option<FreeReading>| reading.map(|reading| reading.percent);
        let first = newest_reading(Some(40), None, start);
        let kept = newest_reading(None, first, after(60));
        assert_eq!(percent(kept), Some(40));
        assert_eq!(percent(newest_reading(None, kept, after(61))), None);
        assert_eq!(percent(newest_reading(Some(7), kept, after(61))), Some(7));
    }

    #[test]
    fn free_ram_keeps_its_last_value_when_no_file_can_be_opened() {
        if std::env::var_os(NO_MORE_FILES).is_none() {
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--nocapture"])
                .arg("system::tests::free_ram_keeps_its_last_value_when_no_file_can_be_opened")
                .env(NO_MORE_FILES, "1")
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(text.contains("1 passed"), "{text}");
            return;
        }
        let before = MacMemory.free_percent();
        assert_ne!(before, 0);
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        unsafe {
            assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit), 0);
            limit.rlim_cur = 0;
            assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &limit), 0);
        }
        assert_eq!(command_text("/usr/bin/vm_stat", &[]), None);
        assert_eq!(MacMemory.free_percent(), before);
    }
}
