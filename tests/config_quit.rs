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
