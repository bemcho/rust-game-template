//! The driver's VRAM reading and the budgets it gives.

/// The driver's device-local heap budget for this process and this process's
/// usage of it, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VramReading {
    pub budget: u64,
    pub usage: u64,
    /// The heap's size: the card's VRAM.
    pub card: u64,
}

/// Metal's performance guidance for the selected device, in bytes. This is
/// separate from a dedicated VRAM heap and its live driver budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetalWorkingSet {
    /// Metal's recommended maximum size of the application's resources and heaps.
    pub recommended: u64,
    /// Bytes allocated by the current Metal device.
    pub allocated: u64,
    /// The CPU and GPU share physical memory.
    pub unified: bool,
}

impl MetalWorkingSet {
    /// Space below the recommendation. Available system RAM may be lower.
    pub fn remaining(self) -> u64 {
        self.recommended.saturating_sub(self.allocated)
    }
}

/// GiB as bytes; negative sizes are none.
pub(crate) fn gib(gb: f32) -> u64 {
    (gb.max(0.0) * (1u64 << 30) as f32) as u64
}

/// Bytes as GiB, for the log.
pub(crate) fn gb(bytes: u64) -> f64 {
    bytes as f64 / (1u64 << 30) as f64
}

/// The models' budget from a live driver reading: what the driver (or the
/// player's `cap`) leaves once the rest of the game is counted, less
/// `margin_gb`. `StreamedModels::apply_reading` measures the rest of the game.
pub fn live_budget(
    reading: VramReading,
    rest_of_game: u64,
    cap: Option<u64>,
    margin_gb: f32,
) -> u64 {
    let ceiling = cap.map_or(reading.budget, |cap| cap.min(reading.budget));
    ceiling
        .saturating_sub(rest_of_game)
        .saturating_sub(gib(margin_gb))
}

/// The models' budget where the driver reports no VRAM: the card less what the
/// rest of the game (and the desktop) holds and the margin.
pub fn fallback_budget(card_gb: f32, rest_gb: f32, margin_gb: f32) -> u64 {
    gib(card_gb - (rest_gb + margin_gb))
}

/// Seconds between two readings of the driver's budget.
pub(crate) const READ_EVERY: f32 = 1.0;

/// Seconds between two readings while an extra reserve is held: a second's wait
/// could let more be allocated than the reserve covers (at 60 FPS, six shadow
/// map faces refreshed in turn all come round in 0.84 s). A faster burst still
/// can; the out-of-memory recovery (`recover_from_out_of_memory`) is the net
/// under that.
pub(crate) const READ_EVERY_RESERVED: f32 = 0.25;

/// Whether the driver is read now: `last` is when it was read (`None`
/// before the first reading), and a held reserve shortens the wait at once,
/// so a reading just before one was taken is not followed by a second's
/// silence.
pub(crate) fn reading_due(now: f32, last: Option<f32>, reserved: bool) -> bool {
    let every = if reserved {
        READ_EVERY_RESERVED
    } else {
        READ_EVERY
    };
    last.is_none_or(|last| now - last >= every)
}

/// The budget and usage of the largest device-local heap. `heaps` holds each
/// heap's (device-local, size); `budgets` and `usages` are in the same order.
/// `None` without a device-local heap, or when its budget is 0 (the driver
/// does not report one).
// Only the Vulkan arm of `read_vram` asks; the tests do everywhere.
#[cfg_attr(
    not(any(
        windows,
        target_os = "linux",
        target_os = "android",
        target_os = "freebsd"
    )),
    allow(dead_code)
)]
pub(crate) fn heap_reading(
    heaps: &[(bool, u64)],
    budgets: &[u64],
    usages: &[u64],
) -> Option<VramReading> {
    let (heap, &(_, card)) = heaps
        .iter()
        .enumerate()
        .filter(|(_, (device_local, _))| *device_local)
        .max_by_key(|(_, (_, size))| *size)?;
    let budget = *budgets.get(heap)?;
    let usage = *usages.get(heap)?;
    (budget > 0).then_some(VramReading {
        budget,
        usage,
        card,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metal_headroom_uses_the_working_set_and_saturates() {
        let mut reading = MetalWorkingSet {
            recommended: 16 << 30,
            allocated: 2 << 30,
            unified: true,
        };
        assert_eq!(reading.remaining(), 14 << 30);
        reading.allocated = reading.recommended;
        assert_eq!(reading.remaining(), 0);
        reading.allocated += 1;
        assert_eq!(reading.remaining(), 0);
    }

    #[test]
    fn a_held_reserve_shortens_the_wait_at_once() {
        // Taking a reserve 0.9 s after a reading reads on the next frame,
        // not 0.1 s later: the wait is measured from the last reading.
        assert!(!reading_due(0.9, Some(0.0), false));
        assert!(reading_due(0.9, Some(0.0), true));
        // Letting it go gives the 1 s wait back, and a fresh reading is not due.
        assert!(!reading_due(10.2, Some(10.0), true));
        assert!(reading_due(10.3, Some(10.0), true));
        assert!(!reading_due(10.3, Some(10.0), false));
        assert!(reading_due(11.0, Some(10.0), false));
        // The first reading comes at once.
        assert!(reading_due(0.0, None, false));
    }

    /// GiB as bytes, independent of the production conversion.
    fn gib(gb: f32) -> u64 {
        (gb * (1u64 << 30) as f32) as u64
    }

    #[test]
    fn the_largest_device_local_heap_is_read() {
        // A 4 GB card: host RAM, the VRAM heap and the small BAR window.
        let heaps = [(false, gib(16.0)), (true, gib(4.0)), (true, gib(0.25))];
        let usages = [gib(1.0), gib(3.0), gib(0.1)];
        assert_eq!(
            heap_reading(&heaps, &[gib(15.0), gib(3.9), gib(0.2)], &usages),
            Some(VramReading {
                budget: gib(3.9),
                usage: gib(3.0),
                card: gib(4.0),
            })
        );
        assert_eq!(
            heap_reading(&heaps, &[gib(15.0), 0, gib(0.2)], &usages),
            None,
            "no budget from the driver"
        );
        assert_eq!(
            heap_reading(&[(false, gib(16.0))], &[gib(15.0)], &[gib(1.0)]),
            None,
            "no device-local heap"
        );
    }

    #[test]
    fn the_fallback_budget_is_the_card_less_the_rest_and_the_margin() {
        assert_eq!(
            fallback_budget(2.4 + 0.6 + 0.5 + 2.0, 2.4 + 0.6, 0.5),
            gib(2.0)
        );
        assert_eq!(fallback_budget(1.0, 3.0, 0.5), 0);
    }
}
