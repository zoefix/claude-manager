use async_trait::async_trait;
use cm_chat::conversation::{
    CommandOutcome, HistoryBoundary, ItemText, SendState, ViewerCommand, ViewerDesktopCommand,
    WaitingMessage,
};
use cm_model::Preferences;
use cm_proto::chat::desktop::{ChatAppRequest, ChatDesktop, DesktopUsageLimit};
use cm_proto::chat::{
    ChatItem, ChatItemsPage, ChatItemsQuery, ChatStatus, ConversationState, ItemTextQuery, OpenChat,
};
use cm_proto::{ApiError, ChatHostEndedBy, ChatRecord, PluginActor};
use pretty_assertions::assert_eq;
use tokio::sync::watch;

use super::*;
use crate::chat::archive::{Archive, Location, RecentPage, RecordPlace};
use crate::chat::handle::KeptMessages;
use crate::chat::owners::Sharing;
use crate::chat::plugin_chats;
use crate::chat::plugin_tier::PluginLaunch;
use crate::chat::runner::config::{LaunchStart, RunnerConfig, SavedMessage};
use crate::chat::runners::{
    Answers, AskRefused, DeliveredImage, Opened, Question, Runner, RunnerGone, RunnerStatus,
};
use crate::chat::service::Surroundings;
use crate::chat_host::team_owned;
use crate::events::EventBus;

const FIRST: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const SECOND: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const THIRD: &str = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const WINDOW: &str = "five_hour";
const NOTHING: [(ChatRef, u32); 0] = [];

/// A conversation that is open, asked only where it stands.
struct Open(watch::Sender<RunnerStatus>);

#[async_trait]
impl Runner for Open {
    fn status(&self) -> watch::Receiver<RunnerStatus> {
        self.0.subscribe()
    }
    async fn open(&self, _: OpenChat) -> Result<Opened, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn command(
        &self,
        _: ViewerCommand,
        _: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn next_step(
        &self,
        _: ViewerCommand,
        _: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn desktop_command(&self, _: ViewerDesktopCommand) -> Result<CommandOutcome, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn items(&self, _: ChatItemsQuery) -> Result<ChatItemsPage, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn item_text(&self, _: ItemTextQuery) -> Result<Option<ItemText>, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn item(&self, _: String) -> Result<Option<ChatItem>, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn reference_of(&self, _: String) -> Result<Option<String>, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn desktop(&self) -> Result<ChatDesktop, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn history_boundary(&self) -> Result<HistoryBoundary, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn app_requests(&self) -> Result<Vec<ChatAppRequest>, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn ask(&self, _: Question) -> Result<Answers, AskRefused> {
        unreachable!("only asked where it stands")
    }
    async fn seen(&self) -> Result<(), RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn send_state(&self, _: String) -> Result<(SendState, String), RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn waiting(&self) -> Result<Vec<WaitingMessage>, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn approx_bytes(&self) -> Result<usize, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn drop_full_texts(&self) -> Result<usize, RunnerGone> {
        unreachable!("only asked where it stands")
    }
    async fn close(&self) {}
    async fn finished(&self) {}
}

struct NoRecords;

#[async_trait]
impl Archive for NoRecords {
    async fn recent(
        &self,
        _: Option<InstanceId>,
        _: Option<&str>,
        _: Option<u32>,
    ) -> Result<RecentPage, ApiError> {
        Ok(RecentPage::default())
    }
    async fn locate(&self, _: &ChatRef) -> Result<Location, ApiError> {
        Ok(Location::Nowhere)
    }
    async fn start_folder(
        &self,
        _: cm_model::InstanceId,
        folder: &str,
    ) -> Result<String, ApiError> {
        Ok(folder.to_owned())
    }
    async fn sharing(&self, _: &str) -> Result<Sharing, ApiError> {
        Ok(Sharing::default())
    }
    async fn record_place(
        &self,
        _: cm_model::InstanceId,
        _: &str,
    ) -> Result<Option<RecordPlace>, ApiError> {
        Ok(None)
    }
    async fn is_open_in(&self, _: cm_model::InstanceId, _: &str) -> Result<bool, ApiError> {
        Ok(false)
    }
}

/// One account's conversations, their hosts in a folder of the test's own.
struct Lab {
    hosts: Arc<ChatHosts>,
    chats: Arc<ChatService>,
    account: cm_model::InstanceId,
    _dir: tempfile::TempDir,
}

impl Lab {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (_, preferences) = watch::channel(Preferences::default());
        let hosts = ChatHosts::new(
            &dir.path().join("data"),
            &dir.path().join("run"),
            EventBus::new(),
            preferences,
            Duration::from_secs(60),
        );
        let chats = ChatService::new(Surroundings {
            hosts: Arc::clone(&hosts),
            accounts: Arc::new(|_| true),
            archive: Arc::new(NoRecords),
            engines: Arc::new(crate::chat::engines::testing::Memory::default()),
        });
        Self {
            hosts,
            chats,
            account: cm_model::InstanceId::generate(),
            _dir: dir,
        }
    }

    fn chat(&self, session: &str) -> ChatRef {
        ChatRef {
            instance: InstanceId::from(self.account.as_uuid()),
            session: session.to_owned(),
        }
    }

    /// A host that runs `session` now, whether or not the service knows it yet.
    async fn host(&self, session: &str, record: ChatRecord) -> Arc<Host> {
        self.host_with(Provider::Claude, session, record).await
    }

    async fn host_with(&self, provider: Provider, session: &str, record: ChatRecord) -> Arc<Host> {
        let made = self
            .hosts
            .create(
                self.account,
                provider,
                "/p".to_owned(),
                record,
                "1.0.0".to_owned(),
            )
            .await
            .unwrap();
        let host = self.hosts.get(&made.id, |_| true).await.unwrap();
        host.lock().chat = Some(self.chat(session));
        host
    }

    /// An open conversation that keeps `count` messages.
    async fn open(&self, session: &str, count: u32) -> Arc<Host> {
        self.open_with(Provider::Claude, session, count).await
    }

    async fn open_with(&self, provider: Provider, session: &str, count: u32) -> Arc<Host> {
        let host = self.host_with(provider, session, tab()).await;
        let status = watch::channel(status(self.chat(session), count)).0;
        let live = Live::new(Arc::new(Open(status)), Arc::clone(&host), false);
        self.chats.add(Arc::new(live));
        host
    }

    /// One that ended at `minute`, with `saved` in its file.
    async fn ended(
        &self,
        session: &str,
        record: ChatRecord,
        saved: &SavedConversation,
        minute: i64,
    ) -> Arc<Host> {
        let host = self.host(session, record).await;
        end(&host, saved, minute);
        host
    }

    async fn kept(&self) -> Vec<(ChatRef, u32)> {
        self.kept_of(self.account, WINDOW, true).await
    }

    async fn kept_of(
        &self,
        account: cm_model::InstanceId,
        window: &str,
        is_desktop_second: bool,
    ) -> Vec<(ChatRef, u32)> {
        let account = InstanceId::from(account.as_uuid());
        self.chats
            .kept_for_window(account, window, is_desktop_second)
            .await
    }
}

fn at(minute: i64) -> Timestamp {
    Timestamp::from_second(minute * 60).unwrap()
}

fn tab() -> ChatRecord {
    ChatRecord(serde_json::json!({ "v": 2, "tab": "t1" }))
}

fn end(host: &Host, saved: &SavedConversation, minute: i64) {
    let saved = SavedConversation {
        updated_at: at(minute),
        ..saved.clone()
    };
    persist::save(&host.folder, &saved).unwrap();
    let mut state = host.lock();
    state.ended = Some(ChatHostEndedBy::Idle);
    state.ended_at = Some(at(minute));
}

fn status(chat: ChatRef, count: u32) -> RunnerStatus {
    RunnerStatus {
        host: "h".into(),
        is_linked: true,
        stuck: None,
        last_words: None,
        is_compacting: false,
        is_cleared: false,
        chat,
        chain: Vec::new(),
        epoch: "e".into(),
        status: ChatStatus {
            state: ConversationState::Idle,
            need: None,
            is_live: true,
            turn_started_at: None,
            turn_tokens: 0,
            cannot_send: None,
            cannot_resume: None,
            is_unseen: false,
            engine_block: None,
            cannot_start: None,
            codex_block: None,
        },
        but_for_own_card: None,
        title: String::new(),
        cwd: "/p".into(),
        worktree: None,
        parent: None,
        origin: None,
        is_resumed: false,
        is_unseen: false,
        ended: None,
        refused: None,
        running: LaunchChoice::default(),
        kept: Some(KeptMessages {
            window: Some(WINDOW.into()),
            resets_at: None,
            count,
        }),
        tasks: Vec::new(),
        updated_at: Timestamp::UNIX_EPOCH,
    }
}

fn started(start: LaunchStart, count: usize) -> SavedConversation {
    let launch = LaunchChoice {
        last_engine: Some(ClaudeEngine::Cli),
        ..LaunchChoice::default()
    };
    let mut config = RunnerConfig::new(start, launch);
    config.queue = (0..count)
        .map(|n| SavedMessage {
            key: format!("k{n}"),
            text: "go on".into(),
            images: Vec::new(),
            is_held: n == 0,
            is_handed: false,
        })
        .collect();
    config.limit = Some(DesktopUsageLimit {
        window: Some(WINDOW.into()),
        resets_at: None,
    });
    SavedConversation::new(&config)
}

/// What a conversation on the account's own sign-in with `count` messages kept writes.
fn saved(session: &str, count: usize) -> SavedConversation {
    let session = session.to_owned();
    started(LaunchStart::Resume { session }, count)
}

fn plugin() -> PluginActor {
    PluginActor {
        id: "11111111-2222-4333-8444-555555555555".into(),
        slug: "notes".into(),
        name: "Notes".into(),
    }
}

#[tokio::test]
async fn what_ended_ones_keep_counts_too_and_the_open_one_comes_first() {
    let lab = Lab::new();
    lab.ended(SECOND, tab(), &saved(SECOND, 2), 5).await;
    lab.open(FIRST, 1).await;
    assert_eq!(
        lab.kept().await,
        [(lab.chat(FIRST), 1), (lab.chat(SECOND), 2)]
    );
}

#[tokio::test]
async fn another_window_or_another_account_counts_nothing() {
    let lab = Lab::new();
    lab.ended(SECOND, tab(), &saved(SECOND, 2), 5).await;
    lab.open(FIRST, 1).await;
    assert_eq!(lab.kept_of(lab.account, "seven_day", true).await, NOTHING);
    let other = cm_model::InstanceId::generate();
    assert_eq!(lab.kept_of(other, WINDOW, true).await, NOTHING);
}

#[tokio::test]
async fn what_waits_for_a_limit_of_codexs_is_left_out() {
    let lab = Lab::new();
    lab.open_with(Provider::Codex, FIRST, 1).await;
    let ended = lab.host_with(Provider::Codex, SECOND, tab()).await;
    end(&ended, &saved(SECOND, 2), 5);
    assert_eq!(lab.kept().await, NOTHING);
}

#[tokio::test]
async fn a_limit_of_codexs_counts_what_its_own_conversations_keep_and_no_other() {
    let lab = Lab::new();
    lab.open(FIRST, 4).await;
    lab.open_with(Provider::Codex, SECOND, 1).await;
    // It has no second sign-in to tell apart: nothing says which one it ran on.
    let mut nameless = saved(THIRD, 2);
    nameless.launch.last_engine = None;
    let ended = lab.host_with(Provider::Codex, THIRD, tab()).await;
    end(&ended, &nameless, 5);
    assert_eq!(
        lab.kept_of(lab.account, "codex_five_hour", true).await,
        [(lab.chat(SECOND), 1), (lab.chat(THIRD), 2)]
    );
    for another in ["codex_weekly", "codex_other"] {
        assert_eq!(lab.kept_of(lab.account, another, true).await, NOTHING);
    }
    assert_eq!(lab.kept().await, [(lab.chat(FIRST), 4)]);

    nameless.limit = Some(DesktopUsageLimit {
        window: Some("30_days".into()),
        resets_at: None,
    });
    end(&ended, &nameless, 6);
    assert_eq!(
        lab.kept_of(lab.account, "codex_other", true).await,
        [(lab.chat(THIRD), 2)]
    );
}

#[tokio::test]
async fn a_limit_that_did_not_name_its_window_counts_for_any_as_an_open_ones_does() {
    let lab = Lab::new();
    let mut unnamed = saved(FIRST, 2);
    unnamed.limit = Some(DesktopUsageLimit {
        window: None,
        resets_at: None,
    });
    lab.ended(FIRST, tab(), &unnamed, 5).await;
    let kept = lab.kept_of(lab.account, "seven_day", true).await;
    assert_eq!(kept, [(lab.chat(FIRST), 2)]);
}

#[tokio::test]
async fn a_queue_without_a_limit_and_a_limit_without_a_queue_count_nothing() {
    let lab = Lab::new();
    let mut waits_for_nothing = saved(FIRST, 2);
    waits_for_nothing.limit = None;
    lab.ended(FIRST, tab(), &waits_for_nothing, 5).await;
    lab.ended(SECOND, tab(), &saved(SECOND, 0), 6).await;
    assert_eq!(lab.kept().await, NOTHING);
}

#[tokio::test]
async fn what_waits_for_the_second_sign_ins_limit_is_left_out() {
    let lab = Lab::new();
    let mut second = saved(FIRST, 2);
    second.launch.last_engine = Some(ClaudeEngine::Desktop);
    lab.ended(FIRST, tab(), &second, 5).await;
    assert_eq!(lab.kept().await, NOTHING);
    // The same person signed in to both: there is but one sign-in, and one limit.
    let kept = lab.kept_of(lab.account, WINDOW, false).await;
    assert_eq!(kept, [(lab.chat(FIRST), 2)]);

    let known = lab.ended(SECOND, tab(), &saved(SECOND, 3), 6).await;
    known.set_second_sign_in(true);
    assert_eq!(lab.kept().await, NOTHING);
}

#[tokio::test]
async fn one_that_does_not_say_which_sign_in_it_ran_on_is_left_out() {
    let lab = Lab::new();
    let mut unknown = saved(FIRST, 2);
    unknown.launch.last_engine = None;
    lab.ended(FIRST, tab(), &unknown, 5).await;
    assert_eq!(lab.kept_of(lab.account, WINDOW, false).await, NOTHING);

    // One that chose its engine says so, though it never got to run.
    unknown.launch.engine = Some(ClaudeEngine::Cli);
    lab.ended(SECOND, tab(), &chats_of(unknown, SECOND), 6)
        .await;
    assert_eq!(lab.kept().await, [(lab.chat(SECOND), 2)]);
}

fn chats_of(saved: SavedConversation, session: &str) -> SavedConversation {
    SavedConversation {
        chats: vec![session.to_owned()],
        ..saved
    }
}

#[tokio::test]
async fn a_teams_is_left_out() {
    let lab = Lab::new();
    let team = team_owned::record("gab123", "oab123");
    lab.ended(FIRST, team, &saved(FIRST, 2), 5).await;
    assert_eq!(lab.kept().await, NOTHING);
}

#[tokio::test]
async fn a_plugins_is_left_out_until_the_person_takes_it_over() {
    let lab = Lab::new();
    let mut opened = saved(FIRST, 2);
    opened.launch.plugin = Some(PluginLaunch::new(plugin()));
    lab.ended(FIRST, plugin_chats::record(&plugin()), &opened, 5)
        .await;
    lab.ended(SECOND, tab(), &chats_of(opened.clone(), SECOND), 6)
        .await;
    assert_eq!(lab.kept().await, NOTHING);

    opened.launch.plugin = Some(PluginLaunch {
        is_taken_over: true,
        ..PluginLaunch::new(plugin())
    });
    lab.ended(THIRD, tab(), &chats_of(opened, THIRD), 7).await;
    assert_eq!(lab.kept().await, [(lab.chat(THIRD), 2)]);
}

#[tokio::test]
async fn a_broken_file_and_none_at_all_change_nothing() {
    let lab = Lab::new();
    let broken = lab.ended(FIRST, tab(), &saved(FIRST, 2), 5).await;
    std::fs::write(broken.folder.join(persist::FILE), "{\"format\":1").unwrap();
    let without = lab.ended(SECOND, tab(), &saved(SECOND, 2), 6).await;
    std::fs::remove_file(without.folder.join(persist::FILE)).unwrap();
    lab.ended(THIRD, tab(), &saved(THIRD, 1), 7).await;
    assert_eq!(lab.kept().await, [(lab.chat(THIRD), 1)]);
}

#[tokio::test]
async fn of_two_hosts_a_conversation_ended_in_only_the_newer_counts() {
    let lab = Lab::new();
    lab.ended(FIRST, tab(), &saved(FIRST, 1), 9).await;
    lab.ended(FIRST, tab(), &saved(FIRST, 2), 5).await;
    assert_eq!(lab.kept().await, [(lab.chat(FIRST), 1)]);

    // They went out from the newest one: what an older file still says is over.
    lab.ended(FIRST, tab(), &saved(FIRST, 0), 12).await;
    assert_eq!(lab.kept().await, NOTHING);
}

#[tokio::test]
async fn one_that_runs_again_does_not_count_where_it_ended() {
    let lab = Lab::new();
    lab.ended(FIRST, tab(), &saved(FIRST, 2), 5).await;
    // Its new host is there before the service knows its conversation.
    let again = lab.host(FIRST, tab()).await;
    assert_eq!(lab.kept().await, NOTHING);
    again.lock().is_removed = true;
    assert_eq!(lab.kept().await, [(lab.chat(FIRST), 2)]);
}

#[tokio::test]
async fn one_that_just_ended_and_is_still_open_here_counts_once() {
    let lab = Lab::new();
    let host = lab.open(FIRST, 2).await;
    end(&host, &saved(FIRST, 2), 5);
    assert_eq!(lab.kept().await, [(lab.chat(FIRST), 2)]);
}

#[tokio::test]
async fn the_one_used_last_leads_and_a_fork_nobody_named_comes_after_all_others() {
    let lab = Lab::new();
    let origin = FIRST.to_owned();
    let fork = started(LaunchStart::Fork { session: origin }, 3);
    lab.ended(THIRD, tab(), &fork, 9).await;
    lab.ended(FIRST, tab(), &saved(FIRST, 1), 5).await;
    // Its host does not know its conversation: the file does.
    let forgotten = lab.ended(SECOND, tab(), &saved(SECOND, 2), 7).await;
    forgotten.lock().chat = None;
    let expected = [
        (lab.chat(SECOND), 2),
        (lab.chat(FIRST), 1),
        (lab.chat(THIRD), 3),
    ];
    assert_eq!(lab.kept().await, expected);
}

#[tokio::test(start_paused = true)]
async fn a_disk_that_does_not_answer_holds_no_notice_back_for_long() {
    let reading = in_time(std::future::pending::<Vec<u32>>());
    let read = tokio::time::timeout(READ_WAIT * 2, reading).await;
    assert_eq!(read, Ok(Vec::new()));
}
