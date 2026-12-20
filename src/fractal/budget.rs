//! Process-wide accounting for CPU sample fields and GPU readbacks.
//! Permits follow the samples, including while held by the live colour worker.
use std::sync::{
    Condvar, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

pub const SAMPLE_BYTES: usize = 1536 << 20;
pub const STRIP_BYTES: usize = 64 << 20;
static POOL: Pool = Pool::new(SAMPLE_BYTES);

pub fn sample_usage() -> usize {
    SAMPLE_BYTES - *POOL.available.lock().unwrap()
}
struct Pool {
    available: Mutex<usize>,
    released: Condvar,
    capacity: usize,
}

impl Pool {
    const fn new(capacity: usize) -> Self {
        Self {
            available: Mutex::new(capacity),
            released: Condvar::new(),
            capacity,
        }
    }

    fn acquire(&self, bytes: usize, current: &AtomicU64, generation: u64) -> Option<Permit<'_>> {
        if bytes > self.capacity {
            return None;
        }
        let mut free = self.available.lock().unwrap();
        loop {
            if current.load(Ordering::Relaxed) != generation {
                return None;
            }
            if bytes <= *free {
                *free -= bytes;
                return Some(Permit { pool: self, bytes });
            }
            free = self
                .released
                .wait_timeout(free, Duration::from_millis(25))
                .unwrap()
                .0;
        }
    }
}

pub(crate) struct Permit<'a> {
    pool: &'a Pool,
    bytes: usize,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        *self.pool.available.lock().unwrap() += self.bytes;
        self.pool.released.notify_all();
    }
}

pub(super) fn acquire(
    bytes: usize,
    current: &AtomicU64,
    generation: u64,
) -> Option<Permit<'static>> {
    POOL.acquire(bytes, current, generation)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn held_fields_share_capacity_and_waiters_cancel() {
        let pool = Pool::new(64);
        let current = AtomicU64::new(1);
        let held = pool.acquire(48, &current, 1).unwrap();
        assert_eq!(*pool.available.lock().unwrap(), 16);
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| pool.acquire(32, &current, 1));
            current.store(2, Ordering::Relaxed);
            assert!(waiter.join().unwrap().is_none());
        });
        drop(held);
        assert!(pool.acquire(64, &current, 2).is_some());
        assert!(pool.acquire(65, &current, 2).is_none());
        assert_eq!(*pool.available.lock().unwrap(), 64);
    }
}
