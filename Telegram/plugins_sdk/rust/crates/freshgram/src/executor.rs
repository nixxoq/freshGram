use crate::cbor::{self, Value};
use crate::error::{Error, Result};
use crate::host;
use serde::Deserialize;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll, Waker};

type BoxTask = Pin<Box<dyn Future<Output = ()> + 'static>>;

struct ExecutorState {
    ready: VecDeque<BoxTask>,
    parked: HashMap<i64, BoxTask>,
    results: HashMap<i64, Result<Value>>,
    active_ticket: Option<i64>,
}

impl ExecutorState {
    fn new() -> Self {
        Self {
            ready: VecDeque::new(),
            parked: HashMap::new(),
            results: HashMap::new(),
            active_ticket: None,
        }
    }
}

thread_local! {
    static EXECUTOR: RefCell<ExecutorState> = RefCell::new(ExecutorState::new());
}

/// Spawns an asynchronous task onto the plugin's single-threaded cooperative executor.
pub fn spawn<F>(future: F)
where
    F: Future<Output = ()> + 'static,
{
    EXECUTOR.with(|cell| {
        cell.borrow_mut().ready.push_back(Box::pin(future));
    });
}

/// Future returned by asynchronous freshGram host calls.
#[must_use = "futures do nothing unless awaited or polled"]
pub struct HostFuture<T> {
    ticket: Result<i64>,
    _marker: PhantomData<fn() -> T>,
}

impl<T> HostFuture<T> {
    pub(crate) fn start(op: &str, args: Option<Value>) -> Self {
        Self {
            ticket: host::call_async(op, args),
            _marker: PhantomData,
        }
    }

    pub(crate) fn failed(error: Error) -> Self {
        Self {
            ticket: Err(error),
            _marker: PhantomData,
        }
    }
}

impl<T: for<'de> Deserialize<'de>> Future for HostFuture<T> {
    type Output = Result<T>;

    fn poll(self: Pin<&mut Self>, _cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        let ticket = match &self.ticket {
            Ok(id) => *id,
            Err(err) => return Poll::Ready(Err(err.clone())),
        };
        let resolved = EXECUTOR.with(|cell| cell.borrow_mut().results.remove(&ticket));
        if let Some(outcome) = resolved {
            let typed = outcome.and_then(|value| cbor::from_value::<T>(&value));
            return Poll::Ready(typed);
        }
        EXECUTOR.with(|cell| {
            cell.borrow_mut().active_ticket = Some(ticket);
        });
        Poll::Pending
    }
}

/// Resolves a host `call.result` event and wakes the waiting task.
pub fn resolve_ticket(event: &Value) {
    let Some(ticket) = event.get("ticket").and_then(Value::as_i64) else {
        return;
    };
    let outcome = match event.get("result") {
        Some(res) => host::parse_response(res),
        None => host::parse_response(event),
    };
    EXECUTOR.with(|cell| {
        let mut state = cell.borrow_mut();
        state.results.insert(ticket, outcome);
        if let Some(task) = state.parked.remove(&ticket) {
            state.ready.push_back(task);
        }
    });
}

/// Polls all ready tasks until none can make further progress without host replies.
pub fn poll_ready() {
    let waker = Waker::noop();
    let mut cx = TaskContext::from_waker(waker);

    loop {
        let next = EXECUTOR.with(|cell| cell.borrow_mut().ready.pop_front());
        let Some(mut task) = next else {
            break;
        };
        EXECUTOR.with(|cell| {
            cell.borrow_mut().active_ticket = None;
        });
        match task.as_mut().poll(&mut cx) {
            Poll::Ready(()) => {}
            Poll::Pending => {
                let waiting_on = EXECUTOR.with(|cell| cell.borrow_mut().active_ticket.take());
                if let Some(ticket) = waiting_on {
                    EXECUTOR.with(|cell| {
                        let mut state = cell.borrow_mut();
                        if state.results.contains_key(&ticket) {
                            state.ready.push_back(task);
                        } else {
                            state.parked.insert(ticket, task);
                        }
                    });
                } else {
                    let _ = host::call_empty(
                        "log",
                        Some(Value::Map(vec![(
                            "text".to_string(),
                            Value::from("async task yielded without awaiting a freshgram future"),
                        )])),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn resolves_ticket_and_completes_task() {
        let done = Rc::new(Cell::new(0i64));
        let done_clone = Rc::clone(&done);

        spawn(async move {
            let fut = HostFuture::<i64> {
                ticket: Ok(99),
                _marker: PhantomData,
            };
            if let Ok(val) = fut.await {
                done_clone.set(val);
            }
        });

        poll_ready();
        assert_eq!(done.get(), 0);

        let result_event = Value::Map(vec![
            ("type".to_string(), Value::from("call.result")),
            ("ticket".to_string(), Value::Int(99)),
            (
                "result".to_string(),
                Value::Map(vec![
                    ("ok".to_string(), Value::Bool(true)),
                    ("v".to_string(), Value::Int(123)),
                ]),
            ),
        ]);
        resolve_ticket(&result_event);
        poll_ready();
        assert_eq!(done.get(), 123);
    }

    #[test]
    fn failed_future_returns_error_immediately() {
        let flag = Rc::new(Cell::new(false));
        let flag_clone = Rc::clone(&flag);
        spawn(async move {
            let fut = HostFuture::<()>::failed(Error::new(ErrorKind::Denied, "no"));
            if let Err(err) = fut.await {
                flag_clone.set(err.kind == ErrorKind::Denied);
            }
        });
        poll_ready();
        assert!(flag.get());
    }
}
