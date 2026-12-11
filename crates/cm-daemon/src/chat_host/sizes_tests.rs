use cm_proto::{ChatHostRole, TtySize};

use super::super::fit::{DEFAULT_SIZE, SizeOwner};
use super::super::tap::fixture;

fn size(cols: u16, rows: u16) -> TtySize {
    TtySize { cols, rows }
}

#[tokio::test(start_paused = true)]
async fn the_last_phone_to_ask_has_the_terminal_and_the_app_hears_which() {
    let fixture = fixture::host();
    let host = &fixture.host;
    let generation = fixture::terminal(host, 100, 30);
    let mut pace = host.size_pace(generation);
    let mut owners = host.size_owners();
    let one = host.phone_opened(1, "p1".into(), "Phone 1");
    let two = host.phone_opened(2, "p2".into(), "Phone 2");

    one.claim(size(46, 20));
    assert_eq!(
        *owners.borrow_and_update(),
        SizeOwner::Phone {
            seat: 1,
            size: size(46, 20)
        }
    );
    assert_eq!(pace.due().await, size(46, 20));
    fixture::resize(host, generation, 46, 20);
    pace.applied(size(46, 20));
    let fit = host.view().terminal_fit.unwrap();
    assert_eq!((fit.phone.as_str(), fit.cols, fit.rows), ("p1", 46, 20));

    two.claim(size(60, 24));
    assert_eq!(pace.due().await, size(60, 24));
    fixture::resize(host, generation, 60, 24);
    pace.applied(size(60, 24));
    let fit = host.view().terminal_fit.unwrap();
    assert_eq!((fit.phone.as_str(), fit.cols, fit.rows), ("p2", 60, 24));
    assert_eq!(host.phone_size(), Some(size(60, 24)));

    // The first letting go changes nothing; the last does, back to the default with no window.
    one.release();
    assert_eq!(host.phone_size(), Some(size(60, 24)));
    drop(two);
    assert_eq!(*owners.borrow_and_update(), SizeOwner::Nobody);
    assert_eq!(pace.due().await, DEFAULT_SIZE);
    assert_eq!(host.view().terminal_fit, None);
}

#[tokio::test(start_paused = true)]
async fn a_window_attaching_takes_the_size_back_and_leaving_leaves_it_to_nobody() {
    let fixture = fixture::host();
    let host = &fixture.host;
    let generation = fixture::terminal(host, 100, 30);
    let mut pace = host.size_pace(generation);
    let owners = host.size_owners();
    let window = host.watch(ChatHostRole::Terminal, None, 1).unwrap();
    assert_eq!(*owners.borrow(), SizeOwner::Window);
    host.window_resized(size(110, 32));
    assert_eq!(pace.due().await, size(110, 32));
    fixture::resize(host, generation, 110, 32);
    pace.applied(size(110, 32));

    let phone = host.phone_opened(1, "p1".into(), "Phone 1");
    phone.claim(size(46, 20));
    assert_eq!(pace.due().await, size(46, 20));
    fixture::resize(host, generation, 46, 20);
    pace.applied(size(46, 20));
    // Its resizes are kept aside while the phone has it.
    host.window_resized(size(120, 36));
    pace.take_ask();
    assert!(!pace.is_urgent());

    // Another window attaches: it takes the size back at once, at the size asked for last.
    let again = host.watch(ChatHostRole::Terminal, None, 2).unwrap();
    pace.take_ask();
    assert!(pace.is_urgent());
    assert_eq!(pace.due().await, size(120, 36));
    assert_eq!(*owners.borrow(), SizeOwner::Window);
    drop(window);

    host.viewer_left(ChatHostRole::Terminal, 2);
    assert_eq!(*owners.borrow(), SizeOwner::Nobody);
    drop(again);
    drop(phone);
}
