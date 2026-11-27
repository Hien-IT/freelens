/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The lock proper-lockfile 4.1.2 takes in the Electron build, so that both
//! builds, and two installations sharing a directory, exclude each other on
//! a file or a directory: the directory `<real path>.lock`, made with
//! `mkdir`, its mtime touched while it is held, stale after 10 s (research R6
//! of `specs/010-main-kube-tools`, R12 of `specs/009-main-cluster-connection`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// A lock older than this is taken over (proper-lockfile's `stale`).
pub const STALE: Duration = Duration::from_secs(10);
/// Its holder touches it this often (`stale / 2`).
pub const TOUCH_EVERY: Duration = Duration::from_secs(5);
pub const HELD: &str = "Lock file is already being held";

/// The retries of the waiting acquisition, as the Electron build's kubectl
/// asks proper-lockfile for them: `{retries: 300, factor: 1.5, minTimeout:
/// 200, maxTimeout: 2000}`.
pub const RETRIES: usize = 300;

/// The wait before each retry: 200 ms × 1.5ⁿ, at most 2 s.
pub fn retry_delays() -> impl Iterator<Item = Duration> {
    (0..RETRIES).map(|attempt| {
        let millis = 200.0 * 1.5f64.powi(i32::try_from(attempt).unwrap_or(i32::MAX));
        Duration::from_millis(millis.min(2000.0) as u64)
    })
}

/// The directory `<real path>.lock`, held while it exists.
pub struct Lock {
    dir: PathBuf,
    touch: tokio::task::JoinHandle<()>,
}

impl Lock {
    /// Takes the lock of the file or directory at `real` at once, or fails
    /// with [`HELD`]; a stale one is taken over.
    pub fn acquire(real: &Path) -> Result<Self, String> {
        let mut dir = real.as_os_str().to_owned();
        dir.push(".lock");
        let dir = PathBuf::from(dir);
        if let Err(error) = fs::create_dir(&dir) {
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error.to_string());
            }
            let modified = fs::metadata(&dir)
                .and_then(|metadata| metadata.modified())
                .map_err(|error| error.to_string())?;
            let age = SystemTime::now()
                .duration_since(modified)
                .unwrap_or_default();
            if age <= STALE {
                return Err(HELD.into());
            }
            fs::remove_dir(&dir).map_err(|error| error.to_string())?;
            fs::create_dir(&dir).map_err(|error| match error.kind() {
                io::ErrorKind::AlreadyExists => HELD.to_string(),
                _ => error.to_string(),
            })?;
        }
        let touched = dir.clone();
        let touch = tokio::spawn(async move {
            let mut every =
                tokio::time::interval_at(tokio::time::Instant::now() + TOUCH_EVERY, TOUCH_EVERY);
            loop {
                every.tick().await;
                let _ =
                    fs::File::open(&touched).and_then(|file| file.set_modified(SystemTime::now()));
            }
        });
        Ok(Self { dir, touch })
    }

    /// Takes the lock once; when it is held, calls `on_wait` and tries again
    /// after each of [`retry_delays`], as the Electron build's kubectl does.
    /// Any other error fails the first attempt; the retries retry on any
    /// error, as proper-lockfile's do.
    pub async fn acquire_waiting(real: &Path, on_wait: impl FnOnce()) -> Result<Self, String> {
        match Self::acquire(real) {
            Err(error) if error == HELD => on_wait(),
            other => return other,
        }
        let mut last = HELD.to_string();
        for delay in retry_delays() {
            tokio::time::sleep(delay).await;
            match Self::acquire(real) {
                Ok(lock) => return Ok(lock),
                Err(error) => last = error,
            }
        }
        Err(last)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        self.touch.abort();
        let _ = fs::remove_dir(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir() -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "freelens-lockfile-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(dir).unwrap()
    }

    fn lock_dir(real: &Path) -> PathBuf {
        PathBuf::from(format!("{}.lock", real.display()))
    }

    fn age(path: &Path, seconds: u64) {
        fs::File::open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(seconds))
            .unwrap();
    }

    #[test]
    fn the_retries_wait_200_ms_times_1_5_to_the_attempt_up_to_2_s() {
        let delays: Vec<u64> = retry_delays()
            .map(|delay| delay.as_millis() as u64)
            .collect();
        assert_eq!(delays.len(), 300);
        assert_eq!(&delays[..7], &[200, 300, 450, 675, 1012, 1518, 2000]);
        assert!(delays[7..].iter().all(|delay| *delay == 2000));
    }

    #[tokio::test]
    async fn the_lock_is_the_directory_beside_the_target_and_goes_when_dropped() {
        let real = temp_dir().join("1.37.2");
        fs::create_dir(&real).unwrap();
        let lock = Lock::acquire(&real).unwrap();
        assert!(lock_dir(&real).is_dir());
        drop(lock);
        assert!(!lock_dir(&real).exists());
    }

    #[tokio::test]
    async fn a_held_lock_is_refused_at_once_and_a_stale_one_taken_over() {
        let real = temp_dir().join("target");
        fs::create_dir(&real).unwrap();
        fs::create_dir(lock_dir(&real)).unwrap();
        assert_eq!(Lock::acquire(&real).err(), Some(HELD.into()));
        age(&lock_dir(&real), 11);
        let lock = Lock::acquire(&real).unwrap();
        assert!(lock_dir(&real).is_dir());
        drop(lock);
    }

    #[tokio::test]
    async fn a_target_whose_directory_does_not_exist_fails_without_saying_held() {
        let real = temp_dir().join("missing").join("1.37.2");
        let error = Lock::acquire(&real).err().unwrap();
        assert_ne!(error, HELD);
    }

    #[tokio::test]
    async fn the_holder_touches_the_lock_every_5_s() {
        let real = temp_dir().join("touched");
        fs::create_dir(&real).unwrap();
        let _lock = Lock::acquire(&real).unwrap();
        age(&lock_dir(&real), 60);
        tokio::time::sleep(Duration::from_millis(5300)).await;
        let modified = fs::metadata(lock_dir(&real)).unwrap().modified().unwrap();
        assert!(SystemTime::now().duration_since(modified).unwrap() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn a_waiting_acquisition_says_so_once_and_takes_the_lock_when_it_is_released() {
        let real = temp_dir().join("waited");
        fs::create_dir(&real).unwrap();
        fs::create_dir(lock_dir(&real)).unwrap();
        let held = lock_dir(&real);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            fs::remove_dir(held).unwrap();
        });
        let waits = AtomicUsize::new(0);
        let lock = Lock::acquire_waiting(&real, || {
            waits.fetch_add(1, Ordering::SeqCst);
        })
        .await
        .unwrap();
        assert_eq!(waits.load(Ordering::SeqCst), 1);
        assert!(lock_dir(&real).is_dir());
        drop(lock);
    }

    #[tokio::test]
    async fn a_free_lock_is_taken_without_waiting() {
        let real = temp_dir().join("free");
        fs::create_dir(&real).unwrap();
        let waits = AtomicUsize::new(0);
        let _lock = Lock::acquire_waiting(&real, || {
            waits.fetch_add(1, Ordering::SeqCst);
        })
        .await
        .unwrap();
        assert_eq!(waits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_lock_held_through_every_retry_fails() {
        let real = temp_dir().join("held");
        fs::create_dir(&real).unwrap();
        // Another process that keeps the lock fresh: paused time runs the
        // retries in no wall time, so the directory never goes stale.
        fs::create_dir(lock_dir(&real)).unwrap();
        let error = Lock::acquire_waiting(&real, || {}).await.err();
        assert_eq!(error, Some(HELD.into()));
    }
}
