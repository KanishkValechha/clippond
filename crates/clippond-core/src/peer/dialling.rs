//! Attempts to connect, and why they fail.

use super::{
    Peer, ping,
    state::{BULK, Dial, State},
    with_jitter,
};
use crate::{
    api::Unreachable,
    connection::{self, Greeted},
    engine::Core,
    lock,
    net::PathAddr,
    tls,
};
use std::{io, sync::Arc, time::Duration};
use tokio::{
    task::JoinSet,
    time::{Instant, timeout},
};

/// Every attempt gets this long, so that kicks arriving often can't end each
/// one just before it succeeds.
const DIAL_AT_LEAST: Duration = Duration::from_millis(250);

/// Why a device can't be reached. The most telling one is shown.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Trouble {
    None,
    NoAnswer,
    NotRunning,
    /// Something is there, and ended the connection before greeting us.
    HungUp,
    WrongDevice,
    Version,
    NotTrusted,
}

impl Trouble {
    /// Nobody there took up our time or had to give up any, so trying again
    /// soon bothers nobody.
    pub(super) fn is_absence(self) -> bool {
        matches!(self, Self::None | Self::NoAnswer | Self::NotRunning)
    }

    fn from_error(e: io::Error) -> Self {
        use io::ErrorKind::{
            BrokenPipe, ConnectionAborted, ConnectionRefused, ConnectionReset, InvalidData,
            UnexpectedEof,
        };
        use rustls::{AlertDescription, Error};
        match e.get_ref().and_then(|e| e.downcast_ref::<Error>()) {
            Some(Error::AlertReceived(AlertDescription::NoApplicationProtocol)) => Self::Version,
            Some(Error::AlertReceived(AlertDescription::AccessDenied)) => Self::NotTrusted,
            Some(Error::InvalidCertificate(_)) => Self::WrongDevice,
            _ => match e.kind() {
                ConnectionRefused => Self::NotRunning,
                UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe | InvalidData => {
                    Self::HungUp
                }
                _ => Self::NoAnswer,
            },
        }
    }

    pub(super) fn shown(self) -> Unreachable {
        match self {
            Self::None | Self::NoAnswer | Self::HungUp => Unreachable::NoAnswer,
            Self::NotRunning => Unreachable::NotRunning,
            Self::WrongDevice => Unreachable::WrongDevice,
            Self::Version => Unreachable::Version,
            Self::NotTrusted => Unreachable::NotTrusted,
        }
    }
}

/// One connection attempt. However its task ends, the next one gets planned.
struct Attempt {
    core: Arc<Core>,
    peer: Arc<Peer>,
    slot: usize,
    number: u64,
    trouble: Trouble,
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.peer
            .dial_failed(&self.core, self.slot, self.number, self.trouble);
    }
}

impl Peer {
    pub(super) fn start_dial(
        self: &Arc<Self>,
        core: &Arc<Core>,
        st: &mut State,
        slot: usize,
        addrs: Vec<PathAddr>,
    ) {
        let dial = self.dial(core, slot, addrs);
        let s = &mut st.slots[slot];
        s.redial = false;
        s.dial = Some(dial);
    }

    pub(super) fn dial(
        self: &Arc<Self>,
        core: &Arc<Core>,
        slot: usize,
        addrs: Vec<PathAddr>,
    ) -> Dial {
        let number = core.next_number();
        let (core2, peer) = (core.clone(), self.clone());
        let task = core.spawn(async move {
            // Made in here, because a runtime that is shutting down drops new
            // tasks on the spot, and our caller holds the lock this needs.
            let mut attempt = Attempt {
                core: core2,
                peer,
                slot,
                number,
                trouble: Trouble::NoAnswer,
            };
            match dial_all(&attempt.core, &attempt.peer, addrs).await {
                Ok(g) => attempt
                    .peer
                    .add_connection(&attempt.core, g, slot == BULK, Some(number)),
                Err(t) => attempt.trouble = t,
            }
        });
        Dial {
            number,
            started: Instant::now(),
            task,
        }
    }

    /// Does nothing if the attempt succeeded or has been replaced.
    fn dial_failed(&self, core: &Core, slot: usize, number: u64, trouble: Trouble) {
        let mut st = lock(&self.state);
        let connected = st.connected();
        if let Some(i) = st.extra_dials.iter().position(|t| t.dial.number == number) {
            // It was one more try, so it says nothing about the next.
            st.extra_dials.remove(i);
            self.wake.notify_one();
            return;
        }
        let eager = st.eager_interval(core);
        let s = &mut st.slots[slot];
        let late = s.late.iter().position(|d| d.number == number);
        let dial = s.dial.take_if(|d| d.number == number);
        if let Some(i) = late {
            s.late.remove(i);
        } else if dial.is_none() {
            return;
        }
        s.trouble = trouble;
        s.refusals = if trouble == Trouble::NotTrusted {
            s.refusals + 1
        } else {
            0
        };
        let mut wait = if connected && slot != BULK {
            core.timings.spare_retry
        } else {
            core.timings.retry_after(s.failures + 1)
        };
        match eager.filter(|every| s.trouble.is_absence() && wait > *every) {
            // Not counted, or one that comes back and hangs up once would meet
            // the longest wait straight away.
            Some(every) => wait = every,
            None => s.failures += 1,
        }
        // If it was late, a fresh one is under way or planned.
        if let Some(d) = dial {
            // Counted from the start, because an attempt can take seconds to fail.
            s.next = d.started + with_jitter(wait);
        }
        drop(st);
        self.wake.notify_one();
    }

    /// Something changed, so waiting longer makes no sense. `fresh` dials even
    /// beside connections that seem fine.
    pub fn retry_now(&self, core: &Core, fresh: bool, probe: Option<Duration>) {
        let now = Instant::now();
        let mut st = lock(&self.state);
        st.short_lived = 0;
        if fresh {
            st.stop_dialling();
        }
        for s in &mut st.slots {
            s.failures = 0;
            s.next = now;
            s.redial |= fresh;
            // An attempt under way may be stuck on a network that has gone.
            let stuck = s.dial.take_if(|d| now - d.started > DIAL_AT_LEAST);
            for d in s.late.drain(..).chain(stuck) {
                d.task.abort();
            }
        }
        if let Some(limit) = probe {
            for c in &st.connections {
                ping(core, c, limit);
            }
        }
        drop(st);
        self.wake.notify_one();
    }

    /// Discovery has another address to try.
    pub fn address_found(&self) {
        self.wake.notify_one();
    }
}

/// Dials every address at once. The first to prove the device's key and greet
/// us wins. We greet only the winner, so the device never counts the others.
async fn dial_all(
    core: &Arc<Core>,
    peer: &Arc<Peer>,
    addrs: Vec<PathAddr>,
) -> Result<Greeted, Trouble> {
    let mut trouble = Trouble::NoAnswer;
    let mut all = JoinSet::new();
    for to in addrs {
        let (core, peer) = (core.clone(), peer.clone());
        all.spawn(async move {
            dial_one(&core, &peer, to)
                .await
                .map_err(Trouble::from_error)
        });
    }
    let race = async {
        while let Some(r) = all.join_next().await {
            match r {
                Ok(Ok(g)) => return Some(g),
                Ok(Err(t)) => trouble = trouble.max(t),
                Err(_) => {}
            }
        }
        None
    };
    match timeout(core.timings.dial, race).await {
        Ok(Some(g)) => Ok(g),
        _ => Err(trouble),
    }
}

async fn dial_one(core: &Core, peer: &Peer, to: PathAddr) -> io::Result<Greeted> {
    let suspensions = core.suspensions();
    let io = core.net.dial(to.addr).await?;
    let connector = tokio_rustls::TlsConnector::from(peer.tls.clone());
    let io = connector.connect(tls::server_name(), io).await?;
    let (mut frames, out) = connection::split(io.into(), peer.heard(core));
    // In TLS 1.3 the handshake ends here before the other side has judged our
    // key, so nothing counts until it speaks.
    let theirs = frames.hello().await?;
    let (class, dialled, remote_ip) = (to.class, Some(to.addr), to.addr.ip());
    Ok(Greeted {
        frames,
        out,
        theirs,
        we_greeted: false,
        class,
        dialled,
        remote_ip,
        suspensions,
    })
}
