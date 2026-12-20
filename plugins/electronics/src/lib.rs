const HELPER: &str = "openidea-board-helper";
include!("../../../tools/panel/bridge.rs");

#[test]
fn native_monitor_uses_only_the_board_helper() {
    let host = openidea_plugin::mock::MockHost::install()
        .with_capabilities(&["project.read", "process:openidea-board-helper"]);
    host.set_project_root(Some("/project"));
    host.on_process("openidea-board-helper", |args, _| {
        assert_eq!(args, ["--stdio-v1"]);
        Ok(openidea_plugin::ProcessOutput {
            status: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        })
    });
    let mut panel = Panel::default();
    let result = panel
        .exchange(r#"{"op":"scan"}"#, &host.invocation())
        .unwrap();
    assert!(result.ends_with("echo: {\"op\":\"scan\"}\n"));
    assert!(panel.exchange("{}\n{}", &host.invocation()).is_err());
}
