//! Conversations whose tabs are closed: in the account's list beside Claude's, each with whose it
//! is, taken up again, renamed and deleted there, and read while the account is stopped.

use std::path::Path;
use std::time::Duration;

use cm_model::Provider;
use cm_proto::chat::Provider as ChatProvider;
use cm_proto::{
    ConversationIndex, ConversationIndexSource, ErrorCode, IndexedConversation, InstanceState,
};

use super::account::Account;
use super::guest::Guest;
use super::seconds;
use super::talk::{Opening, Talk, look};
use super::talks::{Thread, count, go_on, numbers};

const TURN_LIMIT: Duration = Duration::from_secs(2 * 60);
const LIST_LIMIT: Duration = Duration::from_secs(90);
const SOON: Duration = Duration::from_millis(500);
/// Not only ASCII, as people's own titles are.
const TITLE: &str = "Walk: \u{6539}\u{8fc7}\u{7684}\u{540d}\u{5b57}";
const TITLE_WHILE_STOPPED: &str = "Walk: \u{505c}\u{7740}\u{4e5f}\u{80fd}\u{6539}";

/// One that Claude Code ran in Linux: nobody is signed in to have a real one with.
const CLAUDES: &str = "3f1d1c52-8a55-4c1f-9d7e-5b0c2a6e9f10";
const CLAUDES_WORDS: &str = "Say hello to the walk";

/// Three of them, in the order they were had.
pub struct Past {
    first: Thread,
    second: Thread,
    third: Thread,
}

/// Has three short conversations, whose tabs are closed after them.
pub async fn have(account: &Account, guest: &Guest) -> Result<Past, String> {
    let record = format!(
        "{{\"type\":\"user\",\"uuid\":\"{CLAUDES}\",\"parentUuid\":null,\"sessionId\":\"{CLAUDES}\",\
         \"cwd\":\"{}\",\"timestamp\":\"2026-12-24T05:00:00.000Z\",\"entrypoint\":\"cli\",\
         \"message\":{{\"role\":\"user\",\"content\":\"{CLAUDES_WORDS}\"}}}}\n",
        guest.folder.display()
    );
    let file = guest.folder.join("claude.jsonl");
    std::fs::write(&file, record).map_err(|error| error.to_string())?;
    let place = format!(
        "place=~/.claude/projects/$(pwd | tr -c 'A-Za-z0-9\\n' -); mkdir -p \"$place\" && \
         mv claude.jsonl \"$place/{CLAUDES}.jsonl\""
    );
    guest.sh(&place).await?;
    let mut had = Vec::new();
    for tag in ["one", "two", "three"] {
        let said = format!("count 12 30 #{tag}");
        let talk = Talk::open(account, tag, Opening::new(&guest.folder, &said)).await?;
        talk.until_answered(&said, TURN_LIMIT).await?;
        let mut thread = Thread::new(talk, &said, numbers(12));
        thread.close().await?;
        had.push(thread);
    }
    let [first, second, third] = <[Thread; 3]>::try_from(had).map_err(|_| "not three")?;
    Ok(Past {
        first,
        second,
        third,
    })
}

impl Past {
    /// Closed a moment ago, before anybody looked at the list, and then from the list.
    pub async fn taken_up(&mut self, account: &Account, guest: &Guest) -> Result<(), String> {
        let report = &account.report;
        let folder = &guest.folder;
        // As ⇧⌘T does: by what the window remembers of its tab.
        let talk = go_on(account, "closed a moment ago", folder, &self.third).await?;
        let said = "count 6 30 #opened-again";
        count(account, &talk, &mut self.third, said, numbers(6)).await?;
        talk.close().await?;
        let sessions = [&self.first, &self.second, &self.third].map(|had| had.session.clone());
        let index = until_listed(account, |index| {
            let has = |session: &String| row(index, session).is_some();
            sessions.iter().all(has) && row(index, CLAUDES).is_some()
        })
        .await?;
        let place = folder.display().to_string();
        let wrong: Vec<_> = sessions
            .iter()
            .zip(["one", "two", "three"])
            .filter(|(session, tag)| {
                !row(&index, session).is_some_and(|row| {
                    row.provider == Provider::Codex
                        && (row.project.as_str(), row.cwd.as_str()) == (&*place, &*place)
                        && row.prompt.as_deref() == Some(&*format!("count 12 30 #{tag}"))
                })
            })
            .collect();
        report.check(
            "the list has every one, with its folder and its first words",
            wrong.is_empty(),
            format!(
                "{} in the list, wrong: {wrong:?}",
                index.conversations.len()
            ),
        );
        let whose = |session| row(&index, session).map(|row| (row.provider, row.prompt.clone()));
        report.check(
            "each says whose it is, Claude's too",
            whose(CLAUDES) == Some((Provider::Claude, Some(CLAUDES_WORDS.to_owned()))),
            format!("{:?}", whose(CLAUDES)),
        );
        // As a press on its row does: by what the list says.
        let listed = row(&index, &sessions[0]).ok_or("the first is gone")?;
        let talk = go_on(
            account,
            "from the list",
            Path::new(&listed.project),
            &self.first,
        );
        let talk = talk.await?;
        let said = "count 6 30 #from-the-list";
        count(account, &talk, &mut self.first, said, numbers(6)).await?;
        talk.close().await
    }

    /// Codex goes by the title as well.
    pub async fn renamed(&self, account: &Account, guest: &Guest) -> Result<(), String> {
        account.rename(&self.first.session, TITLE).await?;
        self.is_called(account, guest, &self.first, TITLE, "a new title")
            .await
    }

    async fn is_called(
        &self,
        account: &Account,
        guest: &Guest,
        thread: &Thread,
        title: &str,
        name: &str,
    ) -> Result<(), String> {
        let is_there = |index: &ConversationIndex| {
            row(index, &thread.session).is_some_and(|row| row.title.as_deref() == Some(title))
        };
        let listed = until_listed(account, is_there).await.map(|_| "listed");
        let there = format!(
            "grep -qaF '{title}' ~/.codex/*.sqlite* ~/.codex/*.jsonl 2>/dev/null && echo there"
        );
        let told = guest.until_says(&there, "there", SOON, LIST_LIMIT).await;
        account.report.check(
            &format!("{name} is in the list, and Codex goes by it too"),
            listed.is_ok() && told.is_ok(),
            format!("{listed:?}; Codex {told:?}"),
        );
        Ok(())
    }

    /// Nothing of them is lost, and nothing starts for it.
    pub async fn read_while_stopped(&mut self, account: &Account) -> Result<(), String> {
        let report = &account.report;
        let before = account.index().await?;
        let took = account.stop().await?;
        report.line(format!("Linux is stopped after {}", seconds(took)));
        let index = account.index().await?;
        let told = |index: &ConversationIndex| -> Vec<_> {
            let rows = index.conversations.iter();
            rows.map(|row| (row.session.clone(), row.title.clone(), row.provider))
                .collect()
        };
        report.check(
            "a stopped account lists the same ones",
            index.source == ConversationIndexSource::Saved && told(&index) == told(&before),
            format!(
                "{:?}: {} now, {} before",
                index.source,
                index.conversations.len(),
                before.conversations.len()
            ),
        );
        for thread in [&self.first, &self.third] {
            let seen = look(account, &thread.session).await?;
            let wrong = thread.wrong_in(&seen);
            report.check(
                "what was said in one can be read",
                wrong.is_empty() && seen.kept.is_some() && seen.provider == ChatProvider::Codex,
                format!("wrong: {wrong:?}, a copy: {:?}", seen.kept),
            );
        }
        let refused = account.delete(&self.second.session, false).await;
        report.check(
            "none is deleted meanwhile",
            matches!(&refused, Err((ErrorCode::InstanceNotRunning, _))),
            format!("{refused:?}"),
        );
        account
            .rename(&self.second.session, TITLE_WHILE_STOPPED)
            .await?;
        let state = account.status().state;
        report.check(
            "nothing started for it",
            state == InstanceState::Stopped,
            format!("{state:?}"),
        );
        Ok(())
    }

    pub async fn goes_on_after(&mut self, account: &Account, guest: &Guest) -> Result<(), String> {
        account.start().await?;
        let name = "a title given meanwhile";
        self.is_called(account, guest, &self.second, TITLE_WHILE_STOPPED, name)
            .await?;
        let talk = go_on(account, "after the stop", &guest.folder, &self.first).await?;
        let said = "count 6 30 #started-again";
        count(account, &talk, &mut self.first, said, numbers(6)).await?;
        talk.close().await
    }

    /// Of Codex's own record and of what this computer kept in `kept`, too.
    pub async fn deleted(
        self,
        account: &Account,
        guest: &Guest,
        kept: &Path,
    ) -> Result<(), String> {
        let report = &account.report;
        let open = go_on(account, "open as it is deleted", &guest.folder, &self.third).await?;
        let refused = account.delete(&self.third.session, false).await;
        report.check(
            "one that is open is not deleted unasked",
            matches!(&refused, Err((ErrorCode::ConversationInUse, _))),
            format!("{refused:?}"),
        );
        for (thread, stop) in [(&self.third, true), (&self.second, false)] {
            let session = &thread.session;
            let copy = kept.join(format!("{session}.jsonl"));
            let records = format!("find ~/.codex -name '*{session}*' | wc -l");
            let before = (copy.exists(), guest.sh(&records).await?);
            let gone = account.delete(session, stop).await;
            let gone = gone.map(|gone| (gone.removed, gone.is_kept_for_forks));
            let after = (copy.exists(), guest.sh(&records).await?);
            let index = account.index().await?;
            let looked = look(account, session).await.map(|seen| seen.words());
            report.check(
                "a deleted one is gone from everywhere",
                gone == Ok((1, false))
                    && before.0
                    && before.1 != "0"
                    && after == (false, "0".to_owned())
                    && row(&index, session).is_none()
                    && looked.is_err(),
                format!("{gone:?}; copy and records {before:?}, then {after:?}; {looked:?}"),
            );
        }
        let _ = account.end_host(open.host.clone()).await;
        let index = account.index().await?;
        report.check(
            "and the others are still there",
            row(&index, &self.first.session).is_some() && row(&index, CLAUDES).is_some(),
            format!("{} in the list", index.conversations.len()),
        );
        Ok(())
    }
}

pub fn row<'a>(index: &'a ConversationIndex, session: &str) -> Option<&'a IndexedConversation> {
    let mut rows = index.conversations.iter();
    rows.find(|row| row.session == session)
}

pub async fn until_listed(
    account: &Account,
    is_so: impl Fn(&ConversationIndex) -> bool,
) -> Result<ConversationIndex, String> {
    let began = tokio::time::Instant::now();
    loop {
        let index = account.index().await?;
        if is_so(&index) {
            return Ok(index);
        }
        if began.elapsed() > LIST_LIMIT {
            let rows = index.conversations.iter();
            let rows: Vec<_> = rows
                .map(|row| format!("{:?} {:?} {:?}", row.provider, row.title, row.prompt))
                .collect();
            return Err(format!("the list is not so yet: {}", rows.join("; ")));
        }
        tokio::time::sleep(SOON).await;
    }
}
