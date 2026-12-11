//! Muting and putting back, apart from the system calls: only what was not muted is switched
//! on, and only that is switched off again; a second mute while muted changes nothing (it would
//! see the output muted and lose what to put back); what is muted is noted before muting and the
//! note dropped once the sound is back; notes left by a crash or an unplugged device are put
//! back first.

use super::record::{MAX_RECORDS, Record, Store};

/// The system's output mute.
pub(crate) trait Output: Send {
    /// What muting the default output would switch on; `None` when there is nothing to do
    /// (already muted, or a device without a mute control).
    fn plan(&self) -> Result<Option<Record>, String>;
    /// Switches the record's controls on or off.
    fn set(&self, record: &Record, is_muted: bool) -> Result<Applied, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Applied {
    Done,
    /// The device is not there (unplugged): the record waits for it.
    Gone,
}

pub(crate) struct Controller<O> {
    output: O,
    store: Box<dyn Store>,
    /// What this run muted and has not put back.
    held: Option<Record>,
    /// Muted earlier and not put back yet: a crashed run's, or a device that went away.
    leftovers: Vec<Record>,
    /// The store has not been read yet.
    is_unread: bool,
    /// The app is quitting: nothing is muted any more.
    is_closed: bool,
}

impl<O: Output> Controller<O> {
    pub(crate) fn new(output: O, store: Box<dyn Store>) -> Self {
        Self {
            output,
            store,
            held: None,
            leftovers: Vec::new(),
            is_unread: true,
            is_closed: false,
        }
    }

    /// Puts back what was muted earlier and is still waiting, as far as possible.
    pub(crate) fn recover(&mut self) {
        if self.is_unread {
            self.is_unread = false;
            self.leftovers = self.store.load();
        }
        if self.leftovers.is_empty() {
            return;
        }
        let before = self.leftovers.len();
        let output = &self.output;
        self.leftovers
            .retain(|record| match output.set(record, false) {
                Ok(Applied::Done) => false,
                Ok(Applied::Gone) => true,
                Err(error) => {
                    tracing::warn!(%error, "could not turn the sound back on");
                    true
                }
            });
        if self.leftovers.len() < before {
            tracing::info!("turned the sound back on that voice input had muted");
            self.persist();
        }
    }

    pub(crate) fn mute(&mut self) {
        if self.is_closed || self.held.is_some() {
            return;
        }
        self.recover();
        let record = match self.output.plan() {
            Ok(Some(record)) => record,
            Ok(None) => return,
            Err(error) => {
                tracing::warn!(%error, "could not mute other sound; recording anyway");
                return;
            }
        };
        self.held = Some(record.clone());
        self.persist();
        match self.output.set(&record, true) {
            Ok(Applied::Done) => {}
            Ok(Applied::Gone) => {
                self.held = None;
                self.persist();
            }
            Err(error) => {
                tracing::warn!(%error, "could not mute other sound; recording anyway");
                // Some controls may have switched before the failure.
                self.held = None;
                if self.output.set(&record, false).is_err() {
                    self.leftovers.push(record);
                }
                self.persist();
            }
        }
    }

    pub(crate) fn restore(&mut self) {
        let Some(record) = self.held.take() else {
            return;
        };
        match self.output.set(&record, false) {
            Ok(Applied::Done) => {}
            Ok(Applied::Gone) => {
                tracing::info!("the muted output device went away; it is put back when it returns");
                self.leftovers.push(record);
            }
            Err(error) => {
                tracing::warn!(%error, "could not turn the sound back on; trying again later");
                self.leftovers.push(record);
            }
        }
        self.persist();
    }

    /// The app is quitting: the sound back on, and no more muting.
    pub(crate) fn close(&mut self) {
        self.restore();
        self.is_closed = true;
    }

    /// Notes what is muted now: the leftovers and the held record.
    fn persist(&mut self) {
        let room = MAX_RECORDS - usize::from(self.held.is_some());
        if self.leftovers.len() > room {
            let excess = self.leftovers.len() - room;
            self.leftovers.drain(..excess);
        }
        let records: Vec<Record> = self
            .leftovers
            .iter()
            .chain(self.held.as_ref())
            .cloned()
            .collect();
        if let Err(error) = self.store.save(&records) {
            tracing::warn!(%error, "could not note the muted sound; a crash would leave it muted");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Devices by name, each a list of mute switches, and the default one.
    #[derive(Default)]
    struct World {
        default: String,
        devices: BTreeMap<String, Vec<bool>>,
        records: Vec<Record>,
        fails_setting: bool,
        mutes: usize,
    }

    #[derive(Clone)]
    struct Fake(Arc<Mutex<World>>);

    impl Fake {
        fn new(switches: &[bool]) -> Self {
            let mut world = World {
                default: "speakers".into(),
                ..World::default()
            };
            world.devices.insert("speakers".into(), switches.to_vec());
            Self(Arc::new(Mutex::new(world)))
        }

        fn world(&self) -> std::sync::MutexGuard<'_, World> {
            self.0.lock().unwrap()
        }

        fn switches(&self) -> Vec<bool> {
            self.world().devices["speakers"].clone()
        }

        fn controller(&self) -> Controller<Fake> {
            Controller::new(self.clone(), Box::new(self.clone()))
        }
    }

    impl Output for Fake {
        fn plan(&self) -> Result<Option<Record>, String> {
            let world = self.world();
            let switches = world.devices.get(&world.default).ok_or("no output")?;
            let elements: Vec<u32> = (0u32..)
                .zip(switches)
                .filter(|(_, is_muted)| !**is_muted)
                .map(|(element, _)| element)
                .collect();
            Ok((!elements.is_empty()).then(|| Record {
                device: world.default.clone(),
                elements,
            }))
        }

        fn set(&self, record: &Record, is_muted: bool) -> Result<Applied, String> {
            let mut world = self.world();
            if world.fails_setting {
                return Err("busy".into());
            }
            world.mutes += usize::from(is_muted);
            let Some(switches) = world.devices.get_mut(&record.device) else {
                return Ok(Applied::Gone);
            };
            for &element in &record.elements {
                switches[element as usize] = is_muted;
            }
            Ok(Applied::Done)
        }
    }

    impl Store for Fake {
        fn load(&self) -> Vec<Record> {
            self.world().records.clone()
        }

        fn save(&self, records: &[Record]) -> io::Result<()> {
            self.world().records = records.to_vec();
            Ok(())
        }
    }

    #[test]
    fn mutes_and_puts_back_exactly_what_was_on() {
        // A left channel already muted by the person stays muted afterwards.
        let fake = Fake::new(&[true, false]);
        let mut controller = fake.controller();
        controller.mute();
        assert_eq!(fake.switches(), [true, true]);
        assert_eq!(fake.load()[0].elements, [1]);
        controller.restore();
        assert_eq!(fake.switches(), [true, false]);
        assert_eq!(fake.load(), []);
        // Nothing held: putting back again changes nothing.
        controller.restore();
        assert_eq!(fake.switches(), [true, false]);
    }

    #[test]
    fn a_muted_output_is_left_alone() {
        let fake = Fake::new(&[true]);
        let mut controller = fake.controller();
        controller.mute();
        controller.restore();
        assert_eq!(fake.switches(), [true]);
        assert_eq!(fake.world().mutes, 0);
        assert_eq!(fake.load(), []);
    }

    #[test]
    fn a_second_mute_does_not_forget_what_to_put_back() {
        let fake = Fake::new(&[false]);
        let mut controller = fake.controller();
        controller.mute();
        controller.mute();
        assert_eq!(fake.world().mutes, 1);
        controller.restore();
        assert_eq!(fake.switches(), [false]);
    }

    #[test]
    fn a_crash_while_muted_is_undone_at_the_next_start() {
        let fake = Fake::new(&[false]);
        fake.controller().mute();
        // The app died holding the mute, noted before muting.
        assert_eq!(fake.switches(), [true]);
        assert_eq!(fake.load().len(), 1);
        let mut next = fake.controller();
        next.recover();
        assert_eq!(fake.switches(), [false]);
        assert_eq!(fake.load(), []);
    }

    #[test]
    fn an_unplugged_device_waits_while_others_are_muted() {
        let fake = Fake::new(&[false]);
        let mut controller = fake.controller();
        controller.mute();
        let unplugged = fake.world().devices.remove("speakers").unwrap();
        controller.restore();
        assert_eq!(fake.load().len(), 1);
        // The next recording mutes the speakers now in use; the first note stays beside it.
        {
            let mut world = fake.world();
            world.devices.insert("built-in".into(), vec![false]);
            world.default = "built-in".into();
        }
        controller.mute();
        assert_eq!(fake.load().len(), 2);
        controller.restore();
        assert_eq!(fake.world().devices["built-in"], [false]);
        assert_eq!(fake.load().len(), 1);
        // Back, as it was unplugged (still muted): put back before the next mute.
        {
            let mut world = fake.world();
            world.devices.insert("speakers".into(), unplugged);
            world.default = "speakers".into();
        }
        controller.mute();
        assert_eq!(fake.switches(), [true]);
        assert_eq!(fake.load().len(), 1);
        controller.restore();
        assert_eq!(fake.switches(), [false]);
        assert_eq!(fake.load(), []);
    }

    #[test]
    fn a_failed_mute_leaves_nothing_muted() {
        let fake = Fake::new(&[false]);
        fake.world().fails_setting = true;
        let mut controller = fake.controller();
        controller.mute();
        fake.world().fails_setting = false;
        controller.restore();
        assert_eq!(fake.switches(), [false]);
        // The undo also failed, so the note stays and is tried again.
        assert_eq!(fake.load().len(), 1);
        controller.recover();
        assert_eq!(fake.load(), []);
    }

    #[test]
    fn quitting_puts_the_sound_back_and_mutes_no_more() {
        let fake = Fake::new(&[false]);
        let mut controller = fake.controller();
        controller.mute();
        controller.close();
        assert_eq!(fake.switches(), [false]);
        controller.mute();
        assert_eq!(fake.switches(), [false]);
        assert_eq!(fake.load(), []);
    }

    #[test]
    fn keeps_a_bounded_number_of_notes() {
        let fake = Fake::new(&[false]);
        let mut controller = fake.controller();
        for index in 0..MAX_RECORDS + 3 {
            let name = format!("device {index}");
            {
                let mut world = fake.world();
                world.devices.insert(name.clone(), vec![false]);
                world.default.clone_from(&name);
            }
            controller.mute();
            fake.world().devices.remove(&name);
            controller.restore();
        }
        let notes = fake.load();
        assert_eq!(notes.len(), MAX_RECORDS);
        // The oldest went first.
        assert_eq!(notes[0].device, "device 3");
    }
}
