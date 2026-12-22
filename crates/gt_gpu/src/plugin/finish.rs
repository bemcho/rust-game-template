//! The wait for pipeline builds that the end of the app leaves behind.

use std::sync::{Arc, RwLock, mpsc};
use std::time::{Duration, Instant};

use bevy::log::{info, warn};
use bevy::tasks::{AsyncComputeTaskPool, TaskPool};

/// The limit passed before every thread of the pool was idle.
#[derive(Debug, PartialEq, Eq)]
struct StillBusy {
    threads: usize,
}

/// Waits until no pipeline is being built any more, `limit` at most, and logs how long that took.
/// Call it in `main` after `App::run` has returned, whatever it returned.
///
/// Dropping the app cancels the builds that have not begun. One that is inside the graphics
/// driver goes on, on a pool that Bevy never joins. If the process ends first, the driver can
/// crash in that thread (seen with NVIDIA 620.73.04).
pub fn finish_pipeline_builds(limit: Duration) {
    // Without threads Bevy builds each pipeline on the spot.
    if cfg!(target_arch = "wasm32") {
        return;
    }
    let Some(pool) = AsyncComputeTaskPool::try_get() else {
        return;
    };
    match wait_until_idle(pool, limit) {
        Ok(waited) => info!(
            "Pipeline builds finished {} ms after the app",
            waited.as_millis()
        ),
        Err(StillBusy { threads }) => warn!(
            "Pipeline builds not finished {} ms after the app, threads still busy: {threads}",
            limit.as_millis()
        ),
    }
}

/// Gives the pool one task for each thread. Each task reports and then holds its thread, so when
/// all have reported, no older task is running.
fn wait_until_idle(pool: &TaskPool, limit: Duration) -> Result<Duration, StillBusy> {
    let start = Instant::now();
    let gate = Arc::new(RwLock::new(()));
    let _closed = gate.write();
    let (reached, arrivals) = mpsc::channel();
    let threads = pool.thread_num();
    for _ in 0..threads {
        let (reached, gate) = (reached.clone(), Arc::clone(&gate));
        pool.spawn(async move {
            // After the limit nobody listens any more.
            if reached.send(()).is_ok() {
                drop(gate.read());
            }
        })
        .detach();
    }
    for busy in (1..=threads).rev() {
        arrivals
            .recv_timeout(limit.saturating_sub(start.elapsed()))
            .map_err(|_| StillBusy { threads: busy })?;
    }
    Ok(start.elapsed())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;

    use bevy::tasks::TaskPoolBuilder;

    use super::*;

    const LONG: Duration = Duration::from_secs(10);
    const SHORT: Duration = Duration::from_millis(50);
    const TIME_FOR_AN_IDLE_THREAD: Duration = Duration::from_millis(500);

    fn pool(threads: usize) -> TaskPool {
        TaskPoolBuilder::new().num_threads(threads).build()
    }

    /// Keeps one thread of the pool busy until the returned sender is dropped or used.
    fn occupy(pool: &TaskPool) -> mpsc::Sender<()> {
        let (begun, has_begun) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        pool.spawn(async move {
            begun.send(()).unwrap();
            let _ = released.recv();
        })
        .detach();
        has_begun.recv().unwrap();
        release
    }

    #[test]
    fn an_idle_pool_is_not_waited_for_until_the_limit() {
        assert!(wait_until_idle(&pool(4), LONG).unwrap() < LONG);
    }

    #[test]
    fn a_task_that_is_running_is_waited_for() {
        let pool = pool(2);
        let release = occupy(&pool);
        let released = Arc::new(AtomicBool::new(false));
        let mark = Arc::clone(&released);
        let helper = thread::spawn(move || {
            thread::sleep(SHORT);
            mark.store(true, Ordering::SeqCst);
            drop(release);
        });

        wait_until_idle(&pool, LONG).unwrap();

        assert!(released.load(Ordering::SeqCst));
        helper.join().unwrap();
    }

    #[test]
    fn a_task_queued_behind_a_busy_one_is_waited_for() {
        let pool = pool(1);
        let release = occupy(&pool);
        let done = Arc::new(AtomicBool::new(false));
        let mark = Arc::clone(&done);
        pool.spawn(async move { mark.store(true, Ordering::SeqCst) })
            .detach();
        drop(release);

        wait_until_idle(&pool, LONG).unwrap();

        assert!(done.load(Ordering::SeqCst));
    }

    #[test]
    fn the_limit_ends_the_wait_and_counts_the_busy_threads() {
        let pool = pool(3);
        let releases = [(); 2].map(|()| occupy(&pool));

        assert_eq!(
            wait_until_idle(&pool, TIME_FOR_AN_IDLE_THREAD),
            Err(StillBusy { threads: 2 })
        );
        drop(releases);
    }

    #[test]
    fn the_pool_works_on_after_a_wait() {
        let pool = pool(2);
        wait_until_idle(&pool, LONG).unwrap();
        drop(occupy(&pool));
        wait_until_idle(&pool, LONG).unwrap();
    }
}
