# Contributing to okyra

Thanks for helping. Bug reports, fixes, docs and benchmark tasks are all
welcome.

## Before you start

- For a bug, open an issue with the steps to reproduce it.
- For a new feature, open an issue first. Say which cost it cuts: model
  turns, tokens, process start or waiting. That is how okyra decides what
  belongs in it (see `CLAUDE.md`, "Why it exists").

## Build and test

You need stable Rust and a Chromium based browser (Chrome, Chromium, Brave
or Edge). Set `OKYRA_CHROME` to its binary if okyra cannot find it.

```
cargo build
scripts/check.sh   # format, clippy and every test, as CI runs them
```

A test that skips for lack of Chromium counts as a failure in
`scripts/check.sh`, so a green run means every test ran.

## Pull requests

- One logical change per pull request, with a test for new behaviour and a
  regression test for a bug fix.
- `scripts/check.sh` green before you open it.
- Short commit messages: one subject line, a few body lines at most.
- Write prose without dashes as punctuation. Use a comma, a colon or a new
  sentence instead.

## Licence

okyra is licensed under the Apache License 2.0. By sending a contribution
you agree it is licensed under the same terms (Apache 2.0, section 5).
