use crate::ghostty::{self,Terminal,RenderState,RowIterator,RowCells,CellWide,CellColor};
use portable_pty::{native_pty_system,CommandBuilder,MasterPty,Child,PtySize};
use ratatui::{Frame,layout::Rect,style::{Color,Style,Modifier}};
use std::{path::{Path,PathBuf},io::{Read,Write},sync::{Arc,Mutex,mpsc::{self,Receiver}},thread};
type Result<T> = std::result::Result<T,Box<dyn std::error::Error>>;
pub struct Pane {
 master:Box<dyn MasterPty+Send>,child:Box<dyn Child+Send+Sync>,
 writer:Arc<Mutex<Box<dyn Write+Send>>>,rx:Receiver<Vec<u8>>,
 pub terminal:Terminal, render:RenderState, size:(u16,u16),
 #[cfg(windows)] cwd_report:crate::cwd::CwdReport,
}
impl Pane{
 pub fn new(area:Rect)->Result<Self>{Self::new_at(area,&std::env::current_dir()?)}
 pub fn new_at(area:Rect,cwd:&Path)->Result<Self>{Self::new_with_shell(area,cwd,None)}
 pub fn new_with_shell(area:Rect,cwd:&Path,shell:Option<&str>)->Result<Self>{
 let (w,h)=(area.width.max(1),area.height.max(1));
 let pair=native_pty_system().openpty(PtySize{rows:h,cols:w,pixel_width:0,pixel_height:0}).map_err(|e|e.to_string())?;
 let mut cmd=shell.map(CommandBuilder::new).unwrap_or_else(default_shell);cmd.env("TERM",ghostty::TERM);cmd.env("COLORTERM","truecolor");cmd.cwd(cwd);
 #[cfg(windows)] configure_windows_shell(&mut cmd);
 let mut terminal=Terminal::new(w,h,10000)?;let render=RenderState::new()?;
 let mut reader=pair.master.try_clone_reader().map_err(|e|e.to_string())?;
 let writer=Arc::new(Mutex::new(pair.master.take_writer().map_err(|e|e.to_string())?));
 let callback=writer.clone();terminal.set_write_pty_callback(move |b|{if let Ok(mut w)=callback.lock(){let _=w.write_all(b);}})?;
 let child=pair.slave.spawn_command(cmd).map_err(|e|e.to_string())?;drop(pair.slave);
 let (tx,rx)=mpsc::sync_channel(64);
 thread::spawn(move||{let mut buf=[0;8192];loop{match reader.read(&mut buf){Ok(0)=>break,Ok(n)=>if tx.send(buf[..n].to_vec()).is_err(){break},Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,Err(_)=>break}}});
 Ok(Self{master:pair.master,child,writer,rx,terminal,render,size:(w,h),#[cfg(windows)] cwd_report:Default::default()})
 }
 pub fn cwd(&self)->Option<PathBuf>{
 #[cfg(windows)] if let Some(p)=self.cwd_report.latest().filter(|p|p.is_dir()){return Some(p.to_path_buf())}
 self.child.process_id().and_then(crate::cwd::process_cwd).filter(|p|p.is_absolute()&&p.is_dir())}
 pub fn send(&self,b:&[u8])->Result<()>{let mut w=self.writer.lock().map_err(|_|"PTY lock poisoned")?;w.write_all(b)?;w.flush()?;Ok(())}
 pub fn pump(&mut self)->bool{for _ in 0..64{match self.rx.try_recv(){Ok(b)=>{#[cfg(windows)] self.cwd_report.observe(&b);self.terminal.write(&b);},Err(_)=>break}}self.child.try_wait().ok().flatten().is_some()}
 pub fn resize(&mut self,a:Rect)->Result<()>{let(w,h)=(a.width.max(1),a.height.max(1));if self.size!=(w,h){self.terminal.resize(w,h,0,0)?;self.master.resize(PtySize{rows:h,cols:w,pixel_width:0,pixel_height:0}).map_err(|e|e.to_string())?;self.size=(w,h)}Ok(())}
 pub fn draw(&mut self,f:&mut Frame,a:Rect,focus:bool)->Result<()>{
 if a.width==0||a.height==0{return Ok(())}
 self.render.update(&self.terminal)?;
 let cursor=self.render.cursor()?;
 let mut rows=RowIterator::new()?;let mut cells=RowCells::new()?;let mut iter=self.render.populate_row_iterator(&mut rows)?;let mut y=0;
 while y<a.height && iter.next(){let mut row=iter.populate_cells(&mut cells)?;let mut x=0;
 while x<a.width && row.next(){
 let data=row.basic_data()?;if !matches!(data.wide,CellWide::SpacerTail|CellWide::SpacerHead){
 let mut symbol=row.grapheme_text()?;if symbol.is_empty()||data.style.invisible{symbol=" ".into()}
 let mut st=Style::default().fg(color(data.style.fg_color)).bg(color(data.style.bg_color.or(row.content_bg_color()?)));
 for (on,m) in [(data.style.bold,Modifier::BOLD),(data.style.italic,Modifier::ITALIC),(data.style.faint,Modifier::DIM),(data.style.inverse,Modifier::REVERSED),(data.style.underlined,Modifier::UNDERLINED),(data.style.strikethrough,Modifier::CROSSED_OUT),(data.style.blink,Modifier::SLOW_BLINK)]{if on{st=st.add_modifier(m)}}
 if let Some(c)=f.buffer_mut().cell_mut((a.x+x,a.y+y)){c.set_symbol(&symbol).set_style(st);}
 }x+=1;
 }y+=1;
 }
 if focus&&cursor.visible{if let Some(c)=cursor.viewport{if c.x<a.width&&c.y<a.height{f.set_cursor_position((a.x+c.x,a.y+c.y));}}}
 Ok(())
 }
}
fn color(c:Option<CellColor>)->Color{match c{Some(CellColor::Palette(i))=>Color::Indexed(i),Some(CellColor::Rgb(c))=>Color::Rgb(c.r,c.g,c.b),None=>Color::Reset}}
impl Drop for Pane{fn drop(&mut self){let _=self.child.kill();let _=self.child.wait();}}

#[cfg(windows)]
const WINDOWS_POWERSHELL_SHELL_INTEGRATION_COMMAND: &str = r"if ($null -eq $global:__TsplitOriginalPrompt) { $global:__TsplitOriginalPrompt = $function:prompt; function global:prompt { $out = @(& $global:__TsplitOriginalPrompt) -join ' '; $loc = $ExecutionContext.SessionState.Path.CurrentLocation; if ($loc.Provider.Name -eq 'FileSystem') { try { [Environment]::CurrentDirectory = $loc.ProviderPath } catch {}; $esc = [string][char]27; $out += $esc + ']9;9;' + $loc.ProviderPath + $esc + '\' }; $out } }";
#[cfg(windows)]
fn configure_windows_shell(cmd:&mut CommandBuilder){
 let name=cmd.get_argv().first().map(|p|p.to_string_lossy().rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase()).unwrap_or_default();
 if matches!(name.as_str(),"pwsh"|"pwsh.exe"|"powershell"|"powershell.exe"){
 cmd.args(["-NoExit","-Command",WINDOWS_POWERSHELL_SHELL_INTEGRATION_COMMAND]);
 } else if name.is_empty()||matches!(name.as_str(),"cmd"|"cmd.exe"){
 // CMD expands $P to the current drive/path and $E to ESC at every prompt.
 cmd.env("PROMPT","$E]9;9;$P$E\\$P$G");
 }
}
fn default_shell()->CommandBuilder {
 #[cfg(windows)]
 {
    if let Some(path)=find_powershell(){return CommandBuilder::new(path)}
    CommandBuilder::new_default_prog()
 }
 #[cfg(not(windows))]
 {CommandBuilder::new(unix_shell())}
}
#[cfg(windows)]
fn find_powershell()->Option<PathBuf>{
 let dirs:Vec<_>=std::env::var_os("PATH").map(|p|std::env::split_paths(&p).collect()).unwrap_or_default();
 for name in ["pwsh.exe","powershell.exe"]{
    for dir in &dirs{let p=dir.join(name);if p.is_file(){return Some(p)}}
    let fallback=if name=="pwsh.exe"{std::env::var_os("ProgramFiles").map(|p|PathBuf::from(p).join("PowerShell/7/pwsh.exe"))}else{std::env::var_os("SystemRoot").map(|p|PathBuf::from(p).join("System32/WindowsPowerShell/v1.0/powershell.exe"))};
    if let Some(p)=fallback.filter(|p|p.is_file()){return Some(p)}
 }
 None
}
#[cfg(unix)]
fn unix_shell()->std::ffi::OsString{
 use std::os::unix::ffi::OsStrExt;
 if let Some(s)=std::env::var_os("SHELL").filter(|s|!s.is_empty()){return s}
 let mut pwd=std::mem::MaybeUninit::<libc::passwd>::uninit();
 let mut buf=vec![0u8;65536];let mut result=std::ptr::null_mut();
 let rc=unsafe{libc::getpwuid_r(libc::getuid(),pwd.as_mut_ptr(),buf.as_mut_ptr().cast(),buf.len(),&mut result)};
 if rc==0&&!result.is_null(){let p=unsafe{pwd.assume_init()};if !p.pw_shell.is_null(){let s=unsafe{std::ffi::CStr::from_ptr(p.pw_shell)};if !s.to_bytes().is_empty(){return std::ffi::OsStr::from_bytes(s.to_bytes()).to_os_string()}}}
 "/bin/sh".into()
}

#[cfg(test)]
mod tests {
 use super::*;
 #[test]
 fn pty_shell_roundtrip_and_resize() {
    let mut pane=Pane::new_with_shell(Rect::new(0,0,80,24),&std::env::current_dir().unwrap(),if cfg!(windows){Some("cmd.exe")}else{Some("/bin/sh")}).expect("spawn native shell");
    pane.resize(Rect::new(0,0,60,20)).expect("resize PTY");
    assert_eq!(pane.terminal.cols().unwrap(),60);
    assert_eq!(pane.terminal.rows().unwrap(),20);
    // Two fragments prevent mistaking the echoed command for its output.
    #[cfg(windows)]
    let command=b"echo TSPLIT_%COMPUTERNAME%_OK\r";
    #[cfg(not(windows))]
    let command=b"printf 'TSPLIT_%s_OK\\n' CHECK\r";
    #[cfg(windows)]
    let expected=format!("TSPLIT_{}_OK",std::env::var("COMPUTERNAME").expect("COMPUTERNAME"));
    #[cfg(not(windows))]
    let expected="TSPLIT_CHECK_OK".to_string();
    pane.send(command).expect("write to native PTY");
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(15);
    let mut found=false;
    while std::time::Instant::now()<deadline {
       assert!(!pane.pump(),"shell exited before responding");
       let screen=pane.terminal.read_text_viewport((0,0),(59,19),false).unwrap_or_default();
       if screen.contains(&expected){found=true;break}
       thread::sleep(std::time::Duration::from_millis(30));
    }
    assert!(found,"native PTY did not render expected shell output");
 }
}

#[cfg(test)]
mod cwd_tests{
 use super::*;
 #[test]
 fn split_inherits_changed_shell_directory(){
 let root=std::env::current_dir().unwrap();
 let target=std::env::temp_dir();
 let dir=std::fs::canonicalize(&target).unwrap();
 let mut pane=Pane::new_with_shell(Rect::new(0,0,80,24),&root,if cfg!(windows){Some("cmd.exe")}else{Some("/bin/sh")}).unwrap();
 #[cfg(windows)]
 let command=format!("cd /d \"{}\"\r",target.display());
 #[cfg(not(windows))]
 let command=format!("cd -- '{}'\r",dir.to_string_lossy().replace('\'', "'\\''"));
 pane.send(command.as_bytes()).unwrap();
 let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
 let observed=loop{
 pane.pump();
 if let Some(path)=pane.cwd(){if std::fs::canonicalize(&path).ok().as_ref()==Some(&dir){break path}}
 assert!(std::time::Instant::now()<deadline,"child shell cwd did not change");
 thread::sleep(std::time::Duration::from_millis(30));
 };
 let mut new_pane=Pane::new_with_shell(Rect::new(0,0,40,24),&observed,if cfg!(windows){Some("cmd.exe")}else{Some("/bin/sh")}).unwrap();
 let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
 loop{
 new_pane.pump();
 if new_pane.cwd().and_then(|p|std::fs::canonicalize(p).ok()).as_ref()==Some(&dir){break}
 assert!(std::time::Instant::now()<deadline,"new pane did not inherit cwd");
 thread::sleep(std::time::Duration::from_millis(30));
 }
 }
}

#[cfg(all(test,windows))]
#[test]
fn powershell_default_and_cwd(){
 let shell=find_powershell().expect("PowerShell installed on Windows CI");
 let root=std::env::current_dir().unwrap();
 let target=std::env::temp_dir();
 let dir=std::fs::canonicalize(&target).unwrap();
 let mut pane=Pane::new_at(Rect::new(0,0,80,24),&root).unwrap();
 assert!(shell.file_name().unwrap().to_string_lossy().to_lowercase().contains("pwsh")||shell.file_name().unwrap().to_string_lossy().to_lowercase().contains("powershell"));
 let path=target.to_string_lossy().replace('\'', "''");
 pane.send(format!("Set-Location -LiteralPath '{}'\r",path).as_bytes()).unwrap();
 let deadline=std::time::Instant::now()+std::time::Duration::from_secs(20);
 loop{pane.pump();if pane.cwd().and_then(|p|std::fs::canonicalize(p).ok()).as_ref()==Some(&dir){break}
 assert!(std::time::Instant::now()<deadline,"PowerShell cwd not observed");
 thread::sleep(std::time::Duration::from_millis(50));}
}
