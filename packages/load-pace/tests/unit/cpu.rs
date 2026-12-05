use std::path::Path;

use super::*;

#[test]
fn the_group_is_the_v2_line_of_the_process_s_own() {
    assert_eq!(
        group_of("0::/\n").as_deref(),
        Some(Path::new("/sys/fs/cgroup/"))
    );
    assert_eq!(
        group_of("12:cpu:/x\n0::/system.slice/app.service\n").as_deref(),
        Some(Path::new("/sys/fs/cgroup/system.slice/app.service"))
    );
    assert_eq!(group_of("4:memory:/docker/abc\n"), None, "cgroup v1 alone");
}

#[test]
fn the_cores_are_the_quota_over_its_period_else_the_parallelism() {
    assert_eq!(cores_of(Some("150000 100000\n"), 8.0), 1.5);
    assert_eq!(cores_of(Some("max 100000\n"), 8.0), 8.0);
    assert_eq!(cores_of(Some(""), 8.0), 8.0);
    assert_eq!(cores_of(None, 4.0), 4.0);
}

#[test]
fn the_time_used_is_usage_usec() {
    let stat = "usage_usec 164567706045\nuser_usec 152964420721\nsystem_usec 11603285324\n";
    assert_eq!(used_of(stat), Some(164_567_706_045));
    assert_eq!(used_of("user_usec 1\n"), None);
}
