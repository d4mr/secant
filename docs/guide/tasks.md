# Work that takes time

Start a search or read a file from a view, and show what it has so far.

## Name the work

A task has a name, like a state, and a key that says what it depends on. It starts when the view first appears, starts again when the key changes, and stops when the view goes.

```rust
use secant::prelude::*;

async fn search(query: String) -> Result<Vec<String>, String> {
    // Ask your index, your server, your disk.
#   Ok(vec![query])
}

fn results(cx: &mut Cx, query: &str) -> El {
    let found = cx.task("results", query.to_string(), |query| search(query.clone()));

    match found.get(cx) {
        TaskState::Pending => text("Searching").ink(Ink::Quiet),
        TaskState::Value(rows) => column().children(rows.into_iter().map(text)),
        TaskState::Error(problem) => text(problem),
    }
}
```

There's no answer to throw away when the query changes. The old search is dropped where it stands.

## Work that blocks

[`cx.task_on_thread`](crate::Cx::task_on_thread) gives the work a thread of its own. It gets a [`Cancel`](crate::Cancel) to check, for when nobody needs the answer any more.

```rust
use secant::prelude::*;

fn preview(cx: &mut Cx, path: &str) -> El {
    let file = path.to_string();
    let bytes = cx.task_on_thread("bytes", path.to_string(), move |_cancel| {
        std::fs::read(&file).map_err(|problem| problem.to_string())
    });
    match bytes.read(cx, |state| state.value().map(Vec::len)) {
        Some(size) => text(format!("{size} bytes")),
        None => text("Reading").ink(Ink::Quiet),
    }
}
```

## Who runs it

Secant has no async runtime of its own. It polls a future at the start of a frame, on the thread the [`Ui`](crate::Ui) lives on, once its waker has asked for that. Your runtime, a channel or a timer does the waking.

For a socket or a terminal that never finishes, hand a [`Waker`](crate::Waker) to the thread that reads it. [`waker.wake()`](crate::Waker::wake) asks the host for one frame, and views that called [`cx.rebuild_on_wake()`](crate::Cx::rebuild_on_wake) run again in it.
