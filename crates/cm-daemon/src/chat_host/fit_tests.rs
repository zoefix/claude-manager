use super::*;

fn size(cols: u16, rows: u16) -> TtySize {
    TtySize { cols, rows }
}

fn ask(size: TtySize, pace: Pace) -> Option<SizeAsk> {
    Some(SizeAsk { size, pace })
}

const PHONE: u64 = 7;
const OTHER: u64 = 8;

#[test]
fn a_window_sizes_the_terminal_until_a_phone_asks() {
    let mut fit = Fit::default();
    assert_eq!(fit.owner(), SizeOwner::Nobody);
    assert_eq!(
        fit.window_resized(size(100, 30)),
        ask(size(100, 30), Pace::Drag)
    );
    assert_eq!(fit.owner(), SizeOwner::Window);
    assert_eq!(fit.phone_size(), None);

    assert_eq!(
        fit.claim(PHONE, size(46, 20), Some(size(100, 30))),
        SizeAsk {
            size: size(46, 20),
            pace: Pace::Claim
        }
    );
    assert_eq!(
        fit.owner(),
        SizeOwner::Phone {
            seat: PHONE,
            size: size(46, 20)
        }
    );
    assert_eq!(fit.phone_size(), Some(size(46, 20)));
    // The window's resizes are only kept while the phone has it...
    assert_eq!(fit.window_resized(size(110, 32)), None);
    // ...and come back once the window takes it back.
    assert_eq!(fit.window_took(), ask(size(110, 32), Pace::Now));
    assert_eq!(fit.owner(), SizeOwner::Window);
    assert_eq!(fit.window_took(), None, "it has it already");
}

#[test]
fn the_last_phone_to_ask_has_it() {
    let mut fit = Fit::default();
    fit.window_resized(size(100, 30));
    fit.claim(PHONE, size(46, 20), Some(size(100, 30)));
    fit.claim(OTHER, size(60, 24), Some(size(46, 20)));
    assert_eq!(fit.phone_size(), Some(size(60, 24)));
    // The first phone letting go changes nothing: it no longer had it.
    assert_eq!(fit.release(PHONE, true), None);
    assert_eq!(fit.phone_size(), Some(size(60, 24)));
    // The window's size, not the first phone's, comes back.
    assert_eq!(fit.release(OTHER, true), ask(size(100, 30), Pace::Claim));
    assert_eq!(fit.owner(), SizeOwner::Window);
}

#[test]
fn a_phone_letting_go_without_a_window_leaves_the_default_to_nobody() {
    let mut fit = Fit::default();
    fit.claim(PHONE, size(46, 20), Some(size(100, 30)));
    assert_eq!(fit.release(PHONE, false), ask(DEFAULT_SIZE, Pace::Claim));
    assert_eq!(fit.owner(), SizeOwner::Nobody);
    assert_eq!(fit.release(PHONE, false), None);
}

#[test]
fn the_size_before_any_phone_is_the_windows_until_it_says() {
    let mut fit = Fit::default();
    fit.claim(PHONE, size(46, 20), Some(size(90, 28)));
    // A second claim keeps the size from before the first.
    fit.claim(PHONE, size(40, 20), Some(size(46, 20)));
    assert_eq!(fit.window_took(), ask(size(90, 28), Pace::Now));
}

#[test]
fn a_window_attaching_takes_it_back_but_not_one_coming_back() {
    let now = Instant::now();
    let mut fit = Fit::default();
    fit.window_resized(size(100, 30));
    fit.claim(PHONE, size(46, 20), Some(size(100, 30)));
    // A new `claude` let the window go: it watches the next one as it was.
    fit.window_will_return(now);
    assert_eq!(fit.window_attached(now + Duration::from_secs(1)), None);
    assert_eq!(fit.phone_size(), Some(size(46, 20)));
    // A window that attaches anew takes the size back.
    assert_eq!(
        fit.window_attached(now + Duration::from_secs(2)),
        ask(size(100, 30), Pace::Now)
    );
    // Coming back too late is attaching anew.
    fit.claim(PHONE, size(46, 20), None);
    fit.window_will_return(now);
    assert_eq!(
        fit.window_attached(now + RETURN_GRACE + Duration::from_secs(1)),
        ask(size(100, 30), Pace::Now)
    );
    // A window attaching while nobody or it has the size changes nothing but the owner.
    assert!(fit.window_left());
    assert_eq!(fit.window_attached(now), None);
    assert_eq!(fit.owner(), SizeOwner::Window);
}

#[test]
fn a_window_leaving_leaves_the_size_to_nobody_only_if_it_had_it() {
    let mut fit = Fit::default();
    assert!(!fit.window_left(), "nobody had it");
    fit.window_resized(size(100, 30));
    assert!(fit.window_left());
    assert_eq!(fit.owner(), SizeOwner::Nobody);
    fit.claim(PHONE, size(46, 20), None);
    assert!(!fit.window_left(), "the phone keeps it");
    assert_eq!(fit.phone_size(), Some(size(46, 20)));
}
