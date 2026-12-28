//! A firewall that keeps the other device out.

use super::*;

#[gpui::test]
fn a_firewall_in_the_way_is_named_with_the_command(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    assert!(b.node("firewall").is_none());
    let look_again = |b: &mut Bench| {
        b.show(false);
        b.show(true);
    };
    b.system.firewall_lets_in.set(Some(false));
    look_again(&mut b);
    assert!(
        b.says("firewall")
            .contains("may be keeping other devices out")
    );
    assert_eq!(b.says("firewall-command"), "sudo ufw allow clippond");
    // It has nothing to do with the devices nearby, and hides nothing.
    assert!(b.node("qr").is_some() && b.node("nobody").is_some());

    let seen = Arc::<Mutex<Vec<bool>>>::default();
    let sink = seen.clone();
    b.clipboard.subscribe(Box::new(move |e| {
        if let Event::Changed(s) = e {
            sink.lock().unwrap().push(s.flags.concealed);
        }
    }));
    b.tab_to("copy-command");
    b.keys("enter");
    let copied = b.clipboard.contents();
    assert_eq!(copied.as_text(), Some("sudo ufw allow clippond"));
    // The mark that keeps it from other devices.
    assert_eq!(*seen.lock().unwrap(), [true]);
    let said = b.node("firewall").unwrap();
    assert!(said.live && said.value.starts_with("Copied."), "{said:?}");
    // Whoever runs it leaves the popup for that.
    b.system.firewall_lets_in.set(Some(true));
    look_again(&mut b);
    assert!(b.node("firewall").is_none());
}

#[gpui::test]
fn a_firewall_nobody_can_look_into_is_named_until_something_is_paired(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    for (lets_in, shows) in [(Some(true), false), (None, false), (Some(false), true)] {
        b.system.firewall_lets_in.set(lets_in);
        b.go(Page::Home);
        assert!(b.node("firewall").is_none(), "nothing is being paired");
        b.go(Page::Pair);
        assert_eq!(b.node("firewall").is_some(), shows, "{lets_in:?}");
    }
    b.system.firewall_lets_in.set(None);
    b.go(Page::Home);
    b.view(offering());
    assert!(b.node("firewall").is_some());
}
