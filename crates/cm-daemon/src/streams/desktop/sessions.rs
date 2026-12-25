//! Which desktop apps are open or opening, one per account and app, and what waits to reach each:
//! Claude Desktop's `claude://` links, and the web pages of Google Chrome, which
//! also wait here while no stream for them runs (`crate::guest_browser`).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::DesktopApp;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::link_gate::LinkGate;

/// Links waiting for one stream, and pages waiting for one account's Google Chrome.
const LINK_QUEUE: usize = 8;
/// How long a page waits for Google Chrome, and how long the app is asked to show it.
const PAGE_LIFETIME: Duration = Duration::from_secs(5 * 60);

/// Shared by the daemon and what asks for pages to be shown.
#[derive(Clone, Default)]
pub(crate) struct DesktopSessions {
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    open: HashMap<(InstanceId, DesktopApp), Sink>,
    /// What waits for each account's Google Chrome.
    chrome: HashMap<InstanceId, Waiting>,
    /// How many pages ever waited: the number of the next.
    waited: u64,
}

/// A link on its way to a stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Link {
    pub(crate) url: String,
    /// A program in Linux asked for it, not the person.
    pub(crate) from_guest: bool,
}

/// Where an open or opening stream's links go.
struct Sink {
    sender: mpsc::Sender<Link>,
    /// What lets Claude Desktop's links through; Google Chrome's pages pass without it.
    gate: LinkGate,
    /// The app runs; until then its links wait.
    is_running: bool,
}

/// A page that waits for Google Chrome.
struct Page {
    /// Its own among all that ever waited.
    number: u64,
    since: Instant,
    link: Link,
    /// The person asked for it, whether or not it may take the focus.
    is_persons: bool,
}

#[derive(Default)]
struct Waiting {
    pages: VecDeque<Page>,
    /// When the app was last asked to show Google Chrome; none once a stream took the account.
    wanted: Option<Instant>,
    /// The person asked for it since, not only programs in Linux: the app may open it at once.
    is_persons: bool,
    /// They asked for Google Chrome itself since, not only for pages.
    is_itself: bool,
}

impl Waiting {
    fn expire(&mut self, now: Instant) {
        let is_old = |at: Instant| now.saturating_duration_since(at) >= PAGE_LIFETIME;
        while self.pages.front().is_some_and(|page| is_old(page.since)) {
            self.pages.pop_front();
        }
        if self.wanted.is_some_and(is_old) {
            self.wanted = None;
            self.is_persons = false;
            self.is_itself = false;
        }
    }

    /// Only the newest few wait.
    fn push(&mut self, page: Page) {
        if self.pages.len() >= LINK_QUEUE {
            self.pages.pop_front();
        }
        self.pages.push_back(page);
    }

    /// Without the page `number`, Google Chrome is wanted only for what else there is.
    fn take_back(&mut self, number: u64) {
        let Some(index) = self.pages.iter().position(|page| page.number == number) else {
            return;
        };
        self.pages.remove(index);
        self.is_persons = self.is_itself || self.pages.iter().any(|page| page.is_persons);
        if self.pages.is_empty() && !self.is_itself {
            self.wanted = None;
        }
    }
}

/// What became of a page asked to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shown {
    /// Google Chrome runs and its stream took the page.
    Running,
    /// A stream is opening Google Chrome; the page goes to it once it runs.
    Opening,
    /// No stream: the page waits, and the app has to be asked for one; `is_persons` once the
    /// person asked for something while it waits, not only programs in Linux.
    Wanted { is_persons: bool },
}

/// A page that had to wait for the account's Google Chrome when it was asked for. It goes on
/// waiting without this.
pub(crate) struct WaitingPage {
    sessions: DesktopSessions,
    instance: InstanceId,
    number: u64,
}

impl WaitingPage {
    /// It is of no use any more, and not shown. One that Google Chrome has by now stays there.
    pub(crate) fn take_back(self) {
        if let Some(waiting) = self.sessions.state().chrome.get_mut(&self.instance) {
            waiting.take_back(self.number);
        }
    }
}

/// An account whose Google Chrome the app is asked to show (`desktop.wanted`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WantedChrome {
    pub(crate) instance: InstanceId,
    /// The person asked for it, not only programs in Linux.
    pub(crate) is_persons: bool,
}

impl DesktopSessions {
    /// The account's one `app`, until the claim is dropped; `None` while it has one.
    pub(super) fn claim(
        &self,
        instance: InstanceId,
        app: DesktopApp,
    ) -> Option<(Claim, mpsc::Receiver<Link>)> {
        let mut state = self.state();
        if state.open.contains_key(&(instance, app)) {
            return None;
        }
        let (sender, receiver) = mpsc::channel(LINK_QUEUE);
        state.open.insert(
            (instance, app),
            Sink {
                sender,
                gate: LinkGate::default(),
                is_running: false,
            },
        );
        if app == DesktopApp::Chrome
            && let Some(waiting) = state.chrome.get_mut(&instance)
        {
            // What still waits now goes with this stream, however long the app takes to
            // install and start.
            waiting.expire(Instant::now());
            waiting.wanted = None;
            waiting.is_itself = false;
        }
        let claim = Claim {
            sessions: self.clone(),
            key: (instance, app),
        };
        Some((claim, receiver))
    }

    /// The claimed app runs: pages that waited for Google Chrome go to its stream.
    pub(super) fn running(&self, instance: InstanceId, app: DesktopApp) {
        let mut state = self.state();
        let State { open, chrome, .. } = &mut *state;
        let Some(sink) = open.get_mut(&(instance, app)) else {
            return;
        };
        sink.is_running = true;
        if app != DesktopApp::Chrome {
            return;
        }
        let Some(waiting) = chrome.remove(&instance) else {
            return;
        };
        for page in waiting.pages {
            if sink.sender.try_send(page.link).is_err() {
                tracing::debug!(%instance, "Google Chrome's stream could not take a waiting page");
            }
        }
    }

    /// Hands a `claude://` link a program in Linux asked for to the open Claude Desktop stream
    /// of `instance` alone, which gets it without the keyboard focus: a few a minute, no
    /// repeats. False when it has none, is behind, or does not let it through.
    pub(crate) fn hand_link_from_guest(&self, instance: InstanceId, link: String) -> bool {
        let mut state = self.state();
        let Some(sink) = state.open.get_mut(&(instance, DesktopApp::Claude)) else {
            return false;
        };
        if sink.sender.capacity() == 0 || !sink.gate.admits(&link, Instant::now()) {
            return false;
        }
        sink.sender
            .try_send(Link {
                url: link,
                from_guest: true,
            })
            .is_ok()
    }

    /// Whether the account's Claude Desktop runs, so that a link reaches it.
    pub(crate) fn is_claude_running(&self, instance: InstanceId) -> bool {
        self.state()
            .open
            .get(&(instance, DesktopApp::Claude))
            .is_some_and(|sink| sink.is_running)
    }

    /// The accounts whose Claude Desktop runs.
    pub(crate) fn with_claude(&self) -> Vec<InstanceId> {
        self.state()
            .open
            .iter()
            .filter(|((_, app), sink)| *app == DesktopApp::Claude && sink.is_running)
            .map(|((instance, _), _)| *instance)
            .collect()
    }

    /// Hands the account's running Claude Desktop a `claude://` link the person asked for,
    /// which brings it to the front. False when it does not run or is behind.
    pub(crate) fn hand_link(&self, instance: InstanceId, link: String) -> bool {
        let state = self.state();
        let sink = state.open.get(&(instance, DesktopApp::Claude));
        let Some(sink) = sink.filter(|sink| sink.is_running) else {
            return false;
        };
        sink.sender
            .try_send(Link {
                url: link,
                from_guest: false,
            })
            .is_ok()
    }

    /// Shows `page` in the account's Google Chrome, or only the app itself without one, as the
    /// person asked (`is_persons`) or only a program in Linux. Also returns the page where it has
    /// to wait.
    pub(crate) fn show(
        &self,
        instance: InstanceId,
        page: Option<Link>,
        is_persons: bool,
    ) -> (Shown, Option<WaitingPage>) {
        let now = Instant::now();
        let mut state = self.state();
        let State {
            open,
            chrome,
            waited,
        } = &mut *state;
        let sink = open.get(&(instance, DesktopApp::Chrome));
        if let Some(sink) = sink.filter(|sink| sink.is_running) {
            if let Some(page) = page
                && sink.sender.try_send(page).is_err()
            {
                tracing::debug!(%instance, "Google Chrome's stream is behind; a page was dropped");
            }
            return (Shown::Running, None);
        }
        let is_opening = sink.is_some();
        let waiting = chrome.entry(instance).or_default();
        // A stream that is opening takes what waited, whatever its age.
        if !is_opening {
            waiting.expire(now);
        }
        let is_itself = page.is_none();
        let page = page.map(|link| {
            let number = *waited;
            *waited += 1;
            waiting.push(Page {
                number,
                since: now,
                link,
                is_persons,
            });
            WaitingPage {
                sessions: self.clone(),
                instance,
                number,
            }
        });
        if is_opening {
            return (Shown::Opening, page);
        }
        waiting.wanted = Some(now);
        waiting.is_persons |= is_persons;
        waiting.is_itself |= is_itself;
        let is_persons = waiting.is_persons;
        (Shown::Wanted { is_persons }, page)
    }

    /// The accounts whose Google Chrome the app is asked to show and no stream opens yet.
    pub(crate) fn wanted(&self) -> Vec<WantedChrome> {
        let now = Instant::now();
        let mut state = self.state();
        let mut wanted: Vec<WantedChrome> = state
            .chrome
            .iter_mut()
            .filter_map(|(instance, waiting)| {
                waiting.expire(now);
                waiting.wanted.map(|_| WantedChrome {
                    instance: *instance,
                    is_persons: waiting.is_persons,
                })
            })
            .collect();
        wanted.sort_unstable_by_key(|wanted| wanted.instance);
        wanted
    }

    /// The account stopped or is gone: what waited for its Google Chrome is not shown any more.
    pub(crate) fn forget(&self, instance: InstanceId) {
        self.state().chrome.remove(&instance);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Maps of ids stay consistent even if a holder panicked.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An account's one desktop app of a kind, until dropped.
pub(super) struct Claim {
    sessions: DesktopSessions,
    key: (InstanceId, DesktopApp),
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.sessions.state().open.remove(&self.key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl DesktopSessions {
        /// What becomes of a page whose link says whom it is for.
        fn show_page(&self, instance: InstanceId, page: Option<Link>) -> Shown {
            let is_persons = page.as_ref().is_none_or(|page| !page.from_guest);
            self.show(instance, page, is_persons).0
        }

        /// A page of the person's that waits.
        fn wait_for(&self, instance: InstanceId, number: usize) -> WaitingPage {
            self.show(instance, page(number), true).1.unwrap()
        }

        /// What a Google Chrome that starts now is given.
        fn opened(&self, instance: InstanceId) -> Vec<Link> {
            let (_claim, mut links) = self.claim(instance, DesktopApp::Chrome).unwrap();
            self.running(instance, DesktopApp::Chrome);
            taken(&mut links)
        }
    }

    fn taken(receiver: &mut mpsc::Receiver<Link>) -> Vec<Link> {
        std::iter::from_fn(|| receiver.try_recv().ok()).collect()
    }

    fn page(number: usize) -> Option<Link> {
        Some(Link {
            url: format!("https://example.com/{number}"),
            from_guest: number % 2 == 1,
        })
    }

    #[test]
    fn an_account_has_one_of_each_desktop_app_at_a_time() {
        let sessions = DesktopSessions::default();
        let (first, second) = (InstanceId::generate(), InstanceId::generate());
        let desktop = sessions.claim(first, DesktopApp::Claude).unwrap();
        assert!(sessions.claim(first, DesktopApp::Claude).is_none());
        let chrome = sessions.claim(first, DesktopApp::Chrome).unwrap();
        assert!(sessions.claim(first, DesktopApp::Chrome).is_none());
        let other = sessions.claim(second, DesktopApp::Claude).unwrap();
        drop(desktop);
        assert!(
            sessions.claim(first, DesktopApp::Claude).is_some(),
            "free again once it closed"
        );
        drop((chrome, other));
        assert!(sessions.claim(first, DesktopApp::Chrome).is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn pages_wait_for_google_chrome_and_reach_it_once_it_runs() {
        let sessions = DesktopSessions::default();
        let instance = InstanceId::generate();
        assert_eq!(
            sessions.show_page(instance, page(0)),
            Shown::Wanted { is_persons: true }
        );
        assert_eq!(
            sessions.wanted(),
            [WantedChrome {
                instance,
                is_persons: true
            }]
        );
        // A stream takes the account: the app is no longer asked, and what comes meanwhile
        // waits too.
        let (_claim, mut links) = sessions.claim(instance, DesktopApp::Chrome).unwrap();
        assert!(sessions.wanted().is_empty());
        assert_eq!(sessions.show_page(instance, page(1)), Shown::Opening);
        assert!(taken(&mut links).is_empty(), "not before it runs");
        sessions.running(instance, DesktopApp::Chrome);
        assert_eq!(
            taken(&mut links),
            [page(0).unwrap(), page(1).unwrap()],
            "in order"
        );
        // The same page again is not dropped as a repeat.
        assert_eq!(sessions.show_page(instance, page(1)), Shown::Running);
        assert_eq!(sessions.show_page(instance, page(1)), Shown::Running);
        assert_eq!(sessions.show_page(instance, None), Shown::Running);
        assert_eq!(taken(&mut links).len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_newest_few_pages_wait_and_not_for_long() {
        let sessions = DesktopSessions::default();
        let instance = InstanceId::generate();
        for number in 0..LINK_QUEUE + 3 {
            sessions.show_page(instance, page(number));
        }
        {
            let (_claim, mut links) = sessions.claim(instance, DesktopApp::Chrome).unwrap();
            sessions.running(instance, DesktopApp::Chrome);
            let pages = taken(&mut links);
            assert_eq!(pages.len(), LINK_QUEUE);
            assert_eq!(pages[0], page(3).unwrap());
        }
        sessions.show_page(instance, page(1));
        tokio::time::advance(PAGE_LIFETIME).await;
        assert!(sessions.wanted().is_empty(), "the want expired with it");
        let (_claim, mut links) = sessions.claim(instance, DesktopApp::Chrome).unwrap();
        sessions.running(instance, DesktopApp::Chrome);
        assert!(taken(&mut links).is_empty());
    }

    #[test]
    fn a_failed_opening_keeps_the_pages_and_a_forgotten_account_does_not() {
        let sessions = DesktopSessions::default();
        let instance = InstanceId::generate();
        sessions.show_page(instance, page(0));
        drop(sessions.claim(instance, DesktopApp::Chrome).unwrap());
        assert!(
            sessions.wanted().is_empty(),
            "a failed opening is not asked for again by itself"
        );
        let (kept, mut links) = sessions.claim(instance, DesktopApp::Chrome).unwrap();
        sessions.running(instance, DesktopApp::Chrome);
        assert_eq!(taken(&mut links), [page(0).unwrap()]);
        drop(kept);
        sessions.show_page(instance, page(1));
        sessions.forget(instance);
        assert!(sessions.wanted().is_empty());
        let (_claim, mut links) = sessions.claim(instance, DesktopApp::Chrome).unwrap();
        sessions.running(instance, DesktopApp::Chrome);
        assert!(taken(&mut links).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_taken_back_is_not_shown_and_every_other_is() {
        let sessions = DesktopSessions::default();
        let (instance, other) = (InstanceId::generate(), InstanceId::generate());
        let wanted = |is_persons| {
            vec![WantedChrome {
                instance,
                is_persons,
            }]
        };
        // Nothing else waits: nobody wants Google Chrome any more.
        sessions.wait_for(instance, 0).take_back();
        assert!(sessions.wanted().is_empty());
        assert!(sessions.opened(instance).is_empty());

        // The same address asked for by somebody else is another page.
        sessions.show_page(instance, page(1));
        let first = sessions.wait_for(instance, 2);
        sessions.show_page(instance, page(2));
        let elsewhere = sessions.wait_for(other, 2);
        first.take_back();
        assert_eq!(sessions.wanted().len(), 2);
        elsewhere.take_back();
        assert_eq!(sessions.wanted(), wanted(true));
        assert_eq!(
            sessions.opened(instance),
            [page(1).unwrap(), page(2).unwrap()]
        );

        // What only Linux asked for is offered, as if the person had asked for nothing.
        let persons = sessions.wait_for(instance, 0);
        sessions.show_page(instance, page(1));
        persons.take_back();
        assert_eq!(sessions.wanted(), wanted(false));
        // Whoever wants the browser itself still does.
        let persons = sessions.wait_for(instance, 0);
        sessions.show_page(instance, None);
        persons.take_back();
        assert_eq!(sessions.wanted(), wanted(true));
        assert_eq!(sessions.opened(instance), [page(1).unwrap()]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_is_taken_back_until_google_chrome_has_it() {
        let sessions = DesktopSessions::default();
        let instance = InstanceId::generate();
        let (early, late) = (
            sessions.wait_for(instance, 0),
            sessions.wait_for(instance, 2),
        );
        let (claim, mut links) = sessions.claim(instance, DesktopApp::Chrome).unwrap();
        early.take_back();
        let opening = sessions.wait_for(instance, 4);
        sessions.running(instance, DesktopApp::Chrome);
        late.take_back();
        opening.take_back();
        assert_eq!(taken(&mut links), [page(2).unwrap(), page(4).unwrap()]);
        let (shown, waiting) = sessions.show(instance, page(6), true);
        assert_eq!(shown, Shown::Running);
        assert!(waiting.is_none(), "it has it at once");
        drop(claim);

        // One that is gone by itself takes nothing with it.
        let old = sessions.wait_for(instance, 0);
        tokio::time::advance(PAGE_LIFETIME).await;
        sessions.show_page(instance, page(2));
        old.take_back();
        assert_eq!(sessions.wanted().len(), 1);
        let forgotten = sessions.wait_for(instance, 0);
        sessions.forget(instance);
        sessions.show_page(instance, page(4));
        forgotten.take_back();
        assert_eq!(sessions.opened(instance), [page(4).unwrap()]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_long_installation_does_not_lose_the_pages() {
        let sessions = DesktopSessions::default();
        let instance = InstanceId::generate();
        sessions.show_page(instance, page(0));
        let (_claim, mut links) = sessions.claim(instance, DesktopApp::Chrome).unwrap();
        tokio::time::advance(PAGE_LIFETIME * 2).await;
        assert_eq!(sessions.show_page(instance, page(1)), Shown::Opening);
        sessions.running(instance, DesktopApp::Chrome);
        assert_eq!(taken(&mut links), [page(0).unwrap(), page(1).unwrap()]);
    }

    #[tokio::test(start_paused = true)]
    async fn what_only_linux_asked_for_is_not_the_persons_until_they_ask() {
        let sessions = DesktopSessions::default();
        let instance = InstanceId::generate();
        let wanted = |is_persons| {
            vec![WantedChrome {
                instance,
                is_persons,
            }]
        };
        assert_eq!(
            sessions.show_page(instance, page(1)),
            Shown::Wanted { is_persons: false }
        );
        assert_eq!(sessions.wanted(), wanted(false));
        assert_eq!(
            sessions.show_page(instance, None),
            Shown::Wanted { is_persons: true }
        );
        assert_eq!(
            sessions.show_page(instance, page(3)),
            Shown::Wanted { is_persons: true },
            "the person's stays"
        );
        assert_eq!(sessions.wanted(), wanted(true));
        tokio::time::advance(PAGE_LIFETIME).await;
        assert_eq!(
            sessions.show_page(instance, page(5)),
            Shown::Wanted { is_persons: false },
            "an old want is not the person's any more"
        );
    }

    #[test]
    fn a_link_from_linux_reaches_claude_desktop_without_the_focus() {
        let sessions = DesktopSessions::default();
        let instance = InstanceId::generate();
        let (_claude, mut claude) = sessions.claim(instance, DesktopApp::Claude).unwrap();
        sessions.running(instance, DesktopApp::Claude);
        assert!(sessions.hand_link_from_guest(instance, "claude://login/callback?code=one".into()));
        assert_eq!(
            taken(&mut claude),
            [Link {
                url: "claude://login/callback?code=one".into(),
                from_guest: true
            }]
        );
    }

    #[test]
    fn the_persons_link_reaches_claude_desktop_only_while_it_runs() {
        let sessions = DesktopSessions::default();
        let instance = InstanceId::generate();
        let link = "claude://resume?session=0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
        assert!(!sessions.hand_link(instance, link.into()), "not open");
        let (claim, mut claude) = sessions.claim(instance, DesktopApp::Claude).unwrap();
        assert!(!sessions.is_claude_running(instance));
        assert!(sessions.with_claude().is_empty());
        assert!(!sessions.hand_link(instance, link.into()), "still opening");
        sessions.running(instance, DesktopApp::Claude);
        assert!(sessions.is_claude_running(instance));
        assert_eq!(sessions.with_claude(), [instance]);
        // The same conversation may be asked for again at once.
        assert!(sessions.hand_link(instance, link.into()));
        assert!(sessions.hand_link(instance, link.into()));
        let persons = Link {
            url: link.into(),
            from_guest: false,
        };
        assert_eq!(taken(&mut claude), [persons.clone(), persons]);
        drop(claim);
        assert!(!sessions.is_claude_running(instance));
        assert!(!sessions.hand_link(instance, link.into()), "closed");
    }

    #[test]
    fn claude_links_never_reach_google_chrome() {
        let sessions = DesktopSessions::default();
        let instance = InstanceId::generate();
        let (_chrome, mut chrome) = sessions.claim(instance, DesktopApp::Chrome).unwrap();
        sessions.running(instance, DesktopApp::Chrome);
        assert!(
            !sessions.hand_link_from_guest(instance, "claude://login/callback?code=one".into())
        );
        assert!(taken(&mut chrome).is_empty());
    }
}
