//! Guard for an acquired OS lock. Finish the lock at the end of the operation,
//! not when the OS happens to close the last duplicate file description.
use std::fs::{File, TryLockError};

pub(super) struct HeldFileLock(File);

impl HeldFileLock {
    pub(super) fn exclusive(file: File) -> Result<Self, TryLockError> {
        file.try_lock()?;
        Ok(Self(file))
    }

    pub(super) fn shared(file: File) -> Result<Self, TryLockError> {
        file.try_lock_shared()?;
        Ok(Self(file))
    }
}

impl Drop for HeldFileLock {
    fn drop(&mut self) {
        // On Unix a child from another thread's fork can retain an inherited
        // descriptor until exec. Closing ours alone can leave a stale flock.
        let _ = self.0.unlock();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs::OpenOptions;

    #[test]
    fn inherited_description_does_not_extend_completed_operation() {
        let temp = tempfile::tempdir().unwrap();
        let open = || {
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(temp.path().join("journal-storage.lock"))
                .unwrap()
        };
        for acquire in [HeldFileLock::shared, HeldFileLock::exclusive] {
            let guard = acquire(open()).unwrap();
            // dup, like a temporarily inherited descriptor at fork, shares the OFD.
            let inherited = guard.0.try_clone().unwrap();
            assert!(matches!(
                HeldFileLock::exclusive(open()),
                Err(TryLockError::WouldBlock)
            ));
            drop(guard);
            let next_writer = HeldFileLock::exclusive(open()).unwrap();
            drop(inherited);
            // Dropping the stale descriptor cannot unlock an unrelated new writer.
            assert!(matches!(
                HeldFileLock::shared(open()),
                Err(TryLockError::WouldBlock)
            ));
            drop(next_writer);
        }
    }
}
