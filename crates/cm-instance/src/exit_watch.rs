//! Which exit of a proxy counts: the one Claude sees, where somebody uses Claude through it.
//!
//! Some proxies send every site its own way, so other sites may see another country than Claude
//! does. Claude's own site tells, and is asked as seldom as possible: when something says that
//! the way may have changed, when a person tests the proxy, and otherwise once in a while. In
//! between, the usual services tell whether the proxy still exits where it did. For those who
//! have no Claude they tell all there is to know, and Claude's site is never asked.

use std::fmt;
use std::net::IpAddr;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cm_netstack::ProxyConfig;
use tokio::sync::Mutex;
use tokio::time::{Instant, timeout_at};

use crate::exit_ip::{
    ExitIp, ExitIpError, ExitIpService, check_claude_exit_with, check_exit_ip_with,
};

/// How often in a row Claude's site is asked soon while it stays silent. After that, what other
/// sites see is good enough.
const TRIES: usize = 3;
/// How often it is asked within one interval, whatever happens: some proxies exit elsewhere
/// every few minutes. A person's own tests are never held back.
const MOST_ASKS: usize = 6;
/// How long the usual services may take in a look for which Claude's site has told.
const PATIENCE: Duration = Duration::from_secs(15);

/// Where a proxy exits, as far as one look at it tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exits {
    /// The exit that counts: where Claude sees the proxy, or other sites while that is unknown
    /// and for those who have no Claude.
    pub counts: ExitIp,
    /// What other sites see, or saw last while they tell nothing; `None` when they never told.
    pub others: Option<ExitIp>,
    /// Claude sees the proxy in another country than other sites do.
    pub is_split: bool,
    /// `counts` is only what other sites see, as Claude's site did not answer. The next look asks
    /// it again, so nothing that was settled before needs to change for this one.
    pub awaits_claude: bool,
}

/// What is known of the exits through one proxy, as it is set now.
pub struct ExitWatch {
    /// How long what Claude's site told holds while nothing says otherwise.
    interval: Duration,
    /// The proxy failed since Claude's site was asked, so it may lead elsewhere now.
    is_doubted: AtomicBool,
    /// Locked while Claude's site is asked, so that everybody shares the answer.
    known: Mutex<Known>,
}

struct Known {
    claude: Option<Told>,
    /// When Claude's site was asked within the last interval.
    asks: Vec<Instant>,
    /// What came of the last ask, and when.
    last: Option<(Instant, Asked)>,
    /// What other sites saw first since then; `None` while they tell nothing.
    others: Option<IpAddr>,
    /// What other sites saw when they last told.
    usual: Option<ExitIp>,
    /// How many more asks are worth it soon: none once it answered.
    tries: usize,
}

/// What Claude's site told.
struct Told {
    at: Instant,
    exit: ExitIp,
    /// What other sites saw then.
    others: Option<ExitIp>,
}

/// What came of Claude's site in one look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// It was not its turn.
    No,
    /// Not its turn either, but it told lately, and other sites have told nothing since.
    Before,
    Told,
    /// Something came back, but no exit. Asking again soon would not help.
    Otherwise,
    Nothing,
}

impl fmt::Debug for ExitWatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("ExitWatch").finish_non_exhaustive()
    }
}

impl ExitWatch {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            is_doubted: AtomicBool::new(false),
            known: Mutex::new(Known {
                claude: None,
                asks: Vec::new(),
                last: None,
                others: None,
                usual: None,
                tries: TRIES,
            }),
        }
    }

    /// The proxy failed, so the next look for Claude asks its site too.
    pub fn doubt(&self) {
        self.is_doubted.store(true, Ordering::Relaxed);
    }

    /// Where the proxy exits for those who have no Claude: what other sites see counts.
    pub async fn look_without_claude(
        &self,
        proxy: &ProxyConfig,
        service: &ExitIpService,
    ) -> Result<Exits, ExitIpError> {
        let others = check_exit_ip_with(proxy, service)
            .await
            .inspect_err(|_| self.doubt())?;
        let others = self.known.lock().await.seen(others);
        Ok(Exits {
            counts: others.clone(),
            others: Some(others),
            is_split: false,
            awaits_claude: false,
        })
    }

    /// Where the proxy exits now. The usual services are always asked, Claude's site only when it
    /// is time to or for a person's own test. When nobody tells, the error is that of the usual
    /// ones.
    pub async fn look(
        &self,
        proxy: &ProxyConfig,
        service: &ExitIpService,
        is_test: bool,
    ) -> Result<Exits, ExitIpError> {
        let exits = self.look_at_both(proxy, service, is_test).await;
        if exits.is_err() {
            self.doubt();
        }
        exits
    }

    async fn look_at_both(
        &self,
        proxy: &ProxyConfig,
        service: &ExitIpService,
        is_test: bool,
    ) -> Result<Exits, ExitIpError> {
        let began = Instant::now();
        let mut others = pin!(check_exit_ip_with(proxy, service));
        let mut claude = pin!(self.ask_in_turn(proxy, service, is_test, began));
        let (mut asked, others) = tokio::select! {
            found = &mut others => match found {
                Err(error) if is_proxy_down(&error) => return Err(error),
                found => (claude.await, found),
            },
            asked = &mut claude => {
                let others = if matches!(asked, Asked::Told | Asked::Before) {
                    let late = timeout_at(began + PATIENCE, others).await;
                    late.unwrap_or(Err(ExitIpError::Timeout))
                } else {
                    others.await
                };
                (asked, others)
            }
        };
        let mut known = self.known.lock().await;
        let error = match others {
            Ok(others) => {
                if matches!(asked, Asked::No | Asked::Before) && known.is_elsewhere(&others) {
                    known.tries = TRIES;
                    if known.is_time(self.interval) {
                        asked = known.ask(proxy, service).await;
                    }
                }
                return Ok(known.exits(others, asked));
            }
            Err(error) => error,
        };
        let is_down = is_proxy_down(&error);
        // Some proxies let only a few sites through, and Claude's may be one of them.
        if asked == Asked::No && !is_down && known.may_ask(self.interval) {
            asked = known.ask(proxy, service).await;
        }
        if (asked == Asked::Told || (asked == Asked::Before && !is_down))
            && let Some(told) = &known.claude
        {
            return Ok(known.alone(told));
        }
        if asked == Asked::Nothing {
            known.forgive();
        }
        Err(error)
    }

    /// Asks Claude's site if it is time to, and for a test in any case. A look during which
    /// somebody else asked takes what came of that.
    async fn ask_in_turn(
        &self,
        proxy: &ProxyConfig,
        service: &ExitIpService,
        is_test: bool,
        began: Instant,
    ) -> Asked {
        let mut known = self.known.lock().await;
        if self.is_doubted.swap(false, Ordering::Relaxed) {
            known.tries = TRIES;
        } else if let Some((at, asked)) = known.last
            && at >= began
        {
            // Other sites may tell this look something else than the one that asked.
            let is_settled = asked == Asked::Told && known.others.is_some();
            return if is_settled { Asked::No } else { asked };
        }
        if is_test || known.is_time(self.interval) {
            known.ask(proxy, service).await
        } else if known.is_alone() {
            Asked::Before
        } else {
            Asked::No
        }
    }
}

impl Known {
    /// Whether it is time to ask: soon after something changed, else once in an interval.
    fn is_time(&mut self, interval: Duration) -> bool {
        self.may_ask(interval) && (self.tries > 0 || self.asks.is_empty())
    }

    fn may_ask(&mut self, interval: Duration) -> bool {
        self.asks.retain(|at| at.elapsed() < interval);
        self.asks.len() < MOST_ASKS
    }

    /// Whether other sites see the proxy elsewhere than when Claude's site was last asked, or than
    /// before that if they told nothing then.
    fn is_elsewhere(&self, others: &ExitIp) -> bool {
        let then = self.others.or(self.usual.as_ref().map(|usual| usual.ip));
        then.is_some_and(|then| then != others.ip)
    }

    /// Whether an exit came of the last ask, and other sites have told nothing since.
    fn is_alone(&self) -> bool {
        let told = self.claude.as_ref().map(|told| &told.at);
        self.others.is_none() && told.is_some() && told == self.asks.last()
    }

    async fn ask(&mut self, proxy: &ProxyConfig, service: &ExitIpService) -> Asked {
        let answer = check_claude_exit_with(proxy, service).await;
        let at = Instant::now();
        self.asks.push(at);
        self.others = None;
        let asked = match answer {
            Ok(exit) => {
                let others = None;
                self.claude = Some(Told { at, exit, others });
                Asked::Told
            }
            Err(error) if is_other_answer(&error) => Asked::Otherwise,
            Err(_) => Asked::Nothing,
        };
        self.last = Some((at, asked));
        self.tries = match asked {
            Asked::Nothing => self.tries.saturating_sub(1),
            _ => 0,
        };
        asked
    }

    /// The last ask met a proxy that let nothing through: it says nothing of Claude's site. Several
    /// looks may have shared it.
    fn forgive(&mut self) {
        let last = self.last.map(|(at, _)| at);
        if last.is_some() && last == self.asks.last().copied() {
            self.asks.pop();
            self.tries = TRIES.min(self.tries + 1);
        }
    }

    /// Notes what other sites see now. Only one of the usual services tells the country, and not
    /// every look gets that far: what it told of the same address still holds.
    fn seen(&mut self, mut others: ExitIp) -> ExitIp {
        if let Some(usual) = self.usual.take()
            && usual.ip == others.ip
            && others.country.is_none()
        {
            others.country = usual.country;
        }
        self.usual = Some(others.clone());
        others
    }

    /// What counts now that other sites see `others`, after `asked` in the same look.
    fn exits(&mut self, others: ExitIp, asked: Asked) -> Exits {
        let others = self.seen(others);
        self.others.get_or_insert(others.ip);
        if let Some(told) = &mut self.claude {
            told.others.get_or_insert_with(|| others.clone());
        }
        match &self.claude {
            Some(told) if told.holds(&others) => Exits {
                counts: ExitIp {
                    latency: others.latency,
                    ..told.exit.clone()
                },
                is_split: is_split(&told.exit, &others),
                others: Some(others),
                awaits_claude: false,
            },
            _ => Exits {
                counts: others.clone(),
                others: Some(others),
                is_split: false,
                awaits_claude: asked == Asked::Nothing && self.tries > 0,
            },
        }
    }

    /// What counts while other sites tell nothing.
    fn alone(&self, told: &Told) -> Exits {
        let others = self.usual.clone();
        Exits {
            counts: told.exit.clone(),
            is_split: others
                .as_ref()
                .is_some_and(|others| is_split(&told.exit, others)),
            others,
            awaits_claude: false,
        }
    }
}

impl Told {
    /// Whether it still says where Claude sees the proxy, now that other sites see `others`. Once
    /// they see another exit Claude most likely does too, unless its way was never theirs.
    fn holds(&self, others: &ExitIp) -> bool {
        self.others
            .as_ref()
            .is_none_or(|then| then.ip == others.ip || is_split(&self.exit, then))
    }
}

/// One way out may have several addresses, so only two countries say for sure that sites are
/// sent different ways.
fn is_split(claude: &ExitIp, others: &ExitIp) -> bool {
    matches!(
        (&claude.country, &others.country),
        (Some(claude), Some(others)) if claude != others
    )
}

/// Whether the proxy itself is out of reach, or cannot even be asked.
fn is_proxy_down(error: &ExitIpError) -> bool {
    match error {
        ExitIpError::Proxy(error) => error.is_proxy_fault() || error.is_auth_failure(),
        ExitIpError::ServiceUnavailable(_) | ExitIpError::Timeout => false,
        _ => true,
    }
}

/// Whether Claude's site, or something in its place, answered.
fn is_other_answer(error: &ExitIpError) -> bool {
    matches!(
        error,
        ExitIpError::Status(_)
            | ExitIpError::TooLarge
            | ExitIpError::NotText(_)
            | ExitIpError::NoAddress
            | ExitIpError::InvalidAddress(_)
    )
}

#[cfg(test)]
#[path = "exit_watch_tests.rs"]
mod tests;
