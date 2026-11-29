use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pty_shell_roundtrip_and_resize() {
        let mut pane = Pane::new_with_shell(
            Rect::new(0, 0, 80, 24),
            &std::env::current_dir().unwrap(),
            if cfg!(windows) { Some("cmd.exe") } else { Some("/bin/sh") },
        )
        .expect("spawn native shell");
        pane.resize(Rect::new(0, 0, 60, 20)).expect("resize PTY");
        assert_eq!(pane.terminal.cols().unwrap(), 60);
        assert_eq!(pane.terminal.rows().unwrap(), 20);
        // Two fragments prevent mistaking the echoed command for its output.
        #[cfg(windows)]
        let command = b"echo TSPLIT_%COMPUTERNAME%_OK\r";
        #[cfg(not(windows))]
        let command = b"printf 'TSPLIT_%s_OK\\n' CHECK\r";
        #[cfg(windows)]
        let expected =
            format!("TSPLIT_{}_OK", std::env::var("COMPUTERNAME").expect("COMPUTERNAME"));
        #[cfg(not(windows))]
        let expected = "TSPLIT_CHECK_OK".to_string();
        pane.send(command).expect("write to native PTY");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let mut found = false;
        while std::time::Instant::now() < deadline {
            assert!(!pane.pump(), "shell exited before responding");
            let screen =
                pane.terminal.read_text_viewport((0, 0), (59, 19), false).unwrap_or_default();
            if screen.contains(&expected) {
                found = true;
                break;
            }
            thread::sleep(std::time::Duration::from_millis(30));
        }
        assert!(found, "native PTY did not render expected shell output");
    }
}

#[cfg(test)]
mod cwd_tests {
    use super::*;
    #[test]
    fn split_inherits_changed_shell_directory() {
        let root = std::env::current_dir().unwrap();
        let target = std::env::temp_dir();
        let dir = std::fs::canonicalize(&target).unwrap();
        let mut pane = Pane::new_with_shell(
            Rect::new(0, 0, 80, 24),
            &root,
            if cfg!(windows) { Some("cmd.exe") } else { Some("/bin/sh") },
        )
        .unwrap();
        #[cfg(windows)]
        let command = format!("cd /d \"{}\"\r", target.display());
        #[cfg(not(windows))]
        let command = format!("cd -- '{}'\r", dir.to_string_lossy().replace('\'', "'\\''"));
        pane.send(command.as_bytes()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let observed = loop {
            pane.pump();
            if let Some(path) = pane.cwd() {
                if std::fs::canonicalize(&path).ok().as_ref() == Some(&dir) {
                    break path;
                }
            }
            assert!(std::time::Instant::now() < deadline, "child shell cwd did not change");
            thread::sleep(std::time::Duration::from_millis(30));
        };
        let mut new_pane = Pane::new_with_shell(
            Rect::new(0, 0, 40, 24),
            &observed,
            if cfg!(windows) { Some("cmd.exe") } else { Some("/bin/sh") },
        )
        .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            new_pane.pump();
            if new_pane.cwd().and_then(|p| std::fs::canonicalize(p).ok()).as_ref() == Some(&dir) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "new pane did not inherit cwd");
            thread::sleep(std::time::Duration::from_millis(30));
        }
    }
}

#[cfg(all(test, windows))]
#[test]
fn powershell_default_and_cwd() {
    let shell = find_powershell().expect("PowerShell installed on Windows CI");
    let root = std::env::current_dir().unwrap();
    let target = std::env::temp_dir();
    let dir = std::fs::canonicalize(&target).unwrap();
    let mut pane = Pane::new_at(Rect::new(0, 0, 80, 24), &root).unwrap();
    assert!(
        shell.file_name().unwrap().to_string_lossy().to_lowercase().contains("pwsh")
            || shell.file_name().unwrap().to_string_lossy().to_lowercase().contains("powershell")
    );
    let path = target.to_string_lossy().replace('\'', "''");
    pane.send(format!("Set-Location -LiteralPath '{}'\r", path).as_bytes()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        pane.pump();
        if pane.cwd().and_then(|p| std::fs::canonicalize(p).ok()).as_ref() == Some(&dir) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "PowerShell cwd not observed");
        thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[cfg(test)]
#[test]
fn ghostty_scroll_and_selection_history() {
    let mut term = Terminal::new(40, 5, 100).unwrap();
    for i in 0..20 {
        term.write(format!("line {i:02}\r\n").as_bytes());
    }
    let bottom = term.scrollbar().unwrap();
    assert!(bottom.total > bottom.len);
    term.scroll_viewport_delta(-3);
    let top = term.scrollbar().unwrap();
    assert!(top.offset < bottom.offset);
    let text = term.read_text_screen((0, 0), (6, 0), false).unwrap();
    assert!(text.contains("line 00"));
    term.scroll_viewport_bottom();
    assert_eq!(term.scrollbar().unwrap().offset, bottom.offset);
}

#[cfg(test)]
#[test]
fn unicode_and_truecolor() {
    let mut term = Terminal::new(40, 5, 100).unwrap();
    term.write("中文🙂e\u{301}".as_bytes());
    let text = term.read_text_viewport((0, 0), (10, 0), false).unwrap();
    assert!(text.contains("中文🙂e\u{301}"));
    assert_eq!(term.screen_cell(0, 0).unwrap().0, CellWide::Wide);
    assert_eq!(term.screen_cell(1, 0).unwrap().0, CellWide::SpacerTail);
    term.write(b"\r\n\x1b[38;2;12;34;56mX\x1b[0m");
    let mut render = RenderState::new().unwrap();
    render.update(&term).unwrap();
    let mut rows = RowIterator::new().unwrap();
    let mut cells = RowCells::new().unwrap();
    let mut iter = render.populate_row_iterator(&mut rows).unwrap();
    assert!(iter.next());
    assert!(iter.next());
    let mut row = iter.populate_cells(&mut cells).unwrap();
    assert!(row.next());
    assert_eq!(
        row.basic_data().unwrap().style.fg_color,
        Some(CellColor::Rgb(ghostty::RgbColor { r: 12, g: 34, b: 56 }))
    );
}

#[cfg(all(test, unix))]
mod application_smoke {
    use super::*;
    use std::time::{Duration, Instant};
    fn wait_for(p: &mut Pane, needle: &str, timeout: u64) {
        let deadline = Instant::now() + Duration::from_secs(timeout);
        while Instant::now() < deadline {
            assert!(!p.pump(), "shell exited before {needle}");
            if p.terminal
                .read_text_viewport((0, 0), (99, 29), false)
                .unwrap_or_default()
                .contains(needle)
            {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!(
            "did not see {needle}; screen: {}",
            p.terminal.read_text_viewport((0, 0), (99, 29), false).unwrap_or_default()
        );
    }
    fn launch() -> Pane {
        let mut p = Pane::new_with_shell(
            Rect::new(0, 0, 100, 30),
            &std::env::current_dir().unwrap(),
            Some("/bin/sh"),
        )
        .unwrap();
        p.send(b"printf 'TSPLIT_%s_READY\\n' SHELL\r").unwrap();
        wait_for(&mut p, "TSPLIT_SHELL_READY", 15);
        p
    }
    #[test]
    #[ignore = "requires installed applications; CI runs explicitly"]
    fn interactive_vim() {
        let mut p = launch();
        p.send(b"vim -Nu NONE -n -i NONE -c 'set noswapfile' -c 'echo \"TSPLIT_\" . \"VIM_READY\"' ; printf 'TSPLIT_%s_EXIT\\n' VIM\r").unwrap();
        wait_for(&mut p, "TSPLIT_VIM_READY", 15);
        p.send(b"iTSPLIT_VIM_EDIT\x1b").unwrap();
        wait_for(&mut p, "TSPLIT_VIM_EDIT", 10);
        p.send(b":q!\r").unwrap();
        wait_for(&mut p, "TSPLIT_VIM_EXIT", 15);
    }
    #[test]
    #[ignore = "requires installed applications; CI runs explicitly"]
    fn interactive_htop() {
        let mut p = launch();
        p.send(b"TERM=xterm-256color htop ; printf 'TSPLIT_%s_EXIT\\n' HTOP\r").unwrap();
        wait_for(&mut p, "Tasks:", 15);
        p.send(b"q").unwrap();
        wait_for(&mut p, "TSPLIT_HTOP_EXIT", 15);
    }
    #[test]
    #[ignore = "requires installed applications; CI runs explicitly"]
    fn interactive_julia() {
        let mut p = launch();
        p.send(b"julia --startup-file=no --history-file=no --banner=no ; printf 'TSPLIT_%s_EXIT\\n' JULIA\r").unwrap();
        wait_for(&mut p, "julia>", 60);
        p.send(b"println(\"TSPLIT_\" * \"JULIA_OK\")\r").unwrap();
        wait_for(&mut p, "TSPLIT_JULIA_OK", 60);
        p.send(b"exit()\r").unwrap();
        wait_for(&mut p, "TSPLIT_JULIA_EXIT", 30);
    }
}

#[cfg(all(test, windows))]
#[test]
fn windows_owned_descendant_exits_on_pane_drop() {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("child.pid");
    let shell = find_powershell().expect("PowerShell available on Windows CI");
    let mut p =
        Pane::new_with_shell(Rect::new(0, 0, 100, 30), d.path(), Some(shell.to_str().unwrap()))
            .unwrap();
    let exe = shell.to_string_lossy().replace('\'', "''");
    let path = file.to_string_lossy().replace('\'', "''");
    p.send(format!("$p = Start-Process -NoNewWindow -PassThru -FilePath '{}' -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 300'; [IO.File]::WriteAllText('{}', [string]$p.Id)\r",exe,path).as_bytes()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let pid = loop {
        p.pump();
        if let Some(id) =
            std::fs::read_to_string(&file).ok().and_then(|s| s.trim().parse::<u32>().ok())
        {
            break id;
        }
        assert!(std::time::Instant::now() < deadline, "child process did not start");
        thread::sleep(std::time::Duration::from_millis(50));
    };
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    assert!(!handle.is_null(), "child handle");
    drop(p);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let exited = loop {
        let mut code = 0;
        let ok = unsafe { GetExitCodeProcess(handle, &mut code) } != 0;
        if ok && code != 259 {
            break true;
        }
        if std::time::Instant::now() >= deadline {
            break false;
        }
        thread::sleep(std::time::Duration::from_millis(50));
    };
    unsafe {
        CloseHandle(handle);
    }
    if !exited {
        crate::process::fallback_tree(pid);
    }
    assert!(exited, "owned child process survived pane drop");
}
