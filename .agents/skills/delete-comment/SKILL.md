---
name: delete-comment
description: Sweep comments out of the code (ADR 0016): sort each one, then delete it, file an issue or write an ADR.
disable-model-invocation: true
---

# Delete comments

The code carries no comments ([ADR 0016](../../../docs/adr/0016-code-without-comments.md)). `tests/comments.rs` fails
on any comment not grandfathered in `tests/comments.ratchet`. This sweep shrinks the ratchet. It allows public API
docs (`///` on `pub` items in `src/`) and `// SAFETY:` notes; leave both in place.

The target is the paths the user names, else every file the ratchet lists.

## 1. List

```sh
COMMENT_RATCHET=list cargo test --locked --test comments code_has_no_new_comments -- --nocapture
```

Each banned comment line prints as `path:line<TAB>text`. Group consecutive lines of a file into blocks. Keep a
**ledger** outside the repository: one row per block, with its category and where it goes.

Done when the ledger has a row for every block of the target.

## 2. Sort

Read each block beside the code it sits on (the lines after it, or the line it trails) and give it one category.

- **Tautology**: says again what names, types, tests or a doc (README, an ADR, `DESIGN.md`, `bench/README.md`) already
  say. A reason that an ADR already records is a tautology too.
- **Stale**: names code, files or behaviour that is no longer there, or is not where it says. Grep each name it
  mentions.
- **Excuse**: defends a shortcut: a panic, a skipped or retried test, a known gap left open, "once X, do Y",
  "harmless", a workaround for another project's bug.
- **Decision record**: a reason the code cannot show: a platform's or a library's behaviour, a trade-off, where a
  number comes from, an order or a thread something needs, anything a careful reader would otherwise "fix".

When unsure between tautology and decision record, ask: would deleting it let someone break the code without a test
failing? Yes is a decision record.

Done when every row has exactly one category, and each decision record and excuse has its full text in the ledger.

## 3. Record

- **Excuse**: one GitHub issue per shortcut (`gh issue create`), gathering the comments that excuse the same one.
  Use the repository's issue style: what the code does and where, why it is a shortcut, a checklist to fix it.
- **Decision record**: look in `docs/adr/` first. If an ADR holds the decision, add the missing sentence there.
  Otherwise write a new ADR per topic, the next number, in the house style: the title states the decision, the body
  is prose, and `## Considered Options` lists only the alternatives the comment or the code names. Usage and method
  that are not decisions go to the doc beside the code (`bench/README.md`, a script's own `fail` messages, a fixture's
  generator), and license notices to a `NOTICE`.
- Write only what the comment and the code say. Check each claim against the code before you write it.

Done when every excuse row names its issue and every decision record row names the ADR or doc that now holds it.

## 4. Delete

Delete every block of the target: whole lines, and trailing comments up to the code they follow. Change no code;
`cargo fmt` may rejoin lines. Collapse the blank lines a deletion leaves doubled. A safety note that pointed at a
comment you deleted ("see the type") takes the reason into itself.

`android/java/**` and `android/AndroidManifest.xml` go into the committed AAR: delete from them only when you can run
`android/build.sh` (the JDK in `android/.java-version`, the API 35 platform) and commit the AAR with them.

## 5. Check

```sh
COMMENT_RATCHET=prune cargo test --locked --test comments
git diff --stat
```

Then run the checks in `AGENTS.md` for what the sweep touched: fmt and clippy (every feature set; the Android and iOS
targets for `src/android.rs` and `src/ios.rs`), `cargo test`, `android/build.sh --check` for `android/`, and `nsh check`
and `nsh test` in `examples/scan-demo`.

Done when the checks pass, `tests/comments.ratchet` lists only what is left of the target and why, and `git diff`
outside `docs/`, `tests/comments.ratchet` and the docs written in step 3 is deletions, apart from rustfmt's
rejoined lines.

## 6. Report

Give the user the blocks and lines per category, the issues filed, the ADRs written or extended, the lines removed,
and what stays in the ratchet with the reason.
