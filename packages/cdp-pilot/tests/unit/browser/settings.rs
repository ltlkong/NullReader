use super::*;

#[test]
fn chromey_handles_no_request_and_leaves_the_cache_on() {
    let handler = handler_config(&Settings {
        command_timeout: Duration::from_secs(7),
        ..Settings::default()
    });
    assert!(!handler.ignore_https_errors);
    assert!(handler.cache_enabled && handler.service_worker_enabled);
    assert!(!handler.request_intercept);
    assert!(
        !(handler.ignore_visuals
            || handler.ignore_stylesheets
            || handler.ignore_javascript
            || handler.ignore_analytics
            || handler.ignore_prefetch
            || handler.ignore_ads
            || handler.only_html
            || handler.remote_local_policy)
    );
    assert!(matches!(
        handler.intercept_manager,
        NetworkInterceptManager::Unknown
    ));
    assert!(handler.whitelist_patterns.is_none() && handler.blacklist_patterns.is_none());
    assert!(handler.extra_headers.is_none() && handler.max_bytes_allowed.is_none());
    assert!(handler.max_redirects.is_none() && handler.max_main_frame_navigations.is_none());
    assert!(handler.viewport.is_none());
    assert_eq!(handler.request_timeout, Duration::from_secs(7));
}

#[test]
fn certificate_errors_are_ignored_only_when_asked() {
    let asked = Settings {
        ignore_certificate_errors: true,
        ..Settings::default()
    };
    assert!(handler_config(&asked).ignore_https_errors);
    assert_eq!(Settings::default().command_timeout, COMMAND_TIMEOUT);
}
