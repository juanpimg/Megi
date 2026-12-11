//! M11#2 TDD tests for W3C `navigator.permissions.query()` and WHATWG `Notification`.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::host::{HostNotification, PermissionGrant};
use megi_js::runtime::JsRuntime;

#[test]
fn navigator_permissions_query_and_notification_permission_reflect_host_grants() {
    let mut rt = JsRuntime::new().expect("runtime");
    rt.set_permission_grants(vec![PermissionGrant {
        name: "notifications".to_owned(),
        state: "granted".to_owned(),
    }]);

    let state = rt
        .eval(
            "
            var permResult = '';
            navigator.permissions.query({ name: 'notifications' }).then(function(status) {
                permResult = status.name + ':' + status.state;
            });
            Notification.permission;
            ",
            "permissions_test.js",
        )
        .expect("eval permissions");
    let _ = rt.run_microtasks();
    let queried = rt.eval("permResult", "read.js").expect("read permResult");
    assert_eq!(state, "granted");
    assert_eq!(queried, "notifications:granted");
}

#[test]
fn new_notification_enqueues_only_when_granted_and_request_permission_resolves() {
    // When denied, Notification constructor must NOT enqueue host notifications.
    let mut rt_denied = JsRuntime::new().expect("runtime");
    rt_denied.set_permission_grants(vec![PermissionGrant {
        name: "notifications".to_owned(),
        state: "denied".to_owned(),
    }]);
    let req_res = rt_denied
        .eval(
            "
            new Notification('Blocked', { body: 'Must not send' });
            var reqOut = '';
            Notification.requestPermission().then(function(s) { reqOut = s; });
            ",
            "notify_denied.js",
        )
        .expect("eval denied");
    let _ = req_res;
    let _ = rt_denied.run_microtasks();
    assert!(
        rt_denied.take_notifications().is_empty(),
        "denied origin must not enqueue notifications"
    );
    assert_eq!(rt_denied.eval("reqOut", "r.js").unwrap(), "denied");

    // When granted, Notification constructor enqueues HostNotification for the privileged OS host.
    let mut rt_ok = JsRuntime::new().expect("runtime");
    rt_ok.set_permission_grants(vec![PermissionGrant {
        name: "notifications".to_owned(),
        state: "granted".to_owned(),
    }]);
    let _ = rt_ok
        .eval(
            "new Notification('Hola Megi', { body: 'Mensaje nativo', tag: 'm11' });",
            "notify_ok.js",
        )
        .expect("eval ok");
    let sent = rt_ok.take_notifications();
    assert_eq!(
        sent,
        vec![HostNotification {
            title: "Hola Megi".to_owned(),
            body: "Mensaje nativo".to_owned(),
            tag: Some("m11".to_owned()),
        }]
    );
}
