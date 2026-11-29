#![allow(dead_code)]
use ghostty_vt as ghostty;
mod layout;
mod input;
mod config;
mod terminal;
mod cwd;
use std::{collections::HashMap,io,time::Duration};
use crossterm::{execute,event::{self,Event,KeyCode,KeyEventKind,MouseEventKind,MouseButton,EnableMouseCapture,DisableMouseCapture,EnableBracketedPaste,DisableBracketedPaste},terminal::{enable_raw_mode,disable_raw_mode,EnterAlternateScreen,LeaveAlternateScreen}};
use ratatui::{Terminal,backend::CrosstermBackend,layout::{Rect,Direction},widgets::{Block,Borders,Clear,Paragraph},style::{Color,Style}};
use layout::{TileLayout,NavDirection,PaneId};
use config::{Keys,Action,SplitCwd};
use terminal::Pane;
type Result<T>=std::result::Result<T,Box<dyn std::error::Error>>;
struct Restore;
impl Drop for Restore{fn drop(&mut self){let _=execute!(io::stdout(),DisableMouseCapture,DisableBracketedPaste,LeaveAlternateScreen,crossterm::cursor::Show);let _=disable_raw_mode();}}
fn inner(a:Rect)->Rect{Rect::new(a.x.saturating_add(1),a.y.saturating_add(1),a.width.saturating_sub(2),a.height.saturating_sub(2))}
fn contains(a:Rect,x:u16,y:u16)->bool{x>=a.x&&y>=a.y&&x<a.right()&&y<a.bottom()}
struct Menu{x:u16,y:u16,selected:usize}
impl Menu{
 fn rect(&self,a:Rect)->Rect{let w=34.min(a.width);let h=5.min(a.height);Rect::new(self.x.min(a.right().saturating_sub(w)),self.y.min(a.bottom().saturating_sub(h)),w,h)}
}
fn split(layout:&mut TileLayout,panes:&mut HashMap<PaneId,Pane>,area:Rect,d:Direction,mode:SplitCwd,startup:&std::path::Path,shell:Option<&str>)->Result<()>{
 let focused=layout.focused();
 if let Some((rs,index))=layout.panes_after_split(area,focused,d,0.5){
 if rs.iter().all(|r|r.rect.width>=6&&r.rect.height>=4){
 let cwd=match mode{SplitCwd::Current=>panes[&focused].cwd().unwrap_or_else(||startup.to_path_buf()),SplitCwd::Startup=>startup.to_path_buf()};
 let pane=Pane::new_with_shell(inner(rs[index].rect),&cwd,shell)?;
 if let Some(id)=layout.split_pane(focused,d,0.5){panes.insert(id,pane);layout.focus_pane(id);}
 }}
 Ok(())
}
fn main()->Result<()>{
 let keys=Keys::load()?;let startup=std::env::current_dir()?;enable_raw_mode()?;let _restore=Restore;
 execute!(io::stdout(),EnterAlternateScreen,EnableBracketedPaste,EnableMouseCapture)?;
 let mut ui=Terminal::new(CrosstermBackend::new(io::stdout()))?;
 let (mut layout,id)=TileLayout::new();let s=ui.size()?;
 let mut panes=HashMap::from([(id,Pane::new_with_shell(inner(Rect::new(0,0,s.width,s.height)),&startup,keys.shell.as_deref())?)]);
 let mut prefix=false;let mut menu:Option<Menu>=None;
 loop{
 let s=ui.size()?;let area=Rect::new(0,0,s.width,s.height);
 let dead:Vec<_>=panes.iter_mut().filter_map(|(id,p)|p.pump().then_some(*id)).collect();
 for id in dead{if panes.len()==1{return Ok(())}layout.close_pane(id);panes.remove(&id);menu=None;}
 let rects=layout.panes(area);for p in &rects{panes.get_mut(&p.id).unwrap().resize(inner(p.rect))?;}
 let mut err=None;
 ui.draw(|f|{
 for p in &rects{if p.rect.width==0||p.rect.height==0{continue}
 f.render_widget(Block::default().borders(Borders::ALL).border_style(if p.is_focused{Color::Green}else{Color::DarkGray}),p.rect);
 if let Err(e)=panes.get_mut(&p.id).unwrap().draw(f,inner(p.rect),p.is_focused&&menu.is_none()){err=Some(e)}
 }
 if let Some(m)=&menu{
 let a=m.rect(area);f.render_widget(Clear,a);f.render_widget(Block::default().title(" Split ").borders(Borders::ALL),a);
 let b=inner(a);for (i,(label,action)) in [("Split Right",Action::Right),("Split Down",Action::Down),("Close Pane",Action::Close)].into_iter().enumerate(){
 if i>=b.height as usize{break}
 let style=if m.selected==i{Style::default().fg(Color::Black).bg(Color::White)}else{Style::default()};
 f.render_widget(Paragraph::new(format!("{label}  {}",keys.label(action))).style(style),Rect::new(b.x,b.y+i as u16,b.width,1));
 }}
 })?;if let Some(e)=err{return Err(e)}
 if !event::poll(Duration::from_millis(30))?{continue}
 let ev=event::read()?;
 if let Some(m)=menu.as_mut(){
 let mut chosen=None;let mut close=false;
 match ev{
 Event::Key(k) if k.kind!=KeyEventKind::Release=>match k.code{
 KeyCode::Up=>m.selected=(m.selected+2)%3,
 KeyCode::Down|KeyCode::Tab=>m.selected=(m.selected+1)%3,
 KeyCode::Enter=>chosen=Some(m.selected),KeyCode::Esc=>close=true,_=>{}
 },
 Event::Mouse(e) if matches!(e.kind,MouseEventKind::Down(_))=>{
 let a=inner(m.rect(area));if contains(a,e.column,e.row)&&e.kind==MouseEventKind::Down(MouseButton::Left){chosen=Some((e.row-a.y) as usize)}else{close=true}
 },_=>{}
 }
 if let Some(i)=chosen{menu=None;match i{0|1=>split(&mut layout,&mut panes,area,if i==0{Direction::Horizontal}else{Direction::Vertical},keys.split_cwd,&startup,keys.shell.as_deref())?,2=>{if panes.len()==1{return Ok(())}let focused=layout.focused();layout.close_pane(focused);panes.remove(&focused);},_=>{}}}
 else if close{menu=None}
 continue
 }
 match ev{
 Event::Mouse(e) if e.kind==MouseEventKind::Down(MouseButton::Right)=>{
 if let Some(p)=rects.iter().find(|p|contains(p.rect,e.column,e.row)){layout.focus_pane(p.id);menu=Some(Menu{x:e.column,y:e.row,selected:0});prefix=false;}
 }
 Event::Mouse(e) if e.kind==MouseEventKind::Down(MouseButton::Left)=>{
 if let Some(p)=rects.iter().find(|p|contains(p.rect,e.column,e.row)){layout.focus_pane(p.id);}
 }
 Event::Key(k) if k.kind!=KeyEventKind::Release=>{
 let focused=layout.focused();if !prefix&&keys.is_prefix(k){prefix=true;continue}
 let action=keys.action(prefix,k);let was_prefix=std::mem::take(&mut prefix);
 if let Some(a)=action{match a{
 Action::Right|Action::Down=>split(&mut layout,&mut panes,area,if a==Action::Right{Direction::Horizontal}else{Direction::Vertical},keys.split_cwd,&startup,keys.shell.as_deref())?,
 Action::Menu=>{if let Some(p)=rects.iter().find(|p|p.id==focused){menu=Some(Menu{x:p.rect.x+1,y:p.rect.y+1,selected:0});}}
 Action::Close=>{if panes.len()==1{return Ok(())}layout.close_pane(focused);panes.remove(&focused);}
 Action::FocusLeft|Action::FocusRight|Action::FocusUp|Action::FocusDown=>{let d=match a{Action::FocusLeft=>NavDirection::Left,Action::FocusRight=>NavDirection::Right,Action::FocusUp=>NavDirection::Up,_=>NavDirection::Down};if let Some(p)=rects.iter().find(|p|p.id==focused){if let Some(id)=layout::find_in_direction(p,d,&rects){layout.focus_pane(id)}}}
 _=>{let d=match a{Action::ResizeLeft=>NavDirection::Left,Action::ResizeRight=>NavDirection::Right,Action::ResizeUp=>NavDirection::Up,_=>NavDirection::Down};let before=layout.splits(area);layout.resize_focused(d,0.05,area);if layout.panes(area).iter().any(|p|p.rect.width<6||p.rect.height<4){for s in before{layout.set_ratio_at(&s.path,s.ratio);}}}
 }}else if !was_prefix||keys.is_prefix(k){let p=&panes[&focused];p.send(&input::encode(&p.terminal,k))?;}
 }
 Event::Paste(s)=>{prefix=false;let p=&panes[&layout.focused()];if p.terminal.mode_get(ghostty::MODE_BRACKETED_PASTE).unwrap_or(false){p.send(b"\x1b[200~")?;p.send(s.as_bytes())?;p.send(b"\x1b[201~")?;}else{p.send(s.as_bytes())?;}}
 _=>{}
 }
 }
}
