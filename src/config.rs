use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::Deserialize;
use std::{collections::HashMap, path::PathBuf};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Right,
    Down,
    Menu,
    Close,
    Quit,
    Zoom,
    Equalize,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    ResizeLeft,
    ResizeRight,
    ResizeUp,
    ResizeDown,
}
type Chord = (KeyCode, KeyModifiers);
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SplitCwd {
    #[default]
    Current,
    Startup,
}
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct File {
    keys: HashMap<String, String>,
    split_cwd: SplitCwd,
    shell: Option<String>,
    remember_layout: bool,
}
impl Default for File {
    fn default() -> Self {
        Self {
            keys: HashMap::new(),
            split_cwd: SplitCwd::Current,
            shell: None,
            remember_layout: true,
        }
    }
}
pub struct Keys {
    pub remember_layout: bool,
    pub shell: Option<String>,
    pub split_cwd: SplitCwd,
    pub prefix: Chord,
    bindings: HashMap<(bool, Chord), Action>,
}
fn chord(s: &str) -> Result<Chord, String> {
    let mut m = KeyModifiers::NONE;
    let mut k = None;
    for p in s.split('+') {
        match p.to_ascii_lowercase().as_str() {
            "ctrl" => m |= KeyModifiers::CONTROL,
            "alt" => m |= KeyModifiers::ALT,
            "shift" => m |= KeyModifiers::SHIFT,
            "super" | "cmd" => m |= KeyModifiers::SUPER,
            p => {
                if k.is_some() {
                    return Err(format!("invalid chord: {s}"));
                }
                k = Some(match p {
                    "left" => KeyCode::Left,
                    "right" => KeyCode::Right,
                    "up" => KeyCode::Up,
                    "down" => KeyCode::Down,
                    "minus" => KeyCode::Char('-'),
                    "space" => KeyCode::Char(' '),
                    "esc" => KeyCode::Esc,
                    "tab" => KeyCode::Tab,
                    "enter" => KeyCode::Enter,
                    _ => {
                        if p.chars().count() == 1 {
                            KeyCode::Char(p.chars().next().unwrap())
                        } else if let Some(n) = p
                            .strip_prefix('f')
                            .and_then(|x| x.parse::<u8>().ok())
                            .filter(|n| (1..=24).contains(n))
                        {
                            KeyCode::F(n)
                        } else {
                            return Err(format!("invalid key: {p}"));
                        }
                    }
                });
            }
        }
    }
    Ok((k.ok_or_else(|| format!("missing key: {s}"))?, m))
}
fn event(k: KeyEvent) -> Chord {
    (
        match k.code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            c => c,
        },
        k.modifiers,
    )
}
impl Keys {
    pub fn load() -> Result<Self, Box<dyn std::error::Error>> {
        let path = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(config_home)
            .map(|p| p.join("tsplit/config.toml"));
        let mut settings = File::default();
        if let Some(p) = path {
            match std::fs::read_to_string(p) {
                Ok(s) => settings = toml::from_str::<File>(&s)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        let mut keys = Self::parse(settings.keys)?;
        keys.split_cwd = settings.split_cwd;
        keys.remember_layout = settings.remember_layout;
        keys.shell = settings.shell.filter(|s| s != "auto");
        Ok(keys)
    }
    fn parse(mut o: HashMap<String, String>) -> Result<Self, String> {
        let prefix = chord(&o.remove("prefix").unwrap_or("ctrl+b".into()))?;
        let mut bindings = HashMap::new();
        for (name, default, a) in [
            (
                "split_right",
                if cfg!(target_os = "macos") { "ctrl+right" } else { "alt+right" },
                Action::Right,
            ),
            (
                "split_down",
                if cfg!(target_os = "macos") { "ctrl+down" } else { "alt+down" },
                Action::Down,
            ),
            ("split_menu", "prefix+m", Action::Menu),
            (
                "close_pane",
                if cfg!(target_os = "macos") { "ctrl+shift+w" } else { "alt+shift+w" },
                Action::Close,
            ),
            (
                "quit",
                if cfg!(target_os = "macos") { "ctrl+shift+q" } else { "alt+shift+q" },
                Action::Quit,
            ),
            (
                "zoom",
                if cfg!(target_os = "macos") { "ctrl+shift+m" } else { "alt+shift+m" },
                Action::Zoom,
            ),
            (
                "equalize",
                if cfg!(target_os = "macos") { "ctrl+shift+e" } else { "alt+shift+e" },
                Action::Equalize,
            ),
            ("focus_left", "prefix+h", Action::FocusLeft),
            ("focus_right", "prefix+l", Action::FocusRight),
            ("focus_up", "prefix+k", Action::FocusUp),
            ("focus_down", "prefix+j", Action::FocusDown),
            ("resize_left", "prefix+left", Action::ResizeLeft),
            ("resize_right", "prefix+right", Action::ResizeRight),
            ("resize_up", "prefix+up", Action::ResizeUp),
            ("resize_down", "prefix+down", Action::ResizeDown),
        ] {
            let s = o.remove(name).unwrap_or(default.into());
            if s.is_empty() {
                continue;
            }
            let (p, s) = match s.strip_prefix("prefix+") {
                Some(s) => (true, s),
                None => (false, s.as_str()),
            };
            let c = chord(s)?;
            if (!p && c == prefix) || bindings.insert((p, c), a).is_some() {
                return Err(format!("conflicting binding: {name}"));
            }
        }
        if !o.is_empty() {
            return Err(format!("unknown key settings: {:?}", o.keys()));
        }
        Ok(Self {
            prefix,
            bindings,
            split_cwd: SplitCwd::Current,
            shell: None,
            remember_layout: true,
        })
    }
    pub fn is_prefix(&self, k: KeyEvent) -> bool {
        event(k) == self.prefix
    }
    pub fn action(&self, p: bool, k: KeyEvent) -> Option<Action> {
        let key = event(k);
        if let Some(a) = self.bindings.get(&(p, key)) {
            return Some(*a);
        }
        // Legacy SSH terminals may not distinguish Ctrl+Shift or modified arrows.
        // Explicit user mappings take priority; disabled actions stay disabled.
        if p && key.1 == KeyModifiers::NONE {
            let a = match key.0 {
                KeyCode::Char('v') => Action::Right,
                KeyCode::Char('s') => Action::Down,
                KeyCode::Char('w') => Action::Close,
                KeyCode::Char('q') => Action::Quit,
                KeyCode::Char('z') => Action::Zoom,
                KeyCode::Char('e') => Action::Equalize,
                _ => return None,
            };
            if self.bindings.values().any(|v| *v == a) {
                return Some(a);
            }
        }
        None
    }
    pub fn label(&self, a: Action) -> String {
        self.bindings
            .iter()
            .find_map(|((p, (code, mods)), v)| {
                if *v == a {
                    Some(format!(
                        "{}{}{}{}{}",
                        if *p { "Prefix+" } else { "" },
                        if mods.contains(KeyModifiers::CONTROL) { "Ctrl+" } else { "" },
                        if mods.contains(KeyModifiers::ALT) { "Alt+" } else { "" },
                        if mods.contains(KeyModifiers::SHIFT) { "Shift+" } else { "" },
                        match code {
                            KeyCode::Char(c) => c.to_ascii_uppercase().to_string(),
                            _ => format!("{code:?}"),
                        }
                    ))
                } else {
                    None
                }
            })
            .unwrap_or_default()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults() {
        let k = Keys::parse(HashMap::new()).unwrap();
        assert_eq!(
            k.action(
                false,
                KeyEvent::new(
                    KeyCode::Right,
                    if cfg!(target_os = "macos") {
                        KeyModifiers::CONTROL
                    } else {
                        KeyModifiers::ALT
                    }
                )
            ),
            Some(Action::Right)
        );
    }
    #[test]
    fn close_default() {
        let k = Keys::parse(HashMap::new()).unwrap();
        let mods = KeyModifiers::SHIFT
            | if cfg!(target_os = "macos") { KeyModifiers::CONTROL } else { KeyModifiers::ALT };
        for ch in ['w', 'W'] {
            assert_eq!(
                k.action(false, KeyEvent::new(KeyCode::Char(ch), mods)),
                Some(Action::Close)
            );
        }
        assert_eq!(k.action(false, KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL)), None);
    }
    #[test]
    fn duplicate() {
        assert!(Keys::parse(HashMap::from([("split_right".into(), "prefix+m".into())])).is_err());
    }
}

fn config_home() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))
    }
}

#[cfg(test)]
mod cwd_tests {
    use super::*;
    #[test]
    fn cwd_defaults_and_override() {
        assert_eq!(toml::from_str::<File>("").unwrap().split_cwd, SplitCwd::Current);
        assert_eq!(
            toml::from_str::<File>("split_cwd = \"startup\"").unwrap().split_cwd,
            SplitCwd::Startup
        );
        assert!(toml::from_str::<File>("split_cwd = \"invalid\"").is_err());
    }
}

#[cfg(test)]
mod quit_tests {
    use super::*;
    #[test]
    fn quit_default_and_custom() {
        let k = Keys::parse(HashMap::new()).unwrap();
        let mods = KeyModifiers::SHIFT
            | if cfg!(target_os = "macos") { KeyModifiers::CONTROL } else { KeyModifiers::ALT };
        for ch in ['q', 'Q'] {
            assert_eq!(k.action(false, KeyEvent::new(KeyCode::Char(ch), mods)), Some(Action::Quit));
        }
        assert_eq!(k.action(false, KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)), None);
        let k = Keys::parse(HashMap::from([("quit".into(), "prefix+q".into())])).unwrap();
        assert_eq!(
            k.action(true, KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
            Some(Action::Quit)
        );
    }
}

#[cfg(test)]
#[test]
fn ssh_prefix_fallbacks_and_custom_precedence() {
    let keys = Keys::parse(HashMap::new()).unwrap();
    for (key, action) in [
        ('v', Action::Right),
        ('s', Action::Down),
        ('w', Action::Close),
        ('q', Action::Quit),
        ('z', Action::Zoom),
        ('e', Action::Equalize),
    ] {
        assert_eq!(
            keys.action(true, KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE)),
            Some(action)
        );
    }
    let custom = Keys::parse(HashMap::from([
        ("quit".into(), "".into()),
        ("split_right".into(), "prefix+q".into()),
    ]))
    .unwrap();
    assert_eq!(
        custom.action(true, KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
        Some(Action::Right)
    );
}
