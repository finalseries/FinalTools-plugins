//! The way from other threads to the one with the windows.

use std::collections::VecDeque;
use std::future::poll_fn;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Poll, Waker};

pub struct Mail<T>(Arc<Mutex<(VecDeque<T>, Option<Waker>)>>);

impl<T> Default for Mail<T> {
    fn default() -> Self {
        Mail(Arc::new(Mutex::new((VecDeque::new(), None))))
    }
}

impl<T> Clone for Mail<T> {
    fn clone(&self) -> Self {
        Mail(self.0.clone())
    }
}

impl<T> Mail<T> {
    pub fn send(&self, letter: T) {
        let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        own.0.push_back(letter);
        if let Some(waker) = own.1.take() {
            waker.wake();
        }
    }

    pub async fn next(&self) -> T {
        poll_fn(|cx| {
            let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            match own.0.pop_front() {
                Some(letter) => Poll::Ready(letter),
                None => {
                    own.1 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }
}
