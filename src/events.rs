//! Coalesced wakeups, adapted from Herdr's render-signal design.
use crossterm::event::{self, Event};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
    thread,
    time::Duration,
};
pub type Wake = SyncSender<()>;
pub fn notify(w: &Wake) {
    let _ = w.try_send(());
}
pub struct Input {
    rx: Receiver<std::io::Result<Event>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Input {
    pub fn start(wake: Wake) -> Self {
        let (tx, rx) = mpsc::sync_channel(128);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                let ev = match event::poll(Duration::from_millis(250)) {
                    Ok(false) => continue,
                    Ok(true) => event::read(),
                    Err(e) => Err(e),
                };
                let failed = ev.is_err();
                // A bounded queue prevents unbounded memory growth during a paste or mouse flood.
                let mut pending = ev;
                loop {
                    match tx.try_send(pending) {
                        Ok(()) => {
                            notify(&wake);
                            break;
                        }
                        Err(mpsc::TrySendError::Full(e)) => {
                            if flag.load(Ordering::Relaxed) {
                                return;
                            }
                            pending = e;
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(mpsc::TrySendError::Disconnected(_)) => return,
                    }
                }
                if failed {
                    return;
                }
            }
        });
        Self { rx, stop, thread: Some(thread) }
    }
    pub fn next(&self, wake: &Receiver<()>) -> std::io::Result<Option<Event>> {
        match self.rx.try_recv() {
            Ok(e) => return e.map(Some),
            Err(mpsc::TryRecvError::Disconnected) => {
                return Err(std::io::Error::other("terminal input stopped"))
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        let _ = wake.recv_timeout(Duration::from_secs(1));
        match self.rx.try_recv() {
            Ok(e) => e.map(Some),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(std::io::Error::other("terminal input stopped"))
            }
        }
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
#[cfg(test)]
#[test]
fn wake_coalesces() {
    let (tx, rx) = mpsc::sync_channel(1);
    for _ in 0..100 {
        notify(&tx)
    }
    assert_eq!(rx.try_iter().count(), 1);
}
