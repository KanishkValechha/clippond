//! Sleep, wake and the battery, from logind and UPower. Without them the engine
//! finds out about sleep by itself, a little later, and takes the computer to be
//! plugged in.

use futures_lite::StreamExt;
use zbus::{Connection, OwnedFd};

#[zbus::proxy(
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1",
    interface = "org.freedesktop.login1.Manager"
)]
trait Login {
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;
    #[zbus(signal)]
    fn prepare_for_sleep(&self, sleeps: bool) -> zbus::Result<()>;
}

#[zbus::proxy(
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower",
    interface = "org.freedesktop.UPower"
)]
trait Power {
    #[zbus(property)]
    fn on_battery(&self) -> zbus::Result<bool>;
}

/// Both run on a thread of their own. The computer stays awake for as long as
/// `will_sleep` takes, usually up to 5 seconds.
pub fn on_sleep(will_sleep: impl Fn() + Send + 'static, did_wake: impl Fn() + Send + 'static) {
    in_background("sleep", move || async move {
        let login = LoginProxy::new(&Connection::system().await?).await?;
        let mut news = login.receive_prepare_for_sleep().await?;
        let hold = || login.inhibit("sleep", "Clippond", "Tells your other devices", "delay");
        let mut held = hold().await.ok();
        while let Some(news) = news.next().await {
            if news.args()?.sleeps {
                will_sleep();
                // Now it may.
                held = None;
            } else {
                did_wake();
                held = hold().await.ok();
            }
        }
        drop(held);
        Ok(())
    });
}

/// On a thread of its own, now and whenever it changes: whether to go easy on power.
pub fn on_battery(tell: impl Fn(bool) + Send + 'static) {
    in_background("battery", move || async move {
        let power = PowerProxy::new(&Connection::system().await?).await?;
        // The first one is how it is now.
        let mut changes = power.receive_on_battery_changed().await;
        while let Some(change) = changes.next().await {
            tell(change.get().await?);
        }
        Ok(())
    });
}

/// Without the service there is nothing to hear, and that is no problem.
fn in_background<W>(name: &str, work: impl FnOnce() -> W + Send + 'static)
where
    W: Future<Output = zbus::Result<()>>,
{
    let thread = std::thread::Builder::new().name(name.into());
    let _ = thread.spawn(|| zbus::block_on(work()));
}
