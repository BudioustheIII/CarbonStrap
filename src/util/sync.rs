//! Named mutexes and events, shared with other instances (including older versions of the app).

use std::{sync::mpsc, thread::JoinHandle, time::Duration};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED_0, WAIT_OBJECT_0},
        System::Threading::{
            CreateEventW, CreateMutexW, INFINITE, MUTEX_ALL_ACCESS, OpenMutexW, ReleaseMutex, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
        },
    },
    core::{HSTRING, PCWSTR},
};

use crate::error::{Error, Result};

struct OwnedHandle(HANDLE);

unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// A mutex held by the thread that made it, for as long as this lives
pub struct InterProcessLock {
    mutex: Option<OwnedHandle>,
    acquired: bool,
}

impl InterProcessLock {
    pub fn new(name: &str) -> Self {
        Self::with_timeout(name, Duration::ZERO)
    }

    pub fn with_timeout(name: &str, timeout: Duration) -> Self {
        unsafe {
            let Ok(handle) = CreateMutexW(None, false, &HSTRING::from(format!("CarbonStrap-{name}"))) else {
                return Self { mutex: None, acquired: false };
            };
            let mutex = OwnedHandle(handle);
            let result = WaitForSingleObject(mutex.0, timeout.as_millis() as u32);
            // abandoned means that another process exited without releasing it, so it's ours now
            let acquired = result == WAIT_OBJECT_0 || result == WAIT_ABANDONED_0;
            Self { mutex: Some(mutex), acquired }
        }
    }

    pub fn is_acquired(&self) -> bool {
        self.acquired
    }

    pub fn release(&mut self) {
        if self.acquired
            && let Some(mutex) = &self.mutex
        {
            unsafe {
                let _ = ReleaseMutex(mutex.0);
            }
            self.acquired = false;
        }
    }
}

impl Drop for InterProcessLock {
    fn drop(&mut self) {
        self.release();
    }
}

pub fn mutex_exists(name: &str) -> bool {
    unsafe {
        match OpenMutexW(MUTEX_ALL_ACCESS, false, &HSTRING::from(name)) {
            Ok(handle) => {
                drop(OwnedHandle(handle));
                true
            }
            Err(_) => false,
        }
    }
}

/// An event that wakes one waiter. Named events can be set from other processes.
pub struct Event(OwnedHandle);

impl Event {
    pub fn named(name: &str) -> Result<Self> {
        unsafe { Ok(Self(OwnedHandle(CreateEventW(None, false, false, &HSTRING::from(name))?))) }
    }

    /// Stays set once it is set
    pub fn manual() -> Self {
        unsafe { Self(OwnedHandle(CreateEventW(None, true, false, PCWSTR::null()).expect("CreateEvent failed"))) }
    }

    pub fn set(&self) {
        unsafe {
            let _ = SetEvent(self.0.0);
        }
    }

    pub fn wait(&self) {
        unsafe {
            WaitForSingleObject(self.0.0, INFINITE);
        }
    }

    /// False if the time ran out first
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        unsafe { WaitForSingleObject(self.0.0, timeout.as_millis().min(u32::MAX as u128 - 1) as u32) == WAIT_OBJECT_0 }
    }

    pub fn is_set(&self) -> bool {
        self.wait_timeout(Duration::ZERO)
    }
}

/// A named mutex owned by a thread of its own, so it can be released from any thread
pub struct ThreadMutex {
    release: std::sync::Arc<Event>,
    thread: Option<JoinHandle<()>>,
}

impl ThreadMutex {
    /// Waits until the mutex is ours or `cancel` is set
    pub fn acquire(name: &str, cancel: std::sync::Arc<Event>) -> Result<Self> {
        let release = std::sync::Arc::new(Event::manual());
        let (sender, receiver) = mpsc::channel();

        let name = HSTRING::from(name);
        let release_event = release.clone();
        let thread = std::thread::spawn(move || unsafe {
            let mutex = match CreateMutexW(None, false, &name) {
                Ok(handle) => OwnedHandle(handle),
                Err(e) => {
                    let _ = sender.send(Err(Error::from(e)));
                    return;
                }
            };

            let result = WaitForMultipleObjects(&[mutex.0, cancel.0.0], false, INFINITE);
            if result != WAIT_OBJECT_0 && result != WAIT_ABANDONED_0 {
                let _ = sender.send(Err(Error::cancelled()));
                return;
            }

            let _ = sender.send(Ok(()));
            release_event.wait();
            let _ = ReleaseMutex(mutex.0);
        });

        receiver.recv().unwrap_or_else(|_| Err(Error::other("The mutex thread ended early")))?;
        Ok(Self { release, thread: Some(thread) })
    }

    pub fn release(&mut self) {
        self.release.set();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for ThreadMutex {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn thread_mutex_blocks_and_cancels() {
        let name = format!("Corestrap-test-{}", std::process::id());
        let never = Arc::new(Event::manual());
        let mut first = ThreadMutex::acquire(&name, never.clone()).unwrap();
        assert!(mutex_exists(&name));

        let cancel = Arc::new(Event::manual());
        let waiter = {
            let (name, cancel) = (name.clone(), cancel.clone());
            std::thread::spawn(move || ThreadMutex::acquire(&name, cancel).is_err_and(|e| e.is_cancellation()))
        };
        std::thread::sleep(Duration::from_millis(50));
        cancel.set();
        assert!(waiter.join().unwrap());

        first.release();
        assert!(ThreadMutex::acquire(&name, never).is_ok());
        assert!(!mutex_exists(&name));
    }
}
