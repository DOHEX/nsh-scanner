# The code carries no comments; reasons live in ADRs, shortcuts in issues

Names, types and tests say what the code does. Why it does it that way is an ADR here, and a shortcut taken is a
GitHub issue. Comments drift from the code they sit beside, and a comment that explains a shortcut lets the shortcut
stay, and spread to the next change that copies it. Read in December 2026, 1,108 of the 1,438 comment lines outside
the AAR's sources said again what the code beside them said. Most of the rest were reasons, some written in two or
three files at once and many already in an ADR.

Two kinds stay, because they belong beside what they describe:

- Doc comments on the crate's public API: `///` on `pub` items in `src/`, on the variants and fields of public enums,
  and `//!` in `src/lib.rs`. They are the crate's documentation on docs.rs, exactly the items rustdoc publishes.
- Safety notes: a `// SAFETY:` comment, with the `//` lines that continue it, and the `# Safety` section of an
  `unsafe fn`'s docs. They are the argument that an unsafe operation is sound, as Rust's convention and Clippy's
  `undocumented_unsafe_blocks` place it, and they change whenever the operation does.

`tests/comments.rs` enforces it in `cargo test`: it reads the Rust, Java, C, TypeScript, shell and XML under `src/`,
`tests/`, `examples/`, `bench/src/` and `android/`, and fails on any comment line not in `tests/comments.ratchet`.
The ratchet lists the lines grandfathered, by file and text. A line removed from the code fails the test too, until
`COMMENT_RATCHET=prune cargo test --locked --test comments` takes it out of the ratchet, so the ratchet only shrinks.
`lefthook.yml`'s pre-commit hook runs the same test when a file it reads is staged, so a new comment or a ratchet left
unpruned stops the commit rather than CI.
Adding a line to it by hand is the only way to keep a new comment, and it shows in review. `COMMENT_RATCHET=list` (with
`-- --nocapture`) prints every comment the test counts, with its line. The repository's `/delete-comment` skill repeats
the audit: it sorts each comment as a tautology, stale, an excuse or a decision record, and deletes it, files an issue
or writes an ADR.

## Considered Options

- A count of comments per file: deleting one comment would make room for a new one, unseen.
- Keeping comments that explain a reason: they are the ones that went stale or appeared twice, and an ADR states a
  reason once, where it can be found and argued with.
- Moving safety notes into an ADR: they would name functions and lines that move with every change.
- Clippy, rustfmt or a TypeScript linter: none has a rule for comments, and the code is in six languages.

## Consequences

- The comments of `android/java/nsh/scanner/ScannerCamera.java` and `android/AndroidManifest.xml` are in the ratchet
  until #27: both go into the committed AAR, which `android/build.sh --check` compares byte for byte (ADR 0007), so
  removing them means rebuilding it with the JDK and platform the script pins.
- Configuration files (`Cargo.toml`, the workflows, `mise.toml`), the fixtures and the vendored skills are not read.
- A reason that used to sit in a comment is now an ADR (0017 to 0022, and additions to 0005 and 0007), the demo's
  `DESIGN.md`, `bench/README.md` or `tests/fixtures/generated/contents.py`.
