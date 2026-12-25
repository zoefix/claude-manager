//! Conversations with the offline model: words as they come, questions, a change to a file, a
//! turn that is stopped, a relay and a daemon that go away, several at once, and a service that
//! rests and comes back.

use std::path::Path;
use std::time::{Duration, Instant};

use cm_model::Provider;
use cm_proto::chat::{ConversationState, ToolDetail, TurnEndReason};
use cm_proto::{ChatHostRoleState, CodexSetup, ErrorCode};

use super::account::Account;
use super::guest::Guest;
use super::talk::{Opening, Seen, Talk};
use super::{Walk, model, part, seconds, terminal};

const READY_LIMIT: Duration = Duration::from_secs(3 * 60);
const TURN_LIMIT: Duration = Duration::from_secs(2 * 60);
const STOP_LIMIT: Duration = Duration::from_secs(20);
const TERMINAL_LIMIT: Duration = Duration::from_secs(60);
/// Three minutes after the last need, and a look now and then.
const REST_LIMIT: Duration = Duration::from_secs(15 * 60);
const SOON: Duration = Duration::from_millis(500);
const NOW_AND_THEN: Duration = Duration::from_secs(5);
const STATE: &str = "systemctl is-active cm-codex.service";
/// How many naps of the stopped turn go on in Linux.
const NAPS: &str = "pgrep -ax sleep | grep -c '987[.]5'";

/// What the model says to `count`.
pub fn numbers(count: u32) -> String {
    let numbers: Vec<_> = (1..=count).map(|number| number.to_string()).collect();
    numbers.join(" ")
}

/// One conversation, with every sentence the person said in it and what came back.
pub struct Thread {
    pub session: String,
    said: Vec<(String, String)>,
    /// Its tab, which stays open from part to part.
    tab: Option<Talk>,
}

impl Thread {
    pub fn new(talk: Talk, said: &str, answer: String) -> Self {
        Self {
            session: talk.session(),
            said: vec![(said.to_owned(), answer)],
            tab: Some(talk),
        }
    }

    /// Of a conversation that was counted in: each sentence, and up to which number.
    pub fn of(session: &str, said: &[(&str, u32)]) -> Self {
        let said = said.iter();
        Self {
            session: session.to_owned(),
            said: said
                .map(|(said, count)| ((*said).to_owned(), numbers(*count)))
                .collect(),
            tab: None,
        }
    }

    pub async fn close(&mut self) -> Result<(), String> {
        match self.tab.take() {
            Some(talk) => talk.close().await,
            None => Ok(()),
        }
    }

    /// The sentences that `seen` does not have once, each with its answer.
    pub fn wrong_in(&self, seen: &Seen) -> Vec<&str> {
        let said = self.said.iter().filter(|(said, answer)| {
            let found = seen.turn(said).map(|turn| turn.answer());
            seen.times_said(said) != 1 || found.as_deref() != Some(answer.as_str())
        });
        said.map(|(said, _)| said.as_str()).collect()
    }

    /// Its open tab; where a part that failed has lost it, a new one goes on with it.
    async fn tab(&mut self, account: &Account, folder: &Path) -> Result<Talk, String> {
        match self.tab.take() {
            Some(talk) => Ok(talk),
            None => go_on(account, "taken up", folder, self).await,
        }
    }
}

pub async fn all(walk: &mut Walk) {
    let folder = walk.folder("talk");
    let mut account = walk.take_up().await;
    let report = walk.report.clone();
    let mut thread = Thread {
        session: String::new(),
        said: Vec::new(),
        tab: None,
    };
    let ready = begin(&account, &folder).await;
    if !report.check(
        "the offline model answers",
        ready.is_ok(),
        format!("{ready:?}"),
    ) {
        return;
    }
    part(&report, "words", words(&account, &folder, &mut thread)).await;
    part(
        &report,
        "questions",
        questions(&account, &folder, &mut thread),
    )
    .await;
    part(&report, "stop", stop(&account, &folder)).await;
    part(&report, "relay", relay(&account, &folder, &mut thread)).await;
    for (name, is_cut) in [
        ("daemon", false),
        ("daemon in the middle of an answer", true),
    ] {
        let left = part_of_an_answer(&account, &folder, &mut thread, is_cut).await;
        // The windows go with the daemon.
        drop(account);
        walk.restart_daemon().await;
        account = walk.take_up().await;
        match left {
            Ok(left) => {
                let going_on = goes_on(&account, &folder, &mut thread, left, is_cut);
                part(&report, name, going_on).await;
            }
            Err(why) => {
                report.check(name, false, why);
                let _ = account.start().await;
            }
        }
    }
    part(&report, "together", together(&account, &folder)).await;
    part(&report, "rest", rest(&account, &folder, &mut thread)).await;
    part(&report, "stopped", stopped(&account, &folder, &mut thread)).await;
}

pub async fn begin(account: &Account, folder: &Path) -> Result<(), String> {
    account.start().await?;
    account
        .until_codex("Codex is there", READY_LIMIT, |codex| {
            codex.setup == CodexSetup::Ready
        })
        .await?;
    model::install(&account.guest(folder.to_owned())).await
}

/// An answer comes word by word.
async fn words(account: &Account, folder: &Path, thread: &mut Thread) -> Result<(), String> {
    let report = &account.report;
    let said = "count 40 100 #first";
    let began = Instant::now();
    let talk = Talk::open(account, "first tab", Opening::new(folder, said)).await?;
    talk.until("the first word", TURN_LIMIT, |seen| !seen.pieces.is_empty())
        .await?;
    report.line(format!("the first word after {}", seconds(began.elapsed())));
    talk.until_answered(said, TURN_LIMIT).await?;
    let seen = talk.seen();
    let turn = seen.turn(said).ok_or("the sentence is gone")?;
    let pieces = turn.pieces(&seen);
    let spread = match (pieces.first(), pieces.last()) {
        (Some(first), Some(last)) => *last - *first,
        _ => Duration::ZERO,
    };
    report.check(
        "the words come one after another",
        pieces.len() >= 10 && spread >= Duration::from_secs(2),
        format!("{} pieces over {}", pieces.len(), seconds(spread)),
    );
    check_whole(account, &seen, said, &numbers(40), "the answer is whole");
    *thread = Thread::new(talk, said, numbers(40));
    Ok(())
}

/// Goes on with the conversation of `thread` in a new tab, with all of it there.
pub async fn go_on(
    account: &Account,
    name: &str,
    folder: &Path,
    thread: &Thread,
) -> Result<Talk, String> {
    let talk = Talk::open(account, name, Opening::going_on(folder, &thread.session)).await?;
    let is_all_there = |seen: &Seen| {
        let mut said = thread.said.iter();
        let is_open = seen.state == Some(ConversationState::Idle);
        is_open && said.all(|(said, _)| seen.times_said(said) > 0)
    };
    let took = talk
        .until("all of it is there", TURN_LIMIT, is_all_there)
        .await;
    let wrong = thread.wrong_in(&talk.seen());
    account.report.check(
        &format!("{name}: the conversation is there as it was"),
        took.is_ok() && wrong.is_empty() && talk.session() == thread.session,
        format!(
            "{} sentences, wrong {wrong:?}, {took:?}, the same id: {}",
            thread.said.len(),
            talk.session() == thread.session
        ),
    );
    Ok(talk)
}

/// Says `said`, a `count`, and waits for the whole answer.
pub async fn count(
    account: &Account,
    talk: &Talk,
    thread: &mut Thread,
    said: &str,
    answer: String,
) -> Result<(), String> {
    talk.say(said).await?;
    let took = talk.until_answered(said, TURN_LIMIT).await?;
    let seen = talk.seen();
    let name = format!("{}: the answer is whole", talk.name);
    check_whole(account, &seen, said, &answer, &name);
    account
        .report
        .line(format!("{}: answered in {}", talk.name, seconds(took)));
    thread.said.push((said.to_owned(), answer));
    Ok(())
}

fn check_whole(account: &Account, seen: &Seen, said: &str, answer: &str, name: &str) {
    let turn = seen.turn(said);
    let found = turn.as_ref().map(|turn| turn.answer());
    let is_over = turn.is_some_and(|turn| turn.end == Some(TurnEndReason::Done));
    let found = found.unwrap_or_default();
    account.report.check(
        name,
        is_over && found == answer && seen.times_said(said) == 1,
        format!(
            "{} of {} characters, said {} times, over: {is_over}",
            found.len(),
            answer.len(),
            seen.times_said(said)
        ),
    );
}

async fn check_asked_once(account: &Account, guest: &Guest, said: &str) -> Result<(), String> {
    let times = model::times_asked(guest, said).await?;
    account.report.check(
        &format!("the model was asked once for `{said}`"),
        times == 1,
        format!("{times} times"),
    );
    Ok(())
}

/// A command that is allowed, one that is refused, and a change to a file.
async fn questions(account: &Account, folder: &Path, thread: &mut Thread) -> Result<(), String> {
    let report = &account.report;
    let talk = thread.tab(account, folder).await?;
    for (file, allows) in [("yes.txt", true), ("no.txt", false)] {
        let path = folder.join(file);
        let _ = std::fs::remove_file(&path);
        let said = format!("write {file} #{}", if allows { "allow" } else { "deny" });
        talk.say(&said).await?;
        let (card, words) = talk.until_asked(&said, TURN_LIMIT).await?;
        report.check(
            "nothing is written before the answer",
            !path.exists() && words.contains(file),
            words,
        );
        talk.answer(&card, allows).await?;
        talk.until_answered(&said, TURN_LIMIT).await?;
        let seen = talk.seen();
        let words = seen.turn(&said).map(|turn| turn.words());
        report.check(
            if allows {
                "what is allowed is done"
            } else {
                "what is refused is not"
            },
            path.exists() == allows,
            words.unwrap_or_default(),
        );
        let answer = seen.turn(&said).map(|turn| turn.answer());
        thread.said.push((said, answer.unwrap_or_default()));
    }
    let list = folder.join("list.txt");
    std::fs::write(&list, "one\ntwo\nthree\n").map_err(|error| error.to_string())?;
    let said = "edit list.txt two 2 #edit";
    talk.say(said).await?;
    let (card, words) = talk.until_asked(said, TURN_LIMIT).await?;
    report.line(format!("the change: {words}"));
    talk.answer(&card, true).await?;
    talk.until_answered(said, TURN_LIMIT).await?;
    let seen = talk.seen();
    let turn = seen.turn(said).ok_or("the sentence is gone")?;
    let changes = turn.tools();
    let change = changes.iter().find_map(|call| call.file_change.as_ref());
    let hunks = changes.iter().find_map(|call| match &call.detail {
        Some(ToolDetail::Patch { hunks, .. }) => Some(hunks.len()),
        _ => None,
    });
    let now = std::fs::read_to_string(&list).unwrap_or_default();
    report.check(
        "a change to a file shows what is changed",
        now == "one\n2\nthree\n"
            && change.is_some_and(|change| (change.added, change.removed) == (1, 1))
            && hunks == Some(1),
        format!("{change:?}, {hunks:?} hunks; {}", turn.words()),
    );
    thread.said.push((said.to_owned(), turn.answer()));
    thread.tab = Some(talk);
    Ok(())
}

/// A turn that is stopped takes its command along, and nothing comes after it.
async fn stop(account: &Account, folder: &Path) -> Result<(), String> {
    let report = &account.report;
    let guest = account.guest(folder.to_owned());
    let second = folder.join("second-stop.txt");
    let _ = std::fs::remove_file(&second);
    let said = "nap 987.5 #stop";
    let opening = Opening {
        mode: "acceptEdits",
        ..Opening::new(folder, said)
    };
    let talk = Talk::open(account, "stop", opening).await?;
    guest.until_says(NAPS, "1", SOON, TURN_LIMIT).await?;
    report.line("the command runs in Linux");
    talk.stop_turn().await?;
    let took = talk.until_answered(said, STOP_LIMIT).await?;
    let gone = guest.until_says(NAPS, "0", SOON, STOP_LIMIT).await;
    let seen = talk.seen();
    let end = seen.turn(said).and_then(|turn| turn.end);
    report.check(
        "a turn stops, and its command is gone",
        end == Some(TurnEndReason::Stopped) && gone.is_ok(),
        format!(
            "{end:?} after {}, the command {gone:?}; {}",
            seconds(took),
            seen.words()
        ),
    );
    tokio::time::sleep(Duration::from_secs(3)).await;
    let state = talk.seen().state;
    report.check(
        "nothing follows a turn that was stopped",
        !second.exists() && state == Some(ConversationState::Idle),
        format!("{state:?}, the second command ran: {}", second.exists()),
    );
    let again = "count 5 20 #after-stop";
    talk.say(again).await?;
    talk.until_answered(again, TURN_LIMIT).await?;
    let name = "the conversation goes on after a stop";
    check_whole(account, &talk.seen(), again, &numbers(5), name);
    talk.close().await
}

/// The relay dies in the middle of an answer.
async fn relay(account: &Account, folder: &Path, thread: &mut Thread) -> Result<(), String> {
    let report = &account.report;
    let guest = account.guest(folder.to_owned());
    let talk = thread.tab(account, folder).await?;
    let said = "count 300 100 #relay";
    talk.say(said).await?;
    talk.until("thirty words", TURN_LIMIT, |seen| {
        let turn = seen.turn(said);
        turn.is_some_and(|turn| turn.pieces(seen).len() >= 30)
    })
    .await?;
    let relays = guest.relays().await?;
    let killed = relays.iter().map(u32::to_string).collect::<Vec<_>>();
    guest
        .sh(&format!("kill -KILL {}", killed.join(" ")))
        .await?;
    let cut = Instant::now();
    report.line(format!("killed the relay {killed:?}"));
    talk.until("a word after the cut", TURN_LIMIT, |seen| {
        let turn = seen.turn(said);
        turn.is_some_and(|turn| {
            turn.end.is_some() || turn.pieces(seen).last().is_some_and(|last| *last > cut)
        })
    })
    .await?;
    let gap = seconds(cut.elapsed());
    let host = talk.host_now().await?;
    report.line(format!(
        "it goes on after {gap}; recovery {:?}",
        host.and_then(|host| host.recovery)
    ));
    talk.until_answered(said, TURN_LIMIT).await?;
    let seen = talk.seen();
    let answer = numbers(300);
    check_whole(
        account,
        &seen,
        said,
        &answer,
        "an answer is whole though the relay broke",
    );
    check_asked_once(account, &guest, said).await?;
    let now = guest.relays().await?;
    report.check(
        "one relay runs again, and another than before",
        now.len() == 1 && now != relays,
        format!("{now:?}"),
    );
    thread.said.push((said.to_owned(), answer));
    count(account, &talk, thread, "count 5 20 #mended", numbers(5)).await?;
    thread.tab = Some(talk);
    Ok(())
}

/// What the daemon leaves when it goes: the tab's host, and the sentence it cut short.
struct Left {
    host: String,
    cut: Option<&'static str>,
}

async fn part_of_an_answer(
    account: &Account,
    folder: &Path,
    thread: &mut Thread,
    is_cut: bool,
) -> Result<Left, String> {
    let talk = thread.tab(account, folder).await?;
    let host = talk.host.clone();
    if !is_cut {
        return Ok(Left { host, cut: None });
    }
    let said = "count 600 100 #cut";
    talk.say(said).await?;
    talk.until("twenty words", TURN_LIMIT, |seen| {
        let turn = seen.turn(said);
        turn.is_some_and(|turn| turn.pieces(seen).len() >= 20)
    })
    .await?;
    let cut = Some(said);
    Ok(Left { host, cut })
}

/// After the daemon started again, as the app's tabs do it.
async fn goes_on(
    account: &Account,
    folder: &Path,
    thread: &mut Thread,
    left: Left,
    is_cut: bool,
) -> Result<(), String> {
    let report = &account.report;
    let guest = account.guest(folder.to_owned());
    let took = account.start().await?;
    report.line(format!("Linux runs again after {}", seconds(took)));
    let name = if is_cut { "after the cut" } else { "after" };
    let talk = go_on(account, name, folder, thread).await?;
    account.end_host(left.host).await?;
    if let Some(said) = left.cut {
        // Long enough for a second try, if there were one.
        tokio::time::sleep(Duration::from_secs(10)).await;
        let seen = talk.seen();
        let words = seen.turn(said).map(|turn| turn.words());
        report.check(
            "the sentence the daemon cut short is there once, and over",
            seen.times_said(said) == 1 && seen.state == Some(ConversationState::Idle),
            format!("{:?}: {words:?}", seen.state),
        );
        check_asked_once(account, &guest, said).await?;
    }
    let said = if is_cut {
        "count 20 50 #after-the-cut"
    } else {
        "count 20 50 #after"
    };
    count(account, &talk, thread, said, numbers(20)).await?;
    let asked = model::asked(&guest).await?;
    let is_new = |asked: &&model::Asked| asked.said == said;
    let rows = asked.iter().find(is_new).map_or(0, |asked| asked.rows);
    let ours = asked
        .iter()
        .filter(|asked| thread.said.iter().any(|(said, _)| asked.said == *said));
    let before = ours
        .filter(|asked| asked.said != said)
        .map(|asked| asked.rows);
    let before = before.max().unwrap_or(0);
    report.check(
        "the model is given all that was said before",
        rows > before,
        format!("{rows} rows, {before} at most before"),
    );
    for (said, _) in &thread.said {
        let times = asked
            .iter()
            .filter(|asked| asked.step == 0 && asked.said == *said)
            .count();
        if times != 1 {
            report.check(&format!("`{said}` was asked once"), false, times);
        }
    }
    thread.tab = Some(talk);
    Ok(())
}

/// Claude and three conversations with Codex at the same time. Nobody is signed in to Claude
/// either: its conversation says so, as in an account without Codex, and its terminal comes up.
async fn together(account: &Account, folder: &Path) -> Result<(), String> {
    let report = &account.report;
    let mut talks = Vec::new();
    for tag in ["left", "middle", "right"] {
        let said = format!("count 80 100 #{tag}");
        let opening = Opening::new(folder, &said);
        let talk = Talk::open(account, tag, opening).await?;
        talks.push((talk, said));
    }
    let claude = Opening {
        provider: Provider::Claude,
        ..Opening::new(folder, "")
    };
    let claude = Talk::open(account, "Claude", claude).await?;
    let shown = terminal::claude(account, folder, TERMINAL_LIMIT).await;
    report.check(
        "Claude's terminal comes up beside them",
        terminal::is_up(&shown),
        format!("{shown:?}").chars().take(300).collect::<String>(),
    );
    let is_over = |seen: &Seen| seen.state == Some(ConversationState::Failed);
    let took = claude.until("it says why not", TURN_LIMIT, is_over).await;
    let host = claude.host_now().await?;
    let terminal = host.and_then(|host| host.terminal);
    let is_told = matches!(
        terminal.as_ref().map(|terminal| &terminal.state),
        Some(ChatHostRoleState::Failed { error }) if error.code == ErrorCode::EngineSignedOut
    );
    report.check(
        "a conversation with Claude says that nobody is signed in",
        took.is_ok() && is_told,
        format!("{took:?}: {:?}", terminal.map(|terminal| terminal.state)),
    );
    let all = numbers(80);
    for (talk, said) in &talks {
        talk.until_answered(said, TURN_LIMIT).await?;
        let name = format!("{}: the answer is its own and whole", talk.name);
        check_whole(account, &talk.seen(), said, &all, &name);
    }
    let sessions: std::collections::BTreeSet<_> =
        talks.iter().map(|(talk, _)| talk.session()).collect();
    report.check(
        "three conversations with Codex are three",
        sessions.len() == 3,
        format!("{} ids", sessions.len()),
    );
    let guest = account.guest(folder.to_owned());
    let facts = guest.facts().await?;
    report.line(format!("with all of them: {}", facts.memory()));
    report.line(format!("of the service: {}", guest.takers().await?));
    for (talk, _) in talks {
        talk.close().await?;
    }
    claude.close().await
}

/// With every tab closed the service ends, and comes back for the next sentence.
async fn rest(account: &Account, folder: &Path, thread: &mut Thread) -> Result<(), String> {
    let report = &account.report;
    let guest = account.guest(folder.to_owned());
    thread.close().await?;
    let before = guest.facts().await?;
    let took = guest
        .until_says(STATE, "inactive", NOW_AND_THEN, REST_LIMIT)
        .await?;
    let after = guest.facts().await?;
    report.check(
        "the service rests once nobody needs it",
        true,
        format!("{} after the last tab closed", seconds(took)),
    );
    report.line(format!("before: {}", before.memory()));
    report.line(format!("at rest: {}", after.memory()));
    let said = "count 5 20 #rested";
    let began = Instant::now();
    let talk = Talk::open(account, "after the rest", Opening::new(folder, said)).await?;
    talk.until_answered(said, TURN_LIMIT).await?;
    let took = seconds(began.elapsed());
    let facts = guest.facts().await?;
    let name = "it is back for the next sentence";
    check_whole(account, &talk.seen(), said, &numbers(5), name);
    report.line(format!(
        "answered {took} after the tab opened; the service is {}",
        facts.get("state")
    ));
    *thread = Thread::new(talk, said, numbers(5));
    Ok(())
}

/// The account is stopped and started: nothing is installed again, and its tab goes on.
async fn stopped(account: &Account, folder: &Path, thread: &mut Thread) -> Result<(), String> {
    let report = &account.report;
    let old = thread.tab(account, folder).await?;
    let took = account.stop().await?;
    report.line(format!("the tab then: {}", old.seen().words()));
    report.line(format!("Linux is stopped after {}", seconds(took)));
    let since = report.elapsed();
    let took = account.start().await?;
    let began = Instant::now();
    let talk = go_on(account, "after the stop", folder, thread).await?;
    old.close().await?;
    count(account, &talk, thread, "count 5 20 #started", numbers(5)).await?;
    report.line(format!(
        "Linux ran after {}, and Codex answered {} later",
        seconds(took),
        seconds(began.elapsed())
    ));
    let is_installing = |moment: &super::account::Moment| {
        let codex = moment.status.codex.as_ref();
        codex.is_some_and(|codex| matches!(codex.setup, CodexSetup::Installing { .. }))
    };
    let again = account.history(since).into_iter().find(is_installing);
    report.check(
        "Codex is there at once, and not installed again",
        again.is_none(),
        format!("{:?}", again.map(|moment| seconds(moment.at - since))),
    );
    talk.close().await
}
