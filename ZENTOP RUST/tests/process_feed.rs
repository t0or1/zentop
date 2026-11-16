use gtk::glib::MainContext;
use std::cell::Cell;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};
use zentop::process_feed::ProcessFeed;

#[test]
fn coalesces_requests_until_the_glib_context_delivers_the_rows() {
    let context = MainContext::new();
    context
        .with_thread_default(|| {
            let calls = Rc::new(Cell::new(0));
            let context_for_callback = context.clone();
            let mut feed = ProcessFeed::new({
                let calls = calls.clone();
                move |rows| {
                    assert!(context_for_callback.is_owner());
                    assert!(rows.iter().any(|row| row.pid == std::process::id() as i32));
                    calls.set(calls.get() + 1);
                }
            });

            assert!(feed.request());
            assert!(!feed.request());
            assert!(!feed.request());
            dispatch_until(&context, || calls.get() == 1);
            assert!(feed.request());
            dispatch_until(&context, || calls.get() == 2);
        })
        .unwrap();
}

#[test]
fn shutdown_joins_the_worker_and_discards_any_pending_delivery() {
    let context = MainContext::new();
    context
        .with_thread_default(|| {
            let mut feed = ProcessFeed::new(|_| panic!("delivery after shutdown"));
            assert!(feed.request());
            feed.shutdown();
            feed.shutdown();
            assert!(!feed.request());
            while context.pending() {
                context.iteration(false);
            }
        })
        .unwrap();
}

fn dispatch_until(context: &MainContext, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for process rows"
        );
        if !context.iteration(false) {
            thread::sleep(Duration::from_millis(1));
        }
    }
}
