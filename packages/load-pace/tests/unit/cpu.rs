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

#[test]
fn the_machine_s_times_are_its_cpu_line_s_eight_first() {
    let stat = "cpu  100 10 50 800 20 0 5 15 7 0\ncpu0 50 5 25 400 10 0 2 8 3 0\nintr 1 2\n";
    assert_eq!(
        times_of(stat),
        Some(Times {
            all: 1000,
            busy: 180
        })
    );
    assert_eq!(times_of("cpu0 1 2 3 4 5 6 7 8\n"), None, "no machine line");
    assert_eq!(times_of("cpu  1 2 3\n"), None, "too few times");
}

#[test]
fn the_machine_s_share_is_its_busy_time_over_all_time_since() {
    let before = Times {
        all: 1000,
        busy: 200,
    };
    let after = Times {
        all: 1400,
        busy: 500,
    };
    assert_eq!(busy_between(before, after), Some(0.75));
    assert_eq!(busy_between(after, after), None, "no time passed");
    assert_eq!(busy_between(after, before), None, "times went back");
}

#[test]
fn the_share_is_the_busier_of_the_container_and_the_machine() {
    assert_eq!(busier(Some(0.2), Some(0.95)), Some(0.95));
    assert_eq!(busier(Some(0.97), Some(0.4)), Some(0.97));
    assert_eq!(busier(None, Some(0.4)), Some(0.4));
    assert_eq!(busier(Some(0.2), None), Some(0.2));
    assert_eq!(busier(None, None), None);
}
