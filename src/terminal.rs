use crate::ghostty::{self,Terminal,RenderState,RowIterator,RowCells,CellWide,CellColor};
use portable_pty::{native_pty_system,CommandBuilder,MasterPty,Child,PtySize};
use ratatui::{Frame,layout::Rect,style::{Color,Style,Modifier}};
use std::{io::{Read,Write},sync::{Arc,Mutex,mpsc::{self,Receiver}},thread};
type Result<T> = std::result::Result<T,Box<dyn std::error::Error>>;
pub struct Pane {
 master:Box<dyn MasterPty+Send>,child:Box<dyn Child+Send+Sync>,
 writer:Arc<Mutex<Box<dyn Write+Send>>>,rx:Receiver<Vec<u8>>,
 pub terminal:Terminal, render:RenderState, size:(u16,u16),
}
impl Pane{
 pub fn new(area:Rect)->Result<Self>{
 let (w,h)=(area.width.max(1),area.height.max(1));
 let pair=native_pty_system().openpty(PtySize{rows:h,cols:w,pixel_width:0,pixel_height:0}).map_err(|e|e.to_string())?;
 let mut cmd=CommandBuilder::new(std::env::var("SHELL").unwrap_or("/bin/sh".into()));cmd.env("TERM",ghostty::TERM);cmd.env("COLORTERM","truecolor");cmd.cwd(std::env::current_dir()?);
 let mut terminal=Terminal::new(w,h,10000)?;let render=RenderState::new()?;
 let mut reader=pair.master.try_clone_reader().map_err(|e|e.to_string())?;
 let writer=Arc::new(Mutex::new(pair.master.take_writer().map_err(|e|e.to_string())?));
 let callback=writer.clone();terminal.set_write_pty_callback(move |b|{if let Ok(mut w)=callback.lock(){let _=w.write_all(b);}})?;
 let child=pair.slave.spawn_command(cmd).map_err(|e|e.to_string())?;drop(pair.slave);
 let (tx,rx)=mpsc::sync_channel(64);
 thread::spawn(move||{let mut buf=[0;8192];loop{match reader.read(&mut buf){Ok(0)=>break,Ok(n)=>if tx.send(buf[..n].to_vec()).is_err(){break},Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,Err(_)=>break}}});
 Ok(Self{master:pair.master,child,writer,rx,terminal,render,size:(w,h)})
 }
 pub fn send(&self,b:&[u8])->Result<()>{let mut w=self.writer.lock().map_err(|_|"PTY lock poisoned")?;w.write_all(b)?;w.flush()?;Ok(())}
 pub fn pump(&mut self)->bool{for _ in 0..64{match self.rx.try_recv(){Ok(b)=>self.terminal.write(&b),Err(_)=>break}}self.child.try_wait().ok().flatten().is_some()}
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
