//! Process ownership: Unix PTY sessions, Windows kill-on-close Job Objects.
#[cfg(unix)]
pub fn cleanup_session(pid: u32) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    let sid = pid as libc::pid_t;
    // portable-pty creates a new session with setsid before exec.
    if unsafe { libc::getsid(0) } == sid {
        return;
    }
    fn members(sid: libc::pid_t) -> Vec<libc::pid_t> {
        #[cfg(target_os = "linux")]
        let pids: Vec<libc::pid_t> = std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect();
        #[cfg(target_os = "macos")]
        let pids: Vec<libc::pid_t> = {
            let count =
                unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) }.max(0) as usize + 256;
            let mut ids = vec![0; count];
            let n = unsafe {
                libc::proc_listallpids(
                    ids.as_mut_ptr().cast(),
                    (count * std::mem::size_of::<libc::pid_t>()) as i32,
                )
            }
            .max(0) as usize;
            ids.truncate(n.min(count));
            ids
        };
        pids.into_iter().filter(|p| *p > 0 && unsafe { libc::getsid(*p) } == sid).collect()
    }
    let pids = members(sid);
    if pids.is_empty() {
        return;
    }
    for p in pids {
        unsafe {
            libc::kill(p, libc::SIGHUP);
            libc::kill(p, libc::SIGCONT);
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(40));
    for p in members(sid) {
        unsafe {
            libc::kill(p, libc::SIGKILL);
        }
    }
}
#[cfg(windows)]
pub struct Job(usize);
#[cfg(windows)]
impl Job {
    pub fn attach(child: &dyn portable_pty::Child) -> Option<Self> {
        use windows_sys::Win32::{Foundation::CloseHandle, System::JobObjects::*};
        let process = child.as_raw_handle()?;
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            ) == 0
                || AssignProcessToJobObject(job, process.cast()) == 0
            {
                CloseHandle(job);
                return None;
            }
            Some(Self(job as usize))
        }
    }
}
#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0 as _);
        }
    }
}
#[cfg(windows)]
pub fn fallback_tree(pid: u32) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("taskkill.exe")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(0x08000000)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}
