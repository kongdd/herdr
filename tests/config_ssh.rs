use super::*;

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
