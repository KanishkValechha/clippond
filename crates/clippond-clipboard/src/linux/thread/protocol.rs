//! `ext-data-control` and the older `wlr-data-control`. They differ in name
//! only, so everything outside this file deals with one of each thing.
//!
//! With either, the desktop tells of every copy and lets us make our own, and
//! neither needs a window. So nothing here can ever take the focus.

use super::{GONE, State, selection::Arriving, writing::Content};
use std::{os::fd::BorrowedFd, sync::Arc};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, event_created_child,
    protocol::{
        wl_callback::{self, WlCallback},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, WlSeat},
    },
};

mod ext {
    pub use wayland_protocols::ext::data_control::v1::client::{
        ext_data_control_device_v1::{self as device, ExtDataControlDeviceV1 as Device},
        ext_data_control_manager_v1::{self as manager, ExtDataControlManagerV1 as Manager},
        ext_data_control_offer_v1::{self as offer, ExtDataControlOfferV1 as Offer},
        ext_data_control_source_v1::{self as source, ExtDataControlSourceV1 as Source},
    };
}
mod wlr {
    pub use wayland_protocols_wlr::data_control::v1::client::{
        zwlr_data_control_device_v1::{self as device, ZwlrDataControlDeviceV1 as Device},
        zwlr_data_control_manager_v1::{self as manager, ZwlrDataControlManagerV1 as Manager},
        zwlr_data_control_offer_v1::{self as offer, ZwlrDataControlOfferV1 as Offer},
        zwlr_data_control_source_v1::{self as source, ZwlrDataControlSourceV1 as Source},
    };
}

/// Makes offers and hands out devices.
pub enum Manager {
    Ext(ext::Manager),
    Wlr(wlr::Manager),
}
/// The clipboard of one seat, which is a keyboard with its mouse.
#[derive(Clone)]
pub enum Device {
    Ext(ext::Device),
    Wlr(wlr::Device),
}
/// What an app has copied: its names, and a way to ask for the content.
#[derive(Clone, PartialEq, Debug)]
pub enum Offer {
    Ext(ext::Offer),
    Wlr(wlr::Offer),
}
/// What we have copied.
#[derive(Clone, PartialEq, Debug)]
pub enum Source {
    Ext(ext::Source),
    Wlr(wlr::Source),
}

macro_rules! both {
    ($self:expr, $proxy:pat => $do:expr) => {
        match $self {
            Self::Ext($proxy) => $do,
            Self::Wlr($proxy) => $do,
        }
    };
}

/// A thing that the desktop has, by the number it goes by.
pub struct Global {
    number: u32,
    interface: String,
}

impl Manager {
    /// The newer protocol if there is one.
    pub fn bind(
        registry: &WlRegistry,
        all: &[Global],
        older: bool,
        queue: &QueueHandle<State>,
    ) -> Option<Self> {
        let find = |name: &str| all.iter().find(|g| g.interface == name).map(|g| g.number);
        let ext = find(ext::Manager::interface().name).filter(|_| !older);
        if let Some(n) = ext {
            return Some(Self::Ext(registry.bind(n, 1, queue, ())));
        }
        let wlr = find(wlr::Manager::interface().name)?;
        // The first version doesn't tell of text that is merely selected.
        Some(Self::Wlr(registry.bind(wlr, 1, queue, ())))
    }
    pub fn device(&self, seat: &WlSeat, queue: &QueueHandle<State>) -> Device {
        match self {
            Self::Ext(m) => Device::Ext(m.get_data_device(seat, queue, ())),
            Self::Wlr(m) => Device::Wlr(m.get_data_device(seat, queue, ())),
        }
    }
    /// Offers all of the content, and serves it until something replaces it.
    pub fn source(&self, content: Arc<Content>, queue: &QueueHandle<State>) -> Source {
        let names: Vec<_> = content.names().map(String::from).collect();
        let source = match self {
            Self::Ext(m) => Source::Ext(m.create_data_source(queue, content)),
            Self::Wlr(m) => Source::Wlr(m.create_data_source(queue, content)),
        };
        for name in names {
            source.offer(name);
        }
        source
    }
}

impl Device {
    pub fn set(&self, source: &Source) {
        match (self, source) {
            (Self::Ext(d), Source::Ext(s)) => d.set_selection(Some(s)),
            (Self::Wlr(d), Source::Wlr(s)) => d.set_selection(Some(s)),
            _ => unreachable!("one manager made both"),
        }
    }
}

impl Offer {
    /// Has the app write its content there.
    pub fn receive(&self, name: String, to: BorrowedFd) {
        both!(self, o => o.receive(name, to));
    }
    pub fn destroy(&self) {
        both!(self, o => o.destroy());
    }
}

impl Source {
    fn offer(&self, name: String) {
        both!(self, s => s.offer(name));
    }
    pub fn destroy(&self) {
        both!(self, s => s.destroy());
    }
}

/// The first of them, which is the only one nearly everywhere.
pub fn first_seat(
    registry: &WlRegistry,
    all: &[Global],
    queue: &QueueHandle<State>,
) -> Option<WlSeat> {
    let name = WlSeat::interface().name;
    let seat = all.iter().find(|g| g.interface == name)?;
    Some(registry.bind(seat.number, 1, queue, ()))
}

macro_rules! listen {
    ($protocol:ident, $kind:ident) => {
        impl Dispatch<$protocol::Device, ()> for State {
            fn event(
                state: &mut Self,
                _: &$protocol::Device,
                event: $protocol::device::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                use $protocol::device::Event;
                match event {
                    Event::DataOffer { id } => {
                        state.arriving.push(Arriving::new(Offer::$kind(id)));
                    },
                    Event::Selection { id } => state.on_selection(id.map(Offer::$kind)),
                    Event::PrimarySelection { id: Some(id) } => state.ignore(&Offer::$kind(id)),
                    Event::Finished => state.lose_desktop(GONE),
                    _ => {}
                }
            }
            event_created_child!(State, $protocol::Device, [
                $protocol::device::EVT_DATA_OFFER_OPCODE => ($protocol::Offer, ()),
            ]);
        }

        impl Dispatch<$protocol::Offer, ()> for State {
            fn event(
                state: &mut Self,
                offer: &$protocol::Offer,
                event: $protocol::offer::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                let offer = Offer::$kind(offer.clone());
                if let $protocol::offer::Event::Offer { mime_type } = event
                    && let Some(arriving) = state.arriving.iter_mut().find(|a| a.is(&offer))
                {
                    arriving.add(mime_type);
                }
            }
        }

        impl Dispatch<$protocol::Source, Arc<Content>> for State {
            fn event(
                state: &mut Self,
                source: &$protocol::Source,
                event: $protocol::source::Event,
                content: &Arc<Content>,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                use $protocol::source::Event;
                match event {
                    Event::Send { mime_type, fd } => state.pastes.begin(content, &mime_type, fd),
                    Event::Cancelled => state.on_cancelled(&Source::$kind(source.clone())),
                    _ => {}
                }
            }
        }

        impl Dispatch<$protocol::Manager, ()> for State {
            fn event(
                _: &mut Self,
                _: &$protocol::Manager,
                _: $protocol::manager::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    };
}
listen!(ext, Ext);
listen!(wlr, Wlr);

impl Dispatch<WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
            && let Some(all) = &mut state.globals
        {
            all.push(Global {
                number: name,
                interface,
            });
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlCallback, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            state.on_answer();
        }
    }
}
