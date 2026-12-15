//! Send a double click through wlroots on the disposable two-output CI layout.
use smithay_client_toolkit::reexports::protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};
use std::{env, thread::sleep, time::Duration};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_pointer::ButtonState, wl_registry},
};

struct Pointer;
delegate_noop!(Pointer: ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(Pointer: ignore ZwlrVirtualPointerV1);
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Pointer {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[test]
#[ignore = "private CI compositor only"]
fn double_click() {
    let Ok(position) = env::var("HKS_TEST_CLICK") else {
        return;
    };
    assert_eq!(env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(env::var("WLR_BACKENDS").as_deref(), Ok("headless"));
    let runtime = env::var("XDG_RUNTIME_DIR").unwrap();
    assert!(
        env::var("WAYLAND_DISPLAY")
            .unwrap()
            .starts_with(&format!("{runtime}/wayland-"))
    );
    assert!(env::var_os("WAYLAND_SOCKET").is_none());
    let mut fields = position.split(',').map(|s| s.parse::<u32>().unwrap());
    let [x, y, width, height] = std::array::from_fn(|_| fields.next().unwrap());
    let conn = Connection::connect_to_env().unwrap();
    let (globals, queue) = registry_queue_init::<Pointer>(&conn).unwrap();
    let qh = queue.handle();
    let manager: ZwlrVirtualPointerManagerV1 = globals.bind(&qh, 1..=1, ()).unwrap();
    let pointer = manager.create_virtual_pointer(None, &qh, ());
    conn.roundtrip().unwrap();
    // Give the launcher time to bind the new seat capability.
    sleep(Duration::from_millis(300));
    pointer.motion_absolute(1, x, y, width, height);
    pointer.frame();
    conn.roundtrip().unwrap();
    sleep(Duration::from_millis(150));
    for t in [160, 220] {
        pointer.button(t, 0x110, ButtonState::Pressed);
        pointer.frame();
        pointer.button(t + 20, 0x110, ButtonState::Released);
        pointer.frame();
        conn.roundtrip().unwrap();
        sleep(Duration::from_millis(60));
    }
    pointer.destroy();
    manager.destroy();
    conn.roundtrip().unwrap();
}
