# steamroller: a joke, not for production

*The Rust Error Steamroller. It compiles. It runs. Don't ask how.*

steamroller is a **joke**, and it is **not for production**. It is a loving
**homage** to [fuckit.py](https://github.com/ajalt/fuckitpy), "the Python Error
Steamroller" by AJ Alt, which is itself a homage to
[FuckIt.js](https://github.com/mattdiamond/fuckitjs), "The Original JavaScript
Error Steamroller" by Matt Diamond. Where they flattened Python's and
JavaScript's errors, steamroller means to flatten Rust's.

**This is a skeleton.** The build tool is not implemented yet. Right now the
repository is three crates that build green but empty, plus a `cargo-steamroller`
binary whose entire job is to tell you, honestly, that it did not steamroll
anything and did not touch your files.

## What is planned (none of this is built yet)

Described here in plain prose on purpose -- it is planned, not working, so this
README shows no runnable usage for it:

- A runtime library, published one day as the `steamroller` crate: an attribute
  for functions, a block macro and a main-entry attribute that keep a program
  limping along past recoverable panics.
- A `cargo-steamroller` build tool that copies a non-compiling crate into a
  scratch directory and bullies the copy -- never your real source -- into
  compiling, or gives up honestly when even it has standards.

steamroller will only ever catch the failures the Rust runtime actually lets it
catch. It will never claim to catch every possible problem: aborts, segfaults,
out-of-memory and stack overflows are out of reach, and dressing that limit up
as a feature is the one thing a joke about honesty is not allowed to do.

## Status

Skeleton only. The build sequence runs slice by slice; see the design under
`docs/` for the plan. The jokes are load-bearing; the code is not, yet.

## License

WTFPL, matching fuckit.py, to keep the homage total. See `LICENSE`.
