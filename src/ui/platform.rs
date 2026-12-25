//! The message loop of the interface thread, and ways to get work onto it.

use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicIsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::GetModuleHandleW,
            Ole::OleInitialize,
            Threading::GetCurrentThreadId,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, KillTimer, MSG, PostMessageW, PostQuitMessage,
            RegisterClassW, SetTimer, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_TIMER, WNDCLASSW,
        },
    },
    core::w,
};

use crate::{app, error::Result};

/// Initialises COM for as long as this lives, whichever way the thread uses it
pub struct ComGuard(bool);

impl ComGuard {
    pub fn new() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() })
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None).unwrap_or_default().into() }
}

const WM_RUN: u32 = WM_APP + 1;
const WM_RUN_LOCAL: u32 = WM_APP + 2;

type Job = Box<dyn FnOnce() + Send>;

static UI_THREAD: OnceLock<u32> = OnceLock::new();
static DISPATCHER: AtomicIsize = AtomicIsize::new(0);
static JOBS: Mutex<VecDeque<Job>> = Mutex::new(VecDeque::new());

type LocalJob = Box<dyn FnOnce()>;

thread_local! {
    static LOCAL_JOBS: RefCell<VecDeque<LocalJob>> = RefCell::default();
    static TIMERS: RefCell<HashMap<usize, Timer>> = RefCell::default();
    static NEXT_ID: Cell<usize> = const { Cell::new(1) };
    /// What to do with the results of background work, which only this thread may touch
    static CONTINUATIONS: RefCell<HashMap<usize, Continuation>> = RefCell::default();
}

type Continuation = Box<dyn FnOnce(Box<dyn Any>)>;

#[derive(Clone)]
enum Timer {
    Once(Rc<RefCell<Option<LocalJob>>>),
    Repeating(Rc<dyn Fn()>),
}

fn dispatcher() -> HWND {
    HWND(DISPATCHER.load(Ordering::SeqCst) as *mut _)
}

fn next_id() -> usize {
    NEXT_ID.with(|n| {
        n.set(n.get() + 1);
        n.get()
    })
}

/// Unexpected errors in the interface end up in the exception dialog rather than ending the process silently
pub fn guard<R>(action: impl FnOnce() -> R) -> Option<R> {
    match catch_unwind(AssertUnwindSafe(action)) {
        Ok(result) => Some(result),
        Err(payload) => {
            let error = app::panic_error(payload);
            crate::logger::write_line("App::GlobalExceptionHandler", "An exception occurred");
            app::finalize_exception_handling(&error);
            None
        }
    }
}

unsafe extern "system" fn dispatcher_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_RUN => {
            let job = JOBS.lock().unwrap().pop_front();
            if let Some(job) = job {
                guard(job);
            }
            LRESULT(0)
        }
        WM_RUN_LOCAL => {
            let job = LOCAL_JOBS.with_borrow_mut(VecDeque::pop_front);
            if let Some(job) = job {
                guard(job);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            let timer = TIMERS.with_borrow(|t| t.get(&wparam.0).cloned());
            match timer {
                Some(Timer::Repeating(action)) => {
                    guard(|| action());
                }
                Some(Timer::Once(action)) => {
                    cancel_timer(wparam.0);
                    let action = action.borrow_mut().take();
                    if let Some(action) = action {
                        guard(action);
                    }
                }
                None => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Makes the current thread the one for the interface
pub fn initialize() {
    unsafe {
        let _ = UI_THREAD.set(GetCurrentThreadId());
        let _ = OleInitialize(None);

        let class = WNDCLASSW {
            lpfnWndProc: Some(dispatcher_proc),
            hInstance: instance(),
            lpszClassName: w!("CarbonStrapDispatcher"),
            ..Default::default()
        };
        RegisterClassW(&class);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance()),
            None,
        )
        .expect("the dispatcher window could not be created");
        DISPATCHER.store(hwnd.0 as isize, Ordering::SeqCst);
    }
}

pub fn is_ui_thread() -> bool {
    UI_THREAD.get() == Some(&unsafe { GetCurrentThreadId() })
}

/// Runs something on the interface thread later
pub fn post(job: impl FnOnce() + Send + 'static) {
    JOBS.lock().unwrap().push_back(Box::new(job));
    unsafe {
        let _ = PostMessageW(Some(dispatcher()), WM_RUN, WPARAM(0), LPARAM(0));
    }
}

/// Runs something on the interface thread and waits for it
pub fn invoke<R: Send + 'static>(job: impl FnOnce() -> R + Send + 'static) -> R {
    if is_ui_thread() {
        return job();
    }

    let (sender, receiver) = mpsc::channel();
    post(move || {
        let _ = sender.send(job());
    });
    // there is only no answer if the interface has failed, and that ends the process
    receiver.recv().unwrap_or_else(|_| {
        loop {
            std::thread::park();
        }
    })
}

/// Runs something later, when the current event has been dealt with
pub fn defer(job: impl FnOnce() + 'static) {
    LOCAL_JOBS.with_borrow_mut(|j| j.push_back(Box::new(job)));
    unsafe {
        let _ = PostMessageW(Some(dispatcher()), WM_RUN_LOCAL, WPARAM(0), LPARAM(0));
    }
}

/// Runs `work` on another thread and `done` with its result on this one
pub fn run_async<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let id = next_id();
    CONTINUATIONS.with_borrow_mut(|c| {
        c.insert(
            id,
            Box::new(move |result| {
                if let Ok(result) = result.downcast::<T>() {
                    done(*result);
                }
            }),
        )
    });

    std::thread::spawn(move || {
        let result = catch_unwind(AssertUnwindSafe(work));
        post(move || match result {
            Ok(result) => {
                let continuation = CONTINUATIONS.with_borrow_mut(|c| c.remove(&id));
                if let Some(continuation) = continuation {
                    continuation(Box::new(result));
                }
            }
            Err(payload) => app::finalize_exception_handling(&app::panic_error(payload)),
        });
    });
}

pub fn set_timeout(delay: Duration, action: impl FnOnce() + 'static) -> usize {
    start_timer(delay, Timer::Once(Rc::new(RefCell::new(Some(Box::new(action))))))
}

pub fn set_interval(delay: Duration, action: impl Fn() + 'static) -> usize {
    start_timer(delay, Timer::Repeating(Rc::new(action)))
}

fn start_timer(delay: Duration, timer: Timer) -> usize {
    let id = next_id();
    TIMERS.with_borrow_mut(|t| t.insert(id, timer));
    unsafe { SetTimer(Some(dispatcher()), id, delay.as_millis() as u32, None) };
    id
}

pub fn cancel_timer(id: usize) {
    let timer = TIMERS.with_borrow_mut(|t| t.remove(&id));
    if timer.is_some() {
        unsafe {
            let _ = KillTimer(Some(dispatcher()), id);
        }
    }
}

/// Handles messages until the condition is met, or until the app quits
pub fn run_loop(is_done: impl Fn() -> bool) {
    unsafe {
        let mut message = MSG::default();
        while !is_done() {
            if GetMessageW(&mut message, None, 0, 0).0 <= 0 {
                // the outer loops have to end as well
                PostQuitMessage(message.wParam.0 as i32);
                return;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// Runs the app. It ends by terminating the process, not by returning.
pub fn run(startup: impl FnOnce() -> Result<()>) {
    initialize();

    // the exception dialog shows panics, this only adds them to the log
    std::panic::set_hook(Box::new(|info| crate::logger::write_line("App::PanicHandler", info.to_string())));

    guard(|| {
        if let Err(e) = startup() {
            crate::logger::write_line("App::GlobalExceptionHandler", "An exception occurred");
            app::finalize_exception_handling(&e);
        }
    });

    run_loop(|| false);
}
