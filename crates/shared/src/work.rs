//! Work that takes a while, in a thread of its own, so that the window never
//! stands still.

use cosmic::Task;

pub fn apart<T: Send + 'static, M: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(T) -> M + Send + 'static,
) -> Task<M> {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || tx.send(then(work())));
    Task::future(rx).then(|r| r.map_or_else(|_| Task::none(), Task::done))
}

/// The same, for a program's own messages.
pub fn app<T: Send + 'static, M: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(T) -> M + Send + 'static,
) -> cosmic::app::Task<M> {
    apart(work, then).map(cosmic::Action::App)
}
