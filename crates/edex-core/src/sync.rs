//! Poison-tolerant locking.
//!
//! A mutex is only poisoned when a thread panicked *while holding it*. In this
//! program that would be a bug in one component, not a reason to bring down the
//! sampler, the PTY pump and the UI with it: the guarded data (a settings struct,
//! a map of sessions) is still structurally valid. Recovering the guard keeps a
//! single failure local instead of cascading into `expect(...)` panics
//! everywhere else.

use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn recovers_from_a_poisoned_mutex() {
        let data = Arc::new(Mutex::new(41));
        let clone = Arc::clone(&data);
        let _ = std::thread::spawn(move || {
            let mut guard = clone.lock().unwrap();
            *guard += 1;
            panic!("poison the mutex");
        })
        .join();

        assert!(data.is_poisoned());
        assert_eq!(*lock(&data), 42);
    }

    #[test]
    fn recovers_from_a_poisoned_rwlock() {
        let data = Arc::new(RwLock::new(String::from("a")));
        let clone = Arc::clone(&data);
        let _ = std::thread::spawn(move || {
            clone.write().unwrap().push('b');
            panic!("poison the lock");
        })
        .join();

        assert_eq!(&*read(&data), "ab");
        write(&data).push('c');
        assert_eq!(&*read(&data), "abc");
    }
}
