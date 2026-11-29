#![allow(dead_code)]
use ghostty_vt as ghostty;
mod layout;
mod input;
mod config;
mod terminal;
mod cwd;
mod selection;
mod interaction;
mod state;
mod events;
mod process;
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
fn visible_panes(layout:&TileLayout,area:Rect,zoom:bool)->Vec<layout::PaneInfo>{
 let mut rects=layout.panes(area);
 if zoom{rects.retain(|p|p.id==layout.focused());if let Some(p)=rects.first_mut(){p.rect=area;p.inner_rect=inner(area);}}
 rects
}
#[cfg(test)]
#[test]
fn zoom_preserves_layout(){
 let(mut l,_)=TileLayout::new();l.split_focused(Direction::Horizontal);l.split_focused(Direction::Vertical);
 let area=Rect::new(0,0,100,40);
 let old:Vec<_>=l.panes(area).into_iter().map(|p|(p.id,p.rect)).collect();
 let z=visible_panes(&l,area,true);
 assert_eq!(z.len(),1);assert_eq!(z[0].rect,area);assert_eq!(z[0].id,l.focused());
 assert_eq!(visible_panes(&l,area,false).into_iter().map(|p|(p.id,p.rect)).collect::<Vec<_>>(),old);
}
fn menu_line(label:&str,shortcut:&str)->String{
 format!("{label:<17}{shortcut}")
}
#[cfg(test)]
#[test]
fn menu_shortcuts_share_start_column(){
 for (label,shortcut) in [("Split Right","Alt+Right"),("Split Down","Ctrl+Down"),("Close Pane","Alt+Shift+W"),("Quit tsplit","Prefix+Q")]{
 let line=menu_line(label,shortcut);
 assert_eq!(line.find(shortcut),Some(17));
 assert_eq!(line[..17].trim_end(),label);
 }
}
struct Menu{x:u16,y:u16,selected:usize}
impl Menu{
 fn rect(&self,a:Rect)->Rect{let w=38.min(a.width);let h=8.min(a.height);Rect::new(self.x.min(a.right().saturating_sub(w)),self.y.min(a.bottom().saturating_sub(h)),w,h)}
}
fn split(layout:&mut TileLayout,panes:&mut HashMap<PaneId,Pane>,area:Rect,d:Direction,mode:SplitCwd,startup:&std::path::Path,shell:Option<&str>,wake:&events::Wake)->Result<()>{
 let focused=layout.focused();
 if let Some((rs,index))=layout.panes_after_split(area,focused,d,0.5){
 if rs.iter().all(|r|r.rect.width>=6&&r.rect.height>=4){
 let cwd=match mode{SplitCwd::Current=>panes[&focused].cwd().unwrap_or_else(||startup.to_path_buf()),SplitCwd::Startup=>startup.to_path_buf()};
 let pane=Pane::new_with_wake(inner(rs[index].rect),&cwd,shell,Some(wake.clone()))?;
 if let Some(id)=layout.split_pane(focused,d,0.5){panes.insert(id,pane);layout.focus_pane(id);}
 }}
 Ok(())
}

fn quit_rect(area:Rect)->Rect{
 let w=48.min(area.width);let h=6.min(area.height);
 Rect::new(area.x+(area.width-w)/2,area.y+(area.height-h)/2,w,h)
}
fn quit_buttons(area:Rect)->(Rect,Rect){
 let b=inner(quit_rect(area));
 let y=b.bottom().saturating_sub(1);
 let left=b.width/2;
 (Rect::new(b.x,y,left,b.height.min(1)),Rect::new(b.x+left,y,b.width-left,b.height.min(1)))
}
#[derive(Debug,PartialEq,Eq)]
enum QuitDecision{Pending,Cancel,Confirm}
fn quit_decision(ev:&Event,area:Rect)->QuitDecision{
 match ev{
 Event::Key(k) if k.kind==KeyEventKind::Press=>match k.code{
 KeyCode::Char('y'|'Y')=>QuitDecision::Confirm,
 KeyCode::Char('n'|'N')|KeyCode::Esc|KeyCode::Enter=>QuitDecision::Cancel,
 _=>QuitDecision::Pending
 },
 Event::Mouse(e) if e.kind==MouseEventKind::Down(MouseButton::Left)=>{
 let (cancel,quit)=quit_buttons(area);
 if contains(quit,e.column,e.row){QuitDecision::Confirm}
 else if contains(cancel,e.column,e.row){QuitDecision::Cancel}
 else{QuitDecision::Pending}
 }
 _=>QuitDecision::Pending
 }
}
#[cfg(test)]
mod quit_tests{
 use super::*;
 use crossterm::event::{KeyEvent,KeyModifiers,MouseEvent};
 #[test]fn quit_confirmation_requires_explicit_yes(){
 let area=Rect::new(0,0,80,24);
 for (code,expected) in [(KeyCode::Char('y'),QuitDecision::Confirm),(KeyCode::Char('n'),QuitDecision::Cancel),(KeyCode::Esc,QuitDecision::Cancel),(KeyCode::Enter,QuitDecision::Cancel),(KeyCode::Char('q'),QuitDecision::Pending)]{
 assert_eq!(quit_decision(&Event::Key(KeyEvent::new(code,KeyModifiers::NONE)),area),expected);
 }
 let (cancel,quit)=quit_buttons(area);
 for (b,expected) in [(cancel,QuitDecision::Cancel),(quit,QuitDecision::Confirm)]{
 let e=MouseEvent{kind:MouseEventKind::Down(MouseButton::Left),column:b.x,row:b.y,modifiers:KeyModifiers::NONE};
 assert_eq!(quit_decision(&Event::Mouse(e),area),expected);
 }
 }
}

fn save_layout(store:&mut Option<state::Store>,layout:&TileLayout,panes:&mut HashMap<PaneId,Pane>){
 if let Some(store)=store{let snapshot=state::Snapshot::capture(layout,|id|panes.get_mut(&id).expect("layout pane exists").saved_cwd());let _=store.save(&snapshot);}
}
fn main()->Result<()>{
 let keys=Keys::load()?;let startup=std::env::current_dir()?;
 let mut fresh=false;for arg in std::env::args().skip(1){match arg.as_str(){"--fresh"=>fresh=true,"--help"|"-h"=>{println!("Usage: tsplit [--fresh]");return Ok(())},_=>return Err(format!("unknown argument: {arg}").into())}}
 #[cfg(unix)] let shutdown={let flag=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));for sig in [signal_hook::consts::SIGTERM,signal_hook::consts::SIGHUP,signal_hook::consts::SIGINT]{signal_hook::flag::register(sig,flag.clone())?;}flag};
 let mut store=if keys.remember_layout{state::Store::new(&startup)}else{None};
 let restored=if fresh{None}else{store.as_mut().and_then(|s|s.load()).and_then(|s|s.restore(&startup))};
 enable_raw_mode()?;let _restore=Restore;
 execute!(io::stdout(),EnterAlternateScreen,EnableBracketedPaste,EnableMouseCapture)?;
 let mut ui=Terminal::new(CrosstermBackend::new(io::stdout()))?;
 let (wake_tx,wake_rx)=std::sync::mpsc::sync_channel(1);
 let input=events::Input::start(wake_tx.clone());
 let (mut layout,paths)=restored.unwrap_or_else(||{let(l,id)=TileLayout::new();(l,HashMap::from([(id,startup.clone())]))});let s=ui.size()?;
 let mut panes=HashMap::new();for p in layout.panes(Rect::new(0,0,s.width,s.height)){let cwd=paths.get(&p.id).unwrap_or(&startup);panes.insert(p.id,Pane::new_with_wake(inner(p.rect),cwd,keys.shell.as_deref(),Some(wake_tx.clone()))?);}
 let mut dirty=true;let mut last_size=None;let mut last_save=std::time::Instant::now();let mut checkpoint_pending=true;
 let mut prefix=false;let mut menu:Option<Menu>=None;let mut confirm_quit=false;
 let mut zoom=false;let mut selection:Option<selection::Selection>=None;let mut border_drag:Option<interaction::BorderDrag>=None;let mut last_border:Option<(Vec<bool>,std::time::Instant)>=None;let mut app_mouse:Option<PaneId>=None;
 loop{
 #[cfg(unix)] if shutdown.load(std::sync::atomic::Ordering::Relaxed){save_layout(&mut store,&layout,&mut panes);return Ok(())}
 let s=ui.size()?;let area=Rect::new(0,0,s.width,s.height);
 if last_size!=Some(area){dirty=true;last_size=Some(area);}
 let dead:Vec<_>=panes.iter_mut().filter_map(|(id,p)|{let dead=p.pump();let damaged=p.take_damage();checkpoint_pending|=damaged;if damaged&&(!zoom||*id==layout.focused()){dirty=true}dead.then_some(*id)}).collect();
 if checkpoint_pending&&last_save.elapsed()>=Duration::from_secs(2){save_layout(&mut store,&layout,&mut panes);last_save=std::time::Instant::now();checkpoint_pending=false;}
 if dead.len()==panes.len(){save_layout(&mut store,&layout,&mut panes);return Ok(())}
 for id in dead{dirty=true;checkpoint_pending=true;if panes.len()==1{save_layout(&mut store,&layout,&mut panes);return Ok(())}layout.close_pane(id);panes.remove(&id);menu=None;zoom=false;selection=None;border_drag=None;app_mouse=None;}
 let rects=visible_panes(&layout,area,zoom);for p in &rects{panes.get_mut(&p.id).unwrap().resize(inner(p.rect))?;}
 if dirty{
 let mut err=None;
 ui.draw(|f|{
 for p in &rects{if p.rect.width==0||p.rect.height==0{continue}
 f.render_widget(Block::default().borders(Borders::ALL).border_style(if p.is_focused{Color::Green}else{Color::DarkGray}),p.rect);
 if let Err(e)=panes.get_mut(&p.id).unwrap().draw(f,inner(p.rect),p.is_focused&&menu.is_none()&&!confirm_quit){err=Some(e)}
 if let Some(s)=selection.as_ref().filter(|s|s.pane_id==p.id){for a in s.visible_rects(inner(p.rect),panes[&p.id].scroll_metrics()){for y in a.y..a.bottom(){for x in a.x..a.right(){if let Some(c)=f.buffer_mut().cell_mut((x,y)){c.set_style(Style::default().fg(Color::Black).bg(Color::LightBlue));}}}}}
 }
 if let Some(m)=&menu{
 let a=m.rect(area);f.render_widget(Clear,a);f.render_widget(Block::default().title(" Split ").borders(Borders::ALL),a);
 let b=inner(a);for (i,(label,action)) in [("Split Right",Action::Right),("Split Down",Action::Down),(if zoom{"Restore Pane"}else{"Maximize Pane"},Action::Zoom),("Equalize Panes",Action::Equalize),("Close Pane",Action::Close),("Quit tsplit",Action::Quit)].into_iter().enumerate(){
 if i>=b.height as usize{break}
 let style=if m.selected==i{Style::default().fg(Color::Black).bg(Color::White)}else{Style::default()};
 f.render_widget(Paragraph::new(menu_line(label,&keys.label(action))).style(style),Rect::new(b.x,b.y+i as u16,b.width,1));
 }}
 if confirm_quit{
 let a=quit_rect(area);f.render_widget(Clear,a);f.render_widget(Block::default().title(" Quit tsplit ").borders(Borders::ALL),a);
 let b=inner(a);
 if b.height>=2{f.render_widget(Paragraph::new("Close all panes and exit?\nRunning programs may be terminated."),Rect::new(b.x,b.y,b.width,b.height.saturating_sub(1)));}
 let (cancel,quit)=quit_buttons(area);
 if b.height>0{f.render_widget(Paragraph::new(" Cancel (N/Esc) ").style(Style::default().fg(Color::Black).bg(Color::White)),cancel);f.render_widget(Paragraph::new(" Quit (Y) ").style(Style::default().fg(Color::Red)),quit);}
 }
 })?;if let Some(e)=err{return Err(e)}
 dirty=false;
 }
 let Some(ev)=input.next(&wake_rx)? else{continue};
 if !matches!(&ev,Event::Mouse(e) if e.kind==MouseEventKind::Moved){dirty=true;checkpoint_pending=true;}
 if confirm_quit{
 match quit_decision(&ev,area){
 QuitDecision::Confirm=>{save_layout(&mut store,&layout,&mut panes);return Ok(())},
 QuitDecision::Cancel=>{confirm_quit=false;prefix=false;}
 QuitDecision::Pending=>{}
 }
 continue
 }
 if let Some(m)=menu.as_mut(){
 let mut chosen=None;let mut close=false;
 match ev{
 Event::Key(k) if k.kind!=KeyEventKind::Release=>match k.code{
 KeyCode::Up=>m.selected=(m.selected+5)%6,
 KeyCode::Down|KeyCode::Tab=>m.selected=(m.selected+1)%6,
 KeyCode::Enter=>chosen=Some(m.selected),KeyCode::Esc=>close=true,_=>{}
 },
 Event::Mouse(e) if matches!(e.kind,MouseEventKind::Down(_))=>{
 let a=inner(m.rect(area));if contains(a,e.column,e.row)&&e.kind==MouseEventKind::Down(MouseButton::Left){chosen=Some((e.row-a.y) as usize)}else{close=true}
 },_=>{}
 }
 if let Some(i)=chosen{menu=None;match i{0|1=>{zoom=false;selection=None;split(&mut layout,&mut panes,area,if i==0{Direction::Horizontal}else{Direction::Vertical},keys.split_cwd,&startup,keys.shell.as_deref(),&wake_tx)?;},2=>{zoom=!zoom;selection=None;},3=>{zoom=false;selection=None;interaction::equalize(&mut layout,area);},4=>{if panes.len()==1{save_layout(&mut store,&layout,&mut panes);return Ok(())}let focused=layout.focused();layout.close_pane(focused);panes.remove(&focused);zoom=false;selection=None;},5=>{confirm_quit=true;},_=>{}}}
 else if close{menu=None}
 continue
 }
 match ev{
 Event::Mouse(e)=>{
 use crossterm::event::KeyModifiers;
 let hit=rects.iter().find(|p|contains(p.rect,e.column,e.row));
 let content=hit.filter(|p|contains(inner(p.rect),e.column,e.row));
 match e.kind{
 MouseEventKind::Down(MouseButton::Right)=>{
 if let Some(p)=hit{layout.focus_pane(p.id);menu=Some(Menu{x:e.column,y:e.row,selected:0});prefix=false;selection=None;border_drag=None;app_mouse=None;}
 }
 MouseEventKind::Down(MouseButton::Left)=>{
 selection=None;app_mouse=None;border_drag=None;
 if !zoom{if let Some(d)=interaction::BorderDrag::start(&layout,area,e.column,e.row){
 let now=std::time::Instant::now();
 if last_border.as_ref().is_some_and(|(path,at)|path.as_slice()==d.path()&&now.duration_since(*at)<Duration::from_millis(350)){d.reset(&mut layout,area);last_border=None;}
 else{last_border=Some((d.path().to_vec(),now));border_drag=Some(d);}
 continue;
 }}
 last_border=None;
 if let Some(p)=hit{layout.focus_pane(p.id);}
 if let Some(p)=content{let a=inner(p.rect);let pane=&panes[&p.id];
 if pane.mouse_tracking()&&!e.modifiers.contains(KeyModifiers::SHIFT){pane.mouse(e,a)?;app_mouse=Some(p.id);}
 else{selection=Some(selection::Selection::anchor(p.id,e.row-a.y,e.column-a.x,pane.scroll_metrics()));}
 }
 }
 MouseEventKind::Drag(MouseButton::Left)=>{
 if let Some(d)=&border_drag{d.update(&mut layout,area,e.column,e.row);last_border=None;}
 else if let Some(id)=app_mouse{if let Some(p)=rects.iter().find(|p|p.id==id){panes[&id].mouse(e,inner(p.rect))?;}}
 else if let Some(s)=selection.as_mut().filter(|s|s.is_in_progress()){if let Some(p)=rects.iter().find(|p|p.id==s.pane_id){let a=inner(p.rect);s.drag(e.column,e.row,a,panes[&p.id].scroll_metrics());}}
 }
 MouseEventKind::Up(MouseButton::Left)=>{
 if let Some(d)=border_drag.take(){d.update(&mut layout,area,e.column,e.row);}
 else if let Some(id)=app_mouse.take(){if let Some(p)=rects.iter().find(|p|p.id==id){panes[&id].mouse(e,inner(p.rect))?;}}
 else if let Some(s)=selection.as_mut(){if let Some(p)=rects.iter().find(|p|p.id==s.pane_id){s.drag(e.column,e.row,inner(p.rect),panes[&p.id].scroll_metrics());}if s.finish(){let ((r1,c1),(r2,c2))=s.ordered_cells();if let Some(p)=panes.get(&s.pane_id){if let Ok(text)=p.terminal.read_text_screen((c1,r1),(c2,r2),false){selection::copy_text(&text);}}}else{selection=None;}}
 }
 MouseEventKind::ScrollUp|MouseEventKind::ScrollDown=>{
 if let Some(p)=content{let pane=panes.get_mut(&p.id).unwrap();
 if pane.mouse_tracking()&&!e.modifiers.contains(KeyModifiers::SHIFT){pane.mouse(e,inner(p.rect))?;}
 else{pane.scroll(if e.kind==MouseEventKind::ScrollUp{-3}else{3});}
 }
 }
 _=>{if let Some(p)=content{let pane=&panes[&p.id];if pane.mouse_tracking(){pane.mouse(e,inner(p.rect))?;}}}
 }
 }
 Event::Key(k) if k.kind!=KeyEventKind::Release=>{
 border_drag=None;last_border=None;app_mouse=None;let focused=layout.focused();if !prefix&&keys.is_prefix(k){prefix=true;continue}
 let action=keys.action(prefix,k);let was_prefix=std::mem::take(&mut prefix);
 if let Some(a)=action{match a{
 Action::Right|Action::Down=>{zoom=false;selection=None;split(&mut layout,&mut panes,area,if a==Action::Right{Direction::Horizontal}else{Direction::Vertical},keys.split_cwd,&startup,keys.shell.as_deref(),&wake_tx)?;},
 Action::Zoom=>{zoom=!zoom;selection=None;}
 Action::Equalize=>{zoom=false;selection=None;interaction::equalize(&mut layout,area);}
 Action::Menu=>{if let Some(p)=rects.iter().find(|p|p.id==focused){menu=Some(Menu{x:p.rect.x+1,y:p.rect.y+1,selected:0});}}
 Action::Quit=>{confirm_quit=true;menu=None;}
 Action::Close=>{if panes.len()==1{save_layout(&mut store,&layout,&mut panes);return Ok(())}layout.close_pane(focused);panes.remove(&focused);zoom=false;selection=None;}
 Action::FocusLeft|Action::FocusRight|Action::FocusUp|Action::FocusDown=>{selection=None;let rects=layout.panes(area);let d=match a{Action::FocusLeft=>NavDirection::Left,Action::FocusRight=>NavDirection::Right,Action::FocusUp=>NavDirection::Up,_=>NavDirection::Down};if let Some(p)=rects.iter().find(|p|p.id==focused){if let Some(id)=layout::find_in_direction(p,d,&rects){layout.focus_pane(id)}}}
 _=>{zoom=false;selection=None;let d=match a{Action::ResizeLeft=>NavDirection::Left,Action::ResizeRight=>NavDirection::Right,Action::ResizeUp=>NavDirection::Up,_=>NavDirection::Down};let before=layout.splits(area);layout.resize_focused(d,0.05,area);if layout.panes(area).iter().any(|p|p.rect.width<6||p.rect.height<4){for s in before{layout.set_ratio_at(&s.path,s.ratio);}}}
 }}else if !was_prefix||keys.is_prefix(k){selection=None;let p=panes.get_mut(&focused).unwrap();p.follow_output();p.send(&input::encode(&p.terminal,k))?;}
 }
 Event::Paste(s)=>{prefix=false;selection=None;let p=panes.get_mut(&layout.focused()).unwrap();p.follow_output();if p.terminal.mode_get(ghostty::MODE_BRACKETED_PASTE).unwrap_or(false){p.send(b"\x1b[200~")?;p.send(s.as_bytes())?;p.send(b"\x1b[201~")?;}else{p.send(s.as_bytes())?;}}
 _=>{}
 }
 }
}
