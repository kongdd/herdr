//! Directory-keyed layout snapshots; no live processes or terminal contents are saved.
use crate::layout::{Node, PaneId, TileLayout};
use ratatui::layout::Direction;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Tree {
    Pane { id: u32, cwd: PathBuf },
    Split { horizontal: bool, ratio: f32, first: Box<Tree>, second: Box<Tree> },
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    version: u32,
    focus: u32,
    tree: Tree,
}
impl Snapshot {
    pub fn capture(layout: &TileLayout, mut cwd: impl FnMut(PaneId) -> PathBuf) -> Self {
        fn tree(n: &Node, cwd: &mut impl FnMut(PaneId) -> PathBuf) -> Tree {
            match n {
                Node::Pane(id) => Tree::Pane { id: id.raw(), cwd: cwd(*id) },
                Node::Split { direction, ratio, first, second } => Tree::Split {
                    horizontal: *direction == Direction::Horizontal,
                    ratio: *ratio,
                    first: Box::new(tree(first, cwd)),
                    second: Box::new(tree(second, cwd)),
                },
            }
        }
        Self { version: 1, focus: layout.focused().raw(), tree: tree(layout.root(), &mut cwd) }
    }
    pub fn restore(self, startup: &Path) -> Option<(TileLayout, HashMap<PaneId, PathBuf>)> {
        if self.version != 1 {
            return None;
        }
        let mut paths = HashMap::new();
        let mut focus = None;
        fn node(
            t: Tree,
            depth: usize,
            paths: &mut HashMap<PaneId, PathBuf>,
            old_focus: u32,
            focus: &mut Option<PaneId>,
            seen: &mut std::collections::HashSet<u32>,
            startup: &Path,
        ) -> Option<Node> {
            if depth > 32 || paths.len() >= 64 {
                return None;
            }
            Some(match t {
                Tree::Pane { id, cwd } => {
                    if !seen.insert(id) {
                        return None;
                    }
                    let new = PaneId::alloc();
                    if id == old_focus {
                        *focus = Some(new)
                    }
                    paths.insert(
                        new,
                        if cwd.is_absolute() && cwd.is_dir() { cwd } else { startup.to_path_buf() },
                    );
                    Node::Pane(new)
                }
                Tree::Split { horizontal, ratio, first, second } => {
                    if !ratio.is_finite() || !(0.1..=0.9).contains(&ratio) {
                        return None;
                    }
                    Node::Split {
                        direction: if horizontal {
                            Direction::Horizontal
                        } else {
                            Direction::Vertical
                        },
                        ratio,
                        first: Box::new(node(
                            *first,
                            depth + 1,
                            paths,
                            old_focus,
                            focus,
                            seen,
                            startup,
                        )?),
                        second: Box::new(node(
                            *second,
                            depth + 1,
                            paths,
                            old_focus,
                            focus,
                            seen,
                            startup,
                        )?),
                    }
                }
            })
        }
        let root = node(
            self.tree,
            0,
            &mut paths,
            self.focus,
            &mut focus,
            &mut Default::default(),
            startup,
        )?;
        Some((TileLayout::from_saved(root, focus?), paths))
    }
}
pub struct Store {
    file: PathBuf,
    last: Option<Vec<u8>>,
}
impl Store {
    pub fn new(startup: &Path) -> Option<Self> {
        let dir = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).or_else(|| {
            #[cfg(windows)]
            {
                std::env::var_os("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
            }
            #[cfg(not(windows))]
            {
                std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/state"))
            }
        })?;
        let canonical = fs::canonicalize(startup).unwrap_or_else(|_| startup.to_path_buf());
        let hash = Sha256::digest(canonical.as_os_str().as_encoded_bytes());
        Some(Self { file: dir.join("tsplit/layouts").join(format!("{hash:x}.json")), last: None })
    }
    pub fn load(&mut self) -> Option<Snapshot> {
        if fs::metadata(&self.file).ok()?.len() > 1024 * 1024 {
            return None;
        }
        let bytes = fs::read(&self.file).ok()?;
        let snapshot = serde_json::from_slice(&bytes).ok()?;
        self.last = Some(bytes);
        Some(snapshot)
    }
    pub fn save(&mut self, snapshot: &Snapshot) -> io::Result<()> {
        let bytes = serde_json::to_vec(snapshot).map_err(io::Error::other)?;
        if self.last.as_ref() == Some(&bytes) {
            return Ok(());
        }
        let dir = self.file.parent().ok_or_else(|| io::Error::other("invalid state path"))?;
        fs::create_dir_all(dir)?;
        let tmp = tempfile::NamedTempFile::new_in(dir)?;
        let mut tmp = tmp;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist(&self.file).map_err(|e| e.error)?;
        self.last = Some(bytes);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_layout_roundtrip_and_directory_fallback() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let sub = root.join("nested");
        fs::create_dir(&sub).unwrap();
        let (mut l, a) = TileLayout::new();
        let b = l.split_focused_with_ratio(Direction::Horizontal, 0.35);
        l.split_focused(Direction::Vertical);
        l.focus_pane(b);
        let snap =
            Snapshot::capture(&l, |id| if id == a { sub.clone() } else { root.to_path_buf() });
        let mut store = Store { file: root.join("state.json"), last: None };
        store.save(&snap).unwrap();
        store.save(&snap).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 100, 40);
        let (old, paths) = store.load().unwrap().restore(root).unwrap();
        assert_eq!(
            l.panes(area).iter().map(|p| (p.rect, p.is_focused)).collect::<Vec<_>>(),
            old.panes(area).iter().map(|p| (p.rect, p.is_focused)).collect::<Vec<_>>()
        );
        assert!(paths.values().any(|p| p == &sub));
        fs::remove_dir(&sub).unwrap();
        let (_, paths) = store.load().unwrap().restore(root).unwrap();
        assert!(paths.values().all(|p| p == root));
    }
}
