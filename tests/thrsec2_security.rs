//! Regression tests for the threading safety batch: wait/notify,
//! interrupt wakeups, synchronized methods, and GIL fairness.
//!
//! The GIL is process-global, so every test in this file serializes
//! on one mutex; otherwise parallel tests would contend for the same
//! GIL and disturb each other's thread ordering.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[test]
fn thrsec2_blocker_interrupt_wakes_promptly() {
    let _serial = serial();
    let blocker = dalvikvm::threading::Blocker::new();
    let waker = Arc::clone(&blocker);
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        waker.wake_interrupted();
    });

    let started = Instant::now();
    let outcome = blocker.block(Some(Duration::from_secs(30)));
    handle.join().unwrap();

    assert_eq!(outcome, dalvikvm::threading::BlockOutcome::Interrupted);
    assert!(started.elapsed() < Duration::from_secs(5), "interrupt must wake the blocker, not wait out the timeout");
}

#[test]
fn thrsec2_blocker_notify_and_timeout_outcomes() {
    let _serial = serial();
    let blocker = dalvikvm::threading::Blocker::new();
    let waker = Arc::clone(&blocker);
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        waker.wake_notified();
    });

    assert_eq!(blocker.block(None), dalvikvm::threading::BlockOutcome::Notified);
    handle.join().unwrap();

    let timed = dalvikvm::threading::Blocker::new();
    let started = Instant::now();
    assert_eq!(timed.block(Some(Duration::from_millis(60))), dalvikvm::threading::BlockOutcome::Timeout);
    assert!(started.elapsed() >= Duration::from_millis(50), "timeout must not return early");
}

#[test]
fn thrsec2_gil_acquisition_is_fifo() {
    let _serial = serial();
    dalvikvm::threading::acquire();
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut handles = Vec::new();

    for index in 0..3 {
        let order = Arc::clone(&order);
        handles.push(std::thread::spawn(move || {
            dalvikvm::threading::acquire();
            order.lock().unwrap().push(index);
            dalvikvm::threading::release();
        }));

        std::thread::sleep(Duration::from_millis(60));
    }

    dalvikvm::threading::release();
    for handle in handles {
        handle.join().unwrap();
    }

    assert_eq!(*order.lock().unwrap(), vec![0, 1, 2], "GIL waiters must be served in arrival order");
}
