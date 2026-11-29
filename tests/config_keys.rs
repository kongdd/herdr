use super::*;
#[test]
fn defaults() {
    let k = Keys::parse(HashMap::new()).unwrap();
    assert_eq!(
        k.action(
            false,
            KeyEvent::new(
                KeyCode::Right,
                if cfg!(target_os = "macos") { KeyModifiers::CONTROL } else { KeyModifiers::ALT }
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
        assert_eq!(k.action(false, KeyEvent::new(KeyCode::Char(ch), mods)), Some(Action::Close));
    }
    assert_eq!(k.action(false, KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL)), None);
}
#[test]
fn duplicate() {
    assert!(Keys::parse(HashMap::from([("split_right".into(), "prefix+m".into())])).is_err());
}
