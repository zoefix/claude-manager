//! What each fact reads off the screen, and what it said last, so that each change goes out once.
//! A fact reads only rows it can trust: the whole tail once redrawn since the last resize, or
//! the fresh rows at its bottom when they hold all its parser reads (`is_fresh_enough`).

use std::time::{Duration, Instant};

use cm_chat_proto::limits::{MAX_LINE_CHARS, MAX_PERMISSION_OPTIONS, cut_chars};
use cm_chat_proto::{ModelChoice, PermissionModeId, TerminalOption, TerminalPrompt};
use cm_chat_screen::fast_mode::{self, FastDrawn, FastScreen};
use cm_chat_screen::menu_prompt::{self, MenuPrompt};
use cm_chat_screen::mode_footer::{self, ChatMode};
use cm_chat_screen::{Screen, TrustedTail, confirm_dialog, image_marker, model_dialog, ultracode};

use super::interest::{Interest, ScreenFact};
use crate::conversation::{DialogOption, Observation, TerminalDialog, UltracodeOutcome};

/// The model dialog is read this long after its title shows, as `modelDialog.ts` waits for the
/// CLI to finish drawing it.
pub(super) const MODEL_DRAW: Duration = Duration::from_millis(200);

pub(super) fn trusted(
    screen: &Screen,
    rows: usize,
    is_fresh_enough: fn(&str) -> bool,
) -> Option<String> {
    match screen.trusted_tail(rows)? {
        TrustedTail::Whole(tail) => Some(tail),
        TrustedTail::Fresh(fresh) => is_fresh_enough(&fresh).then_some(fresh),
    }
}

fn mode_id(mode: ChatMode) -> PermissionModeId {
    match mode {
        ChatMode::Default => PermissionModeId::Default,
        ChatMode::AcceptEdits => PermissionModeId::AcceptEdits,
        ChatMode::Plan => PermissionModeId::Plan,
        ChatMode::Auto => PermissionModeId::Auto,
        ChatMode::Bypass => PermissionModeId::Bypass,
    }
}

fn terminal_dialog(rows: &[String]) -> TerminalDialog {
    TerminalDialog {
        title: rows.first().cloned().unwrap_or_default(),
        options: confirm_dialog::dialog_options(rows)
            .into_iter()
            .map(|(number, text)| DialogOption {
                // A number past 255 is no option the chat answers.
                number: number.parse().unwrap_or(u8::MAX),
                text: text.to_owned(),
            })
            .collect(),
    }
}

/// A menu as viewers are told of it: its lines and its options within their limits.
fn terminal_prompt(menu: MenuPrompt) -> TerminalPrompt {
    TerminalPrompt {
        title: cut_chars(&menu.title, MAX_LINE_CHARS).to_owned(),
        options: menu
            .options
            .into_iter()
            .take(MAX_PERMISSION_OPTIONS)
            .map(|option| TerminalOption {
                number: option.number,
                text: cut_chars(&option.text, MAX_LINE_CHARS).to_owned(),
                is_selected: option.is_selected,
            })
            .collect(),
    }
}

fn outcome(outcome: ultracode::UltracodeOutcome) -> UltracodeOutcome {
    match outcome {
        ultracode::UltracodeOutcome::On => UltracodeOutcome::On,
        ultracode::UltracodeOutcome::Off => UltracodeOutcome::Off,
        ultracode::UltracodeOutcome::Refused { sentence } => UltracodeOutcome::Refused(sentence),
    }
}

/// `watchDialogs`' rule: a dialog already open when the watch starts is someone else's, and
/// nothing is said of dialogs until the screen has shown none.
#[derive(Debug, Default)]
struct DialogWatch {
    is_armed: bool,
    said: Option<Option<TerminalDialog>>,
}

#[derive(Debug, Default)]
struct ModelWatch {
    open_since: Option<Instant>,
    said: Option<Vec<ModelChoice>>,
}

/// Each reading of a list kept with the resize it was read after: outcomes are new only against
/// a reading of the same rows.
type Since<T> = Option<(u64, T)>;

/// `None` when the rows the fact reads cannot be trusted; else what changed, if anything.
type Reading = Option<Option<Observation>>;

/// What one look at the screen found.
#[derive(Debug, Default)]
pub(super) struct Read {
    pub(super) observations: Vec<Observation>,
    /// When to look again although nothing is drawn: the model dialog's moment to be drawn.
    pub(super) look_again: Option<Instant>,
    /// Wanted facts left unread because their rows could not be trusted.
    pub(super) untrusted: u64,
}

#[derive(Debug, Default)]
pub(super) struct Facts {
    mode: Option<Option<PermissionModeId>>,
    dialog: DialogWatch,
    model: ModelWatch,
    images: Option<u32>,
    fast: Since<FastScreen>,
    ultracode: Since<Vec<ultracode::UltracodeOutcome>>,
    menu: Option<Option<TerminalPrompt>>,
}

impl Facts {
    /// A watch of `fact` that starts again says everything anew.
    pub(super) fn forget(&mut self, fact: ScreenFact) {
        match fact {
            ScreenFact::Mode => self.mode = None,
            ScreenFact::Dialog => self.dialog = DialogWatch::default(),
            ScreenFact::ModelDialog => self.model = ModelWatch::default(),
            ScreenFact::ImageMarkers => self.images = None,
            ScreenFact::Fast => self.fast = None,
            ScreenFact::Ultracode => self.ultracode = None,
            ScreenFact::Menu => self.menu = None,
        }
    }

    /// Reads the facts `interest` names, `epoch` counting the resizes.
    pub(super) fn read(
        &mut self,
        screen: &Screen,
        interest: Interest,
        now: Instant,
        epoch: u64,
    ) -> Read {
        let mut read = Read::default();
        for fact in ScreenFact::ALL
            .into_iter()
            .filter(|fact| interest.contains(*fact))
        {
            let reading = match fact {
                ScreenFact::Mode => self.read_mode(screen),
                ScreenFact::Dialog => self.read_dialog(screen),
                ScreenFact::ModelDialog => {
                    let (reading, again) = self.read_model(screen, now);
                    read.look_again = again;
                    reading
                }
                ScreenFact::ImageMarkers => self.read_images(screen),
                ScreenFact::Fast => self.read_fast(screen, epoch),
                ScreenFact::Ultracode => self.read_ultracode(screen, epoch),
                ScreenFact::Menu => self.read_menu(screen),
            };
            match reading {
                Some(said) => read.observations.extend(said),
                None => read.untrusted += 1,
            }
        }
        read
    }

    fn read_mode(&mut self, screen: &Screen) -> Reading {
        let tail = trusted(screen, mode_footer::TAIL_ROWS, mode_footer::is_fresh_enough)?;
        let mode = mode_footer::parse_mode(&tail).map(mode_id);
        Some((self.mode != Some(mode)).then(|| {
            self.mode = Some(mode);
            Observation::Mode(mode)
        }))
    }

    fn read_dialog(&mut self, screen: &Screen) -> Reading {
        let tail = trusted(
            screen,
            confirm_dialog::TAIL_ROWS,
            confirm_dialog::is_fresh_enough,
        )?;
        let dialog = confirm_dialog::dialog_at_bottom(&tail).map(|rows| terminal_dialog(&rows));
        let watch = &mut self.dialog;
        if !watch.is_armed {
            if dialog.is_some() {
                return Some(None);
            }
            watch.is_armed = true;
        }
        Some((watch.said.as_ref() != Some(&dialog)).then(|| {
            watch.said = Some(dialog.clone());
            Observation::Dialog(dialog)
        }))
    }

    fn read_model(&mut self, screen: &Screen, now: Instant) -> (Reading, Option<Instant>) {
        let Some(tail) = trusted(
            screen,
            model_dialog::TAIL_ROWS,
            model_dialog::is_fresh_enough,
        ) else {
            return (None, None);
        };
        if !model_dialog::is_drawn(&tail) {
            self.model = ModelWatch::default();
            return (Some(None), None);
        }
        let drawn = *self.model.open_since.get_or_insert(now) + MODEL_DRAW;
        if now < drawn {
            return (Some(None), Some(drawn));
        }
        let choices: Vec<ModelChoice> = model_dialog::parse_model_dialog(&tail)
            .into_iter()
            .map(|choice| ModelChoice {
                id: choice.value,
                label: choice.name,
                description: choice.description,
            })
            .collect();
        if self.model.said.as_ref() == Some(&choices) {
            return (Some(None), None);
        }
        self.model.said = Some(choices.clone());
        (Some(Some(Observation::ModelDialog(choices))), None)
    }

    fn read_menu(&mut self, screen: &Screen) -> Reading {
        let tail = trusted(screen, menu_prompt::TAIL_ROWS, menu_prompt::is_fresh_enough)?;
        let menu = menu_prompt::menu_at_bottom(&tail).map(terminal_prompt);
        Some((self.menu.as_ref() != Some(&menu)).then(|| {
            self.menu = Some(menu.clone());
            Observation::Menu(menu)
        }))
    }

    fn read_images(&mut self, screen: &Screen) -> Reading {
        let tail = trusted(
            screen,
            image_marker::TAIL_ROWS,
            image_marker::is_fresh_enough,
        )?;
        let count = u32::try_from(image_marker::attached_images(&tail)).unwrap_or(u32::MAX);
        Some((self.images != Some(count)).then(|| {
            self.images = Some(count);
            Observation::ImageMarkers(count)
        }))
    }

    /// Only words drawn after the watch started, and since the last resize: an older one says
    /// nothing of what the CLI answers now.
    fn read_fast(&mut self, screen: &Screen, epoch: u64) -> Reading {
        let tail = trusted(screen, fast_mode::TAIL_ROWS, fast_mode::is_fresh_enough)?;
        let now = FastScreen::read(&tail);
        let before = self.fast.replace((epoch, now.clone()));
        Some(match before {
            Some((since, before)) if since == epoch => match fast_mode::fast_drawn(&before, &now) {
                Some(FastDrawn::Word { is_on }) => Some(Observation::Fast(is_on)),
                Some(FastDrawn::Refusal(sentence)) => Some(Observation::FastRefused(sentence)),
                None => None,
            },
            _ => None,
        })
    }

    fn read_ultracode(&mut self, screen: &Screen, epoch: u64) -> Reading {
        let tail = trusted(screen, ultracode::TAIL_ROWS, ultracode::is_fresh_enough)?;
        let now = ultracode::find_outcomes(&tail);
        let before = self.ultracode.replace((epoch, now.clone()));
        Some(match before {
            Some((since, before)) if since == epoch => ultracode::new_outcome(&before, &now)
                .map(|drawn| Observation::Ultracode(outcome(drawn))),
            _ => None,
        })
    }
}
