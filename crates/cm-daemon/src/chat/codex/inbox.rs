//! The service's messages, each answered once it was carried out, in order of arrival.

use std::sync::Arc;

use cm_chat::codex::CodexInput;
use cm_chat::conversation::{CommandOutcome, CommandRefused, ViewerCommand};
use cm_proto::chat::{RequestError, Timestamp};

use super::ask::Put;
use super::runner::CodexRunner;
use crate::chat::handle::{Answers, AskRefused, DeliveredImage, Opened, Question, RunsWith};
use crate::chat::runner::Message;

impl CodexRunner {
    pub(super) async fn on_message(&mut self, message: Message) {
        match message {
            Message::Open { request, reply } => {
                let (opened, effects) = self.conversation.open(Timestamp::now(), &request);
                // Text numbered just now went to those already watching; this one has it.
                self.apply(effects).await;
                let events = self.events.subscribe();
                let chat = self.known_as.clone();
                let _ = reply.send(Opened {
                    chat,
                    opened,
                    events,
                });
            }
            Message::Command {
                command,
                images,
                is_next_step,
                reply,
            } => {
                let outcome = self.command(*command, images, is_next_step).await;
                let _ = reply.send(outcome);
            }
            Message::Desktop { command, reply } => {
                let outcome = self.feed(CodexInput::Desktop(*command)).await;
                let _ = reply.send(outcome.unwrap_or(Err(CommandRefused::Ended)));
            }
            Message::OwnCard { card, reply } => {
                self.feed(CodexInput::OwnCard(*card)).await;
                let _ = reply.send(());
            }
            Message::Items { query, reply } => {
                let _ = reply.send(self.conversation.items_before(&query));
            }
            Message::ItemText { query, reply } => {
                let _ = reply.send(self.conversation.find_item_text(&query));
            }
            Message::Item { item, reply } => {
                let _ = reply.send(self.conversation.item(&item).cloned());
            }
            Message::Reference { item, reply } => {
                let _ = reply.send(self.conversation.reference_of(&item).map(str::to_owned));
            }
            Message::DesktopView { reply } => {
                let mut view = self.conversation.chat_desktop();
                view.lacks_tools = self.lacks_tools;
                let _ = reply.send(view);
            }
            Message::HistoryBoundary { reply } => {
                let _ = reply.send(self.conversation.history_boundary());
            }
            Message::ApproxBytes { reply } => {
                let _ = reply.send(self.conversation.approx_bytes());
            }
            Message::DropFullTexts { reply } => {
                let _ = reply.send(self.conversation.drop_full_texts());
            }
            // Codex asks the app for nothing.
            Message::AppRequests { reply } => {
                let _ = reply.send(Vec::new());
            }
            Message::Ask { question, reply } => {
                let _ = reply.send(self.ask(question).await);
            }
            // No plugin opens a conversation with Codex.
            Message::TakenFromPlugin { reply } => {
                let _ = reply.send(());
            }
            Message::Seen { reply } => {
                let effects = self.conversation.seen(Timestamp::now());
                self.apply(effects).await;
                self.drain().await;
                let _ = reply.send(());
            }
            Message::SendState { key, reply } => {
                let state = self.conversation.send_state(Timestamp::now(), &key);
                let _ = reply.send((state, self.conversation.log().epoch().to_owned()));
            }
            Message::Waiting { reply } => {
                let _ = reply.send(self.conversation.untaken());
            }
            Message::Switch { wanted, reply } => {
                let taken = self.feed(CodexInput::SwitchWhenIdle(wanted)).await;
                if taken.is_some_and(|taken| taken.is_ok()) {
                    self.switch_waiters.push(reply);
                    self.after_input();
                }
            }
            Message::RunsWith { reply } => {
                let _ = reply.send(RunsWith {
                    controls: self.conversation.chat_controls(),
                    own: self.conversation.own_choice(),
                    switch: self.conversation.unmet_switch().cloned(),
                });
            }
            Message::DiffersFrom { wanted, reply } => {
                let _ = reply.send(self.conversation.differs_from(&wanted));
            }
            Message::TakeFailedSwitch { reply } => {
                let _ = reply.send(self.conversation.take_failed_switch());
                self.after_input();
            }
            Message::GiveWay => self.gives_way = true,
            Message::Close { reply } => {
                self.closers.push(reply);
                self.begin_closing().await;
            }
            #[cfg(all(feature = "fake", unix))]
            Message::Fault(fault) => match fault {
                crate::chat::probe::ChatFault::Panic => {
                    panic!("a test made a conversation's runner panic")
                }
                crate::chat::probe::ChatFault::Stop => self.is_done = true,
            },
        }
    }

    async fn command(
        &mut self,
        command: ViewerCommand,
        delivered: Vec<DeliveredImage>,
        is_next_step: bool,
    ) -> CommandOutcome {
        let host = Arc::clone(&self.host);
        let key = &command.command.key;
        let ids = if self.conversation.has_taken(Timestamp::now(), key) {
            Vec::new()
        } else {
            self.images
                .keep(&host, delivered)
                .await
                .map_err(|_| CommandRefused::Invalid(RequestError::Invalid("images")))?
        };
        let input = if is_next_step {
            CodexInput::NextStep(command)
        } else {
            CodexInput::Command(command)
        };
        let outcome = self.feed(input).await.unwrap_or(Err(CommandRefused::Ended));
        if outcome.is_err() {
            self.images.discard(&host, &ids);
        }
        outcome
    }

    async fn ask(&mut self, question: Question) -> Result<Answers, AskRefused> {
        if !self.relay.is_greeted() {
            return Err(AskRefused::NotRunning);
        }
        let Put {
            lines,
            answers,
            is_last,
        } = self.asking.ask(question)?;
        if is_last {
            self.last_words.get_or_insert_default().extend(lines);
            self.begin_closing().await;
        } else {
            for line in lines {
                self.relay.write(line);
            }
        }
        Ok(answers)
    }
}
