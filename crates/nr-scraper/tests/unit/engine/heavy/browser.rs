use super::*;

#[test]
fn pages_refuse_bad_certificates_and_commands_wait_their_time() {
    assert_eq!(
        settings(),
        Settings {
            command_timeout: COMMAND_TIMEOUT,
            ignore_certificate_errors: false,
            world: "nr".into(),
        }
    );
}
