//! Process working-directory lookup extracted from Herdr (Apache-2.0).
#[cfg(not(windows))]
use std::path::PathBuf;
#[cfg(target_os = "linux")]
pub fn process_cwd(pid: u32) -> Option<PathBuf> {
    if pid == 0 {
        return None;
    }
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}
#[cfg(target_os = "macos")]
pub fn process_cwd(pid: u32) -> Option<PathBuf> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    if pid == 0 {
        return None;
    }

    let mut pathinfo: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;

    let ret = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            &mut pathinfo as *mut _ as *mut libc::c_void,
            size,
        )
    };

    if ret != size {
        return None;
    }

    // vip_path is [[c_char; 32]; 32] in libc (workaround for old Rust const generics).
    // Reinterpret as flat bytes (total MAXPATHLEN = 1024).
    let vip_path = unsafe {
        std::slice::from_raw_parts(
            pathinfo.pvi_cdir.vip_path.as_ptr() as *const u8,
            libc::MAXPATHLEN as usize,
        )
    };

    let nul = vip_path.iter().position(|&b| b == 0)?;
    if nul == 0 {
        return None;
    }
    Some(PathBuf::from(OsStr::from_bytes(&vip_path[..nul])))
}
#[cfg(windows)]
pub use windows::process_cwd;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn process_cwd(_: u32) -> Option<PathBuf> {
    None
}
#[cfg(windows)]
mod windows {
    use std::{
        ffi::c_void,
        mem::{size_of, MaybeUninit},
        path::PathBuf,
        ptr::null_mut,
    };
    #[cfg(target_pointer_width = "64")]
    use windows_sys::{
        Wdk::System::Threading::ProcessWow64Information, Win32::System::Kernel::STRING32,
    };
    use windows_sys::{
        Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation},
        Win32::{
            Foundation::{CloseHandle, HANDLE, NTSTATUS, STATUS_SUCCESS, UNICODE_STRING},
            System::{
                Diagnostics::Debug::ReadProcessMemory,
                Threading::{
                    OpenProcess, PROCESS_BASIC_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
                    PROCESS_VM_READ,
                },
            },
        },
    };
    struct ProcessHandle(HANDLE);
    impl ProcessHandle {
        fn open(pid: u32, access: u32) -> Option<Self> {
            if pid == 0 {
                return None;
            }
            let handle = unsafe { OpenProcess(access, 0, pid) };
            (!handle.is_null()).then_some(Self(handle))
        }
    }
    impl Drop for ProcessHandle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Peb {
        reserved1: [u8; 2],
        being_debugged: u8,
        reserved2: [u8; 1],
        reserved3: [*mut c_void; 2],
        ldr: *mut c_void,
        process_parameters: *mut RtlUserProcessParameters,
    }

    // Prefixes of the x86 PEB and RTL_USER_PROCESS_PARAMETERS through the fields
    // needed for cwd; remote pointers must stay 32-bit on a 64-bit reader.
    #[cfg(target_pointer_width = "64")]
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Peb32 {
        reserved: [u32; 4],
        process_parameters: u32,
    }

    #[cfg(target_pointer_width = "64")]
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ProcessCwdParameters32 {
        reserved: [u32; 9],
        current_directory: STRING32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CurDir {
        dos_path: UNICODE_STRING,
        handle: HANDLE,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RtlUserProcessParameters {
        maximum_length: u32,
        length: u32,
        flags: u32,
        debug_flags: u32,
        console_handle: HANDLE,
        console_flags: u32,
        standard_input: HANDLE,
        standard_output: HANDLE,
        standard_error: HANDLE,
        current_directory: CurDir,
        dll_path: UNICODE_STRING,
        image_path_name: UNICODE_STRING,
        command_line: UNICODE_STRING,
        environment: *mut c_void,
    }

    fn read_process_value<T: Copy>(process: HANDLE, address: *const c_void) -> Option<T> {
        if address.is_null() {
            return None;
        }

        let mut value = MaybeUninit::<T>::uninit();
        let mut bytes_read = 0;
        let ok = unsafe {
            ReadProcessMemory(
                process,
                address,
                value.as_mut_ptr().cast::<c_void>(),
                size_of::<T>(),
                &mut bytes_read,
            )
        } != 0;

        (ok && bytes_read == size_of::<T>()).then(|| unsafe { value.assume_init() })
    }

    fn read_unicode_string(process: HANDLE, unicode: UNICODE_STRING) -> Option<String> {
        if unicode.Buffer.is_null() || unicode.Length == 0 || !unicode.Length.is_multiple_of(2) {
            return None;
        }

        let char_len = usize::from(unicode.Length / 2);
        let mut buffer = vec![0_u16; char_len];
        let mut bytes_read = 0;
        let ok = unsafe {
            ReadProcessMemory(
                process,
                unicode.Buffer.cast::<c_void>(),
                buffer.as_mut_ptr().cast::<c_void>(),
                usize::from(unicode.Length),
                &mut bytes_read,
            )
        } != 0;

        if !ok || bytes_read != usize::from(unicode.Length) {
            return None;
        }

        String::from_utf16(&buffer).ok()
    }
    fn read_process_parameters(process: HANDLE) -> Option<RtlUserProcessParameters> {
        let mut basic_info = MaybeUninit::<PROCESS_BASIC_INFORMATION>::uninit();
        let status = unsafe {
            NtQueryInformationProcess(
                process,
                ProcessBasicInformation,
                basic_info.as_mut_ptr().cast::<c_void>(),
                size_of::<PROCESS_BASIC_INFORMATION>() as u32,
                null_mut(),
            )
        };
        if status != STATUS_SUCCESS as NTSTATUS {
            return None;
        }

        let basic_info = unsafe { basic_info.assume_init() };
        if basic_info.PebBaseAddress.is_null() {
            return None;
        }

        let peb = read_process_value::<Peb>(process, basic_info.PebBaseAddress.cast::<c_void>())?;
        if peb.process_parameters.is_null() {
            return None;
        }

        read_process_value::<RtlUserProcessParameters>(process, peb.process_parameters.cast())
    }
    fn process_cwd_descriptor(process: HANDLE) -> Option<UNICODE_STRING> {
        #[cfg(target_pointer_width = "64")]
        {
            let mut peb32_address = 0_usize;
            // SAFETY: the output is a writable ULONG_PTR with its exact buffer size.
            let status = unsafe {
                NtQueryInformationProcess(
                    process,
                    ProcessWow64Information,
                    (&mut peb32_address as *mut usize).cast(),
                    size_of::<usize>() as u32,
                    null_mut(),
                )
            };
            if status != STATUS_SUCCESS as NTSTATUS {
                return None;
            }
            if peb32_address != 0 {
                // WoW64's native PEB can report C:\Windows while the x86 shell uses
                // another directory. Read its own pointer-width layout instead.
                let peb = read_process_value::<Peb32>(process, peb32_address as *const c_void)?;
                let parameters = read_process_value::<ProcessCwdParameters32>(
                    process,
                    peb.process_parameters as usize as *const c_void,
                )?;
                let cwd = parameters.current_directory;
                return Some(UNICODE_STRING {
                    Length: cwd.Length,
                    MaximumLength: cwd.MaximumLength,
                    Buffer: cwd.Buffer as usize as *mut u16,
                });
            }
        }
        Some(read_process_parameters(process)?.current_directory.dos_path)
    }
    fn process_cwd_from_handle(process: HANDLE) -> Option<PathBuf> {
        read_unicode_string(process, process_cwd_descriptor(process)?)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }
    pub fn process_cwd(pid: u32) -> Option<PathBuf> {
        let process =
            ProcessHandle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ)?;
        process_cwd_from_handle(process.0)
    }
}

#[cfg(windows)]
mod report {
    use std::path::{Path, PathBuf};
    fn is_ignored_string_intro(byte: u8) -> bool {
        matches!(byte, b'P' | b'_' | b'^' | b'X')
    }
    #[derive(Debug, Default)]
    struct OscStreamCollector {
        state: OscStreamState,
        body: Vec<u8>,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    enum OscStreamState {
        #[default]
        Ground,
        Escape,
        Body,
        BodyEscape,
        IgnoringString,
        IgnoringStringEscape,
        Discarding,
        DiscardingEscape,
    }

    impl OscStreamCollector {
        const MAX_BODY_BYTES: usize = 4096;

        fn observe(&mut self, bytes: &[u8], mut receive: impl FnMut(&[u8])) {
            let mut cursor = 0;
            while cursor < bytes.len() {
                if matches!(self.state, OscStreamState::Ground | OscStreamState::IgnoringString) {
                    let Some(offset) = bytes[cursor..].iter().position(|&byte| byte == 0x1b) else {
                        break;
                    };
                    cursor += offset;
                }
                let byte = bytes[cursor];
                cursor += 1;
                match self.state {
                    OscStreamState::Ground => {
                        if byte == 0x1b {
                            self.state = OscStreamState::Escape;
                        }
                    }
                    OscStreamState::Escape => match byte {
                        b']' => {
                            self.body.clear();
                            self.state = OscStreamState::Body;
                        }
                        0x1b => self.state = OscStreamState::Escape,
                        byte if is_ignored_string_intro(byte) => {
                            self.state = OscStreamState::IgnoringString;
                        }
                        _ => self.state = OscStreamState::Ground,
                    },
                    OscStreamState::Body => match byte {
                        0x07 => self.finish(&mut receive),
                        0x1b => self.state = OscStreamState::BodyEscape,
                        _ => self.push(byte),
                    },
                    OscStreamState::BodyEscape => match byte {
                        b'\\' => self.finish(&mut receive),
                        0x07 => {
                            self.push(0x1b);
                            if matches!(self.state, OscStreamState::Body) {
                                self.finish(&mut receive);
                            } else {
                                self.state = OscStreamState::Ground;
                            }
                        }
                        0x1b => {
                            self.push(0x1b);
                            self.state = match self.state {
                                OscStreamState::Body => OscStreamState::BodyEscape,
                                OscStreamState::Discarding => OscStreamState::DiscardingEscape,
                                state => state,
                            };
                        }
                        _ => {
                            self.push(0x1b);
                            if matches!(self.state, OscStreamState::Body) {
                                self.push(byte);
                            }
                        }
                    },
                    OscStreamState::IgnoringString => {
                        if byte == 0x1b {
                            self.state = OscStreamState::IgnoringStringEscape;
                        }
                    }
                    OscStreamState::IgnoringStringEscape => {
                        if byte == b'\\' {
                            self.state = OscStreamState::Ground;
                        } else if byte != 0x1b {
                            self.state = OscStreamState::IgnoringString;
                        }
                    }
                    OscStreamState::Discarding => {
                        if byte == 0x07 {
                            self.state = OscStreamState::Ground;
                        } else if byte == 0x1b {
                            self.state = OscStreamState::DiscardingEscape;
                        }
                    }
                    OscStreamState::DiscardingEscape => {
                        if byte == b'\\' {
                            self.state = OscStreamState::Ground;
                        } else if byte != 0x1b {
                            self.state = OscStreamState::Discarding;
                        }
                    }
                }
            }
        }

        fn push(&mut self, byte: u8) {
            self.body.push(byte);
            if self.body.len() > Self::MAX_BODY_BYTES {
                self.body.clear();
                self.state = OscStreamState::Discarding;
            } else {
                self.state = OscStreamState::Body;
            }
        }

        fn finish(&mut self, receive: &mut impl FnMut(&[u8])) {
            receive(&self.body);
            self.body.clear();
            self.state = OscStreamState::Ground;
        }
    }
    #[derive(Default)]
    pub struct CwdReport {
        collector: OscStreamCollector,
        latest: Option<PathBuf>,
    }
    impl CwdReport {
        pub fn observe(&mut self, bytes: &[u8]) {
            let latest = &mut self.latest;
            self.collector.observe(bytes, |body| {
                if let Some(value) = body.strip_prefix(b"9;9;") {
                    if let Ok(s) = std::str::from_utf8(value) {
                        let p = PathBuf::from(s.trim_matches('"'));
                        if p.is_absolute() && p.is_dir() {
                            *latest = Some(p)
                        }
                    }
                }
            });
        }
        pub fn latest(&self) -> Option<&Path> {
            self.latest.as_deref()
        }
    }
    #[cfg(test)]
    #[test]
    fn fragmented_cwd_report() {
        let path = std::env::current_dir().unwrap();
        let bytes = format!("\x1b]9;9;{}\x1b\\", path.display());
        let mut report = CwdReport::default();
        for b in bytes.as_bytes() {
            report.observe(&[*b]);
        }
        assert_eq!(report.latest(), Some(path.as_path()));
    }
}
#[cfg(windows)]
pub use report::CwdReport;
