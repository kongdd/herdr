#![allow(dead_code)]
use ghostty_vt as ghostty;
mod layout;
mod input;
mod config;
mod terminal;
use std::{collections::HashMap,io,time::Duration};
use crossterm::{execute,event::{self,Event,KeyEventKind,EnableBracketedPaste,DisableBracketedPaste},terminal::{enable_raw_mode,disable_raw_mode,EnterAlternateScreen,LeaveAlternateScreen}};
use ratatui::{Terminal,backend::CrosstermBackend,layout::{Rect,Direction},widgets::{Block,Borders},style::Color};
use layout::{TileLayout,NavDirection,PaneId};
use config::{Keys,Action};
use terminal::Pane;
type Result<T>=std::result::Result<T,Box<dyn std::error::Error>>;
struct Restore;
impl Drop for Restore{fn drop(&mut self){let _=disable_raw_mode();let _=execute!(io::stdout(),DisableBracketedPaste,LeaveAlternateScreen,crossterm::cursor::Show);}}
fn inner(a:Rect)->Rect{Rect::new(a.x.saturating_add(1),a.y.saturating_add(1),a.width.saturating_sub(2),a.height.saturating_sub(2))}
fn main()->Result<()>{let keys=Keys::load()?;enable_raw_mode()?;let _restore=Restore;execute!(io::stdout(),EnterAlternateScreen,EnableBracketedPaste)?;let mut ui=Terminal::new(CrosstermBackend::new(io::stdout()))?;let (mut layout,id)=TileLayout::new();let s=ui.size()?;let mut panes=HashMap::from([(id,Pane::new(inner(Rect::new(0,0,s.width,s.height)))?)]);let mut prefix=false;
 loop{
 let s=ui.size()?;let area=Rect::new(0,0,s.width,s.height);
 let dead:Vec<_>=panes.iter_mut().filter_map(|(id,p)|p.pump().then_some(*id)).collect();
 for id in dead{if panes.len()==1{return Ok(())}layout.close_pane(id);panes.remove(&id);}
 let rects=layout.panes(area);for p in &rects{panes.get_mut(&p.id).unwrap().resize(inner(p.rect))?;}
 let mut err=None;ui.draw(|f|{for p in &rects{if p.rect.width==0||p.rect.height==0{continue}f.render_widget(Block::default().borders(Borders::ALL).border_style(if p.is_focused{Color::Green}else{Color::DarkGray}),p.rect);if let Err(e)=panes.get_mut(&p.id).unwrap().draw(f,inner(p.rect),p.is_focused){err=Some(e)}}})?;if let Some(e)=err{return Err(e)}
 if !event::poll(Duration::from_millis(30))?{continue}
 match event::read()?{
 Event::Key(k) if k.kind!=KeyEventKind::Release=>{
 let focused=layout.focused();
 if !prefix&&keys.is_prefix(k){prefix=true;continue}
 let action=keys.action(prefix,k);let was_prefix=std::mem::take(&mut prefix);
 if let Some(a)=action{match a{
 Action::Right|Action::Down=>{let d=if a==Action::Right{Direction::Horizontal}else{Direction::Vertical};if let Some((rs,index))=layout.panes_after_split(area,focused,d,0.5){if rs.iter().all(|r|r.rect.width>=6&&r.rect.height>=4){let pane=Pane::new(inner(rs[index].rect))?;if let Some(id)=layout.split_pane(focused,d,0.5){panes.insert(id,pane);layout.focus_pane(id);}}}}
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
