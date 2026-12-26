//! The books: which models may hold a copy on the GPU, within a byte budget.
//! Callers `want` and `pin` models each frame; `plan` says what to load and what
//! to drop. The books log nothing: they note what is worth a log line, and the
//! plugin logs it.

use std::collections::{BTreeMap, HashSet};

use crate::budget::{VramReading, gib, live_budget};

/// How the books keep the models. Sizes in GiB, times in seconds, lengths in metres.
/// The defaults are those of a 6 GB card streaming 100-700 MB models.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamRules {
    /// A model stays on the GPU this long after it last showed, whatever others want.
    /// Only a budget shrunk below the resident models, a relocation short of room
    /// or running out of GPU memory drops it sooner. Default 120.
    pub keep_seconds: f32,
    /// Left free of models, for the driver and other programs' growth. Default 0.5.
    pub margin_gb: f32,
    /// Left free by every prefill, and by every admission behind the loading screen
    /// and through a relocation. Default 0.5.
    ///
    /// The game's VRAM grows in allocator steps, and one such step in everything
    /// else lowers the budget by as much (0.4 GB measured on a 2060 with 256 MiB
    /// blocks, just after the loading screen). A model nobody wants yet must not
    /// sit at the budget's edge, where that dip evicts it and prefill loads it back.
    pub headroom_gb: f32,
    /// GPU bytes per file byte, for a model not yet measured. Default 1.65.
    pub bytes_per_file_byte: f32,
    /// A caller's `near` within this distance orders the prefill, nearest first. Default 500.
    pub prefill_lead: f32,
    /// Bytes of a dropped model the driver still holds after this long stop holding
    /// room for new ones. Default 30.
    ///
    /// Rendering lets go of a model within a few frames, but wgpu's allocator keeps
    /// freed memory in its blocks until a block empties, so a free may not show; a
    /// model loaded later usually reuses it, which the reading then shows.
    pub free_wait_seconds: f32,
    /// What the budget gives up for the rest of the run each time the GPU runs out of
    /// memory. Default 0.5.
    pub oom_squeeze_gb: f32,
    /// What the driver must show free before a relocation lands. Default 0.6.
    ///
    /// It covers the destination's uploads and shadow allocations. A relocation may
    /// itself raise the usage (130-570 MB measured on a 2060), and evicted models'
    /// bytes may stay in the usage for seconds, so eviction goes on past
    /// `headroom_gb` until the reading shows this free.
    pub relocation_free_gb: f32,
    /// No model is admitted this long after a relocation lands, so the destination's
    /// uploads and shadow allocations get the room first. Default 3.
    pub settle_seconds: f32,
    /// A relocation never applied is released after this long, a bug's safety net. Default 600.
    pub orphaned_relocation_seconds: f32,
    /// Bytes handed to the render world a frame; a larger part still goes, alone. Default 12 MiB.
    pub upload_bytes_per_frame: u64,
}

impl Default for StreamRules {
    fn default() -> Self {
        Self {
            keep_seconds: 120.0,
            margin_gb: 0.5,
            headroom_gb: 0.5,
            bytes_per_file_byte: 1.65,
            prefill_lead: 500.0,
            free_wait_seconds: 30.0,
            oom_squeeze_gb: 0.5,
            relocation_free_gb: 0.6,
            settle_seconds: 3.0,
            orphaned_relocation_seconds: 600.0,
            upload_bytes_per_frame: 12 << 20,
        }
    }
}

/// One frame ages the orphaned-relocation watchdog by at most this many seconds,
/// so a stall of any length (a suspended machine, a frozen window) counts for at most one second.
const ORPHAN_FRAME_CAP_SECONDS: f32 = 1.0;

/// What a plan decided: models to start loading and models to drop.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Admission {
    pub load: Vec<&'static str>,
    pub evict: Vec<&'static str>,
}

/// What the books would have logged; the plugin logs it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Note {
    /// `apply_reading` took a reading (debug).
    Reading {
        usage: u64,
        resident: u64,
        rest: u64,
        freeing: u64,
        stuck: u64,
        budget: u64,
    },
    /// Frees held for `free_wait_seconds` grew to `bytes` (info).
    StuckFrees { bytes: u64 },
    /// A relocation is short of room and no unwanted resident model is left to drop (warn, once).
    RelocationShort,
    /// A pinned model waits for room (warn, once per path).
    PinnedWaits {
        path: &'static str,
        bytes: u64,
        room: u64,
        budget: u64,
    },
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Off,
    Loading,
    Loaded,
}

#[derive(Default)]
struct Model {
    state: State,
    /// GPU bytes: an estimate from the file until `measured` reports the real size.
    bytes: u64,
    is_measured: bool,
    pinned: bool,
    /// Seconds on the caller's clock when it last showed (was wanted at a
    /// distance of 0 or less); `None` for a model never shown, such as a
    /// prefilled one.
    last_shown: Option<f32>,
    /// The nearest ask this frame (see `Ledger::want`), cleared by `plan`.
    wanted: Option<f32>,
    /// Proposed by `prefill` this frame, cleared by `plan`.
    speculative: bool,
    /// The last `plan` found no room for it, though it is wanted.
    waiting: bool,
    /// How far the anchor is from where it would show, within
    /// `StreamRules::prefill_lead`, as its caller last said (`Ledger::near`).
    near: Option<f32>,
    /// Loaded, and the render world confirmed every mesh and image of it (a
    /// failed load is confirmed at once, with nothing on the GPU).
    resident: bool,
}

impl Model {
    /// Where it queues among models waiting to load: the nearest ask first.
    fn distance(&self) -> f32 {
        self.wanted.unwrap_or(f32::INFINITY)
    }

    /// When it last showed, for ranking: a model never shown is the oldest.
    fn shown_at(&self) -> f32 {
        self.last_shown.unwrap_or(f32::NEG_INFINITY)
    }

    /// Where it queues to make way for another model, first to leave first:
    /// those nobody wants, least recently shown first, then those wanted,
    /// furthest from showing first.
    fn leave_order(&self) -> (bool, f32) {
        match self.wanted {
            None => (false, self.shown_at()),
            Some(distance) => (true, -distance),
        }
    }
}

/// Bytes of a model dropped at `at` seconds, which the driver's usage may still hold.
#[derive(Clone, Copy, Debug)]
struct Free {
    bytes: u64,
    at: f32,
}

/// The admission hold lasts from the start of a relocation until it is
/// applied, then through the destination's real-time settle.
#[derive(Default)]
enum RelocationHold {
    #[default]
    Idle,
    Dead {
        /// Seconds of frames since the relocation started or was last pending.
        age: f32,
        /// The previous frame's time, to measure the next frame's length.
        seen: f32,
    },
    Settling {
        until: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RelocationEnd {
    Settled,
    Orphaned,
}

/// The models that may hold a GPU copy, within a byte budget.
///
/// A model is off the GPU, loading (admitted, size not yet measured) or loaded.
/// Loading and loaded models both count in `used`. A loaded model is resident
/// once the render world has prepared all of it; only resident models count in
/// `resident_bytes`.
#[derive(Default)]
pub(crate) struct Ledger {
    rules: StreamRules,
    /// The first reading `apply_reading` took in.
    first_reading: Option<VramReading>,
    /// What the books would have logged, until `take_notes`.
    notes: Vec<Note>,
    /// What the resident models may hold before one must leave. Admission
    /// fills less: see `budget()`.
    budget: u64,
    /// The most the rest of the game (all but the models) has held, by the
    /// live readings so far; `None` until one comes, and for good where the
    /// driver cannot report VRAM.
    rest_peak: Option<u64>,
    /// Models dropped whose bytes the last reading may still hold, oldest first.
    frees: Vec<Free>,
    /// Bytes of `frees` that the reading had held for `free_wait_seconds`.
    stuck: u64,
    /// A wanted model loaded into the room of stuck frees (`try_stuck_room`),
    /// and the stuck bytes then: the first reading once it lands says
    /// whether it reused them.
    trying: Option<(&'static str, u64)>,
    /// No model tries stuck room before this time: the last one did not reuse it.
    next_try: f32,
    /// Bytes every budget leaves free on top of the margin, grown by each
    /// time the GPU ran out of memory.
    squeeze: u64,
    /// The world still uploads behind the loading screen: every admission
    /// leaves `headroom_gb` free.
    entering: bool,
    /// Lifecycle of the relocation reserve and admission hold.
    relocation: RelocationHold,
    /// Whether a shortage with no evictable resident has been logged.
    shortage_warned: bool,
    /// A relocation lapsed and nobody has said so yet (`take_relocation_ended`).
    relocation_ended: Option<RelocationEnd>,
    /// The game's VRAM use at the driver's last reading, for the frame trace.
    usage: Option<u64>,
    /// The driver's budget at its last reading (`note_usage`).
    driver_budget: Option<u64>,
    /// Pending models at the last reading plus admissions and size increases
    /// since then. Landing or eviction cannot give this room back until read.
    unread_model_bytes: u64,
    /// Extra allocation growth reserved against model admission between driver
    /// readings. The measured peak of the rest accounts for retained memory.
    extra_reservation: u64,
    /// A released allocation may still be cached: release the reservation only
    /// once a new live model budget has accounted for the rest of the game.
    release_extra_after_reading: bool,
    // Ordered, so equal distances and ages resolve the same way every run.
    models: BTreeMap<&'static str, Model>,
    warned: HashSet<&'static str>,
}

impl Ledger {
    pub fn new(budget: u64, rules: StreamRules) -> Self {
        Self {
            budget,
            rules,
            ..Self::default()
        }
    }

    /// Books for a run whose world still uploads behind the loading screen:
    /// until `entered`, every admission leaves `headroom_gb` free, as a
    /// prefill always does. Those uploads raise the rest of the game by about
    /// as much before the screen lifts (from 1.8-2.0 GiB at the first reading
    /// to 2.4 GiB on a 2060), and the budget shrinks with them.
    pub fn entering(budget: u64, rules: StreamRules) -> Self {
        Self {
            entering: true,
            ..Self::new(budget, rules)
        }
    }

    pub fn set_rules(&mut self, rules: StreamRules) {
        self.rules = rules;
    }

    pub fn rules(&self) -> StreamRules {
        self.rules
    }

    /// The loading screen lifted: wanted and pinned models may fill the whole budget.
    pub fn entered(&mut self) {
        self.entering = false;
    }

    /// A relocation (the view is about to move somewhere else) started.
    /// Reserve headroom and stop new admissions until it is applied. A new
    /// one starts the hold again, including the orphaned-relocation safety net.
    pub fn relocating(&mut self, now: f32) {
        self.relocation = RelocationHold::Dead {
            age: 0.0,
            seen: now,
        };
        self.shortage_warned = false;
    }

    /// The relocation is still pending this frame: the hold is genuine, so the
    /// orphaned-relocation watchdog starts over. Nothing to do outside the
    /// hold of a pending relocation.
    pub fn still_relocating(&mut self, now: f32) {
        if let RelocationHold::Dead { age, seen } = &mut self.relocation {
            *age = 0.0;
            *seen = now;
        }
    }

    /// The relocation was applied: hold for the destination's uploads for
    /// `settle_seconds` more, even for one `relocating` never announced.
    pub fn relocated(&mut self, now: f32) {
        self.relocation = RelocationHold::Settling {
            until: now + self.rules.settle_seconds,
        };
    }

    /// Whether a relocation is under way, its settle included.
    pub fn is_relocating(&self) -> bool {
        !matches!(self.relocation, RelocationHold::Idle)
    }

    /// Whether a relocation lapsed since the last call, once, for the log.
    pub fn take_relocation_ended(&mut self) -> Option<RelocationEnd> {
        self.relocation_ended.take()
    }

    /// A pending relocation has no scheduled end. A watchdog
    /// (`orphaned_relocation_seconds`) releases a hold nothing says is still
    /// pending (an orphaned relocation, a bug). It ages by the
    /// length of each frame, capped at `ORPHAN_FRAME_CAP_SECONDS`, so a stall
    /// counts for at most one second, and `still_relocating` restarts it, so a genuine
    /// hold never lapses; only an applied relocation starts settling.
    fn expire_relocation(&mut self, now: f32) {
        let ended = match &mut self.relocation {
            RelocationHold::Dead { age, seen } => {
                *age += (now - *seen).clamp(0.0, ORPHAN_FRAME_CAP_SECONDS);
                *seen = now;
                if *age < self.rules.orphaned_relocation_seconds {
                    return;
                }
                RelocationEnd::Orphaned
            }
            RelocationHold::Settling { until } if now >= *until => RelocationEnd::Settled,
            _ => return,
        };
        self.relocation = RelocationHold::Idle;
        self.relocation_ended = Some(ended);
    }

    /// A new live budget; the next `plan` evicts down to it if needed.
    pub fn set_budget(&mut self, budget: u64) {
        self.budget = budget;
    }

    /// Takes the budget from a driver reading at `now` seconds, and says
    /// whether it did.
    ///
    /// The reading's usage beyond the resident models is the rest of the game
    /// (including shadow maps and other memory it retains) plus the models
    /// dropped that the driver has not freed yet (`frees`).
    /// The budget leaves room for the most the rest of the game has held
    /// (`rest_peak`), so a model leaving never shrinks it. Frees the reading
    /// no longer holds, freed or reused by a model loaded since, are forgotten,
    /// oldest first; one it still holds after `free_wait_seconds` no longer
    /// holds room for new models (`budget()`).
    ///
    /// While a model uploads, the reading may already hold part of it, which
    /// would count as the rest of the game, and for good: so the last budget
    /// stays until the render world confirms it.
    pub fn apply_reading(&mut self, reading: VramReading, cap: Option<u64>, now: f32) -> bool {
        if self.uploading() {
            return false;
        }
        let rest = reading.usage.saturating_sub(self.resident_bytes());
        let peak = self.rest_peak.unwrap_or(0);
        self.settle_frees(rest.saturating_sub(peak));
        let peak = peak.max(rest.saturating_sub(self.freeing()));
        self.rest_peak = Some(peak);
        self.note_stuck_frees(now);
        self.judge_try(now);
        self.set_budget(
            live_budget(reading, peak, cap, self.rules.margin_gb).saturating_sub(self.squeeze),
        );
        if self.release_extra_after_reading {
            self.extra_reservation = 0;
            self.release_extra_after_reading = false;
        }
        self.notes.push(Note::Reading {
            usage: reading.usage,
            resident: self.resident_bytes(),
            rest: peak,
            freeing: self.freeing(),
            stuck: self.stuck,
            budget: self.budget,
        });
        self.first_reading.get_or_insert(reading);
        true
    }

    /// Notes the game's VRAM use from a driver reading.
    pub fn note_usage(&mut self, usage: u64, driver_budget: u64) {
        self.usage = Some(usage);
        self.driver_budget = Some(driver_budget);
        self.unread_model_bytes = self.used().saturating_sub(self.resident_bytes());
    }

    /// The first reading the budget was taken from.
    pub fn first_reading(&self) -> Option<VramReading> {
        self.first_reading
    }

    /// Whether `relocation_free_gb` of the driver's budget showed free at the last
    /// reading; true where there is no reading to ask.
    pub fn relocation_room(&self) -> bool {
        match (self.usage, self.driver_budget) {
            (Some(usage), Some(budget)) => {
                budget.saturating_sub(usage) >= gib(self.rules.relocation_free_gb)
            }
            _ => true,
        }
    }

    /// Conservative free room at the last reading: do not credit any
    /// pending model, new admission or size growth until the next reading.
    fn allocation_headroom(&self, cap_gb: Option<f32>) -> Option<u64> {
        let (usage, budget) = (self.usage?, self.driver_budget?);
        let ceiling = cap_gb.map_or(budget, |cap| budget.min(gib(cap)));
        Some(
            ceiling
                .saturating_sub(usage)
                .saturating_sub(self.unread_model_bytes)
                .saturating_sub(gib(self.rules.margin_gb)),
        )
    }

    /// Without a live reading, do not attempt optional large allocations.
    pub fn allocation_room(&self, bytes: u64, cap_gb: Option<f32>) -> bool {
        self.allocation_headroom(cap_gb)
            .is_some_and(|headroom| headroom >= bytes)
    }

    /// Whether the extra allocation's reserve fits without taking room from
    /// already admitted models. Retain the larger reservation if it shrinks.
    pub fn extra_room(&self, bytes: u64, cap_gb: Option<f32>) -> bool {
        let bytes = bytes.max(self.extra_reservation);
        self.allocation_room(bytes, cap_gb)
            && self
                .budget
                .saturating_sub(self.stuck)
                .saturating_sub(self.used())
                >= bytes
    }

    /// Reserve before the frame's model admission. The normal model budget
    /// can be older than the latest usage (while uploads are in flight), so
    /// also bound it by the conservative headroom from the new usage.
    pub fn reserve_extra(&mut self, bytes: u64, cap_gb: Option<f32>) -> bool {
        let fits = self.extra_room(bytes, cap_gb);
        if fits || self.extra_reservation > 0 {
            let headroom = self.allocation_headroom(cap_gb).unwrap_or(0);
            self.budget = self.budget.min(self.used().saturating_add(headroom));
        }
        if fits {
            self.extra_reservation = bytes.max(self.extra_reservation);
            self.release_extra_after_reading = false;
        }
        fits
    }

    /// Whether an extra reserve is held. The driver is then read four
    /// times as often (`READ_EVERY_RESERVED`), so the growth it covers (two
    /// new shadow maps, say) is usually seen before more is allocated; a faster
    /// burst can still overshoot, and the out-of-memory recovery
    /// (`recover_from_out_of_memory`) is the net under that.
    pub fn extra_reserved(&self) -> bool {
        self.extra_reservation > 0
    }

    /// Keep the reserve through the frame that lets the allocation go: the old texture
    /// allocation may still be there until the next driver reading.
    pub fn release_extra(&mut self) {
        self.release_extra_after_reading = self.extra_reservation > 0;
    }

    /// Live budget including stuck frees, but not the optional extra room.
    fn resident_budget(&self) -> u64 {
        self.budget.saturating_sub(self.extra_reservation)
    }

    /// The game's VRAM use at the last driver reading; `None` before one, and
    /// where the driver cannot report VRAM.
    pub fn driver_usage(&self) -> Option<u64> {
        self.usage
    }

    /// The GPU ran out of memory at `now`: drops every model on the GPU or on
    /// its way there, as the failed allocation may be one of theirs, and
    /// leaves `oom_squeeze_gb` more free from now on. Returns the dropped
    /// models; the caller frees them (`unload`). They come back as the
    /// smaller budget allows, their stand-ins showing meanwhile.
    pub fn out_of_memory(&mut self, now: f32) -> Vec<&'static str> {
        let dropped: Vec<_> = self
            .models
            .iter()
            .filter(|(_, model)| model.state != State::Off)
            .map(|(&path, _)| path)
            .collect();
        for &path in &dropped {
            self.drop_model(path, now);
        }
        self.squeeze += gib(self.rules.oom_squeeze_gb);
        self.budget = self.budget.saturating_sub(gib(self.rules.oom_squeeze_gb));
        dropped
    }

    /// What models may fill: the live budget less the extra reserve and the
    /// bytes of dropped models the driver has held for `free_wait_seconds`,
    /// which may never come free.
    /// Those still count as model memory for the resident models, though, as
    /// dropping another model for them would free nothing either, and a wanted
    /// model may still try that room (`try_stuck_room`).
    pub fn budget(&self) -> u64 {
        self.resident_budget().saturating_sub(self.stuck)
    }

    /// Bytes of the models the render world confirmed on the GPU: what the
    /// driver's usage already holds. Past the budget, `plan` drops models. A
    /// model still loading or uploading is not counted, so it never triggers that.
    pub fn resident_bytes(&self) -> u64 {
        self.bytes_where(|model| model.state == State::Loaded && model.resident)
    }

    /// Bytes of the models loading or loaded.
    pub fn used(&self) -> u64 {
        self.bytes_where(|model| model.state != State::Off)
    }

    /// No model loading or waiting for the render world to confirm it, and
    /// every pinned model that fits on the GPU. A pinned model admission
    /// declines (it does not fit without dropping others, which a pin
    /// nobody wants never does) and a failed load (confirmed with nothing on
    /// the GPU) hold nothing up.
    pub fn settled(&self) -> bool {
        self.models.values().all(|model| match model.state {
            State::Off => !model.pinned || !self.fits(model.bytes),
            State::Loading => false,
            State::Loaded => model.resident,
        })
    }

    /// Loads before every unpinned model and never leaves for one, but only
    /// within the budget. It does not evict others to load unless it is
    /// wanted (one near the camera): then it may drop unpinned models that
    /// make way (`make_room`).
    pub fn pin(&mut self, path: &'static str) {
        self.model_mut(path).pinned = true;
    }

    /// Asks for the model this frame. `distance` is how far, in metres, the
    /// asking anchor is from where the model would show: 0 or less means it
    /// shows now (and counts as shown), more means it is wanted ahead of
    /// showing, from the lead the caller picks. Every caller measures alike, as models
    /// queue to load and make way for each other by it: a wanted model may
    /// drop one wanted further from showing that does not show now and has
    /// not shown for `keep_seconds`. The smallest distance of several asks stands.
    pub fn want(&mut self, path: &'static str, distance: f32) {
        let model = self.model_mut(path);
        model.wanted = Some(
            model
                .wanted
                .map_or(distance, |nearest| nearest.min(distance)),
        );
    }

    /// Proposes the model to the next `plan` as a speculative load. It queues
    /// after every ask, loads only into room that stays `headroom_gb`
    /// short of the budget, never makes another model leave, and is not
    /// stamped as shown: until it shows, it is the first to leave.
    pub fn prefill(&mut self, path: &'static str) {
        self.model_mut(path).speculative = true;
    }

    /// Notes how far, in metres, the stream anchor is from where the model
    /// would show, for a model not yet wanted: within `prefill_lead`, prefill
    /// takes the nearest such model before the fill order. Callers say it each
    /// frame; a distance past the lead (or infinite) forgets it.
    pub fn near(&mut self, path: &'static str, distance: f32) {
        let lead = self.rules.prefill_lead;
        self.model_mut(path).near = (distance <= lead).then_some(distance);
    }

    /// Sizes the model from its file until it is measured.
    pub fn estimate(&mut self, path: &'static str, file_len: u64) {
        let per_byte = self.rules.bytes_per_file_byte;
        let model = self.model_mut(path);
        if !model.is_measured {
            let bytes = (file_len as f32 * per_byte) as u64;
            let growth = if model.state != State::Off {
                bytes.saturating_sub(model.bytes)
            } else {
                0
            };
            model.bytes = bytes;
            self.unread_model_bytes = self.unread_model_bytes.saturating_add(growth);
        }
    }

    /// The load finished. `bytes` replaces the estimate and stays the size for
    /// any later reload; `None` keeps the estimate.
    pub fn measured(&mut self, path: &'static str, bytes: Option<u64>) {
        let model = self.model_mut(path);
        if model.state == State::Loading {
            model.state = State::Loaded;
        }
        if let Some(bytes) = bytes {
            let growth = if model.state != State::Off {
                bytes.saturating_sub(model.bytes)
            } else {
                0
            };
            model.bytes = bytes;
            model.is_measured = true;
            self.unread_model_bytes = self.unread_model_bytes.saturating_add(growth);
        }
    }

    /// Decides what to load and what to drop at `now` seconds, marks loads as
    /// loading and drops as off, and clears this frame's wants and prefills.
    ///
    /// Admission counts every model in `used`, so uploads in flight keep their
    /// room. The over-budget step counts only the resident models, the ones the
    /// reading holds apart from the rest of the game, against the live budget
    /// without `budget()`'s cut for frees that never showed: a model still
    /// uploading must not make a healthy budget look overcommitted, nor must
    /// memory that dropping a model does not give back make more models leave.
    pub fn plan(&mut self, now: f32) -> Admission {
        let mut admission = Admission::default();
        self.begin_plan(now);
        // While relocating, the headroom is no budget the models may use.
        self.expire_relocation(now);
        let relocating = !matches!(self.relocation, RelocationHold::Idle);
        let limit = if relocating {
            self.resident_budget()
                .saturating_sub(gib(self.rules.headroom_gb))
        } else {
            self.resident_budget()
        };
        // Through the relocation, models go on leaving while the reading shows too
        // little free (the relocation's own growth, bytes freed late).
        let short = relocating && !self.relocation_room();
        if !short {
            self.shortage_warned = false;
        }
        if self.resident_bytes() > limit || short {
            // The budget shrank. Drop one model per plan: the reading's numbers lag the GPU's frees.
            if let Some(path) = self.evict_over_budget(now) {
                admission.evict.push(path);
            } else if short && !self.shortage_warned {
                self.shortage_warned = true;
                self.notes.push(Note::RelocationShort);
            }
        } else if !relocating {
            for path in self.pending() {
                self.admit(path, now, &mut admission);
            }
        }
        for model in self.models.values_mut() {
            model.wanted = None;
            model.speculative = false;
        }
        admission
    }

    /// The first file of `order` that is off and that `plan` would admit as a
    /// prefill (`fits_prefill`), while no model is loading and no wanted model
    /// waits (as of the last `plan`). A model whose load failed (measured at 0
    /// bytes) is skipped, or prefill would load it again each time it leaves.
    /// A pinned model too big for the card is not wanted and never holds it back.
    pub fn next_prefill(&self, order: &[&'static str]) -> Option<&'static str> {
        if self
            .models
            .values()
            .any(|model| model.state == State::Loading || model.waiting)
        {
            return None;
        }
        let fits = |model: &Model| {
            let failed = model.is_measured && model.bytes == 0;
            model.state == State::Off && !failed && self.fits_prefill(model.bytes)
        };
        let nearest = self
            .models
            .iter()
            .filter(|(_, model)| fits(model))
            .filter_map(|(&path, model)| Some((path, model.near?)))
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(path, _)| path);
        nearest.or_else(|| {
            order
                .iter()
                .copied()
                .find(|path| self.models.get(path).is_some_and(fits))
        })
    }

    fn model_mut(&mut self, path: &'static str) -> &mut Model {
        self.models.entry(path).or_default()
    }

    fn bytes_where(&self, counted: impl Fn(&Model) -> bool) -> u64 {
        self.models
            .values()
            .filter(|model| counted(model))
            .map(|model| model.bytes)
            .sum()
    }

    fn room(&self) -> u64 {
        self.budget().saturating_sub(self.used())
    }

    /// Whether `bytes` more fit the budget without dropping anything, less
    /// the headroom behind the loading screen: all a pinned model nobody wants
    /// may ask, as it never evicts others.
    fn fits(&self, bytes: u64) -> bool {
        self.deficit(bytes + self.reserve()) == 0
    }

    /// Bytes admission leaves free: `headroom_gb` behind the loading screen or
    /// during a relocation, none otherwise.
    fn reserve(&self) -> u64 {
        if self.entering || !matches!(self.relocation, RelocationHold::Idle) {
            gib(self.rules.headroom_gb)
        } else {
            0
        }
    }

    /// Whether `bytes` more fit while `headroom_gb` stays free: the
    /// one rule for what a prefill may take, kept by both the choice of file
    /// and its admission. The same headroom behind the loading screen as past it.
    fn fits_prefill(&self, bytes: u64) -> bool {
        self.deficit(bytes + gib(self.rules.headroom_gb)) == 0
    }

    /// Bytes that must leave before `bytes` more fit the budget. Unlike
    /// `room()`, exact when the uploads in flight already put `used()` past the
    /// budget, where `room()` reads 0 and hides how far.
    fn deficit(&self, bytes: u64) -> u64 {
        (self.used() + bytes).saturating_sub(self.budget())
    }

    /// Stamps every model showing this frame (wanted at a distance of 0 or
    /// less) as shown now, and forgets who waited.
    fn begin_plan(&mut self, now: f32) {
        for model in self.models.values_mut() {
            if model.wanted.is_some_and(|distance| distance <= 0.0) {
                model.last_shown = Some(now);
            }
            model.waiting = false;
        }
    }

    /// Takes the model off the GPU at `now`. Once a live reading has come,
    /// its bytes count as freeing until a reading shows them gone.
    fn drop_model(&mut self, path: &'static str, now: f32) {
        let model = self.model_mut(path);
        model.state = State::Off;
        let bytes = model.bytes;
        if self.rest_peak.is_some() {
            self.frees.push(Free { bytes, at: now });
        }
    }

    /// A model is loaded and not yet confirmed on the GPU. One still loading
    /// has nothing there: its parts reach the render world in the frame it
    /// is measured.
    fn uploading(&self) -> bool {
        self.models
            .values()
            .any(|model| model.state == State::Loaded && !model.resident)
    }

    /// Bytes of the dropped models the last reading may still hold.
    fn freeing(&self) -> u64 {
        self.frees.iter().map(|free| free.bytes).sum()
    }

    /// Forgets frees, oldest first, until they total no more than `held`,
    /// what the reading holds beyond the rest of the game's peak.
    fn settle_frees(&mut self, held: u64) {
        let mut gone = self.freeing().saturating_sub(held);
        self.frees.retain_mut(|free| {
            let settled = free.bytes.min(gone);
            gone -= settled;
            free.bytes -= settled;
            free.bytes > 0
        });
    }

    /// Counts the frees held for `free_wait_seconds` at `now`, and notes when there are more.
    fn note_stuck_frees(&mut self, now: f32) {
        let stuck = self
            .frees
            .iter()
            .filter(|free| now - free.at >= self.rules.free_wait_seconds)
            .map(|free| free.bytes)
            .sum();
        if stuck > self.stuck {
            self.notes.push(Note::StuckFrees { bytes: stuck });
        }
        self.stuck = stuck;
    }

    /// For when the resident models alone (`resident_bytes`) exceed the budget:
    /// drops the resident model nobody wants this frame that showed least
    /// recently (one never shown, such as a prefilled one, first), unpinned
    /// before pinned. Models still loading or uploading are neither counted nor
    /// dropped.
    fn evict_over_budget(&mut self, now: f32) -> Option<&'static str> {
        let (&path, _) = self
            .models
            .iter()
            .filter(|(_, model)| {
                model.state == State::Loaded && model.resident && model.wanted.is_none()
            })
            .min_by(|(_, a), (_, b)| {
                a.pinned
                    .cmp(&b.pinned)
                    .then(a.shown_at().total_cmp(&b.shown_at()))
            })?;
        self.drop_model(path, now);
        Some(path)
    }

    /// Models to load, pinned first, then the nearest ask, then the prefills.
    fn pending(&self) -> Vec<&'static str> {
        let mut pending: Vec<_> = self
            .models
            .iter()
            .filter(|(_, model)| {
                model.state == State::Off
                    && (model.pinned || model.wanted.is_some() || model.speculative)
            })
            .collect();
        pending.sort_by(|(_, a), (_, b)| {
            b.pinned
                .cmp(&a.pinned)
                .then(a.distance().total_cmp(&b.distance()))
        });
        pending.into_iter().map(|(&path, _)| path).collect()
    }

    /// Loads the model if it fits, after dropping models that make way for it
    /// when it must. A model asked for this frame may drop them, pinned or
    /// not; a pinned model nobody asks for (the startup admission) loads only
    /// into room already free. Pinned models never make way, so none drops
    /// another. Loading is not showing: the model is stamped once it shows.
    fn admit(&mut self, path: &'static str, now: f32, admission: &mut Admission) {
        let Some(model) = self.models.get(path) else {
            return;
        };
        let (bytes, pinned, wanted) = (model.bytes, model.pinned, model.wanted);
        if !pinned && wanted.is_none() {
            // Only prefilled: no eviction, no stamp, and no waiting, which a
            // real ask does.
            if self.fits_prefill(bytes) {
                self.start_admission(path, bytes, admission);
            }
            return;
        }
        let fits = self.fits(bytes)
            || wanted.is_some_and(|distance| {
                self.make_room(bytes, distance, now, &mut admission.evict)
                    || self.try_stuck_room(path, bytes, now)
            });
        if fits {
            self.start_admission(path, bytes, admission);
        } else if pinned {
            self.warn_pinned_waits(path, bytes);
        } else {
            self.model_mut(path).waiting = true;
        }
    }

    fn start_admission(&mut self, path: &'static str, bytes: u64, admission: &mut Admission) {
        self.model_mut(path).state = State::Loading;
        self.unread_model_bytes = self.unread_model_bytes.saturating_add(bytes);
        admission.load.push(path);
    }

    /// Drops the models that make way for one wanted at `distance`, in their
    /// order, until `bytes` more fit, and says whether they do. Drops
    /// nothing when even all of them would not make room.
    fn make_room(
        &mut self,
        bytes: u64,
        distance: f32,
        now: f32,
        evicted: &mut Vec<&'static str>,
    ) -> bool {
        let needed = bytes + self.reserve();
        let ways = self.making_way(distance, now);
        let freed: u64 = ways.iter().map(|path| self.models[path].bytes).sum();
        if self.deficit(needed) > freed {
            return false;
        }
        for path in ways {
            if self.deficit(needed) == 0 {
                break;
            }
            self.drop_model(path, now);
            evicted.push(path);
        }
        true
    }

    /// The models that make way for one wanted at `distance`, first to leave
    /// first (`Model::leave_order`): loaded, unpinned, not shown for
    /// `keep_seconds` (a model never shown, at once), and either wanted by
    /// nobody or wanted further from showing than it and not showing now.
    fn making_way(&self, distance: f32, now: f32) -> Vec<&'static str> {
        let mut ways: Vec<_> = self
            .models
            .iter()
            .filter(|(_, model)| {
                model.state == State::Loaded
                    && !model.pinned
                    && now - model.shown_at() >= self.rules.keep_seconds
                    && model.wanted.is_none_or(|wanted| wanted > distance.max(0.0))
            })
            .collect();
        ways.sort_by(|(_, a), (_, b)| {
            let (a, b) = (a.leave_order(), b.leave_order());
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        });
        ways.into_iter().map(|(&path, _)| path).collect()
    }

    /// Whether the wanted model may load into the room of stuck frees, and
    /// notes it if so. wgpu usually places a new model in the blocks a dropped
    /// one left, which only a reading after the new model lands can show, so
    /// without a try that room would stay lost for the run. One model tries at
    /// a time, within the live budget; if it went to a new block instead, the
    /// driver's usage rises by at most that model, inside `margin_gb`.
    fn try_stuck_room(&mut self, path: &'static str, bytes: u64, now: f32) -> bool {
        let fits_live = self.used() + bytes + self.reserve() <= self.resident_budget();
        let may = self.trying.is_none() && now >= self.next_try && bytes <= self.stuck;
        if may && fits_live {
            self.trying = Some((path, self.stuck));
        }
        may && fits_live
    }

    /// Once the model trying stuck room has landed (or failed to load): if the
    /// stuck bytes did not fall, it took a new block, and the next try waits
    /// `free_wait_seconds`. Frees turning stuck meanwhile read as a miss too,
    /// which only delays the next try.
    fn judge_try(&mut self, now: f32) {
        let Some((path, stuck_before)) = self.trying else {
            return;
        };
        let model = &self.models[path];
        if model.state != State::Off && !model.resident {
            return;
        }
        self.trying = None;
        if self.stuck >= stuck_before {
            self.next_try = now + self.rules.free_wait_seconds;
        }
    }

    fn warn_pinned_waits(&mut self, path: &'static str, bytes: u64) {
        if self.warned.insert(path) {
            self.notes.push(Note::PinnedWaits {
                path,
                bytes,
                room: self.room(),
                budget: self.budget(),
            });
        }
    }

    /// What the books would have logged since the last call.
    pub fn take_notes(&mut self) -> Vec<Note> {
        std::mem::take(&mut self.notes)
    }

    /// An admitted model's file started loading: nothing of it is on the GPU yet.
    pub fn begin_load(&mut self, path: &'static str) {
        self.model_mut(path).resident = false;
    }

    /// An evicted model's handles were dropped.
    pub fn unload(&mut self, path: &'static str) {
        self.model_mut(path).resident = false;
    }

    /// The load failed: the model ends loaded at 0 bytes and confirmed, with
    /// nothing on the GPU, so it holds neither `settled` nor room and callers
    /// keep showing their stand-in. Once it has left, a retry is admitted at
    /// 0 bytes until measured.
    pub fn fail(&mut self, path: &'static str) {
        self.measured(path, Some(0));
        self.model_mut(path).resident = true;
    }

    /// Marks a loaded model resident, if its handles are still `held`; its
    /// bytes the first time, `None` after.
    pub fn mark_resident(&mut self, path: &'static str, held: bool) -> Option<u64> {
        let model = self.models.get_mut(path)?;
        let newly = model.state == State::Loaded && held && !model.resident;
        model.resident |= newly;
        newly.then_some(model.bytes)
    }

    /// The models admitted and not yet measured.
    pub fn loading(&self) -> Vec<&'static str> {
        self.models
            .iter()
            .filter(|(_, model)| model.state == State::Loading)
            .map(|(&path, _)| path)
            .collect()
    }

    pub fn is_resident(&self, path: &'static str) -> bool {
        self.models.get(path).is_some_and(|model| model.resident)
    }

    /// Puts a model on the GPU as a load and the render world's confirmation
    /// would leave it, for tests.
    pub fn insert_resident(&mut self, path: &'static str) {
        let model = self.model_mut(path);
        model.state = State::Loaded;
        model.resident = true;
    }

    /// When the model last showed, as `plan` stamped it; `None` if never.
    pub fn last_shown(&self, path: &'static str) -> Option<f32> {
        self.models.get(path)?.last_shown
    }
}

#[cfg(test)]
impl Ledger {
    /// Sets a model's size directly, as if it were measured.
    pub(crate) fn estimate_exact(&mut self, path: &'static str, bytes: u64) {
        self.model_mut(path).bytes = bytes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    /// The numbers the assertions are written against.
    const RULES: StreamRules = StreamRules {
        keep_seconds: 120.0,
        margin_gb: 0.5,
        headroom_gb: 0.5,
        bytes_per_file_byte: 1.65,
        prefill_lead: 500.0,
        free_wait_seconds: 30.0,
        oom_squeeze_gb: 0.5,
        relocation_free_gb: 0.6,
        settle_seconds: 3.0,
        orphaned_relocation_seconds: 600.0,
        upload_bytes_per_frame: 12 << 20,
    };

    /// The render world confirms the loaded model, as `note_resident_models` would.
    fn confirm(models: &mut Ledger, path: &'static str) {
        models.model_mut(path).resident = true;
    }

    /// Wants the model, plans it in with room to spare, reports its size, and
    /// confirms it on the GPU.
    fn fake_loaded(models: &mut Ledger, path: &'static str, bytes: u64, shown: f32) {
        models.want(path, 0.0);
        assert_eq!(models.plan(shown).load, [path], "{path} needs room");
        models.measured(path, Some(bytes));
        confirm(models, path);
    }

    #[test]
    fn the_default_rules_are_roadsides_numbers() {
        let rules = StreamRules::default();
        assert_eq!(rules.keep_seconds, 120.0);
        assert_eq!(rules.margin_gb, 0.5);
        assert_eq!(rules.headroom_gb, 0.5);
        assert_eq!(rules.bytes_per_file_byte, 1.65);
        assert_eq!(rules.prefill_lead, 500.0);
        assert_eq!(rules.free_wait_seconds, 30.0);
        assert_eq!(rules.oom_squeeze_gb, 0.5);
        assert_eq!(rules.relocation_free_gb, 0.6);
        assert_eq!(rules.settle_seconds, 3.0);
        assert_eq!(rules.orphaned_relocation_seconds, 600.0);
        assert_eq!(rules.upload_bytes_per_frame, 12 << 20);
    }

    #[test]
    fn custom_rules_keep_a_shown_model_longer() {
        let longer = StreamRules {
            keep_seconds: 300.0,
            ..StreamRules::default()
        };
        for (rules, evicted) in [(longer, vec![]), (StreamRules::default(), vec!["a"])] {
            let mut models = Ledger::new(300 * MB, rules);
            fake_loaded(&mut models, "a", 250 * MB, 0.0);
            models.estimate_exact("b", 100 * MB);
            models.want("b", 10.0); // b needs a's room at t = 200 s
            assert_eq!(models.plan(200.0).evict, evicted);
        }
    }

    #[test]
    fn a_reading_is_noted_once_per_reading_and_the_first_is_kept() {
        let mut models = Ledger::new(0, StreamRules::default());
        let first = VramReading {
            budget: gib(6.0),
            usage: gib(2.0),
            card: gib(6.0),
        };
        let second = VramReading {
            usage: gib(2.5),
            ..first
        };
        assert_eq!(models.first_reading(), None);
        assert!(models.apply_reading(first, None, 1.0));
        assert!(models.apply_reading(second, None, 2.0));
        let notes = models.take_notes();
        assert_eq!(notes.len(), 2);
        assert!(
            notes
                .iter()
                .all(|note| matches!(note, Note::Reading { .. }))
        );
        assert_eq!(models.first_reading(), Some(first));
        assert!(models.take_notes().is_empty());
    }

    #[test]
    fn a_short_relocation_with_nothing_to_drop_notes_it_once() {
        let mut models = Ledger::new(gib(1.0), StreamRules::default());
        models.relocating(0.0);
        models.note_usage(gib(5.8), gib(6.0));
        models.plan(1.0);
        models.plan(2.0);
        assert_eq!(models.take_notes(), [Note::RelocationShort]);
    }

    #[test]
    fn a_pinned_model_admission_declines_does_not_hold_settled() {
        let mut models = Ledger::new(300 * MB, StreamRules::default());
        fake_loaded(&mut models, "site", 100 * MB, 0.0);
        models.estimate_exact("tree", 250 * MB);
        models.pin("tree");
        models.want("site", 0.0);
        assert!(
            models.plan(1.0).load.is_empty(),
            "a pin never evicts the site"
        );
        assert!(
            models.settled(),
            "the tree cannot fit, so nothing waits for it"
        );

        models.set_budget(400 * MB); // room after all: it loads next plan
        assert!(!models.settled());
        assert_eq!(models.plan(2.0).load, ["tree"]);
    }

    #[test]
    fn a_default_resource_has_no_budget_and_admits_nothing() {
        let mut models = Ledger::default();
        assert_eq!(models.budget(), 0);
        models.estimate_exact("a", MB);
        models.want("a", 1.0);
        assert!(models.plan(0.0).load.is_empty());
    }

    #[test]
    fn the_live_budget_is_what_the_driver_leaves_minus_a_margin() {
        // GiB as bytes, independent of the production conversion.
        let gib = |gb: f32| (gb * (1u64 << 30) as f32) as u64;
        // A 4 GB card: driver budget 3.9 GiB; the rest of the game uses 2.5 GiB
        let reading = VramReading {
            budget: gib(3.9),
            usage: gib(3.0),
            card: 0,
        };
        assert_eq!(
            live_budget(reading, gib(2.5), None, 0.5),
            gib(3.9 - 2.5 - RULES.margin_gb)
        );
        assert_eq!(
            live_budget(reading, gib(2.5), Some(gib(3.5)), 0.5),
            gib(3.5 - 2.5 - RULES.margin_gb)
        );
        assert_eq!(live_budget(reading, gib(3.6), None, 0.5), 0);
    }

    #[test]
    fn large_allocations_require_live_headroom_and_respect_the_cap() {
        let mut models = Ledger::new(gib(12.0), StreamRules::default());
        assert!(!models.allocation_room(gib(1.0), None));
        models.note_usage(gib(10.0), gib(15.0));
        assert!(models.allocation_room(gib(1.0), None));
        assert!(!models.allocation_room(gib(1.0), Some(11.0)));
        assert!(models.allocation_room(gib(1.0), Some(11.5)));
        assert!(!models.allocation_room(gib(5.0), None));
        models.estimate_exact("pending", gib(1.0));
        models.want("pending", 0.0);
        assert_eq!(models.plan(0.0).load, ["pending"]);
        assert!(!models.allocation_room(gib(1.0), Some(11.5)));
        assert!(models.allocation_room(gib(1.0), Some(12.5)));
    }

    #[test]
    fn a_model_landing_after_the_reading_still_holds_allocation_room() {
        let mut models = Ledger::new(gib(12.0), StreamRules::default());
        models.estimate_exact("model", gib(1.0));
        models.want("model", 0.0);
        assert_eq!(models.plan(0.0).load, ["model"]);
        models.note_usage(gib(10.0), gib(12.0));
        assert!(!models.allocation_room(gib(1.0), None));

        models.measured("model", Some(gib(1.0)));
        confirm(&mut models, "model");
        assert!(!models.allocation_room(gib(1.0), None));

        models.note_usage(gib(11.0), gib(12.0));
        assert!(!models.allocation_room(gib(1.0), None));
        models.note_usage(gib(11.0), gib(13.0));
        assert!(models.allocation_room(gib(1.0), None));
    }

    #[test]
    fn a_model_admitted_and_landed_after_the_reading_keeps_its_measured_growth() {
        let mut models = Ledger::new(gib(12.0), StreamRules::default());
        models.note_usage(gib(10.0), gib(12.5));
        models.estimate_exact("model", gib(0.5));
        models.want("model", 0.0);
        assert_eq!(models.plan(0.0).load, ["model"]);
        models.measured("model", Some(gib(1.25)));
        confirm(&mut models, "model");
        assert!(!models.allocation_room(gib(1.0), None));
    }

    #[test]
    fn an_extra_reserve_takes_the_room_before_model_admission() {
        // The model budget may still be stale while the driver has less room.
        let mut models = Ledger::new(gib(4.0), StreamRules::default());
        models.note_usage(gib(10.0), gib(12.5));
        assert!(!models.extra_reserved());
        assert!(models.reserve_extra(gib(1.0), None));
        assert!(models.extra_reserved());
        assert_eq!(models.budget(), gib(1.0));

        models.estimate_exact("model", gib(1.5));
        models.want("model", 0.0);
        assert!(models.plan(0.0).load.is_empty());

        models.release_extra();
        // Do not promise the old map's room before a fresh budget reading.
        models.want("model", 0.0);
        assert!(models.plan(1.0).load.is_empty());
        assert!(models.apply_reading(
            VramReading {
                budget: gib(12.5),
                usage: gib(10.0),
                card: gib(16.0)
            },
            None,
            2.0,
        ));
        assert_eq!(models.budget(), gib(2.0));
        models.want("model", 0.0);
        assert_eq!(models.plan(2.0).load, ["model"]);
    }

    #[test]
    fn the_live_budget_takes_the_smaller_of_the_cap_and_the_driver_budget() {
        let reading = VramReading {
            budget: gib(15.0),
            usage: gib(3.0),
            card: gib(16.0),
        };
        assert_eq!(live_budget(reading, gib(2.5), None, 0.5), gib(12.0));
        assert_eq!(
            live_budget(reading, gib(2.5), Some(gib(6.0)), 0.5),
            gib(3.0)
        );
        let small = VramReading {
            budget: gib(5.75),
            card: gib(6.0),
            ..reading
        };
        assert_eq!(
            live_budget(small, gib(2.5), Some(gib(12.0)), 0.5),
            gib(2.75)
        );
    }

    #[test]
    fn a_reading_taken_while_a_model_uploads_keeps_the_last_budget() {
        // GiB as bytes, independent of the production conversion.
        let gib = |gb: f32| (gb * (1u64 << 30) as f32) as u64;
        let mut models = Ledger::new(gib(2.0), StreamRules::default());
        fake_loaded(&mut models, "a", 300 * MB, 0.0);
        models.estimate_exact("b", 400 * MB);
        models.want("b", 0.0);
        assert_eq!(models.plan(1.0).load, ["b"]);

        // None of b is on the GPU while it loads (its parts reach the render
        // world in the frame it is measured), so the reading is taken in:
        // behind the loading screen, where models load one after another, the budget
        // follows the driver.
        let loading = VramReading {
            budget: gib(6.0),
            usage: gib(2.0) + 300 * MB,
            card: 0,
        };
        assert!(models.apply_reading(loading, None, 2.0), "loading");
        let budget = live_budget(loading, gib(2.0), None, 0.5);
        assert_eq!(models.budget(), budget);

        // Once measured, the driver's usage may hold some or all of b, which
        // would read as the rest of the game.
        let uploading = VramReading {
            usage: gib(2.0) + 700 * MB,
            ..loading
        };
        models.measured("b", Some(400 * MB)); // the render world has not confirmed it
        assert!(!models.apply_reading(uploading, None, 3.0), "uploading");
        assert_eq!(models.budget(), budget, "the last budget stays");

        confirm(&mut models, "b");
        assert!(models.apply_reading(uploading, None, 4.0));
        assert_eq!(models.budget(), budget);
    }

    /// Books with "a" (shown at 0 s) and "b" (shown at 10 s), 100 MB each,
    /// and the reading taken in at 20 s that leaves them exactly the budget.
    fn two_models_at_the_budget() -> (Ledger, VramReading) {
        let mut models = Ledger::new(200 * MB, StreamRules::default());
        fake_loaded(&mut models, "a", 100 * MB, 0.0);
        fake_loaded(&mut models, "b", 100 * MB, 10.0);
        let rest = gib(2.5); // the rest of the game, as on a 2060
        let reading = VramReading {
            budget: rest + 200 * MB + gib(RULES.margin_gb),
            usage: rest + 200 * MB,
            card: 0,
        };
        assert!(models.apply_reading(reading, None, 20.0));
        assert_eq!(models.budget(), 200 * MB);
        (models, reading)
    }

    #[test]
    fn running_out_of_memory_drops_every_model_and_squeezes_the_budget() {
        let (mut models, full) = two_models_at_the_budget();
        models.estimate_exact("c", 10 * MB);
        models.want("c", 0.0);
        models.set_budget(gib(1.0));
        assert_eq!(models.plan(20.0).load, ["c"]);

        assert_eq!(models.out_of_memory(21.0), ["a", "b", "c"], "loading too");
        assert_eq!(models.resident_bytes(), 0);
        assert_eq!(models.budget(), gib(1.0) - gib(RULES.oom_squeeze_gb));

        // Every reading from now on leaves the squeeze free as well.
        let roomy = VramReading {
            budget: full.budget + gib(1.0),
            usage: full.usage - 200 * MB,
            card: 0,
        };
        assert!(models.apply_reading(roomy, None, 60.0));
        assert_eq!(
            models.budget(),
            200 * MB + gib(1.0) - gib(RULES.oom_squeeze_gb)
        );
    }

    #[test]
    fn an_eviction_does_not_shrink_the_budget_before_the_driver_frees_it() {
        let (mut models, full) = two_models_at_the_budget();
        // Another program takes 50 MB: "a" leaves.
        let tighter = VramReading {
            budget: full.budget - 50 * MB,
            ..full
        };
        assert!(models.apply_reading(tighter, None, 21.0));
        assert_eq!(models.plan(21.0).evict, ["a"]);

        // The driver has not freed "a" yet: its bytes are not the rest of the game.
        assert!(models.apply_reading(tighter, None, 22.0));
        assert_eq!(models.budget(), 150 * MB);
        assert!(models.plan(22.0).evict.is_empty(), "b stays");

        // Once the driver frees it, the rest of the game growing back by as
        // much is the game's own.
        let freed = VramReading {
            usage: tighter.usage - 100 * MB,
            ..tighter
        };
        assert!(models.apply_reading(freed, None, 23.0));
        assert_eq!(models.budget(), 150 * MB);
        assert!(models.apply_reading(tighter, None, 24.0));
        assert_eq!(models.budget(), 50 * MB);

        // A free the driver never shows holds room only for a while.
        let (mut models, _) = two_models_at_the_budget();
        assert!(models.apply_reading(tighter, None, 21.0));
        assert_eq!(models.plan(21.0).evict, ["a"]);
        let waited = 21.0 + RULES.free_wait_seconds;
        assert!(models.apply_reading(tighter, None, waited - 1.0));
        assert_eq!(models.budget(), 150 * MB, "it still holds its room");
        assert!(models.apply_reading(tighter, None, waited));
        assert_eq!(models.budget(), 50 * MB, "it no longer does");
        assert!(
            models.plan(waited).evict.is_empty(),
            "nor does b leave for it: that would free nothing either"
        );
    }

    /// "a" was measured with a map of 60 MB that "b" wears as well: "b" keeps it on the GPU after
    /// "a" has left, and the books hold its room until "b" leaves too.
    #[test]
    fn a_shared_map_holds_its_room_until_its_last_wearer_leaves() {
        let (mut models, full) = two_models_at_the_budget();
        let rest = full.usage - 200 * MB;
        let roomy = |usage| VramReading {
            budget: full.budget + gib(1.0),
            usage,
            ..full
        };
        models.set_budget(150 * MB);
        assert_eq!(models.plan(21.0).evict, ["a"]);

        // The driver gives back what "a" alone held.
        let with_the_map = roomy(rest + 160 * MB);
        let waited = 21.0 + RULES.free_wait_seconds;
        assert!(models.apply_reading(with_the_map, None, waited));
        assert_eq!(models.freeing(), 60 * MB, "the map");
        let all = models.resident_budget();
        assert_eq!(models.budget(), all - 60 * MB);

        models.set_budget(50 * MB);
        assert_eq!(models.plan(waited + 1.0).evict, ["b"]);
        assert!(models.apply_reading(roomy(rest), None, waited + 2.0));
        assert_eq!(models.freeing(), 0);
        assert_eq!(models.budget(), all, "none of it is the rest of the game");
    }

    /// `two_models_at_the_budget` after another program took 50 MB: "a" left
    /// at 21 s and the driver still holds its 100 MB `RULES.free_wait_seconds`
    /// later, so they are stuck. Returns the books, that reading and the time.
    fn a_stuck_free() -> (Ledger, VramReading, f32) {
        let (mut models, full) = two_models_at_the_budget();
        let tighter = VramReading {
            budget: full.budget - 50 * MB,
            ..full
        };
        assert!(models.apply_reading(tighter, None, 21.0));
        assert_eq!(models.plan(21.0).evict, ["a"]);
        let waited = 21.0 + RULES.free_wait_seconds;
        assert!(models.apply_reading(tighter, None, waited));
        assert_eq!(models.budget(), 50 * MB, "b fills it");
        (models, tighter, waited)
    }

    #[test]
    fn a_wanted_model_loads_into_stuck_room_and_frees_it_when_it_reuses_it() {
        let (mut models, tighter, now) = a_stuck_free();
        models.estimate_exact("c", 30 * MB);
        models.want("c", 0.0);
        assert_eq!(models.plan(now).load, ["c"], "the live budget has room");
        // Before it lands, a reading tells nothing.
        assert!(models.apply_reading(tighter, None, now + 0.5));
        models.measured("c", Some(30 * MB));
        confirm(&mut models, "c");

        // The driver's usage did not rise: "c" took over 30 MB of a's bytes.
        assert!(models.apply_reading(tighter, None, now + 1.0));
        assert_eq!(models.budget(), 80 * MB, "70 MB still stuck");
        models.estimate_exact("d", 20 * MB);
        models.want("d", 0.0);
        assert_eq!(models.plan(now + 1.0).load, ["d"], "the next may try too");
    }

    #[test]
    fn a_model_that_does_not_reuse_stuck_room_stops_the_next_trying_for_a_while() {
        let (mut models, tighter, now) = a_stuck_free();
        models.estimate_exact("c", 30 * MB);
        models.want("c", 0.0);
        assert_eq!(models.plan(now).load, ["c"]);
        models.measured("c", Some(30 * MB));
        confirm(&mut models, "c");

        // The driver's usage rose by all of it: it went to a new block.
        let fresh = VramReading {
            usage: tighter.usage + 30 * MB,
            ..tighter
        };
        assert!(models.apply_reading(fresh, None, now + 1.0));
        models.estimate_exact("d", 10 * MB);
        models.want("d", 0.0);
        assert!(models.plan(now + 1.0).load.is_empty(), "d waits");
        let later = now + 1.0 + RULES.free_wait_seconds;
        assert!(models.apply_reading(fresh, None, later));
        models.want("d", 0.0);
        assert_eq!(models.plan(later).load, ["d"]);
    }

    #[test]
    fn the_reserve_is_the_high_water_mark_of_the_rest_of_the_game_plus_the_margin() {
        let driver = gib(4.0);
        // Takes in a reading where the rest of the game uses `rest`.
        let read = |models: &mut Ledger, rest: u64, at: f32| {
            let usage = rest + models.resident_bytes();
            let reading = VramReading {
                budget: driver,
                usage,
                card: 0,
            };
            assert!(models.apply_reading(reading, None, at));
            models.budget()
        };
        let mut models = Ledger::new(0, StreamRules::default());
        assert_eq!(
            read(&mut models, gib(1.0), 0.0),
            driver - gib(1.0) - gib(RULES.margin_gb),
            "not the 2.4 GiB of a fixed reserve"
        );
        fake_loaded(&mut models, "a", 300 * MB, 0.0);
        let peak = driver - gib(1.5) - gib(RULES.margin_gb);
        assert_eq!(read(&mut models, gib(1.5), 1.0), peak, "the rise counts");
        assert_eq!(read(&mut models, gib(1.2), 2.0), peak, "the dip does not");
    }

    /// Plans a 150 MB site model wanted at `site` metres from showing, at 1 s,
    /// into a 300 MB budget full of 100 MB plant models, each loaded at 0 s
    /// while wanted at its distance from showing, and wanted there still.
    fn plan_a_site_among_plants(plants: [(&'static str, f32); 3], site: f32) -> Admission {
        let mut models = Ledger::new(300 * MB, StreamRules::default());
        let want_plants = |models: &mut Ledger| {
            for (path, distance) in plants {
                models.estimate_exact(path, 100 * MB);
                models.want(path, distance);
            }
        };
        want_plants(&mut models);
        assert_eq!(models.plan(0.0).load.len(), 3);
        for (path, _) in plants {
            models.measured(path, Some(100 * MB));
            confirm(&mut models, path);
        }
        want_plants(&mut models);
        models.estimate_exact("site", 150 * MB);
        models.want("site", site);
        models.plan(1.0)
    }

    #[test]
    fn a_site_about_to_show_displaces_plant_models_not_yet_showing() {
        let plants = [("plant 10", 10.0), ("plant 20", 20.0), ("plant 30", 30.0)];
        let admission = plan_a_site_among_plants(plants, 0.0);
        assert_eq!(
            admission.evict,
            ["plant 30", "plant 20"],
            "the furthest first"
        );
        assert_eq!(admission.load, ["site"]);
    }

    #[test]
    fn a_model_showing_now_is_never_displaced() {
        // The site is well inside its range, but every plant shows already.
        let plants = [("plant -8", -8.0), ("plant -3", -3.0), ("plant 0", 0.0)];
        let admission = plan_a_site_among_plants(plants, -10.0);
        assert!(admission.evict.is_empty(), "{:?}", admission.evict);
        assert!(admission.load.is_empty(), "the site waits");
    }

    #[test]
    fn behind_the_loading_screen_every_admission_keeps_the_headroom_free() {
        let headroom = gib(RULES.headroom_gb);
        let mut models = Ledger::entering(headroom + 200 * MB, StreamRules::default());
        models.estimate_exact("tree", 250 * MB);
        models.pin("tree");
        models.estimate_exact("plant", 100 * MB);
        models.want("plant", 0.0);
        let load = models.plan(0.0).load;
        assert_eq!(load, ["plant"], "the tree would sit in the headroom");
        models.measured("plant", Some(100 * MB));
        confirm(&mut models, "plant");
        assert!(models.settled(), "nor does the loading screen wait for it");

        models.entered();
        assert_eq!(
            models.plan(1.0).load,
            ["tree"],
            "the loading screen is gone"
        );
    }

    #[test]
    fn a_relocation_leaves_the_headroom_free_before_it_lands() {
        let mut models = Ledger::new(gib(1.0), StreamRules::default());
        fake_loaded(&mut models, "old", 450 * MB, 0.0);
        fake_loaded(&mut models, "new", 450 * MB, 1.0);
        assert!(models.plan(2.0).evict.is_empty(), "900 MB fit 1 GiB");

        models.relocating(3.0);
        assert_eq!(
            models.plan(4.0).evict,
            ["old"],
            "down to 1 GiB less the headroom"
        );
        assert!(models.plan(5.0).evict.is_empty(), "450 MB fit 512 MB");

        // After the applied relocation settles, the whole budget is the models' again.
        models.relocated(6.0);
        let lapsed = 9.0;
        assert!(models.plan(lapsed).load.is_empty());
        assert_eq!(models.take_relocation_ended(), Some(RelocationEnd::Settled));
        assert_eq!(models.take_relocation_ended(), None);
        fake_loaded(&mut models, "again", 450 * MB, lapsed + 1.0);
        assert!(
            models.plan(lapsed + 2.0).evict.is_empty(),
            "900 MB fit 1 GiB"
        );
    }

    #[test]
    fn models_keep_leaving_until_the_reading_shows_room_for_the_relocation() {
        let mut models = Ledger::new(gib(4.0), StreamRules::default());
        fake_loaded(&mut models, "a", 100 * MB, 0.0);
        fake_loaded(&mut models, "b", 100 * MB, 1.0);
        fake_loaded(&mut models, "keep", 100 * MB, 2.0);
        assert!(models.relocation_room(), "no reading, no wait");
        models.note_usage(gib(5.5), gib(6.0));
        assert!(!models.relocation_room());

        models.relocating(3.0);
        assert_eq!(
            models.plan(4.0).evict,
            ["a"],
            "within the budget, still short"
        );
        assert_eq!(models.plan(5.0).evict, ["b"]);
        models.note_usage(gib(5.3), gib(6.0));
        assert!(models.relocation_room());
        assert!(
            models.plan(6.0).evict.is_empty(),
            "room shows during the hold"
        );
        assert_eq!(models.resident_bytes(), 100 * MB, "eligible resident stays");
    }

    #[test]
    fn no_model_is_admitted_between_a_relocation_starting_and_settling() {
        let mut models = Ledger::new(gib(1.0), StreamRules::default());
        models.relocating(10.0);
        models.estimate_exact("plant", 100 * MB);
        models.want("plant", 0.0);
        assert!(
            models.plan(11.0).load.is_empty(),
            "held while it is pending"
        );
        // Real time may run far ahead of any clock the relocation waits on.
        for now in [40.0, 70.0, 100.0, 130.0] {
            models.want("plant", 0.0);
            assert!(models.plan(now).load.is_empty(), "still pending at {now}");
            assert_eq!(models.take_relocation_ended(), None);
        }
        models.relocated(131.0);
        models.want("plant", 0.0);
        assert!(
            models.plan(133.9).load.is_empty(),
            "held while the base lands"
        );
        models.want("plant", 0.0);
        assert_eq!(models.plan(134.0).load, ["plant"], "settled");
        assert_eq!(models.take_relocation_ended(), Some(RelocationEnd::Settled));
    }

    #[test]
    fn still_relocating_restarts_the_orphan_watchdog_and_does_nothing_outside_a_hold() {
        let mut idle = Ledger::new(1 << 30, StreamRules::default());
        idle.still_relocating(5.0);
        assert!(!idle.is_relocating(), "no hold to restart");
        let mut models = Ledger::new(1 << 30, StreamRules::default());
        models.relocating(0.0);
        for t in 1..=400 {
            let _ = models.plan(t as f32);
        }
        models.still_relocating(400.0);
        for t in 401..1000 {
            let _ = models.plan(t as f32);
        }
        assert!(
            models.is_relocating(),
            "599 s of frames since it was last said pending"
        );
        let _ = models.plan(1000.0);
        assert!(
            !models.is_relocating(),
            "released 600 s of frames after it was last said pending"
        );
    }

    #[test]
    fn a_stall_of_any_length_ages_the_orphan_watchdog_by_one_frame_cap() {
        let mut models = Ledger::new(1 << 30, StreamRules::default());
        models.relocating(0.0);
        let _ = models.plan(1.0e6);
        assert!(
            models.is_relocating(),
            "one stalled frame counts one second"
        );
        for t in 1..599 {
            let _ = models.plan(1.0e6 + t as f32);
        }
        assert!(models.is_relocating(), "599 s counted so far");
        let _ = models.plan(1.0e6 + 599.0);
        assert!(!models.is_relocating(), "600 s of frames, stall included");
    }

    #[test]
    fn an_orphaned_relocation_releases_the_hold_and_reports_the_bug_once() {
        let mut models = Ledger::new(gib(1.0), StreamRules::default());
        models.relocating(10.0);
        models.estimate_exact("plant", 100 * MB);
        for t in 11..610 {
            models.want("plant", 0.0);
            assert!(models.plan(t as f32).load.is_empty());
        }
        assert_eq!(models.take_relocation_ended(), None);
        models.want("plant", 0.0);
        assert_eq!(models.plan(610.0).load, ["plant"]);
        assert_eq!(
            models.take_relocation_ended(),
            Some(RelocationEnd::Orphaned)
        );
        models.plan(611.0);
        assert_eq!(models.take_relocation_ended(), None);
    }

    #[test]
    fn a_second_relocation_keeps_holding_or_restarts_the_hold_during_settling() {
        let mut models = Ledger::new(gib(1.0), StreamRules::default());
        models.relocating(0.0);
        models.relocating(590.0);
        models.want("plant", 0.0);
        assert!(models.plan(600.0).load.is_empty(), "still pending");
        models.relocated(601.0);
        models.relocating(603.0);
        models.want("plant", 0.0);
        assert!(models.plan(604.0).load.is_empty(), "pending again");
        models.want("plant", 0.0);
        assert!(models.plan(723.0).load.is_empty(), "still pending");
        models.relocated(724.0);
        models.want("plant", 0.0);
        assert!(models.plan(726.9).load.is_empty());
        models.want("plant", 0.0);
        assert_eq!(models.plan(727.0).load, ["plant"]);
    }

    #[test]
    fn an_unannounced_relocation_holds_admissions_only_for_the_settle() {
        let mut models = Ledger::new(gib(1.0), StreamRules::default());
        models.relocated(10.0);
        models.want("plant", 0.0);
        assert!(models.plan(12.9).load.is_empty());
        models.want("plant", 0.0);
        assert_eq!(models.plan(13.0).load, ["plant"]);
    }

    #[test]
    fn the_relocation_hold_never_evicts_a_wanted_resident() {
        let mut models = Ledger::new(gib(1.0), StreamRules::default());
        fake_loaded(&mut models, "wanted", 700 * MB, 0.0);
        fake_loaded(&mut models, "idle", 100 * MB, 1.0);
        models.relocating(2.0);
        models.note_usage(gib(5.8), gib(6.0));
        models.want("wanted", 30.0);
        assert_eq!(models.plan(3.0).evict, ["idle"]);
        models.want("wanted", 30.0);
        assert!(models.plan(4.0).evict.is_empty());
        assert_eq!(models.resident_bytes(), 700 * MB);
    }

    #[test]
    fn a_model_larger_than_the_reserved_budget_can_load_once_after_settling() {
        let mut models = Ledger::new(gib(1.0), StreamRules::default());
        models.estimate_exact("large", 700 * MB);
        models.relocating(0.0);
        for now in [1.0, 2.0, 3.0] {
            models.want("large", 0.0);
            assert_eq!(models.plan(now), Admission::default());
        }
        models.relocated(4.0);
        models.want("large", 0.0);
        assert_eq!(models.plan(6.9), Admission::default());
        models.want("large", 0.0);
        assert_eq!(models.plan(7.0).load, ["large"]);
        models.measured("large", Some(700 * MB));
        confirm(&mut models, "large");
        // No longer wanted: if the reduced reserve survived the settle, this
        // would be evicted and have to be reloaded on the next want.
        assert_eq!(models.plan(8.0), Admission::default());
        models.want("large", 0.0);
        assert_eq!(models.plan(9.0), Admission::default());
        assert_eq!(models.resident_bytes(), 700 * MB);
    }

    #[test]
    fn relocation_room_handles_over_budget_and_extreme_readings() {
        let mut models = Ledger::new(gib(1.0), StreamRules::default());
        models.note_usage(u64::MAX, u64::MAX);
        assert!(!models.relocation_room());
        models.note_usage(gib(6.0), gib(5.0));
        assert!(!models.relocation_room());
        models.note_usage(0, gib(0.5));
        assert!(!models.relocation_room());
        models.note_usage(0, gib(RULES.relocation_free_gb));
        assert!(models.relocation_room());
    }

    #[test]
    fn behind_the_loading_screen_a_prefill_leaves_the_headroom_once() {
        let mut models =
            Ledger::entering(gib(RULES.headroom_gb) + 100 * MB, StreamRules::default());
        models.estimate_exact("site", 100 * MB);
        assert_eq!(models.next_prefill(&["site"]), Some("site"));
        models.prefill("site");
        assert_eq!(models.plan(0.0).load, ["site"]);
    }

    #[test]
    fn a_shrunk_budget_evicts_models_not_shown_least_recently_used_first() {
        let mut models = Ledger::new(400 * MB, StreamRules::default());
        fake_loaded(&mut models, "old", 100 * MB, 0.0);
        fake_loaded(&mut models, "newer", 100 * MB, 10.0);
        fake_loaded(&mut models, "shown", 100 * MB, 0.0);
        fake_loaded(&mut models, "pinned", 100 * MB, 0.0);
        models.pin("pinned");
        models.set_budget(250 * MB); // another program took VRAM at t = 20 s
        models.want("shown", 5.0);
        assert_eq!(models.plan(20.0).evict, ["old"]); // one per reading, ignores RULES.keep_seconds
        models.want("shown", 5.0);
        assert_eq!(models.plan(21.0).evict, ["newer"]); // now 200 MB <= 250 MB
        models.want("shown", 5.0);
        assert!(models.plan(22.0).evict.is_empty());
    }

    #[test]
    fn wanted_models_load_nearest_first_within_the_budget() {
        let mut models = Ledger::new(300 * MB, StreamRules::default());
        for (path, bytes) in [("a", 200 * MB), ("b", 200 * MB), ("c", 50 * MB)] {
            models.estimate_exact(path, bytes);
        }
        models.want("a", 30.0);
        models.want("b", 10.0);
        models.want("c", 20.0);
        assert_eq!(models.plan(0.0).load, ["b", "c"]); // a waits
    }

    #[test]
    fn pinned_models_load_first_but_only_within_the_budget() {
        let mut models = Ledger::new(750 * MB, StreamRules::default());
        models.estimate_exact("tree", 700 * MB);
        models.estimate_exact("site", 100 * MB);
        models.pin("tree");
        models.want("site", 5.0);
        assert_eq!(models.plan(0.0).load, ["tree"]); // the site waits for room

        let mut small = Ledger::new(300 * MB, StreamRules::default()); // a card too small for the pin
        small.estimate_exact("tree", 700 * MB);
        small.estimate_exact("site", 100 * MB);
        small.pin("tree");
        small.want("site", 5.0);
        assert_eq!(small.plan(0.0).load, ["site"]); // the tree waits (warn once)
    }

    #[test]
    fn a_model_shown_within_two_minutes_never_leaves() {
        let mut models = Ledger::new(300 * MB, StreamRules::default());
        fake_loaded(&mut models, "a", 250 * MB, 0.0);
        models.want("a", 0.0);
        models.plan(100.0); // still shown at t = 100 s
        models.estimate_exact("b", 100 * MB);
        models.want("b", 10.0); // b needs a's room at t = 150 s
        let admission = models.plan(150.0);
        assert!(admission.evict.is_empty() && admission.load.is_empty());
    }

    #[test]
    fn the_least_recently_used_model_leaves_first_once_idle_for_two_minutes() {
        let mut models = Ledger::new(300 * MB, StreamRules::default());
        fake_loaded(&mut models, "old", 100 * MB, 0.0);
        fake_loaded(&mut models, "newer", 100 * MB, 10.0);
        fake_loaded(&mut models, "pinned", 100 * MB, 0.0);
        models.pin("pinned");
        models.estimate_exact("b", 100 * MB);
        models.want("b", 10.0);
        let admission = models.plan(200.0);
        assert_eq!((admission.evict, admission.load), (vec!["old"], vec!["b"]));
    }

    #[test]
    fn nothing_leaves_unless_the_new_model_then_fits() {
        let mut models = Ledger::new(300 * MB, StreamRules::default());
        fake_loaded(&mut models, "idle", 100 * MB, 0.0);
        models.estimate_exact("huge", 400 * MB);
        models.want("huge", 1.0);
        let admission = models.plan(500.0);
        assert!(admission.evict.is_empty() && admission.load.is_empty());
    }

    #[test]
    fn an_evicted_model_comes_back_when_wanted_again() {
        let mut models = Ledger::new(300 * MB, StreamRules::default());
        fake_loaded(&mut models, "a", 100 * MB, 0.0);
        models.estimate_exact("b", 300 * MB);
        models.want("b", 1.0);
        let admission = models.plan(200.0); // b needs all the room: idle a leaves
        assert_eq!((admission.evict, admission.load), (vec!["a"], vec!["b"]));
        models.measured("b", Some(300 * MB));
        confirm(&mut models, "b");

        models.set_budget(0); // another program takes the VRAM: b leaves too
        assert_eq!(models.plan(400.0).evict, ["b"]);
        models.set_budget(300 * MB);
        assert_eq!(models.used(), 0);

        models.want("a", 1.0);
        assert_eq!(models.plan(401.0).load, ["a"]);
        assert_eq!(models.used(), 100 * MB); // the size measured on its first load
    }

    #[test]
    fn prefill_takes_the_next_file_that_fits_only_while_nothing_waits() {
        let headroom = gib(RULES.headroom_gb);
        let mut models = Ledger::new(headroom + 300 * MB, StreamRules::default());
        fake_loaded(&mut models, "held", 100 * MB, 0.0); // 200 MB are free beyond the headroom
        models.estimate_exact("big", headroom + 250 * MB);
        models.estimate_exact("small", 50 * MB);
        models.estimate_exact("tiny", 10 * MB);
        let order = ["held", "big", "small", "tiny"];
        assert_eq!(models.next_prefill(&order), Some("small")); // held is on, big does not fit

        models.want("big", 1.0); // a wanted model waits for room
        assert!(models.plan(1.0).load.is_empty());
        assert_eq!(models.next_prefill(&order), None);

        models.plan(2.0); // nobody wants it any more
        assert_eq!(models.next_prefill(&order), Some("small"));

        models.prefill("small"); // planned in but not yet measured
        assert_eq!(models.plan(3.0).load, ["small"]);
        assert_eq!(models.next_prefill(&order), None);
        models.measured("small", Some(50 * MB));
        assert_eq!(models.next_prefill(&order), Some("tiny"));
    }

    #[test]
    fn prefill_stops_short_of_the_budget_so_a_dip_in_it_evicts_nothing() {
        let headroom = gib(RULES.headroom_gb);
        let files = ["a", "b", "c"];
        let mut models = Ledger::new(headroom + 200 * MB, StreamRules::default());
        for path in files {
            models.estimate_exact(path, 100 * MB);
        }
        // What prefill_models and admit_models do, one model per round.
        while let Some(path) = models.next_prefill(&files) {
            models.prefill(path);
            assert_eq!(models.plan(0.0).load, [path]);
            models.measured(path, Some(100 * MB));
            confirm(&mut models, path);
        }
        assert_eq!(models.used(), 200 * MB, "c would sit in the headroom");

        // A dip in the budget just under the headroom (0.4 GB measured on a 2060).
        models.set_budget(models.budget() - (headroom - MB));
        let admission = models.plan(1.0);
        assert!(admission.evict.is_empty() && admission.load.is_empty());

        models.set_budget(models.budget() - 2 * MB); // a dip past the headroom
        assert_eq!(models.plan(2.0).evict.len(), 1);
    }

    #[test]
    fn a_real_want_evicts_a_prefilled_model_that_was_never_shown() {
        let headroom = gib(RULES.headroom_gb);
        let mut models = Ledger::new(headroom + 250 * MB, StreamRules::default());
        models.estimate_exact("prefilled", 200 * MB);
        models.prefill("prefilled");
        assert_eq!(models.plan(1.0).load, ["prefilled"]);
        models.measured("prefilled", Some(200 * MB));
        confirm(&mut models, "prefilled");

        // Well inside RULES.keep_seconds, and it needs more than the free room.
        models.estimate_exact("shown", headroom + 100 * MB);
        models.want("shown", 1.0);
        let admission = models.plan(10.0);
        assert_eq!(
            (admission.evict, admission.load),
            (vec!["prefilled"], vec!["shown"])
        );
    }

    #[test]
    fn a_wanted_pin_drops_idle_models_for_room_but_an_unwanted_one_waits() {
        let headroom = gib(RULES.headroom_gb);
        let mut models = Ledger::new(headroom + 250 * MB, StreamRules::default());
        models.estimate_exact("prefilled", 200 * MB);
        models.prefill("prefilled");
        assert_eq!(models.plan(1.0).load, ["prefilled"]);
        models.measured("prefilled", Some(200 * MB));
        confirm(&mut models, "prefilled");
        // It does not fit beside the never-shown prefill.
        models.estimate_exact("tree", headroom + 100 * MB);
        models.pin("tree");

        // Startup admission: nobody is near, and a pin loads only into free room.
        let admission = models.plan(10.0);
        assert!(admission.evict.is_empty() && admission.load.is_empty());

        models.want("tree", 3.0);
        let admission = models.plan(11.0);
        assert_eq!(
            (admission.evict, admission.load),
            (vec!["prefilled"], vec!["tree"])
        );
    }

    #[test]
    fn a_wanted_pin_never_drops_another_pin() {
        let mut models = Ledger::new(300 * MB, StreamRules::default());
        fake_loaded(&mut models, "other", 200 * MB, 0.0);
        models.pin("other");
        models.estimate_exact("tree", 200 * MB);
        models.pin("tree");
        models.want("tree", 1.0);
        // "other" has been idle far longer than RULES.keep_seconds, but it is pinned.
        let admission = models.plan(1_000.0);
        assert!(admission.evict.is_empty() && admission.load.is_empty());
    }

    #[test]
    fn over_budget_a_never_shown_prefilled_model_leaves_before_one_shown_60_seconds_ago() {
        let mut models = Ledger::new(gib(RULES.headroom_gb) + 300 * MB, StreamRules::default());
        fake_loaded(&mut models, "shown", 100 * MB, 40.0);
        models.estimate_exact("prefilled", 100 * MB);
        models.prefill("prefilled");
        assert_eq!(models.plan(50.0).load, ["prefilled"]);
        models.measured("prefilled", Some(100 * MB));
        confirm(&mut models, "prefilled");

        models.set_budget(150 * MB); // another program took VRAM at t = 100 s
        assert_eq!(models.plan(100.0).evict, ["prefilled"]);
    }

    #[test]
    fn a_prefill_that_would_sit_in_the_headroom_at_admission_is_not_admitted() {
        let headroom = gib(RULES.headroom_gb);
        let mut models = Ledger::new(headroom + 200 * MB, StreamRules::default());
        models.estimate_exact("a", 100 * MB);
        assert_eq!(models.next_prefill(&["a"]), Some("a"));
        models.prefill("a");

        models.set_budget(headroom + 50 * MB); // the budget fell before the plan
        assert!(models.plan(1.0).load.is_empty());
        assert_eq!(models.used(), 0);
        assert_eq!(models.next_prefill(&["a"]), None);
    }

    #[test]
    fn a_model_measured_at_zero_bytes_is_not_prefilled_again() {
        // What a failed load leaves once the over-budget step has evicted it.
        let mut models = Ledger::new(gib(RULES.headroom_gb) + 300 * MB, StreamRules::default());
        models.measured("failed", Some(0));
        models.estimate_exact("ok", 10 * MB);
        assert_eq!(models.next_prefill(&["failed", "ok"]), Some("ok"));
        assert_eq!(models.next_prefill(&["failed"]), None);
    }

    #[test]
    fn a_pinned_model_that_does_not_fit_never_stops_the_prefill() {
        let headroom = gib(RULES.headroom_gb);
        let mut models = Ledger::new(headroom + 300 * MB, StreamRules::default());
        models.estimate_exact("tree", 2 * headroom);
        models.estimate_exact("site", 100 * MB);
        models.pin("tree");
        models.want("tree", 1.0); // pinned, wanted and too big
        assert!(models.plan(0.0).load.is_empty());
        assert_eq!(models.next_prefill(&["tree", "site"]), Some("site"));
    }

    #[test]
    fn a_pinned_model_that_does_not_fit_warns_once() {
        let mut models = Ledger::new(300 * MB, StreamRules::default());
        models.estimate_exact("tree", 700 * MB);
        models.pin("tree");
        models.plan(0.0);
        models.plan(1.0);
        let waits = models
            .take_notes()
            .into_iter()
            .filter(|note| matches!(note, Note::PinnedWaits { .. }))
            .count();
        assert_eq!(waits, 1);
    }

    #[test]
    fn the_nearest_ask_wins_when_several_callers_want_a_model() {
        let mut models = Ledger::new(100 * MB, StreamRules::default());
        models.estimate_exact("a", 100 * MB);
        models.estimate_exact("b", 100 * MB);
        models.want("a", 30.0);
        models.want("b", 20.0);
        models.want("a", 10.0);
        assert_eq!(models.plan(0.0).load, ["a"]);
    }

    #[test]
    fn a_shrunk_budget_loads_nothing_that_plan() {
        let mut models = Ledger::new(200 * MB, StreamRules::default());
        fake_loaded(&mut models, "a", 100 * MB, 0.0);
        fake_loaded(&mut models, "b", 100 * MB, 0.0);
        models.set_budget(150 * MB);
        models.estimate_exact("c", 10 * MB);
        models.want("b", 5.0);
        models.want("c", 1.0);
        let admission = models.plan(1.0);
        assert_eq!((admission.evict, admission.load), (vec!["a"], vec![]));
        models.want("b", 5.0);
        models.want("c", 1.0);
        assert_eq!(models.plan(2.0).load, ["c"]); // 100 MB used, 50 MB free
    }

    #[test]
    fn a_model_still_uploading_does_not_trigger_the_over_budget_step() {
        let mut models = Ledger::new(300 * MB, StreamRules::default());
        fake_loaded(&mut models, "a", 100 * MB, 0.0);
        models.estimate_exact("b", 200 * MB);
        models.want("b", 1.0);
        assert_eq!(models.plan(1.0).load, ["b"]); // planned, not yet measured

        // The driver's usage already holds b, which `live_model_budget` then
        // counts as "other": the budget reads 250 MB while 300 MB are in use.
        models.set_budget(250 * MB);
        models.want("b", 1.0);
        let admission = models.plan(2.0);
        assert!(admission.evict.is_empty() && admission.load.is_empty());

        // Measured, b may still be uploading: it does not count yet either.
        models.measured("b", Some(200 * MB));
        models.want("b", 1.0);
        assert!(models.plan(3.0).evict.is_empty());

        // Once the render world confirms b, 300 MB on the GPU exceed the budget.
        confirm(&mut models, "b");
        models.want("b", 1.0);
        assert_eq!(models.plan(4.0).evict, ["a"]);
    }

    #[test]
    fn uploads_in_flight_keep_their_room_from_idle_admission() {
        let mut models = Ledger::new(400 * MB, StreamRules::default());
        fake_loaded(&mut models, "a", 100 * MB, 0.0); // idle by t = 200 s
        fake_loaded(&mut models, "b", 100 * MB, 190.0);
        models.estimate_exact("c", 200 * MB);
        models.want("c", 1.0);
        assert_eq!(models.plan(191.0).load, ["c"]); // uploading, not yet measured

        // The driver's usage holds c, so the budget reads 250 MB while the
        // loaded models are 200 MB: not over it, but 400 MB are in use.
        models.set_budget(250 * MB);
        models.estimate_exact("d", 100 * MB);
        models.want("d", 1.0);
        // Dropping idle a leaves 300 MB in use, still past 250 MB: d must wait.
        let admission = models.plan(200.0);
        assert!(admission.evict.is_empty() && admission.load.is_empty());
    }

    #[test]
    fn a_pinned_model_leaves_when_nothing_else_can() {
        let mut models = Ledger::new(100 * MB, StreamRules::default());
        fake_loaded(&mut models, "tree", 100 * MB, 0.0);
        models.pin("tree");
        models.set_budget(50 * MB);
        assert_eq!(models.plan(1.0).evict, ["tree"]);
        assert!(models.plan(2.0).load.is_empty()); // it no longer fits, so it waits
    }

    #[test]
    fn an_estimate_scales_the_file_and_gives_way_to_the_measured_size() {
        let mut models = Ledger::new(1000 * MB, StreamRules::default());
        models.estimate("a", 100 * MB);
        let estimated = (100.0 * MB as f32 * RULES.bytes_per_file_byte) as u64;
        models.want("a", 1.0);
        models.plan(0.0);
        assert_eq!((models.used(), models.resident_bytes()), (estimated, 0)); // still loading

        models.measured("a", Some(90 * MB));
        assert_eq!((models.used(), models.resident_bytes()), (90 * MB, 0)); // uploading
        confirm(&mut models, "a");
        assert_eq!((models.used(), models.resident_bytes()), (90 * MB, 90 * MB));
        models.estimate("a", 500 * MB); // a later estimate must not undo the measure
        assert_eq!(models.used(), 90 * MB);
    }

    #[test]
    fn a_load_that_ends_unmeasured_keeps_its_estimate() {
        let mut models = Ledger::new(1000 * MB, StreamRules::default());
        models.estimate_exact("a", 100 * MB);
        models.want("a", 1.0);
        models.plan(0.0);
        models.measured("a", None);
        confirm(&mut models, "a");
        assert_eq!(
            (models.used(), models.resident_bytes()),
            (100 * MB, 100 * MB)
        );
    }

    #[test]
    fn models_near_the_anchor_prefill_before_the_fill_order_nearest_first() {
        let mut models = Ledger::new(gib(RULES.headroom_gb) + 500 * MB, StreamRules::default());
        for path in ["a", "b", "c", "d"] {
            models.estimate_exact(path, 100 * MB);
        }
        let order = ["a", "b", "c", "d"];
        models.near("c", 300.0);
        models.near("b", 100.0);
        models.near("d", RULES.prefill_lead + 1.0); // too far to tell
        assert_eq!(models.next_prefill(&order), Some("b"));
        models.near("b", f32::INFINITY); // the anchor went away from it
        assert_eq!(models.next_prefill(&order), Some("c"));
        models.near("c", f32::INFINITY);
        assert_eq!(
            models.next_prefill(&order),
            Some("a"),
            "then the fill order"
        );
    }

    #[test]
    fn a_near_model_that_does_not_fit_beside_the_headroom_is_skipped() {
        let mut models = Ledger::new(gib(RULES.headroom_gb) + 150 * MB, StreamRules::default());
        models.estimate_exact("big", 200 * MB);
        models.estimate_exact("small", 100 * MB);
        models.near("big", 10.0);
        models.near("small", 200.0);
        assert_eq!(models.next_prefill(&["big", "small"]), Some("small"));
    }

    #[test]
    fn under_a_shrinking_budget_a_near_prefill_leaves_before_a_model_that_showed() {
        let mut models = Ledger::new(gib(RULES.headroom_gb) + 300 * MB, StreamRules::default());
        fake_loaded(&mut models, "shown", 100 * MB, 10.0);
        models.estimate_exact("ahead", 100 * MB);
        models.near("ahead", 50.0);
        assert_eq!(models.next_prefill(&["ahead"]), Some("ahead"));
        models.prefill("ahead");
        assert_eq!(models.plan(11.0).load, ["ahead"]);
        models.measured("ahead", Some(100 * MB));
        confirm(&mut models, "ahead");
        models.set_budget(150 * MB);
        assert_eq!(
            models.plan(12.0).evict,
            ["ahead"],
            "never shown, first to leave"
        );
        assert!(
            models.plan(13.0).evict.is_empty(),
            "the model that showed stays"
        );
    }
}
