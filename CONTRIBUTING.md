# Contributing to steamroller

This is a **placeholder**. steamroller flattens your errors; the maintainers
will not flatten the rules. The full, gloriously over-strict guide -- the
**bulletproof** one promised in the design -- arrives in slice 4. Until then,
only the rules below actually hold.

## The rules that hold today

Even the skeleton has standards:

- **Open an issue first, then a pull request that closes it.** No issue, no PR;
  one objective per PR.
- **CI must be green to merge.** steamroller ignores its own errors on purpose;
  CI does not. A red pipeline is a closed door.
- **Tests come first.** Write the failing test before the code that makes it
  pass -- this whole repository is built test-first.
- **No Claude footers in commits.** Commit messages carry no Claude footer: no
  `Co-Authored-By` trailer naming Claude, no session link, no robot emoji.

## What is coming in slice 4

The bulletproof guide will spell out the rest, in full and in character. Until
it lands, the four rules above are the whole law.
