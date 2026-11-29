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
