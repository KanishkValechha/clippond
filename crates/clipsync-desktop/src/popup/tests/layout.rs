//! Fitting on the screen, and scrolling.

use super::*;

#[gpui::test]
fn fits_on_the_screen(cx: &mut TestAppContext) {
    let many = View {
        nearby: (0..8)
            .map(|n| near(n, &format!("Computer {n}"), "Linux"))
            .collect(),
        ..offering()
    };
    let mut b = bench(cx, many.clone());
    let height = |b: &mut Bench| {
        b.nodes();
        b.popup.update(b.cx, |p, _| p.height())
    };
    let eight = height(&mut b);
    b.view(View {
        nearby: many.nearby[..5].to_vec(),
        ..many.clone()
    });
    assert_eq!(height(&mut b), eight, "a long list scrolls");
    b.view(View {
        nearby: many.nearby[..4].to_vec(),
        ..many.clone()
    });
    assert!(height(&mut b) < eight);

    // A small screen, with as much to say as there can be.
    b.view(many);
    let room = px(420.);
    b.popup.update(b.cx, |p, _| p.set_max_height(room));
    b.cx.simulate_resize(size(POPUP_WIDTH, room));
    let every_control_shows = |b: &mut Bench| {
        assert_eq!(height(b), room);
        for id in b.tab_order() {
            b.tab_to(&id);
            b.cx.run_until_parked();
            let place = b.focused_bounds().unwrap();
            let inside = place.top() >= px(0.) && place.bottom() <= room;
            assert!(inside, "{id} is at {place:?}");
            // Nor behind the title or the bottom.
            let middle = b.middle_bounds();
            let fixed = place.bottom() <= middle.top() || place.top() >= middle.bottom();
            let within = place.top() >= middle.top() && place.bottom() <= middle.bottom();
            assert!(
                fixed || within,
                "{id} is at {place:?}, the middle at {middle:?}"
            );
        }
    };
    every_control_shows(&mut b);
    b.view(View {
        notices: (0..6).map(not_saved).collect(),
        clipboard: Access::Denied,
        port: None,
        ..all_states()
    });
    b.go(Page::Home);
    every_control_shows(&mut b);
    // The last row too, with what it opens to.
    b.tab_to(&DeviceId([2; 32]).to_text());
    b.keys("down down down down down down down down enter");
    b.nodes();
    let place = b.focused_bounds().unwrap();
    let middle = b.middle_bounds();
    assert!(place.bottom() <= middle.bottom() && place.size.height > px(60.));
}
