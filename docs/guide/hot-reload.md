# Hot reload and the inspector

Save an edit to a view and see it in the running program, in well under a second, with everything as it was: states, models, focus, scroll offsets, springs.

```sh
tools/dev.sh gallery                    # an example or a binary, by name
tools/dev.sh gallery -p secant-shell    # when several packages have one
tools/dev.sh demo --simulator "iPhone 17"
```

This builds the program, runs it and watches its sources. It needs Rust and Xcode's command line tools, nothing else. `--features`, `-j` and other flags for cargo go through, and what follows `--` goes to the program. For a program outside this repository, call the script from that program's directory: it needs `secant` among its dependencies and no code of its own.

When an edit doesn't compile, the program goes on as it is and shows the compiler's first error in a corner, until it compiles again. When a view panics, the last frame that worked stays, with the panic's message, until an edit mends it.

## What an edit keeps

Views, components, handlers, helpers and constants change in place, in the program's own crate and in any crate between it and Secant, the kit included. Every view runs again after a patch, and tasks that are still running start over. A finished one keeps its value.

A state or a model whose type changed starts over, with its first value, and the terminal says which. That covers a type that only holds one that changed. A type a macro made up is caught only when its size or alignment changed, so after such an edit start the program again.

Some edits build the program again and restart it, by themselves and with the state gone:

- to Secant itself, `secant-shell` and `secant-ios`, which run the frame loop;
- to a `Cargo.toml`, or the Swift half of an iPhone app;
- to a type, when the root view is a closure that holds something. Give what it holds to the `Ui` with [`provide`](crate::Ui::provide) and make the root a plain function.

And some things only a restart shows, which you do yourself:

- code that ran before the edit: what `main` set up, a finished task, the first value of a `static` or of a state that exists;
- closures and `Box<dyn Trait>` values kept in a state or a model, which go on running the code they were made with.

## Where it works

On a Mac with Apple silicon, and in the iPhone simulator there. A real iPhone runs only code that was signed when it was installed. There, and on other systems, the program has to be built again.

An iPhone app is an example of the kind `staticlib` with a `run.sh` beside its package's `Cargo.toml`. The script builds the app and prints `built <path to the app>`. It passes `SECANT_IOS_CARGO_FLAGS` to cargo, and `SECANT_IOS_LINK_FLAGS` to the last link in place of `-dead_strip`. `ios/run.sh` is one.

The program is built with the feature `hot-reload` of `secant`. It is off in every other build, and a release build with it doesn't compile.

## The inspector

Command-Shift-I turns it on and off, and so do two fingers held still for a moment. Point at an element, or touch it, and it shows

- its outline, with its padding shaded;
- its path of keys, size, place, corner, colors, font, role and label;
- the states of the view that built it and of the components in that view, with their values where the type is a plain one.

The strip shows what each recent frame cost: running views, layout and paint, against a line at 8.3 ms, a frame at 120 Hz.

It comes with `hot-reload`. The feature `inspector` is the same without the patches, for a program on any system. [`Ui::set_inspecting`](crate::Ui::set_inspecting) turns it on from code.
