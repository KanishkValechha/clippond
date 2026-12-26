//! Asks the desktop what it has, before anything else starts.

use std::{fs, path::Path};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_dmabuf_feedback_v1::{self, ZwpLinuxDmabufFeedbackV1},
    zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
};

const NVIDIA: &str = "0x10de";
/// The first version in which one may take the keyboard when it is clicked.
const LAYERS_WITH_KEYBOARD: u32 = 4;

pub(super) struct Desktop {
    /// Programs can put something in front of the windows.
    pub(super) has_layers: bool,
    /// Programs can use the clipboard without having the keyboard.
    pub(super) shares_clipboard: bool,
    /// It draws with a graphics card that isn't NVIDIA's.
    pub(super) avoids_nvidia: bool,
}

/// The number of the graphics card that the desktop draws with.
#[derive(Default)]
struct Card(Option<u64>);

impl Desktop {
    /// None if there is no Wayland desktop.
    pub(super) fn look() -> Option<Self> {
        let connection = Connection::connect_to_env().ok()?;
        let (globals, mut queue) = registry_queue_init::<Card>(&connection).ok()?;
        let all = globals.contents().clone_list();
        let has = |name: &str, version: u32| {
            let mut all = all.iter();
            all.any(|g| g.interface == name && g.version >= version)
        };
        let mut card = Card::default();
        // From version 4 on it says which card it is.
        let handle = queue.handle();
        if let Ok(buffers) = globals.bind::<ZwpLinuxDmabufV1, _, _>(&handle, 4..=4, ()) {
            buffers.get_default_feedback(&handle, ());
            let _ = queue.roundtrip(&mut card);
        }
        Some(Self {
            has_layers: has("zwlr_layer_shell_v1", LAYERS_WITH_KEYBOARD),
            shares_clipboard: has("ext_data_control_manager_v1", 1)
                || has("zwlr_data_control_manager_v1", 1),
            avoids_nvidia: card.0.and_then(vendor).is_some_and(|v| v != NVIDIA),
        })
    }
}

fn vendor(card: u64) -> Option<String> {
    let (major, minor) = (libc::major(card), libc::minor(card));
    let file = format!("/sys/dev/char/{major}:{minor}/device/vendor");
    let vendor = fs::read_to_string(Path::new(&file)).ok()?;
    Some(vendor.trim().into())
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Card {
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

impl Dispatch<ZwpLinuxDmabufFeedbackV1, ()> for Card {
    fn event(
        card: &mut Self,
        _: &ZwpLinuxDmabufFeedbackV1,
        event: zwp_linux_dmabuf_feedback_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_linux_dmabuf_feedback_v1::Event::MainDevice { device } = event {
            card.0 = device.try_into().ok().map(u64::from_ne_bytes);
        }
    }
}

delegate_noop!(Card: ignore ZwpLinuxDmabufV1);
